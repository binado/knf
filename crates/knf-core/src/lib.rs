//! Ordered configuration values, layered merging, and reference resolution.
//!
//! Use [`merge`] when you already have [`Value`]s. Later layers override earlier
//! ones. Objects combine field by field, while arrays and scalars replace.
//!
//! ```
//! use knf::{MergeOptions, Value, merge};
//!
//! let base = Value::Object([
//!     ("threads".into(), Value::Integer(2)),
//!     ("retries".into(), Value::Integer(3)),
//! ].into());
//! let prod = Value::Object([("threads".into(), Value::Integer(8))].into());
//! let Value::Object(worker) = merge([base, prod], &MergeOptions::default()) else {
//!     unreachable!()
//! };
//! assert_eq!(worker["threads"], Value::Integer(8));
//! assert_eq!(worker["retries"], Value::Integer(3));
//! ```
//!
//! For references such as `${.defaults}`, pass all layers to [`merge_configs`]
//! with [`InterpolationOptions`]. This lets a later layer override individual
//! fields of a referenced table. See the [guide](https://binado.github.io/knf/interpolation.html)
//! for an example or [knf-convert](https://docs.rs/knf-convert/) to load files.

mod env;
pub mod glob;
mod inline;
mod interp;
mod merge;
mod path;
mod value;

pub use env::ProcessEnv;
pub use inline::PathLeaf;
pub use interp::{
    Cycle, Env, InterpError, InterpolationOptions, Origin, Problem, ProblemKind, Problems,
    ScanError, Syntax, interpolate, merge_with_interpolation,
};
#[allow(deprecated)]
pub use merge::merge_layers;
pub use merge::{MergeOptions, merge, merge_configs, merge_into};
pub use path::{KeyPath, PathError, RefPath, RefPathError, Seg, render_path};
pub use toml_datetime::Datetime;
pub use value::{Unsigned, Value, ValueKind};
