# TODO.expressir-rs — campaign backlog

## 01-10: the Rust core path (SHIPPED)

Wire emitter, corpus parity, lutaml-model hydration needs, core-path
default flip, performance validation, Metanorma smol e2e — see
10-compiled-schema-set.md for the compiled-set design and its shipped
phases 1-2 (batch compiler, EXSCS1 artifact, warm start, graph
tables, remarks + refs overlays).

## 11-19: the performance campaign (status as of 2026-12-30)

Shipped: batch compile (288s serial → ~11s SRL cold), compiled set +
warm start, remarks overlay (`074b774`), reference re-application
overlay (`afb98be`), ItemGraph tables in the artifact (`539cac7`),
hydration fast path (lutaml-model `29c407c` + ext symbol keys
`280a5d1`), VM-first parse (`ParsedTree::parse`, expressir-rs#264,
parsanol 1.8.34: SRL 136-file parse 15.953 s walker → 4.349 s,
3.67x, parity 136/136).

Current numbers (SRL, 132 schemas / 8.1 MB): cold+write 11.3s
(2026-12-21, pre-VM parse), warm 4.1s — warm breakdown: hydrate+wire
3.26s (magnus walk + instantiate object building; serialization
measured at 0.064s), overlays 1.4s.

| # | task | status |
|---|---|---|
| 11 | parsanol engine enhancements (#100) | **RESOLVED upstream — parsanol-rs#90/#100 closed; VM-first adopted (#264).** #106 (EOF scan fix) merged — `aarch64` fuse regression lifted; root cause confirmed in #107, fix in `parsanol-v0.8.2`. Named-separator list-pattern fix (multi-parameter / multi-attribute) on top of #83 splice. Pre-memo VM on SRL corpus: 1.05x, parity 135/135. **Adopted**: parsanol 1.8.34 VM-first (`ParsedTree::parse`, expressir-rs#264, parsanol-rs#1134) — SRL 136-file parse 15.953 s → 4.349 s (3.67x, parity 136/136). Normalize interned-key perf: parsanol-rs#111 (−28% normalize) |
| 12 | skip to_parslet_compatible | **CLOSED — gated out; revisit trigger fired (2026-12-30, expressir#983).** Prototype built (walk_raw.rs + `raw-tree` feature, branch `spike/raw-tree-walker`): schema/id extraction, list patterns, and most of the corpus reached byte parity, but each remaining callsite needs per-site modeling of normalize's merge semantics. The gate closed first: after #111, normalize is 2.03s of a 26s Rust cold pipeline on SRL = **7.7%, below the ≥8% gate** (~6% of end-to-end cold). Revisit only if the parse side shrinks or the grammar's normalize share grows — the VM adoption shrank parse 3.67x: re-baselined normalize is ~1.8s CPU of a ~5.7s full parse→wire pipeline (**~32%**) |
| 13 | serde→magnus fold | **CLOSED with evidence** — emit Value tree 0.43s + serde to_string 0.06s of ~30s ext cold (135 files): clears neither the −0.4s CPU gate nor justifies a second walker; instantiate floor untouched by the fold. Revisit only if transient RSS binds at SMRL scale |
| 14 | rkyv artifact v2 | CLOSED with evidence — serialization measured 0.064s; JSON tables serve graph queries at ms cost |
| 15 | graph tables + ItemGraph | SHIPPED (see 15-graph-tables… for remaining native-query notes) |
| 16 | lazy per-schema hydration | DE-SCOPED with evidence — per-document manifests already load few schemas |
| 17 | SMRL full-set artifact run | **SHIPPED** — 1307 schemas / 43MB: 0 failures, cold 288s, warm 105s byte-identical; graph edges 37.7k subtype / 5.5k interface |
| 18 | Metanorma collection e2e | v3 ladder **UNBLOCKED** — metanorma-iso `feat/model-validation-migration` renders ISO documents end-to-end (HTML, STS, PDF) through the unified pubid; `:flavor:`/collection-manifest declares the type, no `-t` needed. metanorma-core flavor table (their #18) still needs a release for CI to resolve it |
| 19 | benchmark discipline | STANDING PRACTICE — best-of-N stage bench now the default evidence tool |

SRL stage split — re-baselined post-VM (136 schema-root files /
9,131,341 B, best-of-3, 2026-12-30, parsanol 1.8.34, VM-first
`ParsedTree::parse`, arm64-darwin, shared loaded host,
`examples/corpus_bench` with the arm order rotated per round; process
CPU time — additive across stages under load; wall best-of-3 in the
same run was 3.49 / 5.86 / 11.37 / 12.23 s at load avg 86–129):

Corpus: the 136 `<schema>/<schema>.exp` schema-root files under
`iso-10303/schemas/resources` at iso-10303 `17826aaae0` (9,131,341 B;
exact list in `TODO.expressir-rs/srl-corpus-136.txt`):

    for f in schemas/resources/*/*.exp; do
      [ "$(basename "$f" .exp)" = "$(basename "$(dirname "$f")")" ] && echo "$f"
    done | sort

Run: `cargo run --release --example corpus_bench -- $(cat <list>)`.
Arm 1 drives the VM path (`parse_with_vm`, same arena setup and
full-match contract as `ParsedTree::parse_vm`); arm 2 adds
`ParsedTree::parse` (normalize); arm 3 adds `to_model_json` (extract);
arm 4 adds `serde_json::to_string`. `vm_first_files: 136/136` — every
file takes the VM, no walker fallback.

| stage (pre-VM table rows) | CPU | share of full |
|---|---|---|
| raw parse only (VM) | 2.80 s | 48.9% |
| + model_json (normalize + extract) | 5.55 s (+2.74 s) | 47.9% |
| + `serde_json::to_string` | 5.73 s (+0.18 s) | 3.2% |

Attributable stages (same run):

| stage | CPU | share of full |
|---|---|---|
| parse (VM, `parse_with_vm`) | 2.80 s | 48.9% |
| normalize (`to_parslet_compatible`) | 1.82 s | 31.8% |
| extract (`model_json`) | 0.92 s | 16.1% |
| `serde_json::to_string` | 0.18 s | 3.2% |

**Top stage: raw parse (VM), at ~50%** — narrowly ahead of the merged
normalize + extract row (~50% together); by individual stage the order
is parse ~49–55% > normalize ~32–40% > extract ~12–16% >
`serde_json::to_string` ≤3%. Two repeat best-of-3 runs on the same
binary gave the same ordering (full CPU 4.43–5.73 s across the three
runs; host contention moves absolute CPU times ~±20%).

SRL stage split — after the model_json attack (expressir#984, 2026-12-30,
same 136-file corpus / `examples/corpus_bench` / process CPU,
parsanol 1.8.34, arm order rotated, 3 measured rounds at load avg
~110–135):

| stage | before (#983) | after (#984) |
|---|---|---|
| parse (VM, `parse_with_vm`) | 2.80 s | 2.66–2.85 s (unchanged) |
| normalize (`to_parslet_compatible`) | 1.82 s | ~1.01–1.10 s (`parse_normalize` − `raw_vm`) |
| extract (`model_json`) | 0.92 s | ~0.12–0.14 s (`model_json` − `parse_normalize`) |
| `serde_json::to_string` | 0.18 s | noise floor (≤0.06 s) |
| **full pipeline** | **5.73 s** | **3.73–4.00 s (best 3.73 s, ~1.5×)** |

Cumulative arm CPU across the three measured rounds (raw_vm /
parse_normalize / model_json / model_json_string):
2.80/3.82/3.94/4.00; 2.66/3.76/3.90/3.73; 2.85/3.86/3.98/3.97.
The non-parse stages dropped from 2.93 s to ~1.0–1.15 s (~2.5×);
normalize is still ~27% and extract ~3–4% of the full pipeline, so
**raw parse (VM) is now the unambiguous top stage (~70%)**.

What changed (expressir-rs):

- `src/normalize.rs`: an allocation-lean drop-in for parsanol 1.8.34's
  `to_parslet_compatible` (same shapes/outputs/arena write order), built
  over the arena's borrowed accessors (`hash_item`/`hash_item_at`,
  `array_item_at`/`array_iter_at`) instead of the owned getters that
  cloned a `Vec`/`String` per visit, and without per-token temporary
  strings or per-sequence `HashMap`s. Gated by the unit test
  `normalize::tests::matches_upstream_on_every_fixture` (content-
  equal to the upstream function on every fixture).
- `src/walk.rs`: `hash_get`/`hash_iter`/`array_items`/`ListIter` read
  the arena borrowed (no `get_hash_items`/`get_array` clones); the
  model_json extractors consume the iterators directly.
- `src/model_json.rs` + `model_json/*`: threaded the borrowed helpers
  and iterators through extraction.
- `examples/vm_model_parity.rs`: the tree diff now also compares
  `InputRef` offsets (not just slice text), so the parity gate catches
  offset drift the wire's `source_offset` depends on.

Rejected / still gated: the TODO 12 direct-arena walker (skip
`to_parslet_compatible` entirely) stays gated — the allocation-lean
port already recovered ~45% of normalize (1.82 s → ~1.05 s) with
line-for-line upstream semantics, while a direct-arena walker must
re-implement the per-callsite normalize merge semantics; with normalize
now ~27% of the pipeline the remaining upside is smaller than the
semantic surface it adds. Next lever is the parse stage itself
(parsanol VM).

Against the pre-VM split (parsanol 1.8.31, walker, parsanol-rs#1134:
raw parse 14.39 s 49.6%, + model_json 23.23 s +8.84 s 30.5%,
+ to_string 28.99 s +5.76 s 19.9%):

- raw parse shrank ~5x in absolute terms (14.39 s walker wall
  pre-VM vs 2.80 s VM CPU; #264's interleaved wall: 15.953 s walker →
  4.349 s VM-first parse+normalize), so its share only holds at ~50%.
- model_json's old 30.5% row is now normalize (~32%) + extract
  (~16%); normalize alone is ~1/3 of the full pipeline — the TODO 12
  revisit trigger above.
- `serde_json::to_string` is at the noise floor: 0.05 s CPU isolated
  over the 36.1 MB wire JSON (≤3% cumulative). The old +5.76 s (like
  the +8.84 s model_json delta) was load drift between sequentially
  timed wall-clock arm passes on a loaded box, not stage cost.

SRL stage split — after the parse-stage attack (expressir#1009,
2026-12-30, same 136-file corpus / `examples/corpus_bench` / process
CPU, parsanol 1.8.34, VM-first, arm order rotated, best-of-3,
interleaved baseline-vs-new pairs at load avg 30–60). Arm 1 now drives
`BytecodeVM::run` directly — the same call `ParsedTree::parse_vm`
makes; `parse_with_vm` only differed by materializing the
furthest-failure diagnostics it discards:

| stage | before (#984 binary) | after (#1009) |
|---|---|---|
| raw parse (VM, `parse_vm`) | 2.27–2.50 s | 2.31–2.52 s (unchanged) |
| normalize (`to_parslet_compatible`) | 0.67–0.77 s (median 0.76) | 0.52–0.67 s (median 0.59) |
| extract (`model_json`, unchanged code) | ~0.20–0.26 s | ~0.15–0.19 s (noise) |
| `serde_json::to_string` | ≤0.04 s | ≤0.04 s |
| **full pipeline** | **3.23–3.50 s (median 3.32)** | **3.12–3.37 s (median 3.24)** |

Six interleaved baseline/new runs (best-of-3 CPU, cumulative arms
raw_vm / parse_normalize / model_json / model_json_string):
2.32/3.08/3.29/3.28, 2.27/2.94/3.31/3.23, 2.50/3.26/3.51/3.48,
2.47/3.24/3.50/3.50, 2.35/3.08/3.30/3.28, 2.43/3.19/3.38/3.36
(before) vs 2.39/2.99/3.06/3.37, 2.31/2.92/3.01/3.12,
2.52/3.06/3.23/3.28, 2.48/3.07/3.26/3.28, 2.39/3.07/3.09/3.19,
2.47/2.98/3.14/3.18 (after) — host load 25–63, CPU-time jitter across
runs is ±5–10%, so every pairwise comparison is reported rather than
a single number. Pairwise (after − before): normalize −0.06 to
−0.24 s (median −0.18 s); full pipeline −0.09 to −0.22 s on five of
the six pairs (median −0.15 s; the sixth read +0.09 s — the noisy
after-run whose `model_json_string` arm overtook its `model_json`
arm). The sub-stage probe (`examples/parse_stage_probe`, same corpus,
interleaved pairs, steadier because phases rotate per file) agrees on
the size of the win: normalize 0.72–0.76 s → 0.49–0.52 s and
`ParsedTree::parse` 3.09–3.20 s → 2.84–3.03 s in the interleaved
pairs (`vm_direct` unchanged). Net: normalize ~25–30% faster, full
parse→wire pipeline ~4–6% faster (0.15–0.2 s CPU on SRL).

What changed (expressir-rs):

- `src/normalize.rs` (second allocation-lean pass over #984):
  - array nodes transform their items on one reusable scratch stack
    (`Transform`) instead of collecting a fresh `Vec<AstNode>` per
    node;
  - `StackText::as_str` returns the copied key bytes through
    `from_utf8_unchecked` (bytes copied from a `&str`; SAFETY
    comment) instead of re-validating per call;
  - `has_repeated_key` checks ≤16 keys on a stack array (no `Vec` +
    sort);
  - `flatten_repetition` fast-paths item lists with no nested array
    (no clone-to-`Vec`);
  - `transform_single_key_hash` reads the raw tag once (`array_tag`)
    and short-circuits the repetition test (tagged/empty settle the
    common cases before the raw-value and transformed-value scans).
  Gated by `normalize::tests::matches_upstream_on_every_fixture`.
- `src/lib.rs`: `ParsedTree::parse_vm` drives `BytecodeVM::new(..,
  VMConfig::default()).run()` directly instead of `parse_with_vm`,
  which returns `parse_with_vm_diag(..).0` but still materializes the
  furthest-failure labels a full match never reads (`diag_delta`
  measured at ≤0.02 s on the corpus — at the noise floor; kept
  because it is strictly less work and removes the trap).
- `examples/corpus_bench.rs`: arm 1 drives `BytecodeVM::run`
  (identical to `ParsedTree::parse_vm`).
- `examples/parse_stage_probe.rs`: added — sub-stage CPU split,
  `--stats` (arena pool occupancy per input byte) and `--arena-ab`
  (arena sizing A/B).

Where the parse wall is (`sample` of examples/parse_loop on the 637 KB
mathematical_functions_schema, final binary, ~16.7k parse samples; the
loop's own stderr writes excluded): VM 88%, normalize 12%, arena
setup <0.5%. Inside the VM, as shares of the parse samples:
`execute_instruction` 29%, `run` loop 27%, `backtrack` 13%,
`exec_dfa_run` 8%, `store_tagged_array_indexed` 4%, memo `HashMap`
lookup 1–2%, `track_failure_with_context` ≤1%. Arena setup
(`AstArena::for_input` + `set_input(source.to_string())`) is
0.009–0.011 s CPU over the whole corpus (0.4% of raw parse).

Upstream findings for parsanol-rs (not edited here; the VM is the
remaining wall — raw parse is ~76% of the full pipeline and >99%
VM-internal):

- `AstArena::for_input(len)` seeds `array_pool` at 2 entries/byte; the
  raw EXPRESS VM tree needs 4.88/byte on average and 6.79/byte max
  (`parse_stage_probe --stats`: 44.6M array slots / 9.13 MB, 2.19M
  hash slots), so every SRL file grows 1–2 times (realloc + copy, 2×
  live capacity: 5.1M entries / 82 MB for 4.32M live on the largest
  file). `--arena-ab`: `with_capacity(2·len)` / `(3·len)` (4/6
  entries/byte) gives 2.486/2.481 s vs 2.506 s for `for_input` (~1%,
  marginal) — a reserve/sizing-hint API (or a per-grammar hint) would
  take it. `string_pool`/`string_hash` are seeded at input_len/16
  (0.0625/byte) while the raw tree uses 0.002/byte (317 strings for
  637 KB): harmless memory, same over-allocation.
- `AstArena::set_input(String)` clones the source per parse; a
  borrowed/`Arc<str>` input would drop the copy (0.011 s incl.
  `for_input` across the corpus; matters more for SMRL RSS).
- `parse_with_vm` = `parse_with_vm_diag(..).0` and so materializes
  furthest-failure diagnostics for callers that only read the
  `Result`; a result-only entry point / opt-out would avoid the trap
  (≤1% here).
- No non-allocating key-index accessor: `hash_item`/`hash_item_at`
  return `(&str, ..)`, `get_hash_pairs_indexed` allocates a
  `Vec<(u32, AstNode)>`. Normalize's single-key rewrap therefore
  re-interns the key text (`store_hash` → ahash + SipHash `HashMap`
  lookup) on every wrapped node (~12% of normalize). A
  `hash_key_index_at(pool_index, index) -> u32` would let
  `store_hash_indexed_key` serve it.
- `AstArena::store_hash` inserts a newly-seen key into
  `string_pool`/`string_data` but not `string_hash` (unlike
  `intern_key`/`intern_string_index`), so a key first introduced
  through `store_hash` is appended again on every later `store_hash`
  call. The VM interns grammar names via `intern_string_index`, so
  this path does not hit it; still a latent upstream trap.
- parsanol 1.8.36 is published (pin here is `=1.8.34`) and includes
  the rs#1134 canonical-empty-tagged-array change (empty tagged
  arrays stored once instead of a fresh dead slot pair at every
  zero-match repetition) plus an LR capture-loop fix; adopting it is
  the next parse lever and is an upstream-version decision.

Remaining expressir-side levers stay gated/deferred: the TODO 12
direct-arena walker (skip normalize, now ~17% of the pipeline) and
fusing extract into normalize — both re-implement normalize's merge
semantics per callsite, which is why they stayed closed after #984.

SRL stage split (135 files / 9.2MB, best-of-3, 2026-09-21, parsanol
0.8.3 — superseded by the post-VM split above): raw parse 18.8–26s
(box-noisy), normalize 2.03s, emit Value 0.3s, serde 0.03s. **Parse
was the wall**; the remaining lever lived upstream in parsanol
(selective VM memoization, #100 item 1), which landed as the VM-first
adoption (#264).

Adopted: parsanol-rs 0.8.3 (named-separator list-pattern fix,
capture-tree #110, interned-key merge #111) and parsanol-ruby 1.3.45 —
both validated: expressir-rs suites + wire byte-parity (spec fixtures
+ SRL 135/135 normalized), expressir parser/parity/model suites green.
Oracle differential: the 5 non-parsing SRL resources files fail
identically on eeng 5.1.0 — invalid/auxiliary inputs, not regressions
(metanorma/iso-10303#758 filed for the schema's missing head `;`).

## FFI follow-up (expressir-rs #293, 2026-12-31)

The C ABI (`src/ffi/c_express.rs`) exports `expr_lsp_symbols(source)`
and `expr_lsp_rename_edits(source, path)` (wrapping
`lsp::symbols_json` / `lsp::rename_edits_json`) beside
`expr_lsp_inventory`. The PyO3 module (`src/ffi/py_express.rs`,
`--features pyo3`) wraps the full C ABI: the eight former
ctypes-only entries (`round_trip_population`, `population_wire_json`,
`diff_population`, `type_population`,
`validate_population_semantic`, `coverage`, `uos_xml`, `xsd_xml`) and
the two LSP entries. `expand::write` (the wasm `concat_schema`
export) falls back to the schema's wire-carried `source` when the host
cannot read the `file` path (wasm32 has no filesystem) or the wire
carries no file, so `concat_schema` works over in-memory wires built
from the parse wire; a native caller with a missing file still
errors. Tests: `tests/c_express_abi.rs::writer_and_lsp_entries` and
`tests/wasm_surface.rs::concat_schema_falls_back_to_the_wire_carried_source`.
The Python/TypeScript wrapper updates follow from this surface.

## FFI expansion (expressir-rs #294, 2026-12-31)

The stateless engine internals plus the stateful incremental session
are exported across the three FFI faces (C ABI, PyO3, wasm):

| Feature | C ABI (`src/ffi/c_express.rs`) | PyO3 (`expressir._native`, `--features pyo3`) | wasm (`src/wasm.rs`, wasm32 bindings) |
|---|---|---|---|
| Remark scan | `expr_scan_remarks(source, annotations)` | `scan_remarks(source, annotations)` | `scan_remarks(source, annotations)` |
| P28 uos parse | `expr_uos_parse(xml, schema_json)` | `uos_parse(xml, schema_json)` | `uos_parse(xml, schema_json)` |
| P28 document parse | `expr_document_parse(xml)` | `document_parse(xml)` | `document_parse(xml)` |
| Interop JSON Schema | `expr_json_schema(schema_json)` | `json_schema(schema_json)` | `json_schema(schema_json)` |
| Interop OWL / Turtle | `expr_owl(schema_json, base_iri)` | `owl(schema_json, base_iri=None)` | `owl(schema_json, base_iri)` |
| Interface GraphViz DOT | `expr_interface_dot(repository_json, root_schema, options_json)` | `interface_dot(repository_json, root_schema, options_json=None)` | `interface_dot(repository_json, root_schema, options_json)` |
| Evaluator expression | `expr_eval_expression(expression_json, variables_json)` | `eval_expression(expression_json, variables_json)` | `eval_expression(expression_json, variables_json)` |
| Evaluator function call | `expr_eval_call(schema_json, name, arguments_json)` | `eval_call(schema_json, name, arguments_json)` | `eval_call(schema_json, name, arguments_json)` |
| Evaluator WHERE rules | `expr_eval_rules_check(schema_json, population_json)` | `eval_rules_check(schema_json, population_json)` | `eval_rules_check(schema_json, population_json)` |
| Evaluator population check | `expr_eval_population_check(schema_json, population_json)` | `eval_population_check(schema_json, population_json)` | `eval_population_check(schema_json, population_json)` |
| Evaluator builtin call | `expr_eval_builtin(name, arguments_json)` | `eval_builtin(name, arguments_json)` | `eval_builtin(name, arguments_json)` |
| Schema compare | `expr_schema_compare(base_json, revised_json)` | `schema_compare(base_json, revised_json)` | `schema_compare(base_json, revised_json)` |
| Schema patch | `expr_schema_patch(base_json, deltas_json)` | `schema_patch(base_json, deltas_json)` | `schema_patch(base_json, deltas_json)` |
| Incremental session | `expr_session_new(source)` -> handle; `expr_session_apply_edit(handle, start_byte, end_byte, replacement)`; `expr_session_wire(handle)`; `expr_session_free(handle)` | `Session(source)` with `apply_edit(start_byte, end_byte, replacement)` and `wire()`; freed on drop | — (stateless only; no session handle) |

Contract notes:

- Every C ABI string result is released with `expr_string_free`; NULL
  plus `expr_last_error()` is the error contract, as for the earlier
  entries. PyO3 raises `RuntimeError` with the same message; wasm
  returns `Err(message)`.
- `expr_scan_remarks` returns a JSON array of rows
  `{"position", "end_position", "line", "text", "tag", "format"}` —
  the Ruby `RemarkScanner` serialization; `annotations` non-zero
  enables the EXPRESSdoc `tail_annotation`/`embedded_annotation`
  forms (`remark::scan_with`).
- The schema-taking entries (`expr_uos_parse`, `expr_json_schema`,
  `expr_owl`, `expr_eval_call`, `expr_eval_rules_check`,
  `expr_eval_population_check`) take one **schema node** — the
  `wire["schemas"][0]` of an `expr_parse_schema` wire — not the full
  ExpFile wire.
- `expr_owl` returns Turtle text; a NULL or empty `base_iri` selects
  `https://expressir.org/owl/{schema.id}#`.
- `expr_interface_dot` returns GraphViz DOT text over a repository
  wire (`{"schemas": [...]}` or a full ExpFile wire; resolve first so
  interface targets carry names). `options_json` NULL, empty or JSON
  null selects the Ruby defaults; an object may set `iface`
  (`"both"` | `"use"` | `"ref"`, default `"both"`), `uf_color`
  (default `"blue"`), `rf_color` (default `"green"`), `depth`
  (non-negative integer or null, default null), `prune` (array of
  schema names, lowercased, default `[]`) and `version` (header line,
  default the engine version). Malformed JSON, a non-object, an
  unknown `iface` or a field of the wrong type errors.
- The evaluator and schema-compare/patch entries use the existing
  module gate encodings unchanged; `expr_schema_patch` takes the
  `expr_schema_compare` output envelope `{"deltas": [...]}`.
- Incremental session handle: a non-zero id carried as an opaque
  pointer value, never dereferenced. Live sessions sit in a
  process-global registry behind per-session mutexes, so NULL, stale
  and already-freed handles are rejected with the error slot instead
  of being read, `expr_session_free(NULL)` and repeated frees are
  no-ops, and sessions are safe to call across threads (mutexes
  recover from poisoning). `expr_session_new` parses the source;
  `apply_edit` replaces the byte span `[start_byte, end_byte)` with
  `replacement` and re-parses incrementally, returning `{"ok":true}`
  or `{"ok":false,"error":"..."}` for a parse failure (the session
  keeps the edited source and its next edit re-seeds from a full
  parse); out-of-range spans, spans split across UTF-8 characters and
  a NULL replacement are ABI errors (NULL + error slot).
  `expr_session_wire` returns the same model wire as
  `expr_parse_schema` (path `source.exp`), or NULL when the session
  holds no tree after a failed edit. The PyO3 `Session` class wraps
  the handle and frees it on drop; wasm omits the session.
- Not exported by this issue (not in its enumerated scope): the
  compiled set + batch compile, and the formatter
  `keep_untagged_remarks` flag.
- Tests: `tests/c_express_abi.rs` (`c_abi_scan_remarks_rows`,
  `c_abi_p28_reader_surfaces`, `c_abi_interop_surfaces`,
  `c_abi_eval_surfaces`, `c_abi_schema_compare_and_patch`,
  `c_abi_incremental_session`) and `tests/wasm_surface.rs`
  (`scan_remarks_surface`, `p28_reader_surfaces`, `interop_surfaces`,
  `eval_surfaces`, `schema_compare_patch_surfaces`) pin the success
  and error paths and byte parity with the internal modules. The
  Python/TypeScript wrapper updates are separate binding PRs.

## FFI round 3 (expressir-rs #301, 2026-12-31)

The remaining engine-side binding gaps are exported across the three
FFI faces:

| Feature | C ABI (`src/ffi/c_express.rs`) | PyO3 (`expressir._native`, `--features pyo3`) | wasm (`src/wasm.rs`, wasm32 bindings) |
|---|---|---|---|
| Compact schema inventory | `expr_schema_inventory(source)` | `schema_inventory(source)` | `parse_schema(source)` (already the compact inventory) |
| Format options | `expr_format_options(wire_json, no_remarks, keep_untagged_remarks)` | `format_options(wire_json, no_remarks, keep_untagged_remarks)` | `format_with_options(wire_json, no_remarks, keep_untagged_remarks)` |
| Incremental session | `expr_session_new/apply_edit/wire/free` (unchanged) | `Session` (unchanged) | `Session` class: `new Session(source)`, `apply_edit(start_byte, end_byte, replacement)`, `wire()`, generated `free()` |
| Compiled-set write | `expr_set_write(files_json, out_path, expressir_version, grammar_digest)` -> header JSON | `set_write(files_json, out_path, expressir_version=None, grammar_digest=None)` -> header JSON | — (filesystem; native only) |
| Compiled-set reader | `expr_set_open(path)` -> handle; `expr_set_header(handle)`; `expr_set_digest(handle)`; `expr_set_count(handle)`; `expr_set_wire_paths(handle)`; `expr_set_next(handle)`; `expr_set_hydrate_one(handle, wire_path)`; `expr_set_matches_sources(handle, read_paths_json)`; `expr_set_free(handle)` | `Set(path)`: `header()`, `digest()`, `count()`, `wire_paths()`, `next()`, `hydrate_one(wire_path)`, `matches_sources(read_paths_json)`; freed on drop | — (native only) |
| Batch compile | `expr_batch_start(jobs_json, workers)` -> handle; `expr_batch_next(handle)`; `expr_batch_write_set(handle, out_path, read_paths_json, expressir_version, grammar_digest)`; `expr_batch_free(handle)` | `BatchStream(jobs_json, workers=0)`: `next()`, `write_set(out_path, read_paths_json, expressir_version=None, grammar_digest=None)`; freed on drop | — (native only) |

Contract notes:

- `expr_schema_inventory` returns the wasm `parse_schema` shape:
  `[{"name", "entities": [{"name", "attributes": [names]}]}]`, so a
  Python/TS caller gets the compact view without the full model wire.
  NULL or an unparsable source is NULL + error slot (PyO3
  `RuntimeError`).
- `expr_format_options` is the ruby
  `Core.format_model_hash(wire, no_remarks, keep_untagged_remarks)`;
  the existing `expr_format` / `format` / `expr_format_options(x, n,
  0)` signatures are unchanged (`expr_format(wire, no_remarks)` equals
  `expr_format_options(wire, no_remarks, 0)`). `keep_untagged_remarks`
  only has an observable effect when `no_remarks` is set.
- wasm `Session`: `new Session(source)` throws on an unparsable
  source; `apply_edit(start_byte, end_byte, replacement)` replaces the
  byte span `[start_byte, end_byte)` of the session's own source and
  returns the result JSON `{"ok":true}` / `{"ok":false,"error":"..."}`;
  `wire()` returns the model wire JSON (`source.exp`), or throws when
  the session holds no tree after a failed edit. Out-of-range,
  reversed, or mid-UTF-8 spans throw and leave the session untouched.
  wasm32 runs the incremental walker
  (`parsanol::IncrementalParser`; the VM traps there, expressir-rs#279);
  the engine half is `wasm::SessionState` (shared with the C ABI's
  `IncrementalSession::apply_edit_range`), pinned natively in
  `tests/wasm_surface.rs` and exercised on wasm32 itself: a
  wasm32-wasip1 probe under Node WASI ran `SessionState::new`,
  `wire`, `apply_edit` (valid edit, syntax-error edit + `no tree`,
  repair, out-of-bounds) and `format_with_options_json` green
  (`wasm32-unknown-unknown` `cargo check --lib` is also clean). The
  generated `free()` drops the session state.
- Compiled-set JSON shapes (C ABI and PyO3):
  - `files_json` is a JSON array of `{"wire_path", "source_sha",
    "wire_json"}` objects (`wire_json` is the wire JSON as a string) —
    the ruby `Core.write_set` entries.
  - `expr_set_write` / `expr_batch_write_set` return the artifact
    header JSON `{"magic":"EXSCS1","format_version":1,
    "expressir_version","grammar_digest","set_digest","count"}`;
    `expressir_version` / `grammar_digest` NULL or empty select the
    engine's `VERSION` / `grammar_digest()`.
  - `expr_set_open` validates magic and format version; errors read
    `compiled set {path}: ...`.
  - `expr_set_header` returns the same header JSON from an open set;
    `expr_set_digest` returns the bare SHA-256 hex digest text (the
    ruby `Set#digest`); `expr_set_count` returns the file count, or
    `-1` with the error slot set for an invalid handle (PyO3
    `count()` raises `RuntimeError` instead).
  - `expr_set_wire_paths` returns a JSON array in artifact order.
  - `expr_set_next` returns `{"wire_path","wire"}` in artifact order
    with `wire` the stored wire parsed back to JSON, or the literal
    JSON `null` once the cursor has drained (further calls keep
    returning `null`). `expr_set_hydrate_one(handle, wire_path)` reads
    one file by wire path without moving the cursor; an unknown path
    errors. Neither strips `source_end_offset`: the stored wire is
    returned verbatim.
  - `read_paths_json` is a JSON object mapping wire path to physical
    source path. `expr_set_matches_sources` returns the JSON literal
    `true` / `false` / `null` (null when a wire path is absent from
    the mapping or mapped to a non-string, matching ruby
    `Set#matches_sources`).
  - `jobs_json` for `expr_batch_start` is a JSON array of
    `[read_path, wire_path]` pairs (the ruby BatchStream jobs array);
    `workers` 0 selects available parallelism.
  - `expr_batch_next` returns `{"wire_path","ok":true,"wire"}` for a
    success (the wire is also retained for `expr_batch_write_set`) or
    `{"wire_path","ok":false,"error"}` for a failure, in completion
    order, and the literal JSON `null` when drained.
  - `expr_batch_write_set` lays the retained successful wires out in
    job order regardless of completion order (like ruby
    `BatchStream#write_set`); every retained wire path must appear in
    `read_paths_json` with a string read path. It returns the header
    JSON, like `expr_set_write`.
- Handle safety: set and batch handles share the session-handle pattern
  — non-zero ids carried as opaque pointers, never dereferenced, in
  process-global registries behind mutexes. One id counter feeds all
  handle kinds, so a handle from one registry can never resolve in
  another (a session handle passed to `expr_set_*` or `expr_batch_*`
  is rejected as invalid, and vice versa). NULL, stale, wrong-kind and
  already-freed handles are rejected with the error slot set (or `-1`
  from `expr_set_count`); freeing NULL or freeing twice is a no-op.
  Dropping a batch handle drops the outcome receiver, which stops
  workers from compiling further jobs.
- Tests: `tests/c_express_abi.rs` (`c_abi_schema_inventory`,
  `c_abi_format_options_keep_untagged_remarks`, `c_abi_compiled_set`,
  `c_abi_batch_compile`) and `tests/wasm_surface.rs`
  (`format_with_options_surface`, `session_state_surface`) pin the
  success, error and handle-safety paths.
- parsanol pin bumped `=1.8.40` -> `=1.8.41` (parsanol-rs#1198/#1200):
  `examples/vm_model_parity` on the SRL 136-file corpus reports
  `files=136 tree_equal=136/136 model_json_equal=136/136 failures=0`;
  `tests/incremental_parity` over the same corpus
  (`INCREMENTAL_EXTRA_CORPUS`, release) reports `136 parsed, 0
  unparsable, 136 schema edits, 136 files` with the session wire
  byte-identical to a fresh parse after every edit. `cargo test`,
  `cargo clippy --all-targets`, `cargo fmt --all --check`,
  `cargo check --features pyo3`,
  `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` and the wasm32
  `cargo check --lib` are green.

## parsanol 1.8.40 re-baseline (expressir-rs #292, 2026-12-31)

Pin bumped `=1.8.34` → `=1.8.40` (`Cargo.lock`: parsanol and
parsanol-derive 1.8.40). Same 136-file SRL corpus / 9,131,341 B /
`examples/corpus_bench`, arm64-darwin, shared loaded host, load avg
72–137, best-of-3 process CPU, interleaved baseline-vs-new pairs: the
baseline binary is built from origin/main `4201289` (parsanol 1.8.34)
in a scratch archive, the new binary from this branch, arm order
alternated per pair.

| stage | #1009 (1.8.34, prior) | 1.8.34 baseline (interleaved) | 1.8.40 (interleaved) |
|---|---|---|---|
| raw parse (VM) | 2.31–2.52 s | 2.46–2.53 s (avg 2.49) | 3.03–3.28 s (avg 3.13) |
| normalize (`to_parslet_compatible`) | 0.52–0.67 s | 0.42–0.60 s (median 0.56) | 0.37–0.59 s (median 0.57) |
| extract (`model_json`) | ~0.15–0.19 s | 0.17–0.48 s (noise; median 0.19) | 0.21–0.32 s (median 0.26) |
| **full pipeline** (`model_json_string`) | **3.12–3.37 s** | **3.24–3.41 s (avg 3.32)** | **3.66–4.01 s (avg 3.81)** |

Pairwise cumulative CPU (raw_vm / parse_normalize / model_json /
model_json_string): baseline 2.53/2.95/3.43/3.41, 2.49/3.09/3.26/3.30,
2.46/3.02/3.21/3.24 vs 1.8.40 3.08/3.45/3.77/3.66, 3.28/3.85/4.06/4.01,
3.03/3.61/3.87/3.77. Raw VM parse is **+~25%** CPU (2.46–2.53 →
3.03–3.28 s), full pipeline **+~14%** (3.24–3.41 → 3.66–4.01 s);
normalize is unchanged (~0.56 s) and extract is at the noise floor.

`examples/parse_stage_probe` (1.8.40, un-delegated, best-of-3, load
avg 100–112): arena 0.006 s, `vm_direct` 3.108 s, `parse_with_vm`
3.070 s, `normalize_delta` 0.587 s (rounds 0.694/0.544/0.485),
`parsed_tree` 3.657 s, `upstream_norm_total` 3.558 s — the single
unpaired run suggested parsanol 1.8.40's rewritten normalize was
faster (~0.37–0.49 s vs ~0.49–0.69 s), so the delegation below was
implemented and A/B-measured.

Normalize delegation (follow-up on the same PR): `ParsedTree` now
calls `parsanol::portable::to_parslet_compatible` at both normalize
sites, and `src/normalize.rs` is compiled `#[cfg(test)]` only as the
regression oracle (its parity test now also reads
`INCREMENTAL_EXTRA_CORPUS`). Oracle over tests/fixtures + SRL 136
(**153 documents**): deep-equal trees and byte-equal `model_json`
wires — no mismatch. Interleaved pre/post-delegation A/B (3 pairs,
order alternated, best-of-3 process CPU, load avg 23–65):

| metric | pre-delegation (expressir normalize) | post-delegation (upstream) |
|---|---|---|
| `parse_stage_probe` `normalize_delta` | 0.530 / 0.484 / 0.610 s (median 0.530) | 0.608 / 0.493 / 0.452 s (median 0.493) |
| `corpus_bench` normalize delta | 0.39 / 0.38 / 0.50 s (median 0.39) | 0.46 / 0.54 / 0.50 s (median 0.50) |
| `corpus_bench` full pipeline | 3.99 / 3.62 / 3.77 s (median 3.77) | 3.60 / 3.79 / 3.57 s (median 3.60) |

The two normalizers are now the same key-indexed approach and measure
**at parity**: the stage probe favors upstream by ~0.04 s median (mean
−0.02 s), `corpus_bench` favors expressir by ~0.08 s mean, and the
full pipeline tracks raw-parse noise (raw VM 3.25/2.97/2.94 s pre vs
2.97/3.10/2.93 s post) — the earlier ~0.1–0.2 s expectation is not
reproducible in the interleaved A/B. The delegation is kept for a
single production normalize implementation (one code path;
`normalize.rs` remains a tested oracle over 153 documents).

Arena memory (`parse_stage_probe --stats`, largest file
`mathematical_functions_schema`, 637,453 B):

| | 1.8.34 | 1.8.40 |
|---|---|---|
| array slots | 4,322,872 (cap 5,099,624) | 2,986,924 (cap 2,986,924) |
| hash slots | 376,075 | 293,752 |
| `memory_usage` | 97.69 MB | 26.25 MB |

**3.7× less arena memory** (packed 8-byte pool slots, canonical empty
tagged arrays, 4-slots/byte seed — capacity == live, no growth step).
The cost is the packed decode: that is where the raw-parse CPU delta
comes from. The 1.8.34 findings this resolves: `for_input` now seeds
at 4 entries/byte; `shrink_to_fit`, `hash_key_index_at`,
`hash_pair_indexed_at`, `store_hash_indexed_key`, `store_hash_indexed`
exist upstream.

Incremental session — adopted the edit-aware bytecode-VM session
(`VmSession` + `NormalizeCache`, parsanol 1.8.40) in
`IncrementalSession` on native targets:

- `examples/incr_ab_probe` (scratch A/B, same corpus, best-of-3 CPU,
  load 75–125): full parse+wire 3.795 s; session open+wire walker
  (old) 14.609 s → VM session (new) 4.669 s (**3.1×**); edit+wire
  walker 16.108 s → VM **0.257 s** (**62.6×** old; 14.75× faster than
  the full parse). The EXPRESS VM program is reusable
  (`is_reusable() == true`, no lookbehind/word-boundary/LR-run/host
  callbacks), so edits reuse the memo and normalize cache.
- `examples/incremental_bench` (final, load 100–112): full + wire
  3.57 s; session open + wire 4.31 s (session mode stores every
  success with `read_hi` and skips the adaptive memo gate, so a cold
  open is ~20% over the plain parse); edit + wire **0.28 s** (13× the
  full parse).
- Parity: `tests/incremental_parity` release over the SRL corpus —
  136 parsed, 136 schema edits, session wire byte-identical to a
  fresh parse after every edit; `examples/vm_model_parity` 136/136
  `tree_equal` and `model_json_equal`.

What changed (expressir-rs):

- `Cargo.toml` / `Cargo.lock`: parsanol `=1.8.40` (parsanol-derive
  1.8.40).
- `src/lib.rs`: `vm_program()` lifted to a module fn (shared by
  `ParsedTree` and the session); `IncrementalSession` now holds a
  `SessionBackend` — `Vm(VmSession)` on native (parse → `normalize`
  with the incremental `NormalizeCache`; edit → `parse_with_edit` +
  `normalize`), `Walker(IncrementalParser)` as the fallback when the
  VM program does not compile and on wasm32 (the VM still traps there,
  expressir-rs#279; the wasm32 gate is unchanged). `ParsedTree`
  normalizes via `parsanol::portable::to_parslet_compatible` (the
  delegation above) and `mod normalize` is `#[cfg(test)]`.
- `src/normalize.rs` (test-only oracle): keys carried as their
  interned pool index (`hash_key_index_at` / `hash_pair_indexed_at`),
  single-key wraps stored with `store_hash_indexed_key`, key
  comparisons by index — no key-text interning per wrap; its test also
  gates the SRL corpus via `INCREMENTAL_EXTRA_CORPUS`.
- `src/walk.rs`: `hash_get` reads keys through `hash_key_index_at`.
- **1.8.40 trap found**: the borrowed raw accessors (`hash_item`,
  `array_item`, `hash_values`) now build a lazy whole-pool `legacy`
  view (`OnceLock<Box<[AstNode]>>`) that every pool write drops
  (`touch()`). Any pass interleaving them with stores goes quadratic —
  normalize's first 1.8.40 run measured **241 s CPU** for the corpus
  before switching to the indexed accessors (0.57 s after). Reported
  upstream-worthy; expressir no longer calls them. The remaining
  CPU cost is the packed pool decode: a plain-parse heavy workload
  pays ~25% raw parse CPU for ~3.7× less arena memory.
- `examples/incr_ab_probe.rs` was scratch (not committed);
  `examples/incremental_bench.rs` is unchanged and now exercises the
  VM session.

## #302 remark attachment: linear span-scope map (2026-12-31)

The tagged attacher's source-text fallback
(`find_span_scope_by_source_text`) re-scanned every source line per
remark; annotated schemas whose `(*"tag" ... *)` blocks trail
END_SCHEMA are outside every scope-map entry and every indexed span,
so each remark rescanned the whole file (quadratic: 492 remarks ×
~3,799 lines, two lowercased Strings per line and kind). Replaced
with a one-pass `span_scope_map(source)` (successor-list fill, built
lazily once on first fallback use) and an allocation-free
`contains_ignore_ascii_case` search.

Measured on `geometric_model_schema_annotated.exp` (185 KiB, 492
tagged + 13 untagged remarks; process CPU, best-of-5, shared host):

| stage | before | after |
|---|---|---|
| scan | 0.4 ms | 0.4 ms |
| index | 0.5 ms | 0.5 ms |
| attach_tagged | 540.9 ms | **9.7 ms (55.8×)** |
| attach_untagged | 3.1 ms | 3.1 ms |
| attach (tagged+untagged) | 559.7 ms | **13.8 ms** |
| full attached parse | 635.9 ms | **80.7 ms (7.9×)** |

Wire parity: the attached wire is byte-identical before/after on the
annotated fixture (default and `--annotations`: sha256 `8d577471…`,
918,090 B) and over the SRL 136-file corpus (all 136 hashes equal).
Tests: `span_scope_map_matches_the_single_query_probe` (oracle = the
old one-line-at-a-time scan), seeded-span and ASCII-search tests;
`examples/attach_probe.rs` added for the stage split.
