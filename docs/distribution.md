# Distribution

Distribution artifacts for expressir-rs (expressir-rs#314): the
`expressir` CLI binary, the stable C ABI header, the container image,
and the Homebrew formula template.

| Artifact | Location | Verification |
| --- | --- | --- |
| CLI binary | `src/bin/expressir.rs`, built with `cargo build --release --bin expressir` | `cargo test --test cli_binary` |
| C ABI header | `include/expressir.h` (59 `expr_*` functions) | `cargo test --test c_abi_header` |
| C ABI cdylib | `cargo build --release --lib` | `cargo test --test c_express_abi` |
| Container image | `Dockerfile`, `.dockerignore` | `docker build -t expressir .` |
| Homebrew formula | `packaging/homebrew/expressir.rb` | `ruby -c packaging/homebrew/expressir.rb`, `brew style` |

No release or version bump happens in this repository for distribution
artifacts; the header and formula track the crate version that
release-plz tags.

## CLI binary

The standalone CLI is std-only argument dispatch with no extra
dependencies:

```sh
cargo build --release --bin expressir
target/release/expressir help
```

Or install it from crates.io (the release workflow's manual
`publish-crate` job publishes the crate):

```sh
cargo install expressir --locked
```

Every subcommand reads EXPRESS (or Part 21) content from a file or `-`
(stdin) and writes to stdout:

```text
expressir parse <input>            the model-hash wire (JSON)
expressir format <input>           the rendered EXPRESS text
expressir format-stripped <input>  the text without remarks
expressir check <input> [dialect]  the checker findings (JSON)
expressir resolve <input>          the resolved wire with _gate_fills (JSON)
expressir lsp-symbols <input>      the document-symbol rows (JSON)
expressir lsp-inventory <input>    the navigation inventory (JSON)
expressir p21-parse <input>        the Part 21 inventory (JSON)
expressir p21-write <input>        the verbatim Part 21 round trip
expressir xref <schema> <p21>      the eengine-style cross-reference report
expressir owl <input>              the OWL 2 Turtle rendering
expressir json-schema <input>      the JSON Schema 2020-12 document
expressir version                  the engine version
expressir help                     the usage text
```

Example:

```sh
echo 'SCHEMA demo; ENTITY e; END_ENTITY; END_SCHEMA;' | expressir format -
expressir parse schema.exp | jq .schemas[0].name
```

The release workflow's `binaries` job builds platform archives for the
legacy `v0.x` tag line; v2.x tags are distributed through crates.io,
the container image, and the Homebrew formula below.

## C ABI and header

`include/expressir.h` declares the stable JSON-in/JSON-out C ABI
(expressir#620) exported from `src/ffi/c_express.rs`: all 59 `expr_*`
entry points, the `ExprSession`, `ExprSet`, and `ExprBatch` opaque
handle types, `expr_string_free`, and `expr_last_error`. The header
also carries the error contract:

- string results are allocated by the engine and released with
  `expr_string_free()`;
- on failure a function returns `NULL` and `expr_last_error()` holds
  the message until the next call on the same thread;
- handles are opaque and released with their `*_free` function; `NULL`
  and already-freed handles are ignored by `*_free`, and any other use
  sets the error and fails.

Build the shared library:

```sh
cargo build --release --lib
# Linux:   target/release/libexpressir.so
# macOS:   target/release/libexpressir.dylib
# Windows: target\release\expressir.dll
```

The same `expr_*` symbols are also exported from the Python extension
(`--features pyo3`) and the wasm surface, but those tiers carry their
own bindings; the header covers the C ABI only.

### Using the header from C

```c
// demo.c
#include <stdio.h>
#include "expressir.h"

int main(void) {
    char *wire = expr_parse_schema("SCHEMA demo; ENTITY e; END_ENTITY; END_SCHEMA;");
    if (wire == NULL) {
        fprintf(stderr, "parse failed: %s\n", expr_last_error());
        return 1;
    }
    puts(wire);
    expr_string_free(wire);
    return 0;
}
```

```sh
cc demo.c -I include -Ltarget/release -lexpressir -o demo
LD_LIBRARY_PATH=target/release ./demo     # macOS: DYLD_LIBRARY_PATH=target/release
```

The header includes `<stdint.h>` and `<stddef.h>` (`i32` is `int32_t`,
`i64` is `int64_t`, `usize` is `uintptr_t`) and wraps every declaration
in `#ifdef __cplusplus extern "C" { ... }`, so it compiles unchanged in
C++:

```sh
c++ demo.c -I include -Ltarget/release -lexpressir -o demo
```

Other languages link the same cdylib with their FFI layer: Python
`ctypes`, Ruby `Fiddle`, Node `koffi`/N-API, Go `cgo`, etc. Declare the
prototypes from `include/expressir.h` (or load them from it) and follow
the same string/handle ownership rules.

A pkg-config file is not shipped. The equivalent flags are:

```sh
CFLAGS="-I$PWD/include"
LDFLAGS="-L$PWD/target/release -lexpressir"
```

### Regenerating the header

The header is generated with [cbindgen](https://github.com/mozilla/cbindgen)
0.29.0 from `src/ffi/c_express.rs` and the config in `cbindgen.toml`:

```sh
cargo install cbindgen --version 0.29.0 --locked   # one-time
scripts/gen_c_header.sh
```

The script runs cbindgen and then `cargo test --test c_abi_header`. The
Rust drift gate in `tests/c_abi_header.rs` needs no cbindgen: it parses
`src/ffi/c_express.rs` and `include/expressir.h` and fails CI when a
symbol is missing or extra, when an arity, parameter name/type, or
return type differs, or when the opaque handle typedefs drift. Any new
`#[no_mangle] extern "C" fn expr_*` must land together with the
regenerated header.

## Docker

`Dockerfile` is a multi-stage build:

- **builder** (`rust:1-bookworm`): copies `Cargo.toml`, `Cargo.lock`,
  `build.rs`, `src/`, and `assets/` (the embedded grammar tables) and
  runs `cargo build --release --locked --bin expressir --lib`;
- **runtime** (`debian:bookworm-slim`): installs `ca-certificates`,
  creates the non-root `expressir` user (uid/gid 10001), and copies
  the CLI to `/usr/local/bin/expressir`, the cdylib to
  `/usr/local/lib/libexpressir.so`, and the header to
  `/usr/local/include/expressir.h`.

```sh
docker build -t expressir .
docker run --rm expressir version
docker run --rm expressir help

# Parse a schema from the mounted working directory
docker run --rm -v "$PWD:/work" expressir parse /work/schema.exp

# Format from stdin (no volume mount needed)
cat schema.exp | docker run --rm -i expressir format -
```

The workdir inside the image is `/work`, and the entrypoint is
`expressir`, so arguments after the image name are CLI subcommands. The
container reads and writes only paths the caller mounts; it runs as
uid 10001, so bind-mounted output directories must be writable by that
user (or run with `-u "$(id -u):$(id -g)"`).

`.dockerignore` keeps the build context to the crate inputs (no
`target/`, tests, examples, or repository metadata). For multi-arch
images, use `docker buildx build --platform linux/amd64,linux/arm64 -t
expressir .`.

## Homebrew

`packaging/homebrew/expressir.rb` is the formula template for macOS and
Linux. It builds the CLI from the released crates.io tarball with
`cargo install` and a `rust` build dependency:

```ruby
url "https://static.crates.io/crates/expressir/expressir-2.5.35.crate"
sha256 "8c275028045275d99893658e1cf8221a64f1aeeac46d22dc1a6244752ab79f9d"
```

Install the template directly, or copy it into a tap (`Formula/expressir.rb`):

```sh
brew install --formula ./packaging/homebrew/expressir.rb
brew test expressir
brew uninstall expressir
```

The formula's test block runs `expressir version` and formats a small
schema. The `head` stanza builds from `main`. For each release, bump
`url` and `sha256` to the new crates.io tarball (crates.io versions are
immutable, so the checksum is stable for that version); the template
tracks the crate version release-plz tags.

## Verification

```sh
cargo test --test c_abi_header      # header drift gate (no cbindgen needed)
cargo test --test c_express_abi     # C ABI behavior smoke test
cargo test --test cli_binary        # CLI subcommands through the binary
cargo clippy --all-targets
cargo fmt --all --check
ruby -c packaging/homebrew/expressir.rb
```
