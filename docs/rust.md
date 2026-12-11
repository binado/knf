# Rust

Use `knf-convert` to read and write documents and `knf-core` to merge them.
The package named `knf-core` is imported as `knf` in Rust code.

## Merge TOML files and print JSON

Create a binary project and add the dependencies. The example uses `anyhow`
to report errors from each step.

```bash
cargo new worker-config
cd worker-config
cargo add knf-core knf-convert anyhow
```

Copy [the two TOML files](getting-started.md) into the directory containing
`Cargo.toml`. Replace `src/main.rs` with the following code.

```rust,no_run
{{#include ../crates/knf-convert/examples/toml_to_json.rs}}
```

Run `cargo run --quiet`. You should see the production thread count and the
retry count inherited from the base file.

```json
{
  "worker": {
    "threads": 8,
    "retries": 3
  }
}
```

## Follow the data

1. `load_configs` reads each file separately and records the input format.
2. `merge_configs` combines the values. `InterpolationOptions::new()` enables
   jq expressions and reads environment values as strings. Pass `None` as
   the last argument to leave expressions as literal text.
3. `emit` produces JSON. `Policy::Strict` rejects a conversion that would
   [lose information](conversion.md).

## API reference

- [knf-core](https://docs.rs/knf-core/latest/knf/) provides ordered values,
  key paths, merging, and interpolation.
- [knf-convert](https://docs.rs/knf-convert/latest/knf_convert/) provides
  file loading and output conversion.
- [knf-cli](https://docs.rs/knf-cli/latest/knf_cli/) lets you embed the command.
  Pass the program name first to `knf_cli::run_from(args)` and use the returned
  exit status.
