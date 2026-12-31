//! The stable C ABI (expressir#620): a JSON-in/JSON-out surface over
//! the core operations — schema parse, remark attach, format, check,
//! and the Part 21 population — for FFI tiers that do not link the
//! crate as a Rust dependency (parsanol-rs's `ffi/c.rs` pattern:
//! thread-local error slot, `expr_string_free` for every returned
//! string). The expansion entries (expressir-rs#294) add the remark
//! scanner, the P28 readers, the interop writers, the evaluator,
//! schema compare/patch, and the stateful incremental session handle.
//!
//! Error contract: every function returning a string returns NULL on
//! failure and `expr_last_error()` then holds the message until the
//! next call on the same thread. The session handle functions
//! ([`expr_session_new`] and friends) return NULL from
//! `expr_session_new`; a NULL, stale, or already-freed handle is
//! rejected with the error slot set.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::model_json::ModelJsonError;
use crate::IncrementalSession;

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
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
// Incremental session handle (expressir-rs#294)
// ---------------------------------------------------------------------

/// Opaque handle to an incremental session (see [`expr_session_new`]).
///
/// Handles are non-zero ids carried as opaque pointer values — the
/// engine never dereferences them and allocates nothing at the
/// pointer address. The live sessions sit in a process-global
/// registry keyed by that id (each behind its own mutex), so a NULL,
/// stale, or already-freed handle is rejected with the last-error slot
/// instead of being read, and freeing twice is a no-op.
pub enum ExprSession {}

type SessionHandle = Arc<Mutex<IncrementalSession>>;

fn session_registry() -> &'static Mutex<HashMap<usize, SessionHandle>> {
    static REGISTRY: OnceLock<Mutex<HashMap<usize, SessionHandle>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_session_id() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn lookup_session(handle: *mut ExprSession) -> Option<SessionHandle> {
    if handle.is_null() {
        return None;
    }
    let id = handle.addr();
    session_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .cloned()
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
            let id = next_session_id();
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
    let current = session.source();
    if start_byte > end_byte || end_byte > current.len() {
        set_error(&format!(
            "edit range [{start_byte}, {end_byte}) is out of bounds for source length {}",
            current.len()
        ));
        return std::ptr::null_mut();
    }
    if !current.is_char_boundary(start_byte) || !current.is_char_boundary(end_byte) {
        set_error(&format!(
            "edit range [{start_byte}, {end_byte}) is not on UTF-8 character boundaries"
        ));
        return std::ptr::null_mut();
    }
    let old_length = end_byte - start_byte;
    let mut new_source = String::with_capacity(current.len() - old_length + replacement.len());
    new_source.push_str(&current[..start_byte]);
    new_source.push_str(&replacement);
    new_source.push_str(&current[end_byte..]);
    let outcome = session.apply_edit(start_byte, old_length, replacement.len(), &new_source);
    let result = match outcome {
        Ok(()) => serde_json::json!({ "ok": true }),
        Err(err) => serde_json::json!({ "ok": false, "error": format!("{err:?}") }),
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
    if handle.is_null() {
        return;
    }
    let id = handle.addr();
    let removed = session_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&id);
    drop(removed);
}
