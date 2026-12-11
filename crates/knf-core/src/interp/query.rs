//! Parse jq with jaq, then evaluate the permitted terms against the merge graph.

use super::Shape;
use super::graph::Lookup;
use super::{Cycle, Expr, Id, Outcome, ProblemKind, Reported, Resolver, Seg, Syntax, Value};
use jaq_core::load::{
    lex::{Lexer, StrPart, Tok, Token},
    parse::{BinaryOp as Op, Parser, Term},
};
use jaq_core::path::{Opt, Part};

mod ops;
use ops::{binary, number, truthy};

type Filter<'a> = Term<&'a str>;
type Result<T> = std::result::Result<T, Failure>;

enum Failure {
    Cycle(Cycle),
    Reported(Reported),
    Missing,
    Invalid(&'static str),
}

impl From<&'static str> for Failure {
    fn from(message: &'static str) -> Self {
        Self::Invalid(message)
    }
}

impl From<Cycle> for Failure {
    fn from(cycle: Cycle) -> Self {
        Self::Cycle(cycle)
    }
}

impl From<Reported> for Failure {
    fn from(error: Reported) -> Self {
        Self::Reported(error)
    }
}

use Failure::{Invalid, Missing};

const MAX_DEPTH: usize = 32;
const MAX_TOKENS: usize = 128;
const MAX_WORK: usize = 1_000_000;
const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Budget {
    work: usize,
    bytes: usize,
    depth: usize,
}

impl Budget {
    fn charge(&mut self, work: usize, bytes: usize) -> std::result::Result<(), &'static str> {
        self.work = self.work.saturating_add(work);
        self.bytes = self.bytes.saturating_add(bytes);
        if self.work > MAX_WORK {
            Err("evaluation work limit exceeded")
        } else if self.bytes > MAX_BYTES {
            Err("allocation limit exceeded")
        } else {
            Ok(())
        }
    }

    pub(super) fn reserve_copy(&mut self, value: &Value) -> std::result::Result<(), &'static str> {
        self.charge(1, size_of::<Value>())?;
        match value {
            Value::String(s) => self.charge(0, s.len())?,
            Value::Array(a) => {
                for v in a {
                    self.reserve_copy(v)?;
                }
            }
            Value::Object(o) => {
                for (k, v) in o {
                    self.charge(0, k.len())?;
                    self.reserve_copy(v)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn token_count(tokens: &[Token<&str>]) -> usize {
    tokens.len()
        + tokens
            .iter()
            .map(|t| match &t.1 {
                Tok::Block(inner) => token_count(inner),
                _ => 0,
            })
            .sum::<usize>()
}

fn parse(body: &str) -> Result<Filter<'_>> {
    if body.starts_with("env:") {
        return Err(Invalid("use $ENV.NAME for environment variables"));
    }
    let mut depth = 0usize;
    let mut quoted = false;
    let mut bytes = body.bytes();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' if quoted => {
                if bytes.next() == Some(b'(') {
                    return Err(Invalid("unsupported jq string interpolation"));
                }
            }
            b'"' => quoted = !quoted,
            _ if quoted => {}
            b'#' => return Err(Invalid("unsupported jq comment")),
            b'(' | b'[' | b'{' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(Invalid("expression nesting limit exceeded"));
                }
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let tokens = Lexer::new(body)
        .lex()
        .map_err(|_| Invalid("invalid jq syntax"))?;
    if token_count(&tokens) > MAX_TOKENS {
        return Err(Invalid("expression token limit exceeded"));
    }
    let term = Parser::new(&tokens)
        .parse(Parser::term)
        .map_err(|_| Invalid("invalid jq syntax"))?;
    validate(&term, 0)?;
    Ok(term)
}

fn validate(term: &Filter<'_>, depth: usize) -> Result<()> {
    if depth >= MAX_DEPTH {
        return Err(Invalid("expression nesting limit exceeded"));
    }
    let check = |t| validate(t, depth + 1);
    match term {
        Term::Id | Term::Num(_) => Ok(()),
        Term::Str(None, parts) if parts.iter().all(|p| !matches!(p, StrPart::Term(_))) => Ok(()),
        Term::Neg(t) => check(t),
        Term::Path(base, path) => {
            if matches!(**base, Term::Var("$ENV")) {
                if path.0.len() != 1 {
                    return Err(Invalid("expected one environment variable name"));
                }
            } else {
                check(base)?;
            }
            for step in &path.0 {
                let (Part::Index(index), Opt::Essential) = step else {
                    return Err(Invalid("unsupported path step"));
                };
                check(index)?;
            }
            Ok(())
        }
        Term::BinOp(
            a,
            Op::Pipe(None) | Op::Alt | Op::Math(_) | Op::Cmp(_) | Op::And | Op::Or,
            b,
        ) => {
            check(a)?;
            check(b)
        }
        Term::IfThenElse(branches, other) => {
            for (condition, yes) in branches {
                check(condition)?;
                check(yes)?;
            }
            if let Some(no) = other {
                check(no)?;
            }
            Ok(())
        }
        Term::Call(name, args) => match (*name, args.as_slice()) {
            ("null" | "true" | "false" | "length" | "tonumber", []) => Ok(()),
            ("map" | "select" | "join", [arg]) => check(arg),
            (_, []) => Err(Invalid("unknown filter (use .key for a document key)")),
            _ => Err(Invalid("unsupported filter or argument count")),
        },
        _ => Err(Invalid("unsupported jq expression")),
    }
}

enum Item {
    Node(Id),
    Data(Value),
    Empty,
}

impl Resolver<'_> {
    pub(super) fn expression(
        &mut self,
        body: &str,
        at: Id,
    ) -> std::result::Result<Outcome<Id>, Cycle> {
        let result = if self.budget.depth >= MAX_DEPTH {
            Err(Invalid("dependency depth limit exceeded"))
        } else {
            parse(body).and_then(|term| self.run(&term, &Item::Node(self.doc)))
        };
        let problem = match result {
            Ok(Item::Node(id)) => return Ok(Ok(id)),
            Ok(Item::Data(value)) => {
                let (origin, path) = self.graph.site(at);
                return Ok(Ok(self.graph.add(Expr::Terminal(value), origin, path)));
            }
            Err(Failure::Cycle(cycle)) => return Err(cycle),
            Err(Failure::Reported(reported)) => return Ok(Err(reported)),
            Err(Missing) => ProblemKind::Unresolved {
                reference: body.into(),
            },
            error => {
                let message = match error {
                    Err(Invalid(message)) => message,
                    _ => "expression produced no value",
                };
                ProblemKind::Syntax(Syntax::Expression {
                    body: body.into(),
                    message: message.into(),
                })
            }
        };
        Ok(Err(self.report(at, problem)))
    }

    fn materialize(&mut self, item: Item) -> Result<Value> {
        match item {
            Item::Node(id) => Ok(self.eval(id)??),
            Item::Data(v) => Ok(v),
            Item::Empty => Err(Invalid("expected one value")),
        }
    }

    fn value(&mut self, t: &Filter<'_>, input: &Item) -> Result<Value> {
        let item = self.run(t, input)?;
        self.materialize(item)
    }

    fn identity(&mut self, input: &Item) -> Result<Item> {
        Ok(match input {
            Item::Node(id) => Item::Node(*id),
            Item::Data(value) => {
                self.budget.reserve_copy(value)?;
                Item::Data(value.clone())
            }
            Item::Empty => Item::Empty,
        })
    }

    fn run(&mut self, t: &Filter<'_>, input: &Item) -> Result<Item> {
        if self.budget.depth >= MAX_DEPTH * 2 {
            return Err(Invalid("evaluation depth limit exceeded"));
        }
        self.budget.charge(1, 0)?;
        self.budget.depth += 1;
        let result = self.run_term(t, input);
        self.budget.depth -= 1;
        result
    }

    fn run_term(&mut self, t: &Filter<'_>, input: &Item) -> Result<Item> {
        let value = match t {
            Term::Id => return self.identity(input),
            Term::Num(n) => number(n)?,
            Term::Str(_, parts) => {
                let mut text = String::new();
                for part in parts {
                    match part {
                        StrPart::Str(s) => {
                            self.budget.charge(0, s.len())?;
                            text.push_str(s);
                        }
                        StrPart::Char(c) => {
                            self.budget.charge(0, c.len_utf8())?;
                            text.push(*c);
                        }
                        StrPart::Term(_) => unreachable!(),
                    }
                }
                Value::String(text)
            }
            Term::Path(base, path) => return self.path(base, path, input),
            Term::Neg(arg) => {
                let v = self.value(arg, input)?;
                binary(
                    &mut self.budget,
                    &Op::Math(jaq_core::ops::Math::Sub),
                    Value::Integer(0),
                    v,
                )?
            }
            Term::BinOp(a, Op::Pipe(_), b) => {
                let next = self.run(a, input)?;
                if matches!(next, Item::Empty) {
                    return Ok(Item::Empty);
                }
                return self.run(b, &next);
            }
            Term::BinOp(a, Op::Alt, b) => {
                match self.run(a, input) {
                    Err(Missing) | Ok(Item::Empty) => {}
                    Ok(Item::Node(id)) if self.container(id)? => return Ok(Item::Node(id)),
                    Ok(item) => {
                        let v = self.materialize(item)?;
                        if truthy(&v) {
                            return Ok(Item::Data(v));
                        }
                    }
                    Err(e) => return Err(e),
                }
                return self.run(b, input);
            }
            Term::BinOp(a, Op::And, b) => {
                Value::Bool(truthy(&self.value(a, input)?) && truthy(&self.value(b, input)?))
            }
            Term::BinOp(a, Op::Or, b) => {
                Value::Bool(truthy(&self.value(a, input)?) || truthy(&self.value(b, input)?))
            }
            Term::BinOp(a, op, b) => {
                let left = self.value(a, input)?;
                let right = self.value(b, input)?;
                binary(&mut self.budget, op, left, right)?
            }
            Term::IfThenElse(branches, other) => {
                for (condition, yes) in branches {
                    if truthy(&self.value(condition, input)?) {
                        return self.run(yes, input);
                    }
                }
                return if let Some(no) = other {
                    self.run(no, input)
                } else {
                    self.identity(input)
                };
            }
            Term::Call(name, args) => return self.call(name, args, input),
            _ => unreachable!(),
        };
        Ok(Item::Data(value))
    }
}

impl Resolver<'_> {
    fn path(
        &mut self,
        base: &Filter<'_>,
        path: &jaq_core::path::Path<Filter<'_>>,
        input: &Item,
    ) -> Result<Item> {
        let mut steps = Vec::new();
        for (part, _) in &path.0 {
            let Part::Index(key) = part else {
                unreachable!()
            };
            steps.push(match self.value(key, input)? {
                Value::String(key) => Seg::Key(key),
                Value::Integer(n) => Seg::Index(
                    usize::try_from(n).map_err(|_| Invalid("expected a nonnegative index"))?,
                ),
                _ => return Err(Invalid("expected a string key or integer index")),
            });
        }
        if matches!(base, Term::Var("$ENV")) {
            let Seg::Key(name) = &steps[0] else {
                return Err(Invalid("expected an environment variable name"));
            };
            if name.is_empty() || name.contains(['\0', '=']) {
                return Err(Invalid("invalid environment variable name"));
            }
            let text = self.env.lookup(name).ok_or(Missing)?;
            self.budget.charge(1, text.len())?;
            return Ok(Item::Data(Value::String(text)));
        }
        let computed;
        let start = if matches!(base, Term::Id) {
            input
        } else {
            computed = self.run(base, input)?;
            &computed
        };
        match start {
            Item::Node(id) => match self.lookup(*id, &steps)? {
                Lookup::Found(found) => Ok(Item::Node(found)),
                Lookup::Absent => Err(Missing),
                Lookup::WrongType => Err(Invalid("invalid index for value")),
            },
            Item::Data(value) => {
                let mut current = value;
                for step in steps {
                    current = match (current, step) {
                        (Value::Object(o), Seg::Key(k)) => o.get(&k),
                        (Value::Array(a), Seg::Index(i)) => a.get(i),
                        (Value::Null, _) => None,
                        _ => return Err(Invalid("invalid index for value")),
                    }
                    .ok_or(Missing)?;
                }
                self.budget.reserve_copy(current)?;
                Ok(Item::Data(current.clone()))
            }
            Item::Empty => Ok(Item::Empty),
        }
    }

    fn container(&mut self, id: Id) -> Result<bool> {
        Ok(matches!(
            self.shape(id)?,
            Shape::Object(_) | Shape::Array(_)
        ))
    }

    fn call(&mut self, name: &str, args: &[Filter<'_>], input: &Item) -> Result<Item> {
        match name {
            "true" | "false" => return Ok(Item::Data(Value::Bool(name == "true"))),
            "null" => return Ok(Item::Data(Value::Null)),
            "select" => {
                return if truthy(&self.value(&args[0], input)?) {
                    self.identity(input)
                } else {
                    Ok(Item::Empty)
                };
            }
            _ => {}
        }
        if let Item::Node(id) = input {
            if name == "length" {
                let len = match self.shape(*id)? {
                    Shape::Array(a) => Some(a.len()),
                    Shape::Object(o) => Some(o.len()),
                    _ => None,
                };
                if let Some(n) = len {
                    return Ok(Item::Data(Value::unsigned(n as u64)));
                }
            }
            if name == "map" {
                return match self.shape(*id)? {
                    Shape::Array(items) => {
                        self.map_items(&args[0], items.iter().copied().map(Item::Node))
                    }
                    Shape::Object(fields) => {
                        self.map_items(&args[0], fields.values().copied().map(Item::Node))
                    }
                    Shape::Missing(error) => Err(error.into()),
                    Shape::Scalar => Err(Invalid("map expects an array or object")),
                };
            }
        }
        let owned = self.identity(input)?;
        let value = self.materialize(owned)?;
        Ok(Item::Data(match name {
            "length" => ops::length(&value)?,
            "tonumber" => match value {
                Value::String(s) => number(&s)?,
                Value::Integer(_) | Value::Unsigned(_) | Value::Float(_) => value,
                _ => return Err(Invalid("tonumber expects a string or number")),
            },
            "join" => {
                let separator = self.value(&args[0], input)?;
                let Value::String(sep) = separator else {
                    return Err(Invalid("join expects a string separator"));
                };
                let Value::Array(items) = value else {
                    return Err(Invalid("join expects an array"));
                };
                let mut out = String::new();
                for (i, v) in items.into_iter().enumerate() {
                    let text = match v {
                        Value::Null => String::new(),
                        Value::String(s) => s,
                        _ => v
                            .stringify()
                            .ok_or(Invalid("join expects scalar elements"))?,
                    };
                    let prefix = if i == 0 { "" } else { &sep };
                    self.budget.charge(1, prefix.len() + text.len())?;
                    out.push_str(prefix);
                    out.push_str(&text);
                }
                Value::String(out)
            }
            "map" => {
                let items = match value {
                    Value::Array(items) => items,
                    Value::Object(fields) => fields.into_values().collect(),
                    _ => return Err(Invalid("map expects an array or object")),
                };
                return self.map_items(&args[0], items.into_iter().map(Item::Data));
            }
            _ => unreachable!(),
        }))
    }

    fn map_items(
        &mut self,
        filter: &Filter<'_>,
        items: impl Iterator<Item = Item>,
    ) -> Result<Item> {
        let mut out = Vec::new();
        for item in items {
            let result = self.run(filter, &item)?;
            if !matches!(result, Item::Empty) {
                self.budget.charge(1, size_of::<Value>())?;
                out.push(self.materialize(result)?);
            }
        }
        Ok(Item::Data(Value::Array(out)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InterpolationOptions, interpolate};

    #[test]
    fn budgets_stop_at_the_boundary() {
        for (work, bytes) in [(MAX_WORK, 0), (0, MAX_BYTES)] {
            let mut budget = Budget::default();
            assert!(budget.charge(work, bytes).is_ok());
            assert!(budget.charge(1, 1).is_err());
        }
        let mut budget = Budget {
            bytes: MAX_BYTES - 7,
            ..Budget::default()
        };
        let s = Value::String("abcd".into());
        assert!(
            binary(
                &mut budget,
                &Op::Math(jaq_core::ops::Math::Add),
                s.clone(),
                s
            )
            .is_err()
        );
    }

    #[test]
    fn syntax_limits() {
        assert!(parse(&format!(r#""{}""#, "[".repeat(100))).is_ok());
        let expr = |n| format!("{}1{}", "(".repeat(n), ")".repeat(n));
        assert!(parse(&expr(MAX_DEPTH)).is_ok());
        assert!(parse(&expr(MAX_DEPTH + 1)).is_err());
        let path = |n| ".x".repeat(n);
        assert!(parse(&path(MAX_TOKENS)).is_ok());
        assert!(parse(&path(MAX_TOKENS + 1)).is_err());
        assert!(parse(&format!("{}1", "-".repeat(MAX_TOKENS - 1))).is_err());
    }

    #[test]
    fn deep_dependencies_stop_before_overflowing_the_stack() {
        for suffix in ["", " + 1"] {
            let doc = Value::Object(
                (0..200)
                    .map(|i| {
                        (
                            format!("v{i}"),
                            Value::String(format!("${{.v{}{suffix}}}", i + 1)),
                        )
                    })
                    .collect(),
            );
            let err = interpolate(doc, &InterpolationOptions::new()).unwrap_err();
            assert!(err.to_string().contains("depth limit"), "{err}");
        }
    }
}
