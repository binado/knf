# The knf guide

Imagine a background worker that retries failed jobs. On your laptop it runs
two threads. In production it runs eight. Both environments should retry a
failed job three times.

You could keep two complete configuration files. But when you change the retry
count, you have to remember to edit both. With knf, you put the shared settings
in one file and write only the differences in a second file.

```bash
knf base.toml prod.toml
```

knf reads the files from left to right and prints one document. You can inspect
it in the terminal, save it with `> merged.toml`, or [run a program](execution.md)
with it. The original files stay intact.

[Create the two files and try your first merge.](getting-started.md)

## Where to start

- To understand which settings survive a merge, see [merge rules](merging.md).
- To share settings between sections of a file, see [references and inheritance](interpolation.md).
- To use a different output format, see [format conversion](conversion.md).
- To look up a flag or use knf in code, see the [CLI](cli.md), [Python](python.md),
  or [Rust](rust.md) guide.
