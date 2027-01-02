//! DIM 0.2 construction, honest-size estimation and structural
//! validation — a port of `Expressir::Interop::Expressg::Dim`
//! (etassia/docs#26, etassia/etassia-rs#113, expressir#1055).

use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const DIM_VERSION: &str = "0.2";
pub(crate) const NOTATION: &str = "express-g";

const DEFAULT_LAYOUT_OPTIONS: &[(&str, &str)] = &[
    ("elk.algorithm", "layered"),
    ("elk.direction", "RIGHT"),
    ("elk.spacing.nodeNode", "48"),
    ("elk.layered.spacing.nodeNodeBetweenLayers", "120"),
];
const DEFAULT_EDGE_LAYOUT_OPTIONS: &[(&str, &str)] = &[("edge.routing", "orthogonal")];

const SHAPES: &[&str] = &["rect", "rounded", "ellipse"];
const STROKES: &[&str] = &["solid", "dashed"];
const BARS: &[&str] = &["none", "left", "right"];
const FRAMES: &[&str] = &["none", "solid", "dashed"];
const STYLES: &[&str] = &[
    "association",
    "generalization",
    "composition",
    "dependency",
    "reference",
];
const LINES: &[&str] = &["solid", "dashed", "thick"];
const END_STYLES: &[&str] = &["none", "open-circle", "open-arrow"];
const SIDES: &[&str] = &["above", "below", "left", "right"];
const PLACEMENTS: &[&str] = &["source", "middle", "target"];
const CONTENT_ROLES: &[&str] = &["title", "member", "stereotype", "note"];

const NODE_KEYS: &[&str] = &[
    "id",
    "x",
    "y",
    "width",
    "height",
    "shape",
    "stroke",
    "bars",
    "frame",
    "divider",
    "content",
    "link",
    "ports",
    "layoutOptions",
    "children",
];
const EDGE_KEYS: &[&str] = &[
    "id",
    "sources",
    "targets",
    "style",
    "line",
    "ends",
    "labels",
    "label",
    "link",
    "layoutOptions",
    "sections",
];
const DOCUMENT_KEYS: &[&str] = &["dim", "notation", "title", "description", "graph"];
const GRAPH_KEYS: &[&str] = &["id", "layoutOptions", "children", "edges"];
const LINK_KEYS: &[&str] = &["href", "title", "target"];
const LABEL_KEYS: &[&str] = &[
    "text",
    "placement",
    "side",
    "offset",
    "role",
    "width",
    "height",
];

const MIN_WIDTH: usize = 100;
const HORIZONTAL_PADDING: usize = 24;
const CHARACTER_WIDTH: usize = 8;
const MIN_HEIGHT: usize = 40;
const VERTICAL_PADDING: usize = 20;
const LINE_HEIGHT: usize = 20;

const PORT_ROW_HEIGHT: usize = 20;
const PORT_VERTICAL_PADDING: usize = 16;
const LABEL_CHARACTER_WIDTH: f64 = 7.2;
const LABEL_PADDING: f64 = 8.0;
const DEFAULT_LAYER_SPACING: f64 = 120.0;
const ROUTE_TRACK_SPACING: f64 = 5.0;
const ROUTE_LAYER_MARGIN: f64 = 24.0;
const MAX_EDGE_SPACING: f64 = 200.0;

/// One DIM label `{kind: "label", text, role}` in Ruby insertion order.
pub(crate) fn label(text: &str, role: &str) -> Value {
    let mut map = Map::new();
    map.insert("kind".into(), Value::String("label".into()));
    map.insert("text".into(), Value::String(text.into()));
    map.insert("role".into(), Value::String(role.into()));
    Value::Object(map)
}

/// A label's `placement`: one of the vocabulary strings
/// (`source`, `middle`, `target`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Placement {
    Text(String),
}

/// One normalized edge label (the ruby `normalize_label` field order:
/// text, placement, side, offset, role, width, height).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Label {
    pub text: String,
    pub placement: Option<Placement>,
    pub side: Option<String>,
    pub offset: Option<f64>,
    pub role: Option<String>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

impl Label {
    pub(crate) fn at(text: impl Into<String>, placement: Placement, side: &str) -> Self {
        Label {
            text: text.into(),
            placement: Some(placement),
            side: Some(side.to_string()),
            ..Label::default()
        }
    }

    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("text".into(), Value::String(self.text.clone()));
        if let Some(placement) = &self.placement {
            match placement {
                Placement::Text(text) => {
                    map.insert("placement".into(), Value::String(text.clone()));
                }
            }
        }
        if let Some(side) = &self.side {
            map.insert("side".into(), Value::String(side.clone()));
        }
        if let Some(offset) = self.offset {
            if let Some(number) = serde_json::Number::from_f64(offset) {
                map.insert("offset".into(), Value::Number(number));
            }
        }
        if let Some(role) = &self.role {
            map.insert("role".into(), Value::String(role.clone()));
        }
        if let Some(width) = self.width {
            if let Some(number) = serde_json::Number::from_f64(width) {
                map.insert("width".into(), Value::Number(number));
            }
        }
        if let Some(height) = self.height {
            if let Some(number) = serde_json::Number::from_f64(height) {
                map.insert("height".into(), Value::Number(number));
            }
        }
        Value::Object(map)
    }
}

/// The endpoint glyphs of an edge (only the non-`none` sides survive
/// the ruby `normalize_ends`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ends {
    pub source: Option<String>,
    pub target: Option<String>,
}

impl Ends {
    pub(crate) fn target(style: &str) -> Self {
        Ends {
            source: None,
            target: Some(style.to_string()),
        }
    }

    fn to_value(&self) -> Option<Value> {
        let mut map = Map::new();
        if let Some(source) = &self.source {
            if source != "none" {
                map.insert("source".into(), Value::String(source.clone()));
            }
        }
        if let Some(target) = &self.target {
            if target != "none" {
                map.insert("target".into(), Value::String(target.clone()));
            }
        }
        if map.is_empty() {
            None
        } else {
            Some(Value::Object(map))
        }
    }
}

/// The [`node`] builder inputs.
pub(crate) struct NodeSpec<'a> {
    pub id: &'a str,
    pub content: &'a [Value],
    pub shape: Option<&'a str>,
    pub stroke: Option<&'a str>,
    pub bars: Option<&'a str>,
    pub frame: Option<&'a str>,
    pub divider: bool,
    pub link: Option<&'a str>,
}

/// The [`edge`] builder inputs.
pub(crate) struct EdgeSpec<'a> {
    pub id: &'a str,
    pub sources: &'a [String],
    pub targets: &'a [String],
    pub style: &'a str,
    pub line: &'a str,
    pub ends: &'a Ends,
    pub labels: &'a [Label],
    pub link: Option<&'a str>,
}

fn present_value(value: Option<&str>, default: &str) -> Option<String> {
    value.filter(|value| *value != default).map(str::to_string)
}

/// `Dim.node`: the node record with the honest-size width/height.
pub(crate) fn node(spec: &NodeSpec<'_>) -> Value {
    let width = node_width(spec.content);
    let height = node_height(spec.content);
    let mut map = Map::new();
    map.insert("id".into(), Value::String(sanitize_id(spec.id)));
    map.insert("width".into(), Value::from(width));
    map.insert("height".into(), Value::from(height));
    map.insert(
        "shape".into(),
        Value::String(spec.shape.unwrap_or("rect").to_string()),
    );
    if let Some(stroke) = present_value(spec.stroke, "solid") {
        map.insert("stroke".into(), Value::String(stroke));
    }
    if let Some(bars) = present_value(spec.bars, "none") {
        map.insert("bars".into(), Value::String(bars));
    }
    if let Some(frame) = present_value(spec.frame, "none") {
        map.insert("frame".into(), Value::String(frame));
    }
    if spec.divider {
        map.insert("divider".into(), Value::Bool(true));
    }
    map.insert("content".into(), Value::Array(spec.content.to_vec()));
    if let Some(href) = spec.link {
        let mut link = Map::new();
        link.insert("href".into(), Value::String(href.to_string()));
        map.insert("link".into(), Value::Object(link));
    }
    Value::Object(map)
}

/// `Dim.edge`: the edge record with sanitized ids, normalized ends and
/// the orthogonal routing default.
pub(crate) fn edge(spec: &EdgeSpec<'_>) -> Value {
    let mut map = Map::new();
    map.insert("id".into(), Value::String(sanitize_id(spec.id)));
    map.insert(
        "sources".into(),
        Value::Array(
            spec.sources
                .iter()
                .map(|source| Value::String(sanitize_id(source)))
                .collect(),
        ),
    );
    map.insert(
        "targets".into(),
        Value::Array(
            spec.targets
                .iter()
                .map(|target| Value::String(sanitize_id(target)))
                .collect(),
        ),
    );
    map.insert("style".into(), Value::String(spec.style.to_string()));
    map.insert("line".into(), Value::String(spec.line.to_string()));
    if let Some(ends) = spec.ends.to_value() {
        map.insert("ends".into(), ends);
    }
    map.insert(
        "labels".into(),
        Value::Array(spec.labels.iter().map(Label::to_value).collect()),
    );
    if let Some(href) = spec.link {
        let mut link = Map::new();
        link.insert("href".into(), Value::String(href.to_string()));
        map.insert("link".into(), Value::Object(link));
    }
    map.insert(
        "layoutOptions".into(),
        options_map(DEFAULT_EDGE_LAYOUT_OPTIONS),
    );
    Value::Object(map)
}

fn options_map(options: &[(&str, &str)]) -> Value {
    let mut map = Map::new();
    for (key, value) in options {
        map.insert((*key).into(), Value::String((*value).into()));
    }
    Value::Object(map)
}

/// `Dim.document`: the DIM 0.2 envelope around one graph.
pub(crate) fn document(
    graph_id: &str,
    children: Vec<Value>,
    edges: Vec<Value>,
    title: Option<&str>,
    description: Option<&str>,
) -> Value {
    let mut map = Map::new();
    map.insert("dim".into(), Value::String(DIM_VERSION.into()));
    map.insert("notation".into(), Value::String(NOTATION.into()));
    if let Some(title) = title {
        map.insert("title".into(), Value::String(title.to_string()));
    }
    if let Some(description) = description {
        map.insert("description".into(), Value::String(description.to_string()));
    }
    let mut graph = Map::new();
    graph.insert("id".into(), Value::String(sanitize_id(graph_id)));
    graph.insert("layoutOptions".into(), layout_options(&edges));
    graph.insert("children".into(), Value::Array(children));
    graph.insert("edges".into(), Value::Array(edges));
    map.insert("graph".into(), Value::Object(graph));
    Value::Object(map)
}

/// `Dim.json`: the pretty-printed DIM document (the exact bytes of the
/// ruby `JSON.pretty_generate`, no trailing newline).
pub(crate) fn json(document: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(document).map_err(|e| format!("result json: {e}"))
}

fn node_width(content: &[Value]) -> usize {
    let longest = content
        .iter()
        .map(|block| {
            block
                .get("text")
                .and_then(Value::as_str)
                .map(|text| text.chars().count())
                .unwrap_or(0)
        })
        .max()
        .unwrap_or(0);
    MIN_WIDTH.max(HORIZONTAL_PADDING + CHARACTER_WIDTH * longest)
}

fn node_height(content: &[Value]) -> usize {
    let lines = content.len().max(1);
    MIN_HEIGHT.max(VERTICAL_PADDING + LINE_HEIGHT * lines)
}

fn port_height(units: usize) -> usize {
    if units < 2 {
        return MIN_HEIGHT;
    }
    MIN_HEIGHT.max(PORT_VERTICAL_PADDING + PORT_ROW_HEIGHT * units)
}

fn edge_ids(edge: &Value, key: &str) -> Vec<String> {
    edge.get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `Dim.apply_port_heights!`: grow nodes so every relationship line on
/// one side gets its own port row. Thick inheritance edges share one
/// trunk anchor per node side.
pub(crate) fn apply_port_heights(children: &mut [Value], edges: &[Value]) {
    if children.is_empty() || edges.is_empty() {
        return;
    }
    let mut source_units: BTreeMap<String, usize> = BTreeMap::new();
    let mut target_units: BTreeMap<String, usize> = BTreeMap::new();
    let mut thick_sources: BTreeSet<String> = BTreeSet::new();
    let mut thick_targets: BTreeSet<String> = BTreeSet::new();
    for edge in edges {
        let sources = edge_ids(edge, "sources");
        let targets = edge_ids(edge, "targets");
        if sources.len() == 1 && sources == targets {
            continue;
        }
        let thick = edge.get("line").and_then(Value::as_str) == Some("thick");
        for id in sources {
            if thick && !thick_sources.insert(id.clone()) {
                continue;
            }
            *source_units.entry(id).or_insert(0) += 1;
        }
        for id in targets {
            if thick && !thick_targets.insert(id.clone()) {
                continue;
            }
            *target_units.entry(id).or_insert(0) += 1;
        }
    }
    for child in children.iter_mut() {
        let Some(id) = child.get("id").and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        let units = source_units
            .get(&id)
            .copied()
            .unwrap_or(0)
            .max(target_units.get(&id).copied().unwrap_or(0));
        if units < 2 {
            continue;
        }
        let needed = port_height(units) as i64;
        let current = child.get("height").and_then(Value::as_f64).unwrap_or(0.0);
        if needed as f64 > current {
            if let Some(object) = child.as_object_mut() {
                object.insert("height".into(), Value::from(needed));
            }
        }
    }
}

fn edge_label_width(text: &str) -> f64 {
    text.chars().count() as f64 * LABEL_CHARACTER_WIDTH + LABEL_PADDING
}

/// `Dim.layout_options`: enough room for the widest relationship label
/// and one orthogonal route track per edge.
fn layout_options(edges: &[Value]) -> Value {
    let mut spacing = DEFAULT_LAYER_SPACING;
    let mut widest: Option<f64> = None;
    for edge in edges {
        let mut texts: Vec<&str> = Vec::new();
        if let Some(labels) = edge.get("labels").and_then(Value::as_array) {
            for label in labels {
                if let Some(text) = label.get("text").and_then(Value::as_str) {
                    texts.push(text);
                }
            }
        }
        if let Some(label) = edge.get("label") {
            if let Some(text) = label.get("text").and_then(Value::as_str) {
                texts.push(text);
            }
        }
        for text in texts {
            let width = edge_label_width(text);
            widest = Some(widest.map_or(width, |current: f64| current.max(width)));
        }
    }
    if let Some(width) = widest {
        spacing = spacing.max((width + ROUTE_LAYER_MARGIN).ceil());
    }
    if !edges.is_empty() {
        let edge_spacing =
            (edges.len() as f64 * ROUTE_TRACK_SPACING + ROUTE_LAYER_MARGIN).min(MAX_EDGE_SPACING);
        spacing = spacing.max(edge_spacing);
    }
    let spacing = spacing.ceil() as i64;
    let mut options = Map::new();
    for (key, value) in DEFAULT_LAYOUT_OPTIONS {
        let value = if *key == "elk.layered.spacing.nodeNodeBetweenLayers" {
            spacing.to_string()
        } else {
            (*value).to_string()
        };
        options.insert((*key).into(), Value::String(value));
    }
    Value::Object(options)
}

/// XML NCName-safe identifier: letters, digits, underscore, hyphen,
/// period; starts with a letter or underscore.
pub(crate) fn sanitize_id(value: &str) -> String {
    let mut text: String = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let valid_start = text
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_');
    if !valid_start {
        text = format!("n-{text}");
    }
    text
}

/// Ruby `String#inspect` over a JSON value (used in diagnostic
/// messages; the version error renders `"0.1"`, `nil`, ...).
pub(crate) fn inspect_value(value: &Value) -> String {
    match value {
        Value::Null => "nil".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => format!("\"{}\"", escape_inspect(text)),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(inspect_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, item)| format!("\"{}\"=>{}", escape_inspect(key), inspect_value(item)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn escape_inspect(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

// ---------------------------------------------------------------------
// Structural validation (Dim.errors)
// ---------------------------------------------------------------------

/// Structural validation against the DIM 0.2 vocabulary agreed in
/// etassia/docs#26. Returns human-readable errors; an empty list means
/// the document is structurally valid.
pub fn errors(document: &Value) -> Vec<String> {
    let mut list = Vec::new();
    validate_document(document, &mut list);
    list
}

fn validate_document(document: &Value, errors: &mut Vec<String>) {
    let Some(map) = document.as_object() else {
        errors.push("document must be a Hash".to_string());
        return;
    };
    check_keys(map, DOCUMENT_KEYS, "document", errors);
    if map.get("dim").and_then(Value::as_str) != Some(DIM_VERSION) {
        errors.push("document \"dim\" must be \"0.2\"".to_string());
    }
    let notation_ok = map
        .get("notation")
        .and_then(Value::as_str)
        .is_some_and(|notation| !notation.is_empty());
    if !notation_ok {
        errors.push("document \"notation\" must be a non-empty String".to_string());
    }
    for key in ["title", "description"] {
        if let Some(value) = map.get(key) {
            if !value.is_null() && !value.is_string() {
                errors.push(format!("document \"{key}\" must be a String"));
            }
        }
    }
    let Some(graph) = map.get("graph") else {
        errors.push("document \"graph\" must be a Hash".to_string());
        return;
    };
    let Some(graph) = graph.as_object() else {
        errors.push("document \"graph\" must be a Hash".to_string());
        return;
    };
    validate_graph(graph, errors);
}

fn validate_graph(graph: &Map<String, Value>, errors: &mut Vec<String>) {
    check_keys(graph, GRAPH_KEYS, "graph", errors);
    if !graph.get("id").is_some_and(Value::is_string) {
        errors.push("graph \"id\" must be a String".to_string());
    }
    if let Some(layout) = graph.get("layoutOptions") {
        if !layout.is_null() && !layout.is_object() {
            errors.push("graph \"layoutOptions\" must be a Hash".to_string());
        }
    }
    let empty = Vec::new();
    let children: &Vec<Value> = match graph.get("children") {
        None => {
            errors.push("graph \"children\" must be an Array".to_string());
            &empty
        }
        Some(Value::Array(items)) => items,
        Some(_) => {
            errors.push("graph \"children\" must be an Array".to_string());
            &empty
        }
    };
    let edges: &Vec<Value> = match graph.get("edges") {
        None => {
            errors.push("graph \"edges\" must be an Array".to_string());
            &empty
        }
        Some(Value::Array(items)) => items,
        Some(_) => {
            errors.push("graph \"edges\" must be an Array".to_string());
            &empty
        }
    };

    let mut node_ids: Vec<String> = Vec::new();
    for (index, node) in children.iter().enumerate() {
        validate_node(node, index, &mut node_ids, errors);
    }
    let dup_nodes = duplicates(&node_ids);
    if !dup_nodes.is_empty() {
        errors.push(format!(
            "duplicate node id {}",
            inspect_value(&Value::Array(
                dup_nodes
                    .iter()
                    .map(|id| Value::String(id.clone()))
                    .collect()
            ))
        ));
    }

    let mut edge_ids: Vec<String> = Vec::new();
    for (index, edge) in edges.iter().enumerate() {
        validate_edge(edge, index, &mut edge_ids, &node_ids, errors);
    }
    let dup_edges = duplicates(&edge_ids);
    if !dup_edges.is_empty() {
        errors.push(format!(
            "duplicate edge id {}",
            inspect_value(&Value::Array(
                dup_edges
                    .iter()
                    .map(|id| Value::String(id.clone()))
                    .collect()
            ))
        ));
    }
}

fn duplicates(ids: &[String]) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for id in ids {
        match counts.iter_mut().find(|(name, _)| name == id) {
            Some((_, count)) => *count += 1,
            None => counts.push((id.clone(), 1)),
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(name, _)| name)
        .collect()
}

fn validate_node(node: &Value, index: usize, node_ids: &mut Vec<String>, errors: &mut Vec<String>) {
    let Some(map) = node.as_object() else {
        errors.push(format!("node[{index}] must be a Hash"));
        return;
    };
    let label = format!("node[{index}]");
    check_keys(map, NODE_KEYS, &label, errors);
    let id = map.get("id").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| !id.is_empty()) {
        node_ids.push(id.to_string());
    } else {
        errors.push(format!("{label} id must be a non-empty String"));
    }
    for key in ["width", "height"] {
        let ok = map
            .get(key)
            .and_then(Value::as_f64)
            .is_some_and(|value| value > 0.0);
        if !ok {
            errors.push(format!("{label} {key} must be a positive number"));
        }
    }
    validate_enum(map, "shape", SHAPES, &label, errors);
    if map.contains_key("stroke") {
        validate_enum(map, "stroke", STROKES, &label, errors);
    }
    if map.contains_key("bars") {
        validate_enum(map, "bars", BARS, &label, errors);
    }
    if map.contains_key("frame") {
        validate_enum(map, "frame", FRAMES, &label, errors);
    }
    if let Some(divider) = map.get("divider") {
        if !divider.is_boolean() {
            errors.push(format!("{label} divider must be a boolean"));
        }
    }
    validate_content(map.get("content"), &label, errors);
    if let Some(link) = map.get("link") {
        validate_link(link, &label, errors);
    }
}

fn validate_content(content: Option<&Value>, label: &str, errors: &mut Vec<String>) {
    let Some(Value::Array(blocks)) = content else {
        errors.push(format!("{label} content must be a non-empty Array"));
        return;
    };
    if blocks.is_empty() {
        errors.push(format!("{label} content must be a non-empty Array"));
        return;
    }
    for (block_index, block) in blocks.iter().enumerate() {
        let entry = format!("{label}.content[{block_index}]");
        let Some(map) = block.as_object() else {
            errors.push(format!("{entry} must be a Hash"));
            continue;
        };
        check_keys(map, &["kind", "text", "role"], &entry, errors);
        if map.get("kind").and_then(Value::as_str) != Some("label") {
            errors.push(format!("{entry} kind must be \"label\""));
        }
        if !map.get("text").is_some_and(Value::is_string) {
            errors.push(format!("{entry} text must be a String"));
        }
        let role = map.get("role").and_then(Value::as_str);
        if role.is_none() {
            errors.push(format!("{entry} role must be a String"));
        }
        if !role.is_some_and(|role| CONTENT_ROLES.contains(&role)) {
            errors.push(format!(
                "{entry} role must be one of {}",
                CONTENT_ROLES.join(", ")
            ));
        }
    }
}

fn validate_edge(
    edge: &Value,
    index: usize,
    edge_ids: &mut Vec<String>,
    node_ids: &[String],
    errors: &mut Vec<String>,
) {
    let Some(map) = edge.as_object() else {
        errors.push(format!("edge[{index}] must be a Hash"));
        return;
    };
    let label = format!("edge[{index}]");
    check_keys(map, EDGE_KEYS, &label, errors);
    let id = map.get("id").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| !id.is_empty()) {
        edge_ids.push(id.to_string());
    } else {
        errors.push(format!("{label} id must be a non-empty String"));
    }
    validate_endpoints(map, "sources", &label, node_ids, errors);
    validate_endpoints(map, "targets", &label, node_ids, errors);
    if map.contains_key("style") {
        validate_enum(map, "style", STYLES, &label, errors);
    }
    if map.contains_key("line") {
        validate_enum(map, "line", LINES, &label, errors);
    }
    if let Some(ends) = map.get("ends") {
        validate_ends(ends, &label, errors);
    }
    if let Some(labels) = map.get("labels") {
        validate_labels(labels, &label, errors);
    }
    if let Some(link) = map.get("link") {
        validate_link(link, &label, errors);
    }
}

fn validate_endpoints(
    edge: &Map<String, Value>,
    key: &str,
    label: &str,
    node_ids: &[String],
    errors: &mut Vec<String>,
) {
    let Some(Value::Array(values)) = edge.get(key) else {
        errors.push(format!("{label} {key} must be a non-empty Array"));
        return;
    };
    if values.is_empty() {
        errors.push(format!("{label} {key} must be a non-empty Array"));
        return;
    }
    for endpoint in values {
        let known = endpoint
            .as_str()
            .is_some_and(|endpoint| node_ids.iter().any(|id| id == endpoint));
        if !known {
            errors.push(format!(
                "{label} {key} entry {} is not a node id",
                inspect_value(endpoint)
            ));
        }
    }
}

fn validate_ends(ends: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(map) = ends.as_object() else {
        errors.push(format!("{label} ends must be a Hash"));
        return;
    };
    check_keys(map, &["source", "target"], &format!("{label}.ends"), errors);
    for side in ["source", "target"] {
        if map.contains_key(side) {
            validate_enum(map, side, END_STYLES, &format!("{label}.ends"), errors);
        }
    }
}

fn validate_labels(labels: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(Value::Array(entries)) = Some(labels) else {
        errors.push(format!("{label} labels must be an Array"));
        return;
    };
    for (index, entry) in entries.iter().enumerate() {
        let name = format!("{label}.labels[{index}]");
        let Some(map) = entry.as_object() else {
            errors.push(format!("{name} must be a Hash"));
            continue;
        };
        check_keys(map, LABEL_KEYS, &name, errors);
        if !map.get("text").is_some_and(Value::is_string) {
            errors.push(format!("{name} text must be a String"));
        }
        if map.contains_key("placement") {
            validate_placement(map.get("placement"), &name, errors);
        }
        if map.contains_key("side") {
            validate_enum(map, "side", SIDES, &name, errors);
        }
        if let Some(offset) = map.get("offset") {
            if !offset.is_number() {
                errors.push(format!("{name} offset must be a number"));
            }
        }
        if let Some(role) = map.get("role") {
            if !role.is_string() {
                errors.push(format!("{name} role must be a String"));
            }
        }
    }
}

fn validate_placement(value: Option<&Value>, label: &str, errors: &mut Vec<String>) {
    let allowed = match value {
        Some(Value::String(text)) => PLACEMENTS.contains(&text.as_str()),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|v| (0.0..=1.0).contains(&v)),
        _ => false,
    };
    if !allowed {
        errors.push(format!(
            "{label} placement must be source/middle/target or 0..1"
        ));
    }
}

fn validate_link(link: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(map) = link.as_object() else {
        errors.push(format!("{label} link must be a Hash"));
        return;
    };
    check_keys(map, LINK_KEYS, &format!("{label}.link"), errors);
    let href_ok = map
        .get("href")
        .and_then(Value::as_str)
        .is_some_and(|href| !href.is_empty());
    if !href_ok {
        errors.push(format!("{label}.link href must be a non-empty String"));
    }
    for key in ["title", "target"] {
        if let Some(value) = map.get(key) {
            if !value.is_null() && !value.is_string() {
                errors.push(format!("{label}.link {key} must be a String"));
            }
        }
    }
}

fn validate_enum(
    hash: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
    label: &str,
    errors: &mut Vec<String>,
) {
    let ok = hash
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|value| allowed.contains(&value));
    if !ok {
        errors.push(format!(
            "{label} {key} must be one of {}",
            allowed.join(", ")
        ));
    }
}

fn check_keys(hash: &Map<String, Value>, allowed: &[&str], label: &str, errors: &mut Vec<String>) {
    let mut extra: Vec<&str> = hash
        .keys()
        .map(String::as_str)
        .filter(|key| !allowed.contains(key))
        .collect();
    if extra.is_empty() {
        return;
    }
    extra.sort_unstable();
    errors.push(format!(
        "{label} has unknown field(s): {}",
        extra.join(", ")
    ));
}
