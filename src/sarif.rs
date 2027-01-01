//! SARIF 2.1.0 report for checker findings (expressir#1102) — a port
//! of the ruby `Expressir::Express::CheckSarif` (`validate check
//! --format sarif`).
//!
//! Renders a checker run as the OASIS SARIF static-analysis
//! interchange document so CI surfaces (GitHub code scanning,
//! `upload-sarif`) can annotate pull requests. The document is
//! deterministic: results sort by location, then rule id and message;
//! rules sort by id; and no wall-clock or host-specific data enters
//! the output.
//!
//! Locations use the file each schema was parsed from (relative to the
//! working directory when inside it) and a region computed from the
//! model wire's source offsets: the offending node when a finding
//! carries one (`"node"` — a JSON pointer into the repository wire or
//! an object `{source_offset, source_length, id}`), otherwise the
//! schema declaration the finding names. Regions are omitted when no
//! source offset or source text is available.

use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const SARIF_VERSION: &str = "2.1.0";
pub const SARIF_SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
pub const TOOL_NAME: &str = "Expressir";
pub const TOOL_URI: &str = "https://github.com/expressir/expressir";
pub const HELP_URI: &str =
    "https://github.com/expressir/expressir/blob/main/docs/_guides/reference/checker.adoc";
pub const DEFAULT_LEVEL: &str = "warning";

/// Bytes searched past a node's source offset for its identifier.
const NAME_WINDOW: usize = 2048;

/// Declaration keywords that may legitimately start at byte 0; the
/// parser reports source_offset=0 for leaf nodes it cannot place, and
/// those must not be treated as the top of the file.
const DECL_KEYWORDS: &[&str] = &[
    "SCHEMA",
    "ENTITY",
    "TYPE",
    "FUNCTION",
    "PROCEDURE",
    "RULE",
    "CONSTANT",
    "VARIABLE",
    "USE",
    "REFERENCE",
    "END_SCHEMA",
    "END_ENTITY",
    "END_TYPE",
    "END_FUNCTION",
    "END_PROCEDURE",
    "END_RULE",
    "END_CONSTANT",
    "END_VARIABLE",
];

/// Rule metadata keyed by Checker note id (the keys match
/// `Expressir::Reference::NoteCatalog.ids`): description and the ISO
/// 10303-11:2004 clause the check enforces (nil for reference-tool
/// conventions with no clause).
pub const RULES: &[(&str, &str, Option<&str>)] = &[
    (
        "check_agg_type",
        "Aggregate attribute bounds are inverted (lower bound exceeds upper bound).",
        Some("8.2"),
    ),
    (
        "check_attrib_name_fun",
        "Entity attribute name shadows a function of the same schema.",
        None,
    ),
    (
        "check_attribute_redeclaration",
        "Redeclared attribute does not name a supertype carrying that attribute.",
        Some("9.2.3.4"),
    ),
    (
        "check_constant_type",
        "Constant type does not resolve to a visible type or entity.",
        Some("9.4"),
    ),
    (
        "check_dialect_2004_only",
        "Declaration is not part of ISO 10303-11:1994.",
        Some("8.4.1, 8.4.2, 9, Annex G"),
    ),
    (
        "check_dialect_deprecated",
        "Inline subtype constraint syntax is deprecated in ISO 10303-11:2004.",
        Some("Annex K"),
    ),
    (
        "check_dialect_mixed",
        "Schema mixes 2004-only declarations with edition-1 inline subtype constraint syntax.",
        Some("8.4.1, 8.4.2, Annex K"),
    ),
    (
        "check_duplicate_declaration",
        "Duplicate declaration of a name in the same schema.",
        Some("10.1"),
    ),
    (
        "check_enumeration_extended_type",
        "Enumeration BASED_ON target does not resolve to a type.",
        Some("8.4.1"),
    ),
    (
        "check_expr_assignment_type",
        "Assigned value is incompatible with the variable's declared type.",
        Some("13.2.1, 12.11"),
    ),
    (
        "check_expr_initializer_type",
        "Initializer is incompatible with the declared type.",
        Some("12.11"),
    ),
    (
        "check_expr_operand_domain",
        "Operand is outside the domain required by the operator or expression.",
        Some("12.1, 12.2, 12.3, 12.4, 12.5, 12.6, 13.5, 13.6"),
    ),
    (
        "check_expr_return",
        "RETURN expression does not match the declared return type, or a procedure returns an expression.",
        Some("13.7, 12.11"),
    ),
    (
        "check_expr_unique_duplicate",
        "Duplicate UNIQUE rule label.",
        Some("9.4"),
    ),
    (
        "check_expr_where_boolean",
        "WHERE rule expression is not logical.",
        Some("9.4"),
    ),
    (
        "check_fun_return_type",
        "Function return type does not resolve to a visible type or entity.",
        Some("9.5.1"),
    ),
    (
        "check_interface_kind_restriction",
        "Interface resource is not a kind the interface clause may import.",
        Some("11.1, 11.2"),
    ),
    (
        "check_inverse_attrib_ref",
        "INVERSE attribute does not name an existing attribute on its target entity.",
        Some("9.2.1.3"),
    ),
    (
        "check_inverse_derive",
        "INVERSE attribute pairs with a DERIVED attribute.",
        Some("9.2.1.3"),
    ),
    (
        "check_inverse_entity",
        "INVERSE target is not an entity.",
        Some("9.2.1.3"),
    ),
    (
        "check_inverse_inverse",
        "INVERSE attribute pairs with another INVERSE attribute.",
        Some("9.2.1.3"),
    ),
    (
        "check_local_type",
        "Local variable type does not resolve to a visible type or entity.",
        Some("9.5.4"),
    ),
    (
        "check_parameter_type",
        "Parameter or RULE FOR entity type does not resolve to a visible type or entity.",
        Some("9.5.3"),
    ),
    (
        "check_schema_iface_resource_duplicate",
        "Interface repeats resources already imported by an earlier interface to the same schema.",
        Some("11"),
    ),
    (
        "check_schema_interface_redundant",
        "Redundant same-kind interface to an already interfaced schema.",
        Some("11"),
    ),
    (
        "check_select_extended_type",
        "SELECT BASED_ON target does not resolve to a type.",
        Some("8.4.2"),
    ),
    (
        "check_select_named_type",
        "SELECT item does not name an existing TYPE or ENTITY.",
        Some("8.4.2"),
    ),
    (
        "check_self_schema_reference",
        "String reference is prefixed with the current schema name instead of the defining schema.",
        Some("10"),
    ),
    (
        "check_string_no_attribute",
        "String reference names an attribute not declared on the target entity.",
        None,
    ),
    (
        "check_string_no_entity",
        "String reference names an entity or item not declared in the target schema.",
        None,
    ),
    (
        "check_string_no_schema",
        "String reference names a schema not declared in the repository.",
        None,
    ),
    (
        "check_string_reference",
        "String reference does not match the reference format (A-Z, 0-9, '_' and '.').",
        None,
    ),
    ("check_subtype_cycle", "Subtype inheritance forms a cycle.", Some("9.2.3.1")),
    (
        "check_subtype_ref",
        "Subtype entity named in SUBTYPE OF does not exist.",
        Some("9.2.3.1"),
    ),
    (
        "check_subtypeof_invalid",
        "SUBTYPE OF target is not an entity.",
        Some("9.2.3.1"),
    ),
    (
        "check_supertype_ref",
        "Supertype or subtype-constraint reference does not name an existing entity.",
        Some("9.2.3.2"),
    ),
    (
        "check_unique_name_pattern",
        "UNIQUE rule label does not follow the UR<n> pattern.",
        None,
    ),
    (
        "check_unresolved_ref",
        "Reference does not resolve to a declared item.",
        Some("10"),
    ),
    (
        "check_where_name_pattern",
        "WHERE rule label does not follow the WR<n> pattern.",
        None,
    ),
    (
        "qualified_attrib_attr_not_found",
        "Group-qualified attribute does not exist on the named entity.",
        Some("12.7.4"),
    ),
    (
        "qualified_attrib_group_not_ancestor",
        "Group qualifier names an entity that is not a supertype of the owning entity.",
        Some("12.7.4"),
    ),
    (
        "qualified_attrib_group_not_found",
        "Group qualifier does not resolve to an entity.",
        Some("12.7.4"),
    ),
];

fn clause_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\((\d+(?:\.\d+)*(?:\s*,\s*\d+(?:\.\d+)*)*)\)").expect("clause pattern")
    })
}

/// The ruby `CheckSarif` options.
#[derive(Debug, Clone)]
pub struct SarifOptions {
    /// Driver version override (default: the engine [`crate::VERSION`]).
    pub tool_version: Option<String>,
    /// Directory the artifact URIs are relativized against (the ruby
    /// `Dir.pwd`). `None` on native targets uses the process working
    /// directory; on wasm targets, or with `Some("")`, paths are kept
    /// as given.
    pub cwd: Option<String>,
    /// Source text keyed by the wire's schema `file` path (a JSON
    /// object) — supplies the regions. Absent paths yield region-less
    /// results, matching the ruby reader when a file is unreadable.
    pub sources: Option<Value>,
    /// Pretty-printed JSON (the ruby `to_json` default).
    pub pretty: bool,
}

impl Default for SarifOptions {
    fn default() -> Self {
        Self {
            tool_version: None,
            cwd: None,
            sources: None,
            pretty: true,
        }
    }
}

fn level_for(severity: &str) -> &'static str {
    match severity.to_ascii_lowercase().as_str() {
        "error" => "error",
        "warning" => "warning",
        "note" | "info" | "information" | "hint" => "note",
        _ => DEFAULT_LEVEL,
    }
}

fn level_rank(level: &str) -> u8 {
    match level {
        "error" => 2,
        "warning" => 1,
        _ => 0,
    }
}

fn clause_from_message(message: &str) -> Option<String> {
    clause_regex()
        .captures(message)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().trim().to_string())
}

fn string_or_empty(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// The schema name carried by a finding (`note.schema`, a string id or
/// an object with `id`).
fn schema_name(finding: &Value) -> Option<String> {
    match finding.get("schema") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(v) if v.is_object() => v
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        _ => None,
    }
}

fn schema_id(schema: &Value) -> String {
    schema
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn schema_file(schema: &Value) -> Option<&str> {
    schema
        .get("file")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// Collected schemas of the repository wire: the ExpFile shape
/// (`{schemas: [...]}`) or the repository shape (`{files: [{schemas}]}`).
fn repository_schemas(repository: &Value) -> Vec<&Value> {
    let mut schemas = Vec::new();
    if let Some(files) = repository.get("files").and_then(Value::as_array) {
        for file in files {
            if let Some(list) = file.get("schemas").and_then(Value::as_array) {
                schemas.extend(list.iter().filter(|s| !s.is_null()));
            }
        }
    }
    if let Some(list) = repository.get("schemas").and_then(Value::as_array) {
        schemas.extend(list.iter().filter(|s| !s.is_null()));
    }
    schemas
}

/// Expands a path lexically against `base` like ruby `File.expand_path`:
/// absolute paths are normalized, relative paths join `base`.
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

/// Lexical normalization: collapses `.` and `..` segments and duplicate
/// slashes (ruby `File.expand_path` does not resolve symlinks).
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

fn default_cwd() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::current_dir()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
    }
}

/// The ruby `CheckSarif#normalize_uri`: relative to `cwd` when the
/// file lives under it, otherwise the expanded absolute path; then
/// percent-encode `%`, space, `#` and `?`.
fn normalize_uri(path: &str, cwd: Option<&str>) -> String {
    let cwd = match cwd {
        Some(dir) if !dir.is_empty() => Some(dir.to_string()),
        Some(_) => None,
        None => default_cwd(),
    };
    let Some(base_raw) = &cwd else {
        return escape_uri(&normalize_components_keep_relative(path));
    };
    let base = expand_path(base_raw, None);
    let expanded = expand_path(path, Some(&base));
    let base_prefix = if base.ends_with('/') {
        base.clone()
    } else {
        format!("{base}/")
    };
    let relative = if expanded == base {
        Some(".".to_string())
    } else if let Some(rest) = expanded.strip_prefix(&base_prefix) {
        Some(rest.to_string())
    } else if same_root(&expanded, &base) {
        // ruby relative_path_from: "../..." — the uri then falls back
        // to the expanded absolute path.
        Some(relative_up(&expanded, &base))
    } else {
        // Different roots (Windows drives): ruby rescues ArgumentError
        // and keeps the original path.
        return escape_uri(&path.replace('\\', "/"));
    };
    let uri = match relative {
        Some(rel) if !rel.starts_with("..") => rel,
        _ => expanded,
    };
    escape_uri(&uri.replace('\\', "/"))
}

fn normalize_components_keep_relative(path: &str) -> String {
    normalize_components(path)
}

fn same_root(a: &str, b: &str) -> bool {
    match (has_windows_drive(a), has_windows_drive(b)) {
        (true, true) => a[..2].eq_ignore_ascii_case(&b[..2]),
        (true, false) | (false, true) => false,
        (false, false) => a.starts_with('/') == b.starts_with('/'),
    }
}

/// Computes a `..`-relative path from `base` to `target` (both
/// normalized absolute paths on the same root).
fn relative_up(target: &str, base: &str) -> String {
    let t: Vec<&str> = target.split('/').filter(|p| !p.is_empty()).collect();
    let b: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    let common = t.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<&str> = vec![".."; b.len() - common];
    parts.extend(&t[common..]);
    parts.join("/")
}

fn escape_uri(path: &str) -> String {
    path.replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F")
}

/// The raw source bytes for a path, BOM-stripped to match the parser's
/// source offsets.
fn source_for<'a>(sources: &'a Option<Value>, path: &str) -> Option<&'a str> {
    let sources = sources.as_ref()?;
    let text = sources.get(path).and_then(Value::as_str)?;
    Some(text.strip_prefix('\u{feff}').unwrap_or(text))
}

fn declaration_at_start(bytes: &str) -> bool {
    let head: String = bytes.chars().take(32).collect();
    let upcased = head.trim_start().to_ascii_uppercase();
    DECL_KEYWORDS.iter().any(|kw| upcased.starts_with(kw))
}

fn node_offset(offset: Option<i64>, bytes: &str) -> Option<usize> {
    let offset = offset?;
    if offset < 0 {
        return None;
    }
    let offset = offset as usize;
    if offset > 0 && offset < bytes.len() {
        return Some(offset);
    }
    if offset == 0 && declaration_at_start(bytes) {
        return Some(0);
    }
    None
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Locates the node's identifier near its source offset so the region
/// marks the declaration name rather than the leading keyword: the
/// ruby `CheckSarif#id_span` (`/\bID\b/i` over a 2048-byte window).
fn id_span(bytes: &str, offset: usize, id: &str) -> (usize, usize) {
    if id.is_empty() {
        return (offset, 1);
    }
    let raw = bytes.as_bytes();
    let window_end = (offset + NAME_WINDOW).min(raw.len());
    let window = &raw[offset..window_end];
    let needle = id.as_bytes();
    let mut found = None;
    if needle.len() <= window.len() {
        for i in 0..=(window.len() - needle.len()) {
            let matches_chars = window[i..i + needle.len()]
                .iter()
                .zip(needle)
                .all(|(a, b)| a.eq_ignore_ascii_case(b));
            if !matches_chars {
                continue;
            }
            let before_ok = i == 0 || !is_word_byte(window[i - 1]);
            let after_ok =
                i + needle.len() == window.len() || !is_word_byte(window[i + needle.len()]);
            if before_ok && after_ok {
                found = Some(i);
                break;
            }
        }
    }
    let start = found.map_or(offset, |i| offset + i);
    (start, needle.len())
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

/// 1-based line of a byte position (`Expressir::Express::LineMap`).
fn line_number(offsets: &[usize], pos: usize) -> usize {
    if pos == 0 {
        return 1;
    }
    offsets.partition_point(|&start| start <= pos)
}

fn line_start(offsets: &[usize], line: usize) -> usize {
    offsets.get(line - 1).copied().unwrap_or(0)
}

/// 1-based column counted in Unicode code points within the line.
fn column_at(bytes: &str, start: usize, offset: usize) -> usize {
    let prefix = bytes.get(start..offset).unwrap_or("");
    prefix.chars().count() + 1
}

fn region_for(bytes: &str, start: usize, length: usize) -> Option<Value> {
    if start >= bytes.len() {
        return None;
    }
    let length = if length > 0 { length } else { 1 };
    let end_offset = (start + length).min(bytes.len());
    let offsets = line_offsets(bytes);
    let start_line = line_number(&offsets, start);
    let start_column = column_at(bytes, line_start(&offsets, start_line), start);
    let mut end_line = line_number(&offsets, end_offset);
    let mut end_column = column_at(bytes, line_start(&offsets, end_line), end_offset);
    if end_line < start_line || (end_line == start_line && end_column <= start_column) {
        end_line = start_line;
        end_column = start_column + 1;
    }
    let mut region = Map::new();
    region.insert("startLine".into(), json!(start_line));
    region.insert("startColumn".into(), json!(start_column));
    region.insert("endLine".into(), json!(end_line));
    region.insert("endColumn".into(), json!(end_column));
    Some(Value::Object(region))
}

fn node_field_i64(node: &Value, key: &str) -> Option<i64> {
    match node.get(key) {
        Some(Value::Number(n)) => n.as_i64(),
        _ => None,
    }
}

/// The `"node"` projection a finding may carry: either an object
/// `{source_offset, source_length, id}` or a JSON pointer into the
/// repository wire.
fn resolve_node<'a>(finding: &'a Value, repository: &'a Value) -> Option<Value> {
    match finding.get("node")? {
        Value::Object(_) => finding.get("node").cloned(),
        Value::String(ptr) => repository.pointer(ptr).filter(|v| v.is_object()).cloned(),
        _ => None,
    }
}

fn node_span(node: Value, bytes: &str) -> Option<(usize, usize)> {
    let offset = node_offset(node_field_i64(&node, "source_offset"), bytes)?;
    let id = node.get("id").and_then(Value::as_str).unwrap_or("");
    if !id.is_empty() {
        return Some(id_span(bytes, offset, id));
    }
    let length = node_field_i64(&node, "source_length")
        .filter(|l| *l > 0)
        .map(|l| l as usize)
        .unwrap_or(1);
    Some((offset, length))
}

fn schema_span(schema: Option<&Value>, bytes: &str) -> Option<(usize, usize)> {
    let schema = schema?;
    let offset = node_offset(node_field_i64(schema, "source_offset"), bytes)?;
    let id = schema_id(schema);
    Some(id_span(bytes, offset, &id))
}

struct Observation {
    rule_id: String,
    level: &'static str,
    message: String,
    schema: Option<String>,
    clause: Option<String>,
    uri: String,
    region: Option<Value>,
}

fn rule_entry(id: &str, level: &str) -> Value {
    let meta = RULES.iter().find(|(rule_id, _, _)| *rule_id == id);
    let description = meta
        .map(|(_, desc, _)| (*desc).to_string())
        .unwrap_or_else(|| id.replace('_', " "));
    let clause = meta.and_then(|(_, _, clause)| *clause);
    let mut entry = Map::new();
    entry.insert("id".into(), json!(id));
    let mut short = Map::new();
    short.insert("text".into(), json!(description));
    entry.insert("shortDescription".into(), Value::Object(short));
    entry.insert("helpUri".into(), json!(HELP_URI));
    let mut config = Map::new();
    config.insert("level".into(), json!(level));
    entry.insert("defaultConfiguration".into(), Value::Object(config));
    if let Some(clause) = clause {
        let mut props = Map::new();
        props.insert("clause".into(), json!(clause));
        entry.insert("properties".into(), Value::Object(props));
    }
    Value::Object(entry)
}

fn result_entry(observation: &Observation, rule_index: usize) -> Value {
    let mut result = Map::new();
    result.insert("ruleId".into(), json!(observation.rule_id));
    result.insert("ruleIndex".into(), json!(rule_index));
    result.insert("level".into(), json!(observation.level));
    let mut message = Map::new();
    message.insert("text".into(), json!(observation.message));
    result.insert("message".into(), Value::Object(message));

    let mut physical = Map::new();
    let mut artifact = Map::new();
    artifact.insert("uri".into(), json!(observation.uri));
    physical.insert("artifactLocation".into(), Value::Object(artifact));
    if let Some(region) = &observation.region {
        physical.insert("region".into(), region.clone());
    }
    let mut location = Map::new();
    location.insert("physicalLocation".into(), Value::Object(physical));
    result.insert(
        "locations".into(),
        Value::Array(vec![Value::Object(location)]),
    );

    let mut props = Map::new();
    if let Some(schema) = &observation.schema {
        if !schema.is_empty() {
            props.insert("schema".into(), json!(schema));
        }
    }
    if let Some(clause) = &observation.clause {
        props.insert("clause".into(), json!(clause));
    }
    if !props.is_empty() {
        result.insert("properties".into(), Value::Object(props));
    }
    Value::Object(result)
}

/// Renders the SARIF 2.1.0 document for `findings` over `repository`.
///
/// `findings` is the `expr_check` finding array (`{id, severity,
/// schema, message}`); each finding may carry an optional `node` (a
/// JSON pointer into `repository` or an object `{source_offset,
/// source_length, id}`) to mark the offending node like the ruby
/// `CheckSarif` does for the Ruby-walk notes.
pub fn check_sarif(
    repository: &Value,
    findings: &Value,
    options: &SarifOptions,
) -> Result<Value, String> {
    let list = findings
        .as_array()
        .ok_or_else(|| "findings must be a JSON array".to_string())?;

    let schemas = repository_schemas(repository);
    let mut by_id: BTreeMap<String, &Value> = BTreeMap::new();
    for schema in &schemas {
        let id = schema_id(schema);
        if id.is_empty() {
            continue;
        }
        by_id.entry(id.to_lowercase()).or_insert(schema);
    }

    let cwd = options.cwd.as_deref();
    let mut observations: Vec<Observation> = Vec::with_capacity(list.len());
    for finding in list {
        let schema_name = schema_name(finding);
        let schema = schema_name
            .as_deref()
            .and_then(|name| by_id.get(&name.to_lowercase()).copied());
        let path = schema.and_then(schema_file);
        let bytes = path.and_then(|p| source_for(&options.sources, p));
        let uri = match path {
            Some(path) => normalize_uri(path, cwd),
            None => {
                let name = schema.map(schema_id).unwrap_or_default();
                if name.is_empty() {
                    "unknown.exp".to_string()
                } else {
                    format!("{name}.exp")
                }
            }
        };
        let region = bytes.and_then(|bytes| {
            let node = resolve_node(finding, repository);
            let span = node
                .and_then(|node| node_span(node, bytes))
                .or_else(|| schema_span(schema, bytes));
            span.and_then(|(start, length)| region_for(bytes, start, length))
        });
        let message = string_or_empty(finding.get("message"));
        let clause = clause_from_message(&message);
        observations.push(Observation {
            rule_id: string_or_empty(finding.get("id")),
            level: level_for(&string_or_empty(finding.get("severity"))),
            message,
            schema: schema_name,
            clause,
            uri,
            region,
        });
    }

    observations.sort_by(|a, b| {
        let a_line = a
            .region
            .as_ref()
            .and_then(|r| r.get("startLine"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let b_line = b
            .region
            .as_ref()
            .and_then(|r| r.get("startLine"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let a_col = a
            .region
            .as_ref()
            .and_then(|r| r.get("startColumn"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let b_col = b
            .region
            .as_ref()
            .and_then(|r| r.get("startColumn"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        (&a.uri, a_line, a_col, &a.rule_id, &a.message)
            .cmp(&(&b.uri, b_line, b_col, &b.rule_id, &b.message))
    });

    let mut rule_ids: Vec<String> = observations.iter().map(|o| o.rule_id.clone()).collect();
    rule_ids.sort();
    rule_ids.dedup();
    let rule_index: BTreeMap<&str, usize> = rule_ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();

    let rules: Vec<Value> = rule_ids
        .iter()
        .map(|id| {
            let max_level = observations
                .iter()
                .filter(|o| &o.rule_id == id)
                .map(|o| o.level)
                .max_by_key(|level| level_rank(level))
                .unwrap_or(DEFAULT_LEVEL);
            rule_entry(id, max_level)
        })
        .collect();
    let results: Vec<Value> = observations
        .iter()
        .map(|o| result_entry(o, rule_index[o.rule_id.as_str()]))
        .collect();

    let tool_version = options
        .tool_version
        .clone()
        .unwrap_or_else(|| crate::VERSION.to_string());

    let mut driver = Map::new();
    driver.insert("name".into(), json!(TOOL_NAME));
    driver.insert("version".into(), json!(tool_version));
    driver.insert("informationUri".into(), json!(TOOL_URI));
    driver.insert("rules".into(), Value::Array(rules));
    let mut tool = Map::new();
    tool.insert("driver".into(), Value::Object(driver));
    let mut run = Map::new();
    run.insert("tool".into(), Value::Object(tool));
    run.insert("columnKind".into(), json!("unicodeCodePoints"));
    run.insert("results".into(), Value::Array(results));

    let mut document = Map::new();
    document.insert("$schema".into(), json!(SARIF_SCHEMA));
    document.insert("version".into(), json!(SARIF_VERSION));
    document.insert("runs".into(), Value::Array(vec![Value::Object(run)]));
    Ok(Value::Object(document))
}

/// The SARIF document for the core checker over `repository` (the same
/// findings `expr_check` emits). With `options.node_regions` the
/// findings carry their offending nodes (matching the ruby Ruby-walk
/// notes); without it the regions fall back to the schema
/// declarations (matching the ruby core-note lane the CLI uses).
pub fn check_sarif_for_wire(
    repository: &mut Value,
    dialect: Option<&str>,
    options: &SarifOptions,
    node_regions: bool,
) -> Result<Value, String> {
    let notes = crate::checker::check(repository, dialect);
    let mut findings = Vec::with_capacity(notes.len());
    for note in &notes {
        let mut finding = note.to_json();
        if node_regions {
            if let Some(node) = &note.node {
                if let Some(obj) = finding.as_object_mut() {
                    obj.insert("node".into(), Value::String(node.clone()));
                }
            }
        }
        findings.push(finding);
    }
    check_sarif(repository, &Value::Array(findings), options)
}

/// Serializes a SARIF document: pretty-printed (the ruby `to_json`)
/// unless `options.pretty` is false.
pub fn render_json(document: &Value, pretty: bool) -> Result<String, String> {
    if pretty {
        serde_json::to_string_pretty(document)
    } else {
        serde_json::to_string(document)
    }
    .map_err(|err| format!("serialize: {err}"))
}

/// [`check_sarif`] rendered as JSON text (`pretty` selects
/// pretty-printed output).
pub fn check_sarif_json(
    repository: &Value,
    findings: &Value,
    options: &SarifOptions,
) -> Result<String, String> {
    let document = check_sarif(repository, findings, options)?;
    render_json(&document, options.pretty)
}

/// [`check_sarif_for_wire`] rendered as JSON text.
pub fn check_sarif_for_wire_json(
    repository: &mut Value,
    dialect: Option<&str>,
    options: &SarifOptions,
    node_regions: bool,
) -> Result<String, String> {
    let document = check_sarif_for_wire(repository, dialect, options, node_regions)?;
    render_json(&document, options.pretty)
}

/// The rule metadata keyed by note id, as `(id, description, clause)`
/// rows (the [`RULES`] table).
pub fn rules_table() -> &'static [(&'static str, &'static str, Option<&'static str>)] {
    RULES
}

/// Options from the JSON object binding/CLI callers pass
/// (`expr_check_sarif`, PyO3, wasm): `tool_version` (string),
/// `cwd` (string), `sources` (object path → source text), `pretty`
/// (boolean, default true) and `node_regions` (boolean, default
/// false).
pub struct SarifRequest {
    pub options: SarifOptions,
    pub node_regions: bool,
}

impl std::fmt::Debug for SarifRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SarifRequest")
            .field("options", &self.options)
            .field("node_regions", &self.node_regions)
            .finish()
    }
}

pub fn parse_options(options_json: Option<&str>) -> Result<SarifRequest, String> {
    let mut request = SarifRequest {
        options: SarifOptions::default(),
        node_regions: false,
    };
    let Some(text) = options_json.filter(|t| !t.trim().is_empty()) else {
        return Ok(request);
    };
    let value: Value = serde_json::from_str(text).map_err(|err| format!("options json: {err}"))?;
    let Value::Object(map) = value else {
        return Err("options must be a JSON object".to_string());
    };
    if let Some(v) = map.get("tool_version") {
        if !v.is_null() {
            request.options.tool_version = Some(
                v.as_str()
                    .ok_or_else(|| "tool_version must be a string".to_string())?
                    .to_string(),
            );
        }
    }
    if let Some(v) = map.get("cwd") {
        if !v.is_null() {
            request.options.cwd = Some(
                v.as_str()
                    .ok_or_else(|| "cwd must be a string".to_string())?
                    .to_string(),
            );
        }
    }
    if let Some(v) = map.get("sources") {
        if !v.is_null() {
            if !v.is_object() {
                return Err("sources must be a JSON object".to_string());
            }
            request.options.sources = Some(v.clone());
        }
    }
    if let Some(v) = map.get("pretty") {
        request.options.pretty = v.as_bool().unwrap_or(true);
    }
    if let Some(v) = map.get("node_regions") {
        request.node_regions = v.as_bool().unwrap_or(false);
    }
    Ok(request)
}

/// The one-call C ABI surface: `findings_json` NULL runs the core
/// checker over the wire (`dialect` from the options); otherwise it is
/// the finding array to render.
pub fn check_sarif_request(
    mut repository: Value,
    findings_json: Option<&str>,
    options_json: Option<&str>,
    dialect: Option<&str>,
) -> Result<String, String> {
    let request = parse_options(options_json)?;
    match findings_json {
        Some(text) => {
            let findings: Value =
                serde_json::from_str(text).map_err(|err| format!("findings json: {err}"))?;
            check_sarif_json(&repository, &findings, &request.options)
        }
        None => check_sarif_for_wire_json(
            &mut repository,
            dialect,
            &request.options,
            request.node_regions,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_table_covers_every_catalog_id() {
        let mut ids: Vec<&str> = RULES.iter().map(|(id, _, _)| *id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), RULES.len(), "duplicate rule id");
        assert_eq!(RULES.len(), 42);
        for (id, description, clause) in RULES {
            assert!(!description.trim().is_empty(), "{id}");
            if let Some(clause) = clause {
                assert!(!clause.trim().is_empty(), "{id}");
            }
        }
    }

    #[test]
    fn unknown_rule_falls_back_to_a_readable_description() {
        let doc = check_sarif(
            &json!({"schemas": [{"id": "s", "file": "s.exp"}]}),
            &json!([{"id": "future_check", "severity": "warning", "schema": "s", "message": "m"}]),
            &SarifOptions {
                tool_version: Some("9.9.9".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let rule = &doc["runs"][0]["tool"]["driver"]["rules"][0];
        assert_eq!(rule["id"], "future_check");
        assert_eq!(rule["shortDescription"]["text"], "future check");
        assert!(rule.get("properties").is_none());
    }
}
