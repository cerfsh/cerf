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
today=$(date +%F)
echo "Today is $today"
echo "Kernel: $(uname -s)"
echo report > $(echo report.txt)
```

Unquoted substitution output remains one word and participates in globbing,
matching Cerf's variable expansion; quote it to suppress globbing. Captured
output is never re-parsed as syntax. Arithmetic expansion `$((...))` and
legacy backtick substitution are not supported.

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

## Scripting Best Practices

When writing scripts for Cerf, it is recommended to use the **namespaced command syntax** (e.g., `dir.cd` instead of `cd`).

Most common commands in Cerf are actually aliases to their namespaced counterparts:
- `cd` → `dir.cd`
- `pwd` → `dir.pwd`
- `echo` → `io.echo`
- `exit` → `sys.exit`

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
