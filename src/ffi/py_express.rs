//! The Python ABI (expressir-py): a typed PyO3 module over the SAME
//! `expr_*` entry points the C ABI exposes ([`super::c_express`]) — one
//! engine and one error contract for the ctypes, wasm and native tiers.
//!
//! The shims do only what the ctypes wrapper did by hand, and safely:
//! C-string conversion, NULL -> [`PyRuntimeError`] through
//! `expr_last_error`, every returned string released with
//! `expr_string_free` (the truncated-pointer class of bug cannot
//! happen: the pointer is read and freed in one place), and the GIL
//! released around each engine call. JSON in, JSON out, exactly as the
//! C ABI; the Python package keeps parsing it into dicts.

// PyO3's `#[pyfunction]` expansion wraps each return in a conversion
// clippy flags on the signature span; nothing here converts.
#![allow(clippy::useless_conversion)]

use std::ffi::{c_char, c_int, CStr, CString};

use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;

use super::c_express as abi;

/// A string returned by an `expr_*` call, released on drop.
struct Out(*mut c_char);

impl Out {
    /// Copies the string out and releases it; NULL is the ABI's failure
    /// signal, carried as the thread's last error.
    fn take(self) -> PyResult<String> {
        if self.0.is_null() {
            return Err(PyRuntimeError::new_err(last_error()));
        }
        // SAFETY: the pointer is NULL or a live C string from the ABI,
        // read before the release below.
        let text = unsafe { CStr::from_ptr(self.0) }
            .to_string_lossy()
            .into_owned();
        Ok(text)
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer was produced by an `expr_*` call on
            // this thread and is released exactly once (drop).
            unsafe { abi::expr_string_free(self.0) };
        }
    }
}

fn last_error() -> String {
    // SAFETY: `expr_last_error` returns a thread-local C string that is
    // stable until the next ABI call (read here immediately).
    unsafe { CStr::from_ptr(abi::expr_last_error()) }
        .to_string_lossy()
        .into_owned()
}

fn cstr(text: &str) -> PyResult<CString> {
    CString::new(text)
        .map_err(|err| PyValueError::new_err(format!("argument has an embedded NUL byte: {err}")))
}

fn flag(value: bool) -> c_int {
    c_int::from(value)
}

/// The engine version.
#[pyfunction]
fn version() -> &'static str {
    // SAFETY: `expr_version` returns static memory.
    unsafe { CStr::from_ptr(abi::expr_version()) }
        .to_str()
        .unwrap_or("")
}

/// Parses an EXPRESS schema into the model-hash wire JSON.
#[pyfunction]
fn parse_schema(py: Python<'_>, source: &str) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_parse_schema(source.as_ptr())).take())
}

/// Parses an EXPRESS schema into the compact declaration inventory
/// JSON (expressir-rs#301): an array of `{"name", "entities":
/// [{"name", "attributes": [names]}]}` rows — the shape the wasm
/// `parse_schema` export returns.
#[pyfunction]
fn schema_inventory(py: Python<'_>, source: &str) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_schema_inventory(source.as_ptr())).take())
}

/// Attaches tagged + untagged remarks to a wire; returns the attached
/// wire JSON.
#[pyfunction]
fn attach_remarks(
    py: Python<'_>,
    wire_json: &str,
    source: &str,
    annotations: bool,
) -> PyResult<String> {
    let (wire_json, source) = (cstr(wire_json)?, cstr(source)?);
    py.detach(|| {
        Out(abi::expr_attach_remarks(
            wire_json.as_ptr(),
            source.as_ptr(),
            flag(annotations),
        ))
        .take()
    })
}

/// Formats a wire to EXPRESS text; `no_remarks` strips remarks.
#[pyfunction]
fn format(py: Python<'_>, wire_json: &str, no_remarks: bool) -> PyResult<String> {
    let wire_json = cstr(wire_json)?;
    py.detach(|| Out(abi::expr_format(wire_json.as_ptr(), flag(no_remarks))).take())
}

/// Formats a wire with the formatter's full flag pair
/// (expressir-rs#301): `no_remarks` strips remarks,
/// `keep_untagged_remarks` keeps the source's untagged remarks in the
/// plain (`no_remarks`) form — the ruby
/// `Core.format_model_hash(wire, no_remarks, keep_untagged_remarks)`.
#[pyfunction]
fn format_options(
    py: Python<'_>,
    wire_json: &str,
    no_remarks: bool,
    keep_untagged_remarks: bool,
) -> PyResult<String> {
    let wire_json = cstr(wire_json)?;
    py.detach(|| {
        Out(abi::expr_format_options(
            wire_json.as_ptr(),
            flag(no_remarks),
            flag(keep_untagged_remarks),
        ))
        .take()
    })
}

/// Runs the checker over a wire; returns the findings JSON array.
#[pyfunction(signature = (wire_json, dialect = None))]
fn check(py: Python<'_>, wire_json: &str, dialect: Option<&str>) -> PyResult<String> {
    let wire_json = cstr(wire_json)?;
    let dialect = dialect.map(cstr).transpose()?;
    py.detach(|| {
        let ptr = dialect.as_ref().map_or(std::ptr::null(), |d| d.as_ptr());
        Out(abi::expr_check(wire_json.as_ptr(), ptr)).take()
    })
}

/// Resolves the references of a wire (base_path filled); returns the
/// resolved wire JSON.
#[pyfunction]
fn resolve(py: Python<'_>, wire_json: &str) -> PyResult<String> {
    let wire_json = cstr(wire_json)?;
    py.detach(|| Out(abi::expr_resolve(wire_json.as_ptr())).take())
}

/// Renders the checker findings as a SARIF 2.1.0 document (the ruby
/// `Express::CheckSarif`): `findings_json` None runs the core checker
/// over `wire_json` (`dialect` optional); `options_json` carries
/// `tool_version`, `cwd`, `sources`, `pretty` and `node_regions`.
#[pyfunction(signature = (wire_json, findings_json = None, options_json = None, dialect = None))]
fn check_sarif(
    py: Python<'_>,
    wire_json: &str,
    findings_json: Option<&str>,
    options_json: Option<&str>,
    dialect: Option<&str>,
) -> PyResult<String> {
    let wire_json = cstr(wire_json)?;
    let findings_json = findings_json.map(cstr).transpose()?;
    let options_json = options_json.map(cstr).transpose()?;
    let dialect = dialect.map(cstr).transpose()?;
    py.detach(|| {
        let findings = findings_json
            .as_ref()
            .map_or(std::ptr::null(), |s| s.as_ptr());
        let options = options_json
            .as_ref()
            .map_or(std::ptr::null(), |s| s.as_ptr());
        let dialect = dialect.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
        Out(abi::expr_check_sarif(
            wire_json.as_ptr(),
            findings,
            options,
            dialect,
        ))
        .take()
    })
}

/// Canonical JSON of any JSON value (the ruby `Receipt.generate`).
#[pyfunction]
fn receipt_canonical(py: Python<'_>, value_json: &str) -> PyResult<String> {
    let value_json = cstr(value_json)?;
    py.detach(|| Out(abi::expr_receipt_canonical(value_json.as_ptr())).take())
}

/// SHA-256 hex of the canonical JSON (the ruby `ValidationReceipt.digest_for`).
#[pyfunction]
fn receipt_digest(py: Python<'_>, value_json: &str) -> PyResult<String> {
    let value_json = cstr(value_json)?;
    py.detach(|| Out(abi::expr_receipt_digest(value_json.as_ptr())).take())
}

/// Builds a clause-cited validation receipt over `input_json`
/// (`{files, dialect?, tool_version?, grammar_digest?, generated_at?}`);
/// returns the canonical receipt JSON with `receipt_digest`.
#[pyfunction]
fn receipt_build(py: Python<'_>, input_json: &str) -> PyResult<String> {
    let input_json = cstr(input_json)?;
    py.detach(|| Out(abi::expr_receipt_build(input_json.as_ptr())).take())
}

/// The exact canonical bytes an Ed25519 signature covers (the
/// canonical receipt without `signature`).
#[pyfunction]
fn receipt_signature_bytes(py: Python<'_>, receipt_json: &str) -> PyResult<String> {
    let receipt_json = cstr(receipt_json)?;
    py.detach(|| Out(abi::expr_receipt_signature_bytes(receipt_json.as_ptr())).take())
}

/// Attaches a signature `{alg, value}` to a receipt; returns the signed
/// receipt as canonical JSON.
#[pyfunction]
fn receipt_attach_signature(
    py: Python<'_>,
    receipt_json: &str,
    alg: &str,
    value: &str,
) -> PyResult<String> {
    let (receipt_json, alg, value) = (cstr(receipt_json)?, cstr(alg)?, cstr(value)?);
    py.detach(|| {
        Out(abi::expr_receipt_attach_signature(
            receipt_json.as_ptr(),
            alg.as_ptr(),
            value.as_ptr(),
        ))
        .take()
    })
}

/// Verifies a receipt (`{verified, checks, errors}` as canonical JSON);
/// `options_json` carries `files`, `verify_signature`, `signature_valid`
/// and `cwd`. Ed25519 verification is the host's step over
/// `receipt_signature_bytes`.
#[pyfunction(signature = (receipt_json, options_json = None))]
fn receipt_verify(
    py: Python<'_>,
    receipt_json: &str,
    options_json: Option<&str>,
) -> PyResult<String> {
    let receipt_json = cstr(receipt_json)?;
    let options_json = options_json.map(cstr).transpose()?;
    py.detach(|| {
        let options = options_json
            .as_ref()
            .map_or(std::ptr::null(), |s| s.as_ptr());
        Out(abi::expr_receipt_verify(receipt_json.as_ptr(), options)).take()
    })
}

/// Parses an ISO 10303-21 population into its structural inventory.
#[pyfunction]
fn parse_population(py: Python<'_>, source: &str) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_parse_population(source.as_ptr())).take())
}

/// Validates a population's records against an entity inventory (a
/// JSON array of entity names).
#[pyfunction]
fn validate_population(py: Python<'_>, entities_json: &str, source: &str) -> PyResult<String> {
    let (entities_json, source) = (cstr(entities_json)?, cstr(source)?);
    py.detach(|| {
        Out(abi::expr_validate_population(
            entities_json.as_ptr(),
            source.as_ptr(),
        ))
        .take()
    })
}

/// The concatenated artifact over a resolved repository wire.
#[pyfunction]
fn concat_schema(py: Python<'_>, repository_wire: &str, root_id: &str) -> PyResult<String> {
    let (repository_wire, root_id) = (cstr(repository_wire)?, cstr(root_id)?);
    py.detach(|| {
        Out(abi::expr_concat_schema(
            repository_wire.as_ptr(),
            root_id.as_ptr(),
        ))
        .take()
    })
}

/// The SHTOLO longform over a resolved repository wire.
#[pyfunction]
fn flatten_schema(
    py: Python<'_>,
    repository_wire: &str,
    root_id: &str,
    longform_name: &str,
) -> PyResult<String> {
    let (repository_wire, root_id, longform_name) =
        (cstr(repository_wire)?, cstr(root_id)?, cstr(longform_name)?);
    py.detach(|| {
        Out(abi::expr_flatten_schema(
            repository_wire.as_ptr(),
            root_id.as_ptr(),
            longform_name.as_ptr(),
        ))
        .take()
    })
}

/// The Part 21 recovery envelope over raw exchange-structure text.
#[pyfunction]
fn parse_population_recovering(py: Python<'_>, source: &str) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_parse_population_recovering(source.as_ptr())).take())
}

/// The eengine-style per-instance cross-reference report.
#[pyfunction]
fn xref(py: Python<'_>, schema_source: &str, population_source: &str) -> PyResult<String> {
    let (schema_source, population_source) = (cstr(schema_source)?, cstr(population_source)?);
    py.detach(|| {
        Out(abi::expr_xref(
            schema_source.as_ptr(),
            population_source.as_ptr(),
        ))
        .take()
    })
}

/// The ASCII scan of a source; returns the violation rows JSON.
#[pyfunction]
fn scan_ascii(py: Python<'_>, source: &str, check_remarks: bool) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_scan_ascii(source.as_ptr(), flag(check_remarks))).take())
}

/// The LSP navigation inventory (declarations + references) of a
/// source; returns the rows JSON.
#[pyfunction]
fn lsp_inventory(py: Python<'_>, source: &str) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_lsp_inventory(source.as_ptr())).take())
}

/// Parses an ISO-10303-21 exchange structure and re-emits it (#642).
#[pyfunction]
fn round_trip_population(py: Python<'_>, source: &str) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_round_trip_population(source.as_ptr())).take())
}

/// Serializes an exchange structure to the tagged-value JSON wire (#642).
#[pyfunction]
fn population_wire_json(py: Python<'_>, source: &str) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_population_json(source.as_ptr())).take())
}

/// Diffs two ISO-10303-21 exchange structures (#642).
#[pyfunction]
fn diff_population(py: Python<'_>, base: &str, revised: &str) -> PyResult<String> {
    let (base, revised) = (cstr(base)?, cstr(revised)?);
    py.detach(|| Out(abi::expr_diff_population(base.as_ptr(), revised.as_ptr())).take())
}

/// Types a population's instances against a schema wire (#642).
#[pyfunction]
fn type_population(
    py: Python<'_>,
    schema_wire: &str,
    schema_index: i32,
    source: &str,
) -> PyResult<String> {
    let (schema_wire, source) = (cstr(schema_wire)?, cstr(source)?);
    py.detach(|| {
        Out(abi::expr_type_population(
            schema_wire.as_ptr(),
            schema_index,
            source.as_ptr(),
        ))
        .take()
    })
}

/// Validates a population against a schema wire (clause 12 semantics, #642).
#[pyfunction]
fn validate_population_semantic(
    py: Python<'_>,
    schema_wire: &str,
    schema_index: i32,
    source: &str,
) -> PyResult<String> {
    let (schema_wire, source) = (cstr(schema_wire)?, cstr(source)?);
    py.detach(|| {
        Out(abi::expr_validate_population_semantic(
            schema_wire.as_ptr(),
            schema_index,
            source.as_ptr(),
        ))
        .take()
    })
}

/// The documentation-coverage report (#644).
#[pyfunction]
fn coverage(py: Python<'_>, wire_json: &str, skip_types_json: &str) -> PyResult<String> {
    let (wire_json, skip_types_json) = (cstr(wire_json)?, cstr(skip_types_json)?);
    py.detach(|| {
        Out(abi::expr_coverage(
            wire_json.as_ptr(),
            skip_types_json.as_ptr(),
        ))
        .take()
    })
}

/// The clause 9 uos document writer (#640).
#[pyfunction]
fn uos_xml(
    py: Python<'_>,
    population_json: &str,
    schema_json: &str,
    options_json: &str,
) -> PyResult<String> {
    let (population_json, schema_json, options_json) = (
        cstr(population_json)?,
        cstr(schema_json)?,
        cstr(options_json)?,
    );
    py.detach(|| {
        Out(abi::expr_uos_xml(
            population_json.as_ptr(),
            schema_json.as_ptr(),
            options_json.as_ptr(),
        ))
        .take()
    })
}

/// The EXPRESS-to-XML-Schema writer (#641).
#[pyfunction]
fn xsd_xml(py: Python<'_>, schema_json: &str) -> PyResult<String> {
    let schema_json = cstr(schema_json)?;
    py.detach(|| Out(abi::expr_xsd_xml(schema_json.as_ptr())).take())
}

/// The LSP document-symbol rows (#646).
#[pyfunction]
fn lsp_symbols(py: Python<'_>, source: &str) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_lsp_symbols(source.as_ptr())).take())
}

/// The LSP rename edit rows (#646).
#[pyfunction]
fn lsp_rename_edits(py: Python<'_>, source: &str, path: &str) -> PyResult<String> {
    let (source, path) = (cstr(source)?, cstr(path)?);
    py.detach(|| Out(abi::expr_lsp_rename_edits(source.as_ptr(), path.as_ptr())).take())
}

/// Scans a source for remarks; returns the remark-unit rows JSON.
#[pyfunction]
fn scan_remarks(py: Python<'_>, source: &str, annotations: bool) -> PyResult<String> {
    let source = cstr(source)?;
    py.detach(|| Out(abi::expr_scan_remarks(source.as_ptr(), flag(annotations))).take())
}

/// Parses a clause 9 uos document against a schema wire; returns the
/// population gate encoding as JSON.
#[pyfunction]
fn uos_parse(py: Python<'_>, xml: &str, schema_json: &str) -> PyResult<String> {
    let (xml, schema_json) = (cstr(xml)?, cstr(schema_json)?);
    py.detach(|| Out(abi::expr_uos_parse(xml.as_ptr(), schema_json.as_ptr())).take())
}

/// Parses an iso_10303_28 envelope; returns the express elements and
/// per-uos populations as JSON.
#[pyfunction]
fn document_parse(py: Python<'_>, xml: &str) -> PyResult<String> {
    let xml = cstr(xml)?;
    py.detach(|| Out(abi::expr_document_parse(xml.as_ptr())).take())
}

/// Renders a schema wire as a JSON Schema 2020-12 document.
#[pyfunction]
fn json_schema(py: Python<'_>, schema_json: &str) -> PyResult<String> {
    let schema_json = cstr(schema_json)?;
    py.detach(|| Out(abi::expr_json_schema(schema_json.as_ptr())).take())
}

/// Renders a schema wire as OWL 2 Turtle; `base_iri` None selects the
/// default IRI.
#[pyfunction(signature = (schema_json, base_iri = None))]
fn owl(py: Python<'_>, schema_json: &str, base_iri: Option<&str>) -> PyResult<String> {
    let schema_json = cstr(schema_json)?;
    let base_iri = base_iri.map(cstr).transpose()?;
    py.detach(|| {
        let base_iri = base_iri
            .as_ref()
            .map_or(std::ptr::null(), |iri| iri.as_ptr());
        Out(abi::expr_owl(schema_json.as_ptr(), base_iri)).take()
    })
}

/// Renders a schema wire as a SHACL 1.0 shapes graph; `format` None or
/// empty selects the Turtle shapes graph (the ruby `Interop::Shacl`
/// default), `"jsonld"` the shapes graph as JSON-LD and `"context"`
/// the JSON-LD `@context` document. `base_iri` None selects the
/// default IRI; `pretty` selects pretty-printed JSON.
#[pyfunction(signature = (schema_json, base_iri = None, format = None, pretty = true))]
fn shacl(
    py: Python<'_>,
    schema_json: &str,
    base_iri: Option<&str>,
    format: Option<&str>,
    pretty: bool,
) -> PyResult<String> {
    let schema_json = cstr(schema_json)?;
    let base_iri = base_iri.map(cstr).transpose()?;
    let format = format.map(cstr).transpose()?;
    py.detach(|| {
        let base_iri = base_iri
            .as_ref()
            .map_or(std::ptr::null(), |iri| iri.as_ptr());
        let format = format
            .as_ref()
            .map_or(std::ptr::null(), |format| format.as_ptr());
        Out(abi::expr_shacl(
            schema_json.as_ptr(),
            base_iri,
            format,
            flag(pretty),
        ))
        .take()
    })
}

/// Renders a schema wire as the JSON-LD `@context` document; `base_iri`
/// None selects the default IRI and `pretty` selects pretty-printed
/// JSON.
#[pyfunction(signature = (schema_json, base_iri = None, pretty = true))]
fn jsonld(
    py: Python<'_>,
    schema_json: &str,
    base_iri: Option<&str>,
    pretty: bool,
) -> PyResult<String> {
    let schema_json = cstr(schema_json)?;
    let base_iri = base_iri.map(cstr).transpose()?;
    py.detach(|| {
        let base_iri = base_iri
            .as_ref()
            .map_or(std::ptr::null(), |iri| iri.as_ptr());
        Out(abi::expr_jsonld(
            schema_json.as_ptr(),
            base_iri,
            flag(pretty),
        ))
        .take()
    })
}

/// Renders a schema wire as an EXPRESS-G Annex D entity-level DIM 0.2
/// document; `schema` None or empty selects the first schema of an
/// ExpFile wire (or the lone schema node); `options` is a JSON object
/// or string carrying `title` / `description` (string, false to omit,
/// or null for the default).
#[pyfunction(signature = (wire_json, schema = None, options = None))]
fn expressg_entity(
    py: Python<'_>,
    wire_json: &str,
    schema: Option<&str>,
    options: Option<&str>,
) -> PyResult<String> {
    let wire_json = cstr(wire_json)?;
    let schema = schema.map(cstr).transpose()?;
    let options = options.map(cstr).transpose()?;
    py.detach(|| {
        Out(abi::expr_expressg_entity(
            wire_json.as_ptr(),
            schema
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
            options
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
        ))
        .take()
    })
}

/// Renders a schema wire as an EXPRESS-G Annex D schema-level DIM 0.2
/// document over the CLI entry set; `schema` None or empty selects
/// every schema of the wire; `options` may carry `title`, `description`
/// and `graph_id`.
#[pyfunction(signature = (wire_json, schema = None, options = None))]
fn expressg_schema(
    py: Python<'_>,
    wire_json: &str,
    schema: Option<&str>,
    options: Option<&str>,
) -> PyResult<String> {
    let wire_json = cstr(wire_json)?;
    let schema = schema.map(cstr).transpose()?;
    let options = options.map(cstr).transpose()?;
    py.detach(|| {
        Out(abi::expr_expressg_schema(
            wire_json.as_ptr(),
            schema
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
            options
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
        ))
        .take()
    })
}

/// Renders a schema wire as the EXPRESS-G page DIM 0.2 documents (a
/// JSON array); `schema` None or empty selects the first schema of the
/// wire; `options` may carry `max_nodes`, `include_schema_level` and
/// `plan` (`"auto"` / `"remarks"`).
#[pyfunction(signature = (wire_json, schema = None, options = None))]
fn expressg_pages(
    py: Python<'_>,
    wire_json: &str,
    schema: Option<&str>,
    options: Option<&str>,
) -> PyResult<String> {
    let wire_json = cstr(wire_json)?;
    let schema = schema.map(cstr).transpose()?;
    let options = options.map(cstr).transpose()?;
    py.detach(|| {
        Out(abi::expr_expressg_pages(
            wire_json.as_ptr(),
            schema
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
            options
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
        ))
        .take()
    })
}

/// Renders a DIM 0.2 document (JSON text) to SVG through an external
/// etassia executable; `options` may carry `env`. On failure raises
/// `RuntimeError` with the message; `expressg_render_error_kind` then
/// reports the typed kind (`invalid_document`, `unavailable`,
/// `unsupported`, `render`).
#[pyfunction(signature = (document_json, options = None))]
fn expressg_render(py: Python<'_>, document_json: &str, options: Option<&str>) -> PyResult<String> {
    let document_json = cstr(document_json)?;
    let options = options.map(cstr).transpose()?;
    py.detach(|| {
        Out(abi::expr_expressg_render(
            document_json.as_ptr(),
            options
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
        ))
        .take()
    })
}

/// The typed kind of the last `expressg_render` failure on this thread.
#[pyfunction]
fn expressg_render_error_kind() -> String {
    // SAFETY: `expr_expressg_render_error_kind` returns static memory.
    unsafe { CStr::from_ptr(abi::expr_expressg_render_error_kind()) }
        .to_string_lossy()
        .into_owned()
}

/// Renders the interface dependency GraphViz DOT text over a
/// repository wire; `options_json` None selects the ruby defaults.
#[pyfunction(signature = (repository_json, root_schema, options_json = None))]
fn interface_dot(
    py: Python<'_>,
    repository_json: &str,
    root_schema: i32,
    options_json: Option<&str>,
) -> PyResult<String> {
    let repository_json = cstr(repository_json)?;
    let options_json = options_json.map(cstr).transpose()?;
    py.detach(|| {
        let options_json = options_json
            .as_ref()
            .map_or(std::ptr::null(), |options| options.as_ptr());
        Out(abi::expr_interface_dot(
            repository_json.as_ptr(),
            root_schema,
            options_json,
        ))
        .take()
    })
}

/// Evaluates one expression wire against a JSON variable map.
#[pyfunction]
fn eval_expression(
    py: Python<'_>,
    expression_json: &str,
    variables_json: &str,
) -> PyResult<String> {
    let (expression_json, variables_json) = (cstr(expression_json)?, cstr(variables_json)?);
    py.detach(|| {
        Out(abi::expr_eval_expression(
            expression_json.as_ptr(),
            variables_json.as_ptr(),
        ))
        .take()
    })
}

/// Calls a schema function (or the builtin table) by name.
#[pyfunction]
fn eval_call(
    py: Python<'_>,
    schema_json: &str,
    name: &str,
    arguments_json: &str,
) -> PyResult<String> {
    let (schema_json, name, arguments_json) =
        (cstr(schema_json)?, cstr(name)?, cstr(arguments_json)?);
    py.detach(|| {
        Out(abi::expr_eval_call(
            schema_json.as_ptr(),
            name.as_ptr(),
            arguments_json.as_ptr(),
        ))
        .take()
    })
}

/// Checks a population's WHERE rules against a schema wire.
#[pyfunction]
fn eval_rules_check(py: Python<'_>, schema_json: &str, population_json: &str) -> PyResult<String> {
    let (schema_json, population_json) = (cstr(schema_json)?, cstr(population_json)?);
    py.detach(|| {
        Out(abi::expr_eval_rules_check(
            schema_json.as_ptr(),
            population_json.as_ptr(),
        ))
        .take()
    })
}

/// Checks a population at population scale (WHERE + UNIQUE + global).
#[pyfunction]
fn eval_population_check(
    py: Python<'_>,
    schema_json: &str,
    population_json: &str,
) -> PyResult<String> {
    let (schema_json, population_json) = (cstr(schema_json)?, cstr(population_json)?);
    py.detach(|| {
        Out(abi::expr_eval_population_check(
            schema_json.as_ptr(),
            population_json.as_ptr(),
        ))
        .take()
    })
}

/// Calls one builtin by name over JSON arguments.
#[pyfunction]
fn eval_builtin(py: Python<'_>, name: &str, arguments_json: &str) -> PyResult<String> {
    let (name, arguments_json) = (cstr(name)?, cstr(arguments_json)?);
    py.detach(|| {
        Out(abi::expr_eval_builtin(
            name.as_ptr(),
            arguments_json.as_ptr(),
        ))
        .take()
    })
}

/// Compares two schema wires; returns the delta sequence JSON.
#[pyfunction]
fn schema_compare(py: Python<'_>, base_json: &str, revised_json: &str) -> PyResult<String> {
    let (base_json, revised_json) = (cstr(base_json)?, cstr(revised_json)?);
    py.detach(|| {
        Out(abi::expr_schema_compare(
            base_json.as_ptr(),
            revised_json.as_ptr(),
        ))
        .take()
    })
}

/// Applies a delta sequence (the schema_compare output) to a base
/// schema wire; returns the revised schema wire.
#[pyfunction]
fn schema_patch(py: Python<'_>, base_json: &str, deltas_json: &str) -> PyResult<String> {
    let (base_json, deltas_json) = (cstr(base_json)?, cstr(deltas_json)?);
    py.detach(|| {
        Out(abi::expr_schema_patch(
            base_json.as_ptr(),
            deltas_json.as_ptr(),
        ))
        .take()
    })
}

/// An incremental parse session over one EXPRESS source: `wire()`
/// returns the model wire JSON `parse_schema` returns for the current
/// source; `apply_edit(start_byte, end_byte, replacement)` applies
/// one byte-range edit and returns the result JSON (`{"ok":true}` /
/// `{"ok":false,"error":"..."}`). Released on drop.
#[pyclass]
struct Session {
    handle: usize,
}

impl Session {
    fn ptr(&self) -> *mut abi::ExprSession {
        std::ptr::without_provenance_mut(self.handle)
    }
}

#[pymethods]
impl Session {
    #[new]
    fn new(source: &str) -> PyResult<Self> {
        let source = cstr(source)?;
        let handle = abi::expr_session_new(source.as_ptr());
        if handle.is_null() {
            return Err(PyRuntimeError::new_err(last_error()));
        }
        Ok(Self {
            handle: handle.addr(),
        })
    }

    /// Applies one byte-range edit to the session's source and
    /// re-parses incrementally; returns the result JSON.
    fn apply_edit(
        &self,
        py: Python<'_>,
        start_byte: usize,
        end_byte: usize,
        replacement: &str,
    ) -> PyResult<String> {
        let replacement = cstr(replacement)?;
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSession>(handle);
            Out(abi::expr_session_apply_edit(
                ptr,
                start_byte,
                end_byte,
                replacement.as_ptr(),
            ))
            .take()
        })
    }

    /// Returns the session's current model wire JSON.
    fn wire(&self, py: Python<'_>) -> PyResult<String> {
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSession>(handle);
            Out(abi::expr_session_wire(ptr)).take()
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        abi::expr_session_free(self.ptr());
    }
}

/// A C string for an optional argument (None -> NULL, which the C ABI
/// reads as "engine default" for the identity arguments).
fn optional_cstr(value: Option<&str>) -> PyResult<Option<CString>> {
    value.map(cstr).transpose()
}

fn optional_ptr(value: &Option<CString>) -> *const c_char {
    value
        .as_ref()
        .map_or(std::ptr::null(), |text| text.as_ptr())
}

/// Writes a compiled-set artifact from JSON entries — the C ABI
/// `expr_set_write` (the ruby `Core.write_set`). `files_json` is a
/// JSON array of `{"wire_path", "source_sha", "wire_json"}` objects;
/// `expressir_version` and `grammar_digest` None select the engine's
/// own values. Returns the artifact header JSON.
#[pyfunction(signature = (files_json, out_path, expressir_version = None, grammar_digest = None))]
fn set_write(
    py: Python<'_>,
    files_json: &str,
    out_path: &str,
    expressir_version: Option<&str>,
    grammar_digest: Option<&str>,
) -> PyResult<String> {
    let files_json = cstr(files_json)?;
    let out_path = cstr(out_path)?;
    let expressir_version = optional_cstr(expressir_version)?;
    let grammar_digest = optional_cstr(grammar_digest)?;
    py.detach(|| {
        Out(abi::expr_set_write(
            files_json.as_ptr(),
            out_path.as_ptr(),
            optional_ptr(&expressir_version),
            optional_ptr(&grammar_digest),
        ))
        .take()
    })
}

/// A compiled-set artifact reader (expressir-rs#301): `Set(path)`
/// opens the artifact written by `set_write` or a `BatchStream`.
/// `next()` yields the next `{"wire_path", "wire"}` JSON object in
/// artifact order, or `"null"` at the end; `hydrate_one(wire_path)`
/// reads one file by wire path; `header()`, `digest()`, `count()`,
/// `wire_paths()` and `matches_sources(read_paths_json)` mirror the
/// C ABI `expr_set_*` calls. Released on drop.
#[pyclass]
struct Set {
    handle: usize,
}

impl Set {
    fn ptr(&self) -> *mut abi::ExprSet {
        std::ptr::without_provenance_mut(self.handle)
    }
}

#[pymethods]
impl Set {
    #[new]
    fn new(path: &str) -> PyResult<Self> {
        let path = cstr(path)?;
        let handle = abi::expr_set_open(path.as_ptr());
        if handle.is_null() {
            return Err(PyRuntimeError::new_err(last_error()));
        }
        Ok(Self {
            handle: handle.addr(),
        })
    }

    /// The artifact header JSON (`magic`, `format_version`,
    /// `expressir_version`, `grammar_digest`, `set_digest`, `count`).
    fn header(&self, py: Python<'_>) -> PyResult<String> {
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSet>(handle);
            Out(abi::expr_set_header(ptr)).take()
        })
    }

    /// The set digest (SHA-256 hex text).
    fn digest(&self, py: Python<'_>) -> PyResult<String> {
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSet>(handle);
            Out(abi::expr_set_digest(ptr)).take()
        })
    }

    /// The number of compiled files in the set.
    fn count(&self, py: Python<'_>) -> PyResult<i64> {
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSet>(handle);
            let count = abi::expr_set_count(ptr);
            if count < 0 {
                Err(PyRuntimeError::new_err(last_error()))
            } else {
                Ok(count)
            }
        })
    }

    /// The wire paths in artifact order, as a JSON array.
    fn wire_paths(&self, py: Python<'_>) -> PyResult<String> {
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSet>(handle);
            Out(abi::expr_set_wire_paths(ptr)).take()
        })
    }

    /// `true` / `false` / `null` (JSON) for whether the artifact still
    /// matches the sources named in the JSON object `read_paths_json`
    /// (wire path -> physical source path).
    fn matches_sources(&self, py: Python<'_>, read_paths_json: &str) -> PyResult<String> {
        let read_paths_json = cstr(read_paths_json)?;
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSet>(handle);
            Out(abi::expr_set_matches_sources(ptr, read_paths_json.as_ptr())).take()
        })
    }

    /// The next file in artifact order as `{"wire_path", "wire"}` JSON
    /// or `"null"` at the end.
    fn next(&self, py: Python<'_>) -> PyResult<String> {
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSet>(handle);
            Out(abi::expr_set_next(ptr)).take()
        })
    }

    /// One file addressed by wire path as `{"wire_path", "wire"}` JSON
    /// (does not move the `next()` cursor).
    fn hydrate_one(&self, py: Python<'_>, wire_path: &str) -> PyResult<String> {
        let wire_path = cstr(wire_path)?;
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprSet>(handle);
            Out(abi::expr_set_hydrate_one(ptr, wire_path.as_ptr())).take()
        })
    }
}

impl Drop for Set {
    fn drop(&mut self) {
        abi::expr_set_free(self.ptr());
    }
}

/// A running batch compile (expressir-rs#301): `BatchStream(jobs_json,
/// workers=0)` starts it over the JSON array of `[read_path,
/// wire_path]` pairs (the ruby `Core::BatchStream.start`). `next()`
/// yields the next outcome JSON in completion order
/// (`{"wire_path", "ok": true, "wire"}` / `{"wire_path", "ok": false,
/// "error"}`) or `"null"` once drained; `write_set(...)` writes a
/// compiled-set artifact from the retained successful wires. Released
/// on drop (the receiver drops, stopping the workers).
#[pyclass]
struct BatchStream {
    handle: usize,
}

impl BatchStream {
    fn ptr(&self) -> *mut abi::ExprBatch {
        std::ptr::without_provenance_mut(self.handle)
    }
}

#[pymethods]
impl BatchStream {
    #[new]
    #[pyo3(signature = (jobs_json, workers = 0))]
    fn new(jobs_json: &str, workers: usize) -> PyResult<Self> {
        let jobs_json = cstr(jobs_json)?;
        let handle = abi::expr_batch_start(jobs_json.as_ptr(), workers);
        if handle.is_null() {
            return Err(PyRuntimeError::new_err(last_error()));
        }
        Ok(Self {
            handle: handle.addr(),
        })
    }

    /// The next outcome JSON in completion order, or `"null"` once
    /// the queue has drained.
    fn next(&self, py: Python<'_>) -> PyResult<String> {
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprBatch>(handle);
            Out(abi::expr_batch_next(ptr)).take()
        })
    }

    /// Writes a compiled-set artifact from the retained successful
    /// wires (job order); `read_paths_json` maps each retained wire
    /// path to its physical source path. Returns the artifact header
    /// JSON.
    #[pyo3(signature = (out_path, read_paths_json, expressir_version = None, grammar_digest = None))]
    fn write_set(
        &self,
        py: Python<'_>,
        out_path: &str,
        read_paths_json: &str,
        expressir_version: Option<&str>,
        grammar_digest: Option<&str>,
    ) -> PyResult<String> {
        let out_path = cstr(out_path)?;
        let read_paths_json = cstr(read_paths_json)?;
        let expressir_version = optional_cstr(expressir_version)?;
        let grammar_digest = optional_cstr(grammar_digest)?;
        let handle = self.handle;
        py.detach(move || {
            let ptr = std::ptr::without_provenance_mut::<abi::ExprBatch>(handle);
            Out(abi::expr_batch_write_set(
                ptr,
                out_path.as_ptr(),
                read_paths_json.as_ptr(),
                optional_ptr(&expressir_version),
                optional_ptr(&grammar_digest),
            ))
            .take()
        })
    }
}

impl Drop for BatchStream {
    fn drop(&mut self) {
        abi::expr_batch_free(self.ptr());
    }
}

/// `expressir._native`: every function is JSON in / JSON out (or text),
/// raising `RuntimeError` with the engine's message on failure.
#[pymodule(name = "_native")]
fn expressir_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(parse_schema, m)?)?;
    m.add_function(wrap_pyfunction!(schema_inventory, m)?)?;
    m.add_function(wrap_pyfunction!(attach_remarks, m)?)?;
    m.add_function(wrap_pyfunction!(format, m)?)?;
    m.add_function(wrap_pyfunction!(format_options, m)?)?;
    m.add_function(wrap_pyfunction!(check, m)?)?;
    m.add_function(wrap_pyfunction!(check_sarif, m)?)?;
    m.add_function(wrap_pyfunction!(resolve, m)?)?;
    m.add_function(wrap_pyfunction!(receipt_canonical, m)?)?;
    m.add_function(wrap_pyfunction!(receipt_digest, m)?)?;
    m.add_function(wrap_pyfunction!(receipt_build, m)?)?;
    m.add_function(wrap_pyfunction!(receipt_signature_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(receipt_attach_signature, m)?)?;
    m.add_function(wrap_pyfunction!(receipt_verify, m)?)?;
    m.add_function(wrap_pyfunction!(parse_population, m)?)?;
    m.add_function(wrap_pyfunction!(validate_population, m)?)?;
    m.add_function(wrap_pyfunction!(concat_schema, m)?)?;
    m.add_function(wrap_pyfunction!(flatten_schema, m)?)?;
    m.add_function(wrap_pyfunction!(parse_population_recovering, m)?)?;
    m.add_function(wrap_pyfunction!(xref, m)?)?;
    m.add_function(wrap_pyfunction!(scan_ascii, m)?)?;
    m.add_function(wrap_pyfunction!(lsp_inventory, m)?)?;
    m.add_function(wrap_pyfunction!(round_trip_population, m)?)?;
    m.add_function(wrap_pyfunction!(population_wire_json, m)?)?;
    m.add_function(wrap_pyfunction!(diff_population, m)?)?;
    m.add_function(wrap_pyfunction!(type_population, m)?)?;
    m.add_function(wrap_pyfunction!(validate_population_semantic, m)?)?;
    m.add_function(wrap_pyfunction!(coverage, m)?)?;
    m.add_function(wrap_pyfunction!(uos_xml, m)?)?;
    m.add_function(wrap_pyfunction!(xsd_xml, m)?)?;
    m.add_function(wrap_pyfunction!(lsp_symbols, m)?)?;
    m.add_function(wrap_pyfunction!(lsp_rename_edits, m)?)?;
    m.add_function(wrap_pyfunction!(scan_remarks, m)?)?;
    m.add_function(wrap_pyfunction!(uos_parse, m)?)?;
    m.add_function(wrap_pyfunction!(document_parse, m)?)?;
    m.add_function(wrap_pyfunction!(json_schema, m)?)?;
    m.add_function(wrap_pyfunction!(owl, m)?)?;
    m.add_function(wrap_pyfunction!(shacl, m)?)?;
    m.add_function(wrap_pyfunction!(jsonld, m)?)?;
    m.add_function(wrap_pyfunction!(expressg_entity, m)?)?;
    m.add_function(wrap_pyfunction!(expressg_schema, m)?)?;
    m.add_function(wrap_pyfunction!(expressg_pages, m)?)?;
    m.add_function(wrap_pyfunction!(expressg_render, m)?)?;
    m.add_function(wrap_pyfunction!(expressg_render_error_kind, m)?)?;
    m.add_function(wrap_pyfunction!(interface_dot, m)?)?;
    m.add_function(wrap_pyfunction!(eval_expression, m)?)?;
    m.add_function(wrap_pyfunction!(eval_call, m)?)?;
    m.add_function(wrap_pyfunction!(eval_rules_check, m)?)?;
    m.add_function(wrap_pyfunction!(eval_population_check, m)?)?;
    m.add_function(wrap_pyfunction!(eval_builtin, m)?)?;
    m.add_function(wrap_pyfunction!(schema_compare, m)?)?;
    m.add_function(wrap_pyfunction!(schema_patch, m)?)?;
    m.add_function(wrap_pyfunction!(set_write, m)?)?;
    m.add_class::<Session>()?;
    m.add_class::<Set>()?;
    m.add_class::<BatchStream>()?;
    Ok(())
}
