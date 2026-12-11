//! Bounded jq expressions over the final merged document.
//! A whole expression keeps its type. Templates accept scalar text.
//! Direct paths keep their graph identity so overrides can replace children.

mod error;
mod graph;
mod query;
mod report;
mod scan;

use std::collections::HashMap;
use std::ffi::OsString;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::{MergeOptions, Seg, Value};

pub use error::{Cycle, InterpError, Origin, Problem, ProblemKind, Problems, Syntax};
pub use scan::ScanError;

use graph::{Expr, Graph, Id, Node, Object, Part, Shape, Stack};
use report::{Outcome, Reported, Sink};

/// Where `${$ENV.NAME}` reads from. [`ProcessEnv`](crate::ProcessEnv) reads the
/// real environment.
pub trait Env {
    /// The variable, or `None` if it is unset. A value that is not UTF-8 is
    /// reported as an error, never treated as unset.
    fn lookup(&self, name: &str) -> Option<OsString>;
}

/// The most reference hops in one dependency chain. Every evaluation, target
/// or shape of a reference is a hop, so the count does not depend on which
/// end of a chain is resolved first.
const MAX_HOPS: usize = 256;
const DEPTH_LIMIT: &str = "dependency depth limit exceeded";
/// Every frame runs with at least this much stack left, enough for one
/// expression at the nesting limit; otherwise a new segment is allocated.
const STACK_RED_ZONE: usize = 256 * 1024;
const STACK_SEGMENT: usize = 4 * 1024 * 1024;

/// Inputs used to resolve references.
pub struct InterpolationOptions<'a> {
    /// Fallback document for paths absent from the output. A present value, including null, wins.
    pub context: Option<&'a Value>,
    /// Source for environment references. Values are always strings.
    pub env: &'a dyn Env,
}

impl Default for InterpolationOptions<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> InterpolationOptions<'a> {
    /// Read the process environment, with no context.
    pub fn new() -> Self {
        Self {
            context: None,
            env: &crate::ProcessEnv,
        }
    }

    /// Replace the context document.
    #[allow(clippy::return_self_not_must_use)] // `#[must_use]` on builders is a public-API choice
    pub fn with_context(self, context: Option<&'a Value>) -> Self {
        Self { context, ..self }
    }
}

/// Left-folds `configs` like [`merge`](crate::merge), then resolves references
/// against the result, looking up each complete path in it first, then in
/// `context`. Only the merged document is returned.
///
/// A whole-string reference merges as the value it names: an object merges
/// with an object on the other side; anything else replaces. Paths matched by
/// `merge_options.shallow` replace wholesale. An operand that is replaced is
/// never resolved, but a reference whose kind decides a merge must resolve.
///
/// Context values are resolved only when referenced. Environment values are
/// terminal. Invalid directives and reference problems are reported together;
/// cycles are reported alone.
pub fn merge_with_interpolation(
    configs: impl IntoIterator<Item = Value>,
    merge_options: &MergeOptions,
    options: &InterpolationOptions<'_>,
) -> Result<Value, InterpError> {
    let (graph, doc, context) =
        Graph::from_configs(configs, merge_options.shallow.as_ref(), options.context);
    let mut resolver = Resolver {
        env: options.env,
        budget: query::Budget::default(),
        graph,
        doc,
        context,
        shapes: HashMap::new(),
        targets: HashMap::new(),
        shaping: Vec::new(),
        values: HashMap::new(),
        visiting: Vec::new(),
        assumed: Vec::new(),
        reach: 0,
        hops: 0,
        exhausted: None,
        sink: Sink::default(),
    };
    let value = resolver.eval(doc).map_err(InterpError::Cycle)?;
    resolver.verify().map_err(InterpError::Cycle)?;
    resolver.sink.finish(value).map_err(InterpError::Problems)
}

/// Resolves every reference in `doc`.
///
/// Reports all unresolved and malformed references together; a cycle is
/// reported alone.
pub fn interpolate(doc: Value, options: &InterpolationOptions<'_>) -> Result<Value, InterpError> {
    merge_with_interpolation([doc], &MergeOptions::default(), options)
}

/// Resolves and caches graph nodes against the output and context roots.
struct Resolver<'a> {
    env: &'a dyn Env,
    budget: query::Budget,
    graph: Graph<'a>,
    doc: Id,
    context: Option<Id>,
    shapes: HashMap<Id, Measured<Shape>>,
    targets: HashMap<Id, Measured<Outcome<Id>>>,
    /// [`Stack::Shaping`], innermost last.
    shaping: Vec<Id>,
    values: HashMap<Id, Measured<Outcome<Value>>>,
    /// [`Stack::Visiting`], innermost last.
    visiting: Vec<Id>,
    /// Children assumed absent from nodes being shaped, checked at the end.
    assumed: Vec<(Id, Seg)>,
    /// The greatest height among what the current frame has read.
    reach: usize,
    /// Hops in progress.
    hops: usize,
    /// The one report of a spent budget, shared by every later failure.
    exhausted: Option<Reported>,
    sink: Sink,
}

/// A cached result and its height: the most hops in any chain it depends on.
type Measured<T> = (T, usize);

/// How a node gets its value.
enum Evaluated {
    Here(Outcome<Value>),
    /// A merge that is its right operand. That node is evaluated once the
    /// merge is off the stack, so the merge is not a hop in a cycle chain.
    Forward(Id),
}

impl Resolver<'_> {
    /// Runs `f`, the uncached work for `id`, as a frame and measures its
    /// height. Reports the depth limit, at height zero so the report is not
    /// repeated by what depends on it, when the frame would exceed it.
    fn frame<T>(
        &mut self,
        id: Id,
        f: impl FnOnce(&mut Self) -> Result<T, Cycle>,
    ) -> Result<Measured<Outcome<T>>, Cycle> {
        let hop = usize::from(matches!(
            self.graph.nodes[id].expr,
            Expr::WholeRef(_) | Expr::Template(_)
        ));
        if self.hops + hop > MAX_HOPS {
            return Ok((Err(self.limit_error(id, DEPTH_LIMIT)), 0));
        }
        let outer = std::mem::take(&mut self.reach);
        self.hops += hop;
        let result = stacker::maybe_grow(STACK_RED_ZONE, STACK_SEGMENT, || f(self));
        self.hops -= hop;
        let height = std::mem::replace(&mut self.reach, outer) + hop;
        let value = result?;
        if height > MAX_HOPS {
            return Ok((Err(self.limit_error(id, DEPTH_LIMIT)), 0));
        }
        self.reached(height);
        Ok((Ok(value), height))
    }

    /// Records a dependency of the current frame.
    fn reached(&mut self, height: usize) {
        self.reach = self.reach.max(height);
    }

    fn eval(&mut self, id: Id) -> Result<Outcome<Value>, Cycle> {
        if let Some((done, height)) = self.values.get(&id) {
            let height = *height;
            let copied = match done {
                Ok(value) => self.budget.reserve_copy(value).map(|()| Ok(value.clone())),
                Err(reported) => Ok(Err(*reported)),
            };
            self.reached(height);
            return Ok(copied.unwrap_or_else(|query::Exhausted(message)| {
                Err(self.exhausted(|resolver| {
                    let site = resolver.innermost_reference().unwrap_or(id);
                    resolver.limit_error(site, message)
                }))
            }));
        }
        let (value, height) = self.frame(id, |resolver| {
            match resolver.within(Stack::Visiting, id, |resolver| resolver.eval_uncached(id))? {
                Evaluated::Here(value) => Ok(value),
                Evaluated::Forward(over) => resolver.eval(over),
            }
        })?;
        let value = value.and_then(|value| value);
        self.values.insert(id, (value.clone(), height));
        Ok(value)
    }

    fn eval_uncached(&mut self, id: Id) -> Result<Evaluated, Cycle> {
        Ok(Evaluated::Here(match &self.graph.nodes[id].expr {
            Expr::Scalar(scalar) => Ok(scalar.value().clone()),
            Expr::Terminal(value) => Ok(value.clone()),
            Expr::WholeRef(body) => {
                let body = body.clone();
                match self.resolve_ref(id, &body)? {
                    Ok(target) => self.eval(target)?,
                    Err(reported) => Err(reported),
                }
            }
            Expr::Template(parts) => {
                let parts = Rc::clone(parts);
                self.expand(&parts, id)?.map(Value::String)
            }
            Expr::Array(items) => {
                let items = items.clone();
                self.eval_array(&items)?
            }
            Expr::Object(fields) => {
                let fields = fields.clone();
                self.eval_object(&fields)?
            }
            &Expr::Merge { over, .. } => match self.shape(id)? {
                Shape::Object(fields) => self.eval_object(&fields)?,
                Shape::Missing(reported) => Err(reported),
                Shape::Array(_) | Shape::Scalar => return Ok(Evaluated::Forward(over)),
            },
        }))
    }

    /// Evaluates every item, so that one failure does not hide another.
    fn eval_array(&mut self, items: &[Id]) -> Result<Outcome<Value>, Cycle> {
        let mut values = Vec::with_capacity(items.len());
        for &item in items {
            values.push(self.eval(item)?);
        }
        let values: Outcome<Vec<_>> = values.into_iter().collect();
        Ok(values.map(Value::Array))
    }

    /// Evaluates every field, so that one failure does not hide another.
    fn eval_object(&mut self, fields: &Object) -> Result<Outcome<Value>, Cycle> {
        let mut entries = Vec::with_capacity(fields.len());
        for (key, &field) in fields {
            entries.push(self.eval(field)?.map(|value| (key.clone(), value)));
        }
        let entries: Outcome<IndexMap<_, _>> = entries.into_iter().collect();
        Ok(entries.map(Value::Object))
    }

    /// Evaluate all parts for diagnostics. Never rescan the resulting text.
    fn expand(&mut self, parts: &[Part], at: Id) -> Result<Outcome<String>, Cycle> {
        let mut texts = Vec::with_capacity(parts.len());
        for part in parts {
            texts.push(match part {
                Part::Literal(literal) => Ok(literal.clone()),
                Part::Ref(body) => self.splice(body, at)?,
                Part::Malformed(error) => {
                    Err(self.report(at, ProblemKind::Syntax(error.clone().into())))
                }
            });
        }
        Ok(texts.into_iter().collect())
    }

    /// Embedded position: the referent is rendered as text.
    fn splice(&mut self, body: &str, at: Id) -> Result<Outcome<String>, Cycle> {
        let target = match self.expression(body, at)? {
            Ok(target) => target,
            Err(reported) => return Ok(Err(reported)),
        };
        Ok(self.eval(target)?.and_then(|value| {
            value.stringify().ok_or_else(|| {
                self.report(
                    at,
                    ProblemKind::NotStringifiable {
                        reference: body.to_owned(),
                        kind: value.kind(),
                    },
                )
            })
        }))
    }

    fn innermost_reference(&self) -> Option<Id> {
        self.shaping
            .iter()
            .chain(&self.visiting)
            .rev()
            .copied()
            .find(|&node| {
                matches!(
                    self.graph.nodes[node].expr,
                    Expr::WholeRef(_) | Expr::Template(_)
                )
            })
    }

    /// Reports a spent budget once; later failures share that report.
    fn exhausted(&mut self, report: impl FnOnce(&mut Self) -> Reported) -> Reported {
        if let Some(reported) = self.exhausted {
            return reported;
        }
        let reported = report(self);
        self.exhausted = Some(reported);
        reported
    }

    fn limit_error(&mut self, site: Id, message: &str) -> Reported {
        let body = match &self.graph.nodes[site].expr {
            Expr::WholeRef(body) => body.to_string(),
            Expr::Template(parts) => parts
                .iter()
                .find_map(|part| match part {
                    Part::Ref(body) => Some(body.to_string()),
                    _ => None,
                })
                .unwrap_or_default(),
            _ => "…".to_owned(),
        };
        self.report(
            site,
            ProblemKind::Syntax(Syntax::Expression {
                body,
                message: message.to_owned(),
            }),
        )
    }

    /// Records a problem with the string at node `at`.
    fn report(&mut self, at: Id, kind: ProblemKind) -> Reported {
        let Node { origin, path, .. } = &self.graph.nodes[at];
        self.sink.report(Problem {
            origin: *origin,
            path: path.clone(),
            kind,
        })
    }
}

fn child(path: &[Seg], seg: Seg) -> Vec<Seg> {
    let mut out = Vec::with_capacity(path.len() + 1);
    out.extend_from_slice(path);
    out.push(seg);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(entries: &[(&str, Value)]) -> Value {
        Value::Object(
            entries
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    fn text(s: &str) -> Value {
        Value::String(s.to_owned())
    }

    fn failure(doc: Value) -> String {
        interpolate(doc, &InterpolationOptions::new())
            .expect_err("should fail")
            .to_string()
    }

    #[test]
    fn a_failure_found_while_shaping_is_not_reported_again() {
        let b = ("b", text("${.t[.x]}"));
        let x = ("x", text("${.missing}"));
        let a = ("a", text("${.x.k}"));
        // Only `a` reads through `x`, which shapes it before it is evaluated.
        assert_eq!(
            failure(object(&[a, b.clone(), x.clone()])),
            "unresolved reference\n  --> x: `.missing`\n  --> a: `.x.k`"
        );
        assert_eq!(
            failure(object(&[b, x])),
            "unresolved reference\n  --> x: `.missing`"
        );
    }

    #[test]
    fn a_container_reports_every_failing_child() {
        let children = || [("a", text("${.one}")), ("b", text("x${.two}"))];
        let list = Value::Array(children().map(|(_, value)| value).to_vec());
        for container in [object(&children()), list] {
            let report = failure(object(&[("c", container), ("copy", text("n=${.c}"))]));
            assert!(report.contains("`.one`"), "{report}");
            assert!(report.contains("`.two`"), "{report}");
            // Embedding the failed container adds nothing.
            assert_eq!(report.lines().count(), 3, "{report}");
        }
    }
}
