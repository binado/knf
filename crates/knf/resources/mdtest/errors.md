# Errors

## Unknown flags are usage errors

```console
$ knf --no-such-flag
? 2
```

`stderr`:

```text
error: unexpected argument '--no-such-flag' found

  tip: to pass '--no-such-flag' as a value, use '-- --no-such-flag'

Usage: knf [OPTIONS] [FILE]...

For more information, try '--help'.
```

## Removed options are usage errors

### --cascade

```console
$ knf --cascade foo/bar/config.toml
? 2
```

`stderr`:

```text
error: unexpected argument '--cascade' found

  tip: to pass '--cascade' as a value, use '-- --cascade'

Usage: knf [OPTIONS] [FILE]...

For more information, try '--help'.
```

### -r

```console
$ knf -r foo/bar/config.toml
? 2
```

`stderr`:

```text
error: unexpected argument '-r' found

  tip: to pass '-r' as a value, use '-- -r'

Usage: knf [OPTIONS] [FILE]...

For more information, try '--help'.
```

### --input-format

```console
$ knf --input-format json
? 2
```

`stderr`:

```text
error: unexpected argument '--input-format' found

  tip: a similar argument exists: '--interpolate'

Usage: knf --interpolate [FILE]...

For more information, try '--help'.
```

### --null-as

```console
$ knf --null-as none
? 2
```

`stderr`:

```text
error: unexpected argument '--null-as' found

  tip: to pass '--null-as' as a value, use '-- --null-as'

Usage: knf [OPTIONS] [FILE]...

For more information, try '--help'.
```

### --accumulate

```console
$ knf --accumulate a.toml
? 2
```

`stderr`:

```text
error: unexpected argument '--accumulate' found

  tip: to pass '--accumulate' as a value, use '-- --accumulate'

Usage: knf [OPTIONS] [FILE]...

For more information, try '--help'.
```

## A malformed -c value is a usage error

```console
$ knf -c noequals
? 2
```

`stderr`:

```text
error: invalid value 'noequals' for '-c <KEY.PATH=VALUE>': expected KEY.PATH=VALUE

For more information, try '--help'.
```

## A missing file exits one

```console
$ knf nope.json
? 1
```

`stderr`:

```text
error: loading `nope.json`
  caused by: No such file or directory (os error 2)
```

## A non-object root is rejected by name

`a.json`:

```json
[1,2]
```

```console
$ knf a.json
? 1
```

`stderr`:

```text
error: loading `a.json`
  caused by: expected an object at the top level, found array
```

## Directories

`config/base.toml`:

```toml
a = 1
```

`context.toml`:

```toml
b = 1
```

### A directory input hints at the glob

```console
$ knf config
? 1
```

`stderr`:

```text
error: `config` is a directory; knf takes files as configs
help: `knf config/*.toml` merges its files
```

### The directory hint is kept with --with

```console
$ knf config -i --with context.toml
? 1
```

`stderr`:

```text
error: `config` is a directory; knf takes files as configs
help: `knf config/*.toml` merges its files
```

## Mixed input formats

`a.json`:

```json
{"a":"${.nope}"}
```

`b.toml`:

```toml
b = 1
```

### Configs must use one format

```console
$ knf a.json b.toml
? 1
```

`stderr`:

```text
error: `b.toml` is TOML but `a.json` is JSON; configs must use one format
help: merge JSON and TOML configs separately
```

### The format error precedes interpolation errors

```console
$ knf a.json b.toml --interpolate
? 1
```

`stderr`:

```text
error: `b.toml` is TOML but `a.json` is JSON; configs must use one format
help: merge JSON and TOML configs separately
```

## A -c array index is rejected before file IO

```console
$ knf missing.toml -c 'servers[0]=1'
? 2
```

`stderr`:

```text
error: invalid value 'servers[0]=1' for '-c <KEY.PATH=VALUE>': `servers[0]` contains an array index; merge paths take keys only
help: -c takes KEY.PATH=VALUE; an index like servers[0] can be read
      by a ${...} reference but never written — put the value in a file instead

For more information, try '--help'.
```

## Paths without a known extension

`app.conf`:

```json
{}
```

### An unknown extension gets a rename hint

```console
$ knf app.conf
? 1
```

`stderr`:

```text
error: cannot infer a format from `app.conf`
help: name the file with a .json or .toml extension
```

### A dash gets a rename hint

```console
$ knf -
? 1
```

`stderr`:

```text
error: cannot infer a format from `-`
help: name the file with a .json or .toml extension
```

## The failing path's role picks the help

`a.toml`:

```toml
a = 1
```

`b.json`:

```json
{}
```

`ctx.toml`:

```toml
c = 1
```

`somedir/d.toml`:

```toml
d = 1
```

### Inputs that clash are not blamed on --with

```console
$ knf a.toml b.json -i --with ctx.toml
? 1
```

`stderr`:

```text
error: `b.json` is JSON but `a.toml` is TOML; configs must use one format
help: merge JSON and TOML configs separately
```

### A directory given twice is reported as an input

```console
$ knf somedir -i --with somedir
? 1
```

`stderr`:

```text
error: `somedir` is a directory; knf takes files as configs
help: `knf somedir/*.toml` merges its files
```
