//! The stable C ABI (expressir#620): a JSON-in/JSON-out surface over
//! the core operations — schema parse, remark attach, format, check,
//! and the Part 21 population — for FFI tiers that do not link the
//! crate as a Rust dependency (parsanol-rs's `ffi/c.rs` pattern:
//! thread-local error slot, `expr_string_free` for every returned
//! string). The expansion entries (expressir-rs#294) add the remark
//! scanner, the P28 readers, the interop writers, the evaluator,
//! schema compare/patch, and the stateful incremental session handle.
//! Round 3 (expressir-rs#301) adds the compact schema inventory, the
//! formatter's `keep_untagged_remarks` pair, and the compiled-set and
//! batch-compile handles.
//!
//! Error contract: every function returning a string returns NULL on
//! failure and `expr_last_error()` then holds the message until the
//! next call on the same thread. The handle functions
//! ([`expr_session_new`], [`expr_set_open`], [`expr_batch_start`] and
//! friends) return NULL from the constructor; a NULL, stale, or
//! already-freed handle is rejected with the error slot set.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc::Receiver, Arc, Mutex, OnceLock};

use serde_json::Value as Wire;

use crate::batch::{self, BatchOutcome};
use crate::compiled_set::{self, CompiledFile, CompiledSet};
use crate::model_json::ModelJsonError;
use crate::{EditOutcome, IncrementalSession};

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
    static LAST_RENDER_ERROR_KIND: RefCell<Option<crate::interop::expressg::RenderErrorKind>> =
        const { RefCell::new(None) };
}

fn set_render_error_kind(kind: Option<crate::interop::expressg::RenderErrorKind>) {
    LAST_RENDER_ERROR_KIND.with(|slot| *slot.borrow_mut() = kind);
}

fn render_error_kind_ptr() -> *const c_char {
    use crate::interop::expressg::RenderErrorKind;
    LAST_RENDER_ERROR_KIND.with(|slot| match *slot.borrow() {
        None => c"".as_ptr(),
        Some(RenderErrorKind::InvalidDocument) => c"invalid_document".as_ptr(),
        Some(RenderErrorKind::Unavailable) => c"unavailable".as_ptr(),
        Some(RenderErrorKind::Unsupported) => c"unsupported".as_ptr(),
        Some(RenderErrorKind::Render) => c"render".as_ptr(),
    })
}

fn set_error(msg: &str) {
    let stored = CString::new(msg).unwrap_or_default();
    LAST_ERROR.with(|slot| *slot.borrow_mut() = stored);
}

fn last_error_ptr() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

fn out(json: String) -> *mut c_char {
    CString::new(json).unwrap_or_default().into_raw()
}

fn input(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

/// The crate version.
#[no_mangle]
pub extern "C" fn expr_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

/// The last error on this thread (stable until the next call).
#[no_mangle]
pub extern "C" fn expr_last_error() -> *const c_char {
    last_error_ptr()
}

/// Parses an EXPRESS schema into the model-hash wire JSON.
#[no_mangle]
pub extern "C" fn expr_parse_schema(source: *const c_char) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    match crate::ParsedTree::parse(&source) {
        Ok(tree) => match tree.to_model_json("source.exp") {
            Ok(value) => out(value.to_string()),
            Err(ModelJsonError::MissingNode) => {
                set_error("model json: missing node");
                std::ptr::null_mut()
            }
        },
        Err(err) => {
            set_error(&format!("parse: {err:?}"));
            std::ptr::null_mut()
        }
    }
}

/// Parses an EXPRESS schema into the compact declaration inventory
/// JSON (expressir-rs#301) — the same shape the wasm `parse_schema`
/// export returns: an array of `{"name", "entities": [{"name",
/// "attributes": [names]}]}` rows. NULL with the error slot set on a
/// NULL or unparsable source.
#[no_mangle]
pub extern "C" fn expr_schema_inventory(source: *const c_char) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    match crate::wasm::parse_schema_json(source) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Attaches remarks to a wire (tagged + untagged, the core-lane
/// pipeline); `annotations` non-zero enables the EXPRESSdoc
/// distinction. Returns the attached wire JSON.
#[no_mangle]
pub extern "C" fn expr_attach_remarks(
    wire_json: *const c_char,
    source: *const c_char,
    annotations: i32,
) -> *mut c_char {
    let (Some(wire_json), Some(source)) = (input(wire_json), input(source)) else {
        set_error("wire_json or source is NULL");
        return std::ptr::null_mut();
    };
    let mut wire: serde_json::Value = match serde_json::from_str(&wire_json) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("wire json: {err}"));
            return std::ptr::null_mut();
        }
    };
    crate::attach::attach_tagged_remarks(&mut wire, &source, annotations != 0);
    crate::attach::attach_untagged_remarks(&mut wire, &source, annotations != 0);
    out(wire.to_string())
}

/// Formats a wire; `no_remarks` non-zero strips remarks.
#[no_mangle]
pub extern "C" fn expr_format(wire_json: *const c_char, no_remarks: i32) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let wire: serde_json::Value = match serde_json::from_str(&wire_json) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("wire json: {err}"));
            return std::ptr::null_mut();
        }
    };
    out(crate::formatter::format(&wire, no_remarks != 0))
}

/// Formats a wire with the formatter's full flag pair
/// (expressir-rs#301) — the ruby
/// `Core.format_model_hash(wire, no_remarks, keep_untagged_remarks)`:
/// `no_remarks` non-zero strips remarks, `keep_untagged_remarks`
/// non-zero keeps the source's untagged remarks in the plain
/// (`no_remarks`) form. [`expr_format`] is the
/// `keep_untagged_remarks = false` call. NULL with the error slot set
/// on a NULL or malformed wire.
#[no_mangle]
pub extern "C" fn expr_format_options(
    wire_json: *const c_char,
    no_remarks: i32,
    keep_untagged_remarks: i32,
) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let wire: Wire = match serde_json::from_str(&wire_json) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("wire json: {err}"));
            return std::ptr::null_mut();
        }
    };
    out(crate::formatter::format_with_keep(
        &wire,
        no_remarks != 0,
        keep_untagged_remarks != 0,
    ))
}

/// Runs the checker over a wire; `dialect` may be NULL. Returns the
/// findings as a JSON array.
#[no_mangle]
pub extern "C" fn expr_check(wire_json: *const c_char, dialect: *const c_char) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let dialect = input(dialect);
    let mut wire: serde_json::Value = match serde_json::from_str(&wire_json) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("wire json: {err}"));
            return std::ptr::null_mut();
        }
    };
    let notes = crate::checker::check(&mut wire, dialect.as_deref());
    let findings: Vec<serde_json::Value> = notes.iter().map(|note| note.to_json()).collect();
    match serde_json::to_string(&findings) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// Resolves a wire's references in place (#635): fills `base_path` on
/// every reference node exactly like the ruby
/// ResolveReferencesModelVisitor. Returns the resolved wire.
#[no_mangle]
pub extern "C" fn expr_resolve(wire_json: *const c_char) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let mut wire: serde_json::Value = match serde_json::from_str(&wire_json) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("wire json: {err}"));
            return std::ptr::null_mut();
        }
    };
    crate::checker::resolve_references(&mut wire);
    out(wire.to_string())
}

/// Renders the checker findings over a wire as a SARIF 2.1.0 document
/// — the ruby `Express::CheckSarif` / `validate check --format sarif`
/// (expressir#1102). `findings_json` NULL runs the core checker over
/// `wire_json` (using `dialect`, nullable); otherwise it is the finding
/// array to render. `options_json` NULL, empty, or a JSON object:
/// `tool_version` (default the engine version), `cwd` (the artifact URI
/// base, default the process working directory), `sources` (object
/// mapping each schema `file` path to its source text — supplies the
/// regions), `pretty` (boolean, default true) and `node_regions`
/// (boolean, default false: attach the checker's offending nodes when
/// running the checker).
#[no_mangle]
pub extern "C" fn expr_check_sarif(
    wire_json: *const c_char,
    findings_json: *const c_char,
    options_json: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let wire: Wire = match serde_json::from_str(&wire_json) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("wire json: {err}"));
            return std::ptr::null_mut();
        }
    };
    let findings = input(findings_json);
    let options = input(options_json);
    let dialect = input(dialect);
    match crate::sarif::check_sarif_request(
        wire,
        findings.as_deref(),
        options.as_deref(),
        dialect.as_deref(),
    ) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Canonical JSON of any JSON value — the ruby `Receipt.generate` /
/// `ValidationReceipt.canonical_json` (expressir#1102): recursively
/// sorted object keys, UTF-8, compact separators.
#[no_mangle]
pub extern "C" fn expr_receipt_canonical(value_json: *const c_char) -> *mut c_char {
    let Some(value_json) = input(value_json) else {
        set_error("value_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::receipt::canonical_json_text(&value_json) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// SHA-256 hex of the canonical JSON — the ruby
/// `ValidationReceipt.digest_for` over a JSON value (object keys are
/// sorted before hashing).
#[no_mangle]
pub extern "C" fn expr_receipt_digest(value_json: *const c_char) -> *mut c_char {
    let Some(value_json) = input(value_json) else {
        set_error("value_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::receipt::digest_for_text(&value_json) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Builds a clause-cited validation receipt — the ruby
/// `ValidationReceipt.generate` (expressir#1102). `input_json` is
/// `{files: [{path, source}] | {path: source}, dialect?, tool_version?,
/// grammar_digest?, generated_at?}`; returns the canonical receipt JSON
/// with `receipt_digest`. Ed25519 signing is the host's step over
/// [`expr_receipt_signature_bytes`].
#[no_mangle]
pub extern "C" fn expr_receipt_build(input_json: *const c_char) -> *mut c_char {
    let Some(input_json) = input(input_json) else {
        set_error("input_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::receipt::build_receipt_json(&input_json) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The exact canonical bytes an Ed25519 signature covers: the canonical
/// receipt without `signature` (including `receipt_digest`).
#[no_mangle]
pub extern "C" fn expr_receipt_signature_bytes(receipt_json: *const c_char) -> *mut c_char {
    let Some(receipt_json) = input(receipt_json) else {
        set_error("receipt_json is NULL");
        return std::ptr::null_mut();
    };
    let receipt: Wire = match serde_json::from_str(&receipt_json) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("receipt json: {err}"));
            return std::ptr::null_mut();
        }
    };
    match crate::receipt::signature_bytes(&receipt) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Attaches a signature `{alg, value}` (base64) to a receipt and
/// returns the signed receipt as canonical JSON — the ruby
/// `ValidationReceipt::Builder#sign_payload` output.
#[no_mangle]
pub extern "C" fn expr_receipt_attach_signature(
    receipt_json: *const c_char,
    alg: *const c_char,
    value: *const c_char,
) -> *mut c_char {
    let (Some(receipt_json), Some(alg), Some(value)) =
        (input(receipt_json), input(alg), input(value))
    else {
        set_error("receipt_json, alg or value is NULL");
        return std::ptr::null_mut();
    };
    match crate::receipt::attach_signature_json(&receipt_json, &alg, &value) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Verifies a receipt — the ruby `ValidationReceipt.verify_json` minus
/// the Ed25519 cryptography (expressir#1102). `options_json` NULL,
/// empty, or `{files?: [{path, source}] | {path: source},
/// verify_signature?: bool, signature_valid?: bool, cwd?: string}`;
/// `signature_valid` is the host's Ed25519 verdict over the canonical
/// receipt and absent leaves a signed receipt at `missing_key`, like
/// the ruby no-key path. Returns the verification report as canonical
/// JSON (`{verified, checks, errors}`).
#[no_mangle]
pub extern "C" fn expr_receipt_verify(
    receipt_json: *const c_char,
    options_json: *const c_char,
) -> *mut c_char {
    let Some(receipt_json) = input(receipt_json) else {
        set_error("receipt_json is NULL");
        return std::ptr::null_mut();
    };
    let options = input(options_json);
    match crate::receipt::verify_receipt_json(&receipt_json, options.as_deref()) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Parses an ISO-10303-21 exchange structure and re-emits it (#642):
/// the parse → write round trip through the full value model. Returns
/// the canonical text, or NULL with the error slot set.
#[no_mangle]
pub extern "C" fn expr_round_trip_population(source: *const c_char) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    match crate::population::round_trip_population(&source) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Parses an ISO-10303-21 population into its structural inventory JSON.
#[no_mangle]
pub extern "C" fn expr_parse_population(source: *const c_char) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    match crate::wasm::parse_population_json(source) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Validates a population's records against a schema's entity
/// inventory; returns the verdict JSON.
#[no_mangle]
pub extern "C" fn expr_validate_population(
    entities_json: *const c_char,
    source: *const c_char,
) -> *mut c_char {
    let (Some(entities_json), Some(source)) = (input(entities_json), input(source)) else {
        set_error("entities_json or source is NULL");
        return std::ptr::null_mut();
    };
    match crate::wasm::validate_population_json(entities_json, source) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Scans an EXPRESS source for non-ASCII violations (#643); returns
/// the violation JSON array (run, line, column, char details and
/// replacement suggestions).
#[no_mangle]
pub extern "C" fn expr_scan_ascii(source: *const c_char, check_remarks: i32) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    let violations = crate::validate_ascii::scan_source(&source, check_remarks != 0);
    match serde_json::to_string(&violations) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// Diffs two ISO-10303-21 exchange structures (#642): added, removed
/// and changed instance ids. Returns the diff JSON, or NULL with the
/// error slot set.
#[no_mangle]
pub extern "C" fn expr_diff_population(base: *const c_char, revised: *const c_char) -> *mut c_char {
    let (Some(base), Some(revised)) = (input(base), input(revised)) else {
        set_error("base or revised is NULL");
        return std::ptr::null_mut();
    };
    let base = crate::population::parse_full_population(&base);
    let revised = crate::population::parse_full_population(&revised);
    match (base, revised) {
        (Ok(base), Ok(revised)) => {
            let diff = crate::population::diff_populations(&base, &revised);
            match serde_json::to_string(&diff) {
                Ok(json) => out(json),
                Err(err) => {
                    set_error(&format!("serialize: {err}"));
                    std::ptr::null_mut()
                }
            }
        }
        (Err(err), _) | (_, Err(err)) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Serializes an ISO-10303-21 exchange structure to the tagged-value
/// JSON wire (#642).
#[no_mangle]
pub extern "C" fn expr_population_json(source: *const c_char) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    match crate::population::parse_full_population(&source) {
        Ok(population) => {
            let wire = crate::population::population_to_json_value(&population);
            out(wire.to_string())
        }
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Types a population's instances against a schema wire (ISO
/// 10303-11 9.2.5, #642). `schema_index` selects the schema among the
/// wire's schemas. Returns the typing report JSON.
#[no_mangle]
pub extern "C" fn expr_type_population(
    schema_wire: *const c_char,
    schema_index: i32,
    source: *const c_char,
) -> *mut c_char {
    let (Some(schema_wire), Some(source)) = (input(schema_wire), input(source)) else {
        set_error("schema_wire or source is NULL");
        return std::ptr::null_mut();
    };
    let wire: serde_json::Value = match serde_json::from_str(&schema_wire) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("schema wire: {err}"));
            return std::ptr::null_mut();
        }
    };
    match crate::population::parse_full_population(&source) {
        Ok(population) => {
            let report = crate::p21_typing::type_population(
                &wire,
                schema_index.max(0) as usize,
                &population,
            );
            match serde_json::to_string(&report) {
                Ok(json) => out(json),
                Err(err) => {
                    set_error(&format!("serialize: {err}"));
                    std::ptr::null_mut()
                }
            }
        }
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Validates a population against a schema wire (ISO 10303-21 clause
/// 12 semantics, #642). `schema_index` selects the schema. Returns
/// the notes JSON.
#[no_mangle]
pub extern "C" fn expr_validate_population_semantic(
    schema_wire: *const c_char,
    schema_index: i32,
    source: *const c_char,
) -> *mut c_char {
    let (Some(schema_wire), Some(source)) = (input(schema_wire), input(source)) else {
        set_error("schema_wire or source is NULL");
        return std::ptr::null_mut();
    };
    let wire: serde_json::Value = match serde_json::from_str(&schema_wire) {
        Ok(value) => value,
        Err(err) => {
            set_error(&format!("schema wire: {err}"));
            return std::ptr::null_mut();
        }
    };
    match crate::population::parse_full_population(&source) {
        Ok(population) => {
            let report =
                crate::p21_validator::validate(&wire, schema_index.max(0) as usize, &population);
            match serde_json::to_string(&report) {
                Ok(json) => out(json),
                Err(err) => {
                    set_error(&format!("serialize: {err}"));
                    std::ptr::null_mut()
                }
            }
        }
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The documentation-coverage engine (#644): wire JSON + a JSON array
/// of skip expressions in, the per-schema row report out.
#[no_mangle]
pub extern "C" fn expr_coverage(
    wire_json: *const c_char,
    skip_types_json: *const c_char,
) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let Some(skip_types_json) = input(skip_types_json) else {
        set_error("skip_types_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::coverage::coverage_model_json(&wire_json, &skip_types_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The clause 9 uos binding writer (#640): population + schema wires
/// and the options object in, the uos document out.
#[no_mangle]
pub extern "C" fn expr_uos_xml(
    population_json: *const c_char,
    schema_json: *const c_char,
    options_json: *const c_char,
) -> *mut c_char {
    let Some(population_json) = input(population_json) else {
        set_error("population_json is NULL");
        return std::ptr::null_mut();
    };
    let Some(schema_json) = input(schema_json) else {
        set_error("schema_json is NULL");
        return std::ptr::null_mut();
    };
    let Some(options_json) = input(options_json) else {
        set_error("options_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::p28::uos_xml_json(&population_json, &schema_json, &options_json) {
        Ok(xml) => out(xml),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The EXPRESS-to-XML-Schema writer (#641): a schema wire in, the
/// xs:schema document out.
#[no_mangle]
pub extern "C" fn expr_xsd_xml(schema_json: *const c_char) -> *mut c_char {
    let Some(schema_json) = input(schema_json) else {
        set_error("schema_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::xsd::xsd_xml_json(&schema_json) {
        Ok(xml) => out(xml),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The LSP navigation inventory (#646): a document source in, the
/// declarations + resolved references rows out.
#[no_mangle]
pub extern "C" fn expr_lsp_inventory(source: *const c_char) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    match crate::lsp::inventory_json(&source) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The LSP document-symbol rows (#646): a document source in, the
/// symbol rows out.
#[no_mangle]
pub extern "C" fn expr_lsp_symbols(source: *const c_char) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    match crate::lsp::symbols_json(&source) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The LSP rename edit rows (#646): a document source and a
/// declaration path in, the edit rows out.
#[no_mangle]
pub extern "C" fn expr_lsp_rename_edits(source: *const c_char, path: *const c_char) -> *mut c_char {
    let (Some(source), Some(path)) = (input(source), input(path)) else {
        set_error("source or path is NULL");
        return std::ptr::null_mut();
    };
    match crate::lsp::rename_edits_json(&source, &path) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Frees a string returned by any `expr_*` function.
///
/// # Safety
/// `ptr` must be a pointer handed out by this module and not freed
/// before; dereferencing it is the caller's contract, like any free.
#[no_mangle]
pub unsafe extern "C" fn expr_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}

/// The concatenated artifact for `root_id` over a resolved repository
/// wire (#636): `{ "ids": [...], "artifact": "..." }` — the sections
/// embed the files the wire names, readable at the caller.
#[no_mangle]
pub extern "C" fn expr_concat_schema(
    repository_wire: *const c_char,
    root_id: *const c_char,
) -> *mut c_char {
    let Some(repository_wire) = input(repository_wire) else {
        set_error("repository_wire is NULL");
        return std::ptr::null_mut();
    };
    let Some(root_id) = input(root_id) else {
        set_error("root_id is NULL");
        return std::ptr::null_mut();
    };
    match crate::wasm::concat_schema_json(repository_wire, root_id) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The SHTOLO longform over a resolved repository wire (#636): the
/// full stage order. Returns the longform schema wire as JSON.
#[no_mangle]
pub extern "C" fn expr_flatten_schema(
    repository_wire: *const c_char,
    root_id: *const c_char,
    longform_name: *const c_char,
) -> *mut c_char {
    let Some(repository_wire) = input(repository_wire) else {
        set_error("repository_wire is NULL");
        return std::ptr::null_mut();
    };
    let Some(root_id) = input(root_id) else {
        set_error("root_id is NULL");
        return std::ptr::null_mut();
    };
    let Some(longform_name) = input(longform_name) else {
        set_error("longform_name is NULL");
        return std::ptr::null_mut();
    };
    match crate::wasm::flatten_schema_json(repository_wire, root_id, longform_name) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The P21 recovery envelope over raw exchange-structure text (#627):
/// the population on well-formed input, the failure forensics on
/// malformed input. Returns the envelope as JSON.
#[no_mangle]
pub extern "C" fn expr_parse_population_recovering(source: *const c_char) -> *mut c_char {
    let Some(input) = input(source) else {
        set_error("input is NULL");
        return std::ptr::null_mut();
    };
    match crate::wasm::parse_population_recovering_json(input) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// The eengine-style per-instance cross-reference report (eengine
/// `--xref` parity): the report text over an EXPRESS schema and a
/// Part 21 population.
#[no_mangle]
pub extern "C" fn expr_xref(
    schema_source: *const c_char,
    population_source: *const c_char,
) -> *mut c_char {
    let Some(schema) = input(schema_source) else {
        set_error("schema_source is NULL");
        return std::ptr::null_mut();
    };
    let Some(population) = input(population_source) else {
        set_error("population_source is NULL");
        return std::ptr::null_mut();
    };
    match crate::wasm::xref_json(schema, population) {
        Ok(report) => out(report),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Scans an EXPRESS source for remarks (expressir-rs#294): returns a
/// JSON array of `RemarkUnit` rows (`position`, `end_position`,
/// `line`, `text`, `tag`, `format`) in source order. `annotations`
/// non-zero recognizes the EXPRESSdoc `---` / `(**` forms (the
/// `remark::scan_with` mode).
#[no_mangle]
pub extern "C" fn expr_scan_remarks(source: *const c_char, annotations: i32) -> *mut c_char {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    let units = crate::remark::scan_with(&source, annotations != 0);
    match serde_json::to_string(&units) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// Parses a clause 9 uos document against a schema wire (the schema
/// node from the model wire, like `expr_uos_xml` takes) — the ruby
/// `P28::Uos.parse`; returns the population gate encoding as JSON.
#[no_mangle]
pub extern "C" fn expr_uos_parse(xml: *const c_char, schema_json: *const c_char) -> *mut c_char {
    let (Some(xml), Some(schema_json)) = (input(xml), input(schema_json)) else {
        set_error("xml or schema_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::p28::uos_parse_json(&xml, &schema_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Parses an iso_10303_28 envelope — the ruby `P28::Document.parse`;
/// returns the express elements, parsed schemas and per-uos
/// populations as JSON.
#[no_mangle]
pub extern "C" fn expr_document_parse(xml: *const c_char) -> *mut c_char {
    let Some(xml) = input(xml) else {
        set_error("xml is NULL");
        return std::ptr::null_mut();
    };
    match crate::p28::document_parse_json(&xml) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Renders a schema wire as a JSON Schema 2020-12 document — the ruby
/// `Interop::JsonSchema.export`; returns the JSON Schema document.
#[no_mangle]
pub extern "C" fn expr_json_schema(schema_json: *const c_char) -> *mut c_char {
    let Some(schema_json) = input(schema_json) else {
        set_error("schema_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::interop::json_schema_json(&schema_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Renders a schema wire as OWL 2 Turtle — the ruby
/// `Interop::Owl.export`; returns the Turtle text. `base_iri` NULL or
/// empty selects the default `<https://expressir.org/owl/{id}#>` IRI.
#[no_mangle]
pub extern "C" fn expr_owl(schema_json: *const c_char, base_iri: *const c_char) -> *mut c_char {
    let Some(schema_json) = input(schema_json) else {
        set_error("schema_json is NULL");
        return std::ptr::null_mut();
    };
    let base_iri = input(base_iri).unwrap_or_default();
    match crate::interop::owl_json(&schema_json, &base_iri) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Renders a schema wire as a SHACL 1.0 shapes graph — the ruby
/// `Interop::Shacl.export` (`format` NULL, empty or `"turtle"`), its
/// JSON-LD serialization (`"jsonld"`), or the JSON-LD `@context`
/// document (`"context"`), mirroring `expressir export-shacl --format`.
/// `base_iri` NULL or empty selects the default
/// `<https://expressir.org/owl/{id}#>` IRI; `pretty` non-zero selects
/// pretty-printed JSON for the JSON formats (the ruby default). The
/// wire may be a schema node or an ExpFile/repository wire (the first
/// schema is rendered, the siblings resolve its `USE`/`REFERENCE FROM`
/// items).
#[no_mangle]
pub extern "C" fn expr_shacl(
    schema_json: *const c_char,
    base_iri: *const c_char,
    format: *const c_char,
    pretty: i32,
) -> *mut c_char {
    let Some(schema_json) = input(schema_json) else {
        set_error("schema_json is NULL");
        return std::ptr::null_mut();
    };
    let base_iri = input(base_iri).unwrap_or_default();
    let format = input(format).unwrap_or_default();
    match crate::interop::shacl_export_json(&schema_json, &base_iri, &format, pretty != 0) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Renders a schema wire as the JSON-LD `@context` document — the ruby
/// `Interop::JsonLd.export` (also `Interop::Shacl.export_context`).
/// `base_iri` NULL or empty selects the default
/// `<https://expressir.org/owl/{id}#>` IRI; `pretty` non-zero selects
/// pretty-printed JSON (the ruby default).
#[no_mangle]
pub extern "C" fn expr_jsonld(
    schema_json: *const c_char,
    base_iri: *const c_char,
    pretty: i32,
) -> *mut c_char {
    let Some(schema_json) = input(schema_json) else {
        set_error("schema_json is NULL");
        return std::ptr::null_mut();
    };
    let base_iri = input(base_iri).unwrap_or_default();
    match crate::interop::jsonld_context_json(&schema_json, &base_iri, pretty != 0) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Renders a schema wire as an EXPRESS-G Annex D entity-level DIM 0.2
/// document — the ruby `Expressir::Interop::Expressg.entity_json`.
/// `schema` NULL or empty selects the first schema of an ExpFile wire
/// (or the lone schema node); `options_json` is NULL, empty, or a JSON
/// object carrying `title` / `description` (a string, `false` to omit
/// the field, or null for the default).
#[no_mangle]
pub extern "C" fn expr_expressg_entity(
    wire_json: *const c_char,
    schema: *const c_char,
    options_json: *const c_char,
) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let schema = input(schema).unwrap_or_default();
    let options_json = input(options_json);
    match crate::interop::expressg::entity_json(&wire_json, &schema, options_json.as_deref()) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Renders a schema wire as an EXPRESS-G Annex D schema-level DIM 0.2
/// document — the ruby `Expressir::Interop::Expressg.schema_json` over
/// the CLI entry set (the selected schema, or every schema of the wire,
/// followed by the `USE`/`REFERENCE` interface targets not loaded in
/// the wire). `schema` NULL or empty selects every schema; `options_json`
/// may carry `title` / `description` (string, `false` to omit, or null
/// for the default) and `graph_id`.
#[no_mangle]
pub extern "C" fn expr_expressg_schema(
    wire_json: *const c_char,
    schema: *const c_char,
    options_json: *const c_char,
) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let schema = input(schema).unwrap_or_default();
    let options_json = input(options_json);
    match crate::interop::expressg::schema_json(&wire_json, &schema, options_json.as_deref()) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Renders a schema wire as the EXPRESS-G page DIM 0.2 documents (a JSON
/// array) — the ruby `Expressir::Interop::Expressg.pages_json`.
/// `schema` NULL or empty selects the first schema of the wire;
/// `options_json` may carry `max_nodes` (default 20),
/// `include_schema_level` (default false) and `plan` (`"auto"`,
/// `"remarks"`, or null for the ruby default: the `__expressg` remark
/// blocks when present, else automatic pagination). Explicit plans read
/// `remark_items`, so pass a wire with attached remarks.
#[no_mangle]
pub extern "C" fn expr_expressg_pages(
    wire_json: *const c_char,
    schema: *const c_char,
    options_json: *const c_char,
) -> *mut c_char {
    let Some(wire_json) = input(wire_json) else {
        set_error("wire_json is NULL");
        return std::ptr::null_mut();
    };
    let schema = input(schema).unwrap_or_default();
    let options_json = input(options_json);
    match crate::interop::expressg::pages_json(&wire_json, &schema, options_json.as_deref()) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Renders a DIM 0.2 document (JSON text) to SVG through an external
/// etassia executable — the ruby
/// `Expressir::Interop::Expressg::Renderer#render` bridge. The engine is
/// discovered through `EXPRESSIR_ETASSIA_BIN` (an executable, invoked as
/// `etassia render FILE --output OUT`), then `etassia` on PATH; the
/// ruby-tier in-process gem discovery does not apply. `options_json` may
/// carry `env` (an object of environment lookups/overrides, the ruby
/// `Renderer.new(env:)` hash). On failure returns NULL, sets
/// `expr_last_error` to the message and
/// `expr_expressg_render_error_kind` to the typed kind.
#[no_mangle]
pub extern "C" fn expr_expressg_render(
    document_json: *const c_char,
    options_json: *const c_char,
) -> *mut c_char {
    set_render_error_kind(None);
    let Some(document_json) = input(document_json) else {
        set_error("document_json is NULL");
        set_render_error_kind(Some(
            crate::interop::expressg::RenderErrorKind::InvalidDocument,
        ));
        return std::ptr::null_mut();
    };
    let options_json = input(options_json);
    match crate::interop::expressg::render_svg(&document_json, options_json.as_deref()) {
        Ok(svg) => {
            set_render_error_kind(None);
            out(svg)
        }
        Err(err) => {
            set_error(&err.message);
            set_render_error_kind(Some(err.kind));
            std::ptr::null_mut()
        }
    }
}

/// The typed kind of the last `expr_expressg_render` failure on this
/// thread: `"invalid_document"`, `"unavailable"`, `"unsupported"` or
/// `"render"`, or `""` after a success or when the last render call did
/// not fail.
#[no_mangle]
pub extern "C" fn expr_expressg_render_error_kind() -> *const c_char {
    render_error_kind_ptr()
}

/// Renders the interface dependency GraphViz DOT text over a
/// repository wire — the ruby `Express::InterfaceDot#write`.
/// `root_schema` is the root schema's index in `schemas` (negative
/// clamps to 0). `options_json` is NULL, empty, or a JSON object:
/// `iface` (`"both"` | `"use"` | `"ref"`, default `"both"`),
/// `uf_color`/`rf_color` (default `"blue"`/`"green"`), `depth`
/// (non-negative integer or null, default null), `prune` (array of
/// schema names, default `[]`) and `version` (header line, default
/// the engine version).
#[no_mangle]
pub extern "C" fn expr_interface_dot(
    repository_json: *const c_char,
    root_schema: i32,
    options_json: *const c_char,
) -> *mut c_char {
    let Some(repository_json) = input(repository_json) else {
        set_error("repository_json is NULL");
        return std::ptr::null_mut();
    };
    let options_json = input(options_json);
    match crate::interop::interface_dot_json(
        &repository_json,
        root_schema.max(0) as usize,
        options_json.as_deref(),
    ) {
        Ok(text) => out(text),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Evaluates one expression wire against a JSON variable map (the
/// gate encoding) — the ruby `Eval::Expression.evaluate`; returns the
/// result value as JSON.
#[no_mangle]
pub extern "C" fn expr_eval_expression(
    expression_json: *const c_char,
    variables_json: *const c_char,
) -> *mut c_char {
    let (Some(expression_json), Some(variables_json)) =
        (input(expression_json), input(variables_json))
    else {
        set_error("expression_json or variables_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::eval::evaluate_json(&expression_json, &variables_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Calls a schema function (falling through to the builtin table like
/// the ruby interpreter) — the ruby `Interpreter#call`; returns the
/// result value as JSON.
#[no_mangle]
pub extern "C" fn expr_eval_call(
    schema_json: *const c_char,
    name: *const c_char,
    arguments_json: *const c_char,
) -> *mut c_char {
    let (Some(schema_json), Some(name), Some(arguments_json)) =
        (input(schema_json), input(name), input(arguments_json))
    else {
        set_error("schema_json, name or arguments_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::eval_interpreter::call_json(&schema_json, &name, &arguments_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Checks a population's WHERE rules against a schema wire — the ruby
/// `Eval::Rules.check`; returns the RuleResult sequence JSON.
#[no_mangle]
pub extern "C" fn expr_eval_rules_check(
    schema_json: *const c_char,
    population_json: *const c_char,
) -> *mut c_char {
    let (Some(schema_json), Some(population_json)) = (input(schema_json), input(population_json))
    else {
        set_error("schema_json or population_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::eval_rules::check_json(&schema_json, &population_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Checks a population at population scale (WHERE rules over the
/// subtype hierarchy, UNIQUE rules, global rules) — the ruby
/// `Eval::Population.check`; returns the findings envelope JSON
/// `{ "findings": [...] }`.
#[no_mangle]
pub extern "C" fn expr_eval_population_check(
    schema_json: *const c_char,
    population_json: *const c_char,
) -> *mut c_char {
    let (Some(schema_json), Some(population_json)) = (input(schema_json), input(population_json))
    else {
        set_error("schema_json or population_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::eval_rules::population_check_json(&schema_json, &population_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Calls one builtin by name over JSON arguments — the ruby builtin
/// table; returns the result value as JSON.
#[no_mangle]
pub extern "C" fn expr_eval_builtin(
    name: *const c_char,
    arguments_json: *const c_char,
) -> *mut c_char {
    let (Some(name), Some(arguments_json)) = (input(name), input(arguments_json)) else {
        set_error("name or arguments_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::eval_builtins::call_builtin_json(&name, &arguments_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Compares two schema wires — the ruby `Express::SchemaCompare`; the
/// delta sequence JSON `{ "deltas": [...] }` is the patch input.
#[no_mangle]
pub extern "C" fn expr_schema_compare(
    base_json: *const c_char,
    revised_json: *const c_char,
) -> *mut c_char {
    let (Some(base_json), Some(revised_json)) = (input(base_json), input(revised_json)) else {
        set_error("base_json or revised_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::schema_compare::compare_json(&base_json, &revised_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Applies a delta sequence to a base schema wire — the ruby
/// `Express::SchemaPatch.apply`. `deltas_json` is the
/// `expr_schema_compare` output envelope (`{ "deltas": [...] }`);
/// returns the revised schema wire.
#[no_mangle]
pub extern "C" fn expr_schema_patch(
    base_json: *const c_char,
    deltas_json: *const c_char,
) -> *mut c_char {
    let (Some(base_json), Some(deltas_json)) = (input(base_json), input(deltas_json)) else {
        set_error("base_json or deltas_json is NULL");
        return std::ptr::null_mut();
    };
    match crate::schema_compare::patch_json(&base_json, &deltas_json) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

// ---------------------------------------------------------------------
// Handle registries (expressir-rs#294, #301)
// ---------------------------------------------------------------------
//
// Handles are non-zero ids carried as opaque pointer values — the
// engine never dereferences them and allocates nothing at the pointer
// address. Live objects sit in process-global registries keyed by that
// id (each behind its own mutex), so a NULL, stale, wrong-kind, or
// already-freed handle is rejected with the last-error slot instead of
// being read, and freeing twice is a no-op. One id counter feeds every
// registry, so an id from one kind can never alias an entry in another.

fn handle_id<T>(handle: *mut T) -> Option<usize> {
    if handle.is_null() {
        None
    } else {
        Some(handle.addr())
    }
}

fn next_handle_id() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn lookup_in<T: Clone>(registry: &Mutex<HashMap<usize, T>>, id: usize) -> Option<T> {
    registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .cloned()
}

fn remove_from<T>(registry: &Mutex<HashMap<usize, T>>, handle: *mut impl Sized) {
    if let Some(id) = handle_id(handle as *mut ()) {
        let removed = registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&id);
        drop(removed);
    }
}

// ---------------------------------------------------------------------
// Incremental session handle (expressir-rs#294)
// ---------------------------------------------------------------------

/// Opaque handle to an incremental session (see [`expr_session_new`]).
pub enum ExprSession {}

type SessionHandle = Arc<Mutex<IncrementalSession>>;

fn session_registry() -> &'static Mutex<HashMap<usize, SessionHandle>> {
    static REGISTRY: OnceLock<Mutex<HashMap<usize, SessionHandle>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lookup_session(handle: *mut ExprSession) -> Option<SessionHandle> {
    lookup_in(session_registry(), handle_id(handle)?)
}

/// Opens an incremental session over `source`; returns its opaque
/// handle, or NULL with the error slot set when the source does not
/// parse. The caller owns the handle and releases it with
/// [`expr_session_free`] (or passes it to [`expr_session_apply_edit`]
/// / [`expr_session_wire`] first).
#[no_mangle]
pub extern "C" fn expr_session_new(source: *const c_char) -> *mut ExprSession {
    let Some(source) = input(source) else {
        set_error("source is NULL");
        return std::ptr::null_mut();
    };
    match IncrementalSession::new(&source) {
        Ok(session) => {
            let id = next_handle_id();
            session_registry()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(id, Arc::new(Mutex::new(session)));
            std::ptr::without_provenance_mut(id)
        }
        Err(err) => {
            set_error(&format!("session: {err:?}"));
            std::ptr::null_mut()
        }
    }
}

/// Applies one byte-range edit — replace the bytes
/// `[start_byte, end_byte)` of the session's source with
/// `replacement` — and re-parses incrementally. Returns a result JSON
/// object: `{"ok":true}` when the edited source parses,
/// `{"ok":false,"error":"..."}` when it does not (the session keeps
/// the edited source and its next edit re-seeds from a full parse).
/// Returns NULL with the error slot set for a NULL or stale handle, a
/// NULL replacement, an out-of-range span, or a span whose ends are
/// not UTF-8 character boundaries.
#[no_mangle]
pub extern "C" fn expr_session_apply_edit(
    handle: *mut ExprSession,
    start_byte: usize,
    end_byte: usize,
    replacement: *const c_char,
) -> *mut c_char {
    let Some(session) = lookup_session(handle) else {
        set_error("session handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let Some(replacement) = input(replacement) else {
        set_error("replacement is NULL");
        return std::ptr::null_mut();
    };
    let mut session = session
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let result = match session.apply_edit_range(start_byte, end_byte, &replacement) {
        Ok(EditOutcome::Applied) => serde_json::json!({ "ok": true }),
        Ok(EditOutcome::ParseFailed(error)) => serde_json::json!({ "ok": false, "error": error }),
        Err(message) => {
            set_error(&message);
            return std::ptr::null_mut();
        }
    };
    match serde_json::to_string(&result) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// Emits the session's current model wire JSON — the same shape
/// [`expr_parse_schema`] returns (`source.exp` path). Returns NULL
/// with the error slot set for a NULL or stale handle, or when the
/// session holds no tree (its last edit failed to parse).
#[no_mangle]
pub extern "C" fn expr_session_wire(handle: *mut ExprSession) -> *mut c_char {
    let Some(session) = lookup_session(handle) else {
        set_error("session handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let session = session
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match session.to_model_json("source.exp") {
        Ok(value) => match serde_json::to_string(&value) {
            Ok(json) => out(json),
            Err(err) => {
                set_error(&format!("serialize: {err}"));
                std::ptr::null_mut()
            }
        },
        Err(ModelJsonError::MissingNode) => {
            set_error("session has no tree (the last edit failed to parse)");
            std::ptr::null_mut()
        }
    }
}

/// Releases a session handle from [`expr_session_new`]. NULL handles
/// and handles that were already freed are ignored, so a double free
/// is a no-op; any later use of the freed handle is rejected with the
/// error slot set.
#[no_mangle]
pub extern "C" fn expr_session_free(handle: *mut ExprSession) {
    remove_from(session_registry(), handle);
}

// ---------------------------------------------------------------------
// Compiled set handles (expressir-rs#301)
// ---------------------------------------------------------------------

/// Opaque handle to a compiled-set reader (see [`expr_set_open`]).
pub enum ExprSet {}

/// A reader over a compiled-set artifact: the immutable set plus the
/// cursor [`expr_set_next`] advances in artifact order.
struct SetState {
    set: CompiledSet,
    next_index: usize,
}

type SetHandle = Arc<Mutex<SetState>>;

fn set_registry() -> &'static Mutex<HashMap<usize, SetHandle>> {
    static REGISTRY: OnceLock<Mutex<HashMap<usize, SetHandle>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lookup_set(handle: *mut ExprSet) -> Option<SetHandle> {
    lookup_in(set_registry(), handle_id(handle)?)
}

/// The artifact header as the FFI JSON object: the producing identity
/// and the set digest, plus the file count.
fn set_header_json(set: &CompiledSet) -> Wire {
    serde_json::json!({
        "magic": String::from_utf8_lossy(&set.header.magic),
        "format_version": set.header.format_version,
        "expressir_version": set.header.expressir_version,
        "grammar_digest": set.header.grammar_digest,
        "set_digest": set.header.set_digest,
        "count": set.files.len(),
    })
}

/// A caller-supplied identity string, or the engine's own when the
/// argument is NULL or empty.
fn identity_or(value: Option<String>, default: impl FnOnce() -> String) -> String {
    match value {
        Some(value) if !value.is_empty() => value,
        _ => default(),
    }
}

fn parse_read_paths(read_paths_json: &str) -> Result<serde_json::Map<String, Wire>, String> {
    match serde_json::from_str::<Wire>(read_paths_json) {
        Ok(Wire::Object(map)) => Ok(map),
        Ok(_) => Err("read_paths_json must be a JSON object".to_string()),
        Err(err) => Err(format!("read_paths json: {err}")),
    }
}

/// One compiled-set file as the FFI JSON object `{"wire_path",
/// "wire"}`: the stored wire parsed back into JSON (errors name the
/// file; a corrupt stored wire fails here, as it fails the ruby
/// `Set#next` hydration).
fn compiled_file_json(file: &CompiledFile) -> Result<String, String> {
    let wire = file
        .wire()
        .map_err(|err| format!("{}: {err}", file.wire_path))?;
    serde_json::to_string(&serde_json::json!({
        "wire_path": file.wire_path,
        "wire": wire,
    }))
    .map_err(|err| format!("serialize: {err}"))
}

#[derive(serde::Deserialize)]
struct CompiledFileInput {
    wire_path: String,
    source_sha: String,
    wire_json: String,
}

/// Writes a compiled-set artifact from JSON entries — the ruby
/// `Core.write_set`. `files_json` is a JSON array of `{"wire_path",
/// "source_sha", "wire_json"}` objects (the compiled-set file shape;
/// `wire_json` is the wire JSON as a string); `out_path` is the
/// artifact path to write (atomically). `expressir_version` and
/// `grammar_digest` NULL or empty select the engine's own
/// [`VERSION`](crate::VERSION) and [`grammar_digest`](crate::grammar_digest).
/// Returns the artifact header JSON (`magic`, `format_version`,
/// `expressir_version`, `grammar_digest`, `set_digest`, `count`).
#[no_mangle]
pub extern "C" fn expr_set_write(
    files_json: *const c_char,
    out_path: *const c_char,
    expressir_version: *const c_char,
    grammar_digest: *const c_char,
) -> *mut c_char {
    let Some(files_json) = input(files_json) else {
        set_error("files_json is NULL");
        return std::ptr::null_mut();
    };
    let Some(out_path) = input(out_path) else {
        set_error("out_path is NULL");
        return std::ptr::null_mut();
    };
    let files: Vec<CompiledFileInput> = match serde_json::from_str(&files_json) {
        Ok(files) => files,
        Err(err) => {
            set_error(&format!("files json: {err}"));
            return std::ptr::null_mut();
        }
    };
    let expressir_version = identity_or(input(expressir_version), || crate::VERSION.to_string());
    let grammar_digest = identity_or(input(grammar_digest), crate::grammar_digest);
    let files: Vec<CompiledFile> = files
        .into_iter()
        .map(|file| CompiledFile {
            wire_path: file.wire_path,
            source_sha: file.source_sha,
            wire_json: file.wire_json,
        })
        .collect();
    let set = CompiledSet::build(files, &expressir_version, &grammar_digest);
    if let Err(err) = set.write_to(&out_path) {
        set_error(&format!("compiled set {out_path}: {err}"));
        return std::ptr::null_mut();
    }
    match serde_json::to_string(&set_header_json(&set)) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// Opens a compiled-set artifact read from disk; returns its opaque
/// handle, or NULL with the error slot set when the file cannot be
/// read, decodes, or carries the wrong magic or format version (the
/// ruby `Core::Set.open`). Release the handle with
/// [`expr_set_free`].
#[no_mangle]
pub extern "C" fn expr_set_open(path: *const c_char) -> *mut ExprSet {
    let Some(path) = input(path) else {
        set_error("path is NULL");
        return std::ptr::null_mut();
    };
    match CompiledSet::read_from(&path) {
        Ok(set) => {
            let id = next_handle_id();
            let state = SetState { set, next_index: 0 };
            set_registry()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(id, Arc::new(Mutex::new(state)));
            std::ptr::without_provenance_mut(id)
        }
        Err(err) => {
            set_error(&format!("compiled set {path}: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// The artifact header JSON of an open set — the same object
/// [`expr_set_write`] returns (the ruby `Set#digest` carries only
/// `set_digest`; see [`expr_set_digest`]).
#[no_mangle]
pub extern "C" fn expr_set_header(handle: *mut ExprSet) -> *mut c_char {
    let Some(state) = lookup_set(handle) else {
        set_error("set handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match serde_json::to_string(&set_header_json(&state.set)) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// The artifact's set digest (SHA-256 hex over its sorted
/// `wire_path\0source_sha` pairs) as plain text — the ruby
/// `Set#digest`. NULL with the error slot set for a NULL or stale
/// handle.
#[no_mangle]
pub extern "C" fn expr_set_digest(handle: *mut ExprSet) -> *mut c_char {
    let Some(state) = lookup_set(handle) else {
        set_error("set handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    out(state.set.header.set_digest.clone())
}

/// The number of compiled files in the set — the ruby `Set#count`, or
/// -1 with the error slot set for a NULL or stale handle.
#[no_mangle]
pub extern "C" fn expr_set_count(handle: *mut ExprSet) -> i64 {
    let Some(state) = lookup_set(handle) else {
        set_error("set handle is NULL or invalid");
        return -1;
    };
    let state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.set.files.len() as i64
}

/// Every wire path in the artifact, in artifact order, as a JSON array
/// of strings — the ruby `Set#wire_paths` (no wire decoding). NULL
/// with the error slot set for a NULL or stale handle.
#[no_mangle]
pub extern "C" fn expr_set_wire_paths(handle: *mut ExprSet) -> *mut c_char {
    let Some(state) = lookup_set(handle) else {
        set_error("set handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths: Vec<serde_json::Value> = state
        .set
        .files
        .iter()
        .map(|file| serde_json::Value::from(file.wire_path.as_str()))
        .collect();
    match serde_json::to_string(&paths) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// The next file in artifact order as `{"wire_path", "wire"}`, or the
/// JSON literal `null` once the cursor has drained — the ruby
/// `Set#next`. NULL with the error slot set for a NULL or stale
/// handle, or when the stored wire does not decode (the cursor still
/// advances past the corrupt file, as in ruby).
#[no_mangle]
pub extern "C" fn expr_set_next(handle: *mut ExprSet) -> *mut c_char {
    let Some(state) = lookup_set(handle) else {
        set_error("set handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let index = state.next_index;
    if index >= state.set.files.len() {
        return out("null".to_string());
    }
    state.next_index += 1;
    match compiled_file_json(&state.set.files[index]) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// One file addressed by wire path as `{"wire_path", "wire"}` — the
/// ruby `Set#hydrate_one` lazy access, which does not move the
/// [`expr_set_next`] cursor. NULL with the error slot set for a NULL
/// or stale handle, an unknown wire path, or a stored wire that does
/// not decode.
#[no_mangle]
pub extern "C" fn expr_set_hydrate_one(
    handle: *mut ExprSet,
    wire_path: *const c_char,
) -> *mut c_char {
    let Some(state) = lookup_set(handle) else {
        set_error("set handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let Some(wire_path) = input(wire_path) else {
        set_error("wire_path is NULL");
        return std::ptr::null_mut();
    };
    let state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(file) = state
        .set
        .files
        .iter()
        .find(|file| file.wire_path == wire_path)
    else {
        set_error(&format!("wire path {wire_path} not in compiled set"));
        return std::ptr::null_mut();
    };
    match compiled_file_json(file) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&err);
            std::ptr::null_mut()
        }
    }
}

/// Whether the artifact still matches the given sources — the ruby
/// `Set#matches_sources`. `read_paths_json` is a JSON object mapping
/// wire path to the physical source path to digest; returns the JSON
/// literal `true` or `false`, or `null` when any wire path is absent
/// from the mapping (or mapped to a non-string) so no verdict is
/// possible. NULL with the error slot set for a NULL or stale handle
/// or malformed `read_paths_json`.
#[no_mangle]
pub extern "C" fn expr_set_matches_sources(
    handle: *mut ExprSet,
    read_paths_json: *const c_char,
) -> *mut c_char {
    let Some(state) = lookup_set(handle) else {
        set_error("set handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let Some(read_paths_json) = input(read_paths_json) else {
        set_error("read_paths_json is NULL");
        return std::ptr::null_mut();
    };
    let read_paths = match parse_read_paths(&read_paths_json) {
        Ok(map) => map,
        Err(message) => {
            set_error(&message);
            return std::ptr::null_mut();
        }
    };
    let state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let verdict = state.set.matches_sources(&|wire_path| {
        read_paths
            .get(wire_path)
            .and_then(Wire::as_str)
            .map(str::to_string)
    });
    let result = match verdict {
        Some(true) => Wire::Bool(true),
        Some(false) => Wire::Bool(false),
        None => Wire::Null,
    };
    out(result.to_string())
}

/// Releases a compiled-set handle from [`expr_set_open`]. NULL handles
/// and handles that were already freed are ignored; any later use of
/// the freed handle is rejected with the error slot set.
#[no_mangle]
pub extern "C" fn expr_set_free(handle: *mut ExprSet) {
    remove_from(set_registry(), handle);
}

// ---------------------------------------------------------------------
// Batch compile handles (expressir-rs#301)
// ---------------------------------------------------------------------

/// Opaque handle to a running batch compile (see [`expr_batch_start`]).
pub enum ExprBatch {}

/// A live batch compile: the workers' outcome channel plus the
/// successful wires retained for [`expr_batch_write_set`].
struct BatchState {
    rx: Receiver<BatchOutcome>,
    /// Successful wires in completion order (sorted to job order at
    /// write time).
    wires: Vec<(String, Wire)>,
    /// The jobs' wire paths in input order — the artifact layout must
    /// be deterministic regardless of completion order.
    order: Vec<String>,
}

type BatchHandle = Arc<Mutex<BatchState>>;

fn batch_registry() -> &'static Mutex<HashMap<usize, BatchHandle>> {
    static REGISTRY: OnceLock<Mutex<HashMap<usize, BatchHandle>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lookup_batch(handle: *mut ExprBatch) -> Option<BatchHandle> {
    lookup_in(batch_registry(), handle_id(handle)?)
}

/// Starts a batch compile — the ruby `Core::BatchStream.start`.
/// `jobs_json` is a JSON array of `[read_path, wire_path]` pairs
/// (the ruby jobs array); `workers` 0 selects the available
/// parallelism. Returns the opaque handle, or NULL with the error slot
/// set on NULL jobs or malformed JSON. Outcomes are pulled in
/// completion order with [`expr_batch_next`]; release the handle with
/// [`expr_batch_free`].
#[no_mangle]
pub extern "C" fn expr_batch_start(jobs_json: *const c_char, workers: usize) -> *mut ExprBatch {
    let Some(jobs_json) = input(jobs_json) else {
        set_error("jobs_json is NULL");
        return std::ptr::null_mut();
    };
    let jobs: Vec<(String, String)> = match serde_json::from_str(&jobs_json) {
        Ok(jobs) => jobs,
        Err(err) => {
            set_error(&format!("jobs json: {err}"));
            return std::ptr::null_mut();
        }
    };
    let order = jobs
        .iter()
        .map(|(_, wire_path)| wire_path.clone())
        .collect();
    let state = BatchState {
        rx: batch::parse_batch(jobs, workers),
        wires: Vec::new(),
        order,
    };
    let id = next_handle_id();
    batch_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(id, Arc::new(Mutex::new(state)));
    std::ptr::without_provenance_mut(id)
}

/// The next batch outcome as JSON — the ruby `BatchStream#next`: a
/// success is `{"wire_path", "ok": true, "wire"}` (the wire is also
/// retained in the handle for [`expr_batch_write_set`]) and a failure
/// is `{"wire_path", "ok": false, "error"}`; the JSON literal `null`
/// once the queue has drained. NULL with the error slot set for a
/// NULL or stale handle.
#[no_mangle]
pub extern "C" fn expr_batch_next(handle: *mut ExprBatch) -> *mut c_char {
    let Some(state) = lookup_batch(handle) else {
        set_error("batch handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Ok(outcome) = state.rx.recv() else {
        return out("null".to_string());
    };
    let BatchOutcome { path, result } = outcome;
    let value = match result {
        Ok(wire) => {
            state.wires.push((path.clone(), wire.clone()));
            serde_json::json!({ "wire_path": path, "ok": true, "wire": wire })
        }
        Err(message) => serde_json::json!({ "wire_path": path, "ok": false, "error": message }),
    };
    match serde_json::to_string(&value) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// Writes a compiled-set artifact from this batch's retained successful
/// wires — the ruby `BatchStream#write_set`. Files are laid out in job
/// order regardless of completion order. `read_paths_json` is a JSON
/// object mapping each retained wire path to its physical source path
/// (digested for `source_sha`); a retained wire path absent from the
/// mapping is an error, as in ruby. `expressir_version` and
/// `grammar_digest` NULL or empty select the engine's own values.
/// Returns the artifact header JSON, like [`expr_set_write`].
#[no_mangle]
pub extern "C" fn expr_batch_write_set(
    handle: *mut ExprBatch,
    out_path: *const c_char,
    read_paths_json: *const c_char,
    expressir_version: *const c_char,
    grammar_digest: *const c_char,
) -> *mut c_char {
    let Some(state) = lookup_batch(handle) else {
        set_error("batch handle is NULL or invalid");
        return std::ptr::null_mut();
    };
    let Some(out_path) = input(out_path) else {
        set_error("out_path is NULL");
        return std::ptr::null_mut();
    };
    let Some(read_paths_json) = input(read_paths_json) else {
        set_error("read_paths_json is NULL");
        return std::ptr::null_mut();
    };
    let read_paths = match parse_read_paths(&read_paths_json) {
        Ok(map) => map,
        Err(message) => {
            set_error(&message);
            return std::ptr::null_mut();
        }
    };
    let expressir_version = identity_or(input(expressir_version), || crate::VERSION.to_string());
    let grammar_digest = identity_or(input(grammar_digest), crate::grammar_digest);
    let (mut wires, order) = {
        let state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (state.wires.clone(), state.order.clone())
    };
    let position: HashMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(index, path)| (path.as_str(), index))
        .collect();
    wires.sort_by_key(|(wire_path, _)| {
        position
            .get(wire_path.as_str())
            .copied()
            .unwrap_or(usize::MAX)
    });
    let mut files = Vec::with_capacity(wires.len());
    for (wire_path, wire) in wires {
        let Some(read_path) = read_paths.get(&wire_path).and_then(Wire::as_str) else {
            set_error(&format!("wire path {wire_path} is not in read_paths"));
            return std::ptr::null_mut();
        };
        let wire_json = match serde_json::to_string(&wire) {
            Ok(text) => text,
            Err(err) => {
                set_error(&format!("wire encode {wire_path}: {err}"));
                return std::ptr::null_mut();
            }
        };
        files.push(CompiledFile {
            wire_path,
            source_sha: compiled_set::file_sha256(read_path),
            wire_json,
        });
    }
    let set = CompiledSet::build(files, &expressir_version, &grammar_digest);
    if let Err(err) = set.write_to(&out_path) {
        set_error(&format!("compiled set {out_path}: {err}"));
        return std::ptr::null_mut();
    }
    match serde_json::to_string(&set_header_json(&set)) {
        Ok(json) => out(json),
        Err(err) => {
            set_error(&format!("serialize: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// Releases a batch handle from [`expr_batch_start`]. Dropping the
/// handle drops the outcome receiver, which stops workers from
/// compiling further jobs; NULL handles and repeated frees are no-ops,
/// and any later use of the freed handle is rejected with the error
/// slot set.
#[no_mangle]
pub extern "C" fn expr_batch_free(handle: *mut ExprBatch) {
    remove_from(batch_registry(), handle);
}
