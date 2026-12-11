//! Run the knf command line from a Rust program.
//!
//! [`run_from`] accepts the same arguments as the executable, including
//! the program name. It writes to the standard streams and returns the
//! exit status.
//!
//! ```
//! let status = knf_cli::run_from(["knf", "-c", "worker.threads=8", "--to", "json"]);
//! assert_eq!(status, 0);
//! ```
//!
//! See the [command-line guide](https://binado.github.io/knf/cli.html) for
//! flags and examples. To work with the merged value directly, use
//! [`knf_convert::load_configs`] and [`knf::merge_configs`].

mod cli;
mod explain;

use std::ffi::OsString;
use std::io::Write;
use std::path::absolute;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Context;
use knf::{InterpolationOptions, MergeOptions, merge_configs};
use knf_convert::{Configs, Emit, InputFormat, Layout, LoadOptions, Policy, load_configs};

use cli::{Cli, Exec, Invocation};
use explain::explain_load;

static RUNNING_CHILDREN: AtomicUsize = AtomicUsize::new(0);

/// Whether the standalone signal handler should let an `--exec` run finish.
#[doc(hidden)]
pub fn child_running() -> bool {
    RUNNING_CHILDREN.load(Ordering::SeqCst) != 0
}

/// Runs the command line over `args`, whose first item is the program name.
///
/// Prints to stdout and stderr and returns the command's exit status.
pub fn run_from<I, T>(args: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let invocation = match Cli::parse_command(args.into_iter().map(Into::into)) {
        Ok(invocation) => invocation,
        Err(err) => {
            let _ = err.print();
            return err.exit_code();
        }
    };

    match run(invocation) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err}");
            for cause in err.chain().skip(1) {
                eprintln!("  caused by: {cause}");
            }
            1
        }
    }
}

fn run(invocation: Invocation) -> anyhow::Result<i32> {
    let Invocation { cli, to, exec } = invocation;
    if cli.dry_run {
        use std::fmt::Write;

        let mut text = String::from(
            "[dry run] Skipped merging configs in this order (lowest to highest precedence):\n",
        );
        let files = cli.files.iter().map(|path| path.to_string_lossy());
        let assignments = cli
            .set
            .iter()
            .map(|assignment| assignment.original.as_str().into());
        for (index, source) in files.chain(assignments).enumerate() {
            writeln!(text, "{}. {source}", index + 1).expect("writing to a String cannot fail");
        }
        write_stdout(&text)?;
        return Ok(0);
    }

    let opts = MergeOptions {
        shallow: cli.shallow.clone(),
    };
    let (text, inputs) = run_pipeline(&cli, to, &opts)?;
    if let Some(exec) = exec {
        let format = exec.format.unwrap_or(inputs);
        run_child(&exec, &text, format)
    } else {
        write_stdout(&text)?;
        Ok(0)
    }
}

/// The emitted document, and the format of the inputs.
fn run_pipeline(
    cli: &Cli,
    to: Option<Emit>,
    opts: &MergeOptions,
) -> anyhow::Result<(String, InputFormat)> {
    let Configs {
        format,
        mut values,
        context,
    } = load_configs(
        &cli.files,
        LoadOptions {
            context: cli.with.as_deref(),
            fallback: cli
                .to
                .map(|format| format.input_format().unwrap_or(InputFormat::Json)),
        },
    )
    .map_err(explain_load)?;
    let parse_inline = |text| format.parse_inline(text);
    for assignment in &cli.set {
        values.push(assignment.leaf.clone().map_leaf(parse_inline).into());
    }
    let interpolation = cli
        .interpolate
        .then(|| InterpolationOptions::new(&parse_inline).with_context(context.as_ref()));
    let merged = merge_configs(values, opts, interpolation)
        .map_err(|err| explain::explain_interp(err, cli.with.as_deref()))?;
    let emit = to.unwrap_or_else(|| Emit::matching(format, Layout::pretty(!cli.compact)));
    let converted = emit.emit(&merged, Policy::strict(cli.strict))?;
    if converted.lossy {
        eprintln!("warning: conversion was lossy; rerun with --strict to find the affected keys");
    }
    Ok((converted.value, format))
}

fn run_child(exec: &Exec, text: &str, format: InputFormat) -> anyhow::Result<i32> {
    let Exec { program, args, .. } = exec;
    let mut snapshot = tempfile::Builder::new()
        .prefix("knf-")
        .suffix(&format!(".{}", format.extension()))
        .tempfile()
        .context("creating configuration snapshot")?;
    snapshot
        .write_all(text.as_bytes())
        .context("writing configuration snapshot")?;
    let path = absolute(snapshot.path()).context("resolving configuration snapshot path")?;
    RUNNING_CHILDREN.fetch_add(1, Ordering::SeqCst);
    // `Debug` quotes and escapes the program path in the error text.
    #[allow(clippy::unnecessary_debug_formatting)]
    let status = Command::new(program)
        .args(args)
        .env("KNF_CONFIG_PATH", path)
        .status()
        .with_context(|| format!("running {program:?}"));
    drop(snapshot);
    RUNNING_CHILDREN.fetch_sub(1, Ordering::SeqCst);
    let status = status?;
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return Ok(128 + signal);
    }
    Ok(status.code().unwrap_or(1))
}

/// Writes to stdout, ignoring `BrokenPipe` (e.g. `knf big.json | head`).
fn write_stdout(text: &str) -> anyhow::Result<()> {
    match std::io::stdout().write_all(text.as_bytes()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(e).context("writing to stdout"),
    }
}
