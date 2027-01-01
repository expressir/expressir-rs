# Distribution

Distribution surfaces for expressir-rs (expressir-rs#314, expressir#1097):
the `expressir` CLI binary, the stable C ABI header and cdylib, the
published container image, and the Homebrew formula.

| Artifact | Published at / source | Verified by |
| --- | --- | --- |
| CLI binary | crates.io (`cargo install expressir --locked`), `src/bin/expressir.rs` | `cargo test --test cli_binary` |
| Container image | `ghcr.io/expressir/expressir-rs` (tags `<version>`, `<major>.<minor>`, `latest`; linux/amd64 + linux/arm64) | `.github/workflows/distribution.yml`, `scripts/container_smoke_test.sh` |
| C ABI header | `include/expressir.h` (68 `expr_*` functions); `/usr/local/include/expressir.h` in the image | `cargo test --test c_abi_header` |
| C ABI cdylib | `cargo build --release --lib`; `/usr/local/lib/libexpressir.so` in the image | `cargo test --test c_express_abi` |
| Homebrew formula | tap `expressir/tap` (`expressir/homebrew-tap`, `Formula/expressir.rb`), GitHub release asset `expressir.rb`, in-tree template `packaging/homebrew/expressir.rb` | `scripts/update_homebrew_formula.sh --check`, `brew style`, `brew install` + `brew test` smoke on macOS and Linux in `distribution.yml` |
| Release binaries | GitHub release assets for the legacy `v0.x` tag line only | `binaries` job in `.github/workflows/release.yml` |

Every artifact tracks the crate version that release-plz tags
(`v<version>`); the container image and the published Homebrew formula are
regenerated from the release tag by `.github/workflows/distribution.yml`
(see [Versioning and release automation](#versioning-and-release-automation)).

## Installing

### Container image (GHCR)

```sh
docker pull ghcr.io/expressir/expressir-rs:2.5.37
docker run --rm ghcr.io/expressir/expressir-rs:2.5.37 version
# expressir 2.5.37

docker run --rm ghcr.io/expressir/expressir-rs:2.5.37 help

# Parse a schema from the mounted working directory
docker run --rm -v "$PWD:/work" ghcr.io/expressir/expressir-rs:2.5.37 parse /work/schema.exp

# Format from stdin (no volume mount needed)
cat schema.exp | docker run --rm -i ghcr.io/expressir/expressir-rs:2.5.37 format -
```

Tags:

- `2.5.37` — one immutable tag per release (`<version>`, without the `v`);
- `2.5` — the latest release on the `<major>.<minor>` line;
- `latest` — the latest stable release (not moved by prerelease versions).

The manifest lists both `linux/amd64` and `linux/arm64`. The runtime is
`debian:bookworm-slim` running as the non-root `expressir` user (uid/gid
10001) with the CLI at `/usr/local/bin/expressir`, the header at
`/usr/local/include/expressir.h`, and the cdylib at
`/usr/local/lib/libexpressir.so` (registered with `ldconfig`). The workdir
is `/work` and the entrypoint is `expressir`, so arguments after the image
name are CLI subcommands. Bind-mounted output directories must be writable
by uid 10001 (or run with `-u "$(id -u):$(id -g)"`).

The GHCR package starts private on its first publish; the owner flips its
visibility to public once (see [Owner one-time steps](#owner-one-time-steps)).

### Homebrew formula

The formula pins the immutable crates.io tarball of one version and builds
the CLI with `cargo install` (`depends_on "rust" => :build`). It is
published to the `expressir/tap` tap (`expressir/homebrew-tap`,
`Formula/expressir.rb`) by the distribution workflow and attached to every
GitHub release as `expressir.rb`.

Once `expressir/homebrew-tap` exists and the release workflow has run:

```sh
brew tap expressir/tap
brew trust expressir/tap                # Homebrew 7+ only; older brew has no trust step
brew install expressir/tap/expressir
brew test expressir/tap/expressir
expressir version
```

Homebrew 7 no longer installs a formula from a bare path
(`brew install --formula ./expressir.rb` is refused), so the fallback
before the tap exists — and the recipe CI uses — is a throwaway local tap:

```sh
curl -fsSL -o expressir.rb \
  https://github.com/expressir/expressir-rs/releases/download/v2.5.37/expressir.rb
brew tap-new local/expressir --no-git
cp expressir.rb "$(brew --repo local/expressir)/Formula/expressir.rb"
brew trust local/expressir              # Homebrew 7+ only
brew install local/expressir/expressir
brew test local/expressir/expressir
```

The same two-step works for the in-tree template
(`packaging/homebrew/expressir.rb`) in place of the release asset.

### Cargo / crates.io

```sh
cargo install expressir --locked
expressir version
```

The release workflow publishes the crate to crates.io: merging the
release-plz release PR runs release-plz (crates.io trusted publishing; the
owner registers the trusted publisher once on crates.io) and cuts the
`v<version>` tag and GitHub release.

## CLI binary

The standalone CLI is std-only argument dispatch with no extra
dependencies:

```sh
cargo build --release --bin expressir
target/release/expressir help
```

Every subcommand reads EXPRESS (or Part 21) content from a file or `-`
(stdin) and writes to stdout:

```text
expressir parse <input>            the model-hash wire (JSON)
expressir format <input>           the rendered EXPRESS text
expressir format-stripped <input>  the text without remarks
expressir check <input> [dialect]  the checker findings (JSON)
expressir check-sarif <input> [d]  the SARIF 2.1.0 report for the findings
expressir receipt <input>...       a clause-cited validation receipt (canonical JSON;
                                   --dialect D selects the ISO 10303-11 edition)
expressir resolve <input>          the resolved wire with _gate_fills (JSON)
expressir lsp-symbols <input>      the document-symbol rows (JSON)
expressir lsp-inventory <input>    the navigation inventory (JSON)
expressir p21-parse <input>        the Part 21 inventory (JSON)
expressir p21-write <input>        the verbatim Part 21 round trip
expressir xref <schema> <p21>      the eengine-style cross-reference report
expressir owl <input>              the OWL 2 Turtle rendering
expressir json-schema <input>      the JSON Schema 2020-12 document
expressir shacl <input> [format]   the SHACL 1.0 shapes graph (turtle/jsonld/context)
expressir jsonld <input>           the JSON-LD @context document
expressir expressg <input> [scope] [schema]  the EXPRESS-G DIM 0.2 document(s) (scope: entity|schema|pages)
expressir expressg-render <dim>    render a DIM 0.2 JSON document to SVG via etassia
expressir version                  the engine version
expressir help                     the usage text
```

Example:

```sh
echo 'SCHEMA demo; ENTITY e; END_ENTITY; END_SCHEMA;' | expressir format -
expressir parse schema.exp | jq .schemas[0].name
```

The release workflow's `binaries` job builds platform archives for the
legacy `v0.x` tag line; v2.x tags are distributed through crates.io, the
container image, and the Homebrew formula.

## C ABI and header

`include/expressir.h` declares the stable JSON-in/JSON-out C ABI
(expressir#620) exported from `src/ffi/c_express.rs`: all 68 `expr_*`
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

The container image ships the Linux cdylib and the header at the standard
prefix paths (`/usr/local/lib/libexpressir.so`,
`/usr/local/include/expressir.h`), so C consumers can compile inside a
container with `-I/usr/local/include -L/usr/local/lib -lexpressir`, or
copy the header and library out of the image for a local build.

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

## SHACL, JSON-LD and vertical profiles

The SHACL 1.0 shapes graph and JSON-LD context emitters (expressir#1093)
are implemented in the Rust core (`src/interop.rs`) with byte-for-byte
parity against the Ruby `Expressir::Interop::Shacl` and
`Expressir::Interop::JsonLd` exporters, and exposed on every tier:

| Tier | Surface |
| --- | --- |
| Rust core | `interop::shacl_json(schema_json, base_iri)` (Turtle), `interop::shacl_jsonld_json(schema_json, base_iri, pretty)`, `interop::jsonld_context_json(schema_json, base_iri, pretty)`, `interop::shacl_export_json(schema_json, base_iri, format, pretty)` |
| C ABI | `expr_shacl(schema_json, base_iri, format, pretty)`, `expr_jsonld(schema_json, base_iri, pretty)` |
| PyO3 | `shacl(schema_json, base_iri=None, format=None, pretty=True)`, `jsonld(schema_json, base_iri=None, pretty=True)` |
| wasm | `shacl(schema_json, base_iri, format, pretty)`, `jsonld(schema_json, base_iri, pretty)` |
| CLI | `expressir shacl <input> [format]`, `expressir jsonld <input>` |

Options and errors:

- `base_iri` NULL / `None` / empty selects the shared RDF-family default
  `https://expressir.org/owl/{schema.id}#`; an explicit value overrides
  it for all three exports (matching `expressir export-shacl
  --base-iri`).
- `format` selects the emitter: `turtle` (or NULL / empty, the default)
  is the SHACL shapes graph in Turtle, `jsonld` the same shapes graph
  serialized as JSON-LD, and `context` the JSON-LD `@context` document
  (the same document `expr_jsonld` returns). Format names are
  case-insensitive; an unknown format is an error (NULL + last_error on
  the C ABI, `ExpressirError`/throw on Python/TS).
- `pretty` (non-zero / `True`) selects pretty-printed JSON for the JSON
  formats, matching the Ruby default; zero/`False` emits compact JSON.
- The wire input may be a single schema node (what `expr_parse_schema`
  yields in `schemas[0]`, like `expr_owl`/`expr_json_schema`) or an
  ExpFile/repository wire (`{"schemas": [...]}`). In the ExpFile form
  the first schema is rendered and its siblings resolve `USE FROM` /
  `REFERENCE FROM` interface items exactly as the Ruby exporter does
  through the schema's parent ExpFile; a lone schema node has no
  siblings to resolve against.
- Malformed JSON, a non-object input, an ExpFile with no schema, or an
  unknown format returns the error contract's NULL/exception.

Vertical profiles (`dpp-espr`, `ap242`, `ifc`) are intentionally
orchestration over these primitives rather than a core export:

- The manifests under `profiles/*.yaml` (standards, roadmap, checks,
  artifacts, boundaries, fixtures, corpus hook) and the runner/report
  (`Expressir::Profiles::Manifest`, `Runner`, `Report`) are Ruby/CLI
  code in the `expressir` repository: YAML loading, filesystem corpus
  discovery, artifact writing, the deterministic text/JSON report and
  the clause-cited `ValidationReceipt` are host-side orchestration that
  has no place in the JSON-in/JSON-out core ABI.
- Every primitive the profile checks call is available on all tiers:
  `checker`/`dialect` (`expr_check` with a dialect), P21 `p21`
  (`expr_parse_population`, `expr_validate_population`,
  `expr_validate_population_semantic`, `expr_type_population`), `p28`
  (`expr_xsd_xml`, `expr_uos_xml`, `expr_uos_parse`), the `exports`
  formats (`expr_json_schema`, `expr_owl`, `expr_shacl`,
  `expr_jsonld`, `expr_xsd_xml`) and the profile fixtures' schemas. The
  profile report's export artifacts (including `{schema}.shacl.ttl` and
  `{schema}.jsonld.context.json`) therefore render byte-identically
  from any tier.
- Consumers that need profile execution outside Ruby invoke the
  primitives above with the same manifest inputs and render their own
  report; adding a profile manifest does not require a core change.

Verification: `cargo test --test interop_shacl` checks the committed
Ruby-generated goldens (default and explicit base IRI, pretty and
compact JSON-LD, shapes and context, the three vertical-profile
fixtures, the Annex H schema, a construct-rich schema and cross-schema
interface resolution) plus option and error coverage without Ruby;
`RUST_MIN_STACK=67108864 EXPRESSIR_DIR=<expressir checkout> cargo test
--test interop_parity` replays the Ruby lane over every `.exp` fixture
in the expressir corpus.

## EXPRESS-G DIM 0.2 and the etassia renderer

The EXPRESS-G (ISO 10303-11:2004 Annex D) emitters (expressir#1092,
porting the Ruby `Expressir::Interop::Expressg`) are implemented in the
Rust core (`src/interop/expressg/`) with byte-for-byte parity against
the Ruby emitter over the Annex J, j-example, `set_theory_schema` and
construct-rich fixtures, and exposed on every tier:

| Tier | Surface |
| --- | --- |
| Rust core | `interop::expressg::entity_json(wire_json, schema, options)`, `schema_json(wire_json, schema, options)`, `pages_json(wire_json, schema, options)`, `render_svg(document_json, options)` (native), `dim::errors(&document)` |
| C ABI | `expr_expressg_entity(wire_json, schema, options_json)`, `expr_expressg_schema(wire_json, schema, options_json)`, `expr_expressg_pages(wire_json, schema, options_json)`, `expr_expressg_render(document_json, options_json)`, `expr_expressg_render_error_kind()` |
| PyO3 | `expressg_entity(wire_json, schema=None, options=None)`, `expressg_schema(...)`, `expressg_pages(...)`, `expressg_render(document_json, options=None)`, `expressg_render_error_kind()` |
| wasm | `expressg_entity(wire_json, schema, options_json)`, `expressg_schema(...)`, `expressg_pages(...)` — DIM documents only (no process execution) |
| CLI | `expressir expressg <input> [scope] [schema]`, `expressir expressg-render <dim.json>` |

Documents and options:

- `entity_json` emits the entity-level DIM 0.2 document of one schema
  (`Expressir::Interop::Expressg.entity_json`). `schema_json` emits the
  schema-level diagram over the CLI entry set
  (`schema_level_entries`): the selected schema (`schema` non-empty) or
  every schema of the wire (`schema` empty), followed by the
  `USE`/`REFERENCE` interface targets that are not loaded in the wire.
  `pages_json` emits the page documents array (`Pages#export_json`).
- The wire input may be a full ExpFile wire (`{"schemas": [...]}`,
  where sibling schemas resolve `USE`/`REFERENCE FROM` interfaces and
  `schema` selects the schema) or a single schema node (the Python/TS
  `parse_schema(...)["schemas"][0]` form, with no repository scope —
  matching the Ruby lone-`Schema.from_hash` hydration). Explicit page
  plans read the schema's `__expressg` `remark_items`, so the wire must
  carry attached remarks (the parse → `attach_remarks` pipeline, as in
  the Ruby `Parser.from_file`).
- Options JSON (object or null; omitted/null fields use the Ruby
  defaults): entity `title`/`description` (string, `false` to omit the
  field, null for the default); schema `title`/`description`/`graph_id`
  (string or null; `title`/`description` also accept `false`); pages
  `max_nodes` (default 20, clamped to at least 1), `include_schema_level`
  (default false) and `plan` (`"auto"`, `"remarks"`, or null for the
  Ruby default: the `__expressg` remarks when the schema has them, else
  automatic pagination by connected components and the size budget).
- Page plans, diagnostics, the `RemarkPlan` writer and the `Survey`
  directory scan are Ruby/CLI/MCP orchestration over these documents;
  the existing Ruby `export-expressg` / `export-expressg-svg` CLI and
  MCP surfaces are unchanged.

Renderer bridge (`render_svg` / `expr_expressg_render` /
`expressg_render`) and etassia discovery:

- The document is validated first with the Ruby renderer's
  `InvalidDocumentError` semantics: malformed JSON, a non-object
  document, or any `dim` other than `"0.2"` is rejected before engine
  discovery.
- The core bridge is language-neutral: it discovers an external etassia
  executable from `EXPRESSIR_ETASSIA_BIN` (step 1 of the Ruby
  `Renderer`), then `etassia` on `PATH` (step 5), invokes
  `etassia render FILE --output OUT` in a private temporary directory,
  and checks the produced SVG (non-empty, starts with `<`).
- The Ruby renderer's in-process gem steps (`etassia` / `etassia-native`
  loaded in-process, the `EXPRESSIR_ETASSIA_LIB` checkout path, and the
  child Ruby bridge) are Ruby-tier only; they cannot apply to the
  native C/Python/wasm core. Install an etassia executable (or set
  `EXPRESSIR_ETASSIA_BIN`) for SVG rendering from any tier; the DIM
  documents themselves need no engine.
- Typed errors match the Ruby classes: `invalid_document` (document
  validation), `unavailable` (no engine, or `EXPRESSIR_ETASSIA_BIN`
  is not an executable), `unsupported` (the engine predates DIM 0.2:
  an `unknown field` naming a DIM 0.2 field, or a message matching the
  Ruby unsupported patterns), and `render` (non-zero exit, no SVG
  written, or invalid SVG output). On the C ABI a failure returns NULL
  with `expr_last_error` holding the message and
  `expr_expressg_render_error_kind` returning the kind (`""` after a
  success); the Python surface maps the kind to the typed exception
  hierarchy; the wasm surface exposes DIM emission only.
- `options_json` may carry `env` (an object of string/null environment
  overrides, the Ruby `Renderer.new(env:)` hash): when present, engine
  lookups read only that map (except `PATH`, which falls back to the
  process environment when absent), and its entries are passed to the
  child process.
- The wasm surface has no process execution: it exposes `expressg_entity`,
  `expressg_schema` and `expressg_pages` only, and the core
  `render_svg` reports `unavailable` when compiled for wasm32.

Verification: `cargo test --test interop_expressg` checks the committed
Ruby-generated goldens (Annex J `annex_j1`-`annex_j4`, `j_example1`
entity/schema, `j_example2` schema, `set_theory_schema` entity and page
plan, the construct-rich inline schemas — including the Annex D
branch-group and constraint-mark audit fixtures (`annex_d_branches`,
`annex_d_constraints`: one ONEOF/AND marker per branch group, AND
chains flattened, nested ONEOF groups, ANDOR unmarked, and `*` on
rule-parameter entities, qualified UNIQUE references, WHERE-referenced
explicit/derived/inverse attributes, WHERE-constrained types and UNIQUE
aggregates, synced with expressir#1113) — unloaded interface targets,
lone-schema-node documents, title/description/graph_id options and the
`Dim.errors` messages) without Ruby; `cargo test --test
expressg_renderer` covers the renderer validation, discovery and typed
errors (with a fake etassia executable on unix); `RUST_MIN_STACK=67108864
EXPRESSIR_DIR=<expressir checkout> cargo test --test interop_parity`
replays entity, schema and page documents against the Ruby lane over
every `.exp` fixture in the corpus.

## SARIF, validation receipts and the orchestration boundary

expressir#1102 closes the remaining CLI/Ruby-only surface gap by moving
the core-appropriate serialization into the Rust core and documenting
the rest as CLI/Ruby orchestration over core primitives:

| Capability | Tier placement | Rust core (`src/`) | C ABI | PyO3 / wasm | CLI binary | Ruby/CLI orchestration |
| --- | --- | --- | --- | --- | --- | --- |
| SARIF 2.1.0 report of checker findings | Core API | `sarif::{check_sarif, check_sarif_for_wire, check_sarif_json}` ports `Expressir::Express::CheckSarif` | `expr_check_sarif` | PyO3 `check_sarif`, wasm `check_sarif` | `expressir check-sarif <input> [dialect]` | `expressir validate check --format sarif`, composite GitHub Action (a thin wrapper over the CLI) |
| Receipt canonical JSON + digest | Core API | `receipt::{canonical_json, canonicalize, digest_for}` | `expr_receipt_canonical`, `expr_receipt_digest` | PyO3/wasm `receipt_canonical`, `receipt_digest` | — (used by `receipt`) | Ruby `Expressir::Receipt.generate` remains the reference implementation |
| Receipt build + verify (clause-cited findings, file digests, summary, digest) | Core API | `receipt::{build_receipt, verify_receipt, clause_for, summarize}` | `expr_receipt_build`, `expr_receipt_verify` | PyO3/wasm `receipt_build`, `receipt_verify` | `expressir receipt <input>... [--dialect D]` | `expressir receipt`, `expressir verify-receipt` (disk path resolution, `--output`, text report) |
| Ed25519 signing / verification | Host crypto boundary | `receipt::{signature_bytes, attach_signature_json}` give the exact canonical bytes and attach `{alg, value}` | `expr_receipt_signature_bytes`, `expr_receipt_attach_signature` | PyO3/wasm `receipt_signature_bytes`, `receipt_attach_signature`; `verify` takes `signature_valid` | docs only (no crypto dependency) | Ruby OpenSSL `--sign` / `--key`; `expressir verify-receipt --verify-signature` |
| Workspace manifest receipt (schema + P21 datasets + mappings) | Orchestration | — (uses `receipt::digest_for` / checker primitives) | — | — | — | `expressir receipt MANIFEST` (`Expressir::Receipt`) |
| LER packages, schema manifests, `doctor` | Orchestration | — | — | — | — | `expressir package`, `expressir manifest`, `expressir doctor` |
| SMRL XML index, changes import/validate | Orchestration | — | — | — | — | `expressir xml-index`, `expressir changes import|validate` |
| GitHub Action (`action.yml`) | Orchestration | — | — | — | wraps `validate check --format sarif` | `expressir/expressir@v<version>` composite action |

### SARIF 2.1.0

`src/sarif.rs` is a byte-for-byte port of
`Expressir::Express::CheckSarif` (expressir#1040):

- `check_sarif(repository_wire, findings, options)` renders the SARIF
  2.1.0 document; `check_sarif_for_wire` runs the core checker over the
  wire first. Findings are the `expr_check` array (`{id, severity,
  schema, message}`); an optional `"node"` field — a JSON pointer into
  the repository wire or an object `{source_offset, source_length, id}`
  — reproduces the Ruby-walk node regions. `node_regions` on the
  `expr_check_sarif` option object attaches the core checker's own node
  pointers.
- Options: `tool_version` (default the engine version), `cwd` (the
  `Dir.pwd` artifact-URI base; default the process working directory),
  `sources` (object mapping each schema `file` path to its source text
  — supplies regions; unreadable paths yield region-less results like
  Ruby), `pretty` (default true) and `node_regions` (default false).
- The document is deterministic: results sort by uri, start line/column,
  rule id and message; rules sort by id; rule metadata uses the same 42
  `NoteCatalog` ids with descriptions and clauses; `columnKind` is
  `unicodeCodePoints`.
- Parity: `tests/check_sarif.rs` checks Ruby-generated goldens for both
  lanes (core-note schema fallback, matching `validate check --format
  sarif` on the native lane; Ruby-walk node regions), a clean document,
  the 1994 dialect and a construct-rich schema, and replays the Ruby
  lane live with `EXPRESSIR_DIR` set.

### Validation receipts

`src/receipt.rs` is a port of `Expressir::ValidationReceipt`
(expressir#1041) over the core checker's node-bearing findings:

- Canonical JSON (`canonical_json`, `canonicalize`) sorts object keys
  recursively with compact separators; `receipt_digest` is SHA-256 over
  the canonical receipt without `receipt_digest` and `signature`.
- `build_receipt` takes `{files: [{path, source}] | {path: source},
  dialect?, tool_version?, grammar_digest?, generated_at?}` and returns
  the canonical receipt (findings sorted and clause-cited with 1-based
  line and byte column, file digests, summary, `receipt_digest`).
  Sources are supplied by the caller, so the same build runs natively,
  in Python and in wasm; the CLI reads files and computes display paths.
- `verify_receipt` performs every non-cryptographic Ruby verifier step:
  `receipt_version`, `receipt_digest`, file digests (with basename/order
  overrides), re-run findings and summary equality, and the signature
  structure checks.
- **Signing boundary.** The core adds no crypto dependency and never
  loads keys. `signature_bytes(receipt)` returns the exact canonical
  UTF-8 bytes an Ed25519 signature covers (the canonical receipt without
  `signature`, including `receipt_digest`); the host signs or verifies
  them with its own crypto library (Ruby OpenSSL in the CLI, Node
  `crypto`/WebCrypto, Python `cryptography`, a Rust consumer's crate of
  choice). `attach_signature` adds `{"alg": "ed25519", "value":
  "<base64>"}` and re-canonicalizes. `verify` accepts `signature_valid`
  (the host's verdict over `signature_bytes`): true → `verified`, false
  → `invalid`; absent behaves like Ruby's no-key path (`missing_key`).
  Unsupported algorithms and malformed/base64-invalid values are
  rejected with the Ruby messages.
- Parity: `tests/receipt_parity.rs` checks Ruby-generated receipt and
  verification-report goldens byte-for-byte (single and multi-file,
  clean, dialect 1994, construct-rich), and with `EXPRESSIR_DIR` set
  replays the Ruby lane live, including Ruby signing the Rust
  signature bytes and verifying the Rust-attached signed receipt.

### Orchestration-only surfaces

The following stay CLI/Ruby surfaces by design (orchestration over the
core primitives above — filesystem discovery, YAML manifests, archives,
network/process integration):

- `expressir doctor` (workspace readiness report + starter manifest),
  LER package read/write (`expressir package`), schema manifests
  (`expressir manifest`), and the unified workspace receipt
  (`expressir receipt MANIFEST`, which runs schema, Part 21 dataset and
  mapping validators in Ruby).
- `expressir xml-index` (SMRL XML corpus index) and `expressir changes
  import|validate` (eengine changes import).
- The composite GitHub Action (`action.yml`): installs the Ruby gem and
  runs `validate check --format sarif`, then posts the summary and
  annotations from the SARIF document — a CI wrapper, not an engine
  surface.
- `expressir verify-receipt` disk resolution/`--format text` output and
  `expressir receipt --sign/--output` (Ed25519 via Ruby OpenSSL, file
  writing).

## Docker

`Dockerfile` is a multi-stage build:

- **builder** (`rust:1-bookworm`): copies `Cargo.toml`, `Cargo.lock`,
  `build.rs`, `src/`, and `assets/` (the embedded grammar tables) and
  runs `cargo build --release --locked --bin expressir --lib`;
- **runtime** (`debian:bookworm-slim`): installs `ca-certificates`,
  creates the non-root `expressir` user (uid/gid 10001), and copies
  the CLI to `/usr/local/bin/expressir`, the cdylib to
  `/usr/local/lib/libexpressir.so`, and the header to
  `/usr/local/include/expressir.h`. It also stamps the OCI labels
  (`org.opencontainers.image.source` links the GHCR package to this
  repository; `org.opencontainers.image.version` comes from the
  `EXPRESSIR_VERSION` build argument, default `dev`).

```sh
# Build the image of the checked-out crate version
version="$(awk -F'"' '/^version = "/ { print $2; exit }' Cargo.toml)"
docker build --build-arg EXPRESSIR_VERSION="$version" -t "expressir:$version" .
docker run --rm "expressir:$version" version
docker run --rm "expressir:$version" help

# Run the full image smoke test (non-root identity, CLI/header/lib layout,
# version, help, format/parse over stdin, and a read-only bind mount)
scripts/container_smoke_test.sh "expressir:$version" "$version"

# Parse a schema from the mounted working directory
docker run --rm -v "$PWD:/work" "expressir:$version" parse /work/schema.exp

# Format from stdin (no volume mount needed)
cat schema.exp | docker run --rm -i "expressir:$version" format -
```

The workdir inside the image is `/work`, and the entrypoint is
`expressir`, so arguments after the image name are CLI subcommands. The
container reads and writes only paths the caller mounts; it runs as
uid 10001, so bind-mounted output directories must be writable by that
user (or run with `-u "$(id -u):$(id -g)"`).

`.dockerignore` keeps the build context to the crate inputs (no
`target/`, tests, examples, or repository metadata). The published
multi-arch image is built natively per platform by
`.github/workflows/distribution.yml` (no QEMU): one build job on
`ubuntu-latest` for `linux/amd64`, one on `ubuntu-22.04-arm` for
`linux/arm64`, each pushing by digest, then `docker buildx imagetools
create` assembles the tagged manifest list.

## Homebrew

`packaging/homebrew/expressir.rb` is the formula template for macOS and
Linux. It builds the CLI from the released crates.io tarball with
`cargo install` and a `rust` build dependency:

```ruby
url "https://static.crates.io/crates/expressir/expressir-2.5.37.crate"
sha256 "541e1164b85f5ca66a4cea40fc8a59795056cfb5d25472c4fd2447a0161e4655"
```

`url` and `sha256` are never hand-edited: `scripts/update_homebrew_formula.sh`
downloads the crates.io tarball for a version, verifies that its packaged
`Cargo.toml` carries that version, and rewrites the pair (crates.io
tarballs are immutable, so the checksum is stable for a version):

```sh
scripts/update_homebrew_formula.sh 2.5.37   # rewrite packaging/homebrew/expressir.rb
scripts/update_homebrew_formula.sh --check  # verify the in-tree pin against crates.io
```

Writing elsewhere (used by the release workflow to build the tap formula):

```sh
scripts/update_homebrew_formula.sh 2.5.37 --output /tmp/expressir.rb
```

The formula's test block runs `expressir version` and formats a small
schema. The `head` stanza builds from `main`.

### Published formula and the tap

`expressir/homebrew-tap` (tap name `expressir/tap`) carries
`Formula/expressir.rb`. It is a separate repository so that formula
publishes do not add commits to `expressir-rs` main — release-plz runs
with `release_always = true`, so any main commit would queue a new patch
release. The in-tree template therefore stays the starting point for every
release; the workflow regenerates the release formula from it and the
in-tree file is refreshed by running the script when convenient:

```sh
scripts/update_homebrew_formula.sh "$(awk -F'"' '/^version = "/ { print $2; exit }' Cargo.toml)"
```

Install paths:

```sh
# Published tap (once expressir/homebrew-tap exists)
brew tap expressir/tap
brew trust expressir/tap                    # Homebrew 7+ only
brew install expressir/tap/expressir
brew test expressir/tap/expressir

# Tap-less: a throwaway local tap around the release asset
curl -fsSL -o expressir.rb \
  https://github.com/expressir/expressir-rs/releases/download/v2.5.37/expressir.rb
brew tap-new local/expressir --no-git
cp expressir.rb "$(brew --repo local/expressir)/Formula/expressir.rb"
brew trust local/expressir                  # Homebrew 7+ only
brew install local/expressir/expressir
brew test local/expressir/expressir
```

Homebrew 7 refuses to load formulae from paths or URLs
(`brew install --formula ./expressir.rb`), which is why both paths go
through a tap. `brew trust` accepts the third-party tap non-interactively;
on Homebrew 6 and earlier the command does not exist and no trust step is
needed.

## Versioning and release automation

The release train is:

1. A push to `main` runs `.github/workflows/release.yml`: the P21
   compile-parity gate runs, then release-plz opens (or updates) the
   release PR with the next version and changelog.
2. Merging the release PR pushes the release commit to `main`; release-plz
   publishes the crate to crates.io, creates the GitHub release, and
   pushes the tag `v<version>` whose name matches the `Cargo.toml`
   version.
3. The tag push triggers two fan-outs:
   - `.github/workflows/core-tag-fanout.yml` bumps the `expressir-rs`
     submodule in `expressir-py` and `expressir-ts`;
   - `.github/workflows/distribution.yml` publishes the container image
     and the Homebrew formula described below.

### Distribution workflow (`distribution.yml`)

`resolve` validates the tag (the tagged `Cargo.toml` version must equal
`v<version>`, so legacy `v0.1.x` ext-pin tags skip the fan-out), then:

- **Container image** (`container-build` → `container-manifest` →
  `container-published-smoke`):
  - builds `linux/amd64` on `ubuntu-latest` and `linux/arm64` on
    `ubuntu-22.04-arm`, pushing each by digest to
    `ghcr.io/expressir/expressir-rs` (the OCI labels carry the repository
    source, version, and commit);
  - smoke tests each pushed digest with
    `scripts/container_smoke_test.sh` (non-root uid 10001, CLI + header +
    cdylib, `version`, `help`, `format`/`parse`, bind mount);
  - assembles the multi-arch manifest with tags `<version>`,
    `<major>.<minor>`, and `latest` (prerelease versions do not move
    `latest`), then asserts both platforms are in the manifest;
  - pulls `<version>` from GHCR and repeats the smoke test on both
    architectures.
- **Homebrew formula** (`formula-generate` → `formula-smoke` →
  `formula-publish` → `tap-smoke`):
  - `formula-generate` runs `scripts/update_homebrew_formula.sh <version>`
    (waiting up to 10 minutes for the crates.io tarball to appear after
    the tag) and uploads the generated formula as an artifact;
  - `formula-smoke` installs the generated formula through a throwaway
    `local/expressir-smoke` tap with `brew style`, `brew install`, and
    `brew test` on `macos-latest` and `ubuntu-latest`, then checks
    `expressir version` and `expressir format`;
  - `formula-publish` attaches `expressir.rb` to the `v<version>` GitHub
    release and, when `expressir/homebrew-tap` exists, commits and pushes
    `Formula/expressir.rb` there (idempotent: a re-run for the same
    version with identical content is a no-op);
  - `tap-smoke` installs `expressir/tap/expressir` from the published tap
    on `macos-latest` and `ubuntu-latest` and repeats the test.

The workflow does not run on a schedule and does not depend on any secret
other than the existing tokens: `GITHUB_TOKEN` (GHCR push, release asset
upload, pull smoke tests) and `EXPRESSIR_CI_PAT_TOKEN` (push to the tap
repository).

Pull requests touching `.github/workflows/distribution.yml`, `Dockerfile`,
`.dockerignore`, `packaging/homebrew/expressir.rb`, the two distribution
scripts, or this guide run the same builds and smoke tests without
logging in or publishing: both container platforms build with `load: true`
and are smoke tested locally, and the in-tree formula is checked against
crates.io and installed/`brew test`ed on macOS and Linux.

### Replaying or rehearsing a release

```sh
# Re-run distribution for an existing release tag (e.g. the first publish
# after this workflow lands, or to repair a failed publish)
gh workflow run distribution.yml -f tag=v2.5.37

# Rehearse the build and smoke tests without pushing the image or formula
gh workflow run distribution.yml -f tag=v2.5.37 -f skip_publish=true
```

A manual dispatch builds the container image from the source tree of the
tag input while running the workflow's scripts from the ref the dispatch
is started on (`main`), so older release tags publish faithfully even
after the distribution steps evolve.

### Owner one-time steps

- **Tap repository**: create the public `expressir/homebrew-tap`
  repository (an empty repository with a `main` branch is enough; the
  workflow creates `Formula/expressir.rb` on the first publish) and make
  sure `EXPRESSIR_CI_PAT_TOKEN` can push to it. Until the repository
  exists, `formula-publish` emits a notice, skips the tap push, and the
  formula is still attached to the GitHub release as `expressir.rb`.
- **GHCR visibility**: the first push creates the
  `ghcr.io/expressir/expressir-rs` package as private. After the first
  publish (or on the following release), set the package visibility to
  public in the package settings
  (`https://github.com/orgs/expressir/packages/container/expressir-rs/settings`)
  so anonymous `docker pull` works.

## Verification

```sh
cargo test --test c_abi_header      # header drift gate (no cbindgen needed)
cargo test --test c_express_abi     # C ABI behavior smoke test
cargo test --test interop_shacl     # SHACL/JSON-LD Ruby-golden parity (no Ruby needed)
cargo test --test interop_expressg  # EXPRESS-G DIM 0.2 Ruby-golden parity (no Ruby needed)
cargo test --test expressg_renderer # EXPRESS-G renderer bridge typed errors
cargo test --test cli_binary        # CLI subcommands through the binary
cargo clippy --all-targets
cargo fmt --all --check

ruby -c packaging/homebrew/expressir.rb
brew style packaging/homebrew/expressir.rb
scripts/update_homebrew_formula.sh --check

version="$(awk -F'"' '/^version = "/ { print $2; exit }' Cargo.toml)"
docker build --build-arg EXPRESSIR_VERSION="$version" -t "expressir:$version" .
scripts/container_smoke_test.sh "expressir:$version" "$version"

bash -n scripts/update_homebrew_formula.sh scripts/container_smoke_test.sh
actionlint .github/workflows/distribution.yml   # if actionlint is installed
```

`scripts/container_smoke_test.sh` also takes a third argument with the
expected `uname -m` inside the container (`x86_64` for `linux/amd64`,
`aarch64` for `linux/arm64`); the workflow passes it so each platform leg
proves the manifest resolved to its own architecture.
