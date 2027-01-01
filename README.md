# expressir-rs

The Rust core for [expressir](https://github.com/expressir/expressir): EXPRESS
(ISO 10303-11) schema parsing and lutaml wire-model emission on
[parsanol](https://github.com/parsanol/parsanol-rs).

[![License](https://img.shields.io/github/license/expressir/expressir-rs.svg)](https://github.com/expressir/expressir-rs/blob/main/LICENSE)
[![CI](https://github.com/expressir/expressir-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/expressir/expressir-rs/actions/workflows/ci.yml)

## Purpose

expressir's Ruby parser spends most of its time in tree conversion.
The **expressir** crate (this repository, expressir-rs) moves that work into Rust: it parses EXPRESS sources on the
parsanol packrat engine (grammar embedded from the Ruby tier) and emits
the sparse lutaml wire JSON — the exact shape
`Expressir::Model::ExpFile#to_hash` produces — so Ruby hydrates with
`ExpFile.from_hash` and gets a byte-identical model to the Ruby parse
path.

## Architecture

- `src/lib.rs` — `ParsedTree`: parse, extract, and `to_model_json`
- `src/extract.rs` — declaration-level extraction (Phase-1 skeleton)
- `src/model_json.rs` + `src/model_json/*` — the wire-JSON emitter,
  split to mirror the Ruby model hierarchy
  (`declarations`, `data_types`, `expressions`, `statements`)
- `src/walk.rs` — arena navigation helpers over the parslet-shaped tree
- `assets/express-grammar.json` — the serialized EXPRESS grammar
  (regenerate with `bundle exec rake expressir:grammar:dump`; CI fails
  on drift)

## Interop emitters and vertical profiles

`src/interop.rs` carries the interop writers over the model-hash wire:
OWL 2 Turtle, JSON Schema 2020-12, the interface GraphViz DOT, and the
SHACL 1.0 shapes graph with its JSON-LD serialization and JSON-LD
`@context` (`shacl_json`, `shacl_jsonld_json`, `jsonld_context_json`,
`shacl_export_json`). The SHACL and JSON-LD emitters match the Ruby
`Expressir::Interop::Shacl` / `Expressir::Interop::JsonLd` output
byte-for-byte (`tests/interop_shacl.rs` golden gate and the
`tests/interop_parity.rs` corpus gate) and are exposed on the C ABI
(`expr_shacl`, `expr_jsonld`), the PyO3 module (`shacl`, `jsonld`), the
wasm surface (`shacl`, `jsonld`) and the CLI (`shacl`, `jsonld`).
(`expr_shacl`, `expr_jsonld`), the PyO3 module (`shacl`, `jsonld`), the
wasm surface (`shacl`, `jsonld`) and the CLI (`shacl`, `jsonld`).

EXPRESS-G (ISO 10303-11:2004 Annex D) emission in DIM 0.2 lives in
`src/interop/expressg/`: the entity-level diagram (`entity_json`), the
schema-level diagram over the CLI entry set (`schema_json`), the
`__expressg` page plan and page documents (`pages_json`), the DIM 0.2
structural validator (`dim::errors`) and a renderer bridge
(`render_svg`) for the external etassia engine. The Rust emitters match
the Ruby `Expressir::Interop::Expressg` output byte-for-byte
(`tests/interop_expressg.rs` golden gate and the `tests/interop_parity.rs`
corpus gate) and are exposed on the C ABI (`expr_expressg_entity`,
`expr_expressg_schema`, `expr_expressg_pages`, `expr_expressg_render`,
`expr_expressg_render_error_kind`), the PyO3 module (`expressg_entity`,
`expressg_schema`, `expressg_pages`, `expressg_render`), the wasm
surface (`expressg_entity`, `expressg_schema`, `expressg_pages` — DIM
documents only; wasm has no process execution for the renderer) and
the CLI (`expressg`, `expressg-render`). The renderer bridge discovers
an external etassia executable through `EXPRESSIR_ETASSIA_BIN` then
`etassia` on `PATH`, invokes `etassia render FILE --output OUT`, and
classifies failures into the Ruby renderer's typed errors
(`invalid_document`, `unavailable`, `unsupported`, `render`); the Ruby
tier's in-process gem discovery (`etassia` / `etassia-native`,
`EXPRESSIR_ETASSIA_LIB`) stays Ruby-only. The `Survey` /
`RemarkPlan#write` filesystem orchestration and the existing Ruby/CLI/MCP
`export-expressg` surfaces are unchanged. See
[docs/distribution.md](docs/distribution.md#express-g-dim-02-and-the-etassia-renderer).

The 2027 vertical profiles (`dpp-espr`, `ap242`, `ifc`) are intentionally
orchestration: the manifests (`profiles/*.yaml`) and the
`Expressir::Profiles::Runner` (YAML loading, report rendering, artifact
files and the clause-cited validation receipt) stay in the Ruby/CLI
tier, while every core primitive they run — checker and dialect checks,
P21 validation, P28 XSD/uos, and the JSON Schema/OWL/SHACL/JSON-LD
exports — is available on every tier. See
[docs/distribution.md](docs/distribution.md#shacl-json-ld-and-vertical-profiles)
for the boundary and the per-tier surface.

## SARIF, validation receipts and the orchestration boundary

`src/sarif.rs` ports `Expressir::Express::CheckSarif` (SARIF 2.1.0 for
checker findings, with schema-fallback or offending-node regions) and
`src/receipt.rs` ports `Expressir::ValidationReceipt` (canonical JSON,
digest, clause-cited findings, summary, verification). Both are
byte-for-byte compatible with the Ruby implementations
(`tests/check_sarif.rs`, `tests/receipt_parity.rs` goldens plus live
Ruby parity with `EXPRESSIR_DIR`) and exposed on the C ABI
(`expr_check_sarif`, `expr_receipt_canonical`, `expr_receipt_digest`,
`expr_receipt_build`, `expr_receipt_signature_bytes`,
`expr_receipt_attach_signature`, `expr_receipt_verify`), the PyO3
module, the wasm surface and the CLI (`check-sarif`, `receipt`).

Ed25519 signing stays at the host crypto boundary — the core adds no
crypto dependency. `receipt_signature_bytes` returns the exact
canonical bytes an Ed25519 signature covers; `receipt_attach_signature`
attaches `{"alg": "ed25519", "value": "<base64>"}`; `receipt_verify`
takes the host's `signature_valid` verdict and performs every other
check. Orchestration surfaces — `doctor`, LER packages, manifests, the
SMRL XML index, changes import, the workspace-manifest receipt and the
GitHub Action — stay CLI/Ruby surfaces. See
[docs/distribution.md](docs/distribution.md#sarif-validation-receipts-and-the-orchestration-boundary)
for the per-tier capability matrix.

The Ruby builder quirks that are observable in the wire shape are
mirrored deliberately and documented in code — see the parity spec in
the expressir repository (`parser_core_parity_spec`).

## Quick start

```rust
use expressir_rs::ParsedTree;

let tree = ParsedTree::parse("SCHEMA s; END_SCHEMA;")?;
let wire = tree.to_model_json("s.exp")?;
```

## Distribution

See [docs/distribution.md](docs/distribution.md) for the distribution
artifacts:

- `expressir` CLI binary (`cargo build --release --bin expressir` /
  `cargo install expressir --locked` from crates.io)
- C ABI header `include/expressir.h` (68 `expr_*` functions, opaque
  `ExprSession`/`ExprSet`/`ExprBatch` handles), generated with cbindgen
  via `scripts/gen_c_header.sh` and gated by `cargo test --test c_abi_header`
- container image `ghcr.io/expressir/expressir-rs` (linux/amd64 +
  linux/arm64, tags `<version>`, `<major>.<minor>`, `latest`; built from
  `Dockerfile` + `.dockerignore` by `.github/workflows/distribution.yml`)
- Homebrew formula `packaging/homebrew/expressir.rb`, published as
  `Formula/expressir.rb` in the `expressir/tap` tap
  (`expressir/homebrew-tap`) and as the `expressir.rb` asset of every
  GitHub release; `scripts/update_homebrew_formula.sh` pins it to the
  crates.io tarball

## Development

```sh
cargo test            # fixture parity tests
cargo build --examples
bundle install && bundle exec rake expressir:grammar:dump  # regenerate the grammar asset
```

## Releasing

Releases are automated with [release-plz](https://release-plz.dev): every
push to `main` opens a release PR with the next version and changelog;
merging it publishes the crate to crates.io (trusted publishing) and tags
the release `v<version>`. The release tag fans out to the bindings (see
below) and to the [Distribution workflow](.github/workflows/distribution.yml),
which publishes the container image to `ghcr.io/expressir/expressir-rs`
and the Homebrew formula (tap + release asset) and smoke tests both; see
[docs/distribution.md](docs/distribution.md#versioning-and-release-automation).

### Binding fan-out

The Python ([expressir-py](https://github.com/expressir/expressir-py)) and
TypeScript ([expressir-ts](https://github.com/expressir/expressir-ts))
bindings consume this crate through an `expressir-rs` git submodule. When a
release tag (`v*`, the release-plz tag matching the crate version) is
pushed, the
[core-tag fan-out](.github/workflows/core-tag-fanout.yml) workflow opens a
submodule-bump PR in each binding repository: the gitlink advances to the
tagged commit, `.gitmodules` is pointed at
`https://github.com/expressir/expressir-rs.git` when it still carries the
legacy `lutaml` URL, and for `expressir-ts` the vendored wasm under
`vendor/expressir-wasm` is rebuilt on the runner (`npm run refresh-wasm`)
and committed in a second commit so the binding's vendor check passes. The
workflow authenticates with the org `EXPRESSIR_CI_PAT_TOKEN` secret and
skips a binding whose main already carries the tagged commit, the org URL,
and (for `expressir-ts`) a vendored wasm matching the pin. Re-running for a
tag whose bump branch or PR already exists rebuilds the branch from main
and force-updates it (with a lease), updating the open PR in place; a new
PR is opened only when none exists. Legacy `v0.1.x` ext-pin tags (whose
commit does not carry the matching crate version) do not fan out. Run it by
hand with `workflow_dispatch` (`tag`, plus `dry_run: true` to preview the
bump without pushing or opening PRs).

## License

MIT.
