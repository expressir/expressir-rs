//! Deterministic page plan for EXPRESS-G diagrams — a port of
//! `Expressir::Interop::Expressg::PagePlan`: the explicit
//! `__expressg` remark blocks (anchor, `image::` path, `[.svgmap]`
//! hotspot list and diagnostics) and the automatic pagination by
//! connected components and size budget.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use super::entity_graph::EntityGraph;
use super::model::{self, case_eq};

static ANCHOR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[([^\]]+)\]\]").expect("anchor regex"));
static IMAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*image::([^\[\]]+?)\[\]\s*$").expect("image regex"));
static STRICT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\*\s+<<([^<>]*)>>\s*;\s*(\S+)\s*$").expect("strict regex"));
static LOOSE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\*\s+<<(.*)>\s*;\s*(\S+)\s*$").expect("loose regex"));
static DIAGRAM_TARGET_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.+)_expg(\d+)$").expect("diagram target regex"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OccKind {
    Definition,
    Schema,
    Diagram,
    Other,
}

/// One svgmap list entry: the raw ordinal token (numeric or legacy
/// name form) and its parsed target.
#[derive(Clone, Debug)]
pub(crate) struct Occurrence {
    pub ordinal_token: String,
    pub numeric: bool,
    pub ordinal_number: Option<i64>,
    pub target: String,
    pub kind: OccKind,
    pub schema: Option<String>,
    pub definition: Option<String>,
    pub anchor: Option<String>,
    #[allow(dead_code)]
    pub raw_line: String,
    pub well_formed: bool,
}

impl Occurrence {
    pub(crate) fn href(&self) -> String {
        self.ordinal_token.clone()
    }

    fn new(ordinal_token: &str, target: &str, raw_line: &str, well_formed: bool) -> Self {
        let numeric =
            !ordinal_token.is_empty() && ordinal_token.chars().all(|ch| ch.is_ascii_digit());
        let ordinal_number = if numeric {
            ordinal_token.parse::<i64>().ok()
        } else {
            None
        };
        let (kind, schema, definition, anchor) = parse_target(target);
        Occurrence {
            ordinal_token: ordinal_token.to_string(),
            numeric,
            ordinal_number,
            target: target.to_string(),
            kind,
            schema,
            definition,
            anchor,
            raw_line: raw_line.to_string(),
            well_formed,
        }
    }
}

fn parse_target(target: &str) -> (OccKind, Option<String>, Option<String>, Option<String>) {
    if let Some(rest) = target.strip_prefix("express:") {
        if let Some((schema, definition)) = rest.split_once('.') {
            return (
                OccKind::Definition,
                Some(schema.to_string()),
                Some(definition.to_string()),
                None,
            );
        }
        return (OccKind::Schema, Some(rest.to_string()), None, None);
    }
    if let Some(captures) = DIAGRAM_TARGET_RE.captures(target) {
        let schema = captures.get(1).map(|m| m.as_str().to_string());
        return (OccKind::Diagram, schema, None, Some(target.to_string()));
    }
    (OccKind::Other, None, None, None)
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct Diagnostic {
    pub code: &'static str,
    #[allow(dead_code)]
    pub message: String,
    #[allow(dead_code)]
    pub schema_id: String,
    #[allow(dead_code)]
    pub anchor: String,
    #[allow(dead_code)]
    pub details: Value,
}

fn diagnostic(
    code: &'static str,
    message: String,
    schema_id: &str,
    anchor: &str,
    details: Value,
) -> Diagnostic {
    Diagnostic {
        code,
        message,
        schema_id: schema_id.to_string(),
        anchor: anchor.to_string(),
        details,
    }
}

/// One diagram/page block of a schema's `__expressg` remark.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct Diagram {
    pub schema_id: String,
    pub index: usize,
    pub anchor: String,
    pub has_anchor: bool,
    pub image: Option<String>,
    pub has_svgmap: bool,
    pub occurrences: Vec<Occurrence>,
    pub diagnostics: Vec<Diagnostic>,
    pub raw: String,
    pub unparsed_lines: Vec<String>,
}

impl Diagram {
    pub(crate) fn schema_level(&self) -> bool {
        !self.occurrences.is_empty()
            && self
                .occurrences
                .iter()
                .any(|occurrence| occurrence.kind == OccKind::Schema)
            && !self
                .occurrences
                .iter()
                .any(|occurrence| occurrence.kind == OccKind::Definition)
    }
}

pub(crate) struct ExplicitPlan {
    #[allow(dead_code)]
    pub schema_id: String,
    pub diagrams: Vec<Diagram>,
    #[allow(dead_code)]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum PageKind {
    Schema,
    Entity,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct AutoPage {
    pub index: usize,
    pub page_number: usize,
    pub kind: PageKind,
    pub anchor: String,
    pub schema_id: String,
    pub definition_keys: Vec<String>,
    pub schema_ids: Vec<String>,
}

#[allow(dead_code)]
pub(crate) struct AutoPlan {
    pub schema_id: String,
    pub pages: Vec<AutoPage>,
    pub max_nodes: usize,
}

fn chomp(line: &str) -> String {
    if let Some(stripped) = line.strip_suffix('\n') {
        return stripped.strip_suffix('\r').unwrap_or(stripped).to_string();
    }
    line.strip_suffix('\r').unwrap_or(line).to_string()
}

fn ruby_int_array(values: &[i64]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Loads the `__expressg` remark blocks of one schema into the plan.
pub(crate) fn from_schema(schema: &Value, known_schemas: Option<&[String]>) -> ExplicitPlan {
    let schema_id = model::id_text(schema).unwrap_or_default();
    let mut diagrams = Vec::new();
    let mut diagnostics = Vec::new();
    let mut index = 0usize;
    for item in model::array_field(schema, "remark_items") {
        if model::str_field(item, "id") != Some("__expressg") {
            continue;
        }
        for remark in model::array_field(item, "remarks") {
            index += 1;
            let body = model::value_text(remark);
            add_diagram(
                &mut diagrams,
                &mut diagnostics,
                &schema_id,
                index,
                &body,
                known_schemas,
            );
        }
    }
    ExplicitPlan {
        schema_id,
        diagrams,
        diagnostics,
    }
}

fn add_diagram(
    diagrams: &mut Vec<Diagram>,
    plan_diagnostics: &mut Vec<Diagnostic>,
    schema_id: &str,
    index: usize,
    body: &str,
    known_schemas: Option<&[String]>,
) {
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let has_anchor = ANCHOR_RE.is_match(body);
    let anchor = ANCHOR_RE
        .captures(body)
        .and_then(|captures| captures.get(1))
        .map(|capture| capture.as_str().trim().to_string())
        .unwrap_or_else(|| format!("{schema_id}_expg{index}"));
    let has_svgmap = body.lines().any(|line| line.trim() == "[.svgmap]");
    let image = IMAGE_RE
        .captures(body)
        .and_then(|captures| captures.get(1))
        .map(|capture| capture.as_str().trim().to_string());
    let mut occurrences: Vec<Occurrence> = Vec::new();
    let mut unparsed: Vec<String> = Vec::new();

    for raw_line in body.split_inclusive('\n') {
        let stripped = raw_line.trim();
        if !stripped.starts_with('*') {
            continue;
        }
        let (target, token, well_formed) = if let Some(captures) = STRICT_RE.captures(stripped) {
            (
                captures.get(1).map(|m| m.as_str()).unwrap_or(""),
                captures.get(2).map(|m| m.as_str()).unwrap_or(""),
                true,
            )
        } else if let Some(captures) = LOOSE_RE.captures(stripped) {
            (
                captures.get(1).map(|m| m.as_str()).unwrap_or(""),
                captures.get(2).map(|m| m.as_str()).unwrap_or(""),
                false,
            )
        } else {
            unparsed.push(chomp(raw_line));
            diagnostics.push(diagnostic(
                "malformed_svgmap_line",
                format!("unparseable svgmap list line: {stripped}"),
                schema_id,
                &anchor,
                json!({ "line": stripped }),
            ));
            continue;
        };
        let occurrence = Occurrence::new(token, target, stripped, well_formed);
        if !well_formed {
            let ordinal = match occurrence.ordinal_number {
                Some(number) => json!(number),
                None => json!(occurrence.ordinal_token),
            };
            diagnostics.push(diagnostic(
                "malformed_target",
                format!(
                    "svgmap item has a malformed cross-reference target or delimiter: {stripped}"
                ),
                schema_id,
                &anchor,
                json!({
                    "target": occurrence.target,
                    "ordinal": ordinal,
                    "line": stripped,
                }),
            ));
        }
        check_known_schema(
            &occurrence,
            schema_id,
            &anchor,
            known_schemas,
            &mut diagnostics,
        );
        occurrences.push(occurrence);
    }

    diagnostics.extend(block_diagnostics(
        schema_id,
        &anchor,
        has_svgmap,
        image.as_deref(),
        body,
        &occurrences,
    ));
    let diagram = Diagram {
        schema_id: schema_id.to_string(),
        index,
        anchor,
        has_anchor,
        image,
        has_svgmap,
        occurrences,
        diagnostics: diagnostics.clone(),
        raw: body.to_string(),
        unparsed_lines: unparsed,
    };
    plan_diagnostics.extend(diagnostics);
    diagrams.push(diagram);
}

fn check_known_schema(
    occurrence: &Occurrence,
    schema_id: &str,
    anchor: &str,
    known_schemas: Option<&[String]>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(known) = known_schemas else {
        return;
    };
    let Some(schema) = &occurrence.schema else {
        return;
    };
    if known.iter().any(|name| case_eq(name, schema)) {
        return;
    }
    diagnostics.push(diagnostic(
        "unknown_schema",
        format!("svgmap item names schema `{schema}`, which is not declared in the repository"),
        schema_id,
        anchor,
        json!({ "schema": schema, "target": occurrence.target }),
    ));
}

fn block_diagnostics(
    schema_id: &str,
    anchor: &str,
    has_svgmap: bool,
    image: Option<&str>,
    body: &str,
    occurrences: &[Occurrence],
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    if !has_svgmap {
        diagnostics.push(diagnostic(
            "missing_svgmap",
            "diagram block has no [.svgmap] hotspot list".to_string(),
            schema_id,
            anchor,
            json!({ "image": image }),
        ));
    }
    if image.is_none() {
        diagnostics.push(diagnostic(
            "missing_image",
            "diagram block names no image".to_string(),
            schema_id,
            anchor,
            json!({ "image": null }),
        ));
    }
    diagnostics.extend(ordinal_diagnostics(schema_id, anchor, occurrences));
    if has_svgmap && occurrences.is_empty() && !body.contains('*') {
        diagnostics.push(diagnostic(
            "empty_svgmap",
            "diagram block has an empty [.svgmap] hotspot list".to_string(),
            schema_id,
            anchor,
            json!({}),
        ));
    }
    diagnostics
}

fn ordinal_diagnostics(
    schema_id: &str,
    anchor: &str,
    occurrences: &[Occurrence],
) -> Vec<Diagnostic> {
    let numeric: Vec<i64> = occurrences
        .iter()
        .filter(|occurrence| occurrence.well_formed && occurrence.numeric)
        .filter_map(|occurrence| occurrence.ordinal_number)
        .collect();
    if numeric.is_empty() {
        return Vec::new();
    }
    let mut diagnostics = Vec::new();
    let mut sorted = numeric.clone();
    sorted.sort_unstable();
    let mut duplicates: Vec<i64> = Vec::new();
    let mut previous: Option<i64> = None;
    for value in &sorted {
        if previous == Some(*value) && !duplicates.contains(value) {
            duplicates.push(*value);
        }
        previous = Some(*value);
    }
    if !duplicates.is_empty() {
        diagnostics.push(diagnostic(
            "duplicate_ordinal",
            format!(
                "svgmap list repeats ordinal(s) {}",
                ruby_int_array(&duplicates)
            ),
            schema_id,
            anchor,
            json!({ "ordinals": duplicates }),
        ));
    }
    let count = numeric.len() as i64;
    let expected: Vec<i64> = (1..=count).collect();
    if sorted == expected {
        return diagnostics;
    }
    let missing: Vec<i64> = expected
        .iter()
        .copied()
        .filter(|value| !numeric.contains(value))
        .collect();
    let extra: Vec<i64> = numeric
        .iter()
        .copied()
        .filter(|value| !expected.contains(value))
        .collect();
    diagnostics.push(diagnostic(
        "non_contiguous_ordinals",
        format!(
            "svgmap ordinals are not contiguous from 1 (count={count}, missing={}, extra={})",
            ruby_int_array(&missing),
            ruby_int_array(&extra)
        ),
        schema_id,
        anchor,
        json!({ "ordinals": numeric, "missing": missing, "extra": extra }),
    ));
    diagnostics
}

// ---------------------------------------------------------------------
// Automatic pagination
// ---------------------------------------------------------------------

fn definition_key_map(schema: &Value) -> Vec<(String, String)> {
    let mut map: Vec<(String, String)> = Vec::new();
    let mut insert = |id: &str, key: String| {
        let lower = id.to_lowercase();
        if let Some(entry) = map.iter_mut().find(|(name, _)| *name == lower) {
            entry.1 = key;
        } else {
            map.push((lower, key));
        }
    };
    for entity in model::entities(schema) {
        let id = model::id_text(entity).unwrap_or_default();
        insert(&id, format!("entity:{}", id.to_lowercase()));
    }
    for type_node in model::types(schema) {
        let id = model::id_text(type_node).unwrap_or_default();
        insert(&id, format!("type:{}", id.to_lowercase()));
    }
    for constraint in model::subtype_constraints(schema) {
        let id = model::id_text(constraint).unwrap_or_default();
        insert(&id, format!("sc:{}", id.to_lowercase()));
    }
    map
}

fn ordered_definition_keys(schema: &Value) -> Vec<String> {
    let map = definition_key_map(schema);
    let mut ordered: Vec<String> = Vec::new();
    for id in model::array_field(schema, "declaration_order") {
        let lower = model::value_text(id).to_lowercase();
        if let Some((_, key)) = map.iter().find(|(name, _)| *name == lower) {
            if !ordered.contains(key) {
                ordered.push(key.clone());
            }
        }
    }
    for (_, key) in &map {
        if !ordered.contains(key) {
            ordered.push(key.clone());
        }
    }
    ordered
}

fn connected_components(
    ordered: &[String],
    edges: &[&super::entity_graph::EdgeRecord],
) -> Vec<Vec<String>> {
    let mut parent: HashMap<String, String> = ordered
        .iter()
        .map(|key| (key.clone(), key.clone()))
        .collect();
    let find = |parent: &HashMap<String, String>, node: &str| -> String {
        let mut current = node.to_string();
        while let Some(next) = parent.get(&current) {
            if *next == current {
                break;
            }
            current = next.clone();
        }
        current
    };
    for edge in edges {
        let root_a = find(&parent, &edge.source_key);
        let root_b = find(&parent, &edge.target_key);
        if root_a != root_b {
            parent.insert(root_a, root_b);
        }
    }
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for key in ordered {
        let root = find(&parent, key);
        match groups.iter_mut().find(|(name, _)| *name == root) {
            Some((_, members)) => members.push(key.clone()),
            None => groups.push((root, vec![key.clone()])),
        }
    }
    groups.sort_by_key(|(_, members)| {
        ordered
            .iter()
            .position(|key| *key == members[0])
            .unwrap_or(usize::MAX)
    });
    groups.into_iter().map(|(_, members)| members).collect()
}

fn pack_components(components: Vec<Vec<String>>, max_nodes: usize) -> Vec<Vec<String>> {
    let mut chunks: Vec<Vec<String>> = Vec::new();
    for members in components {
        if members.len() <= max_nodes {
            chunks.push(members);
        } else {
            for slice in members.chunks(max_nodes) {
                chunks.push(slice.to_vec());
            }
        }
    }
    let mut pages: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for chunk in chunks {
        if chunk.len() >= max_nodes {
            if !current.is_empty() {
                pages.push(std::mem::take(&mut current));
            }
            pages.push(chunk);
        } else if current.len() + chunk.len() <= max_nodes {
            current.extend(chunk);
        } else {
            if !current.is_empty() {
                pages.push(std::mem::take(&mut current));
            }
            current = chunk;
        }
    }
    if !current.is_empty() {
        pages.push(current);
    }
    pages
}

fn interface_name(interface: &Value) -> Option<String> {
    let schema_ref = model::present_field(interface, "schema")?;
    if let Value::String(text) = schema_ref {
        return Some(text.clone());
    }
    model::id_text(schema_ref)
}

fn schema_level_ids(schema: &Value) -> Vec<String> {
    let mut ids = vec![model::id_text(schema).unwrap_or_default()];
    for interface in model::interfaces(schema) {
        let Some(name) = interface_name(interface) else {
            continue;
        };
        if ids.iter().any(|id| case_eq(id, &name)) {
            continue;
        }
        ids.push(name);
    }
    ids
}

/// Deterministic automatic pagination of one schema.
pub(crate) fn auto(
    schema: &Value,
    repository: &[&Value],
    max_nodes: usize,
    include_schema_level: bool,
) -> AutoPlan {
    let max_nodes = max_nodes.max(1);
    let schema_id = model::id_text(schema).unwrap_or_default();
    let ordered = ordered_definition_keys(schema);
    let graph = EntityGraph::new(schema, repository);
    let local: HashSet<&str> = ordered.iter().map(String::as_str).collect();
    let edges: Vec<&super::entity_graph::EdgeRecord> = graph
        .edges
        .iter()
        .filter(|edge| {
            local.contains(edge.source_key.as_str()) && local.contains(edge.target_key.as_str())
        })
        .collect();
    let components = connected_components(&ordered, &edges);
    let chunks = pack_components(components, max_nodes);
    let mut pages: Vec<AutoPage> = Vec::new();
    let mut page_number = 0usize;
    if include_schema_level {
        page_number += 1;
        pages.push(AutoPage {
            index: page_number,
            page_number,
            kind: PageKind::Schema,
            anchor: format!("{schema_id}_expg{page_number}"),
            schema_id: schema_id.clone(),
            definition_keys: Vec::new(),
            schema_ids: schema_level_ids(schema),
        });
    }
    for chunk in chunks {
        page_number += 1;
        pages.push(AutoPage {
            index: page_number,
            page_number,
            kind: PageKind::Entity,
            anchor: format!("{schema_id}_expg{page_number}"),
            schema_id: schema_id.clone(),
            definition_keys: chunk,
            schema_ids: Vec::new(),
        });
    }
    AutoPlan {
        schema_id,
        pages,
        max_nodes,
    }
}
