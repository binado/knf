# Your first configuration

## Install knf

Choose one installation method. With Python 3.11 or newer, this installs
both the command and the Python module.

```bash
pip install pyknf
```

With Rust 1.88 or newer, install the command through Cargo.

```bash
cargo install knf-cli
```

For YAML output, the Python wheels include support by default. With Cargo,
use `cargo install knf-cli --features yaml` and Rust 1.89 or newer.

Check your installation with `knf --version`.

## Create two files

In an empty directory, save these defaults as `base.toml`.

```toml
[worker]
threads = 2
retries = 3
```

In the same directory, save the production change as `prod.toml`.

```toml
[worker]
threads = 8
```

## Merge the files

Run the command after the `$` prompt. The lines below it show the output.

```console
$ knf base.toml prod.toml
[worker]
threads = 8
retries = 3
```

Both files set `worker.threads`, so the later value wins. Only the first file
sets `worker.retries`, so the worker keeps its three retries.

## Try a change for one run

A dot separates the table name from the field name. Use `-c` to set that field
after knf has read both files.

```console
$ knf base.toml prod.toml -c worker.retries=5
[worker]
threads = 8
retries = 5
```

Run the first command again and you'll see three retries. To keep the new
configuration, redirect the output to a new file.

```bash
knf base.toml prod.toml -c worker.retries=5 > merged.toml
```

Keep `base.toml` and `prod.toml` for the next chapters.
