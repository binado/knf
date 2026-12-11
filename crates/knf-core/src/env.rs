//! Process environment adapter.

use std::ffi::OsString;

use crate::Env;

/// [`Env`] implementation backed by `std::env::var_os`.
pub struct ProcessEnv;

impl Env for ProcessEnv {
    fn lookup(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }
}
