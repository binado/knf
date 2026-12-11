# Merge rules

Each input is a **layer**. knf starts with an empty object and applies one layer
at a time. A TOML table and a JSON object follow the same rules.

## What happens when a key appears twice?

Try reversing the files from [your first configuration](getting-started.md).

```console
$ knf prod.toml base.toml
[worker]
threads = 2
retries = 3
```

The last file sets `threads` to 2. The order matters whenever two layers
supply different values for the same field.

| Incoming value | Result |
| --- | --- |
| Object | Merge matching objects one key at a time. Replace any other value. |
| Array or scalar | Replace the previous value in full. |
| JSON `null` | Keep the key and set its value to `null`. |

For example, imagine a worker that reads two queues. You can try the JSON
rules without creating files by repeating `-c`. Each assignment is a layer.

```console
$ knf --to json -c 'queues=["fast","slow"]' -c 'queues=["slow"]' -c retries=3 -c retries=null
{
  "queues": [
    "slow"
  ],
  "retries": null
}
```

The second array replaces the entire list. The output still has a `retries`
key, so a program can distinguish an explicit `null` from a missing setting.

## Replace a whole table

Suppose the production worker should use only the settings in `prod.toml`.
Use `--shallow` to choose where knf stops merging.

```console
$ knf base.toml prod.toml --shallow worker
[worker]
threads = 8
```

The production table replaces the base table, so `retries` disappears.
Other tables still merge as usual. See [key patterns](cli.md#replace-a-subtree)
to select several tables at once.
