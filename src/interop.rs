//! The remaining export faces (expressir#641): a port of
//! `Expressir::Interop::Owl` (OWL 2 / RDF Turtle), `Interop::JsonSchema`
//! (JSON Schema 2020-12) and `Express::InterfaceDot` (the eeng
//! interface GraphViz emitter) over the model-hash wire. The
//! `*_json` entries are the delegation faces; the parity gate
//! replays the ruby lanes byte-for-byte.

use serde_json::{json, Map, Value};

pub mod expressg;

// ---------------------------------------------------------------------
// InterfaceDot
// ---------------------------------------------------------------------

/// The ruby InterfaceDot#write options.
pub struct DotOptions<'a> {
    pub iface: &'a str,
    pub uf_color: &'a str,
    pub rf_color: &'a str,
    pub depth: Option<usize>,
    pub prune: &'a [String],
    pub version: &'a str,
}

/// The ruby InterfaceDot#write.
pub fn interface_dot(repository: &Value, root_schema: usize, options: &DotOptions) -> String {
    let schemas: Vec<&Value> = repository
        .get("schemas")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter(|s| !s.is_null())
        .collect();
    let by_name: std::collections::HashMap<String, &Value> = schemas
        .iter()
        .filter_map(|s| {
            s.get("id")
                .and_then(Value::as_str)
                .map(|id| (id.to_lowercase(), *s))
        })
        .collect();

    let root_key = schemas
        .get(root_schema)
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();

    // BFS collect: visited, edges.
    let mut visited: Vec<String> = Vec::new();
    let mut edges: Vec<(String, String, String, bool)> = Vec::new(); // (kind, from, to, items)
    let mut queue: std::collections::VecDeque<(String, usize)> = std::collections::VecDeque::new();
    queue.push_back((root_key.clone(), 0));
    while let Some((key, level)) = queue.pop_front() {
        if visited.contains(&key) || options.prune.contains(&key) {
            continue;
        }
        visited.push(key.clone());
        let Some(schema) = by_name.get(&key) else {
            continue;
        };
        for iface_node in schema
            .get("interfaces")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            let Some(target_name) = iface_node
                .get("schema")
                .and_then(|s| {
                    if s.is_string() {
                        s.as_str()
                    } else {
                        s.get("id").and_then(Value::as_str)
                    }
                })
                .map(str::to_string)
            else {
                continue;
            };
            let tkey = target_name.to_lowercase();
            if options.prune.contains(&tkey) || tkey == key {
                continue;
            }
            let class = iface_node
                .get("_class")
                .and_then(Value::as_str)
                .unwrap_or("");
            let kind = if class.ends_with("Interface") {
                let kind_attr = iface_node.get("kind").and_then(Value::as_str).unwrap_or("");
                if kind_attr == "REFERENCE" {
                    "ref"
                } else {
                    "use"
                }
            } else {
                "use"
            };
            if options.iface == "use" && kind != "use" {
                continue;
            }
            if options.iface == "ref" && kind != "ref" {
                continue;
            }
            let items = iface_node
                .get("items")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty());
            let edge = (kind.to_string(), key.clone(), tkey.clone(), items);
            if !edges.contains(&edge) {
                edges.push(edge);
            }
            if options.depth.is_some_and(|d| level + 1 >= d) {
                continue;
            }
            if by_name.contains_key(&tkey) {
                queue.push_back((tkey, level + 1));
            }
        }
    }

    let mut out = String::new();
    out.push_str("// -*- Mode: Dot -*-\n\n");
    out.push_str("// Dot File Written by Expressir\n");
    out.push_str(&format!("//    {}\n", options.version));
    out.push_str("\ndigraph interfaces {\n");
    out.push_str("  node [shape=none];\n");
    if options.iface == "both" || options.iface == "use" {
        out.push_str(&format!("  edge [color={}];\n", options.uf_color));
        for (kind, from, to, items) in &edges {
            if kind != "use" {
                continue;
            }
            let head = if *items { "curve" } else { "normal" };
            out.push_str(&format!("  {from} -> {to} [arrowhead={head}];\n"));
        }
    }
    if options.iface == "both" || options.iface == "ref" {
        out.push_str(&format!("  edge [color={}];\n", options.rf_color));
        for (kind, from, to, items) in &edges {
            if kind != "ref" {
                continue;
            }
            let head = if *items { "curve" } else { "normal" };
            out.push_str(&format!("  {from} -> {to} [arrowhead={head}];\n"));
        }
    }
    out.push_str("}\n");
    out
}

/// The `interface_dot` FFI options — the JSON form of [`DotOptions`].
/// Defaults match the ruby `InterfaceDot#initialize`: `iface` "both",
/// `uf_color` "blue", `rf_color` "green", `depth` null (no limit),
/// `prune` empty, and the engine version for the header line. `prune`
/// names are lowercased like the ruby constructor.
struct DotOptionsJson {
    iface: String,
    uf_color: String,
    rf_color: String,
    depth: Option<usize>,
    prune: Vec<String>,
    version: String,
}

fn string_option(map: &Map<String, Value>, key: &str, default: &str) -> Result<String, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(default.to_string()),
        Some(value) => value
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("options json: {key} must be a string")),
    }
}

impl DotOptionsJson {
    /// `options_json` None, empty, or JSON null selects the defaults;
    /// an object may carry any subset of the [`DotOptions`] fields
    /// (null values also mean the default). Malformed JSON, a
    /// non-object, or a field of the wrong type is an error.
    fn from_json(options_json: Option<&str>) -> Result<Self, String> {
        let mut options = DotOptionsJson {
            iface: "both".to_string(),
            uf_color: "blue".to_string(),
            rf_color: "green".to_string(),
            depth: None,
            prune: Vec::new(),
            version: crate::VERSION.to_string(),
        };
        let Some(text) = options_json.filter(|text| !text.trim().is_empty()) else {
            return Ok(options);
        };
        let value: Value = serde_json::from_str(text).map_err(|e| format!("options json: {e}"))?;
        if value.is_null() {
            return Ok(options);
        }
        let Some(map) = value.as_object() else {
            return Err("options json: expected an object or null".to_string());
        };
        let iface = string_option(map, "iface", "both")?;
        if !matches!(iface.as_str(), "both" | "use" | "ref") {
            return Err(format!(
                "options json: iface must be \"both\", \"use\" or \"ref\" (got {iface:?})"
            ));
        }
        options.iface = iface;
        options.uf_color = string_option(map, "uf_color", "blue")?;
        options.rf_color = string_option(map, "rf_color", "green")?;
        options.version = string_option(map, "version", crate::VERSION)?;
        match map.get("depth") {
            None | Some(Value::Null) => {}
            Some(value) => {
                options.depth = Some(
                    value
                        .as_u64()
                        .ok_or("options json: depth must be a non-negative integer or null")?
                        as usize,
                );
            }
        }
        match map.get("prune") {
            None | Some(Value::Null) => {}
            Some(value) => {
                let items = value
                    .as_array()
                    .ok_or("options json: prune must be an array of strings")?;
                let mut prune = Vec::with_capacity(items.len());
                for item in items {
                    let name = item
                        .as_str()
                        .ok_or("options json: prune must be an array of strings")?;
                    prune.push(name.to_lowercase());
                }
                options.prune = prune;
            }
        }
        Ok(options)
    }
}

/// The delegation entry: a repository wire (`{ "schemas": [...] }` or
/// a full ExpFile wire), the root schema index, and the options JSON
/// (`iface`, `uf_color`, `rf_color`, `depth`, `prune`, `version`; None
/// or empty = ruby defaults) in, the GraphViz DOT text out.
pub fn interface_dot_json(
    repository_json: &str,
    root_schema: usize,
    options_json: Option<&str>,
) -> Result<String, String> {
    let repository: Value =
        serde_json::from_str(repository_json).map_err(|e| format!("repository json: {e}"))?;
    let options = DotOptionsJson::from_json(options_json)?;
    Ok(interface_dot(
        &repository,
        root_schema,
        &DotOptions {
            iface: &options.iface,
            uf_color: &options.uf_color,
            rf_color: &options.rf_color,
            depth: options.depth,
            prune: &options.prune,
            version: &options.version,
        },
    ))
}

// ---------------------------------------------------------------------
// Interop::Owl
// ---------------------------------------------------------------------

const OWL_PREFIXES: &[(&str, &str)] = &[
    ("owl", "http://www.w3.org/2002/07/owl#"),
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
];

const OWL_VOCAB_PREFIX: &str = "express";
const OWL_VOCAB_IRI: &str = "https://expressir.org/owl/express#";
const OWL_SCHEMA_PTR: &str = "/schemas/0";
const OWL_DECL_ATTRIBUTE: &str = "Expressir::Model::Declarations::Attribute";
const OWL_DECL_DERIVED: &str = "Expressir::Model::Declarations::DerivedAttribute";
const OWL_DECL_INVERSE: &str = "Expressir::Model::Declarations::InverseAttribute";

fn primitive_range(class: &str) -> Option<&'static str> {
    match class {
        "Expressir::Model::DataTypes::Integer" => Some("xsd:integer"),
        "Expressir::Model::DataTypes::Real" | "Expressir::Model::DataTypes::Number" => {
            Some("xsd:double")
        }
        "Expressir::Model::DataTypes::String" => Some("xsd:string"),
        "Expressir::Model::DataTypes::Boolean" | "Expressir::Model::DataTypes::Logical" => {
            Some("xsd:boolean")
        }
        "Expressir::Model::DataTypes::Binary" => Some("xsd:hexBinary"),
        _ => None,
    }
}

fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

fn owl_block(predicates: &[String], subject: Option<&str>) -> String {
    let mut lines: Vec<String> = Vec::new();
    match subject {
        Some(subject) => lines.push(format!("{subject} {}", predicates[0])),
        None => lines.push(predicates[0].clone()),
    }
    for line in &predicates[1..] {
        lines.push(format!("    {line}"));
    }
    format!("{} .", lines.join(" ;\n"))
}

fn owl_null() -> &'static Value {
    static NULL: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    NULL.get_or_init(|| Value::Null)
}

fn owl_join(base: &str, field: &str) -> String {
    format!("{base}/{field}")
}

fn owl_push_unique(list: &mut Vec<String>, item: String) {
    if !list.iter().any(|existing| existing == &item) {
        list.push(item);
    }
}

fn owl_ruby_strip(text: &str) -> &str {
    text.trim_matches(|c: char| matches!(c, '\0' | '\t' | '\n' | '\x0b' | '\x0c' | '\r' | ' '))
}

fn owl_ruby_to_i(text: &str) -> i64 {
    let trimmed = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let mut chars = trimmed.chars().peekable();
    let mut negative = false;
    if let Some(&ch) = chars.peek() {
        if ch == '+' || ch == '-' {
            negative = ch == '-';
            chars.next();
        }
    }
    let mut value: i64 = 0;
    let mut digits = 0usize;
    for ch in chars {
        match ch.to_digit(10) {
            Some(digit) => {
                value = value.saturating_mul(10).saturating_add(i64::from(digit));
                digits += 1;
            }
            None => break,
        }
    }
    if digits == 0 {
        0
    } else if negative {
        -value
    } else {
        value
    }
}

/// The Ruby `Interop::Owl` exporter over the schema wire. The wrapped
/// root (`{"schemas": [schema]}`) lets the same node pointers drive both
/// the mapping and `Expressir::Express::Formatter` over the wire.
struct OwlExporter {
    root: Value,
    base_iri: String,
    uses_vocabulary: std::cell::Cell<bool>,
    entities: Vec<String>,
    types: Vec<String>,
    subtype_constraints: Vec<String>,
    rules: Vec<String>,
    subtype_constraint_nodes: std::collections::HashMap<String, String>,
    global_rule_nodes: std::collections::HashMap<String, String>,
    entity_constraints: std::collections::HashMap<String, Vec<String>>,
    explicit_attribute_index: std::collections::HashMap<String, Vec<(String, String)>>,
    forward_functional: std::collections::HashSet<String>,
    attribute_local_names: std::collections::HashMap<String, String>,
}

impl OwlExporter {
    fn with_root(root: Value, base_iri: &str) -> Self {
        let mut exporter = Self {
            root,
            base_iri: base_iri.to_string(),
            uses_vocabulary: std::cell::Cell::new(false),
            entities: Vec::new(),
            types: Vec::new(),
            subtype_constraints: Vec::new(),
            rules: Vec::new(),
            subtype_constraint_nodes: std::collections::HashMap::new(),
            global_rule_nodes: std::collections::HashMap::new(),
            entity_constraints: std::collections::HashMap::new(),
            explicit_attribute_index: std::collections::HashMap::new(),
            forward_functional: std::collections::HashSet::new(),
            attribute_local_names: std::collections::HashMap::new(),
        };
        exporter.entities = exporter.array_ptrs(OWL_SCHEMA_PTR, "entities");
        exporter.types = exporter.array_ptrs(OWL_SCHEMA_PTR, "types");
        exporter.subtype_constraints = exporter.array_ptrs(OWL_SCHEMA_PTR, "subtype_constraints");
        exporter.rules = exporter.array_ptrs(OWL_SCHEMA_PTR, "rules");
        exporter.index_nodes();
        exporter.explicit_attribute_index = exporter.build_explicit_attribute_index();
        exporter.forward_functional = exporter.build_forward_functional();
        exporter.attribute_local_names = exporter.build_attribute_local_names();
        exporter
    }

    // ---- JSON pointer helpers ----

    fn at(&self, ptr: &str) -> &Value {
        match self.root.pointer(ptr) {
            Some(value) => value,
            None => owl_null(),
        }
    }

    fn class_at(&self, ptr: &str) -> &str {
        self.at(ptr)
            .get("_class")
            .and_then(Value::as_str)
            .unwrap_or("")
    }

    fn id_or_default(&self, ptr: &str) -> &str {
        self.at(ptr).get("id").and_then(Value::as_str).unwrap_or("")
    }

    fn is_true(&self, ptr: &str, key: &str) -> bool {
        self.at(ptr).get(key).and_then(Value::as_bool) == Some(true)
    }

    fn array_ptrs(&self, base: &str, key: &str) -> Vec<String> {
        match self.at(base).get(key) {
            Some(Value::Array(items)) => (0..items.len())
                .map(|index| format!("{base}/{key}/{index}"))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn node_suffix(&self, ptr: &str, index: usize) -> String {
        match self.at(ptr).get("id").and_then(Value::as_str) {
            Some(id) => id.to_string(),
            None => (index + 1).to_string(),
        }
    }

    fn reference_id(&self, ptr: &str) -> Option<String> {
        let node = self.at(ptr);
        if node.is_null() {
            return None;
        }
        match self.class_at(ptr) {
            "Expressir::Model::References::SimpleReference" => {
                node.get("id").and_then(Value::as_str).map(str::to_string)
            }
            "Expressir::Model::References::AttributeReference" => {
                self.reference_id(&owl_join(ptr, "attribute"))
            }
            "Expressir::Model::Literals::Integer" => Some(
                node.get("value")
                    .map(|value| match value {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default(),
            ),
            _ => match node {
                Value::String(text) => Some(text.clone()),
                _ => None,
            },
        }
    }

    fn resolve_reference_ptr(&self, reference_ptr: &str) -> Option<String> {
        let id = self.reference_id(reference_ptr)?;
        if id.is_empty() {
            // Ruby `schema.find("")` returns the schema itself.
            return Some(OWL_SCHEMA_PTR.to_string());
        }
        let parts: Vec<String> = id
            .to_lowercase()
            .split('.')
            .map(|part| {
                if part.starts_with("__") {
                    part.to_string()
                } else {
                    part.rsplit(':').next().unwrap_or(part).to_string()
                }
            })
            .collect();
        if let Some(ptr) = self.resolve_schema_path(OWL_SCHEMA_PTR, &parts) {
            return Some(ptr);
        }
        // `ModelElement#find` climbs to the enclosing ExpFile, whose
        // children are the file's schemas (schema.member paths).
        if parts.len() == 1 {
            if let Some(schema_ptr) = self.find_root_schema_by_id(&parts[0]) {
                return Some(schema_ptr);
            }
        } else if let Some(schema_ptr) = self.find_root_schema_by_id(&parts[0]) {
            if let Some(ptr) = self.resolve_schema_path(&schema_ptr, &parts[1..]) {
                return Some(ptr);
            }
        }
        None
    }

    fn resolve_schema_path(&self, schema_ptr: &str, parts: &[String]) -> Option<String> {
        let first = parts.first()?;
        let ptr = self.lookup_schema_child(schema_ptr, first)?;
        if parts.len() == 1 {
            return Some(ptr);
        }
        None
    }

    fn find_root_schema_by_id(&self, key: &str) -> Option<String> {
        let schemas = self.root.get("schemas").and_then(Value::as_array)?;
        let mut found = None;
        for (index, schema) in schemas.iter().enumerate() {
            if schema
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.to_lowercase() == key)
            {
                found = Some(format!("/schemas/{index}"));
            }
        }
        found
    }

    fn lookup_schema_child(&self, schema_ptr: &str, key: &str) -> Option<String> {
        for (id, ptr) in self.schema_safe_children(schema_ptr) {
            if id == key {
                return Some(ptr);
            }
        }
        let mut found = None;
        for (alias, base_ptr) in self.interfaced_items_for_schema(schema_ptr) {
            if alias == key {
                found = Some(base_ptr);
            }
        }
        found
    }

    fn schema_safe_children(&self, schema_ptr: &str) -> Vec<(String, String)> {
        let mut children: Vec<(String, String)> = Vec::new();
        self.push_children_with_ids(schema_ptr, "constants", &mut children);
        let types = self.array_ptrs(schema_ptr, "types");
        for ptr in &types {
            if let Some(id) = self.at(ptr).get("id").and_then(Value::as_str) {
                children.push((id.to_lowercase(), ptr.clone()));
            }
        }
        for type_ptr in &types {
            let underlying_ptr = owl_join(type_ptr, "underlying_type");
            if self.class_at(&underlying_ptr) == "Expressir::Model::DataTypes::Enumeration" {
                for item_ptr in self.array_ptrs(&underlying_ptr, "items") {
                    if let Some(id) = self.at(&item_ptr).get("id").and_then(Value::as_str) {
                        children.push((id.to_lowercase(), item_ptr));
                    }
                }
            }
        }
        for key in [
            "entities",
            "subtype_constraints",
            "functions",
            "rules",
            "procedures",
            "remark_items",
        ] {
            self.push_children_with_ids(schema_ptr, key, &mut children);
        }
        children
    }

    fn push_children_with_ids(&self, schema_ptr: &str, key: &str, out: &mut Vec<(String, String)>) {
        for ptr in self.array_ptrs(schema_ptr, key) {
            if let Some(id) = self.at(&ptr).get("id").and_then(Value::as_str) {
                out.push((id.to_lowercase(), ptr));
            }
        }
    }

    fn interfaced_items_for_schema(&self, schema_ptr: &str) -> Vec<(String, String)> {
        let mut items = Vec::new();
        for interface_ptr in self.array_ptrs(schema_ptr, "interfaces") {
            let mut visited = std::collections::HashSet::new();
            items.extend(self.interface_items(&interface_ptr, &mut visited));
        }
        items
    }

    fn interface_items(
        &self,
        interface_ptr: &str,
        visited: &mut std::collections::HashSet<String>,
    ) -> Vec<(String, String)> {
        let Some(schema_name) = self.reference_id(&owl_join(interface_ptr, "schema")) else {
            return Vec::new();
        };
        let schema_key = schema_name.to_lowercase();
        let Some(foreign_ptr) = self.find_root_schema_by_id(&schema_key) else {
            return Vec::new();
        };
        if visited.contains(&schema_key) {
            return Vec::new();
        }
        visited.insert(schema_key);
        let kind = self
            .at(interface_ptr)
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("");
        let reference_kind = kind == "REFERENCE";
        let foreign_children = self.schema_safe_children(&foreign_ptr);
        let mut by_id: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for (id, ptr) in &foreign_children {
            by_id.insert(id.clone(), ptr.clone());
        }
        let item_ptrs = self.array_ptrs(interface_ptr, "items");
        let mut own: Vec<(String, String)> = Vec::new();
        if item_ptrs.is_empty() {
            if !reference_kind {
                for (id, ptr) in &foreign_children {
                    if self.is_interfacable_class(reference_kind, self.class_at(ptr)) {
                        own.push((id.clone(), ptr.clone()));
                    }
                }
            }
        } else {
            for item_ptr in &item_ptrs {
                let Some(ref_id) = self.reference_id(&owl_join(item_ptr, "ref")) else {
                    continue;
                };
                let Some(base_ptr) = by_id.get(&ref_id.to_lowercase()) else {
                    continue;
                };
                if !self.is_interfacable_class(reference_kind, self.class_at(base_ptr)) {
                    continue;
                }
                let alias = match self.at(item_ptr).get("id").and_then(Value::as_str) {
                    Some(id) => id.to_lowercase(),
                    None => self.id_or_default(base_ptr).to_lowercase(),
                };
                own.push((alias, base_ptr.clone()));
            }
        }
        let mut out = own;
        for foreign_iface_ptr in self.array_ptrs(&foreign_ptr, "interfaces") {
            let foreign_kind = self
                .at(&foreign_iface_ptr)
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("");
            if foreign_kind == "USE" {
                let foreign_items = self.interface_items(&foreign_iface_ptr, visited);
                if !foreign_items.is_empty() {
                    out.extend(foreign_items);
                }
            }
        }
        out
    }

    fn is_interfacable_class(&self, reference_kind: bool, class: &str) -> bool {
        if reference_kind {
            matches!(
                class,
                "Expressir::Model::Declarations::Constant"
                    | "Expressir::Model::Declarations::Entity"
                    | "Expressir::Model::Declarations::Function"
                    | "Expressir::Model::Declarations::Procedure"
                    | "Expressir::Model::Declarations::Type"
            )
        } else {
            matches!(
                class,
                "Expressir::Model::Declarations::Entity" | "Expressir::Model::Declarations::Type"
            )
        }
    }

    fn find_entity(&self, id: Option<&str>) -> Option<String> {
        let id = id?;
        let key = id.to_lowercase();
        self.entities
            .iter()
            .find(|ptr| self.id_or_default(ptr).to_lowercase() == key)
            .cloned()
    }

    fn find_entity_by_key(&self, key: &str) -> Option<String> {
        self.entities
            .iter()
            .find(|ptr| {
                self.at(ptr)
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.to_lowercase() == key)
            })
            .cloned()
    }

    // ---- vocabulary ----

    fn vocab_predicate(&self, name: &str) -> String {
        self.uses_vocabulary.set(true);
        format!("{OWL_VOCAB_PREFIX}:{name}")
    }

    fn vocab_literal(&self, name: &str, value: Option<&str>) -> Option<String> {
        let value = value?;
        if value.is_empty() {
            return None;
        }
        Some(format!("{} {}", self.vocab_predicate(name), quote(value)))
    }

    fn safe_format(&self, ptr: &str) -> Option<String> {
        let node = self.root.pointer(ptr)?;
        if node.is_null() {
            return None;
        }
        let text = crate::formatter::format_flavored(&self.root, ptr, "{}").ok()?;
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    fn vocab_expression(&self, ptr: &str) -> Option<String> {
        let text = self.safe_format(ptr)?;
        Some(format!(
            "{} {}",
            self.vocab_predicate("expression"),
            quote(&text)
        ))
    }

    fn vocab_source(&self, ptr: &str) -> Option<String> {
        let text = self.safe_format(ptr)?;
        let stripped = owl_ruby_strip(&text);
        if stripped.is_empty() {
            return None;
        }
        Some(format!(
            "{} {}",
            self.vocab_predicate("source"),
            quote(stripped)
        ))
    }

    fn boolean_literal(value: bool) -> String {
        format!("\"{}\"^^xsd:boolean", if value { "true" } else { "false" })
    }

    fn type_characteristics(characteristics: &[&str]) -> String {
        if characteristics.is_empty() {
            String::new()
        } else {
            format!(", {}", characteristics.join(", "))
        }
    }

    // ---- indexing ----

    fn index_nodes(&mut self) {
        let mut constraint_nodes = std::collections::HashMap::new();
        for (index, ptr) in self.subtype_constraints.iter().enumerate() {
            constraint_nodes.insert(
                ptr.clone(),
                format!("subtype_constraint_{}", self.node_suffix(ptr, index)),
            );
        }
        self.subtype_constraint_nodes = constraint_nodes;
        let mut global_nodes = std::collections::HashMap::new();
        for (index, ptr) in self.rules.iter().enumerate() {
            global_nodes.insert(
                ptr.clone(),
                format!("rule_{}", self.node_suffix(ptr, index)),
            );
        }
        self.global_rule_nodes = global_nodes;
        let mut entity_constraints: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for ptr in &self.subtype_constraints {
            if let Some(entity_ptr) = self.constraint_entity(ptr) {
                let key = self.id_or_default(&entity_ptr).to_lowercase();
                entity_constraints.entry(key).or_default().push(ptr.clone());
            }
        }
        self.entity_constraints = entity_constraints;
    }

    fn build_explicit_attribute_index(
        &self,
    ) -> std::collections::HashMap<String, Vec<(String, String)>> {
        let mut index: std::collections::HashMap<String, Vec<(String, String)>> =
            std::collections::HashMap::new();
        for entity_ptr in &self.entities {
            for attr_ptr in self.explicit_attribute_ptrs(entity_ptr) {
                if let Some(id) = self.at(&attr_ptr).get("id").and_then(Value::as_str) {
                    index
                        .entry(id.to_lowercase())
                        .or_default()
                        .push((entity_ptr.clone(), attr_ptr));
                }
            }
        }
        index
    }

    fn build_forward_functional(&self) -> std::collections::HashSet<String> {
        let mut functional = std::collections::HashSet::new();
        for entity_ptr in &self.entities {
            for attr_ptr in self.attribute_items(entity_ptr) {
                if self.class_at(&attr_ptr) != OWL_DECL_INVERSE {
                    continue;
                }
                let Some((_, forward_ptr)) = self.inverse_target_for(&attr_ptr) else {
                    continue;
                };
                if self
                    .aggregate_type(&owl_join(&forward_ptr, "type"), &[])
                    .is_none()
                {
                    functional.insert(forward_ptr);
                }
            }
        }
        functional
    }

    fn build_attribute_local_names(&self) -> std::collections::HashMap<String, String> {
        let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut used: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        let mut pending: Vec<(String, String)> = Vec::new();
        for entity_ptr in &self.entities {
            for attr_ptr in self.attribute_items(entity_ptr) {
                if !self.attribute_declaration(&attr_ptr) {
                    continue;
                }
                if let Some(id) = self.at(&attr_ptr).get("id").and_then(Value::as_str) {
                    *counts.entry(id.to_lowercase()).or_insert(0) += 1;
                }
                if self.class_at(&attr_ptr) == OWL_DECL_ATTRIBUTE {
                    let id = self.id_or_default(&attr_ptr).to_string();
                    used.insert(id.to_lowercase(), true);
                    names.insert(attr_ptr, id);
                } else {
                    pending.push((entity_ptr.clone(), attr_ptr));
                }
            }
        }
        for (entity_ptr, attr_ptr) in pending {
            let id = self.id_or_default(&attr_ptr).to_string();
            let local = if !id.is_empty()
                && counts.get(&id.to_lowercase()).copied().unwrap_or(0) == 1
                && !used.get(&id.to_lowercase()).copied().unwrap_or(false)
            {
                id
            } else {
                let base = format!("{}_{}", self.id_or_default(&entity_ptr), id);
                self.unique_local_name(&base, &used)
            };
            used.insert(local.to_lowercase(), true);
            names.insert(attr_ptr, local);
        }
        names
    }

    fn unique_local_name(
        &self,
        base: &str,
        used: &std::collections::HashMap<String, bool>,
    ) -> String {
        if !used.get(&base.to_lowercase()).copied().unwrap_or(false) {
            return base.to_string();
        }
        let mut suffix = 2usize;
        loop {
            let candidate = format!("{base}_{suffix}");
            if !used
                .get(&candidate.to_lowercase())
                .copied()
                .unwrap_or(false)
            {
                return candidate;
            }
            suffix += 1;
        }
    }

    fn attribute_local_name(&self, attr_ptr: &str) -> String {
        if self.class_at(attr_ptr) == OWL_DECL_ATTRIBUTE {
            return self.id_or_default(attr_ptr).to_string();
        }
        self.attribute_local_names
            .get(attr_ptr)
            .cloned()
            .unwrap_or_else(|| self.id_or_default(attr_ptr).to_string())
    }

    // ---- export ----

    fn export(&self) -> String {
        let mut blocks = vec![self.ontology_block()];
        for type_ptr in &self.types {
            blocks.extend(self.type_blocks(type_ptr));
        }
        for entity_ptr in &self.entities {
            blocks.extend(self.entity_blocks(entity_ptr));
        }
        for constraint_ptr in &self.subtype_constraints {
            blocks.extend(self.subtype_constraint_blocks(constraint_ptr));
        }
        for rule_ptr in &self.rules {
            blocks.extend(self.global_rule_blocks(rule_ptr));
        }
        let mut prefixes = vec![format!("@prefix ex: <{}> .", self.base_iri)];
        if self.uses_vocabulary.get() {
            prefixes.push(format!("@prefix {OWL_VOCAB_PREFIX}: <{OWL_VOCAB_IRI}> ."));
        }
        for (name, iri) in OWL_PREFIXES {
            prefixes.push(format!("@prefix {name}: <{iri}> ."));
        }
        format!("{}\n\n{}", prefixes.join("\n"), blocks.join("\n"))
    }

    fn ontology_block(&self) -> String {
        let mut predicates = vec![
            "a owl:Ontology".to_string(),
            format!("rdfs:label {}", quote(self.id_or_default(OWL_SCHEMA_PTR))),
        ];
        for rule_ptr in &self.rules {
            let node = self
                .global_rule_nodes
                .get(rule_ptr)
                .cloned()
                .unwrap_or_default();
            predicates.push(format!("{} ex:{node}", self.vocab_predicate("rule")));
        }
        for constraint_ptr in &self.subtype_constraints {
            if self.constraint_entity(constraint_ptr).is_some() {
                continue;
            }
            predicates.push(format!(
                "{} ex:{}",
                self.vocab_predicate("subtypeConstraint"),
                self.subtype_constraint_node(constraint_ptr)
            ));
        }
        owl_block(&predicates, Some(&format!("<{}>", self.base_iri)))
    }

    fn type_blocks(&self, type_ptr: &str) -> Vec<String> {
        let type_id = self.id_or_default(type_ptr).to_string();
        let rules = self.array_ptrs(type_ptr, "where_rules");
        let (where_predicates, where_blocks) = self.where_rule_entries(&type_id, &rules);
        let underlying_ptr = owl_join(type_ptr, "underlying_type");
        let mut blocks = match self.class_at(&underlying_ptr) {
            "Expressir::Model::DataTypes::Enumeration" => {
                self.enumeration_blocks(&type_id, &underlying_ptr, &where_predicates)
            }
            "Expressir::Model::DataTypes::Select" => {
                vec![self.select_block(&type_id, &underlying_ptr, &where_predicates)]
            }
            _ => vec![self.defined_type_block(&type_id, &underlying_ptr, &where_predicates)],
        };
        blocks.extend(where_blocks);
        blocks
    }

    fn enumeration_blocks(
        &self,
        name: &str,
        enumeration_ptr: &str,
        extra_predicates: &[String],
    ) -> Vec<String> {
        let values = self.enumeration_values(enumeration_ptr, &mut Vec::new());
        let mut predicates = vec![
            "a owl:Class".to_string(),
            format!("rdfs:label {}", quote(name)),
        ];
        predicates.extend(extra_predicates.iter().cloned());
        let mut blocks = vec![owl_block(&predicates, Some(&format!("ex:{name}")))];
        for value in values {
            blocks.push(format!("ex:{value} a owl:NamedIndividual, ex:{name} ."));
        }
        blocks
    }

    fn enumeration_values(&self, enumeration_ptr: &str, seen: &mut Vec<String>) -> Vec<String> {
        if self.at(enumeration_ptr).is_null() || seen.iter().any(|item| item == enumeration_ptr) {
            return Vec::new();
        }
        seen.push(enumeration_ptr.to_string());
        let mut values: Vec<String> = Vec::new();
        let based_on_ptr = owl_join(enumeration_ptr, "based_on");
        if let Some(base_type_ptr) = self.resolve_reference_ptr(&based_on_ptr) {
            if self.class_at(&base_type_ptr) == "Expressir::Model::Declarations::Type" {
                let underlying_ptr = owl_join(&base_type_ptr, "underlying_type");
                if self.class_at(&underlying_ptr) == "Expressir::Model::DataTypes::Enumeration" {
                    values.extend(self.enumeration_values(&underlying_ptr, seen));
                }
            }
        }
        for item_ptr in self.array_ptrs(enumeration_ptr, "items") {
            if let Some(id) = self.at(&item_ptr).get("id").and_then(Value::as_str) {
                owl_push_unique(&mut values, id.to_string());
            }
        }
        values
    }

    fn select_block(&self, name: &str, select_ptr: &str, extra_predicates: &[String]) -> String {
        let items: Vec<String> = self
            .select_items(select_ptr, &mut Vec::new())
            .into_iter()
            .map(|item| format!("ex:{item}"))
            .collect();
        let mut predicates = vec![
            "a owl:Class".to_string(),
            format!("rdfs:label {}", quote(name)),
            format!(
                "owl:equivalentClass [ a owl:Class ; owl:unionOf ( {} ) ]",
                items.join(" ")
            ),
        ];
        predicates.extend(extra_predicates.iter().cloned());
        owl_block(&predicates, Some(&format!("ex:{name}")))
    }

    fn select_items(&self, select_ptr: &str, seen: &mut Vec<String>) -> Vec<String> {
        if self.at(select_ptr).is_null() || seen.iter().any(|item| item == select_ptr) {
            return Vec::new();
        }
        seen.push(select_ptr.to_string());
        let mut names: Vec<String> = Vec::new();
        let based_on_ptr = owl_join(select_ptr, "based_on");
        if let Some(base_type_ptr) = self.resolve_reference_ptr(&based_on_ptr) {
            if self.class_at(&base_type_ptr) == "Expressir::Model::Declarations::Type" {
                let underlying_ptr = owl_join(&base_type_ptr, "underlying_type");
                if self.class_at(&underlying_ptr) == "Expressir::Model::DataTypes::Select" {
                    names.extend(self.select_items(&underlying_ptr, seen));
                }
            }
        }
        for item_ptr in self.array_ptrs(select_ptr, "items") {
            if let Some(id) = self.at(&item_ptr).get("id").and_then(Value::as_str) {
                owl_push_unique(&mut names, id.to_string());
            }
        }
        names
    }

    fn defined_type_block(
        &self,
        name: &str,
        underlying_ptr: &str,
        extra_predicates: &[String],
    ) -> String {
        let class = self.class_at(underlying_ptr);
        let primitive = primitive_range(class);
        let mut lines = vec![
            format!(
                "a {}",
                if primitive.is_some() {
                    "rdfs:Datatype"
                } else {
                    "owl:Class"
                }
            ),
            format!("rdfs:label {}", quote(name)),
        ];
        if let Some(primitive) = primitive {
            lines.push(format!("owl:equivalentClass {primitive}"));
        } else if class == "Expressir::Model::References::SimpleReference" {
            lines.push(format!(
                "rdfs:subClassOf ex:{}",
                self.id_or_default(underlying_ptr)
            ));
        } else {
            lines.push("rdfs:subClassOf rdf:List".to_string());
        }
        if matches!(
            class,
            "Expressir::Model::DataTypes::Array"
                | "Expressir::Model::DataTypes::List"
                | "Expressir::Model::DataTypes::Set"
                | "Expressir::Model::DataTypes::Bag"
        ) {
            lines.extend(self.aggregate_predicates(underlying_ptr, None));
        }
        lines.extend(extra_predicates.iter().cloned());
        owl_block(&lines, Some(&format!("ex:{name}")))
    }

    fn entity_blocks(&self, entity_ptr: &str) -> Vec<String> {
        let entity_id = self.id_or_default(entity_ptr).to_string();
        let constraints = self
            .entity_constraints
            .get(&entity_id.to_lowercase())
            .cloned()
            .unwrap_or_default();
        let is_abstract = self.is_true(entity_ptr, "abstract")
            || constraints.iter().any(|ptr| self.is_true(ptr, "abstract"));
        let mut lines = vec![
            "a owl:Class".to_string(),
            format!("rdfs:label {}", quote(&entity_id)),
        ];
        let supertypes: Vec<String> = self
            .array_ptrs(entity_ptr, "subtype_of")
            .iter()
            .filter_map(|ptr| self.reference_id(ptr))
            .collect();
        if !supertypes.is_empty() {
            let parents: Vec<String> = supertypes
                .iter()
                .map(|parent| format!("ex:{parent}"))
                .collect();
            lines.push(format!("rdfs:subClassOf {}", parents.join(", ")));
        }
        if is_abstract {
            lines.push(format!(
                "rdfs:comment {}",
                quote("EXPRESS ABSTRACT SUPERTYPE")
            ));
        }
        let expression_ptr = owl_join(entity_ptr, "supertype_expression");
        if !self.at(&expression_ptr).is_null() {
            if let Some(text) = self.safe_format(&expression_ptr) {
                if !text.is_empty() {
                    lines.push(format!(
                        "{} {}",
                        self.vocab_predicate("supertypeExpression"),
                        quote(&text)
                    ));
                }
            }
            lines.extend(self.supertype_axioms(&expression_ptr));
        }
        for constraint_ptr in &constraints {
            lines.push(format!(
                "{} ex:{}",
                self.vocab_predicate("subtypeConstraint"),
                self.subtype_constraint_node(constraint_ptr)
            ));
            lines.extend(self.subtype_constraint_axioms(constraint_ptr));
        }
        let where_rules = self.array_ptrs(entity_ptr, "where_rules");
        let (where_predicates, mut rule_blocks) = self.where_rule_entries(&entity_id, &where_rules);
        lines.extend(where_predicates);
        for (index, rule_ptr) in self
            .array_ptrs(entity_ptr, "unique_rules")
            .iter()
            .enumerate()
        {
            let node = format!("{entity_id}_unique_{}", self.node_suffix(rule_ptr, index));
            lines.push(format!("{} ex:{node}", self.vocab_predicate("uniqueRule")));
            let keys = self.unique_rule_attributes(entity_ptr, rule_ptr);
            if !keys.is_empty() {
                let items: Vec<String> = keys.iter().map(|key| format!("ex:{key}")).collect();
                lines.push(format!("owl:hasKey ( {} )", items.join(" ")));
            }
            rule_blocks.push(self.unique_rule_block(&node, rule_ptr, &keys));
        }
        let mut blocks = vec![owl_block(&lines, Some(&format!("ex:{entity_id}")))];
        blocks.extend(self.attribute_blocks(entity_ptr));
        blocks.extend(rule_blocks);
        blocks
    }

    fn where_rule_entries(&self, owner_id: &str, rules: &[String]) -> (Vec<String>, Vec<String>) {
        let mut predicates = Vec::new();
        let mut blocks = Vec::new();
        for (index, rule_ptr) in rules.iter().enumerate() {
            let node = format!("{owner_id}_where_{}", self.node_suffix(rule_ptr, index));
            predicates.push(format!("{} ex:{node}", self.vocab_predicate("whereRule")));
            blocks.push(self.where_rule_block(&node, rule_ptr));
        }
        (predicates, blocks)
    }

    fn where_rule_block(&self, node: &str, rule_ptr: &str) -> String {
        self.uses_vocabulary.set(true);
        let mut predicates = vec![format!(
            "a {OWL_VOCAB_PREFIX}:WhereRule, owl:NamedIndividual"
        )];
        if let Some(rule_id) = self.at(rule_ptr).get("id").and_then(Value::as_str) {
            if let Some(line) = self.vocab_literal("ruleId", Some(rule_id)) {
                predicates.push(line);
            }
        }
        if let Some(line) = self.vocab_expression(&owl_join(rule_ptr, "expression")) {
            predicates.push(line);
        }
        if let Some(line) = self.vocab_source(rule_ptr) {
            predicates.push(line);
        }
        owl_block(&predicates, Some(&format!("ex:{node}")))
    }

    fn unique_rule_block(&self, node: &str, rule_ptr: &str, keys: &[String]) -> String {
        self.uses_vocabulary.set(true);
        let mut predicates = vec![format!(
            "a {OWL_VOCAB_PREFIX}:UniqueRule, owl:NamedIndividual"
        )];
        if let Some(rule_id) = self.at(rule_ptr).get("id").and_then(Value::as_str) {
            if let Some(line) = self.vocab_literal("ruleId", Some(rule_id)) {
                predicates.push(line);
            }
        }
        if !keys.is_empty() {
            let items: Vec<String> = keys.iter().map(|key| format!("ex:{key}")).collect();
            predicates.push(format!(
                "{} {}",
                self.vocab_predicate("attribute"),
                items.join(", ")
            ));
            predicates.push(format!(
                "{} {}",
                self.vocab_predicate("expression"),
                quote(&keys.join(", "))
            ));
        }
        if let Some(line) = self.vocab_source(rule_ptr) {
            predicates.push(line);
        }
        owl_block(&predicates, Some(&format!("ex:{node}")))
    }

    fn subtype_constraint_node(&self, constraint_ptr: &str) -> String {
        self.subtype_constraint_nodes
            .get(constraint_ptr)
            .cloned()
            .unwrap_or_default()
    }

    fn subtype_constraint_blocks(&self, constraint_ptr: &str) -> Vec<String> {
        self.uses_vocabulary.set(true);
        let node = self.subtype_constraint_node(constraint_ptr);
        let mut predicates = vec![format!(
            "a {OWL_VOCAB_PREFIX}:SubtypeConstraint, owl:NamedIndividual"
        )];
        if let Some(constraint_id) = self.at(constraint_ptr).get("id").and_then(Value::as_str) {
            if let Some(line) = self.vocab_literal("ruleId", Some(constraint_id)) {
                predicates.push(line);
            }
        }
        if let Some(applies) = self.constraint_applies_target(constraint_ptr) {
            predicates.push(format!(
                "{} ex:{applies}",
                self.vocab_predicate("appliesTo")
            ));
        }
        if self.is_true(constraint_ptr, "abstract") {
            predicates.push(format!(
                "{} {}",
                self.vocab_predicate("abstract"),
                Self::boolean_literal(true)
            ));
        }
        let mut total: Vec<String> = Vec::new();
        for ref_ptr in self.array_ptrs(constraint_ptr, "total_over") {
            if let Some(id) = self.reference_id(&ref_ptr) {
                owl_push_unique(&mut total, id);
            }
        }
        if !total.is_empty() {
            let items: Vec<String> = total.iter().map(|id| format!("ex:{id}")).collect();
            predicates.push(format!(
                "{} {}",
                self.vocab_predicate("totalOver"),
                items.join(", ")
            ));
        }
        let expression_ptr = owl_join(constraint_ptr, "supertype_expression");
        if !self.at(&expression_ptr).is_null() {
            if let Some(line) = self.vocab_expression(&expression_ptr) {
                predicates.push(line);
            }
        }
        if let Some(line) = self.vocab_source(constraint_ptr) {
            predicates.push(line);
        }
        vec![owl_block(&predicates, Some(&format!("ex:{node}")))]
    }

    fn subtype_constraint_axioms(&self, constraint_ptr: &str) -> Vec<String> {
        let mut predicates = Vec::new();
        let mut total: Vec<String> = Vec::new();
        for ref_ptr in self.array_ptrs(constraint_ptr, "total_over") {
            if let Some(id) = self.reference_id(&ref_ptr) {
                owl_push_unique(&mut total, id);
            }
        }
        if !total.is_empty() {
            let terms: Vec<String> = total.iter().map(|id| format!("ex:{id}")).collect();
            if let Some(term) = self.union_terms(&terms) {
                predicates.push(format!("rdfs:subClassOf {term}"));
            }
        }
        let expression_ptr = owl_join(constraint_ptr, "supertype_expression");
        if self.at(&expression_ptr).is_null() {
            return predicates;
        }
        if let Some(operands) = self.simple_oneof_operands(&expression_ptr) {
            predicates.push(self.disjoint_union_predicate(&operands));
        } else if let Some(term) = self.class_expression(&expression_ptr) {
            predicates.push(format!("rdfs:subClassOf {term}"));
        }
        predicates
    }

    fn global_rule_blocks(&self, rule_ptr: &str) -> Vec<String> {
        self.uses_vocabulary.set(true);
        let node = self
            .global_rule_nodes
            .get(rule_ptr)
            .cloned()
            .unwrap_or_default();
        let mut predicates = vec![format!("a {OWL_VOCAB_PREFIX}:Rule, owl:NamedIndividual")];
        if let Some(rule_id) = self.at(rule_ptr).get("id").and_then(Value::as_str) {
            if let Some(line) = self.vocab_literal("ruleId", Some(rule_id)) {
                predicates.push(line);
            }
        }
        let mut applies: Vec<String> = Vec::new();
        for ref_ptr in self.array_ptrs(rule_ptr, "applies_to") {
            if let Some(id) = self.reference_id(&ref_ptr) {
                owl_push_unique(&mut applies, id);
            }
        }
        if !applies.is_empty() {
            let items: Vec<String> = applies.iter().map(|id| format!("ex:{id}")).collect();
            predicates.push(format!(
                "{} {}",
                self.vocab_predicate("appliesTo"),
                items.join(", ")
            ));
        }
        let mut rule_blocks = Vec::new();
        for (index, where_ptr) in self.array_ptrs(rule_ptr, "where_rules").iter().enumerate() {
            let where_node = format!("{node}_where_{}", self.node_suffix(where_ptr, index));
            predicates.push(format!(
                "{} ex:{where_node}",
                self.vocab_predicate("whereRule")
            ));
            rule_blocks.push(self.where_rule_block(&where_node, where_ptr));
        }
        if let Some(line) = self.vocab_source(rule_ptr) {
            predicates.push(line);
        }
        let mut blocks = vec![owl_block(&predicates, Some(&format!("ex:{node}")))];
        blocks.extend(rule_blocks);
        blocks
    }

    fn supertype_axioms(&self, expression_ptr: &str) -> Vec<String> {
        if let Some(operands) = self.simple_oneof_operands(expression_ptr) {
            return vec![self.disjoint_union_predicate(&operands)];
        }
        match self.class_expression(expression_ptr) {
            Some(term) => vec![format!("rdfs:subClassOf {term}")],
            None => Vec::new(),
        }
    }

    fn disjoint_union_predicate(&self, operands: &[String]) -> String {
        let terms: Vec<String> = operands.iter().map(|id| format!("ex:{id}")).collect();
        format!("owl:disjointUnionOf ( {} )", terms.join(" "))
    }

    fn class_expression(&self, expression_ptr: &str) -> Option<String> {
        match self.class_at(expression_ptr) {
            "Expressir::Model::SupertypeExpressions::BinarySupertypeExpression" => {
                self.binary_class_expression(expression_ptr)
            }
            "Expressir::Model::SupertypeExpressions::OneofSupertypeExpression" => {
                let operands = self.array_ptrs(expression_ptr, "operands");
                self.exact_one_expression(&operands)
            }
            _ => self
                .reference_id(expression_ptr)
                .map(|id| format!("ex:{id}")),
        }
    }

    fn binary_class_expression(&self, expression_ptr: &str) -> Option<String> {
        let operator = self
            .at(expression_ptr)
            .get("operator")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_uppercase();
        let operands = self.flatten_supertype_expression(expression_ptr, &operator);
        let terms: Vec<String> = operands
            .iter()
            .filter_map(|operand| self.class_expression(operand))
            .collect();
        if operator == "AND" {
            self.intersection_terms(&terms)
        } else {
            self.union_terms(&terms)
        }
    }

    fn flatten_supertype_expression(&self, expression_ptr: &str, operator: &str) -> Vec<String> {
        if self.class_at(expression_ptr)
            == "Expressir::Model::SupertypeExpressions::BinarySupertypeExpression"
            && self
                .at(expression_ptr)
                .get("operator")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_uppercase()
                == operator
        {
            let mut out =
                self.flatten_supertype_expression(&owl_join(expression_ptr, "operand1"), operator);
            out.extend(
                self.flatten_supertype_expression(&owl_join(expression_ptr, "operand2"), operator),
            );
            return out;
        }
        vec![expression_ptr.to_string()]
    }

    fn exact_one_expression(&self, operands: &[String]) -> Option<String> {
        let terms: Vec<String> = operands
            .iter()
            .filter_map(|operand| self.class_expression(operand))
            .collect();
        if terms.is_empty() {
            return None;
        }
        if terms.len() == 1 {
            return terms.first().cloned();
        }
        let at_least = self.union_terms(&terms)?;
        let at_most = self.at_most_one_terms(&terms)?;
        let not_at_most = format!("[ a owl:Class ; owl:complementOf {at_most} ]");
        Some(format!(
            "[ a owl:Class ; owl:intersectionOf ( {at_least} {not_at_most} ) ]"
        ))
    }

    fn at_most_one_terms(&self, terms: &[String]) -> Option<String> {
        let mut overlaps: Vec<String> = Vec::new();
        for left in 0..terms.len() {
            for right in (left + 1)..terms.len() {
                if let Some(term) =
                    self.intersection_terms(&[terms[left].clone(), terms[right].clone()])
                {
                    overlaps.push(term);
                }
            }
        }
        self.union_terms(&overlaps)
    }

    fn union_terms(&self, terms: &[String]) -> Option<String> {
        if terms.is_empty() {
            return None;
        }
        if terms.len() == 1 {
            return terms.first().cloned();
        }
        Some(format!(
            "[ a owl:Class ; owl:unionOf ( {} ) ]",
            terms.join(" ")
        ))
    }

    fn intersection_terms(&self, terms: &[String]) -> Option<String> {
        if terms.is_empty() {
            return None;
        }
        if terms.len() == 1 {
            return terms.first().cloned();
        }
        Some(format!(
            "[ a owl:Class ; owl:intersectionOf ( {} ) ]",
            terms.join(" ")
        ))
    }

    fn simple_oneof_operands(&self, expression_ptr: &str) -> Option<Vec<String>> {
        if self.class_at(expression_ptr)
            != "Expressir::Model::SupertypeExpressions::OneofSupertypeExpression"
        {
            return None;
        }
        let operands = self.array_ptrs(expression_ptr, "operands");
        if operands.len() < 2 {
            return None;
        }
        let mut ids = Vec::new();
        for operand in &operands {
            match self.reference_id(operand) {
                Some(id) if !id.is_empty() => ids.push(id),
                _ => return None,
            }
        }
        Some(ids)
    }

    // ---- subtype constraints ----

    fn constraint_entity(&self, constraint_ptr: &str) -> Option<String> {
        let id = self.reference_id(&owl_join(constraint_ptr, "applies_to"))?;
        let key = id.to_lowercase();
        self.entities
            .iter()
            .find(|ptr| self.id_or_default(ptr).to_lowercase() == key)
            .cloned()
    }

    fn constraint_applies_target(&self, constraint_ptr: &str) -> Option<String> {
        if let Some(entity_ptr) = self.constraint_entity(constraint_ptr) {
            return self
                .at(&entity_ptr)
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        self.reference_id(&owl_join(constraint_ptr, "applies_to"))
    }

    // ---- attributes ----

    fn explicit_attribute_ptrs(&self, entity_ptr: &str) -> Vec<String> {
        self.array_ptrs(entity_ptr, "attributes")
            .into_iter()
            .filter(|ptr| self.class_at(ptr) == OWL_DECL_ATTRIBUTE)
            .collect()
    }

    fn attribute_declaration(&self, ptr: &str) -> bool {
        matches!(
            self.class_at(ptr),
            OWL_DECL_ATTRIBUTE | OWL_DECL_DERIVED | OWL_DECL_INVERSE
        )
    }

    fn attribute_items(&self, entity_ptr: &str) -> Vec<String> {
        let mut items: Vec<String> = Vec::new();
        for key in ["attributes", "derived_attributes", "inverse_attributes"] {
            for ptr in self.array_ptrs(entity_ptr, key) {
                if self.attribute_declaration(&ptr) && !items.iter().any(|item| item == &ptr) {
                    items.push(ptr);
                }
            }
        }
        items
    }

    fn attribute_blocks(&self, entity_ptr: &str) -> Vec<String> {
        self.attribute_items(entity_ptr)
            .iter()
            .map(|attr_ptr| self.attribute_block(entity_ptr, attr_ptr))
            .collect()
    }

    fn attribute_block(&self, entity_ptr: &str, attr_ptr: &str) -> String {
        match self.class_at(attr_ptr) {
            OWL_DECL_INVERSE => self.inverse_attribute_block(entity_ptr, attr_ptr),
            OWL_DECL_DERIVED => self.derived_attribute_block(entity_ptr, attr_ptr),
            OWL_DECL_ATTRIBUTE => self.explicit_attribute_block(entity_ptr, attr_ptr),
            _ => String::new(),
        }
    }

    fn explicit_attribute_block(&self, entity_ptr: &str, attr_ptr: &str) -> String {
        let characteristics: Vec<&str> = if self.forward_functional.contains(attr_ptr) {
            vec!["owl:FunctionalProperty"]
        } else {
            Vec::new()
        };
        let type_ptr = owl_join(attr_ptr, "type");
        let mut lines = vec![
            format!(
                "a {}{}",
                self.property_kind(&type_ptr),
                Self::type_characteristics(&characteristics)
            ),
            format!("rdfs:domain ex:{}", self.id_or_default(entity_ptr)),
            format!("rdfs:range {}", self.range_for(&type_ptr)),
        ];
        if self.is_true(attr_ptr, "optional") {
            lines.push(format!("rdfs:comment {}", quote("OPTIONAL")));
        }
        if let Some(aggregate_ptr) = self.aggregate_type(&type_ptr, &[]) {
            let optional = self.is_true(attr_ptr, "optional");
            lines.extend(self.aggregate_predicates(&aggregate_ptr, Some(optional)));
        }
        owl_block(
            &lines,
            Some(&format!("ex:{}", self.attribute_local_name(attr_ptr))),
        )
    }

    fn derived_attribute_block(&self, entity_ptr: &str, attr_ptr: &str) -> String {
        let type_ptr = owl_join(attr_ptr, "type");
        let aggregate = self.aggregate_type(&type_ptr, &[]);
        let characteristics: Vec<&str> = if aggregate.is_none() {
            vec!["owl:FunctionalProperty"]
        } else {
            Vec::new()
        };
        let mut lines = vec![
            format!(
                "a {}{}",
                self.property_kind(&type_ptr),
                Self::type_characteristics(&characteristics)
            ),
            format!("rdfs:domain ex:{}", self.id_or_default(entity_ptr)),
            format!("rdfs:range {}", self.range_for(&type_ptr)),
            format!("rdfs:comment {}", quote("EXPRESS DERIVED")),
        ];
        if let Some(line) = self.vocab_expression(&owl_join(attr_ptr, "expression")) {
            lines.push(line);
        }
        if let Some(aggregate_ptr) = aggregate {
            lines.extend(self.aggregate_predicates(&aggregate_ptr, None));
        }
        owl_block(
            &lines,
            Some(&format!("ex:{}", self.attribute_local_name(attr_ptr))),
        )
    }

    fn inverse_attribute_block(&self, entity_ptr: &str, attr_ptr: &str) -> String {
        let type_ptr = owl_join(attr_ptr, "type");
        let aggregate = self.aggregate_type(&type_ptr, &[]);
        let element_ptr = match &aggregate {
            Some(aggregate_ptr) => owl_join(aggregate_ptr, "base_type"),
            None => type_ptr.clone(),
        };
        let target = self.resolve_for_attribute(&element_ptr, attr_ptr);
        let compatible = target
            .as_ref()
            .is_some_and(|target| self.inverse_compatible(entity_ptr, &element_ptr, target));
        let forward_scalar = compatible
            && target.as_ref().is_some_and(|(_, forward_ptr)| {
                self.aggregate_type(&owl_join(forward_ptr, "type"), &[])
                    .is_none()
            });
        let mut characteristics: Vec<&str> = Vec::new();
        if aggregate.is_none() {
            characteristics.push("owl:FunctionalProperty");
        }
        if forward_scalar {
            characteristics.push("owl:InverseFunctionalProperty");
        }
        let mut lines = vec![
            format!(
                "a {}{}",
                self.property_kind(&element_ptr),
                Self::type_characteristics(&characteristics)
            ),
            format!("rdfs:domain ex:{}", self.id_or_default(entity_ptr)),
            format!("rdfs:range {}", self.range_for(&element_ptr)),
        ];
        if forward_scalar {
            if let Some(target) = &target {
                lines.push(self.inverse_link(entity_ptr, &element_ptr, target));
            }
        }
        lines.push(format!("rdfs:comment {}", quote("EXPRESS INVERSE")));
        if let Some(for_id) = self.reference_id(&owl_join(attr_ptr, "expression")) {
            lines.push(format!(
                "{} {}",
                self.vocab_predicate("forAttribute"),
                quote(&for_id)
            ));
        }
        if let Some(aggregate_ptr) = aggregate {
            lines.extend(self.aggregate_predicates(&aggregate_ptr, None));
        }
        owl_block(
            &lines,
            Some(&format!("ex:{}", self.attribute_local_name(attr_ptr))),
        )
    }

    fn inverse_target_for(&self, attr_ptr: &str) -> Option<(String, String)> {
        let type_ptr = owl_join(attr_ptr, "type");
        let aggregate = self.aggregate_type(&type_ptr, &[]);
        let element_ptr = match aggregate {
            Some(aggregate_ptr) => owl_join(&aggregate_ptr, "base_type"),
            None => type_ptr,
        };
        self.resolve_for_attribute(&element_ptr, attr_ptr)
    }

    fn inverse_link(
        &self,
        entity_ptr: &str,
        element_ptr: &str,
        target: &(String, String),
    ) -> String {
        let (_, forward_ptr) = target;
        let forward_id = self.id_or_default(forward_ptr);
        if self.exact_inverse(entity_ptr, element_ptr, target) {
            format!("owl:inverseOf ex:{forward_id}")
        } else {
            format!("rdfs:subPropertyOf [ owl:inverseOf ex:{forward_id} ]")
        }
    }

    fn resolve_for_attribute(&self, element_ptr: &str, attr_ptr: &str) -> Option<(String, String)> {
        let for_id = self.reference_id(&owl_join(attr_ptr, "expression"))?;
        if for_id.is_empty() {
            return None;
        }
        let candidates = self.explicit_attribute_index.get(&for_id.to_lowercase())?;
        if candidates.is_empty() {
            return None;
        }
        let element_id = self
            .reference_id(element_ptr)
            .unwrap_or_default()
            .to_lowercase();
        candidates
            .iter()
            .find(|(owner_ptr, _)| self.id_or_default(owner_ptr).to_lowercase() == element_id)
            .cloned()
            .or_else(|| candidates.first().cloned())
    }

    fn exact_inverse(
        &self,
        entity_ptr: &str,
        element_ptr: &str,
        target: &(String, String),
    ) -> bool {
        let (owner_ptr, forward_ptr) = target;
        let Some(element_id) = self.reference_id(element_ptr) else {
            return false;
        };
        let Some(target_type_id) = self.reference_id(&owl_join(forward_ptr, "type")) else {
            return false;
        };
        self.id_or_default(owner_ptr).to_lowercase() == element_id.to_lowercase()
            && target_type_id.to_lowercase() == self.id_or_default(entity_ptr).to_lowercase()
    }

    fn inverse_compatible(
        &self,
        entity_ptr: &str,
        element_ptr: &str,
        target: &(String, String),
    ) -> bool {
        let (owner_ptr, forward_ptr) = target;
        let Some(target_type_id) = self.reference_id(&owl_join(forward_ptr, "type")) else {
            return false;
        };
        let Some(element_id) = self.reference_id(element_ptr) else {
            return false;
        };
        if self
            .at(entity_ptr)
            .get("id")
            .and_then(Value::as_str)
            .is_none()
        {
            return false;
        }
        self.entity_is_subtype_or_same(entity_ptr, &target_type_id)
            && self.entity_types_related(owner_ptr, &element_id)
    }

    fn entity_is_subtype_or_same(&self, entity_ptr: &str, ancestor_id: &str) -> bool {
        let key = ancestor_id.to_lowercase();
        if self.id_or_default(entity_ptr).to_lowercase() == key {
            return true;
        }
        self.supertype_closure(entity_ptr)
            .iter()
            .any(|supertype| self.id_or_default(supertype).to_lowercase() == key)
    }

    fn entity_types_related(&self, owner_ptr: &str, other_id: &str) -> bool {
        if self.id_or_default(owner_ptr).to_lowercase() == other_id.to_lowercase() {
            return true;
        }
        self.entity_is_subtype_or_same(owner_ptr, other_id)
            || self.other_entity_subtype_of(other_id, owner_ptr)
    }

    fn other_entity_subtype_of(&self, entity_id: &str, owner_ptr: &str) -> bool {
        let Some(other_ptr) = self.find_entity(Some(entity_id)) else {
            return false;
        };
        self.entity_is_subtype_or_same(&other_ptr, self.id_or_default(owner_ptr))
    }

    fn supertype_closure(&self, entity_ptr: &str) -> Vec<String> {
        let mut closure: Vec<String> = Vec::new();
        let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
        visited.insert(self.id_or_default(entity_ptr).to_lowercase());
        let mut queue: std::collections::VecDeque<Option<String>> =
            std::collections::VecDeque::new();
        for ref_ptr in self.array_ptrs(entity_ptr, "subtype_of") {
            queue.push_back(self.simple_reference_raw(&ref_ptr));
        }
        while let Some(item) = queue.pop_front() {
            let Some(name) = item else {
                break;
            };
            let key = name.to_lowercase();
            if visited.contains(&key) {
                continue;
            }
            let Some(supertype_ptr) = self.find_entity_by_key(&key) else {
                continue;
            };
            visited.insert(key);
            closure.push(supertype_ptr.clone());
            for ref_ptr in self.array_ptrs(&supertype_ptr, "subtype_of") {
                queue.push_back(self.simple_reference_raw(&ref_ptr));
            }
        }
        closure
    }

    /// The Ruby `ref.respond_to?(:id) ? ref.id : ref` for supertype refs.
    fn simple_reference_raw(&self, ref_ptr: &str) -> Option<String> {
        if self.class_at(ref_ptr) == "Expressir::Model::References::SimpleReference" {
            self.at(ref_ptr)
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
        } else {
            None
        }
    }

    fn aggregate_predicates(&self, aggregate_ptr: &str, optional: Option<bool>) -> Vec<String> {
        let kind = match self.class_at(aggregate_ptr) {
            "Expressir::Model::DataTypes::Array" => "ARRAY",
            "Expressir::Model::DataTypes::List" => "LIST",
            "Expressir::Model::DataTypes::Set" => "SET",
            "Expressir::Model::DataTypes::Bag" => "BAG",
            _ => "LIST",
        };
        let mut predicates = vec![format!(
            "{} {}",
            self.vocab_predicate("aggregateKind"),
            quote(kind)
        )];
        let lower = self.bound_literal(&owl_join(aggregate_ptr, "bound1"));
        let upper = self.bound_literal(&owl_join(aggregate_ptr, "bound2"));
        if let Some(lower) = lower {
            predicates.push(format!("{} {lower}", self.vocab_predicate("lowerBound")));
        }
        if let Some(upper) = upper {
            predicates.push(format!("{} {upper}", self.vocab_predicate("upperBound")));
        }
        let unique = self.aggregate_unique(aggregate_ptr, kind);
        predicates.push(format!(
            "{} {}",
            self.vocab_predicate("unique"),
            Self::boolean_literal(unique)
        ));
        if kind == "ARRAY" {
            let element_optional = self.is_true(aggregate_ptr, "optional");
            predicates.push(format!(
                "{} {}",
                self.vocab_predicate("elementOptional"),
                Self::boolean_literal(element_optional)
            ));
        }
        if let Some(optional) = optional {
            predicates.push(format!(
                "{} {}",
                self.vocab_predicate("optional"),
                Self::boolean_literal(optional)
            ));
        }
        predicates
    }

    fn aggregate_unique(&self, aggregate_ptr: &str, kind: &str) -> bool {
        match kind {
            "SET" => true,
            "BAG" => false,
            _ => self.is_true(aggregate_ptr, "unique"),
        }
    }

    fn bound_literal(&self, bound_ptr: &str) -> Option<String> {
        let node = self.root.pointer(bound_ptr)?;
        if node.is_null() {
            return None;
        }
        match self.class_at(bound_ptr) {
            "Expressir::Model::Literals::Integer" => {
                let raw = node
                    .get("value")
                    .map(|value| match value {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default();
                Some(format!(
                    "\"{}\"^^xsd:nonNegativeInteger",
                    owl_ruby_to_i(&raw)
                ))
            }
            "Expressir::Model::References::SimpleReference" => {
                let id = node.get("id").and_then(Value::as_str);
                if id == Some("?") {
                    return Some(quote("?"));
                }
                let mut text = self.safe_format(bound_ptr);
                if text.as_deref().unwrap_or("").is_empty() {
                    text = id.map(str::to_string);
                }
                match text {
                    Some(text) if !text.is_empty() => Some(quote(&text)),
                    _ => None,
                }
            }
            _ => self
                .safe_format(bound_ptr)
                .filter(|text| !text.is_empty())
                .map(|text| quote(&text)),
        }
    }

    // ---- unique rules ----

    fn unique_rule_attributes(&self, entity_ptr: &str, rule_ptr: &str) -> Vec<String> {
        let mut keys = Vec::new();
        for ref_ptr in self.array_ptrs(rule_ptr, "attributes") {
            if let Some(name) = self.unique_attribute_name(entity_ptr, &ref_ptr) {
                owl_push_unique(&mut keys, name);
            }
        }
        keys
    }

    fn unique_attribute_name(&self, entity_ptr: &str, ref_ptr: &str) -> Option<String> {
        let (id, scope) = self.unique_attribute_scope(ref_ptr);
        let id = id?;
        if id.is_empty() {
            return None;
        }
        let owner_ptr = scope.unwrap_or_else(|| entity_ptr.to_string());
        let found = self.find_attribute_declaration(&owner_ptr, &id, true);
        Some(match found {
            Some((_, attr_ptr)) => self.attribute_local_name(&attr_ptr),
            None => id,
        })
    }

    fn unique_attribute_scope(&self, ref_ptr: &str) -> (Option<String>, Option<String>) {
        if self.class_at(ref_ptr) == "Expressir::Model::References::AttributeReference" {
            let qualifier = self.qualified_entity_id(ref_ptr);
            let scope = qualifier
                .as_deref()
                .and_then(|id| self.find_entity(Some(id)));
            (self.reference_id(&owl_join(ref_ptr, "attribute")), scope)
        } else {
            (self.reference_id(ref_ptr), None)
        }
    }

    fn qualified_entity_id(&self, ref_ptr: &str) -> Option<String> {
        let group_ptr = owl_join(ref_ptr, "ref");
        match self.class_at(&group_ptr) {
            "Expressir::Model::References::GroupReference" => {
                self.reference_id(&owl_join(&group_ptr, "entity"))
            }
            "Expressir::Model::References::SimpleReference" => {
                let id = self.at(&group_ptr).get("id").and_then(Value::as_str)?;
                if id.to_lowercase() == "self" {
                    None
                } else {
                    Some(id.to_string())
                }
            }
            _ => None,
        }
    }

    fn find_attribute_declaration(
        &self,
        entity_ptr: &str,
        id: &str,
        include_supertypes: bool,
    ) -> Option<(String, String)> {
        let key = id.to_lowercase();
        let mut candidates = vec![entity_ptr.to_string()];
        if include_supertypes {
            candidates.extend(self.supertype_closure(entity_ptr));
        }
        for owner_ptr in candidates {
            for attr_ptr in self.attribute_items(&owner_ptr) {
                if !self.attribute_declaration(&attr_ptr) {
                    continue;
                }
                if let Some(attr_id) = self.at(&attr_ptr).get("id").and_then(Value::as_str) {
                    if attr_id.to_lowercase() == key {
                        return Some((owner_ptr, attr_ptr));
                    }
                }
            }
        }
        None
    }

    // ---- type helpers ----

    fn property_kind(&self, type_ptr: &str) -> &'static str {
        if self.object_property(type_ptr, &[]) {
            "owl:ObjectProperty"
        } else {
            "owl:DatatypeProperty"
        }
    }

    fn object_property(&self, type_ptr: &str, seen: &[Option<String>]) -> bool {
        match self.class_at(type_ptr) {
            "Expressir::Model::DataTypes::List"
            | "Expressir::Model::DataTypes::Array"
            | "Expressir::Model::DataTypes::Set"
            | "Expressir::Model::DataTypes::Bag"
            | "Expressir::Model::DataTypes::Select"
            | "Expressir::Model::DataTypes::Enumeration" => true,
            "Expressir::Model::References::SimpleReference" => {
                let id = self
                    .at(type_ptr)
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if seen.contains(&id) {
                    return false;
                }
                match self.resolve_reference_ptr(type_ptr) {
                    Some(target_ptr) => match self.class_at(&target_ptr) {
                        "Expressir::Model::Declarations::Entity" => true,
                        "Expressir::Model::Declarations::Type" => {
                            let mut next = seen.to_vec();
                            next.push(id.clone());
                            self.object_property(&owl_join(&target_ptr, "underlying_type"), &next)
                        }
                        _ => false,
                    },
                    None => false,
                }
            }
            _ => false,
        }
    }

    fn aggregate_type(&self, type_ptr: &str, seen: &[Option<String>]) -> Option<String> {
        match self.class_at(type_ptr) {
            "Expressir::Model::DataTypes::List"
            | "Expressir::Model::DataTypes::Array"
            | "Expressir::Model::DataTypes::Set"
            | "Expressir::Model::DataTypes::Bag" => Some(type_ptr.to_string()),
            "Expressir::Model::References::SimpleReference" => {
                let id = self
                    .at(type_ptr)
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if seen.contains(&id) {
                    return None;
                }
                let target_ptr = self.resolve_reference_ptr(type_ptr)?;
                if self.class_at(&target_ptr) != "Expressir::Model::Declarations::Type" {
                    return None;
                }
                let mut next = seen.to_vec();
                next.push(id.clone());
                self.aggregate_type(&owl_join(&target_ptr, "underlying_type"), &next)
            }
            _ => None,
        }
    }

    fn range_for(&self, type_ptr: &str) -> String {
        match self.class_at(type_ptr) {
            "Expressir::Model::DataTypes::List"
            | "Expressir::Model::DataTypes::Array"
            | "Expressir::Model::DataTypes::Set"
            | "Expressir::Model::DataTypes::Bag" => "rdf:List".to_string(),
            "Expressir::Model::DataTypes::Enumeration" | "Expressir::Model::DataTypes::Select" => {
                "rdfs:Resource".to_string()
            }
            "Expressir::Model::References::SimpleReference" => {
                format!("ex:{}", self.id_or_default(type_ptr))
            }
            class => primitive_range(class)
                .unwrap_or("rdfs:Resource")
                .to_string(),
        }
    }
}

/// The ruby schema.find: a schema-local entity/type by downcased id.
fn owl_resolve<'a>(schema: &'a Value, reference: &Value) -> Option<&'a Value> {
    let id = reference.get("id").and_then(Value::as_str)?;
    let downcased = id.to_lowercase();
    for collection in ["entities", "types"] {
        let found = schema
            .get(collection)
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find(|item| {
                    item.get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|item_id| item_id.to_lowercase() == downcased)
                })
            });
        if found.is_some() {
            return found;
        }
    }
    None
}

fn owl_explicit_attributes(entity: &Value) -> Vec<&Value> {
    entity
        .get("attributes")
        .and_then(Value::as_array)
        .map(|attrs| {
            attrs
                .iter()
                .filter(|a| {
                    a.get("_class").and_then(Value::as_str)
                        == Some("Expressir::Model::Declarations::Attribute")
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The delegation entry: a schema wire (or an ExpFile wire carrying
/// the repository for cross-schema interface resolution) + the base
/// IRI (empty = the default) in, the Turtle text out.
pub fn owl_json(schema_json: &str, base_iri: &str) -> Result<String, String> {
    let parsed: Value =
        serde_json::from_str(schema_json).map_err(|e| format!("schema json: {e}"))?;
    let root = if parsed.get("schemas").and_then(Value::as_array).is_some() {
        parsed
    } else {
        json!({ "schemas": [parsed] })
    };
    let id = root
        .pointer("/schemas/0")
        .and_then(|schema| schema.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let base = if base_iri.is_empty() {
        format!("https://expressir.org/owl/{id}#")
    } else {
        base_iri.to_string()
    };
    Ok(OwlExporter::with_root(root, &base).export())
}
// ---------------------------------------------------------------------
// Interop::JsonSchema
// ---------------------------------------------------------------------

fn js_type_schema(schema: &Value, type_node: &Value, depth: usize) -> Value {
    let class = type_node
        .get("_class")
        .and_then(Value::as_str)
        .unwrap_or("");
    match class {
        "Expressir::Model::DataTypes::Integer" => json!({ "type": "integer" }),
        "Expressir::Model::DataTypes::Real" | "Expressir::Model::DataTypes::Number" => {
            json!({ "type": "number" })
        }
        "Expressir::Model::DataTypes::String" => json!({ "type": "string" }),
        "Expressir::Model::DataTypes::Boolean" => json!({ "type": "boolean" }),
        "Expressir::Model::DataTypes::Logical" => json!({ "enum": [true, false, null] }),
        "Expressir::Model::DataTypes::Binary" => {
            json!({ "type": "string", "pattern": "\\A[01]*\\z" })
        }
        "Expressir::Model::DataTypes::Enumeration" => {
            js_enumeration_schema(schema, type_node, depth)
        }
        "Expressir::Model::DataTypes::Select" => js_select_schema(schema, type_node, depth),
        "Expressir::Model::DataTypes::List"
        | "Expressir::Model::DataTypes::Array"
        | "Expressir::Model::DataTypes::Set"
        | "Expressir::Model::DataTypes::Bag" => js_aggregate_schema(schema, type_node, depth),
        "Expressir::Model::References::SimpleReference" => {
            js_reference(type_node.get("id").and_then(Value::as_str).unwrap_or(""))
        }
        "" => json!({}),
        _ => json!({ "type": "object" }),
    }
}

fn js_reference(id: &str) -> Value {
    json!({ "$ref": format!("#/$defs/{id}") })
}

fn js_enumeration_schema(schema: &Value, enumeration: &Value, depth: usize) -> Value {
    json!({
        "type": "string",
        "enum": js_enumeration_values(schema, enumeration, depth),
    })
}

#[allow(clippy::only_used_in_recursion)]
fn js_enumeration_values(schema: &Value, enumeration: &Value, depth: usize) -> Vec<String> {
    if depth > 32 {
        return Vec::new();
    }
    let mut values: Vec<String> = Vec::new();
    if let Some(based_on) = enumeration.get("based_on") {
        if let Some(base_type) = owl_resolve(schema, based_on) {
            let underlying = base_type
                .get("underlying_type")
                .cloned()
                .unwrap_or(Value::Null);
            if underlying.get("_class").and_then(Value::as_str)
                == Some("Expressir::Model::DataTypes::Enumeration")
            {
                values.extend(js_enumeration_values(schema, &underlying, depth + 1));
            }
        }
    }
    if let Some(items) = enumeration.get("items").and_then(Value::as_array) {
        values.extend(
            items
                .iter()
                .filter_map(|i| i.get("id").and_then(Value::as_str))
                .map(str::to_string),
        );
    }
    values.dedup();
    values
}

fn js_select_schema(schema: &Value, select: &Value, depth: usize) -> Value {
    json!({ "anyOf": js_select_schemas(schema, select, depth) })
}

fn js_select_schemas(schema: &Value, select: &Value, depth: usize) -> Vec<Value> {
    if depth > 32 {
        return Vec::new();
    }
    let mut refs: Vec<Value> = Vec::new();
    if let Some(based_on) = select.get("based_on") {
        if let Some(base_type) = owl_resolve(schema, based_on) {
            let underlying = base_type
                .get("underlying_type")
                .cloned()
                .unwrap_or(Value::Null);
            if underlying.get("_class").and_then(Value::as_str)
                == Some("Expressir::Model::DataTypes::Select")
            {
                refs.extend(js_select_schemas(schema, &underlying, depth + 1));
            }
        }
    }
    if let Some(items) = select.get("items").and_then(Value::as_array) {
        refs.extend(
            items
                .iter()
                .map(|item| js_type_schema(schema, item, depth + 1)),
        );
    }
    refs.dedup();
    refs
}

fn js_aggregate_schema(schema: &Value, type_node: &Value, depth: usize) -> Value {
    let base_type = type_node.get("base_type").cloned().unwrap_or(Value::Null);
    let mut result = json!({
        "type": "array",
        "items": js_type_schema(schema, &base_type, depth + 1),
    });
    let object = result.as_object_mut().expect("object");
    let bound = |key: &str| -> Option<i64> {
        let bound = type_node.get(key)?;
        if bound.get("_class").and_then(Value::as_str)
            == Some("Expressir::Model::Literals::Integer")
        {
            bound
                .get("value")
                .and_then(Value::as_str)
                .and_then(|v| v.parse().ok())
        } else {
            None
        }
    };
    if let Some(lower) = bound("bound1") {
        object.insert("minItems".to_string(), json!(lower));
    }
    if let Some(upper) = bound("bound2") {
        object.insert("maxItems".to_string(), json!(upper));
    }
    let class = type_node
        .get("_class")
        .and_then(Value::as_str)
        .unwrap_or("");
    let unique = class == "Expressir::Model::DataTypes::Set"
        || (class == "Expressir::Model::DataTypes::List"
            && type_node.get("unique").and_then(Value::as_bool) == Some(true));
    if unique {
        object.insert("uniqueItems".to_string(), json!(true));
    }
    result
}

fn js_entity_schema(schema: &Value, entity: &Value, depth: usize) -> Value {
    let id = entity.get("id").and_then(Value::as_str).unwrap_or("");
    let explicit = owl_explicit_attributes(entity);
    let mut properties = Map::new();
    for attribute in &explicit {
        if let Some(attribute_id) = attribute.get("id").and_then(Value::as_str) {
            let attribute_type = attribute.get("type").cloned().unwrap_or(Value::Null);
            let base = js_type_schema(schema, &attribute_type, depth + 1);
            let value = if attribute.get("optional").and_then(Value::as_bool) == Some(true) {
                json!({ "anyOf": [base, { "type": "null" }] })
            } else {
                base
            };
            properties.insert(attribute_id.to_string(), value);
        }
    }
    let mut own = Map::new();
    own.insert("type".to_string(), json!("object"));
    own.insert("properties".to_string(), Value::Object(properties));
    let required: Vec<String> = explicit
        .iter()
        .filter(|a| a.get("optional").and_then(Value::as_bool) != Some(true))
        .filter_map(|a| a.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    if !required.is_empty() {
        own.insert("required".to_string(), json!(required));
    }
    let supertypes: Vec<Value> = entity
        .get("subtype_of")
        .and_then(Value::as_array)
        .map(|refs| {
            refs.iter()
                .filter_map(|r| r.get("id").and_then(Value::as_str))
                .map(js_reference)
                .collect()
        })
        .unwrap_or_default();
    if supertypes.is_empty() {
        let mut out = Value::Object(own);
        out["title"] = json!(id);
        out
    } else {
        let mut all_of = supertypes;
        all_of.push(Value::Object(own));
        json!({ "title": id, "allOf": all_of })
    }
}

/// The delegation entry: a schema wire in, the JSON Schema document
/// (as a structure) out — callers pick their own serialization.
pub fn json_schema_json(schema_json: &str) -> Result<String, String> {
    let schema: Value =
        serde_json::from_str(schema_json).map_err(|e| format!("schema json: {e}"))?;
    let schema_id = schema.get("id").and_then(Value::as_str).unwrap_or("");
    let mut definitions = Map::new();
    for type_node in schema
        .get("types")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let name = type_node.get("id").and_then(Value::as_str).unwrap_or("");
        let underlying = type_node
            .get("underlying_type")
            .cloned()
            .unwrap_or(Value::Null);
        let class = underlying
            .get("_class")
            .and_then(Value::as_str)
            .unwrap_or("");
        let body = match class {
            "Expressir::Model::DataTypes::Enumeration" => {
                js_enumeration_schema(&schema, &underlying, 0)
            }
            "Expressir::Model::DataTypes::Select" => js_select_schema(&schema, &underlying, 0),
            _ => js_type_schema(&schema, &underlying, 0),
        };
        definitions.insert(name.to_string(), body);
    }
    for entity in schema
        .get("entities")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let name = entity.get("id").and_then(Value::as_str).unwrap_or("");
        definitions.insert(name.to_string(), js_entity_schema(&schema, entity, 0));
    }
    let mut result = Map::new();
    result.insert(
        "$schema".to_string(),
        json!("https://json-schema.org/draft/2020-12/schema"),
    );
    result.insert(
        "$id".to_string(),
        json!(format!("https://expressir.org/json-schema/{schema_id}")),
    );
    result.insert("title".to_string(), json!(schema_id));
    result.insert("$defs".to_string(), Value::Object(definitions));
    let entities: Vec<Value> = schema
        .get("entities")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|e| e.get("id").and_then(Value::as_str))
                .map(js_reference)
                .collect()
        })
        .unwrap_or_default();
    if !entities.is_empty() {
        result.insert("anyOf".to_string(), json!(entities));
    }
    serde_json::to_string(&Value::Object(result)).map_err(|e| format!("result json: {e}"))
}

// ---------------------------------------------------------------------
// Interop::Shacl and Interop::JsonLd (expressir#1093)
// ---------------------------------------------------------------------

/// The SHACL shapes-graph prefixes in `Interop::Shacl::PREFIXES` order.
const SHACL_PREFIXES: &[(&str, &str)] = &[
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("sh", "http://www.w3.org/ns/shacl#"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
];

/// The JSON-LD `@context` prefixes in `Interop::JsonLd::PREFIXES`
/// order (the OWL prefix comes first there).
const JSONLD_PREFIXES: &[(&str, &str)] = &[
    ("owl", "http://www.w3.org/2002/07/owl#"),
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("sh", "http://www.w3.org/ns/shacl#"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
];

/// A placeholder for a missing node when a helper needs a `&Value`.
static NULL_VALUE: Value = Value::Null;

/// The shared base IRI rule of the RDF-family exports
/// (`Interop::Owl.default_base_iri`): an empty `base_iri` selects
/// `https://expressir.org/owl/{id}#`.
fn rdf_base_iri(schema: &Value, base_iri: &str) -> String {
    if base_iri.is_empty() {
        format!(
            "https://expressir.org/owl/{}#",
            schema.get("id").and_then(Value::as_str).unwrap_or("")
        )
    } else {
        base_iri.to_string()
    }
}

fn node_class(node: &Value) -> &str {
    node.get("_class").and_then(Value::as_str).unwrap_or("")
}

/// The `ref_id` helper of the ruby exporter: a hydrated reference's
/// `id`, or a bare string reference as-is.
fn reference_node_id(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Object(_) => value.get("id").and_then(Value::as_str).map(str::to_string),
        _ => None,
    }
}

/// The schema being rendered plus its sibling schemas (from an ExpFile
/// or repository wire). The ruby exporter resolves `USE` and
/// `REFERENCE FROM` interface items against the schema's parent
/// ExpFile; the siblings reproduce that scope. A lone schema node is
/// its own universe (its interfaces resolve to nothing).
struct ShaclScope<'a> {
    schema: &'a Value,
    schemas: Vec<&'a Value>,
}

impl<'a> ShaclScope<'a> {
    /// `foreign_schema(name)`: the sibling schema with the given id
    /// (case-insensitive, later entries overwrite earlier ones as in
    /// Ruby's `children_by_id` hash).
    fn foreign_schema(&self, name: &str) -> Option<&'a Value> {
        let downcased = name.to_lowercase();
        self.schemas
            .iter()
            .rev()
            .find(|schema| {
                schema
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.to_lowercase() == downcased)
            })
            .copied()
    }
}

/// The last collection entry whose lowercased id matches (Ruby's
/// `to_h` keeps the last duplicate).
fn last_with_id<'a>(items: Option<&'a Value>, downcased: &str) -> Option<&'a Value> {
    items.and_then(Value::as_array).and_then(|items| {
        items.iter().rev().find(|item| {
            item.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.to_lowercase() == downcased)
        })
    })
}

/// `schema.safe_children` of the hydrated model, in order.
fn safe_children(schema: &Value) -> Vec<&Value> {
    let mut children: Vec<&Value> = Vec::new();
    for key in ["constants", "types"] {
        if let Some(items) = schema.get(key).and_then(Value::as_array) {
            children.extend(items.iter());
        }
    }
    if let Some(types) = schema.get("types").and_then(Value::as_array) {
        for type_node in types {
            if let Some(underlying) = type_node.get("underlying_type") {
                if node_class(underlying) == "Expressir::Model::DataTypes::Enumeration" {
                    if let Some(items) = underlying.get("items").and_then(Value::as_array) {
                        children.extend(items.iter());
                    }
                }
            }
        }
    }
    for key in [
        "entities",
        "subtype_constraints",
        "functions",
        "rules",
        "procedures",
        "remark_items",
    ] {
        if let Some(items) = schema.get(key).and_then(Value::as_array) {
            children.extend(items.iter());
        }
    }
    children
}

/// `children.select(&:id).to_h` over `schema.safe_children` (the last
/// duplicate id wins).
fn safe_children_lookup<'a>(schema: &'a Value, downcased: &str) -> Option<&'a Value> {
    // Reverse of the `safe_children` order: remark_items, procedures,
    // rules, functions, subtype_constraints, entities, enumeration
    // items, types, constants.
    if let Some(found) = last_with_id(schema.get("remark_items"), downcased) {
        return Some(found);
    }
    if let Some(found) = last_with_id(schema.get("procedures"), downcased) {
        return Some(found);
    }
    if let Some(found) = last_with_id(schema.get("rules"), downcased) {
        return Some(found);
    }
    if let Some(found) = last_with_id(schema.get("functions"), downcased) {
        return Some(found);
    }
    if let Some(found) = last_with_id(schema.get("subtype_constraints"), downcased) {
        return Some(found);
    }
    if let Some(found) = last_with_id(schema.get("entities"), downcased) {
        return Some(found);
    }
    if let Some(types) = schema.get("types").and_then(Value::as_array) {
        for type_node in types.iter().rev() {
            if let Some(underlying) = type_node.get("underlying_type") {
                if node_class(underlying) == "Expressir::Model::DataTypes::Enumeration" {
                    if let Some(found) = last_with_id(underlying.get("items"), downcased) {
                        return Some(found);
                    }
                }
            }
        }
    }
    if let Some(found) = last_with_id(schema.get("types"), downcased) {
        return Some(found);
    }
    last_with_id(schema.get("constants"), downcased)
}

/// `interfaced_items` items of one interface: implicit `USE` exposes
/// every entity and type of the foreign schema; an item list exposes
/// the listed (or renamed) items allowed by the clause kind; the
/// foreign schema's own `USE` interfaces are folded in transitively.
/// Returns `(downcased id, base item)` pairs in `to_h` insertion order.
fn items_for_interface<'a>(
    scope: &ShaclScope<'a>,
    interface: &'a Value,
    visited: &mut Vec<String>,
) -> Vec<(String, &'a Value)> {
    let Some(foreign_name) = interface
        .get("schema")
        .and_then(|schema| schema.get("id"))
        .and_then(Value::as_str)
    else {
        return Vec::new();
    };
    let Some(foreign) = scope.foreign_schema(foreign_name) else {
        return Vec::new();
    };
    let foreign_id = foreign
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    if visited.contains(&foreign_id) {
        return Vec::new();
    }
    visited.push(foreign_id);
    let kind = interface.get("kind").and_then(Value::as_str).unwrap_or("");
    let items = interface
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut out: Vec<(String, &'a Value)> = Vec::new();
    if items.is_empty() {
        if kind != "REFERENCE" {
            for base_item in safe_children(foreign) {
                match node_class(base_item) {
                    "Expressir::Model::Declarations::Entity"
                    | "Expressir::Model::Declarations::Type" => {
                        if let Some(id) = base_item.get("id").and_then(Value::as_str) {
                            out.push((id.to_lowercase(), base_item));
                        }
                    }
                    _ => {}
                }
            }
        }
    } else {
        for item in items {
            let Some(ref_id) = item
                .get("ref")
                .and_then(|reference| reference.get("id"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let Some(base_item) = safe_children_lookup(foreign, &ref_id.to_lowercase()) else {
                continue;
            };
            let allowed = match kind {
                "REFERENCE" => matches!(
                    node_class(base_item),
                    "Expressir::Model::Declarations::Constant"
                        | "Expressir::Model::Declarations::Entity"
                        | "Expressir::Model::Declarations::Function"
                        | "Expressir::Model::Declarations::Procedure"
                        | "Expressir::Model::Declarations::Type"
                ),
                _ => matches!(
                    node_class(base_item),
                    "Expressir::Model::Declarations::Entity"
                        | "Expressir::Model::Declarations::Type"
                ),
            };
            if !allowed {
                continue;
            }
            let item_id = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    base_item
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
            if let Some(item_id) = item_id {
                out.push((item_id.to_lowercase(), base_item));
            }
        }
    }
    if let Some(foreign_interfaces) = foreign.get("interfaces").and_then(Value::as_array) {
        for foreign_interface in foreign_interfaces {
            if foreign_interface.get("kind").and_then(Value::as_str) != Some("USE") {
                continue;
            }
            let transitive = items_for_interface(scope, foreign_interface, visited);
            if !transitive.is_empty() {
                out.extend(transitive);
            }
        }
    }
    out
}

/// The lookup key of `ModelElement#find`: a single path segment, with a
/// `prefix:` stripped unless the segment is a `__note:` remark item id.
/// Nested paths and empty ids only ever resolve to non entity/type
/// declarations (which every SHACL branch renders as the `ex:<id>`
/// fallback), so they are reported as `None`.
fn shacl_lookup_key(id: &str) -> Option<&str> {
    if id.is_empty() {
        return None;
    }
    let mut segments = id.split('.');
    let first = segments.next().unwrap_or("");
    if segments.next().is_some() {
        return None;
    }
    Some(if first.starts_with("__") {
        first
    } else {
        first.rsplit_once(':').map_or(first, |(_, tail)| tail)
    })
}

/// `schema.find(id)` restricted to the declarations SHACL branches on:
/// an entity or type (from the schema's own declarations or its
/// interface items), or `None` for everything else.
fn shacl_find<'a>(scope: &ShaclScope<'a>, id: &str) -> Option<&'a Value> {
    let key = shacl_lookup_key(id)?.to_lowercase();
    // Own declarations shadow interfaced items (`children` puts
    // interfaced items first, and `to_h` lets safe_children overwrite).
    if let Some(node) = safe_children_lookup(scope.schema, &key) {
        return match node_class(node) {
            "Expressir::Model::Declarations::Entity" | "Expressir::Model::Declarations::Type" => {
                Some(node)
            }
            _ => None,
        };
    }
    let interfaces = scope
        .schema
        .get("interfaces")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut interfaced: Vec<(String, &'a Value)> = Vec::new();
    for interface in interfaces {
        let mut visited = Vec::new();
        interfaced.extend(items_for_interface(scope, interface, &mut visited));
    }
    let (_, base_item) = interfaced
        .iter()
        .rev()
        .find(|(item_id, _)| *item_id == key)?;
    match node_class(base_item) {
        "Expressir::Model::Declarations::Entity" | "Expressir::Model::Declarations::Type" => {
            Some(*base_item)
        }
        _ => None,
    }
}

/// `resolve_reference`: the target of a `SimpleReference` node.
fn shacl_resolve_reference<'a>(scope: &ShaclScope<'a>, reference: &Value) -> Option<&'a Value> {
    let id = reference.get("id").and_then(Value::as_str)?;
    shacl_find(scope, id)
}

/// One SHACL range constraint (the ruby exporter's constraint hash).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Constraint {
    Datatype(String),
    Class(String),
    In(Vec<String>),
    Or(Vec<Vec<Constraint>>),
}

enum ShaclPath {
    Direct(String),
    Inverse(String),
}

struct ShaclProperty {
    path: ShaclPath,
    constraints: Vec<Constraint>,
    min_count: Option<i64>,
    max_count: Option<i64>,
    comments: Vec<&'static str>,
}

struct ShaclShape {
    id: String,
    entity: String,
    abstract_: bool,
    supertypes: Vec<String>,
    properties: Vec<ShaclProperty>,
}

fn value_address(value: &Value) -> usize {
    value as *const Value as usize
}

/// `aggregate_type`: the aggregate node a type resolves to, following
/// defined-type references (cycle-safe), or `None`.
fn shacl_aggregate_type<'a>(
    scope: &ShaclScope<'a>,
    type_node: &'a Value,
    seen: &mut Vec<String>,
) -> Option<&'a Value> {
    match node_class(type_node) {
        "Expressir::Model::DataTypes::List"
        | "Expressir::Model::DataTypes::Array"
        | "Expressir::Model::DataTypes::Set"
        | "Expressir::Model::DataTypes::Bag" => Some(type_node),
        "Expressir::Model::References::SimpleReference" => {
            let id = type_node.get("id").and_then(Value::as_str)?;
            if seen.iter().any(|entry| entry == id) {
                return None;
            }
            let target = shacl_find(scope, id)?;
            if node_class(target) != "Expressir::Model::Declarations::Type" {
                return None;
            }
            let underlying = target.get("underlying_type").unwrap_or(&NULL_VALUE);
            seen.push(id.to_string());
            let result = shacl_aggregate_type(scope, underlying, seen);
            seen.pop();
            result
        }
        _ => None,
    }
}

fn shacl_reference_constraints(
    scope: &ShaclScope,
    reference: &Value,
    seen: &[String],
) -> Vec<Constraint> {
    let Some(id) = reference.get("id").and_then(Value::as_str) else {
        return Vec::new();
    };
    let Some(target) = shacl_find(scope, id) else {
        return vec![Constraint::Class(format!("ex:{id}"))];
    };
    match node_class(target) {
        "Expressir::Model::Declarations::Entity" => {
            let target_id = target.get("id").and_then(Value::as_str).unwrap_or("");
            vec![Constraint::Class(format!("ex:{target_id}"))]
        }
        "Expressir::Model::Declarations::Type" => {
            if seen.iter().any(|entry| entry == id) {
                let target_id = target.get("id").and_then(Value::as_str).unwrap_or("");
                vec![Constraint::Class(format!("ex:{target_id}"))]
            } else {
                let underlying = target.get("underlying_type").unwrap_or(&NULL_VALUE);
                let mut next_seen = seen.to_vec();
                next_seen.push(id.to_string());
                shacl_type_constraints(scope, underlying, &next_seen)
            }
        }
        _ => vec![Constraint::Class(format!("ex:{id}"))],
    }
}

fn shacl_type_constraints(
    scope: &ShaclScope,
    type_node: &Value,
    seen: &[String],
) -> Vec<Constraint> {
    match node_class(type_node) {
        "Expressir::Model::DataTypes::Enumeration" => {
            shacl_enumeration_constraints(scope, type_node)
        }
        "Expressir::Model::DataTypes::Select" => shacl_select_constraints(scope, type_node),
        "Expressir::Model::DataTypes::List"
        | "Expressir::Model::DataTypes::Array"
        | "Expressir::Model::DataTypes::Set"
        | "Expressir::Model::DataTypes::Bag" => {
            vec![Constraint::Class("rdf:List".to_string())]
        }
        "Expressir::Model::References::SimpleReference" => {
            shacl_reference_constraints(scope, type_node, seen)
        }
        class => match primitive_range(class) {
            Some(range) => vec![Constraint::Datatype(range.to_string())],
            None => Vec::new(),
        },
    }
}

fn shacl_element_constraints(scope: &ShaclScope, type_node: &Value) -> Vec<Constraint> {
    let mut seen = Vec::new();
    if shacl_aggregate_type(scope, type_node, &mut seen).is_some() {
        return vec![Constraint::Class("rdf:List".to_string())];
    }
    shacl_type_constraints(scope, type_node, &[])
}

fn shacl_value_constraints(scope: &ShaclScope, type_node: &Value) -> Vec<Constraint> {
    let mut seen = Vec::new();
    if let Some(aggregate) = shacl_aggregate_type(scope, type_node, &mut seen) {
        let base_type = aggregate.get("base_type").unwrap_or(&NULL_VALUE);
        return shacl_element_constraints(scope, base_type);
    }
    shacl_type_constraints(scope, type_node, &[])
}

fn shacl_enumeration_constraints(scope: &ShaclScope, enumeration: &Value) -> Vec<Constraint> {
    let mut seen = Vec::new();
    let values = shacl_enumeration_values(scope, enumeration, &mut seen);
    if values.is_empty() {
        return vec![Constraint::Datatype("xsd:string".to_string())];
    }
    vec![
        Constraint::Datatype("xsd:string".to_string()),
        Constraint::In(values),
    ]
}

/// Ruby's `enumeration_values`: the full `BASED_ON` domain folded in
/// base-first order, then the own items, duplicate-free. The cycle
/// guard keys on node identity (as the ruby object_id guard does).
fn shacl_enumeration_values(
    scope: &ShaclScope,
    enumeration: &Value,
    seen: &mut Vec<usize>,
) -> Vec<String> {
    let key = value_address(enumeration);
    if seen.contains(&key) {
        return Vec::new();
    }
    seen.push(key);
    let mut values: Vec<String> = Vec::new();
    if let Some(based_on) = enumeration.get("based_on") {
        if let Some(base_type) = shacl_resolve_reference(scope, based_on) {
            if let Some(underlying) = base_type.get("underlying_type") {
                if node_class(underlying) == "Expressir::Model::DataTypes::Enumeration" {
                    values.extend(shacl_enumeration_values(scope, underlying, seen));
                }
            }
        }
    }
    if let Some(items) = enumeration.get("items").and_then(Value::as_array) {
        values.extend(
            items
                .iter()
                .filter_map(|item| item.get("id").and_then(Value::as_str))
                .map(str::to_string),
        );
    }
    let mut unique: Vec<String> = Vec::new();
    for value in values {
        if !unique.contains(&value) {
            unique.push(value);
        }
    }
    unique
}

fn shacl_select_constraints(scope: &ShaclScope, select: &Value) -> Vec<Constraint> {
    let mut seen = Vec::new();
    let branches = shacl_select_branches(scope, select, &mut seen);
    if branches.is_empty() {
        Vec::new()
    } else if branches.len() == 1 {
        branches.into_iter().next().unwrap_or_default()
    } else {
        vec![Constraint::Or(branches)]
    }
}

fn shacl_member_branches(
    scope: &ShaclScope,
    name: &str,
    seen: &mut Vec<usize>,
) -> Vec<Vec<Constraint>> {
    let Some(target) = shacl_find(scope, name) else {
        return vec![vec![Constraint::Class(format!("ex:{name}"))]];
    };
    match node_class(target) {
        "Expressir::Model::Declarations::Entity" => {
            let target_id = target.get("id").and_then(Value::as_str).unwrap_or("");
            vec![vec![Constraint::Class(format!("ex:{target_id}"))]]
        }
        "Expressir::Model::Declarations::Type" => {
            let underlying = target.get("underlying_type").unwrap_or(&NULL_VALUE);
            if node_class(underlying) == "Expressir::Model::DataTypes::Select" {
                return shacl_select_branches(scope, underlying, seen);
            }
            let constraints = shacl_type_constraints(scope, underlying, &[]);
            if constraints.is_empty() {
                Vec::new()
            } else {
                vec![constraints]
            }
        }
        _ => vec![vec![Constraint::Class(format!("ex:{name}"))]],
    }
}

fn shacl_select_branches(
    scope: &ShaclScope,
    select: &Value,
    seen: &mut Vec<usize>,
) -> Vec<Vec<Constraint>> {
    let key = value_address(select);
    if seen.contains(&key) {
        return Vec::new();
    }
    seen.push(key);
    let mut branches: Vec<Vec<Constraint>> = Vec::new();
    if let Some(based_on) = select.get("based_on") {
        if let Some(base_type) = shacl_resolve_reference(scope, based_on) {
            if let Some(underlying) = base_type.get("underlying_type") {
                if node_class(underlying) == "Expressir::Model::DataTypes::Select" {
                    branches.extend(shacl_select_branches(scope, underlying, seen));
                }
            }
        }
    }
    if let Some(items) = select.get("items").and_then(Value::as_array) {
        for item in items {
            let Some(name) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            branches.extend(shacl_member_branches(scope, name, seen));
        }
    }
    let mut unique: Vec<Vec<Constraint>> = Vec::new();
    for branch in branches {
        if !unique.contains(&branch) {
            unique.push(branch);
        }
    }
    unique
}

fn shacl_bound_value(bound: &Value) -> Option<i64> {
    if node_class(bound) != "Expressir::Model::Literals::Integer" {
        return None;
    }
    match bound.get("value") {
        Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
        Some(value) => value.as_i64(),
        None => None,
    }
}

/// Cardinality from OPTIONAL and aggregate bounds: scalar required
/// `1..1`, OPTIONAL `0..1`; aggregates take the lower bound (0 when
/// absent or OPTIONAL) and the integer upper bound (omitted when
/// absent or not an integer literal).
fn shacl_bounds_for(
    scope: &ShaclScope,
    type_node: &Value,
    optional: bool,
) -> (Option<i64>, Option<i64>) {
    let mut seen = Vec::new();
    let Some(aggregate) = shacl_aggregate_type(scope, type_node, &mut seen) else {
        return (Some(if optional { 0 } else { 1 }), Some(1));
    };
    let lower = shacl_bound_value(aggregate.get("bound1").unwrap_or(&NULL_VALUE));
    let upper = shacl_bound_value(aggregate.get("bound2").unwrap_or(&NULL_VALUE));
    let min_count = if optional { 0 } else { lower.unwrap_or(0) };
    (Some(min_count), upper)
}

fn shacl_attribute_id(attribute: &Value) -> &str {
    attribute.get("id").and_then(Value::as_str).unwrap_or("")
}

fn shacl_explicit_shape(scope: &ShaclScope, attribute: &Value) -> ShaclProperty {
    let optional = attribute.get("optional").and_then(Value::as_bool) == Some(true);
    let type_node = attribute.get("type").unwrap_or(&NULL_VALUE);
    let (min_count, max_count) = shacl_bounds_for(scope, type_node, optional);
    ShaclProperty {
        path: ShaclPath::Direct(shacl_attribute_id(attribute).to_string()),
        constraints: shacl_value_constraints(scope, type_node),
        min_count,
        max_count,
        comments: if optional {
            vec!["OPTIONAL"]
        } else {
            Vec::new()
        },
    }
}

fn shacl_inverse_shape(scope: &ShaclScope, attribute: &Value) -> ShaclProperty {
    let path = match attribute
        .get("expression")
        .and_then(|expression| expression.get("id"))
        .and_then(Value::as_str)
    {
        Some(target) => ShaclPath::Inverse(target.to_string()),
        None => ShaclPath::Direct(shacl_attribute_id(attribute).to_string()),
    };
    let type_node = attribute.get("type").unwrap_or(&NULL_VALUE);
    let (min_count, max_count) = shacl_bounds_for(scope, type_node, false);
    ShaclProperty {
        path,
        constraints: shacl_value_constraints(scope, type_node),
        min_count,
        max_count,
        comments: vec!["EXPRESS INVERSE"],
    }
}

fn shacl_derived_shape(scope: &ShaclScope, attribute: &Value) -> ShaclProperty {
    let type_node = attribute.get("type").unwrap_or(&NULL_VALUE);
    let (min_count, max_count) = shacl_bounds_for(scope, type_node, true);
    ShaclProperty {
        path: ShaclPath::Direct(shacl_attribute_id(attribute).to_string()),
        constraints: shacl_value_constraints(scope, type_node),
        min_count,
        max_count,
        comments: vec!["EXPRESS DERIVED"],
    }
}

fn shacl_property_shape(scope: &ShaclScope, attribute: &Value) -> Option<ShaclProperty> {
    match node_class(attribute) {
        "Expressir::Model::Declarations::InverseAttribute" => {
            Some(shacl_inverse_shape(scope, attribute))
        }
        "Expressir::Model::Declarations::DerivedAttribute" => {
            Some(shacl_derived_shape(scope, attribute))
        }
        "Expressir::Model::Declarations::Attribute" => Some(shacl_explicit_shape(scope, attribute)),
        _ => None,
    }
}

fn shacl_shape_for(scope: &ShaclScope, entity: &Value) -> ShaclShape {
    let id = entity.get("id").and_then(Value::as_str).unwrap_or("");
    let supertypes = entity
        .get("subtype_of")
        .and_then(Value::as_array)
        .map(|refs| refs.iter().filter_map(reference_node_id).collect())
        .unwrap_or_default();
    let properties = entity
        .get("attributes")
        .and_then(Value::as_array)
        .map(|attributes| {
            attributes
                .iter()
                .filter_map(|attribute| shacl_property_shape(scope, attribute))
                .collect()
        })
        .unwrap_or_default();
    ShaclShape {
        id: format!("{id}Shape"),
        entity: id.to_string(),
        abstract_: entity.get("abstract").and_then(Value::as_bool) == Some(true),
        supertypes,
        properties,
    }
}

fn shacl_shapes(scope: &ShaclScope) -> Vec<ShaclShape> {
    scope
        .schema
        .get("entities")
        .and_then(Value::as_array)
        .map(|entities| {
            entities
                .iter()
                .map(|entity| shacl_shape_for(scope, entity))
                .collect()
        })
        .unwrap_or_default()
}

// ---- Turtle rendering ----

const SHACL_INDENT: &str = "    ";

fn shacl_prefix_block(base_iri: &str) -> String {
    let mut lines = vec![format!("@prefix ex: <{base_iri}> .")];
    lines.extend(
        SHACL_PREFIXES
            .iter()
            .map(|(name, iri)| format!("@prefix {name}: <{iri}> .")),
    );
    lines.join("\n")
}

fn shacl_shape_turtle(shape: &ShaclShape) -> String {
    let mut predicates = vec![
        "a sh:NodeShape".to_string(),
        format!("sh:targetClass ex:{}", shape.entity),
    ];
    if shape.abstract_ {
        predicates.push(format!(
            "rdfs:comment {}",
            quote("EXPRESS ABSTRACT SUPERTYPE")
        ));
    }
    for parent in &shape.supertypes {
        predicates.push(format!("sh:node ex:{parent}Shape"));
    }
    for property in &shape.properties {
        predicates.push(format!(
            "sh:property {}",
            shacl_property_node_turtle(property)
        ));
    }
    let mut lines = vec![format!("ex:{} {}", shape.id, predicates[0])];
    for predicate in predicates.iter().skip(1) {
        lines.push(format!("{SHACL_INDENT}{predicate}"));
    }
    format!("{} .", lines.join(" ;\n"))
}

fn shacl_property_node_turtle(property: &ShaclProperty) -> String {
    let inner = shacl_property_lines(property)
        .iter()
        .map(|line| format!("{SHACL_INDENT}{SHACL_INDENT}{line}"))
        .collect::<Vec<_>>()
        .join(" ;\n");
    format!("[\n{inner}\n{SHACL_INDENT}]")
}

fn shacl_property_lines(property: &ShaclProperty) -> Vec<String> {
    let mut lines = vec![format!("sh:path {}", shacl_path_turtle(&property.path))];
    for constraint in &property.constraints {
        lines.extend(shacl_constraint_lines(constraint));
    }
    if let Some(min_count) = property.min_count {
        lines.push(format!("sh:minCount {min_count}"));
    }
    if let Some(max_count) = property.max_count {
        lines.push(format!("sh:maxCount {max_count}"));
    }
    for comment in &property.comments {
        lines.push(format!("rdfs:comment {}", quote(comment)));
    }
    lines
}

fn shacl_path_turtle(path: &ShaclPath) -> String {
    match path {
        ShaclPath::Inverse(id) => format!("[ sh:inversePath ex:{id} ]"),
        ShaclPath::Direct(id) => format!("ex:{id}"),
    }
}

fn shacl_constraint_lines(constraint: &Constraint) -> Vec<String> {
    match constraint {
        Constraint::Datatype(value) => vec![format!("sh:datatype {value}")],
        Constraint::Class(value) => vec![format!("sh:class {value}")],
        Constraint::In(values) => {
            let joined = values
                .iter()
                .map(|value| quote(value))
                .collect::<Vec<_>>()
                .join(" ");
            vec![format!("sh:in ( {joined} )")]
        }
        Constraint::Or(branches) => vec![shacl_or_turtle(branches)],
    }
}

fn shacl_or_turtle(branches: &[Vec<Constraint>]) -> String {
    let entries = branches
        .iter()
        .map(|branch| {
            format!(
                "{SHACL_INDENT}{SHACL_INDENT}{SHACL_INDENT}[ {} ]",
                shacl_branch_turtle(branch)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("sh:or (\n{entries}\n{SHACL_INDENT}{SHACL_INDENT})")
}

fn shacl_branch_turtle(branch: &[Constraint]) -> String {
    branch
        .iter()
        .flat_map(shacl_constraint_lines)
        .collect::<Vec<_>>()
        .join(" ; ")
}

/// The ruby `Interop::Shacl#export`: the SHACL 1.0 shapes graph in
/// Turtle over a schema in its wire scope.
fn shacl_export(scope: &ShaclScope, base_iri: &str) -> String {
    let blocks: Vec<String> = shacl_shapes(scope).iter().map(shacl_shape_turtle).collect();
    let mut parts = vec![shacl_prefix_block(base_iri), String::new()];
    parts.extend(blocks);
    parts.join("\n")
}

// ---- JSON-LD rendering ----

fn id_node(id: &str) -> Value {
    let mut node = Map::new();
    node.insert("@id".to_string(), Value::String(id.to_string()));
    Value::Object(node)
}

fn shacl_jsonld_shape(shape: &ShaclShape) -> Value {
    let mut node = Map::new();
    node.insert("@id".to_string(), Value::String(format!("ex:{}", shape.id)));
    node.insert(
        "@type".to_string(),
        Value::String("sh:NodeShape".to_string()),
    );
    node.insert(
        "sh:targetClass".to_string(),
        id_node(&format!("ex:{}", shape.entity)),
    );
    if shape.abstract_ {
        node.insert(
            "rdfs:comment".to_string(),
            Value::String("EXPRESS ABSTRACT SUPERTYPE".to_string()),
        );
    }
    if !shape.supertypes.is_empty() {
        node.insert(
            "sh:node".to_string(),
            Value::Array(
                shape
                    .supertypes
                    .iter()
                    .map(|parent| id_node(&format!("ex:{parent}Shape")))
                    .collect(),
            ),
        );
    }
    if !shape.properties.is_empty() {
        node.insert(
            "sh:property".to_string(),
            Value::Array(shape.properties.iter().map(shacl_jsonld_property).collect()),
        );
    }
    Value::Object(node)
}

fn shacl_jsonld_property(property: &ShaclProperty) -> Value {
    let mut node = Map::new();
    node.insert("sh:path".to_string(), shacl_jsonld_path(&property.path));
    for constraint in &property.constraints {
        shacl_jsonld_constraint(&mut node, constraint);
    }
    if let Some(min_count) = property.min_count {
        node.insert("sh:minCount".to_string(), Value::from(min_count));
    }
    if let Some(max_count) = property.max_count {
        node.insert("sh:maxCount".to_string(), Value::from(max_count));
    }
    if let Some(comment) = property.comments.first() {
        node.insert(
            "rdfs:comment".to_string(),
            Value::String((*comment).to_string()),
        );
    }
    Value::Object(node)
}

fn shacl_jsonld_path(path: &ShaclPath) -> Value {
    match path {
        ShaclPath::Direct(id) => id_node(&format!("ex:{id}")),
        ShaclPath::Inverse(id) => {
            let mut node = Map::new();
            node.insert("sh:inversePath".to_string(), id_node(&format!("ex:{id}")));
            Value::Object(node)
        }
    }
}

fn shacl_jsonld_constraint(node: &mut Map<String, Value>, constraint: &Constraint) {
    match constraint {
        Constraint::Datatype(value) => {
            node.insert("sh:datatype".to_string(), id_node(value));
        }
        Constraint::Class(value) => {
            node.insert("sh:class".to_string(), id_node(value));
        }
        Constraint::In(values) => {
            let mut list = Map::new();
            list.insert(
                "@list".to_string(),
                Value::Array(values.iter().cloned().map(Value::String).collect()),
            );
            node.insert("sh:in".to_string(), Value::Object(list));
        }
        Constraint::Or(branches) => {
            let mut list = Map::new();
            list.insert(
                "@list".to_string(),
                Value::Array(
                    branches
                        .iter()
                        .map(|branch| {
                            let mut branch_node = Map::new();
                            for constraint in branch {
                                shacl_jsonld_constraint(&mut branch_node, constraint);
                            }
                            Value::Object(branch_node)
                        })
                        .collect(),
                ),
            );
            node.insert("sh:or".to_string(), Value::Object(list));
        }
    }
}

/// The ruby `Interop::Shacl#export_jsonld(pretty:)` document.
fn shacl_jsonld_document(scope: &ShaclScope, base_iri: &str) -> Value {
    let mut context = Map::new();
    context.insert("ex".to_string(), Value::String(base_iri.to_string()));
    for (name, iri) in SHACL_PREFIXES {
        context.insert((*name).to_string(), Value::String((*iri).to_string()));
    }
    let mut document = Map::new();
    document.insert("@context".to_string(), Value::Object(context));
    document.insert(
        "@graph".to_string(),
        Value::Array(shacl_shapes(scope).iter().map(shacl_jsonld_shape).collect()),
    );
    Value::Object(document)
}

fn jsonld_term_names(schema: &Value) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let entities = schema
        .get("entities")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for entity in entities {
        if let Some(id) = entity.get("id").and_then(Value::as_str) {
            names.push(id.to_string());
        }
    }
    for entity in entities {
        for attribute in entity
            .get("attributes")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if let Some(id) = attribute.get("id").and_then(Value::as_str) {
                names.push(id.to_string());
            }
        }
    }
    for type_node in schema
        .get("types")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        if let Some(id) = type_node.get("id").and_then(Value::as_str) {
            names.push(id.to_string());
        }
        if let Some(underlying) = type_node.get("underlying_type") {
            if node_class(underlying) == "Expressir::Model::DataTypes::Enumeration" {
                for item in underlying
                    .get("items")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                {
                    if let Some(id) = item.get("id").and_then(Value::as_str) {
                        names.push(id.to_string());
                    }
                }
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

fn jsonld_reserved_term(name: &str) -> bool {
    name.starts_with('@')
        || name == "ex"
        || JSONLD_PREFIXES.iter().any(|(prefix, _)| *prefix == name)
}

/// The ruby `Interop::JsonLd#context` / `#document`.
fn jsonld_context_document(scope: &ShaclScope, base_iri: &str) -> Value {
    let mut context = Map::new();
    context.insert("@vocab".to_string(), Value::String(base_iri.to_string()));
    context.insert("ex".to_string(), Value::String(base_iri.to_string()));
    for (name, iri) in JSONLD_PREFIXES {
        context.insert((*name).to_string(), Value::String((*iri).to_string()));
    }
    for name in jsonld_term_names(scope.schema) {
        if jsonld_reserved_term(&name) {
            continue;
        }
        context.insert(name.clone(), Value::String(format!("ex:{name}")));
    }
    let mut document = Map::new();
    document.insert("@context".to_string(), Value::Object(context));
    Value::Object(document)
}

fn parse_schema_wire(schema_json: &str) -> Result<Value, String> {
    serde_json::from_str(schema_json).map_err(|e| format!("schema json: {e}"))
}

/// Runs `render` over the schema in its wire scope: an ExpFile or
/// repository wire (`{"schemas": [...]}`) renders `schemas[0]` with
/// the sibling schemas as the interface-resolution universe; any other
/// object is a single schema node.
fn with_shacl_scope<R>(
    schema_json: &str,
    render: impl FnOnce(&ShaclScope<'_>) -> R,
) -> Result<R, String> {
    let value = parse_schema_wire(schema_json)?;
    if let Some(items) = value.get("schemas").and_then(Value::as_array) {
        let schema = items
            .first()
            .filter(|schema| schema.is_object())
            .ok_or_else(|| "no schema in the wire".to_string())?;
        let schemas: Vec<&Value> = items.iter().filter(|schema| schema.is_object()).collect();
        let scope = ShaclScope { schema, schemas };
        return Ok(render(&scope));
    }
    if !value.is_object() {
        return Err("schema json: expected a schema object".to_string());
    }
    let scope = ShaclScope {
        schema: &value,
        schemas: vec![&value],
    };
    Ok(render(&scope))
}

fn render_json(value: &Value, pretty: bool) -> Result<String, String> {
    let rendered = if pretty {
        serde_json::to_string_pretty(value)
    } else {
        serde_json::to_string(value)
    };
    rendered.map_err(|e| format!("result json: {e}"))
}

/// The delegation entry: a schema wire + the base IRI (empty = the
/// default `https://expressir.org/owl/{id}#`) in, the SHACL 1.0 shapes
/// graph in Turtle out (`Interop::Shacl.export`). The wire may be a
/// schema node or an ExpFile/repository wire (the first schema is
/// rendered, the siblings resolve its `USE`/`REFERENCE FROM` items).
pub fn shacl_json(schema_json: &str, base_iri: &str) -> Result<String, String> {
    with_shacl_scope(schema_json, |scope| {
        shacl_export(scope, &rdf_base_iri(scope.schema, base_iri))
    })
}

/// The delegation entry: a schema wire + base IRI (empty = default) +
/// `pretty` in, the SHACL shapes graph serialized as JSON-LD out
/// (`Interop::Shacl.export_jsonld`).
pub fn shacl_jsonld_json(
    schema_json: &str,
    base_iri: &str,
    pretty: bool,
) -> Result<String, String> {
    with_shacl_scope(schema_json, |scope| {
        let document = shacl_jsonld_document(scope, &rdf_base_iri(scope.schema, base_iri));
        render_json(&document, pretty)
    })?
}

/// The delegation entry: a schema wire + base IRI (empty = default) +
/// `pretty` in, the JSON-LD `@context` document out
/// (`Interop::JsonLd.export`, also `Interop::Shacl.export_context`).
pub fn jsonld_context_json(
    schema_json: &str,
    base_iri: &str,
    pretty: bool,
) -> Result<String, String> {
    with_shacl_scope(schema_json, |scope| {
        let document = jsonld_context_document(scope, &rdf_base_iri(scope.schema, base_iri));
        render_json(&document, pretty)
    })?
}

/// The format-selecting delegation entry matching `expressir
/// export-shacl --format`: `turtle` (or empty, the default) is the
/// shapes graph in Turtle, `jsonld` the shapes graph as JSON-LD,
/// `context` the JSON-LD `@context` document. `pretty` selects
/// pretty-printed JSON for the JSON formats.
pub fn shacl_export_json(
    schema_json: &str,
    base_iri: &str,
    format: &str,
    pretty: bool,
) -> Result<String, String> {
    match format.to_lowercase().as_str() {
        "" | "turtle" => shacl_json(schema_json, base_iri),
        "jsonld" => shacl_jsonld_json(schema_json, base_iri, pretty),
        "context" => jsonld_context_json(schema_json, base_iri, pretty),
        _ => Err(format!(
            "unsupported format '{format}' (expected: turtle, jsonld, context)"
        )),
    }
}
