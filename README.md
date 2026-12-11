# knf

Compose JSON or TOML configuration files and pass the result to any program.
Use knf from the command line, Python, or Rust.

```bash
knf base.toml prod.toml > merged.toml
knf defaults.json overrides.json -c server.port=8080
knf base.toml pilot.toml -c seed=42 --exec -- python fit.py
```

[Read the guide](https://binado.github.io/knf/) · [CLI](https://binado.github.io/knf/cli.html) · [Python](https://binado.github.io/knf/python.html) · [Rust](https://binado.github.io/knf/rust.html)

## Installation

### Python

```bash
pip install pyknf
```

The wheels include the `knf` module and executable with YAML output support.
They cover CPython 3.11+ on Linux, macOS, and Windows (x86-64 and ARM64).

### Rust

```bash
cargo install knf-cli                  # the executable
cargo install knf-cli --features yaml  # with `--to yaml` (Rust 1.89+)
cargo add knf-core knf-convert         # Rust libraries
```

## Quick start

knf merges files from left to right. Use either JSON or TOML for all inputs.
In `base.toml`, let a worker inherit its settings from a shared table.

```toml
worker = "${.defaults}"

[defaults]
threads = 2
retries = 3
```

In `prod.toml`, give the worker more threads.

```toml
[worker]
threads = 8
```

Use `-i` to resolve references and `-c` to change the retry count for this run.

```console
$ knf base.toml prod.toml -i -c defaults.retries=5
[worker]
threads = 8
retries = 5

[defaults]
threads = 2
retries = 5
```

The worker keeps its own thread count and inherits the **final** retry count.
To replace the whole table and drop inherited settings, add `--shallow worker`.

With `-i` you can also compute `${.workers * .size}` or read a numeric port
with `${$ENV.PORT | tonumber}`. See the [jq subset and migration guide](docs/interpolation.md).

## How does knf compare with Rust’s `config` crate?

Both tools merge layers in order and combine nested tables by default.

- Choose [`config`](https://docs.rs/config/) when a Rust application needs to
  collect settings from files, environment variables, and custom sources and
  deserialize them into a typed struct.
- Choose **knf** when you want to build a configuration document you can
  inspect, save, or pass to another program. You can override individual
  fields of a referenced table, replace selected subtrees, and reject lossy
  format conversions with `--strict`.

## Build the documentation

Install [mdBook](https://rust-lang.github.io/mdBook/) with
`cargo install mdbook --locked`. Run `just serve` for a live preview,
`just book` to build the guide, or `just doc` to build the Rust API reference.

## License

MIT — see [LICENSE](LICENSE).
