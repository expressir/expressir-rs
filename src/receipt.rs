//! Clause-cited validation receipts (expressir#1102) — a port of the
//! ruby `Expressir::ValidationReceipt` (expressir#1041): the
//! deterministic, portable artifact recording what was validated, with
//! which engine and grammar, the clause-cited findings, the content
//! digests of the validated files, a receipt digest, and an optional
//! Ed25519 signature.
//!
//! Canonical JSON: recursively sorted object keys, UTF-8, compact
//! separators (`Expressir::Receipt.canonicalize`). `receipt_digest` is
//! the SHA-256 of the canonical receipt without `receipt_digest` and
//! `signature`; the signature covers the canonical receipt without
//! `signature` (that is, including `receipt_digest`).
//!
//! Signing boundary: the core never loads keys and adds no crypto
//! crate. [`signature_bytes`] returns the exact UTF-8 byte string the
//! Ed25519 signature covers; the host (Ruby OpenSSL in the CLI, Node
//! `crypto`, WebCrypto, a Rust consumer's own crate) signs or verifies
//! those bytes, and [`attach_signature_json`] / the `signature_valid`
//! verify option wire the result back in. Every non-cryptographic step
//! — canonicalization, digest, findings, summary, signature structure —
//! is identical to the ruby verifier.

use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const RECEIPT_VERSION: u64 = 1;
pub const TOOL_NAME: &str = "expressir";
pub const CANONICALIZATION: &str = "canonical JSON: recursively sorted object keys, UTF-8, compact separators; receipt_digest is SHA-256 over the canonical receipt without receipt_digest and signature; signature covers the canonical receipt without signature";
pub const SIGNATURE_ALG: &str = "ed25519";

/// Clause citations for the checker note ids, grounded in ISO
/// 10303-11:2004 (`Expressir::ValidationReceipt::Clauses`).
pub const CLAUSE_CITATIONS: &[(&str, &str)] = &[
    ("check_agg_type", "8.2.1, 8.2.2, 8.2.3, 8.2.4"),
    ("check_attrib_name_fun", "10.1, 10.2"),
    ("check_attribute_redeclaration", "9.2.3.4"),
    ("check_constant_type", "9.4"),
    ("check_dialect_2004_only", "8.4.1, 8.4.2, 9.7"),
    ("check_dialect_deprecated", "Annex K"),
    ("check_dialect_mixed", "Annex K"),
    ("check_duplicate_declaration", "10.1"),
    ("check_enumeration_extended_type", "8.4.1"),
    ("check_expr_assignment_type", "13.3.2"),
    ("check_expr_initializer_type", "12.11"),
    ("check_expr_operand_domain", "12"),
    ("check_expr_return", "13.10"),
    ("check_expr_unique_duplicate", "9.2.2.1"),
    ("check_expr_where_boolean", "9.2.2.2, 9.6"),
    ("check_fun_return_type", "9.5.1"),
    ("check_interface_kind_restriction", "11.1, 11.2"),
    ("check_inverse_attrib_ref", "9.2.1.3"),
    ("check_inverse_derive", "9.2.1.3"),
    ("check_inverse_entity", "9.2.1.3"),
    ("check_inverse_inverse", "9.2.1.3"),
    ("check_local_type", "9.5.4"),
    ("check_parameter_type", "9.5.3"),
    ("check_schema_iface_resource_duplicate", "11.1, 11.2"),
    ("check_schema_interface_redundant", "11.1, 11.2"),
    ("check_select_extended_type", "8.4.2"),
    ("check_select_named_type", "8.4.2"),
    ("check_self_schema_reference", "10.1, 10.2"),
    ("check_string_no_attribute", "12.7.3"),
    ("check_string_no_entity", "12.7.1, 12.7.2"),
    ("check_string_no_schema", "12.7.2"),
    ("check_string_reference", "12.7.1, 12.7.2, 12.7.3"),
    ("check_subtype_cycle", "9.2.3.1, 9.2.3.2"),
    ("check_subtype_ref", "9.2.3.1"),
    ("check_subtypeof_invalid", "9.2.3.1"),
    ("check_supertype_ref", "9.2.3.2, 9.2.5"),
    ("check_unique_name_pattern", "9.2.2.1"),
    ("check_unresolved_ref", "10.2, 12.7.1"),
    ("check_where_name_pattern", "9.2.2.2, 9.6"),
    ("qualified_attrib_attr_not_found", "12.7.4"),
    ("qualified_attrib_group_not_ancestor", "12.7.4"),
    ("qualified_attrib_group_not_found", "12.7.4"),
];

fn clause_in_message_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\((\d+(?:\.\d+)*(?:,\s*\d+(?:\.\d+)*)*)\)").expect("clause pattern")
    })
}

fn whitespace_after_comma_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r",\s*").expect("comma pattern"))
}

// ---------------------------------------------------------------------
// Canonical JSON / digest / summary / clauses
// ---------------------------------------------------------------------

/// Recursively sorts every object's keys (`Expressir::Receipt.canonicalize`).
pub fn canonicalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, &Value> = map.iter().collect();
            let mut out = Map::with_capacity(sorted.len());
            for (key, item) in sorted {
                out.insert(key.clone(), canonicalize(item));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize).collect()),
        other => other.clone(),
    }
}

/// The canonical JSON string (`Expressir::Receipt.generate`): sorted
/// keys, UTF-8, compact separators.
pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(&canonicalize(value)).unwrap_or_default()
}

/// Parses JSON text and canonicalizes it.
pub fn canonical_json_text(text: &str) -> Result<String, String> {
    let value: Value = serde_json::from_str(text).map_err(|err| format!("json: {err}"))?;
    Ok(canonical_json(&value))
}

/// SHA-256 hex of the canonical JSON (`ValidationReceipt.digest_for`).
pub fn digest_for(value: &Value) -> String {
    crate::compiled_set::sha256_hex(canonical_json(value).as_bytes())
}

/// Parses JSON text and digests its canonical form.
pub fn digest_for_text(text: &str) -> Result<String, String> {
    let value: Value = serde_json::from_str(text).map_err(|err| format!("json: {err}"))?;
    Ok(digest_for(&value))
}

/// The receipt summary counts (`ValidationReceipt.summarize`).
pub fn summarize(findings: &Value) -> Result<Value, String> {
    let list = findings
        .as_array()
        .ok_or_else(|| "findings must be a JSON array".to_string())?;
    let errors = list
        .iter()
        .filter(|f| f.get("severity").and_then(Value::as_str) == Some("error"))
        .count();
    let warnings = list
        .iter()
        .filter(|f| f.get("severity").and_then(Value::as_str) == Some("warning"))
        .count();
    let notes = list.len() - errors - warnings;
    let mut summary = Map::new();
    summary.insert("errors".into(), json!(errors));
    summary.insert("warnings".into(), json!(warnings));
    summary.insert("notes".into(), json!(notes));
    summary.insert("total".into(), json!(list.len()));
    summary.insert("ok".into(), json!(errors == 0));
    Ok(Value::Object(summary))
}

/// The clause citation for a checker note (`ValidationReceipt::Clauses.for`):
/// the operator-domain note carries its clause in the message; the
/// other ids resolve through [`CLAUSE_CITATIONS`].
pub fn clause_for(id: &str, message: &str) -> Option<String> {
    if id == "check_expr_operand_domain" {
        if let Some(caps) = clause_in_message_regex().captures(message) {
            if let Some(m) = caps.get(1) {
                return Some(
                    whitespace_after_comma_regex()
                        .replace_all(m.as_str(), ", ")
                        .into_owned(),
                );
            }
        }
    }
    CLAUSE_CITATIONS
        .iter()
        .find(|(note_id, _)| *note_id == id)
        .map(|(_, clause)| (*clause).to_string())
}

/// The ruby `Dialect.normalize(value).to_s` for the receipt `dialect`
/// field: `None` stays `None` (no edition gating); otherwise the
/// normalized ISO 10303-11 label (`10303-11:1994` / `10303-11:2004`).
/// An unrecognized value yields the ruby `InvalidOptionError` message.
pub fn normalize_dialect(dialect: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = dialect else {
        return Ok(None);
    };
    for entry in ["10303-11:1994", "10303-11:2004"] {
        if entry == value || entry.ends_with(&format!(":{value}")) {
            return Ok(Some(entry.to_string()));
        }
    }
    Err(format!(
        "Invalid value '{value}' for dialect. Valid options: 10303-11:1994, 10303-11:2004"
    ))
}

/// The short dialect token the core checker expects (`1994` for the
/// 1994 edition; any other non-null value for the 2004 edition).
fn core_dialect(label: &str) -> &'static str {
    if label == "10303-11:1994" {
        "1994"
    } else {
        "2004"
    }
}

// ---------------------------------------------------------------------
// Path helpers (ruby ValidationReceipt.display_path)
// ---------------------------------------------------------------------

fn expand_path(path: &str, base: Option<&str>) -> String {
    let is_abs = path.starts_with('/') || has_windows_drive(path);
    let joined = if is_abs {
        path.to_string()
    } else {
        let prefix = base.unwrap_or("").replace('\\', "/");
        if prefix.is_empty() {
            path.to_string()
        } else if prefix.ends_with('/') {
            format!("{prefix}{path}")
        } else {
            format!("{prefix}/{path}")
        }
    };
    normalize_components(&joined)
}

fn has_windows_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

fn normalize_components(path: &str) -> String {
    let slash = path.replace('\\', "/");
    let (prefix, rest) = if let Some(rest) = slash.strip_prefix('/') {
        ("/".to_string(), rest)
    } else if has_windows_drive(&slash) {
        (slash[..3].to_string(), &slash[3..])
    } else {
        (String::new(), slash.as_str())
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if prefix.is_empty() {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let mut out = prefix;
    out.push_str(&parts.join("/"));
    if out.is_empty() {
        ".".to_string()
    } else {
        out
    }
}

/// The ruby `ValidationReceipt.display_path`: relative to `cwd` (the
/// process working directory in ruby) when under it, otherwise the
/// absolute path; backslashes normalized to slashes. With no `cwd`
/// the path is returned slash-normalized.
fn display_path(path: &str, cwd: Option<&str>) -> String {
    let Some(cwd) = cwd.filter(|c| !c.is_empty()) else {
        if path.starts_with('/') || has_windows_drive(path) {
            return normalize_components(path).replace('\\', "/");
        }
        return path.replace('\\', "/");
    };
    let base = expand_path(cwd, None);
    let expanded = expand_path(path, Some(&base));
    let prefix = if base.ends_with('/') {
        base.clone()
    } else {
        format!("{base}/")
    };
    let relative = expanded
        .strip_prefix(&prefix)
        .map(str::to_string)
        .unwrap_or(expanded);
    relative.replace('\\', "/")
}

/// Public wrapper over the receipt display-path normalization
/// (`ValidationReceipt.display_path`) for native callers assembling
/// file input from disk.
pub fn display_path_for(path: &str, cwd: Option<&str>) -> String {
    display_path(path, cwd)
}

// ---------------------------------------------------------------------
// File-level receipt building
// ---------------------------------------------------------------------

/// One input file: its recorded path and source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptFile {
    pub path: String,
    pub source: String,
}

/// Receipt build options (the `expr_receipt_build` input object).
#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub files: Vec<ReceiptFile>,
    pub dialect: Option<String>,
    pub tool_version: Option<String>,
    pub grammar_digest: Option<String>,
    pub generated_at: Option<String>,
}

fn parse_file_entries(value: Option<&Value>) -> Result<Vec<ReceiptFile>, String> {
    let mut files = Vec::new();
    match value {
        None | Some(Value::Null) => {}
        Some(Value::Array(entries)) => {
            for entry in entries {
                let path = entry
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "file entry must carry a string path".to_string())?;
                let source = entry
                    .get("source")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("file entry '{path}' must carry a string source"))?;
                files.push(ReceiptFile {
                    path: path.to_string(),
                    source: source.to_string(),
                });
            }
        }
        Some(Value::Object(by_path)) => {
            for (path, source) in by_path {
                let source = source
                    .as_str()
                    .ok_or_else(|| format!("file '{path}' must map to a source string"))?;
                files.push(ReceiptFile {
                    path: path.clone(),
                    source: source.to_string(),
                });
            }
        }
        Some(_) => return Err("files must be a JSON array or object".to_string()),
    }
    Ok(files)
}

/// Parse the build input JSON:
/// `{files: [{path, source}] | {path: source}, dialect?, tool_version?,
/// grammar_digest?, generated_at?}`.
pub fn parse_build_input(input: &Value) -> Result<BuildOptions, String> {
    let Value::Object(map) = input else {
        return Err("receipt build input must be a JSON object".to_string());
    };
    let files = parse_file_entries(map.get("files"))?;
    let dialect = match map.get("dialect") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err("dialect must be a string or null".to_string()),
    };
    let tool_version = optional_string(map, "tool_version")?;
    let grammar_digest = optional_string(map, "grammar_digest")?;
    let generated_at = optional_string(map, "generated_at")?;
    Ok(BuildOptions {
        files,
        dialect,
        tool_version,
        grammar_digest,
        generated_at,
    })
}

fn optional_string(map: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a string or null")),
    }
}

fn line_offsets(bytes: &str) -> Vec<usize> {
    let mut offsets = vec![0usize];
    for (i, b) in bytes.bytes().enumerate() {
        if b == b'\n' {
            offsets.push(i + 1);
        }
    }
    offsets
}

fn line_number(offsets: &[usize], pos: usize) -> usize {
    if pos == 0 {
        return 1;
    }
    offsets.partition_point(|&start| start <= pos)
}

/// 1-based (line, byte column) of a source offset — the ruby
/// `ValidationReceipt::Analyzer#location_for`.
fn location_for_bytes(bytes: &str, offset: i64) -> Option<(u64, u64)> {
    if offset < 0 {
        return None;
    }
    let offset = offset as usize;
    let offsets = line_offsets(bytes);
    let line = line_number(&offsets, offset);
    let start = offsets.get(line - 1).copied().unwrap_or(0);
    Some((line as u64, (offset - start + 1) as u64))
}

/// Schema pointers of the repository wire in schema order.
fn schema_pointers(wire: &Value) -> Vec<String> {
    let mut ptrs = Vec::new();
    if let Some(files) = wire.get("files").and_then(Value::as_array) {
        for (i, file) in files.iter().enumerate() {
            let count = file
                .get("schemas")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            for j in 0..count {
                ptrs.push(format!("/files/{i}/schemas/{j}"));
            }
        }
    } else if let Some(schemas) = wire.get("schemas").and_then(Value::as_array) {
        for j in 0..schemas.len() {
            ptrs.push(format!("/schemas/{j}"));
        }
    }
    ptrs
}

/// The enclosing schema pointer of a node pointer: the schema pointer
/// that prefixes it (the ruby `enclosing_schema` parent walk).
fn enclosing_schema_ptr<'a>(node_ptr: &str, schema_ptrs: &'a [String]) -> Option<&'a str> {
    schema_ptrs
        .iter()
        .filter(|schema| {
            node_ptr == schema.as_str()
                || node_ptr
                    .strip_prefix(schema.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|schema| schema.len())
        .map(String::as_str)
}

/// Normalizes files: dedupe by path and sort by recorded path — the
/// ruby `Builder#normalize_inputs` (which dedupes by expanded path and
/// sorts by display path).
fn normalize_files(files: &[ReceiptFile]) -> Vec<ReceiptFile> {
    let mut by_path: BTreeMap<String, String> = BTreeMap::new();
    for file in files {
        by_path
            .entry(file.path.clone())
            .or_insert_with(|| file.source.clone());
    }
    by_path
        .into_iter()
        .map(|(path, source)| ReceiptFile { path, source })
        .collect()
}

/// Parses the files into a repository wire (`_class` Repository with
/// the per-file ExpFile wires); parse failures collect the recorded
/// paths in pair order, like ruby `Parser.from_files`.
fn parse_repository_wire(files: &[ReceiptFile]) -> Result<Value, String> {
    let mut wires = Vec::with_capacity(files.len());
    let mut failed: Vec<String> = Vec::new();
    for file in files {
        match crate::ParsedTree::parse(&file.source) {
            Ok(tree) => match tree.to_model_json(&file.path) {
                Ok(wire) => wires.push(wire),
                Err(_) => failed.push(file.path.clone()),
            },
            Err(_) => failed.push(file.path.clone()),
        }
    }
    if !failed.is_empty() {
        return Err(format!(
            "{} file(s) failed to parse: {}",
            failed.len(),
            failed.join(", ")
        ));
    }
    let mut map = Map::new();
    map.insert("_class".into(), json!("Expressir::Model::Repository"));
    map.insert("files".into(), Value::Array(wires));
    Ok(Value::Object(map))
}

/// One sorted finding plus its sort keys.
struct ReceiptFinding {
    path: String,
    line: u64,
    column: u64,
    id: String,
    severity: String,
    schema: String,
    message: String,
    value: Value,
}

/// Resolves the findings of a checker run over a repository wire,
/// mirroring `ValidationReceipt::Analyzer`.
struct Analyzer<'a> {
    files: &'a [ReceiptFile],
    wire: &'a Value,
    schema_ptrs: Vec<String>,
    schema_index: BTreeMap<String, Vec<String>>,
}

impl<'a> Analyzer<'a> {
    fn new(files: &'a [ReceiptFile], wire: &'a Value) -> Self {
        let schema_ptrs = schema_pointers(wire);
        let mut schema_index: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for ptr in &schema_ptrs {
            let Some(schema) = wire.pointer(ptr) else {
                continue;
            };
            let id = schema.get("id").and_then(Value::as_str).unwrap_or("");
            let file = schema.get("file").and_then(Value::as_str).unwrap_or("");
            if id.is_empty() || file.is_empty() {
                continue;
            }
            let entry = schema_index.entry(id.to_lowercase()).or_default();
            if !entry.contains(&file.to_string()) {
                entry.push(file.to_string());
            }
        }
        for recorded in schema_index.values_mut() {
            recorded.sort();
        }
        Self {
            files,
            wire,
            schema_ptrs,
            schema_index,
        }
    }

    fn source_for(&self, read_path: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|file| file.path == read_path)
            .map(|file| file.source.as_str())
    }

    fn findings(&self, notes: &[crate::checker::CheckerNote]) -> Vec<ReceiptFinding> {
        let mut findings: Vec<ReceiptFinding> =
            notes.iter().map(|note| self.finding_entry(note)).collect();
        findings.sort_by(|a, b| {
            (
                &a.path,
                a.line,
                a.column,
                &a.id,
                &a.severity,
                &a.schema,
                &a.message,
            )
                .cmp(&(
                    &b.path,
                    b.line,
                    b.column,
                    &b.id,
                    &b.severity,
                    &b.schema,
                    &b.message,
                ))
        });
        findings
    }

    fn finding_entry(&self, note: &crate::checker::CheckerNote) -> ReceiptFinding {
        let node = note.node.as_deref();
        let (read_path, path) = self.resolve_note_file(note, node);
        let line_col = node.and_then(|ptr| {
            let node_value = self.wire.pointer(ptr)?;
            let offset = node_value.get("source_offset")?.as_i64()?;
            let bytes = read_path.as_deref().and_then(|p| self.source_for(p))?;
            location_for_bytes(bytes, offset)
        });
        let clause = clause_for(&note.id, &note.message);
        let mut entry = Map::new();
        entry.insert("id".into(), json!(note.id));
        entry.insert("severity".into(), json!(note.severity));
        entry.insert("schema".into(), json!(note.schema));
        entry.insert("message".into(), json!(note.message));
        entry.insert("path".into(), json!(path));
        if let Some(clause) = &clause {
            entry.insert("clause".into(), json!(clause));
        }
        if let Some((line, column)) = line_col {
            entry.insert("line".into(), json!(line));
            entry.insert("column".into(), json!(column));
        }
        ReceiptFinding {
            path: path.clone().unwrap_or_default(),
            line: line_col.map(|(l, _)| l).unwrap_or(0),
            column: line_col.map(|(_, c)| c).unwrap_or(0),
            id: note.id.clone(),
            severity: note.severity.to_string(),
            schema: note.schema.clone().unwrap_or_default(),
            message: note.message.clone(),
            value: Value::Object(entry),
        }
    }

    fn resolve_note_file(
        &self,
        note: &crate::checker::CheckerNote,
        node: Option<&str>,
    ) -> (Option<String>, Option<String>) {
        if let Some(node_ptr) = node {
            if let Some(schema_ptr) = enclosing_schema_ptr(node_ptr, &self.schema_ptrs) {
                if let Some(file) = self
                    .wire
                    .pointer(schema_ptr)
                    .and_then(|schema| schema.get("file"))
                    .and_then(Value::as_str)
                    .filter(|f| !f.is_empty())
                {
                    let read_path = if self.source_for(file).is_some() {
                        file.to_string()
                    } else {
                        display_path(&expand_path(file, None), None)
                    };
                    return (Some(file.to_string()), Some(read_path));
                }
            }
        }
        if let Some(schema_id) = note.schema.as_deref() {
            if let Some(recorded) = self
                .schema_index
                .get(&schema_id.to_lowercase())
                .and_then(|list| list.first())
            {
                return (Some(recorded.clone()), Some(recorded.clone()));
            }
        }
        if self.files.len() == 1 {
            let only = self.files[0].path.clone();
            return (Some(only.clone()), Some(only));
        }
        (None, None)
    }

    fn findings_value(&self, notes: &[crate::checker::CheckerNote]) -> Value {
        Value::Array(
            self.findings(notes)
                .into_iter()
                .map(|finding| finding.value)
                .collect(),
        )
    }
}

/// Builds one receipt hash (`ValidationReceipt::Builder#build`) over
/// the input; the value excludes the optional signature.
pub fn build_receipt(input: &Value) -> Result<Value, String> {
    let options = parse_build_input(input)?;
    if options.files.is_empty() {
        return Err("at least one EXPRESS file is required".to_string());
    }
    let dialect = normalize_dialect(options.dialect.as_deref())?;
    let core_dialect = dialect.as_deref().map(core_dialect);

    let files = normalize_files(&options.files);
    let mut wire = parse_repository_wire(&files)?;
    let notes = crate::checker::check(&mut wire, core_dialect);
    // Findings resolve their enclosing schema against the RESOLVED wire
    // (the resolver only fills base_path; the offsets are unchanged).
    let analyzer = Analyzer::new(&files, &wire);
    let findings = analyzer.findings_value(&notes);
    let summary = summarize(&findings)?;

    let file_entries: Vec<Value> = files
        .iter()
        .map(|file| {
            let bytes = file.source.as_bytes();
            let mut entry = Map::new();
            entry.insert("path".into(), json!(file.path));
            entry.insert(
                "sha256".into(),
                json!(crate::compiled_set::sha256_hex(bytes)),
            );
            entry.insert("bytes".into(), json!(bytes.len()));
            Value::Object(entry)
        })
        .collect();

    let tool_version = options
        .tool_version
        .clone()
        .unwrap_or_else(|| crate::VERSION.to_string());
    let grammar_digest = options
        .grammar_digest
        .clone()
        .unwrap_or_else(crate::grammar_digest);

    let mut tool = Map::new();
    tool.insert("name".into(), json!(TOOL_NAME));
    tool.insert("version".into(), json!(tool_version));

    let mut payload = Map::new();
    payload.insert("receipt_version".into(), json!(RECEIPT_VERSION));
    payload.insert("canonicalization".into(), json!(CANONICALIZATION));
    payload.insert("tool".into(), Value::Object(tool));
    payload.insert("grammar_digest".into(), json!(grammar_digest));
    payload.insert(
        "dialect".into(),
        dialect.map(Value::String).unwrap_or(Value::Null),
    );
    payload.insert("files".into(), Value::Array(file_entries));
    payload.insert("findings".into(), findings);
    payload.insert("summary".into(), summary);
    if let Some(generated_at) = &options.generated_at {
        payload.insert("generated_at".into(), json!(generated_at));
    }

    let value = Value::Object(payload);
    let digest = digest_for(&value);
    if let Value::Object(mut map) = value {
        map.insert("receipt_digest".into(), json!(digest));
        Ok(Value::Object(map))
    } else {
        unreachable!()
    }
}

/// [`build_receipt`] serialized as canonical JSON.
pub fn build_receipt_json(input_json: &str) -> Result<String, String> {
    let input: Value =
        serde_json::from_str(input_json).map_err(|err| format!("input json: {err}"))?;
    Ok(canonical_json(&build_receipt(&input)?))
}

// ---------------------------------------------------------------------
// Signing boundary and verification
// ---------------------------------------------------------------------

fn receipt_object(receipt: &Value) -> Result<&Map<String, Value>, String> {
    receipt
        .as_object()
        .ok_or_else(|| "receipt must be a JSON object".to_string())
}

fn without_keys(receipt: &Map<String, Value>, skip: &[&str]) -> Value {
    let mut kept = Map::new();
    for (key, value) in receipt {
        if skip.contains(&key.as_str()) {
            continue;
        }
        kept.insert(key.clone(), value.clone());
    }
    Value::Object(kept)
}

/// The exact canonical bytes the Ed25519 signature covers: the
/// canonical receipt without `signature` (including `receipt_digest`).
pub fn signature_bytes(receipt: &Value) -> Result<String, String> {
    let map = receipt_object(receipt)?;
    Ok(canonical_json(&without_keys(map, &["signature"])))
}

/// Attaches a signature `{alg, value}` (base64) and returns the signed
/// receipt as canonical JSON (`ValidationReceipt::Builder#sign_payload`
/// output).
pub fn attach_signature_json(receipt_json: &str, alg: &str, value: &str) -> Result<String, String> {
    let receipt: Value =
        serde_json::from_str(receipt_json).map_err(|err| format!("receipt json: {err}"))?;
    let mut map = receipt_object(&receipt)?.clone();
    let mut signature = Map::new();
    signature.insert("alg".into(), json!(alg));
    signature.insert("value".into(), json!(value));
    map.insert("signature".into(), Value::Object(signature));
    Ok(canonical_json(&Value::Object(map)))
}

/// Verification options (the `expr_receipt_verify` options object).
#[derive(Debug, Clone, Default)]
pub struct VerifyOptions {
    /// Current file sources `{path, source}` — the current counterparts
    /// of the recorded files (ruby `files:` overrides / on-disk files).
    pub files: Vec<ReceiptFile>,
    /// Require a signature to be present (ruby `--verify-signature`).
    pub verify_signature: bool,
    /// The host's Ed25519 verdict over [`signature_bytes`]: `Some(true)`
    /// → `verified`, `Some(false)` → `invalid`. `None` behaves like
    /// ruby's no-key path (`missing_key`).
    pub signature_valid: Option<bool>,
    /// Directory the current/recorded paths are displayed against
    /// (the ruby `Dir.pwd`).
    pub cwd: Option<String>,
}

/// Parse the verify options JSON: `{files?: [{path, source}] | {path:
/// source}, verify_signature?: bool, signature_valid?: bool, cwd?:
/// string}`.
pub fn parse_verify_options(options: &Value) -> Result<VerifyOptions, String> {
    let Value::Object(map) = options else {
        return Err("receipt verify options must be a JSON object".to_string());
    };
    let files = parse_file_entries(map.get("files"))?;
    let verify_signature = map
        .get("verify_signature")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let signature_valid = map.get("signature_valid").and_then(Value::as_bool);
    let cwd = map.get("cwd").and_then(Value::as_str).map(str::to_string);
    Ok(VerifyOptions {
        files,
        verify_signature,
        signature_valid,
        cwd,
    })
}

fn ruby_inspect_string(value: Option<&str>) -> String {
    match value {
        Some(s) => format!("\"{s}\""),
        None => "nil".to_string(),
    }
}

struct Verifier<'a> {
    receipt: &'a Value,
    options: &'a VerifyOptions,
    errors: Vec<String>,
}

fn base64_valid(value: &str) -> bool {
    if !value.is_ascii() {
        return false;
    }
    let bytes = value.as_bytes();
    if bytes.len() % 4 != 0 {
        return false;
    }
    let mut seen_pad = false;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'=' {
            seen_pad = true;
            if i < bytes.len() - 2 {
                return false;
            }
        } else {
            if seen_pad {
                return false;
            }
            if !(b.is_ascii_alphanumeric() || b == b'+' || b == b'/') {
                return false;
            }
        }
    }
    true
}

fn failure(message: &str) -> Value {
    let mut result = Map::new();
    result.insert("verified".into(), json!(false));
    result.insert("checks".into(), Value::Object(Map::new()));
    result.insert("errors".into(), json!([message]));
    Value::Object(result)
}

impl<'a> Verifier<'a> {
    fn verify(&mut self) -> Value {
        let map = match self.receipt.as_object() {
            Some(map) => map,
            None => return failure("receipt must be a JSON object"),
        };
        let mut checks = Map::new();
        self.check_version();
        let digest_status = self.verify_digest(map);
        checks.insert("receipt_digest".into(), json!(digest_status));
        let signature_status = self.verify_signature(map);
        checks.insert("signature".into(), json!(signature_status));
        let (file_results, pairs) = self.verify_files(map);
        checks.insert("files".into(), Value::Array(file_results));
        let (findings_status, summary_status) = self.verify_findings(map, &pairs);
        checks.insert("findings".into(), json!(findings_status));
        checks.insert("summary".into(), json!(summary_status));
        let mut result = Map::new();
        result.insert("verified".into(), json!(self.errors.is_empty()));
        result.insert("checks".into(), Value::Object(checks));
        result.insert("errors".into(), json!(self.errors));
        Value::Object(result)
    }

    fn check_version(&mut self) {
        match self.receipt.get("receipt_version") {
            None | Some(Value::Null) => self.errors.push("receipt_version is missing".into()),
            Some(v) if v.as_u64() == Some(RECEIPT_VERSION) => {}
            Some(v) => {
                let shown = match v {
                    Value::Number(n) => n.to_string(),
                    Value::String(s) => format!("\"{s}\""),
                    other => other.to_string(),
                };
                self.errors.push(format!(
                    "unsupported receipt_version {shown} (expected {RECEIPT_VERSION})"
                ));
            }
        }
    }

    fn verify_digest(&mut self, map: &Map<String, Value>) -> &'static str {
        let recorded = map.get("receipt_digest").and_then(Value::as_str);
        let Some(recorded) = recorded.filter(|s| !s.is_empty()) else {
            self.errors.push("receipt_digest is missing".into());
            return "missing";
        };
        let payload = without_keys(map, &["receipt_digest", "signature"]);
        let recomputed = digest_for(&payload);
        if recorded == recomputed {
            return "ok";
        }
        self.errors.push(format!(
            "receipt_digest mismatch (receipt content was modified): recorded {recorded}, recomputed {recomputed}"
        ));
        "mismatch"
    }

    fn verify_signature(&mut self, map: &Map<String, Value>) -> &'static str {
        let Some(signature) = map.get("signature") else {
            return self.verify_unsigned();
        };
        if signature.is_null() {
            return self.verify_unsigned();
        }
        let Some(signature_obj) = signature.as_object() else {
            self.errors.push("receipt signature is malformed".into());
            return "invalid";
        };
        let Some(signature_valid) = self.options.signature_valid else {
            self.errors
                .push("receipt is signed; provide --key to verify the signature".into());
            return "missing_key";
        };
        let alg = match signature_obj.get("alg") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        if alg != SIGNATURE_ALG {
            self.errors
                .push(format!("unsupported signature algorithm '{alg}'"));
            return "unsupported";
        }
        let value = match signature_obj.get("value").and_then(Value::as_str) {
            Some(value) => value,
            None => {
                self.errors
                    .push("receipt signature value is missing".into());
                return "invalid";
            }
        };
        if !base64_valid(value) {
            self.errors
                .push("receipt signature is not valid base64: invalid base64".into());
            return "invalid";
        }
        if signature_valid {
            "verified"
        } else {
            self.errors.push(
                "signature verification failed: receipt content or signature was modified".into(),
            );
            "invalid"
        }
    }

    fn verify_unsigned(&mut self) -> &'static str {
        if !self.options.verify_signature {
            return "unsigned";
        }
        self.errors
            .push("receipt is not signed (--verify-signature requires a signature)".into());
        "unsigned"
    }

    fn verify_files(&mut self, map: &Map<String, Value>) -> (Vec<Value>, Vec<(String, String)>) {
        let records = match map.get("files") {
            Some(Value::Array(records)) => records,
            _ => {
                self.errors.push("receipt has no files list".into());
                return (Vec::new(), Vec::new());
            }
        };
        if records.is_empty() {
            self.errors.push("receipt lists no files".into());
            return (Vec::new(), Vec::new());
        }
        let current = self.resolve_current_paths(records);
        let mut results = Vec::with_capacity(records.len());
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (index, record) in records.iter().enumerate() {
            let recorded_path = record.get("path").and_then(Value::as_str);
            let expected = record.get("sha256").and_then(Value::as_str);
            let current_path = current[index].as_deref();
            let matched = current_path.and_then(|path| {
                self.options
                    .files
                    .iter()
                    .find(|file| file.path == path)
                    .map(|file| (path.to_string(), file.source.clone()))
            });
            match matched {
                Some((path, source)) => {
                    let actual = crate::compiled_set::sha256_hex(source.as_bytes());
                    let status = if expected == Some(actual.as_str()) {
                        "ok"
                    } else {
                        self.errors.push(format!(
                            "file digest mismatch for {}: expected {}, got {actual}",
                            recorded_path.unwrap_or(""),
                            ruby_inspect_string(expected)
                        ));
                        "mismatch"
                    };
                    let mut entry = Map::new();
                    entry.insert("path".into(), json!(recorded_path));
                    entry.insert(
                        "current_path".into(),
                        json!(display_path(&path, self.options.cwd.as_deref())),
                    );
                    entry.insert("status".into(), json!(status));
                    entry.insert("expected_sha256".into(), json!(expected));
                    entry.insert("actual_sha256".into(), json!(actual));
                    results.push(Value::Object(entry));
                    let recorded = recorded_path.unwrap_or(&path).to_string();
                    pairs.push((recorded, source));
                }
                None => {
                    self.errors.push(format!(
                        "file missing: {}",
                        recorded_path.unwrap_or(current_path.unwrap_or(""))
                    ));
                    let mut entry = Map::new();
                    entry.insert("path".into(), json!(recorded_path));
                    entry.insert(
                        "current_path".into(),
                        json!(current_path.map(|p| display_path(p, self.options.cwd.as_deref()))),
                    );
                    entry.insert("status".into(), json!("missing"));
                    entry.insert("expected_sha256".into(), json!(expected));
                    entry.insert("actual_sha256".into(), Value::Null);
                    results.push(Value::Object(entry));
                }
            }
        }
        (results, pairs)
    }

    fn resolve_current_paths(&self, records: &[Value]) -> Vec<Option<String>> {
        let overrides: Vec<String> = self
            .options
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        let record_paths: Vec<Option<String>> = records
            .iter()
            .map(|r| r.get("path").and_then(Value::as_str).map(str::to_string))
            .collect();
        let mapped = if overrides.is_empty() {
            BTreeMap::new()
        } else {
            match_overrides(&record_paths, &overrides)
        };
        record_paths
            .iter()
            .enumerate()
            .map(|(index, recorded)| {
                if let Some(override_path) = mapped.get(&index) {
                    return Some(override_path.clone());
                }
                recorded.as_deref().and_then(|path| {
                    if path.is_empty() {
                        None
                    } else {
                        Some(display_path(path, self.options.cwd.as_deref()))
                    }
                })
            })
            .collect()
    }

    fn verify_findings(
        &mut self,
        map: &Map<String, Value>,
        pairs: &[(String, String)],
    ) -> (&'static str, &'static str) {
        if pairs.is_empty() {
            return ("skipped", "skipped");
        }
        let files: Vec<ReceiptFile> = pairs
            .iter()
            .map(|(path, source)| ReceiptFile {
                path: path.clone(),
                source: source.clone(),
            })
            .collect();
        let dialect_raw = map.get("dialect").and_then(Value::as_str);
        let dialect_label = match normalize_dialect(dialect_raw) {
            Ok(label) => label,
            Err(err) => {
                self.errors.push(format!("re-run validation failed: {err}"));
                return ("error", "skipped");
            }
        };
        let core_dialect = dialect_label.as_deref().map(core_dialect);
        let generated = match Self::regenerate(&files, core_dialect) {
            Ok(value) => value,
            Err(err) => {
                self.errors.push(format!("re-run validation failed: {err}"));
                return ("error", "skipped");
            }
        };
        let Some(recorded) = map.get("findings").filter(|v| v.is_array()) else {
            self.errors
                .push("receipt findings list is malformed".into());
            return ("mismatch", "skipped");
        };
        let findings_status = self.compare_lists("findings", recorded, &generated);
        let generated_summary = summarize(&generated).unwrap_or(Value::Null);
        let recorded_summary = map.get("summary").cloned().unwrap_or(Value::Null);
        let summary_status = self.compare_lists("summary", &recorded_summary, &generated_summary);
        (findings_status, summary_status)
    }

    fn regenerate(files: &[ReceiptFile], core_dialect: Option<&str>) -> Result<Value, String> {
        let mut wire = parse_repository_wire(files)?;
        let notes = crate::checker::check(&mut wire, core_dialect);
        let analyzer = Analyzer::new(files, &wire);
        Ok(analyzer.findings_value(&notes))
    }

    fn compare_lists(&mut self, label: &str, recorded: &Value, generated: &Value) -> &'static str {
        if recorded == generated {
            return "match";
        }
        let detail = match (recorded.as_array(), generated.as_array()) {
            (Some(recorded), Some(generated)) => format!(
                "receipt has {} item(s), re-run produced {}",
                recorded.len(),
                generated.len()
            ),
            _ => format!(
                "receipt has {}, re-run produced {}",
                serde_json::to_string(recorded).unwrap_or_default(),
                serde_json::to_string(generated).unwrap_or_default()
            ),
        };
        self.errors.push(format!("{label} mismatch: {detail}"));
        "mismatch"
    }
}

/// Matches current file overrides to recorded paths the ruby way:
/// basenames (unique when the counts differ), then recorded order.
fn match_overrides(
    record_paths: &[Option<String>],
    overrides: &[String],
) -> BTreeMap<usize, String> {
    let mut mapping = BTreeMap::new();
    let mut used = vec![false; overrides.len()];
    let unique_only = overrides.len() != record_paths.len();
    for (index, recorded) in record_paths.iter().enumerate() {
        let Some(recorded) = recorded else {
            continue;
        };
        let base = basename(recorded);
        let candidates: Vec<usize> = overrides
            .iter()
            .enumerate()
            .filter(|(j, path)| !used[*j] && basename(path) == base)
            .map(|(j, _)| j)
            .collect();
        if unique_only && candidates.len() != 1 {
            continue;
        }
        if let Some(&first) = candidates.first() {
            mapping.insert(index, overrides[first].clone());
            used[first] = true;
        }
    }
    if !unique_only {
        let mut remaining: Vec<usize> = (0..overrides.len()).filter(|j| !used[*j]).collect();
        remaining.reverse();
        for index in 0..record_paths.len() {
            if mapping.contains_key(&index) {
                continue;
            }
            if let Some(j) = remaining.pop() {
                mapping.insert(index, overrides[j].clone());
            }
        }
    }
    mapping
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Verifies a parsed receipt against the current file sources and
/// options — the ruby `ValidationReceipt::Verifier#verify` minus the
/// Ed25519 cryptography (host-supplied via `signature_valid`).
pub fn verify_receipt(receipt: &Value, options: &VerifyOptions) -> Value {
    if !receipt.is_object() {
        return failure("receipt must be a JSON object");
    }
    let mut verifier = Verifier {
        receipt,
        options,
        errors: Vec::new(),
    };
    verifier.verify()
}

/// Parses receipt JSON text and verifies it (`ValidationReceipt.verify_json`);
/// returns the verification report as canonical JSON.
pub fn verify_receipt_json(
    receipt_json: &str,
    options_json: Option<&str>,
) -> Result<String, String> {
    let receipt: Value =
        serde_json::from_str(receipt_json).map_err(|err| format!("invalid receipt JSON: {err}"))?;
    let options = match options_json.filter(|t| !t.trim().is_empty()) {
        Some(text) => {
            let value: Value =
                serde_json::from_str(text).map_err(|err| format!("options json: {err}"))?;
            parse_verify_options(&value)?
        }
        None => VerifyOptions::default(),
    };
    Ok(canonical_json(&verify_receipt(&receipt, &options)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_sorts_recursively() {
        let value = json!({"b": 1, "a": {"z": [3, {"y": 1, "x": 2}]}});
        assert_eq!(
            canonical_json(&value),
            r#"{"a":{"z":[3,{"x":2,"y":1}]},"b":1}"#
        );
    }

    #[test]
    fn digest_is_sha256_of_canonical_json() {
        let value = json!({"b": 2, "a": 1});
        assert_eq!(
            digest_for(&value),
            crate::compiled_set::sha256_hex(br#"{"a":1,"b":2}"#)
        );
    }

    #[test]
    fn summarize_counts_severities() {
        let summary = summarize(&json!([
            {"severity": "error"},
            {"severity": "warning"},
            {"severity": "note"}
        ]))
        .unwrap();
        assert_eq!(
            summary,
            json!({"errors": 1, "warnings": 1, "notes": 1, "total": 3, "ok": false})
        );
    }

    #[test]
    fn clauses_cover_the_catalog() {
        assert_eq!(CLAUSE_CITATIONS.len(), 42);
        assert_eq!(
            clause_for("check_unresolved_ref", "").as_deref(),
            Some("10.2, 12.7.1")
        );
        assert_eq!(
            clause_for(
                "check_expr_operand_domain",
                "indexing requires an aggregate operand (12.6.1, 12.3.1, 12.5.1) (string)"
            )
            .as_deref(),
            Some("12.6.1, 12.3.1, 12.5.1")
        );
        assert_eq!(
            clause_for("check_expr_operand_domain", "plain").as_deref(),
            Some("12")
        );
    }
}
