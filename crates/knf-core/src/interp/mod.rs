//! Bounded jq expressions over the final merged document.
//! A whole expression keeps its type. Templates accept scalar text.
//! Direct paths keep their graph identity so overrides can replace children.

mod error;
mod graph;
mod query;
mod report;
mod scan;

use std::collections::HashMap;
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
    /// The variable, or `None` if it is unset.
    fn lookup(&self, name: &str) -> Option<String>;
}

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
        sink: Sink::default(),
    };
    let value = resolver.eval(doc).map_err(InterpError::Cycle)?;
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
    shapes: HashMap<Id, Shape>,
    targets: HashMap<Id, Outcome<Id>>,
    /// [`Stack::Shaping`], innermost last.
    shaping: Vec<Id>,
    values: HashMap<Id, Outcome<Value>>,
    /// [`Stack::Visiting`], innermost last.
    visiting: Vec<Id>,
    sink: Sink,
}

/// How a node gets its value.
enum Evaluated {
    Here(Outcome<Value>),
    /// A merge that is its right operand. That node is evaluated once the
    /// merge is off the stack, so the merge is not a hop in a cycle chain.
    Forward(Id),
}

impl Resolver<'_> {
    fn dependency_limit(&self) -> bool {
        self.visiting.len() + self.shaping.len() >= 96
            && self.visiting.iter().chain(&self.shaping).any(|&id| {
                matches!(
                    self.graph.nodes[id].expr,
                    Expr::WholeRef(_) | Expr::Template(_)
                )
            })
    }

    fn eval(&mut self, id: Id) -> Result<Outcome<Value>, Cycle> {
        if let Some(done) = self.values.get(&id) {
            if let Ok(value) = done
                && let Err(message) = self.budget.reserve_copy(value)
            {
                return Ok(Err(self.limit_error(id, message)));
            }
            return Ok(done.clone());
        }
        if self.dependency_limit() {
            return Ok(Err(self.limit_error(id, "dependency depth limit exceeded")));
        }
        let value = match self.within(Stack::Visiting, id, |resolver| resolver.eval_uncached(id))? {
            Evaluated::Here(value) => value,
            Evaluated::Forward(over) => self.eval(over)?,
        };
        if matches!(
            self.graph.nodes[id].expr,
            Expr::WholeRef(_) | Expr::Template(_)
        ) && let Ok(v) = &value
            && let Err(message) = self.budget.reserve_copy(v)
        {
            return Ok(Err(self.limit_error(id, message)));
        }
        self.values.insert(id, value.clone());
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

    fn limit_error(&mut self, id: Id, message: &str) -> Reported {
        let site = self
            .shaping
            .iter()
            .chain(&self.visiting)
            .rev()
            .copied()
            .find(|&node| matches!(self.graph.nodes[node].expr, Expr::WholeRef(_)))
            .unwrap_or(id);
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
