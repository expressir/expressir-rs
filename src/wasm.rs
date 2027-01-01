//! The WebAssembly surface: the same core operations the C ABI
//! exposes (expressir#620) — schema parse, remark attach, format,
//! check, plus the Part 21 structural parse + validation — JSON in
//! and out, for schema + population checks in browser/Node. Compiled
//! with `wasm-pack build --target nodejs` (cfg wasm32 only).

use serde::Serialize;

use crate::population;

#[derive(Serialize)]
struct PopulationJson {
    file_schemas: Vec<String>,
    records: Vec<RecordJson>,
    anchors: Vec<Vec<String>>,
    references: Vec<String>,
}

#[derive(Serialize)]
struct RecordJson {
    id: u64,
    keyword: String,
    complex: bool,
}

#[derive(Serialize)]
struct VerdictJson {
    valid: bool,
    errors: Vec<String>,
}

fn population_json(population: &population::Population) -> PopulationJson {
    PopulationJson {
        file_schemas: population.file_schemas.clone(),
        records: population
            .records
            .iter()
            .map(|record| RecordJson {
                id: record.id,
                keyword: if record.complex {
                    record.parts.join("+")
                } else {
                    record.keyword.clone()
                },
                complex: record.complex,
            })
            .collect(),
        anchors: population
            .anchors
            .iter()
            .map(|(name, target)| vec![name.clone(), target.clone()])
            .collect(),
        references: population
            .references
            .iter()
            .map(|(id, target)| format!("#{id} = <{target}>"))
            .collect(),
    }
}

/// Parses an ISO-10303-21 population; returns the structural
/// inventory as JSON, or an error message.
pub fn parse_population_json(source: String) -> Result<String, String> {
    let population = population::parse_population(&source)?;
    serde_json::to_string(&population_json(&population)).map_err(|e| format!("serialize: {e}"))
}

/// Parses an EXPRESS schema into the model-hash wire JSON — the same
/// shape `expr_parse_schema` (the C ABI) returns, and the input
/// attach/format/check consume. The declaration inventory below is
/// the browser-oriented summary view.
pub fn wire_schema_json(source: String) -> Result<String, String> {
    let tree = crate::ParsedTree::parse(&source).map_err(|e| format!("{e:?}"))?;
    let value = tree
        .to_model_json("source.exp")
        .map_err(|err| format!("model json: {err:?}"))?;
    serde_json::to_string(&value).map_err(|e| format!("serialize: {e}"))
}

/// Parses an EXPRESS schema; returns the declaration inventory
/// (schema name + entity names + per-entity attribute names) as JSON.
pub fn parse_schema_json(source: String) -> Result<String, String> {
    #[derive(Serialize)]
    struct SchemaJson {
        name: String,
        entities: Vec<EntityJson>,
    }
    #[derive(Serialize)]
    struct EntityJson {
        name: String,
        attributes: Vec<String>,
    }

    let tree = crate::ParsedTree::parse(&source).map_err(|e| format!("{e:?}"))?;
    let repository = tree.to_model();
    let schemas: Vec<SchemaJson> = repository
        .schemas
        .iter()
        .map(|schema| SchemaJson {
            name: schema.name.clone(),
            entities: schema
                .entities
                .iter()
                .map(|entity| EntityJson {
                    name: entity.name.clone(),
                    attributes: entity
                        .attributes
                        .iter()
                        .map(|attribute| attribute.name.clone())
                        .collect(),
                })
                .collect(),
        })
        .collect();
    serde_json::to_string(&schemas).map_err(|e| format!("serialize: {e}"))
}

/// Validates a population against a schema's entity inventory
/// (ISO 10303-21 clause 12 keyword resolution); returns the verdict
/// as JSON.
pub fn validate_population_json(entities_json: String, source: String) -> Result<String, String> {
    let entities: Vec<String> =
        serde_json::from_str(&entities_json).map_err(|e| format!("entities: {e}"))?;
    let population = population::parse_population(&source)?;
    let verdict = population.validate(&entities);
    serde_json::to_string(&VerdictJson {
        valid: verdict.valid,
        errors: verdict.errors,
    })
    .map_err(|e| format!("serialize: {e}"))
}

/// Attaches remarks to a wire (tagged + untagged); `annotations`
/// enables the EXPRESSdoc distinction. Returns the attached wire JSON.
pub fn attach_remarks_json(
    wire_json: String,
    source: String,
    annotations: bool,
) -> Result<String, String> {
    let mut wire: serde_json::Value =
        serde_json::from_str(&wire_json).map_err(|e| format!("wire json: {e}"))?;
    crate::attach::attach_tagged_remarks(&mut wire, &source, annotations);
    crate::attach::attach_untagged_remarks(&mut wire, &source, annotations);
    serde_json::to_string(&wire).map_err(|e| format!("serialize: {e}"))
}

/// Formats a wire; `no_remarks` strips remarks. Returns the EXPRESS
/// text.
pub fn format_json(wire_json: String, no_remarks: bool) -> Result<String, String> {
    let wire: serde_json::Value =
        serde_json::from_str(&wire_json).map_err(|e| format!("wire json: {e}"))?;
    Ok(crate::formatter::format(&wire, no_remarks))
}

/// Formats a wire with the formatter's full flag pair
/// (expressir-rs#301): `no_remarks` strips remarks,
/// `keep_untagged_remarks` keeps the source's untagged remarks in the
/// plain (`no_remarks`) form — the ruby
/// `Core.format_model_hash(wire, no_remarks, keep_untagged_remarks)`.
/// [`format_json`] is the `keep_untagged_remarks = false` call.
pub fn format_with_options_json(
    wire_json: String,
    no_remarks: bool,
    keep_untagged_remarks: bool,
) -> Result<String, String> {
    let wire: serde_json::Value =
        serde_json::from_str(&wire_json).map_err(|e| format!("wire json: {e}"))?;
    Ok(crate::formatter::format_with_keep(
        &wire,
        no_remarks,
        keep_untagged_remarks,
    ))
}

/// Runs the checker over a wire; `dialect` is optional. Returns the
/// findings as a JSON array.
pub fn check_json(wire_json: String, dialect: Option<String>) -> Result<String, String> {
    let mut wire: serde_json::Value =
        serde_json::from_str(&wire_json).map_err(|e| format!("wire json: {e}"))?;
    let notes = crate::checker::check(&mut wire, dialect.as_deref());
    let findings: Vec<serde_json::Value> = notes.iter().map(|note| note.to_json()).collect();
    serde_json::to_string(&findings).map_err(|e| format!("serialize: {e}"))
}

/// Diffs two ISO-10303-21 exchange structures (#642).
pub fn diff_population_json(base: String, revised: String) -> Result<String, String> {
    let base = crate::population::parse_full_population(&base)?;
    let revised = crate::population::parse_full_population(&revised)?;
    let diff = crate::population::diff_populations(&base, &revised);
    serde_json::to_string(&diff).map_err(|e| format!("serialize: {e}"))
}

/// Serializes an exchange structure to the tagged-value JSON wire (#642).
pub fn population_wire_json(source: String) -> Result<String, String> {
    let population = crate::population::parse_full_population(&source)?;
    let wire = crate::population::population_to_json_value(&population);
    serde_json::to_string(&wire).map_err(|e| format!("serialize: {e}"))
}

/// Types a population's instances against a schema wire (9.2.5, #642).
pub fn type_population_json(
    schema_wire: String,
    schema_index: usize,
    source: String,
) -> Result<String, String> {
    let wire: serde_json::Value =
        serde_json::from_str(&schema_wire).map_err(|e| format!("schema wire: {e}"))?;
    let population = crate::population::parse_full_population(&source)?;
    let report = crate::p21_typing::type_population(&wire, schema_index, &population);
    serde_json::to_string(&report).map_err(|e| format!("serialize: {e}"))
}

/// Validates a population against a schema wire (#642).
pub fn validate_population_semantic_json(
    schema_wire: String,
    schema_index: usize,
    source: String,
) -> Result<String, String> {
    let wire: serde_json::Value =
        serde_json::from_str(&schema_wire).map_err(|e| format!("schema wire: {e}"))?;
    let population = crate::population::parse_full_population(&source)?;
    let report = crate::p21_validator::validate(&wire, schema_index, &population);
    serde_json::to_string(&report).map_err(|e| format!("serialize: {e}"))
}

/// Scans an EXPRESS source for non-ASCII violations (#643).
pub fn scan_ascii_json(source: String, check_remarks: bool) -> Result<String, String> {
    let violations = crate::validate_ascii::scan_source(&source, check_remarks);
    serde_json::to_string(&violations).map_err(|e| format!("serialize: {e}"))
}

/// Scans an EXPRESS source for remarks (expressir-rs#294); returns the
/// remark-unit rows JSON (`position`, `end_position`, `line`, `text`,
/// `tag`, `format`). `annotations` enables the EXPRESSdoc forms.
pub fn scan_remarks_json(source: String, annotations: bool) -> Result<String, String> {
    let units = crate::remark::scan_with(&source, annotations);
    serde_json::to_string(&units).map_err(|e| format!("serialize: {e}"))
}

/// Parses an ISO-10303-21 exchange structure and re-emits it (#642).
pub fn round_trip_population_json(source: String) -> Result<String, String> {
    crate::population::round_trip_population(&source)
}

/// The eengine-style per-instance cross-reference report over an
/// EXPRESS schema and a Part 21 population; the report text is the
/// wire form.
pub fn xref_json(schema_source: String, population_source: String) -> Result<String, String> {
    crate::xref::xref(&schema_source, &population_source)
}

/// Resolves a wire's references in place (#635); returns the resolved
/// wire JSON.
pub fn resolve_json(wire_json: String) -> Result<String, String> {
    let mut wire: serde_json::Value =
        serde_json::from_str(&wire_json).map_err(|e| format!("wire json: {e}"))?;
    crate::checker::resolve_references(&mut wire);
    serde_json::to_string(&wire).map_err(|e| format!("serialize: {e}"))
}

/// Renders the checker findings as a SARIF 2.1.0 document (the ruby
/// `Express::CheckSarif`, expressir#1102). `findings_json` None runs
/// the core checker over the wire (`dialect` optional); `options_json`
/// carries `tool_version`, `cwd`, `sources`, `pretty` and
/// `node_regions`.
pub fn check_sarif_json(
    wire_json: String,
    findings_json: Option<String>,
    options_json: Option<String>,
    dialect: Option<String>,
) -> Result<String, String> {
    let wire: serde_json::Value =
        serde_json::from_str(&wire_json).map_err(|e| format!("wire json: {e}"))?;
    crate::sarif::check_sarif_request(
        wire,
        findings_json.as_deref(),
        options_json.as_deref(),
        dialect.as_deref(),
    )
}

/// Canonical JSON of any JSON value (the ruby `Receipt.generate`).
pub fn receipt_canonical_json(value_json: String) -> Result<String, String> {
    crate::receipt::canonical_json_text(&value_json)
}

/// SHA-256 hex of the canonical JSON (the ruby
/// `ValidationReceipt.digest_for`).
pub fn receipt_digest_json(value_json: String) -> Result<String, String> {
    crate::receipt::digest_for_text(&value_json)
}

/// Builds a clause-cited validation receipt over `input_json`; returns
/// the canonical receipt JSON with `receipt_digest`.
pub fn receipt_build_json(input_json: String) -> Result<String, String> {
    crate::receipt::build_receipt_json(&input_json)
}

/// The exact canonical bytes an Ed25519 signature covers: the canonical
/// receipt without `signature` (including `receipt_digest`).
pub fn receipt_signature_bytes_json(receipt_json: String) -> Result<String, String> {
    let receipt: serde_json::Value =
        serde_json::from_str(&receipt_json).map_err(|e| format!("receipt json: {e}"))?;
    crate::receipt::signature_bytes(&receipt)
}

/// Attaches a signature `{alg, value}` to a receipt; returns the signed
/// receipt as canonical JSON.
pub fn receipt_attach_signature_json(
    receipt_json: String,
    alg: String,
    value: String,
) -> Result<String, String> {
    crate::receipt::attach_signature_json(&receipt_json, &alg, &value)
}

/// Verifies a receipt (`{verified, checks, errors}` as canonical JSON);
/// `options_json` carries `files`, `verify_signature`, `signature_valid`
/// and `cwd`.
pub fn receipt_verify_json(
    receipt_json: String,
    options_json: Option<String>,
) -> Result<String, String> {
    crate::receipt::verify_receipt_json(&receipt_json, options_json.as_deref())
}

/// Computes documentation coverage over an attached wire (#644);
/// `skip_types_json` is a JSON array of skip expressions.
pub fn coverage_json(wire_json: String, skip_types_json: String) -> Result<String, String> {
    crate::coverage::coverage_model_json(&wire_json, &skip_types_json)
}

/// Emits the clause 9 uos document for a population + schema wire
/// pair (#640); options carry id/schema_ref/target_namespace/prefix.
pub fn uos_xml_json(
    population_json: String,
    schema_json: String,
    options_json: String,
) -> Result<String, String> {
    crate::p28::uos_xml_json(&population_json, &schema_json, &options_json)
}

/// Emits the XML Schema rendering of a schema wire (#641).
pub fn xsd_xml_json(schema_json: String) -> Result<String, String> {
    crate::xsd::xsd_xml_json(&schema_json)
}

/// The LSP document-symbol rows for one document's source (#646).
pub fn lsp_symbols_json(source: String) -> Result<String, String> {
    crate::lsp::symbols_json(&source)
}

/// The LSP navigation inventory for one document's source (#646) —
/// declarations + resolved references in one native pass.
pub fn lsp_inventory_json(source: String) -> Result<String, String> {
    crate::lsp::inventory_json(&source)
}

/// The LSP rename edit rows for one document's declaration path (#646).
pub fn lsp_rename_edits_json(source: String, path: String) -> Result<String, String> {
    crate::lsp::rename_edits_json(&source, &path)
}

/// Parses a clause 9 uos document against a schema wire (the schema
/// node from the model wire); returns the population gate encoding as
/// JSON (expressir-rs#294).
pub fn uos_parse_json(xml: String, schema_json: String) -> Result<String, String> {
    crate::p28::uos_parse_json(&xml, &schema_json)
}

/// Parses an iso_10303_28 envelope; returns the express elements and
/// per-uos populations as JSON (expressir-rs#294).
pub fn document_parse_json(xml: String) -> Result<String, String> {
    crate::p28::document_parse_json(&xml)
}

/// Renders a schema wire as a JSON Schema 2020-12 document
/// (expressir-rs#294).
pub fn json_schema_json(schema_json: String) -> Result<String, String> {
    crate::interop::json_schema_json(&schema_json)
}

/// Renders a schema wire as OWL 2 Turtle; `base_iri` None or empty
/// selects the default IRI (expressir-rs#294).
pub fn owl_json(schema_json: String, base_iri: Option<String>) -> Result<String, String> {
    crate::interop::owl_json(&schema_json, base_iri.as_deref().unwrap_or(""))
}

/// Renders a schema wire as a SHACL 1.0 shapes graph; `format` None or
/// empty selects the Turtle shapes graph, `"jsonld"` the shapes graph
/// as JSON-LD and `"context"` the JSON-LD `@context` document;
/// `base_iri` None or empty selects the default IRI and `pretty`
/// selects pretty-printed JSON.
pub fn shacl_json(
    schema_json: String,
    base_iri: Option<String>,
    format: Option<String>,
    pretty: bool,
) -> Result<String, String> {
    crate::interop::shacl_export_json(
        &schema_json,
        base_iri.as_deref().unwrap_or(""),
        format.as_deref().unwrap_or(""),
        pretty,
    )
}

/// Renders a schema wire as the JSON-LD `@context` document;
/// `base_iri` None or empty selects the default IRI.
pub fn jsonld_json(
    schema_json: String,
    base_iri: Option<String>,
    pretty: bool,
) -> Result<String, String> {
    crate::interop::jsonld_context_json(&schema_json, base_iri.as_deref().unwrap_or(""), pretty)
}

/// Renders a schema wire as an EXPRESS-G Annex D entity-level DIM 0.2
/// document; `schema` None or empty selects the first schema of an
/// ExpFile wire (or the lone schema node); `options_json` may carry
/// `title` / `description` (string, false to omit, null for default).
pub fn expressg_entity_json(
    wire_json: String,
    schema: Option<String>,
    options_json: Option<String>,
) -> Result<String, String> {
    crate::interop::expressg::entity_json(
        &wire_json,
        schema.as_deref().unwrap_or(""),
        options_json.as_deref(),
    )
}

/// Renders a schema wire as an EXPRESS-G Annex D schema-level DIM 0.2
/// document over the CLI entry set; `options_json` may carry `title`,
/// `description` and `graph_id`.
pub fn expressg_schema_json(
    wire_json: String,
    schema: Option<String>,
    options_json: Option<String>,
) -> Result<String, String> {
    crate::interop::expressg::schema_json(
        &wire_json,
        schema.as_deref().unwrap_or(""),
        options_json.as_deref(),
    )
}

/// Renders a schema wire as the EXPRESS-G page DIM 0.2 documents (a
/// JSON array); `options_json` may carry `max_nodes`,
/// `include_schema_level` and `plan` (`"auto"` / `"remarks"`).
pub fn expressg_pages_json(
    wire_json: String,
    schema: Option<String>,
    options_json: Option<String>,
) -> Result<String, String> {
    crate::interop::expressg::pages_json(
        &wire_json,
        schema.as_deref().unwrap_or(""),
        options_json.as_deref(),
    )
}

/// Renders the interface dependency GraphViz DOT text over a
/// repository wire; `options_json` None or empty selects the ruby
/// defaults (expressir-rs#294).
pub fn interface_dot_json(
    repository_json: String,
    root_schema: usize,
    options_json: Option<String>,
) -> Result<String, String> {
    crate::interop::interface_dot_json(&repository_json, root_schema, options_json.as_deref())
}

/// Evaluates one expression wire against a gate-encoded JSON variable
/// map (expressir-rs#294).
pub fn eval_expression_json(
    expression_json: String,
    variables_json: String,
) -> Result<String, String> {
    crate::eval::evaluate_json(&expression_json, &variables_json)
}

/// Calls a schema function (falling through to the builtin table) by
/// name (expressir-rs#294).
pub fn eval_call_json(
    schema_json: String,
    name: String,
    arguments_json: String,
) -> Result<String, String> {
    crate::eval_interpreter::call_json(&schema_json, &name, &arguments_json)
}

/// Checks a population's WHERE rules against a schema wire
/// (expressir-rs#294).
pub fn eval_rules_check_json(
    schema_json: String,
    population_json: String,
) -> Result<String, String> {
    crate::eval_rules::check_json(&schema_json, &population_json)
}

/// Checks a population at population scale (WHERE + UNIQUE + global
/// rules; expressir-rs#294).
pub fn eval_population_check_json(
    schema_json: String,
    population_json: String,
) -> Result<String, String> {
    crate::eval_rules::population_check_json(&schema_json, &population_json)
}

/// Calls one builtin by name over JSON arguments (expressir-rs#294).
pub fn eval_builtin_json(name: String, arguments_json: String) -> Result<String, String> {
    crate::eval_builtins::call_builtin_json(&name, &arguments_json)
}

/// Compares two schema wires; returns the delta sequence JSON
/// (expressir-rs#294).
pub fn schema_compare_json(base_json: String, revised_json: String) -> Result<String, String> {
    crate::schema_compare::compare_json(&base_json, &revised_json)
}

/// Applies a delta sequence (the compare output envelope) to a base
/// schema wire (expressir-rs#294).
pub fn schema_patch_json(base_json: String, deltas_json: String) -> Result<String, String> {
    crate::schema_compare::patch_json(&base_json, &deltas_json)
}

/// An incremental parse session over one EXPRESS source — the engine
/// half of the wasm `Session` class (expressir-rs#301), shared so the
/// browser surface's behavior is pinned natively in
/// `tests/wasm_surface.rs`. On wasm32 the session runs the incremental
/// walker: the bytecode VM traps there (expressir-rs#279), so
/// [`crate::IncrementalSession`] falls back to
/// `parsanol::IncrementalParser`.
///
/// `apply_edit` replaces the byte span `[start_byte, end_byte)` of the
/// session's own source with `replacement` and re-parses
/// incrementally, returning a result JSON object: `{"ok":true}` when
/// the edited source parses, `{"ok":false,"error":"..."}` when it does
/// not (the session keeps the edited source and its next edit
/// re-seeds from a full parse). An out-of-range span, a reversed span,
/// or a span whose ends are not UTF-8 character boundaries is `Err`.
/// `wire` returns the model wire JSON of the current tree, or `Err`
/// when the session holds no tree (its last edit failed to parse).
pub struct SessionState {
    session: crate::IncrementalSession,
}

impl SessionState {
    /// Opens a session over `source`.
    pub fn new(source: String) -> Result<Self, String> {
        crate::IncrementalSession::new(&source)
            .map(|session| Self { session })
            .map_err(|e| format!("{e:?}"))
    }

    /// The text the session's tree currently reflects.
    pub fn source(&self) -> &str {
        self.session.source()
    }

    /// Replaces `[start_byte, end_byte)` with `replacement` and
    /// re-parses incrementally; returns the result JSON.
    pub fn apply_edit(
        &mut self,
        start_byte: usize,
        end_byte: usize,
        replacement: String,
    ) -> Result<String, String> {
        let result = match self
            .session
            .apply_edit_range(start_byte, end_byte, &replacement)?
        {
            crate::EditOutcome::Applied => serde_json::json!({ "ok": true }),
            crate::EditOutcome::ParseFailed(error) => {
                serde_json::json!({ "ok": false, "error": error })
            }
        };
        serde_json::to_string(&result).map_err(|e| format!("serialize: {e}"))
    }

    /// The current model wire JSON (path `source.exp`), or an error
    /// when the session holds no tree.
    pub fn wire(&self) -> Result<String, String> {
        match self.session.to_model_json("source.exp") {
            Ok(value) => serde_json::to_string(&value).map_err(|e| format!("serialize: {e}")),
            Err(crate::model_json::ModelJsonError::MissingNode) => {
                Err("session has no tree (the last edit failed to parse)".to_string())
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use wasm_bindgen::prelude::wasm_bindgen;

    #[wasm_bindgen]
    pub fn coverage(wire_json: String, skip_types_json: String) -> Result<String, String> {
        super::coverage_json(wire_json, skip_types_json)
    }

    #[wasm_bindgen]
    pub fn uos_xml(
        population_json: String,
        schema_json: String,
        options_json: String,
    ) -> Result<String, String> {
        super::uos_xml_json(population_json, schema_json, options_json)
    }

    #[wasm_bindgen]
    pub fn xsd_xml(schema_json: String) -> Result<String, String> {
        super::xsd_xml_json(schema_json)
    }

    #[wasm_bindgen]
    pub fn lsp_symbols(source: String) -> Result<String, String> {
        super::lsp_symbols_json(source)
    }

    #[wasm_bindgen]
    pub fn lsp_inventory(source: String) -> Result<String, String> {
        super::lsp_inventory_json(source)
    }

    #[wasm_bindgen]
    pub fn lsp_rename_edits(source: String, path: String) -> Result<String, String> {
        super::lsp_rename_edits_json(source, path)
    }

    #[wasm_bindgen]
    pub fn concat_schema(repository_wire: String, root_id: String) -> Result<String, String> {
        super::concat_schema_json(repository_wire, root_id)
    }

    #[wasm_bindgen]
    pub fn flatten_schema(
        repository_wire: String,
        root_id: String,
        longform_name: String,
    ) -> Result<String, String> {
        super::flatten_schema_json(repository_wire, root_id, longform_name)
    }

    #[wasm_bindgen]
    pub fn parse_population(source: String) -> Result<String, String> {
        super::parse_population_json(source)
    }

    #[wasm_bindgen]
    pub fn parse_population_recovering(source: String) -> Result<String, String> {
        super::parse_population_recovering_json(source)
    }

    #[wasm_bindgen]
    pub fn validate_population(entities_json: String, source: String) -> Result<String, String> {
        super::validate_population_json(entities_json, source)
    }

    #[wasm_bindgen]
    pub fn parse_schema(source: String) -> Result<String, String> {
        super::parse_schema_json(source)
    }

    #[wasm_bindgen]
    pub fn wire_schema(source: String) -> Result<String, String> {
        super::wire_schema_json(source)
    }

    #[wasm_bindgen]
    pub fn attach_remarks(
        wire_json: String,
        source: String,
        annotations: bool,
    ) -> Result<String, String> {
        super::attach_remarks_json(wire_json, source, annotations)
    }

    #[wasm_bindgen]
    pub fn format(wire_json: String, no_remarks: bool) -> Result<String, String> {
        super::format_json(wire_json, no_remarks)
    }

    #[wasm_bindgen]
    pub fn format_with_options(
        wire_json: String,
        no_remarks: bool,
        keep_untagged_remarks: bool,
    ) -> Result<String, String> {
        super::format_with_options_json(wire_json, no_remarks, keep_untagged_remarks)
    }

    #[wasm_bindgen]
    pub fn check(wire_json: String, dialect: Option<String>) -> Result<String, String> {
        super::check_json(wire_json, dialect)
    }

    #[wasm_bindgen]
    pub fn check_sarif(
        wire_json: String,
        findings_json: Option<String>,
        options_json: Option<String>,
        dialect: Option<String>,
    ) -> Result<String, String> {
        super::check_sarif_json(wire_json, findings_json, options_json, dialect)
    }

    #[wasm_bindgen]
    pub fn resolve(wire_json: String) -> Result<String, String> {
        super::resolve_json(wire_json)
    }

    #[wasm_bindgen]
    pub fn receipt_canonical(value_json: String) -> Result<String, String> {
        super::receipt_canonical_json(value_json)
    }

    #[wasm_bindgen]
    pub fn receipt_digest(value_json: String) -> Result<String, String> {
        super::receipt_digest_json(value_json)
    }

    #[wasm_bindgen]
    pub fn receipt_build(input_json: String) -> Result<String, String> {
        super::receipt_build_json(input_json)
    }

    #[wasm_bindgen]
    pub fn receipt_signature_bytes(receipt_json: String) -> Result<String, String> {
        super::receipt_signature_bytes_json(receipt_json)
    }

    #[wasm_bindgen]
    pub fn receipt_attach_signature(
        receipt_json: String,
        alg: String,
        value: String,
    ) -> Result<String, String> {
        super::receipt_attach_signature_json(receipt_json, alg, value)
    }

    #[wasm_bindgen]
    pub fn receipt_verify(
        receipt_json: String,
        options_json: Option<String>,
    ) -> Result<String, String> {
        super::receipt_verify_json(receipt_json, options_json)
    }

    #[wasm_bindgen]
    pub fn round_trip_population(source: String) -> Result<String, String> {
        super::round_trip_population_json(source)
    }

    #[wasm_bindgen]
    pub fn xref(schema_source: String, population_source: String) -> Result<String, String> {
        super::xref_json(schema_source, population_source)
    }

    #[wasm_bindgen]
    pub fn scan_ascii(source: String, check_remarks: bool) -> Result<String, String> {
        super::scan_ascii_json(source, check_remarks)
    }

    #[wasm_bindgen]
    pub fn diff_population(base: String, revised: String) -> Result<String, String> {
        super::diff_population_json(base, revised)
    }

    #[wasm_bindgen]
    pub fn population_wire_json(source: String) -> Result<String, String> {
        super::population_wire_json(source)
    }

    #[wasm_bindgen]
    pub fn type_population(
        schema_wire: String,
        schema_index: usize,
        source: String,
    ) -> Result<String, String> {
        super::type_population_json(schema_wire, schema_index, source)
    }

    #[wasm_bindgen]
    pub fn validate_population_semantic(
        schema_wire: String,
        schema_index: usize,
        source: String,
    ) -> Result<String, String> {
        super::validate_population_semantic_json(schema_wire, schema_index, source)
    }

    #[wasm_bindgen]
    pub fn scan_remarks(source: String, annotations: bool) -> Result<String, String> {
        super::scan_remarks_json(source, annotations)
    }

    #[wasm_bindgen]
    pub fn uos_parse(xml: String, schema_json: String) -> Result<String, String> {
        super::uos_parse_json(xml, schema_json)
    }

    #[wasm_bindgen]
    pub fn document_parse(xml: String) -> Result<String, String> {
        super::document_parse_json(xml)
    }

    #[wasm_bindgen]
    pub fn json_schema(schema_json: String) -> Result<String, String> {
        super::json_schema_json(schema_json)
    }

    #[wasm_bindgen]
    pub fn owl(schema_json: String, base_iri: Option<String>) -> Result<String, String> {
        super::owl_json(schema_json, base_iri)
    }

    #[wasm_bindgen]
    pub fn shacl(
        schema_json: String,
        base_iri: Option<String>,
        format: Option<String>,
        pretty: bool,
    ) -> Result<String, String> {
        super::shacl_json(schema_json, base_iri, format, pretty)
    }

    #[wasm_bindgen]
    pub fn jsonld(
        schema_json: String,
        base_iri: Option<String>,
        pretty: bool,
    ) -> Result<String, String> {
        super::jsonld_json(schema_json, base_iri, pretty)
    }

    #[wasm_bindgen]
    pub fn expressg_entity(
        wire_json: String,
        schema: Option<String>,
        options_json: Option<String>,
    ) -> Result<String, String> {
        super::expressg_entity_json(wire_json, schema, options_json)
    }

    #[wasm_bindgen]
    pub fn expressg_schema(
        wire_json: String,
        schema: Option<String>,
        options_json: Option<String>,
    ) -> Result<String, String> {
        super::expressg_schema_json(wire_json, schema, options_json)
    }

    #[wasm_bindgen]
    pub fn expressg_pages(
        wire_json: String,
        schema: Option<String>,
        options_json: Option<String>,
    ) -> Result<String, String> {
        super::expressg_pages_json(wire_json, schema, options_json)
    }

    #[wasm_bindgen]
    pub fn interface_dot(
        repository_json: String,
        root_schema: usize,
        options_json: Option<String>,
    ) -> Result<String, String> {
        super::interface_dot_json(repository_json, root_schema, options_json)
    }

    #[wasm_bindgen]
    pub fn eval_expression(
        expression_json: String,
        variables_json: String,
    ) -> Result<String, String> {
        super::eval_expression_json(expression_json, variables_json)
    }

    #[wasm_bindgen]
    pub fn eval_call(
        schema_json: String,
        name: String,
        arguments_json: String,
    ) -> Result<String, String> {
        super::eval_call_json(schema_json, name, arguments_json)
    }

    #[wasm_bindgen]
    pub fn eval_rules_check(
        schema_json: String,
        population_json: String,
    ) -> Result<String, String> {
        super::eval_rules_check_json(schema_json, population_json)
    }

    #[wasm_bindgen]
    pub fn eval_population_check(
        schema_json: String,
        population_json: String,
    ) -> Result<String, String> {
        super::eval_population_check_json(schema_json, population_json)
    }

    #[wasm_bindgen]
    pub fn eval_builtin(name: String, arguments_json: String) -> Result<String, String> {
        super::eval_builtin_json(name, arguments_json)
    }

    #[wasm_bindgen]
    pub fn schema_compare(base_json: String, revised_json: String) -> Result<String, String> {
        super::schema_compare_json(base_json, revised_json)
    }

    #[wasm_bindgen]
    pub fn schema_patch(base_json: String, deltas_json: String) -> Result<String, String> {
        super::schema_patch_json(base_json, deltas_json)
    }

    /// An incremental parse session over one EXPRESS source
    /// (expressir-rs#301). `new Session(source)` parses the source
    /// (throws on an unparsable source); `apply_edit(start_byte,
    /// end_byte, replacement)` replaces the byte span and returns the
    /// result JSON (`{"ok":true}` / `{"ok":false,"error":"..."}`);
    /// `wire()` returns the current model wire JSON (`source.exp`).
    /// Release it with the generated `free()` (Rust drops the session
    /// state; wasm32 re-parses the full source per edit through the
    /// walker, since parsanol's incremental cache compaction needs a
    /// monotonic clock absent on wasm32-unknown-unknown).
    #[wasm_bindgen]
    pub struct Session {
        inner: super::SessionState,
    }

    #[wasm_bindgen]
    impl Session {
        #[wasm_bindgen(constructor)]
        pub fn new(source: String) -> Result<Session, String> {
            super::SessionState::new(source).map(|inner| Session { inner })
        }

        pub fn apply_edit(
            &mut self,
            start_byte: usize,
            end_byte: usize,
            replacement: String,
        ) -> Result<String, String> {
            self.inner.apply_edit(start_byte, end_byte, replacement)
        }

        pub fn wire(&self) -> Result<String, String> {
            self.inner.wire()
        }
    }
}

/// The interface closure of `root_id` over a resolved repository wire,
/// plus the concatenated-artifact text — the closure sections embed the
/// files the wire names, so this form is for in-memory wires whose
/// `file` entries are readable at the caller (#636). A wire carrying
/// each schema's inline `source` (the parse wire does) embeds that
/// text instead when the host cannot read files (wasm32). Returns the
/// ids and the artifact as JSON `{ "ids": [...], "artifact": "..." }`.
pub fn concat_schema_json(repository_wire: String, root_id: String) -> Result<String, String> {
    let wire: serde_json::Value =
        serde_json::from_str(&repository_wire).map_err(|e| format!("wire json: {e}"))?;
    let sections = crate::expand::closure(&root_id, &wire);
    let artifact = crate::expand::write(&sections)?;
    let ids: Vec<serde_json::Value> = sections
        .iter()
        .map(|s| serde_json::Value::from(s.id.as_str()))
        .collect();
    serde_json::to_string(&serde_json::json!({ "ids": ids, "artifact": artifact }))
        .map_err(|e| format!("serialize: {e}"))
}

/// The SHTOLO longform over a resolved repository wire (#636): the
/// full stage order (G.1 copy + munges, subtype-constraint
/// elimination, prune, reductions, conversions, extensible folding,
/// provenance). Returns the longform schema wire as JSON.
pub fn flatten_schema_json(
    repository_wire: String,
    root_id: String,
    longform_name: String,
) -> Result<String, String> {
    let wire: serde_json::Value =
        serde_json::from_str(&repository_wire).map_err(|e| format!("wire json: {e}"))?;
    let longform = crate::expand::shtolo_flatten(&root_id, &wire, &longform_name);
    serde_json::to_string(&longform).map_err(|e| format!("serialize: {e}"))
}

/// The P21 recovery envelope over raw exchange-structure text (#627):
/// the population on well-formed input, the failure forensics
/// (failure wire, consumed extent, resync spans, partial records) on
/// malformed input. Returns the envelope as JSON.
pub fn parse_population_recovering_json(input: String) -> Result<String, String> {
    let recovered = crate::population::parse_population_recovering(&input)?;
    serde_json::to_string(&recovered).map_err(|e| format!("serialize: {e}"))
}
