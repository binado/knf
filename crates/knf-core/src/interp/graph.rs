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

pub(super) enum Lookup<T> {
    Found(T),
    Absent,
    WrongType,
}

/// A node and the document path that reached it. Context fallback looks up
/// the whole path, however the node was reached.
#[derive(Clone)]
pub(super) struct Place {
    pub id: Id,
    path: Vec<Seg>,
}

impl Place {
    pub(super) fn root(id: Id) -> Self {
        Self {
            id,
            path: Vec::new(),
        }
    }

    pub(super) fn child(&self, id: Id, seg: Seg) -> Self {
        Self {
            id,
            path: child(&self.path, seg),
        }
    }

    fn descend(&self, id: Id, path: &[Seg]) -> Self {
        Self {
            id,
            path: [self.path.as_slice(), path].concat(),
        }
    }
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
        if let Some(&(target, height)) = self.targets.get(&id) {
            self.reached(height);
            return Ok(target);
        }
        let (target, height) = self.frame(id, |resolver| {
            resolver.within(Stack::Shaping, id, |resolver| resolver.expression(body, id))
        })?;
        let target = target.and_then(|target| target);
        self.targets.insert(id, (target, height));
        Ok(target)
    }

    pub(super) fn shape(&mut self, id: Id) -> Result<Shape, Cycle> {
        if let Some((shape, height)) = self.shapes.get(&id) {
            let (shape, height) = (shape.clone(), *height);
            self.reached(height);
            return Ok(shape);
        }
        let (shape, height) = self.frame(id, |resolver| resolver.shape_uncached(id))?;
        let shape = shape.unwrap_or_else(Shape::Missing);
        self.shapes.insert(id, (shape.clone(), height));
        Ok(shape)
    }

    fn shape_uncached(&mut self, id: Id) -> Result<Shape, Cycle> {
        Ok(match &self.graph.nodes[id].expr {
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
        })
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

    /// Looks up `path` below `place`, then the whole path in the context.
    /// Context can supply a complete path even when a prefix is a scalar in output.
    pub(super) fn lookup(&mut self, place: &Place, path: &[Seg]) -> Result<Lookup<Place>, Cycle> {
        let mut found = self.walk(place.id, path)?;
        if !matches!(found, Lookup::Found(_))
            && let Some(context) = self.context
        {
            let full = [place.path.as_slice(), path].concat();
            match self.walk(context, &full)? {
                Lookup::Absent => {}
                other => found = other,
            }
        }
        Ok(match found {
            Lookup::Found(id) => Lookup::Found(place.descend(id, path)),
            Lookup::Absent => Lookup::Absent,
            Lookup::WrongType => Lookup::WrongType,
        })
    }

    fn walk(&mut self, mut id: Id, path: &[Seg]) -> Result<Lookup<Id>, Cycle> {
        for seg in path {
            match self.step(id, seg)? {
                Lookup::Found(next) => id = next,
                other => return Ok(other),
            }
        }
        Ok(Lookup::Found(id))
    }

    /// The child of `id` at `seg`. While a node's structure is being decided,
    /// the child comes from the operands that decide it. If they are not yet
    /// decided either, the child is assumed absent, and [`Self::verify`]
    /// checks the assumption once everything is resolved.
    fn step(&mut self, id: Id, seg: &Seg) -> Result<Lookup<Id>, Cycle> {
        if self.shaping.contains(&id) {
            if let Some(found) = self.step_shaping(id, seg)? {
                return Ok(found);
            }
            self.assumed.push((id, seg.clone()));
            return Ok(Lookup::Absent);
        }
        Ok(match (self.shape(id)?, seg) {
            (Shape::Object(fields), Seg::Key(key)) => fields.get(key).copied().into(),
            (Shape::Array(items), Seg::Index(index)) => items.get(*index).copied().into(),
            (Shape::Missing(_), _) => Lookup::Absent,
            (Shape::Scalar, _)
                if !matches!(self.graph.nodes[id].expr, Expr::Template(_))
                    && matches!(self.eval(id)?, Ok(Value::Null) | Err(_)) =>
            {
                Lookup::Absent
            }
            _ => Lookup::WrongType,
        })
    }

    /// [`Self::step`] into a node on the shaping stack, or `None` while that is undecided.
    fn step_shaping(&mut self, id: Id, seg: &Seg) -> Result<Option<Lookup<Id>>, Cycle> {
        match self.graph.nodes[id].expr {
            Expr::WholeRef(_) => match self.targets.get(&id) {
                Some(&(Ok(target), _)) => self.step(target, seg).map(Some),
                Some(&(Err(_), _)) => Ok(Some(Lookup::Absent)),
                None => Ok(None),
            },
            Expr::Merge { base, over } => {
                let Some(over_object) = self.decided_object(over)? else {
                    return Ok(None);
                };
                let from_over = self.step(over, seg)?;
                if !over_object {
                    return Ok(Some(from_over));
                }
                let Some(base_object) = self.decided_object(base)? else {
                    return Ok(None);
                };
                if !base_object {
                    return Ok(Some(from_over));
                }
                // The child `overlay` will create; `combine` returns the same node.
                Ok(Some(match (self.step(base, seg)?, from_over) {
                    (Lookup::Found(b), Lookup::Found(o)) => {
                        let (origin, path) = self.graph.site(id);
                        Lookup::Found(self.graph.combine(b, o, origin, child(&path, seg.clone())))
                    }
                    (found @ Lookup::Found(_), _) | (_, found @ Lookup::Found(_)) => found,
                    (other, _) => other,
                }))
            }
            _ => self.step(id, seg).map(Some),
        }
    }

    /// Whether `id` merges as an object, or `None` while that is undecided.
    fn decided_object(&mut self, id: Id) -> Result<Option<bool>, Cycle> {
        if self.shaping.contains(&id) {
            match self.graph.nodes[id].expr {
                Expr::Merge { over, .. } => return self.decided_object(over),
                Expr::WholeRef(_) => {
                    return match self.targets.get(&id) {
                        Some(&(Ok(target), _)) => self.decided_object(target),
                        Some(&(Err(_), _)) => Ok(Some(false)),
                        None => Ok(None),
                    };
                }
                _ => {}
            }
        }
        Ok(Some(matches!(self.shape(id)?, Shape::Object(_))))
    }

    /// Checks every child assumed absent while its parent was undecided. A
    /// parent that resolved with that child depended on itself.
    pub(super) fn verify(&mut self) -> Result<(), Cycle> {
        for (id, seg) in std::mem::take(&mut self.assumed) {
            let present = match (self.shape(id)?, &seg) {
                (Shape::Object(fields), Seg::Key(key)) => fields.contains_key(key),
                (Shape::Array(items), Seg::Index(index)) => *index < items.len(),
                _ => false,
            };
            if present {
                let path = self.graph.nodes[id].path.clone();
                return Err(Cycle::new(vec![path.clone(), child(&path, seg)]));
            }
        }
        Ok(())
    }
}

impl From<Option<Id>> for Lookup<Id> {
    fn from(child: Option<Id>) -> Self {
        child.map_or(Self::Absent, Self::Found)
    }
}
