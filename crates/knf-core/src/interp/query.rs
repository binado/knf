//! Parse jq with jaq into a [`Query`], then evaluate it against the merge graph.

use jaq_core::load::lex::{Lexer, StrPart, Tok, Token};
use jaq_core::load::parse::{BinaryOp, Parser, Term};
use jaq_core::ops::{Cmp, Math};
use jaq_core::path::{Opt, Part};

use super::graph::{Lookup, Place};
use super::{Cycle, Expr, Id, Outcome, ProblemKind, Reported, Resolver, Seg, Shape, Syntax, Value};

mod ops;
use ops::{number, truthy};

type Result<T> = std::result::Result<T, Failure>;

enum Failure {
    Cycle(Cycle),
    Reported(Reported),
    /// A lookup found nothing; `//` may supply a default.
    Missing,
    /// A lookup found nothing where `//` must not supply a default.
    Unresolved,
    Invalid(&'static str),
    Exhausted(&'static str),
}

impl Failure {
    /// A failure inside a lookup's index or environment name is never the
    /// absence `//` defaults.
    fn pinned(self) -> Self {
        match self {
            Missing => Self::Unresolved,
            other => other,
        }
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

impl From<Exhausted> for Failure {
    fn from(Exhausted(message): Exhausted) -> Self {
        Self::Exhausted(message)
    }
}

use Failure::{Invalid, Missing};

const MAX_DEPTH: usize = 32;
const MAX_TOKENS: usize = 128;
const MAX_WORK: usize = 1_000_000;
const MAX_BYTES: usize = 256 * 1024 * 1024;

/// A budget ran out. The whole resolution shares one [`Budget`].
pub(super) struct Exhausted(pub(super) &'static str);

#[derive(Default)]
pub(super) struct Budget {
    work: usize,
    bytes: usize,
}

impl Budget {
    fn charge(&mut self, work: usize, bytes: usize) -> std::result::Result<(), Exhausted> {
        self.work = self.work.saturating_add(work);
        self.bytes = self.bytes.saturating_add(bytes);
        if self.work > MAX_WORK {
            Err(Exhausted("evaluation work limit exceeded"))
        } else if self.bytes > MAX_BYTES {
            Err(Exhausted("allocation limit exceeded"))
        } else {
            Ok(())
        }
    }

    /// Charges the allocation of a deep copy of `value`.
    pub(super) fn reserve_copy(&mut self, value: &Value) -> std::result::Result<(), Exhausted> {
        self.charge(0, size_of::<Value>())?;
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

/// The supported jq subset.
pub(super) enum Query {
    Identity,
    Literal(Value),
    /// `$ENV.NAME` or `$ENV[name]`.
    Env(Box<Query>),
    /// `base[step]...`; `.a.b` has an identity base.
    Path(Box<Query>, Vec<Query>),
    Neg(Box<Query>),
    Pipe(Box<Query>, Box<Query>),
    Alt(Box<Query>, Box<Query>),
    And(Box<Query>, Box<Query>),
    Or(Box<Query>, Box<Query>),
    Math(Math, Box<Query>, Box<Query>),
    Cmp(Cmp, Box<Query>, Box<Query>),
    If(Vec<(Query, Query)>, Option<Box<Query>>),
    Length,
    ToNumber,
    Map(Box<Query>),
    Select(Box<Query>),
    Join(Box<Query>),
}

impl Query {
    fn from_term(term: &Term<&str>, depth: usize) -> Result<Self> {
        if depth >= MAX_DEPTH {
            return Err(Invalid("expression nesting limit exceeded"));
        }
        let inner = |t: &Term<&str>| Self::from_term(t, depth + 1);
        let boxed = |t: &Term<&str>| inner(t).map(Box::new);
        Ok(match term {
            Term::Id => Self::Identity,
            Term::Num(n) => Self::Literal(number(n)?),
            Term::Str(None, parts) => Self::Literal(Value::String(literal(parts)?)),
            Term::Neg(t) => Self::Neg(boxed(t)?),
            Term::Path(base, path) => {
                let steps = path
                    .0
                    .iter()
                    .map(|step| match step {
                        (Part::Index(index), Opt::Essential) => inner(index),
                        _ => Err(Invalid("unsupported path step")),
                    })
                    .collect::<Result<Vec<_>>>()?;
                if matches!(**base, Term::Var("$ENV")) {
                    let [name] = <[Self; 1]>::try_from(steps)
                        .map_err(|_| Invalid("expected one environment variable name"))?;
                    Self::Env(Box::new(name))
                } else {
                    Self::Path(boxed(base)?, steps)
                }
            }
            Term::BinOp(a, op, b) => {
                let (a, b) = (boxed(a)?, boxed(b)?);
                match op {
                    BinaryOp::Pipe(None) => Self::Pipe(a, b),
                    BinaryOp::Alt => Self::Alt(a, b),
                    BinaryOp::And => Self::And(a, b),
                    BinaryOp::Or => Self::Or(a, b),
                    BinaryOp::Math(op) => Self::Math(*op, a, b),
                    BinaryOp::Cmp(op) => Self::Cmp(*op, a, b),
                    _ => return Err(Invalid("unsupported jq expression")),
                }
            }
            Term::IfThenElse(branches, otherwise) => Self::If(
                branches
                    .iter()
                    .map(|(condition, yes)| Ok((inner(condition)?, inner(yes)?)))
                    .collect::<Result<_>>()?,
                otherwise.as_deref().map(boxed).transpose()?,
            ),
            Term::Call(name, args) => match (*name, args.as_slice()) {
                ("null", []) => Self::Literal(Value::Null),
                ("true", []) => Self::Literal(Value::Bool(true)),
                ("false", []) => Self::Literal(Value::Bool(false)),
                ("length", []) => Self::Length,
                ("tonumber", []) => Self::ToNumber,
                ("map", [f]) => Self::Map(boxed(f)?),
                ("select", [f]) => Self::Select(boxed(f)?),
                ("join", [separator]) => Self::Join(boxed(separator)?),
                (_, []) => return Err(Invalid("unknown filter (use .key for a document key)")),
                _ => return Err(Invalid("unsupported filter or argument count")),
            },
            _ => return Err(Invalid("unsupported jq expression")),
        })
    }

    /// Whether a missing result means the configuration lacks a value, which
    /// `//` may default.
    fn is_lookup(&self) -> bool {
        match self {
            Self::Env(_) => true,
            Self::Path(base, _) => matches!(**base, Self::Identity) || base.is_lookup(),
            Self::Pipe(a, b) | Self::Alt(a, b) => a.is_lookup() && b.is_lookup(),
            _ => false,
        }
    }
}

fn literal(parts: &[StrPart<&str, Term<&str>>]) -> Result<String> {
    let mut text = String::new();
    for part in parts {
        match part {
            StrPart::Str(s) => text.push_str(s),
            StrPart::Char(c) => text.push(*c),
            StrPart::Term(_) => return Err(Invalid("unsupported jq string interpolation")),
        }
    }
    Ok(text)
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

fn parse(body: &str) -> Result<Query> {
    if body.starts_with("env:") {
        return Err(Invalid("use $ENV.NAME for environment variables"));
    }
    // jaq's lexer and parser recurse on nesting: bound it before they run.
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
    Query::from_term(&term, 0)
}

/// What a query produces: a place in the graph, which keeps merges and
/// cycle detection; a computed value; or nothing, from `select`.
enum Item {
    Node(Place),
    Data(Value),
    Empty,
}

fn expression_problem(body: &str, message: &str) -> ProblemKind {
    ProblemKind::Syntax(Syntax::Expression {
        body: body.into(),
        message: message.into(),
    })
}

impl Resolver<'_> {
    /// The node `body` evaluates to. Computed values become terminal nodes.
    pub(super) fn expression(
        &mut self,
        body: &str,
        at: Id,
    ) -> std::result::Result<Outcome<Id>, Cycle> {
        let root = Item::Node(Place::root(self.doc));
        let problem = match parse(body).and_then(|query| self.run(&query, &root)) {
            Ok(Item::Node(place)) => return Ok(Ok(place.id)),
            Ok(Item::Data(value)) => {
                let (origin, path) = self.graph.site(at);
                return Ok(Ok(self.graph.add(Expr::Terminal(value), origin, path)));
            }
            Ok(Item::Empty) => expression_problem(body, "expression produced no value"),
            Err(Failure::Cycle(cycle)) => return Err(cycle),
            Err(Failure::Reported(reported)) => return Ok(Err(reported)),
            Err(Missing | Failure::Unresolved) => ProblemKind::Unresolved {
                reference: body.into(),
            },
            Err(Invalid(message)) => expression_problem(body, message),
            Err(Failure::Exhausted(message)) => {
                return Ok(Err(self.exhausted(|resolver| {
                    resolver.report(at, expression_problem(body, message))
                })));
            }
        };
        Ok(Err(self.report(at, problem)))
    }

    fn materialize(&mut self, item: Item) -> Result<Value> {
        match item {
            Item::Node(place) => Ok(self.eval(place.id)??),
            Item::Data(v) => Ok(v),
            Item::Empty => Err(Invalid("expected one value")),
        }
    }

    fn value(&mut self, query: &Query, input: &Item) -> Result<Value> {
        let item = self.run(query, input)?;
        self.materialize(item)
    }

    /// The input as an owned value.
    fn input_value(&mut self, input: &Item) -> Result<Value> {
        let item = self.identity(input)?;
        self.materialize(item)
    }

    fn identity(&mut self, input: &Item) -> Result<Item> {
        Ok(match input {
            Item::Node(place) => Item::Node(place.clone()),
            Item::Data(value) => {
                self.budget.reserve_copy(value)?;
                Item::Data(value.clone())
            }
            Item::Empty => Item::Empty,
        })
    }

    fn run(&mut self, query: &Query, input: &Item) -> Result<Item> {
        self.budget.charge(1, 0)?;
        Ok(Item::Data(match query {
            Query::Identity => return self.identity(input),
            Query::Literal(value) => {
                self.budget.reserve_copy(value)?;
                value.clone()
            }
            Query::Env(name) => self.env_var(name, input)?,
            Query::Path(base, steps) => return self.path(base, steps, input),
            Query::Neg(arg) => {
                let v = self.value(arg, input)?;
                ops::math(&mut self.budget, Math::Sub, Value::Integer(0), v)?
            }
            Query::Pipe(a, b) => {
                let next = self.run(a, input)?;
                if matches!(next, Item::Empty) {
                    return Ok(Item::Empty);
                }
                return self.run(b, &next);
            }
            Query::Alt(a, b) => return self.alternative(a, b, input),
            Query::And(a, b) => {
                Value::Bool(truthy(&self.value(a, input)?) && truthy(&self.value(b, input)?))
            }
            Query::Or(a, b) => {
                Value::Bool(truthy(&self.value(a, input)?) || truthy(&self.value(b, input)?))
            }
            Query::Math(op, a, b) => {
                let left = self.value(a, input)?;
                let right = self.value(b, input)?;
                ops::math(&mut self.budget, *op, left, right)?
            }
            Query::Cmp(op, a, b) => {
                let left = self.value(a, input)?;
                let right = self.value(b, input)?;
                Value::Bool(ops::compare(*op, &left, &right)?)
            }
            Query::If(branches, otherwise) => {
                for (condition, yes) in branches {
                    if truthy(&self.value(condition, input)?) {
                        return self.run(yes, input);
                    }
                }
                return match otherwise {
                    Some(no) => self.run(no, input),
                    None => self.identity(input),
                };
            }
            Query::Length => self.length(input)?,
            Query::ToNumber => match self.input_value(input)? {
                Value::String(s) => number(&s)?,
                v @ (Value::Integer(_) | Value::Unsigned(_) | Value::Float(_)) => v,
                _ => return Err(Invalid("tonumber expects a string or number")),
            },
            Query::Map(filter) => self.map(filter, input)?,
            Query::Select(filter) => {
                return if truthy(&self.value(filter, input)?) {
                    self.identity(input)
                } else {
                    Ok(Item::Empty)
                };
            }
            Query::Join(separator) => self.join(separator, input)?,
        }))
    }

    /// `a // b`. Only a lookup's absence falls through to `b`: a missing key
    /// deeper inside `a` is a mistake, not a default.
    fn alternative(&mut self, a: &Query, b: &Query, input: &Item) -> Result<Item> {
        let left = match self.run(a, input) {
            Err(Missing) if a.is_lookup() => Item::Empty,
            left => left?,
        };
        match left {
            Item::Empty => {}
            Item::Node(place) if self.container(place.id)? => return Ok(Item::Node(place)),
            item => {
                let v = self.materialize(item)?;
                if truthy(&v) {
                    return Ok(Item::Data(v));
                }
            }
        }
        self.run(b, input)
    }

    fn env_var(&mut self, name: &Query, input: &Item) -> Result<Value> {
        let Value::String(name) = self.value(name, input).map_err(Failure::pinned)? else {
            return Err(Invalid("expected an environment variable name"));
        };
        if name.is_empty() || name.contains(['\0', '=']) {
            return Err(Invalid("invalid environment variable name"));
        }
        let text = self
            .env
            .lookup(&name)
            .ok_or(Missing)?
            .into_string()
            .map_err(|_| Invalid("environment variable is not valid UTF-8"))?;
        self.budget.charge(1, text.len())?;
        Ok(Value::String(text))
    }

    fn path(&mut self, base: &Query, steps: &[Query], input: &Item) -> Result<Item> {
        let mut segs = Vec::with_capacity(steps.len());
        for step in steps {
            segs.push(match self.value(step, input).map_err(Failure::pinned)? {
                Value::String(key) => Seg::Key(key),
                Value::Integer(n) => Seg::Index(
                    usize::try_from(n).map_err(|_| Invalid("expected a nonnegative index"))?,
                ),
                _ => return Err(Invalid("expected a string key or integer index")),
            });
        }
        let computed;
        let start = if matches!(base, Query::Identity) {
            input
        } else {
            computed = self.run(base, input)?;
            &computed
        };
        match start {
            Item::Node(place) => match self.lookup(place, &segs)? {
                Lookup::Found(found) => Ok(Item::Node(found)),
                Lookup::Absent => Err(Missing),
                Lookup::WrongType => Err(Invalid("invalid index for value")),
            },
            Item::Data(value) => {
                let mut current = value;
                for step in segs {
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

    /// Counts a node's children without evaluating them.
    fn length(&mut self, input: &Item) -> Result<Value> {
        if let Item::Node(place) = input {
            let len = match self.shape(place.id)? {
                Shape::Array(items) => Some(items.len()),
                Shape::Object(fields) => Some(fields.len()),
                _ => None,
            };
            if let Some(n) = len {
                return Ok(Value::unsigned(n as u64));
            }
        }
        let value = self.input_value(input)?;
        ops::length(&value)
    }

    /// Maps a node's children as places, so unselected children are never
    /// evaluated.
    fn map(&mut self, filter: &Query, input: &Item) -> Result<Value> {
        let items: Vec<Item> = match input {
            Item::Node(place) => match self.shape(place.id)? {
                Shape::Array(ids) => ids
                    .iter()
                    .enumerate()
                    .map(|(index, &id)| Item::Node(place.child(id, Seg::Index(index))))
                    .collect(),
                Shape::Object(fields) => fields
                    .iter()
                    .map(|(key, &id)| Item::Node(place.child(id, Seg::Key(key.clone()))))
                    .collect(),
                Shape::Missing(error) => return Err(error.into()),
                Shape::Scalar => return Err(Invalid("map expects an array or object")),
            },
            _ => match self.input_value(input)? {
                Value::Array(items) => items.into_iter().map(Item::Data).collect(),
                Value::Object(fields) => fields.into_values().map(Item::Data).collect(),
                _ => return Err(Invalid("map expects an array or object")),
            },
        };
        let mut out = Vec::new();
        for item in items {
            let result = self.run(filter, &item)?;
            if !matches!(result, Item::Empty) {
                self.budget.charge(1, size_of::<Value>())?;
                out.push(self.materialize(result)?);
            }
        }
        Ok(Value::Array(out))
    }

    fn join(&mut self, separator: &Query, input: &Item) -> Result<Value> {
        let value = self.input_value(input)?;
        let Value::String(separator) = self.value(separator, input)? else {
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
            let prefix = if i == 0 { "" } else { &separator };
            self.budget.charge(1, prefix.len() + text.len())?;
            out.push_str(prefix);
            out.push_str(&text);
        }
        Ok(Value::String(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(ops::math(&mut budget, Math::Add, s.clone(), s).is_err());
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
    fn only_lookups_default() {
        for (body, lookup) in [
            (".a", true),
            (".a.b[.c]", true),
            ("$ENV.X", true),
            (".a | .b", true),
            (".a // .b", true),
            (".a // 1", false),
            ("(.a + 1) // .b", false),
            ("(.a).b", true),
            (".a * .b", false),
            ("(.a + 1).b", false),
            (".a | tonumber", false),
        ] {
            let Ok(query) = parse(body) else {
                panic!("{body} should parse")
            };
            assert_eq!(query.is_lookup(), lookup, "{body}");
        }
    }
}
