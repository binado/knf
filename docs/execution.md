# Running a program

Use `--exec` when a program needs a configuration file for just one run.
knf creates a temporary file and gives the program its path in the
`KNF_CONFIG_PATH` environment variable.

## Read the file from a program

Save this as `worker.py` next to the [two TOML files](getting-started.md).
This example uses Python 3.11's built-in TOML reader.

```python
import os
import tomllib

with open(os.environ["KNF_CONFIG_PATH"], "rb") as file:
    worker = tomllib.load(file)["worker"]

print(f"Starting {worker['threads']} threads with {worker['retries']} retries")
```

```console
$ knf base.toml prod.toml -c worker.retries=5 --exec -- python worker.py
Starting 8 threads with 5 retries
```

Everything after `--` belongs to the program. For example, append `--verbose`
there if your program accepts that flag. With the Python package installed,
you can also read the document with [`knf.config()`](python.md#run-with-knf).

## What happens when the program exits?

The program inherits standard input, output, and error. knf removes the
temporary file and returns the program's exit status. To keep a permanent
copy, [redirect the output](getting-started.md#try-a-change-for-one-run)
in a separate invocation.

Use `--to json` or `--to toml` before `--exec` to choose the file format.
`--exec` is incompatible with `--dry-run` and YAML output.
