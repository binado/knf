# Command line

## Merge files

```bash
knf base.toml prod.toml > merged.toml
knf defaults.json overrides.json -c server.port=8080
knf -c server.port=8080 --to toml
```

Configs merge left to right. Use one format for all input and context files.
knf reads files by extension (`.json` or `.toml`) and writes the same format
by default. It does not read from stdin.

See [merge rules](merging.md) for examples with objects, arrays, and nulls.

## Preview the merge order

Use `--dry-run` to print a numbered list of files and inline assignments from
lowest to highest precedence without reading or merging configs.

```console
$ knf base.toml prod.toml -c server.port=8080 --dry-run
[dry run] Skipped merging configs in this order (lowest to highest precedence):
1. base.toml
2. prod.toml
3. server.port=8080
```

## Override a value

`-c KEY.PATH=VALUE` applies an inline assignment after all files. The value is
parsed in the format of the input files or context and falls back to a string.
With neither, `--to` selects the inline format (`yaml` parses as JSON).

| RHS | JSON | TOML |
| --- | --- | --- |
| `8080`, `true`, `"name"` | number, bool, string | number, bool, string |
| `null` | null | string `"null"` |
| `["a","b"]` | array | array |
| `{host="local"}` | string | inline table |
| `1979-05-27` | string | datetime |

Force a string with quotes, as in `-c version='"1.0"'`.

## Replace a subtree

Use `--shallow PATTERN` to replace values at matching key paths wholesale instead
of merging them.

| knf | jq | `{"db":{"host":"a","port":1}}` then `{"db":{"host":"b"}}` |
| --- | --- | --- |
| `knf a.json b.json` | `a * b` | `{"db":{"host":"b","port":1}}` |
| `knf a.json b.json --shallow '*'` | `a + b` | `{"db":{"host":"b"}}` |

```bash
knf a.json b.json --shallow 'db'          # replace db entirely
knf a.json b.json --shallow '{db,cache}.*' # replace db's and cache's children
knf a.json b.json --shallow "'foo.bar'"   # single quotes: literal key foo.bar
```

## Resolve references

Enable [interpolation](interpolation.md) with `-i` or `--interpolate`.
Use `--with FILE` to look up missing references without merging the context file.

## Output and execution

- [Convert the result](conversion.md) with `--to json`, `--to toml`, or `--to yaml`.
  Use `--strict` to reject lossy conversions and `--compact` for compact JSON or TOML.
- [Run a program](execution.md) with `--exec -- COMMAND [ARGS...]`. The program
  receives the file path in `KNF_CONFIG_PATH`.

Run `knf --help` for the full list of options.
