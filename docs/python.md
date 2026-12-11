# Python

Install the package with `pip install pyknf`. In Python, import it as `knf`.

## Load files into a dictionary

Use the files from [your first configuration](getting-started.md).

```python
import knf

config = knf.load(["base.toml", "prod.toml"])
print(config["worker"])  # {'threads': 8, 'retries': 3}
```

The same [merge rules](merging.md) apply as on the command line.
Try `shallow="worker"` to keep only the production worker fields.
TOML dates, times, and datetimes become Python `date`, `time`, and `datetime` objects.

## Change a setting for one run

```python
pilot = knf.deep_merge(config, {"worker": {"retries": 1}})
print(pilot["worker"])   # {'threads': 8, 'retries': 1}
print(config["worker"])  # {'threads': 8, 'retries': 3}
```

`deep_merge` accepts any number of dictionaries and returns a new tree.
With no arguments it returns an empty dictionary.

## Resolve references

With the files from [references and inheritance](interpolation.md), you can
use a context file to supply the retry count.

```python
job = knf.load(["job.toml"], interpolate=True, context="shared.toml")
print(job["worker"]["retries"])  # 3
```

When working with dictionaries, supply the context as a dictionary too.

```python
job = knf.deep_merge(
    {"worker": {"retries": "${defaults.retries}"}},
    context={"defaults": {"retries": 3}},
    interpolate=True,
)
```

`context` requires `interpolate=True`. For whole-string environment references,
`deep_merge` parses values as JSON by default. Pass `format="toml"` for TOML.

Enable interpolation once, after assembling all the layers. Running it twice
can expand escaped text or references supplied by an environment variable.

## Write the result

```python
print(knf.dumps(pilot, format="json", pretty=False))
knf.dump(pilot, "pilot.toml")
```

`dumps` returns text. `dump` infers the format from a path ending in `.json`,
`.toml`, `.yaml`, or `.yml`. For a text stream, pass `format` explicitly.
JSON and TOML support compact output. YAML accepts `nan` and `inf` and
requires `pretty=True`.

## Run with knf

Save this as `show_worker.py` and run
`knf base.toml prod.toml --exec -- python show_worker.py`.

```python
import knf

print(knf.config()["worker"])
```

Each call reads the [temporary file](execution.md) again. Calling
`knf.config()` outside `--exec` raises `RuntimeError`.

## Handle errors

Invalid UTF-8 or invalid documents raise `knf.ParseError`. Invalid references
raise `knf.InterpolationError`. File access errors use the usual `OSError`
subclasses, such as `FileNotFoundError`.
