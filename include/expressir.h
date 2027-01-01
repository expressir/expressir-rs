/*
 * expressir.h — the stable C ABI of the expressir Rust engine.
 *
 * Generated from src/ffi/c_express.rs by cbindgen (cbindgen.toml).
 * Do not edit by hand: run scripts/gen_c_header.sh after changing the
 * C ABI; `cargo test --test c_abi_header` fails when the header drifts.
 *
 * ABI contract:
 *  - String results are JSON (or text) allocated by the engine and must
 *    be released with expr_string_free().
 *  - On failure the functions return NULL and expr_last_error() holds
 *    the message until the next call on the same thread.
 *  - Handle pointers (ExprSession, ExprSet, ExprBatch) are opaque; release
 *    them with their *_free function. NULL and already-freed handles
 *    are ignored by *_free; any other use sets the error and fails.
 */

#ifndef EXPRESSIR_H
#define EXPRESSIR_H

#include <stdint.h>
#include <stddef.h>

// Opaque handle to a running batch compile (see [`expr_batch_start`]).
typedef struct ExprBatch ExprBatch;

// Opaque handle to an incremental session (see [`expr_session_new`]).
typedef struct ExprSession ExprSession;

// Opaque handle to a compiled-set reader (see [`expr_set_open`]).
typedef struct ExprSet ExprSet;

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

// The crate version.
const char *expr_version(void);

// The last error on this thread (stable until the next call).
const char *expr_last_error(void);

// Parses an EXPRESS schema into the model-hash wire JSON.
char *expr_parse_schema(const char *source);

// Parses an EXPRESS schema into the compact declaration inventory
// JSON (expressir-rs#301) — the same shape the wasm `parse_schema`
// export returns: an array of `{"name", "entities": [{"name",
// "attributes": [names]}]}` rows. NULL with the error slot set on a
// NULL or unparsable source.
char *expr_schema_inventory(const char *source);

// Attaches remarks to a wire (tagged + untagged, the core-lane
// pipeline); `annotations` non-zero enables the EXPRESSdoc
// distinction. Returns the attached wire JSON.
char *expr_attach_remarks(const char *wire_json, const char *source, int32_t annotations);

// Formats a wire; `no_remarks` non-zero strips remarks.
char *expr_format(const char *wire_json, int32_t no_remarks);

// Formats a wire with the formatter's full flag pair
// (expressir-rs#301) — the ruby
// `Core.format_model_hash(wire, no_remarks, keep_untagged_remarks)`:
// `no_remarks` non-zero strips remarks, `keep_untagged_remarks`
// non-zero keeps the source's untagged remarks in the plain
// (`no_remarks`) form. [`expr_format`] is the
// `keep_untagged_remarks = false` call. NULL with the error slot set
// on a NULL or malformed wire.
char *expr_format_options(const char *wire_json, int32_t no_remarks, int32_t keep_untagged_remarks);

// Runs the checker over a wire; `dialect` may be NULL. Returns the
// findings as a JSON array.
char *expr_check(const char *wire_json, const char *dialect);

// Resolves a wire's references in place (#635): fills `base_path` on
// every reference node exactly like the ruby
// ResolveReferencesModelVisitor. Returns the resolved wire.
char *expr_resolve(const char *wire_json);

// Renders the checker findings over a wire as a SARIF 2.1.0 document
// — the ruby `Express::CheckSarif` / `validate check --format sarif`
// (expressir#1102). `findings_json` NULL runs the core checker over
// `wire_json` (using `dialect`, nullable); otherwise it is the finding
// array to render. `options_json` NULL, empty, or a JSON object:
// `tool_version` (default the engine version), `cwd` (the artifact URI
// base, default the process working directory), `sources` (object
// mapping each schema `file` path to its source text — supplies the
// regions), `pretty` (boolean, default true) and `node_regions`
// (boolean, default false: attach the checker's offending nodes when
// running the checker).
char *expr_check_sarif(const char *wire_json,
                       const char *findings_json,
                       const char *options_json,
                       const char *dialect);

// Canonical JSON of any JSON value — the ruby `Receipt.generate` /
// `ValidationReceipt.canonical_json` (expressir#1102): recursively
// sorted object keys, UTF-8, compact separators.
char *expr_receipt_canonical(const char *value_json);

// SHA-256 hex of the canonical JSON — the ruby
// `ValidationReceipt.digest_for` over a JSON value (object keys are
// sorted before hashing).
char *expr_receipt_digest(const char *value_json);

// Builds a clause-cited validation receipt — the ruby
// `ValidationReceipt.generate` (expressir#1102). `input_json` is
// `{files: [{path, source}] | {path: source}, dialect?, tool_version?,
// grammar_digest?, generated_at?}`; returns the canonical receipt JSON
// with `receipt_digest`. Ed25519 signing is the host's step over
// [`expr_receipt_signature_bytes`].
char *expr_receipt_build(const char *input_json);

// The exact canonical bytes an Ed25519 signature covers: the canonical
// receipt without `signature` (including `receipt_digest`).
char *expr_receipt_signature_bytes(const char *receipt_json);

// Attaches a signature `{alg, value}` (base64) to a receipt and
// returns the signed receipt as canonical JSON — the ruby
// `ValidationReceipt::Builder#sign_payload` output.
char *expr_receipt_attach_signature(const char *receipt_json, const char *alg, const char *value);

// Verifies a receipt — the ruby `ValidationReceipt.verify_json` minus
// the Ed25519 cryptography (expressir#1102). `options_json` NULL,
// empty, or `{files?: [{path, source}] | {path: source},
// verify_signature?: bool, signature_valid?: bool, cwd?: string}`;
// `signature_valid` is the host's Ed25519 verdict over the canonical
// receipt and absent leaves a signed receipt at `missing_key`, like
// the ruby no-key path. Returns the verification report as canonical
// JSON (`{verified, checks, errors}`).
char *expr_receipt_verify(const char *receipt_json, const char *options_json);

// Parses an ISO-10303-21 exchange structure and re-emits it (#642):
// the parse → write round trip through the full value model. Returns
// the canonical text, or NULL with the error slot set.
char *expr_round_trip_population(const char *source);

// Parses an ISO-10303-21 population into its structural inventory JSON.
char *expr_parse_population(const char *source);

// Validates a population's records against a schema's entity
// inventory; returns the verdict JSON.
char *expr_validate_population(const char *entities_json, const char *source);

// Scans an EXPRESS source for non-ASCII violations (#643); returns
// the violation JSON array (run, line, column, char details and
// replacement suggestions).
char *expr_scan_ascii(const char *source, int32_t check_remarks);

// Diffs two ISO-10303-21 exchange structures (#642): added, removed
// and changed instance ids. Returns the diff JSON, or NULL with the
// error slot set.
char *expr_diff_population(const char *base, const char *revised);

// Serializes an ISO-10303-21 exchange structure to the tagged-value
// JSON wire (#642).
char *expr_population_json(const char *source);

// Types a population's instances against a schema wire (ISO
// 10303-11 9.2.5, #642). `schema_index` selects the schema among the
// wire's schemas. Returns the typing report JSON.
char *expr_type_population(const char *schema_wire, int32_t schema_index, const char *source);

// Validates a population against a schema wire (ISO 10303-21 clause
// 12 semantics, #642). `schema_index` selects the schema. Returns
// the notes JSON.
char *expr_validate_population_semantic(const char *schema_wire,
                                        int32_t schema_index,
                                        const char *source);

// The documentation-coverage engine (#644): wire JSON + a JSON array
// of skip expressions in, the per-schema row report out.
char *expr_coverage(const char *wire_json, const char *skip_types_json);

// The clause 9 uos binding writer (#640): population + schema wires
// and the options object in, the uos document out.
char *expr_uos_xml(const char *population_json, const char *schema_json, const char *options_json);

// The EXPRESS-to-XML-Schema writer (#641): a schema wire in, the
// xs:schema document out.
char *expr_xsd_xml(const char *schema_json);

// The LSP navigation inventory (#646): a document source in, the
// declarations + resolved references rows out.
char *expr_lsp_inventory(const char *source);

// The LSP document-symbol rows (#646): a document source in, the
// symbol rows out.
char *expr_lsp_symbols(const char *source);

// The LSP rename edit rows (#646): a document source and a
// declaration path in, the edit rows out.
char *expr_lsp_rename_edits(const char *source, const char *path);

// Frees a string returned by any `expr_*` function.
//
// # Safety
// `ptr` must be a pointer handed out by this module and not freed
// before; dereferencing it is the caller's contract, like any free.
void expr_string_free(char *ptr);

// The concatenated artifact for `root_id` over a resolved repository
// wire (#636): `{ "ids": [...], "artifact": "..." }` — the sections
// embed the files the wire names, readable at the caller.
char *expr_concat_schema(const char *repository_wire, const char *root_id);

// The SHTOLO longform over a resolved repository wire (#636): the
// full stage order. Returns the longform schema wire as JSON.
char *expr_flatten_schema(const char *repository_wire,
                          const char *root_id,
                          const char *longform_name);

// The P21 recovery envelope over raw exchange-structure text (#627):
// the population on well-formed input, the failure forensics on
// malformed input. Returns the envelope as JSON.
char *expr_parse_population_recovering(const char *source);

// The eengine-style per-instance cross-reference report (eengine
// `--xref` parity): the report text over an EXPRESS schema and a
// Part 21 population.
char *expr_xref(const char *schema_source, const char *population_source);

// Scans an EXPRESS source for remarks (expressir-rs#294): returns a
// JSON array of `RemarkUnit` rows (`position`, `end_position`,
// `line`, `text`, `tag`, `format`) in source order. `annotations`
// non-zero recognizes the EXPRESSdoc `---` / `(**` forms (the
// `remark::scan_with` mode).
char *expr_scan_remarks(const char *source, int32_t annotations);

// Parses a clause 9 uos document against a schema wire (the schema
// node from the model wire, like `expr_uos_xml` takes) — the ruby
// `P28::Uos.parse`; returns the population gate encoding as JSON.
char *expr_uos_parse(const char *xml, const char *schema_json);

// Parses an iso_10303_28 envelope — the ruby `P28::Document.parse`;
// returns the express elements, parsed schemas and per-uos
// populations as JSON.
char *expr_document_parse(const char *xml);

// Renders a schema wire as a JSON Schema 2020-12 document — the ruby
// `Interop::JsonSchema.export`; returns the JSON Schema document.
char *expr_json_schema(const char *schema_json);

// Renders a schema wire as OWL 2 Turtle — the ruby
// `Interop::Owl.export`; returns the Turtle text. `base_iri` NULL or
// empty selects the default `<https://expressir.org/owl/{id}#>` IRI.
char *expr_owl(const char *schema_json, const char *base_iri);

// Renders a schema wire as a SHACL 1.0 shapes graph — the ruby
// `Interop::Shacl.export` (`format` NULL, empty or `"turtle"`), its
// JSON-LD serialization (`"jsonld"`), or the JSON-LD `@context`
// document (`"context"`), mirroring `expressir export-shacl --format`.
// `base_iri` NULL or empty selects the default
// `<https://expressir.org/owl/{id}#>` IRI; `pretty` non-zero selects
// pretty-printed JSON for the JSON formats (the ruby default). The
// wire may be a schema node or an ExpFile/repository wire (the first
// schema is rendered, the siblings resolve its `USE`/`REFERENCE FROM`
// items).
char *expr_shacl(const char *schema_json,
                 const char *base_iri,
                 const char *format,
                 int32_t pretty);

// Renders a schema wire as the JSON-LD `@context` document — the ruby
// `Interop::JsonLd.export` (also `Interop::Shacl.export_context`).
// `base_iri` NULL or empty selects the default
// `<https://expressir.org/owl/{id}#>` IRI; `pretty` non-zero selects
// pretty-printed JSON (the ruby default).
char *expr_jsonld(const char *schema_json,
                  const char *base_iri,
                  int32_t pretty);

// Renders a schema wire as an EXPRESS-G Annex D entity-level DIM 0.2
// document — the ruby `Expressir::Interop::Expressg.entity_json`.
// `schema` NULL or empty selects the first schema of an ExpFile wire
// (or the lone schema node); `options_json` is NULL, empty, or a JSON
// object carrying `title` / `description` (a string, `false` to omit
// the field, or null for the default).
char *expr_expressg_entity(const char *wire_json,
                           const char *schema,
                           const char *options_json);

// Renders a schema wire as an EXPRESS-G Annex D schema-level DIM 0.2
// document — the ruby `Expressir::Interop::Expressg.schema_json` over
// the CLI entry set (the selected schema, or every schema of the wire,
// followed by the `USE`/`REFERENCE` interface targets not loaded in
// the wire). `schema` NULL or empty selects every schema; `options_json`
// may carry `title` / `description` (string, `false` to omit, or null
// for the default) and `graph_id`.
char *expr_expressg_schema(const char *wire_json,
                           const char *schema,
                           const char *options_json);

// Renders a schema wire as the EXPRESS-G page DIM 0.2 documents (a JSON
// array) — the ruby `Expressir::Interop::Expressg.pages_json`.
// `schema` NULL or empty selects the first schema of the wire;
// `options_json` may carry `max_nodes` (default 20),
// `include_schema_level` (default false) and `plan` (`"auto"`,
// `"remarks"`, or null for the ruby default: the `__expressg` remark
// blocks when present, else automatic pagination). Explicit plans read
// `remark_items`, so pass a wire with attached remarks.
char *expr_expressg_pages(const char *wire_json,
                          const char *schema,
                          const char *options_json);

// Renders a DIM 0.2 document (JSON text) to SVG through an external
// etassia executable — the ruby
// `Expressir::Interop::Expressg::Renderer#render` bridge. The engine is
// discovered through `EXPRESSIR_ETASSIA_BIN` (an executable, invoked as
// `etassia render FILE --output OUT`), then `etassia` on PATH; the
// ruby-tier in-process gem discovery does not apply. `options_json` may
// carry `env` (an object of environment lookups/overrides, the ruby
// `Renderer.new(env:)` hash). On failure returns NULL, sets
// `expr_last_error` to the message and
// `expr_expressg_render_error_kind` to the typed kind.
char *expr_expressg_render(const char *document_json, const char *options_json);

// The typed kind of the last `expr_expressg_render` failure on this
// thread: `"invalid_document"`, `"unavailable"`, `"unsupported"` or
// `"render"`, or `""` after a success or when the last render call did
// not fail.
const char *expr_expressg_render_error_kind(void);

// Renders the interface dependency GraphViz DOT text over a
// repository wire — the ruby `Express::InterfaceDot#write`.
// `root_schema` is the root schema's index in `schemas` (negative
// clamps to 0). `options_json` is NULL, empty, or a JSON object:
// `iface` (`"both"` | `"use"` | `"ref"`, default `"both"`),
// `uf_color`/`rf_color` (default `"blue"`/`"green"`), `depth`
// (non-negative integer or null, default null), `prune` (array of
// schema names, default `[]`) and `version` (header line, default
// the engine version).
char *expr_interface_dot(const char *repository_json,
                         int32_t root_schema,
                         const char *options_json);

// Evaluates one expression wire against a JSON variable map (the
// gate encoding) — the ruby `Eval::Expression.evaluate`; returns the
// result value as JSON.
char *expr_eval_expression(const char *expression_json, const char *variables_json);

// Calls a schema function (falling through to the builtin table like
// the ruby interpreter) — the ruby `Interpreter#call`; returns the
// result value as JSON.
char *expr_eval_call(const char *schema_json, const char *name, const char *arguments_json);

// Checks a population's WHERE rules against a schema wire — the ruby
// `Eval::Rules.check`; returns the RuleResult sequence JSON.
char *expr_eval_rules_check(const char *schema_json, const char *population_json);

// Checks a population at population scale (WHERE rules over the
// subtype hierarchy, UNIQUE rules, global rules) — the ruby
// `Eval::Population.check`; returns the findings envelope JSON
// `{ "findings": [...] }`.
char *expr_eval_population_check(const char *schema_json, const char *population_json);

// Calls one builtin by name over JSON arguments — the ruby builtin
// table; returns the result value as JSON.
char *expr_eval_builtin(const char *name, const char *arguments_json);

// Compares two schema wires — the ruby `Express::SchemaCompare`; the
// delta sequence JSON `{ "deltas": [...] }` is the patch input.
char *expr_schema_compare(const char *base_json, const char *revised_json);

// Applies a delta sequence to a base schema wire — the ruby
// `Express::SchemaPatch.apply`. `deltas_json` is the
// `expr_schema_compare` output envelope (`{ "deltas": [...] }`);
// returns the revised schema wire.
char *expr_schema_patch(const char *base_json, const char *deltas_json);

// Opens an incremental session over `source`; returns its opaque
// handle, or NULL with the error slot set when the source does not
// parse. The caller owns the handle and releases it with
// [`expr_session_free`] (or passes it to [`expr_session_apply_edit`]
// / [`expr_session_wire`] first).
struct ExprSession *expr_session_new(const char *source);

// Applies one byte-range edit — replace the bytes
// `[start_byte, end_byte)` of the session's source with
// `replacement` — and re-parses incrementally. Returns a result JSON
// object: `{"ok":true}` when the edited source parses,
// `{"ok":false,"error":"..."}` when it does not (the session keeps
// the edited source and its next edit re-seeds from a full parse).
// Returns NULL with the error slot set for a NULL or stale handle, a
// NULL replacement, an out-of-range span, or a span whose ends are
// not UTF-8 character boundaries.
char *expr_session_apply_edit(struct ExprSession *handle,
                              uintptr_t start_byte,
                              uintptr_t end_byte,
                              const char *replacement);

// Emits the session's current model wire JSON — the same shape
// [`expr_parse_schema`] returns (`source.exp` path). Returns NULL
// with the error slot set for a NULL or stale handle, or when the
// session holds no tree (its last edit failed to parse).
char *expr_session_wire(struct ExprSession *handle);

// Releases a session handle from [`expr_session_new`]. NULL handles
// and handles that were already freed are ignored, so a double free
// is a no-op; any later use of the freed handle is rejected with the
// error slot set.
void expr_session_free(struct ExprSession *handle);

// Writes a compiled-set artifact from JSON entries — the ruby
// `Core.write_set`. `files_json` is a JSON array of `{"wire_path",
// "source_sha", "wire_json"}` objects (the compiled-set file shape;
// `wire_json` is the wire JSON as a string); `out_path` is the
// artifact path to write (atomically). `expressir_version` and
// `grammar_digest` NULL or empty select the engine's own
// [`VERSION`](crate::VERSION) and [`grammar_digest`](crate::grammar_digest).
// Returns the artifact header JSON (`magic`, `format_version`,
// `expressir_version`, `grammar_digest`, `set_digest`, `count`).
char *expr_set_write(const char *files_json,
                     const char *out_path,
                     const char *expressir_version,
                     const char *grammar_digest);

// Opens a compiled-set artifact read from disk; returns its opaque
// handle, or NULL with the error slot set when the file cannot be
// read, decodes, or carries the wrong magic or format version (the
// ruby `Core::Set.open`). Release the handle with
// [`expr_set_free`].
struct ExprSet *expr_set_open(const char *path);

// The artifact header JSON of an open set — the same object
// [`expr_set_write`] returns (the ruby `Set#digest` carries only
// `set_digest`; see [`expr_set_digest`]).
char *expr_set_header(struct ExprSet *handle);

// The artifact's set digest (SHA-256 hex over its sorted
// `wire_path\0source_sha` pairs) as plain text — the ruby
// `Set#digest`. NULL with the error slot set for a NULL or stale
// handle.
char *expr_set_digest(struct ExprSet *handle);

// The number of compiled files in the set — the ruby `Set#count`, or
// -1 with the error slot set for a NULL or stale handle.
int64_t expr_set_count(struct ExprSet *handle);

// Every wire path in the artifact, in artifact order, as a JSON array
// of strings — the ruby `Set#wire_paths` (no wire decoding). NULL
// with the error slot set for a NULL or stale handle.
char *expr_set_wire_paths(struct ExprSet *handle);

// The next file in artifact order as `{"wire_path", "wire"}`, or the
// JSON literal `null` once the cursor has drained — the ruby
// `Set#next`. NULL with the error slot set for a NULL or stale
// handle, or when the stored wire does not decode (the cursor still
// advances past the corrupt file, as in ruby).
char *expr_set_next(struct ExprSet *handle);

// One file addressed by wire path as `{"wire_path", "wire"}` — the
// ruby `Set#hydrate_one` lazy access, which does not move the
// [`expr_set_next`] cursor. NULL with the error slot set for a NULL
// or stale handle, an unknown wire path, or a stored wire that does
// not decode.
char *expr_set_hydrate_one(struct ExprSet *handle, const char *wire_path);

// Whether the artifact still matches the given sources — the ruby
// `Set#matches_sources`. `read_paths_json` is a JSON object mapping
// wire path to the physical source path to digest; returns the JSON
// literal `true` or `false`, or `null` when any wire path is absent
// from the mapping (or mapped to a non-string) so no verdict is
// possible. NULL with the error slot set for a NULL or stale handle
// or malformed `read_paths_json`.
char *expr_set_matches_sources(struct ExprSet *handle, const char *read_paths_json);

// Releases a compiled-set handle from [`expr_set_open`]. NULL handles
// and handles that were already freed are ignored; any later use of
// the freed handle is rejected with the error slot set.
void expr_set_free(struct ExprSet *handle);

// Starts a batch compile — the ruby `Core::BatchStream.start`.
// `jobs_json` is a JSON array of `[read_path, wire_path]` pairs
// (the ruby jobs array); `workers` 0 selects the available
// parallelism. Returns the opaque handle, or NULL with the error slot
// set on NULL jobs or malformed JSON. Outcomes are pulled in
// completion order with [`expr_batch_next`]; release the handle with
// [`expr_batch_free`].
struct ExprBatch *expr_batch_start(const char *jobs_json, uintptr_t workers);

// The next batch outcome as JSON — the ruby `BatchStream#next`: a
// success is `{"wire_path", "ok": true, "wire"}` (the wire is also
// retained in the handle for [`expr_batch_write_set`]) and a failure
// is `{"wire_path", "ok": false, "error"}`; the JSON literal `null`
// once the queue has drained. NULL with the error slot set for a
// NULL or stale handle.
char *expr_batch_next(struct ExprBatch *handle);

// Writes a compiled-set artifact from this batch's retained successful
// wires — the ruby `BatchStream#write_set`. Files are laid out in job
// order regardless of completion order. `read_paths_json` is a JSON
// object mapping each retained wire path to its physical source path
// (digested for `source_sha`); a retained wire path absent from the
// mapping is an error, as in ruby. `expressir_version` and
// `grammar_digest` NULL or empty select the engine's own values.
// Returns the artifact header JSON, like [`expr_set_write`].
char *expr_batch_write_set(struct ExprBatch *handle,
                           const char *out_path,
                           const char *read_paths_json,
                           const char *expressir_version,
                           const char *grammar_digest);

// Releases a batch handle from [`expr_batch_start`]. Dropping the
// handle drops the outcome receiver, which stops workers from
// compiling further jobs; NULL handles and repeated frees are no-ops,
// and any later use of the freed handle is rejected with the error
// slot set.
void expr_batch_free(struct ExprBatch *handle);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* EXPRESSIR_H */
