# Cerf

**Cerf** is a cross-platform shell written in Rust, providing a POSIX-like environment with core features like job control and structured control flow.

A **CodeTease** project. (CerfSh branch)

## Features

- **POSIX-inspired:** Pipelines, redirections, logic operators, subshells, and command substitution.
- **Control Flow:** `if`, `while`, `for`, `loop`, and function support.
- **Cross-platform:** Native support for Windows and Unix-like systems.
- **Interactive:** Command history, tab completion, and rich prompts.
- **Job Control:** Manage background tasks with `bg`, `fg`, and `jobs`.

## Quick Start

Run the executable to enter the interactive shell:

```cerf
cerf
```

## Installation

Please go to [Releases](https://github.com/cerfsh/cerf/releases) to download the latest release (and read the guide)

Or see: [INSTALLATION.md](INSTALLATION.md)

Build from source:

```sh
# Clone the repository
git clone https://github.com/cerfsh/cerf.git

cd cerf
cargo build
```

### Examples

```cerf
# Multi-stage pipelines
cat file.txt | grep "rust" | wc -l

# Structured loops (Brace-style)
for file in src/*.rs { 
    echo "Checking $file" 
}

# Control flow
if test -f Cargo.toml { 
    echo "Rust project detected" 
} else { 
    echo "No Cargo.toml found" 
}

# Shell functions
func hello {
    echo "Hello, Cerf!"
}
hello
```

### Subshells and Command Substitution

Parentheses run a command list in an isolated child. Command substitution
`$(...)` captures a child's standard output, trims trailing newlines, and
inserts it as data:

```cerf
# A subshell cannot change the parent's variables or directory
X=parent
(X=child; echo $X)      # child
echo $X                 # parent

(cd src; ls)            # directory change stays in the child

# Capture output in arguments, assignments, redirects, or command names
today=$(time.now -f %F)
echo "Today is $today"
echo "Kernel: $(sys.info -s)"
echo report > $(echo report.txt)
```

Unquoted substitution output remains one word and participates in globbing,
matching Cerf's variable expansion; quote it to suppress globbing. Captured
output is never re-parsed as syntax. Arithmetic expansion `$((...))` and
legacy backtick substitution are not supported.

## Interactive Prompts

Configure prompts in `~/.cerfrc`, which is sourced for interactive sessions.
`PS1` defaults to `\u@\h:\w\$ `; `PS2` defaults to `> ` and is used while
reading an incomplete command. Use single quotes to defer expansion until the
prompt is displayed:

```cerf
PS1='\u@\h \w [\?]\$ '
PS2='continue> '
```

Templates support shell variables (`$VAR`, `${VAR}`, `$?`, and `${?}`) and
`$(Cerf commands)`. Expansion is a single pass: inserted variable values and
command output stay literal, including any `$` or backslash sequences they
contain. Prompt substitutions run with an isolated snapshot of shell state,
receive null standard input, and trim trailing newlines from captured output.
A failed substitution may contribute an empty string; it does not exit the
shell or replace the preceding command's status. `$?` and `${?}` also work in
ordinary shell commands; `$$` retains Cerf's literal-dollar meaning, not a PID.

| Escape | Value |
| --- | --- |
| `\u`, `\h`, `\H` | User name, short host name, full host name |
| `\w`, `\W` | Working directory with home abbreviated as `~`, final directory component |
| `\s`, `\v`, `\V` | Shell name, short version, full version |
| `\d`, `\t`, `\T`, `\@`, `\A` | Date, 24-hour time with seconds, 12-hour time with seconds, 12-hour time with AM/PM, 24-hour hours and minutes |
| `\D{format}` | Date/time using a strftime format, for example `\D{%Y-%m-%d}` |
| `\j`, `\#`, `\!`, `\?` | Active job count, interactive command number, next history entry number, last status |
| `\$` | `#` for root, otherwise `$` |
| `\n`, `\r`, `\e`, `\a`, `\\` | Newline, carriage return, escape, bell, literal backslash |
| `\[`, `\]` | Compatibility delimiters for nonprinting sequences; no GNU prompt markers are emitted |
| `\NNN` | A character specified by up to three octal digits |

Unknown escapes and unclosed constructs remain literal. For colors, a template
such as `PS1='\e[32m\w\e[0m\$ '` resets styling before input begins. Rustyline
receives separate raw text for width measurement and styled text for display.
Numeric/semicolon CSI SGR color/style sequences are preserved. OSC sequences,
including hyperlinks, and terminal cursor controls are removed so their text
stays aligned with the editor.

`PROMPT_COMMAND` runs before each primary PS1 prompt, and `CERF_PREEXEC` /
`CERF_POSTEXEC` run before/after successfully parsed, nonblank top-level input.
Each may be a string of Cerf code or an array of Cerf snippets. Hooks execute in
the current shell: variable, function, alias, and directory changes persist,
while the preceding command's status is preserved. An explicit `sys.exit` is
honored. Templates and hook settings are read again each cycle; hooks do not run
for PS2, nested execution, `-c`, or internal child modes.

The following ordinary shell variables provide prompt and hook context. They
are available to template expansion and inherited state snapshots. Pass them to
external programs through arguments or command-prefix environment assignments:

| Variable | Value |
| --- | --- |
| `CERF_STATUS` | Last command status |
| `CERF_CMD_DURATION` | Integer milliseconds spent executing the command, excluding hooks; initially `0`, and background commands measure launch time only |
| `CERF_JOBS` | Running and stopped job count, excluding completed jobs |
| `CERF_LAST_COMMAND` | Current input in preexec; most recently executed input afterwards |
| `CERF_COMMAND_NUMBER` | Interactive command count, starting at `0` and incremented for accepted commands |

For an external prompt renderer such as Starship, put this in `~/.cerfrc`:

```cerf
PS1='$(starship prompt --status=$? --cmd-duration=$CERF_CMD_DURATION --jobs=$CERF_JOBS)'
```

This invokes the renderer directly with Cerf's context. Bash/Zsh initialization
scripts are not compatible Cerf setup code; this integration does not provide
manager-specific native hooks, right prompts, or asynchronous rendering.

## Network Commands

The `net.*` builtins are available for local and scripted networking. Commands that open listeners bind to `127.0.0.1` by default. Use `--bind 0.0.0.0` or `--bind ::` deliberately when exposing a service.

```cerf
# Download a URL to stdout, or atomically to a file
net.fetch https://example.com/data.json
net.fetch https://example.com/archive.tar --output archive.tar

# Full HTTP requests: methods, headers, bodies, and response metadata
net.req -X POST -H 'Content-Type: application/json' -d '{"ok":true}' https://api.example.com/items
net.req -i https://example.com/
net.req -I https://example.com/
net.req --status https://example.com/
net.req --data-file payload.bin -X PUT https://example.com/upload

# List listening TCP sockets with process attribution
net.ports --proto tcp --listen
net.ports --port 8000 --no-header

# Wait for a service to accept TCP connections
net.wfp 127.0.0.1 5432 --timeout 30

# Serve the current directory at http://127.0.0.1:8000/
net.http . --port 8000

# Receive one TCP client at a time
net.listen 9000

# Connect a TCP socket to stdin/stdout
net.socket 127.0.0.1 9000

# UDP uses one line per datagram
net.listen 9001 --udp
net.socket 127.0.0.1 9001 --udp

# Forward a local port to another service
net.tunnel 8080 api.internal 80

# Show public, primary, and per-interface addresses
net.whoami
net.ip
net.ip -4

# Resolve DNS records
net.dns example.com
net.dns example.com --type MX
net.dns 192.0.2.1 --server 1.1.1.1
```

`net.fetch` supports HTTP and HTTPS GET requests only. It streams binary response bodies without modification, rejects non-2xx responses, and writes file output through a temporary file before replacing the destination. Use `net.req` for other methods, request headers and bodies, redirects, timeouts, basic authentication, and response status or header output. `net.req` streams bodies by default, exits 0 for any received HTTP response unless `--fail` is used, prints the status line and headers with `-i`, sends `HEAD` with `-I`, and prints only the numeric status with `--status`. `net.ip` and `net.whoami` disclose the caller's address to `api64.ipify.org` (or `api.ipify.org` and `api6.ipify.org` when selecting a family).

`net.ports` lists TCP and UDP sockets as stable tab-separated `PROTO`, `LOCAL`, `REMOTE`, `STATE`, `PID`, and `PROCESS` columns; use `--no-header` when piping the output. Process attribution is best-effort and may be unavailable for sockets owned by other users without elevated privileges. On macOS the socket list comes from open file descriptors, so kernel-only states such as `TIME_WAIT` may not appear.

`net.http`, `net.listen`, and `net.tunnel` do not provide authentication or TLS. Keep their default loopback binding unless the exposed data and network are trusted. TCP listeners handle one client at a time to keep raw output unambiguous. TCP data is copied as raw bytes; UDP standard input and output use newline-delimited datagrams, and `net.socket --idle-timeout` applies only to UDP. A TCP socket shuts down its write half when stdin reaches EOF and continues reading the response until the peer closes.

## String Commands

The `str.*` builtins transform strings taken from their operands or from standard input. With no operands they read stdin line by line, so they compose in pipelines:

```cerf
# Filter, split, and rejoin
cat users.txt | str.search -i admin | str.split , | str.join ' '

# Regex replacement with capture groups
str.replace -r '(\w+)@(\w+)' '$2:$1' user@example.com

# Character counts and predicates
str.len 'héllo'            # 5
str.starts pre prelude     # exits 0
str.contains pinned notes  # exits 1
str.escape url 'a b'       # a%20b
```

Matching is literal by default; pass `-r` / `--regex` where supported to use a pattern. `str.starts`, `str.ends`, and `str.contains` print nothing and report the result through their exit status. Status 1 means no input matched; status 2 means the command could not complete, whether from a usage or pattern error or a runtime failure such as reading standard input. `str.slice` and `str.len` count UTF-8 characters, not bytes.

## Formatting Commands

The `fmt.*` builtins format values for display. Like `str.*`, they take operands or read standard input line by line, so they compose in pipelines. Widths are measured in terminal columns with grapheme-aware Unicode handling, not in bytes or character counts; ANSI escape sequences are treated as visible text in this version.

```cerf
# Align columns and truncate long values
fmt.pad -w 12 --align left name      # name
fmt.pad -w 12 --align right 42       #           42
fmt.truncate -w 8 -e '…' 'a long value'

# Align tabular data into columns
net.ports --proto tcp | fmt.table    # tab-separated columns
fmt.table --sep ',' --align l,r,r < data.csv
fmt.table --ws --header --border < columns.txt

# Wrap paragraphs and indent or unindent blocks
fmt.wrap -w 72 < notes.txt
fmt.indent -n 4 < script.txt
fmt.indent -n 4 --unindent < indented.txt

# Numbers, bytes, and durations
fmt.num 1234567.891                  # 1,234,567.891
fmt.num -d 2 1.005                   # 1.01
fmt.bytes 1536                       # 1.5K
fmt.bytes --si 1500                  # 1.5kB
fmt.duration 3725                    # 1h 2m 5s
fmt.duration --clock 3725            # 01:02:05
```

`fmt.wrap` uses `COLUMNS` when available and otherwise defaults to 80 columns. `fmt.num` groups thousands by default and accepts plain decimal input, not exponent notation; use `--no-group` for raw decimal output. `fmt.bytes` defaults to base 1024 with short suffixes and offers `--si` and `--iec` alternatives. `fmt.table` splits rows on a tab by default, or on `--sep`/`--ws`; separators decode `\t`, `\n`, `\r`, `\\`, and `\xNN`, so `--sep "\t"` works. It supports `--align l,r,c,auto`, `--trim`, `--gap`, `--header`, and optional Unicode or `--ascii` borders. `fmt.table` buffers its input to measure columns before writing. Formatting commands exit 0 on success and 2 for usage, parse, read, or write errors.

## Data Commands

The `data.json.*` builtins read JSON from files (or stdin when the file is omitted or `-`) and write the result to stdout. They never modify the input files, so use a temporary file when saving a transformation back to disk. `data.json.merge` reads two or more layers; the other commands read one document:

```cerf
data.json.validate config.json
cat config.json | data.json.validate       # exits 3 when the input is not valid JSON

data.json.get database.host config.json    # "db.example.com"
data.json.get --raw database.host config.json
data.json.get --raw --default localhost database.host config.json

data.json.set enabled true config.json     # inserts the string "true"
data.json.set --json enabled true config.json
data.json.set --json 'limits.max' 10 config.json | data.json.fmt

data.json.del obsolete.key config.json
cat config.json | data.json.del --ignore-missing optional.key
data.json.has database.host config.json   # prints true or false
data.json.has --quiet database.host config.json  # status 0 if present, 4 if absent

cat env.json | data.json.merge defaults.json local.json -
data.json.merge defaults.json local.json env.json | data.json.fmt --sort-keys

data.json.fmt config.json                  # two-space pretty printing
data.json.fmt --minify config.json
data.json.fmt --sort-keys config.json
data.json.fmt --minify --sort-keys config.json > sorted.json
```

Options come before operands, and `--` ends option parsing. A path has dot-separated object keys and bracket array indices: `a.b[0].c`. A bare key may contain Unicode alphanumeric characters, `_`, and `-`; use `["..."]` with JSON string escaping for any other key, including `["key.with.dots"]` and `["0"]`. An empty path or `$` addresses the whole document. Array indices are non-negative, and a path never coerces an object into an array or the reverse.

`data.json.get` prints compact JSON by default. `--raw` prints string values as unquoted text while leaving other values as JSON. `--default VALUE` prints literal fallback text only when a member or element is absent; traversing through a scalar is an error and does not use the default.

`data.json.set` inserts `VALUE` as a JSON string unless `--json` is given, in which case it must be exactly one JSON value. Missing intermediate objects are created, array elements can only be appended at the current end, and existing scalars are never replaced implicitly. Replacing an existing member keeps its position.

`data.json.del` removes an object member or array element. Deleting an array element shifts later elements down. Missing values, wrong container types, and attempts to delete the document root are errors unless `--ignore-missing` covers an absent final value.

`data.json.has` prints `true` or `false` for a valid query and exits 0 either way. Missing values and traversal through the wrong container type both count as absent. With `--quiet` it prints nothing and exits 0 when present or 4 when absent.

`data.json.merge BASE OVERLAY [OVERLAY...]` merges files from left to right using RFC 7396 JSON Merge Patch semantics. Objects merge recursively, a `null` member in an overlay removes that member, and arrays and non-object values replace the previous value. At the root, a non-object overlay replaces the document. A member that is absent is a no-op when removed. `-` may appear once to read that layer from stdin. Existing member positions are kept, new members are appended, and numeric spelling is preserved. Use `data.json.set --json` after merging if a configuration needs an explicit `null` value.

`data.json.fmt` pretty-prints with two spaces by default, removes insignificant whitespace with `--minify`, and recursively sorts object members by Unicode code point with `--sort-keys`. It preserves member order unless sorting is requested, and preserves numeric spelling such as `1.0`, `1e+02`, and `-0`.

Input must be one standard JSON value: comments, trailing commas, `NaN`, and trailing content are rejected. Duplicate object members are rejected because they make paths and formatting ambiguous. Key order and numeric spelling are preserved; whitespace and escape spelling may change. An optional UTF-8 BOM is accepted, nesting is limited to 256 levels, and a document is held in memory while it is processed.

The data commands use these exit codes:

| Status | Meaning |
| --- | --- |
| `0` | Success |
| `1` | I/O or resource failure, including a document deeper than 256 levels |
| `2` | Usage error: bad option, missing operand, malformed path, or invalid `--json` value |
| `3` | Input is not an acceptable JSON document, including invalid encoding or duplicate members |
| `4` | The path is absent, cannot be updated or deleted, is absent for `data.json.has --quiet`, or the document root is deleted |

## Time Commands

The `time.*` builtins read the clock, pause, and measure shell code:

```cerf
time.now                              # e.g. 2026-12-15T17:55:30+07:00
time.now --utc                        # e.g. 2026-12-15T10:55:30Z
time.now --timestamp                  # Unix epoch seconds
time.now --format '%H:%M:%S'          # custom strftime format

time.sleep 250ms
time.sleep 1s 500ms                   # multiple durations are summed

time.elapsed 'io.echo start; time.sleep 100ms; io.echo done'
```

`time.now` prints local ISO 8601 / RFC 3339 time with its numeric offset by default, or UTC with `--utc`. `--timestamp` prints integer Unix epoch seconds, and `--format` accepts strftime specifiers. The format selectors are mutually exclusive.

`time.sleep` accepts `ms`, `s` (the default), and `m` units, with decimal fractions. Multiple arguments are added together. It prints nothing and validates every argument before sleeping, rejecting invalid durations and durations longer than 49 days. It runs process-isolated so foreground interrupts follow the normal child-command path.

`time.elapsed` joins its arguments with spaces and executes the resulting shell code in the current shell, so state changes persist. It preserves the code's standard output and exit status, prints `elapsed: <seconds>s` with microsecond precision to standard error, and does not wait for background jobs. Command separators must be part of a quoted argument; literal brace blocks are not accepted as arguments.

## System Information

`sys.info` prints kernel and platform information with the same fields and
flags as `uname`. With no flag it prints the kernel name; flags can be combined
(`-snrvm`) or written in long form (`--kernel-name`), and `-a` prints all
fields in `uname` order. `uname` is a default alias for `sys.info`.

```cerf
sys.info
sys.info -sr
sys.info -a
```

`sys.which` locates executable commands in `PATH` (or at an explicit path),
supporting `-a` / `--all` to list all matches and `-s` / `--silent` to check
availability without output. `which` is a default alias for `sys.which`.

```cerf
which sh
sys.which -a sh
sys.which -s cargo
```

## Scripting Best Practices

When writing scripts for Cerf, it is recommended to use the **namespaced command syntax** (e.g., `dir.cd` instead of `cd`).

Most common commands in Cerf are actually aliases to their namespaced counterparts:
- `cd` → `dir.cd`
- `pwd` → `dir.pwd`
- `echo` → `io.echo`
- `exit` → `sys.exit`
- `uname` → `sys.info`
- `which` → `sys.which`

### Why use Namespaces?

Namespaced commands provide several advantages for scripting:
1. **No Alias Overrides:** Namespaced commands cannot be overridden by user aliases. This ensures that your script always uses the intended builtin command, regardless of the user's interactive configuration.
2. **Stability:** Scripts using namespaced commands are more resilient to changes in the shell's default alias mappings or user environment.

### Example

```cerf
# Recommendation: Use namespaced commands in scripts
dir.cd src
io.echo "Building project..."
sys.exec cargo build
```

## License

Licensed under the **Apache License 2.0**.
