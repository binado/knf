# References and inheritance

When two workers share settings, you can define those settings once and
refer to them by name. knf calls this **interpolation**. Turn it on with
`-i` or `--interpolate`. By default knf leaves `${...}` text alone.

## Inherit a table and override one field

Keep [`prod.toml`](getting-started.md) as it is. Create a new file called
`shared.toml` with a table named `defaults` and a reference to it.

```toml
worker = "${.defaults}"

[defaults]
threads = 2
retries = 3
```

The production file sets `worker.threads` to 8. What happens if you change
the shared retry count after applying the production file?

```console
$ knf shared.toml prod.toml -i -c defaults.retries=5
[worker]
threads = 8
retries = 5

[defaults]
threads = 2
retries = 5
```

The reference points to the **final** defaults. Because it names a table,
knf merges the production fields into that table. The worker gets its own
thread count and the updated retry count.

Try adding `--shallow worker`. The production table now replaces the reference,
so the worker has only `threads`. knf skips references that get replaced.
If it needs the type of a reference to decide how to merge, it must resolve it.

## Use a number as a value or as text

Save this as `service.toml` and set the environment variable `PORT` for one run.

```toml
port = "${$ENV.PORT | tonumber}"
url = "http://localhost:${$ENV.PORT}/health"
literal = "$${$ENV.PORT}"
```

```console
$ PORT=8080 knf service.toml -i
port = 8080
url = "http://localhost:8080/health"
literal = "${$ENV.PORT}"
```

- A reference occupying the whole string keeps its type. Environment values
  are strings. `tonumber` converts the text `8080` to a number.
- A reference inside a longer string contributes text. You can also insert a
  field from the document, as in `url = "http://localhost:${.port}/health"`.
- Write `$$` for a literal dollar sign.

## Select a table by name

Use brackets to select a key dynamically. Save this as `queues.toml`.

```toml
queue = "${.queues[$ENV.STAGE]}"

[queues]
dev = "local"
prod = "jobs"
```

Run `STAGE=prod knf queues.toml -i`. The expression reads `queues.prod`
and `queue` becomes `"jobs"`. A string index names one key, even when it
contains a dot. Use `${.["service.v1"]}` for a literal dotted key.

## Keep the defaults out of the output

Use `--with` when you need values from a second file but only want to print
the fields you selected. Save this as `job.toml`.

```toml
[worker]
threads = 8
retries = "${.defaults.retries}"
```

```console
$ knf job.toml -i --with shared.toml
[worker]
threads = 8
retries = 3
```

knf looks for each complete path in the merged document first, then in the
context file. It applies the same rule inside the context and resolves only
the values you use. Selecting an entire table takes its children together.
The context file must have the same format as the inputs.

## Compute values with jq expressions

Each `${...}` uses a subset of jq. The input `.` starts at the final document.
A pipe changes it to the value on the left. Inside `map`, each item becomes
the input in turn.

```toml
workers = 4
size = 32
batch = "${.workers * .size}"
label = 'batch-${.batch}-${if .workers > 1 then "parallel" else "single" end}'
hosts = '${.servers | map(select(.enabled) | .host) | join(",")}'
servers = [{host = "a", enabled = true}, {host = "b", enabled = false}]
```

Here `batch` is `128`, `label` is `"batch-128-parallel"` and `hosts` is `"a"`.

| Operation | Supported forms |
| --- | --- |
| Lookup | `.key`, `.items[0]`, `.items[.index]`, `$ENV.NAME`, `$ENV[.name]` |
| Arithmetic | `+`, `-`, `*`, `/`, `%`, unary minus and parentheses. `+` also joins strings. |
| Conditions | `==`, `!=`, `<`, `<=`, `>`, `>=`, `and`, `or`, `if … then … elif … else … end` |
| Filters | `length`, `tonumber`, `join(separator)`, `map(filter)` and `select(condition)` |
| Defaults | `.port // 8080`, `($ENV.PORT // "8080") \| tonumber` |

A missing path is an error unless handled by `//`. knf checks context first
when the output path is absent. A present `null` or `false` skips context
and uses the default. Zero and empty strings keep their values. Defaults
are lazy and do not suppress cycles or type errors.

Use nonnegative integers for array indices. Every interpolation must yield
one value. `map(select(.enabled))` drops disabled items, but a standalone
`select(false)` yields no value and fails. Only whole expressions can return
arrays, objects or null. Environment text is never evaluated as code.

knf rejects other jq forms, including definitions, recursion, generators,
assignments and array or object constructors. Each expression is limited to
4096 bytes and 128 tokens, with separate depth limits. A merge shares a
budget of one million work units and 256 MiB of estimated allocations for
expression evaluation. These checks limit expansion, not process memory.

## Migrate from 0.10

Version 0.11 replaces the old reference syntax. There is no compatibility mode.

| Before | Now |
| --- | --- |
| `${server.host}` | `${.server.host}` |
| `${env:PORT}` for a number | `${$ENV.PORT \| tonumber}` |
| `${queues.${stage}}` | `${.queues[.stage]}` |
| `${true}` for the key named `true` | `${.["true"]}` |
| `${1+2}` for the key named `1+2` | `${.["1+2"]}` |

**Review old keys that are valid expressions.** `${true}` now returns a
boolean and `${1+2}` returns `3`. Neither produces a migration error.
Remove `format=` from Python `deep_merge` calls. In Rust, use
`InterpolationOptions::new()` without an inline parser. CLI `-c` values
still use the input format.
