# References and inheritance

When two workers share settings, you can define those settings once and
refer to them by name. knf calls this **interpolation**. Turn it on with
`-i` or `--interpolate`. By default knf leaves `${...}` text alone.

## Inherit a table and override one field

Keep [`prod.toml`](getting-started.md) as it is. Create a new file called
`shared.toml` with a table named `defaults` and a reference to it.

```toml
worker = "${defaults}"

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
port = "${env:PORT}"
url = "http://localhost:${env:PORT}/health"
literal = "$${env:PORT}"
```

```console
$ PORT=8080 knf service.toml -i
port = 8080
url = "http://localhost:8080/health"
literal = "${env:PORT}"
```

- A reference occupying the whole string keeps its type. knf parses a whole
  environment value using the input format, so `8080` becomes a number.
- A reference inside a longer string contributes text. You can also insert a
  field from the document, as in `url = "http://localhost:${port}/health"`.
- Write `$$` for a literal dollar sign.

## Select a table by name

knf evaluates the innermost reference first. Save this as `queues.toml`.

```toml
queue = "${queues.${env:STAGE}}"

[queues]
dev = "local"
prod = "jobs"
```

Run `STAGE=prod knf queues.toml -i`. The inner reference supplies `prod`, so
the outer reference reads `queues.prod` and `queue` becomes `"jobs"`. Inner
references must resolve to scalars such as strings or numbers.

## Keep the defaults out of the output

Use `--with` when you need values from a second file but only want to print
the fields you selected. Save this as `job.toml`.

```toml
[worker]
threads = 8
retries = "${defaults.retries}"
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
