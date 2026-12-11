# Format conversion

By default, TOML inputs produce TOML and JSON inputs produce JSON.
If a program expects JSON, you can keep editing your TOML files and convert
the result in the same command.

```console
$ knf base.toml prod.toml --to json --compact
{"worker":{"threads":8,"retries":3}}
```

Here `--compact` puts everything on one line. Omit it when you want to read
the output yourself.

## Catch a change that would lose information

Save this as `worker.json`.

```json
{"worker":{"threads":8,"retries":null}}
```

TOML has no value for JSON's `null`. By default, knf leaves out the
`retries` field and prints a warning to standard error. If your program
distinguishes a missing field from an explicit `null`, use `--strict`.

```console
$ knf worker.json --to toml --strict
error: worker.retries: TOML cannot represent null object fields
```

You can now decide whether to give `retries` a number or keep the file as JSON.

## Output options

Use `--to json`, `--to toml`, or `--to yaml` to convert the result after merging
and interpolation. Supply `--to` when there are no input or context files.
YAML requires the `yaml` feature and supports block-style output only.

```bash
knf base.toml prod.toml --to yaml
knf base.json prod.json --to toml --strict
```

knf warns on stderr when a conversion loses information. Add `--strict` to
reject lossy conversions.

| Output | Conversion rules |
| --- | --- |
| JSON | TOML dates and times become strings in TOML notation. Non-finite floats become `"nan"`, `"inf"`, or `"-inf"`. |
| YAML | TOML dates and times become strings in TOML notation. Non-finite floats become `.nan`, `.inf`, or `-.inf`. |
| TOML | knf omits JSON `null` object fields and rejects `null` array entries. Integers above the signed TOML range become floats. |

Use `--compact` to disable pretty-printing for JSON or TOML.
