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
