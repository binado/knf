//! Configs as an expression graph. A merge whose operands may be references is
//! decided on demand, against the final document.

use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::glob::KeyGlobPattern;
use crate::merge::shallow_at;
use crate::{Seg, Value};

use super::report::{Outcome, Reported};
use super::scan::{Piece, ScanError, Scanned, scan};
use super::{Cycle, Origin, Resolver, child};
use scalar::{Container, Scalar};

pub(super) type Id = usize;

/// An object's fields in order.
pub(super) type Object = IndexMap<String, Id>;

/// An object's fields, shared between caches.
pub(super) type Fields = Rc<Object>;

mod scalar {
    use indexmap::IndexMap;

    use crate::Value;

    /// A value with no children.
    pub(in super::super) struct Scalar(Value);

    /// The contents of a value that is not a [`Scalar`].
    pub(in super::super) enum Container {
        Array(Vec<Value>),
        Object(IndexMap<String, Value>),
    }

    impl Scalar {
        pub(in super::super) fn value(&self) -> &Value {
            &self.0
        }
    }

    impl From<String> for Scalar {
        fn from(text: String) -> Self {
            Self(Value::String(text))
        }
    }

    impl TryFrom<Value> for Scalar {
        type Error = Container;

        fn try_from(value: Value) -> Result<Self, Self::Error> {
            match value {
                Value::Array(items) => Err(Container::Array(items)),
                Value::Object(fields) => Err(Container::Object(fields)),
                value @ (Value::Null
                | Value::Bool(_)
                | Value::Integer(_)
                | Value::Unsigned(_)
                | Value::Float(_)
                | Value::String(_)
                | Value::Datetime(_)) => Ok(Self(value)),
            }
        }
    }
}

/// One span of a parsed string.
pub(super) enum Part {
    Literal(String),
    Ref(Body),
    Malformed(ScanError),
}

pub(super) type Body = Rc<str>;

fn parts(pieces: Vec<Piece<'_>>) -> Rc<[Part]> {
    pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Literal(text) => Part::Literal(text.to_owned()),
            Piece::Ref(body) => Part::Ref(body.into()),
            Piece::Malformed(error) => Part::Malformed(error),
        })
        .collect()
}

fn string_expr(text: &str) -> Expr {
    match scan(text) {
        Scanned::Plain(text) => Expr::Scalar(text.into_owned().into()),
        Scanned::Whole(body) => Expr::WholeRef(body.into()),
        Scanned::Template(pieces) => Expr::Template(parts(pieces)),
    }
}

pub(super) enum Expr {
    /// A config value with no references and no children.
    Scalar(Scalar),
    /// A string that is one reference: it takes the referent's value.
    WholeRef(Body),
    /// A string with references among text.
    Template(Rc<[Part]>),
    /// A computed value and its children are never scanned again.
    Terminal(Value),
    Object(Object),
    Array(Vec<Id>),
    /// `over` merged onto `base` at this node's path.
    Merge {
        base: Id,
        over: Id,
    },
}

pub(super) struct Node {
    pub expr: Expr,
    /// The tree it was written in; derived nodes inherit their creator's.
    pub origin: Origin,
    /// Where the expression was written, or where a merge lands.
    pub path: Vec<Seg>,
}

pub(super) enum Lookup {
    Found(Id),
    Absent,
    WrongType,
}

/// Which in-progress chain a node joins; re-entering one is a cycle.
#[derive(Clone, Copy)]
pub(super) enum Stack {
    /// Nodes being evaluated.
    Visiting,
    /// Nodes whose structure or target is being decided.
    Shaping,
}

/// A node's structure after following references and merges.
#[derive(Clone)]
pub(super) enum Shape {
    Object(Fields),
    Array(Rc<[Id]>),
    Scalar,
    /// A reference that failed to resolve.
    Missing(Reported),
}

/// What a node is before anything is resolved.
#[derive(PartialEq)]
enum Hint {
    Object,
    Other,
    Unknown,
}

/// Builds the initial graph and appends derived nodes as resolution proceeds.
pub(super) struct Graph<'a> {
    shallow: Option<&'a KeyGlobPattern>,
    pub nodes: Vec<Node>,
    merges: HashMap<(Id, Id, Vec<Seg>), Id>,
}

impl<'a> Graph<'a> {
    pub(super) fn from_configs(
        configs: impl IntoIterator<Item = Value>,
        shallow: Option<&'a KeyGlobPattern>,
        context: Option<&Value>,
    ) -> (Self, Id, Option<Id>) {
        let mut graph = Self {
            shallow,
            nodes: Vec::new(),
            merges: HashMap::new(),
        };
        let mut doc = graph.add(Expr::Object(Object::new()), Origin::Output, Vec::new());
        for config in configs {
            let config = graph.build(config, Origin::Output, Vec::new());
            doc = graph.combine(doc, config, Origin::Output, Vec::new());
        }
        let context = context.map(|value| graph.build(value.clone(), Origin::Context, Vec::new()));
        (graph, doc, context)
    }

    pub(super) fn add(&mut self, expr: Expr, origin: Origin, path: Vec<Seg>) -> Id {
        self.nodes.push(Node { expr, origin, path });
        self.nodes.len() - 1
    }

    /// Where a node derived from `id` is reported to be.
    pub(super) fn site(&self, id: Id) -> (Origin, Vec<Seg>) {
        let node = &self.nodes[id];
        (node.origin, node.path.clone())
    }

    /// Converts a config value into nodes, parsing each string once.
    fn build(&mut self, value: Value, origin: Origin, path: Vec<Seg>) -> Id {
        let expr = match value {
            Value::String(text) => string_expr(&text),
            value => match Scalar::try_from(value) {
                Ok(scalar) => Expr::Scalar(scalar),
                Err(Container::Array(items)) => Expr::Array(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| {
                            self.build(item, origin, child(&path, Seg::Index(index)))
                        })
                        .collect(),
                ),
                Err(Container::Object(fields)) => Expr::Object(
                    fields
                        .into_iter()
                        .map(|(key, value)| {
                            let id = self.build(value, origin, child(&path, Seg::Key(key.clone())));
                            (key, id)
                        })
                        .collect(),
                ),
            },
        };
        self.add(expr, origin, path)
    }

    fn hint(&self, id: Id) -> Hint {
        match &self.nodes[id].expr {
            Expr::Object(_) => Hint::Object,
            Expr::Terminal(value) if value.as_object().is_some() => Hint::Object,
            Expr::Array(_) | Expr::Scalar(_) | Expr::Template(_) | Expr::Terminal(_) => Hint::Other,
            Expr::WholeRef(_) => Hint::Unknown,
            Expr::Merge { over, .. } => match self.hint(*over) {
                Hint::Object => Hint::Object,
                _ => Hint::Unknown,
            },
        }
    }

    /// Merges `over` onto `base` at `dest`, deciding now whenever a kind is
    /// known. A replaced operand is never resolved.
    fn combine(&mut self, base: Id, over: Id, origin: Origin, dest: Vec<Seg>) -> Id {
        if shallow_at(self.shallow, &dest)
            || self.hint(over) == Hint::Other
            || self.hint(base) == Hint::Other
        {
            return over;
        }
        let key = (base, over, dest);
        if let Some(&id) = self.merges.get(&key) {
            return id;
        }
        let id = self.add(Expr::Merge { base, over }, origin, key.2.clone());
        self.merges.insert(key, id);
        id
    }
}

impl Resolver<'_> {
    /// Runs `f` with `id` on `stack`, or reports the cycle if it is already there.
    pub(super) fn within<T>(
        &mut self,
        stack: Stack,
        id: Id,
        f: impl FnOnce(&mut Self) -> Result<T, Cycle>,
    ) -> Result<T, Cycle> {
        if let Some(start) = self.stack(stack).iter().position(|&seen| seen == id) {
            let hops = self.stack(stack)[start..].to_vec();
            let chain = hops
                .into_iter()
                .chain([id])
                .map(|seen| self.graph.nodes[seen].path.clone())
                .collect();
            return Err(Cycle::new(chain));
        }
        self.stack(stack).push(id);
        let result = f(self);
        self.stack(stack).pop();
        result
    }

    fn stack(&mut self, stack: Stack) -> &mut Vec<Id> {
        match stack {
            Stack::Visiting => &mut self.visiting,
            Stack::Shaping => &mut self.shaping,
        }
    }

    /// The node a whole-string reference at `id` names. Computed values
    /// become terminal nodes.
    pub(super) fn resolve_ref(&mut self, id: Id, body: &Body) -> Result<Outcome<Id>, Cycle> {
        if let Some(&target) = self.targets.get(&id) {
            return Ok(target);
        }
        let target = self.within(Stack::Shaping, id, |resolver| resolver.expression(body, id))?;
        self.targets.insert(id, target);
        Ok(target)
    }

    pub(super) fn shape(&mut self, id: Id) -> Result<Shape, Cycle> {
        if let Some(shape) = self.shapes.get(&id) {
            return Ok(shape.clone());
        }
        if self.dependency_limit() {
            return Ok(Shape::Missing(
                self.limit_error(id, "dependency depth limit exceeded"),
            ));
        }
        let shape = match &self.graph.nodes[id].expr {
            Expr::Scalar(_) | Expr::Template(_) => Shape::Scalar,
            Expr::WholeRef(body) => {
                let body = body.clone();
                match self.resolve_ref(id, &body)? {
                    // Aliases can chain back to themselves.
                    Ok(target) => {
                        self.within(Stack::Shaping, id, |resolver| resolver.shape(target))?
                    }
                    Err(reported) => Shape::Missing(reported),
                }
            }
            Expr::Terminal(value) => {
                let value = value.clone();
                self.terminal_shape(id, value)
            }
            Expr::Array(items) => Shape::Array(items.as_slice().into()),
            Expr::Object(fields) => Shape::Object(Rc::new(fields.clone())),
            &Expr::Merge { base, over } => self.within(Stack::Shaping, id, |resolver| {
                resolver.merge_shape(id, base, over)
            })?,
        };
        self.shapes.insert(id, shape.clone());
        Ok(shape)
    }

    fn terminal_shape(&mut self, id: Id, value: Value) -> Shape {
        let (origin, path) = self.graph.site(id);
        let mut terminal = |item, seg| {
            self.graph
                .add(Expr::Terminal(item), origin, child(&path, seg))
        };
        match value {
            Value::Array(items) => Shape::Array(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| terminal(item, Seg::Index(index)))
                    .collect(),
            ),
            Value::Object(map) => Shape::Object(Rc::new(
                map.into_iter()
                    .map(|(key, item)| {
                        let id = terminal(item, Seg::Key(key.clone()));
                        (key, id)
                    })
                    .collect(),
            )),
            _ => Shape::Scalar,
        }
    }

    /// Right operand first: only an object there needs the left one.
    fn merge_shape(&mut self, id: Id, base: Id, over: Id) -> Result<Shape, Cycle> {
        let over_shape = self.shape(over)?;
        let Shape::Object(over_fields) = &over_shape else {
            return Ok(over_shape);
        };
        let Shape::Object(base_fields) = self.shape(base)? else {
            return Ok(over_shape);
        };
        let (origin, path) = self.graph.site(id);
        let over_fields = Object::clone(over_fields);
        let fields = self.overlay(Rc::unwrap_or_clone(base_fields), over_fields, origin, &path);
        Ok(Shape::Object(Rc::new(fields)))
    }

    fn overlay(&mut self, mut base: Object, over: Object, origin: Origin, dest: &[Seg]) -> Object {
        for (key, value) in over {
            if let Some(slot) = base.get_mut(&key) {
                *slot = self
                    .graph
                    .combine(*slot, value, origin, child(dest, Seg::Key(key)));
            } else {
                base.insert(key, value);
            }
        }
        base
    }

    /// Context can supply a complete path even when a prefix is a scalar in output.
    pub(super) fn lookup(&mut self, start: Id, path: &[Seg]) -> Result<Lookup, Cycle> {
        let output = self.walk(start, path)?;
        if start == self.doc
            && !matches!(output, Lookup::Found(_))
            && let Some(context) = self.context
        {
            match self.walk(context, path)? {
                Lookup::Absent => {}
                found => return Ok(found),
            }
        }
        Ok(output)
    }

    fn walk(&mut self, mut id: Id, path: &[Seg]) -> Result<Lookup, Cycle> {
        for seg in path {
            let child = if self.shaping.contains(&id) {
                self.explicit(id, seg)
            } else {
                match (self.shape(id)?, seg) {
                    (Shape::Object(fields), Seg::Key(key)) => fields.get(key).copied(),
                    (Shape::Array(items), Seg::Index(index)) => items.get(*index).copied(),
                    (Shape::Missing(_), _) => None,
                    (Shape::Scalar, _) if matches!(self.eval(id)?, Ok(Value::Null) | Err(_)) => {
                        None
                    }
                    _ => return Ok(Lookup::WrongType),
                }
            };
            let Some(next) = child else {
                return Ok(Lookup::Absent);
            };
            id = next;
        }
        Ok(Lookup::Found(id))
    }

    /// While its structure is being decided, a node exposes only the children
    /// written locally; anything else is absent from the output.
    fn explicit(&self, id: Id, seg: &Seg) -> Option<Id> {
        match (&self.graph.nodes[id].expr, seg) {
            (Expr::Object(fields), Seg::Key(key)) => fields.get(key).copied(),
            (&Expr::Merge { base, over }, _) => self.explicit(over, seg).or_else(|| {
                matches!(self.graph.nodes[over].expr, Expr::Object(_))
                    .then(|| self.explicit(base, seg))
                    .flatten()
            }),
            _ => None,
        }
    }
}
