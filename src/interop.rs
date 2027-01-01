//! The remaining export faces (expressir#641): a port of
//! `Expressir::Interop::Owl` (OWL 2 / RDF Turtle), `Interop::JsonSchema`
//! (JSON Schema 2020-12) and `Express::InterfaceDot` (the eeng
//! interface GraphViz emitter) over the model-hash wire. The
//! `*_json` entries are the delegation faces; the parity gate
//! replays the ruby lanes byte-for-byte.

use serde_json::{json, Map, Value};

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
    let mut visited_schemas: Vec<&Value> = Vec::new();
    queue.push_back((root_key.clone(), 0));
    while let Some((key, level)) = queue.pop_front() {
        if visited.contains(&key) || options.prune.contains(&key) {
            continue;
        }
        visited.push(key.clone());
        if let Some(schema) = by_name.get(&key) {
            visited_schemas.push(schema);
        }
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
    let named: Vec<&String> = edges.iter().flat_map(|(_, f, t, _)| [f, t]).collect();
    for schema in &visited_schemas {
        let id = schema.get("id").and_then(Value::as_str).unwrap_or("");
        let key = id.to_lowercase();
        if !named.contains(&&key) {
            out.push_str(&format!("  {key};\n"));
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

fn owl_export(schema: &Value, base_iri: &str) -> String {
    let schema_id = schema.get("id").and_then(Value::as_str).unwrap_or("");
    let mut blocks: Vec<String> = Vec::new();
    blocks.push(owl_block(
        &[
            "a owl:Ontology".to_string(),
            format!("rdfs:label {}", quote(schema_id)),
        ],
        Some(&format!("<{base_iri}>")),
    ));
    for type_node in schema
        .get("types")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        blocks.extend(owl_type_blocks(schema, type_node));
    }
    for entity in schema
        .get("entities")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        blocks.extend(owl_entity_blocks(schema, entity));
    }
    let mut prefixes: Vec<String> = vec![format!("@prefix ex: <{base_iri}> .")];
    prefixes.extend(
        OWL_PREFIXES
            .iter()
            .map(|(name, iri)| format!("@prefix {name}: <{iri}> .")),
    );
    format!("{}\n\n{}", prefixes.join("\n"), blocks.join("\n"))
}

fn owl_entity_blocks(schema: &Value, entity: &Value) -> Vec<String> {
    let id = entity.get("id").and_then(Value::as_str).unwrap_or("");
    let mut lines = vec![
        "a owl:Class".to_string(),
        format!("rdfs:label {}", quote(id)),
    ];
    let supertypes = entity
        .get("subtype_of")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !supertypes.is_empty() {
        let parents: Vec<String> = supertypes
            .iter()
            .filter_map(|p| p.get("id").and_then(Value::as_str))
            .map(|id| format!("ex:{id}"))
            .collect();
        lines.push(format!("rdfs:subClassOf {}", parents.join(", ")));
    }
    if entity.get("abstract").and_then(Value::as_bool) == Some(true) {
        lines.push(format!(
            "rdfs:comment {}",
            quote("EXPRESS ABSTRACT SUPERTYPE")
        ));
    }
    let mut blocks = vec![owl_block(&lines, Some(&format!("ex:{id}")))];
    for attribute in owl_explicit_attributes(entity) {
        let attribute_type = attribute.get("type").cloned().unwrap_or(Value::Null);
        let range = owl_range(&attribute_type);
        let kind = if owl_object_property(schema, &attribute_type, &mut Vec::new()) {
            "owl:ObjectProperty"
        } else {
            "owl:DatatypeProperty"
        };
        let mut lines = vec![
            format!("a {kind}"),
            format!("rdfs:domain ex:{id}"),
            format!("rdfs:range {range}"),
        ];
        if attribute.get("optional").and_then(Value::as_bool) == Some(true) {
            lines.push(format!("rdfs:comment {}", quote("OPTIONAL")));
        }
        let subject = format!(
            "ex:{}",
            attribute.get("id").and_then(Value::as_str).unwrap_or("")
        );
        blocks.push(owl_block(&lines, Some(&subject)));
    }
    blocks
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

fn owl_type_blocks(schema: &Value, type_node: &Value) -> Vec<String> {
    let name = type_node.get("id").and_then(Value::as_str).unwrap_or("");
    let underlying = type_node
        .get("underlying_type")
        .cloned()
        .unwrap_or(Value::Null);
    let class = underlying
        .get("_class")
        .and_then(Value::as_str)
        .unwrap_or("");
    match class {
        "Expressir::Model::DataTypes::Enumeration" => {
            owl_enumeration_blocks(schema, name, &underlying, &mut Vec::new())
        }
        "Expressir::Model::DataTypes::Select" => {
            let items = owl_select_items(schema, &underlying, &mut Vec::new());
            let refs: Vec<String> = items.iter().map(|item| format!("ex:{item}")).collect();
            vec![owl_block(
                &[
                    "a owl:Class".to_string(),
                    format!("rdfs:label {}", quote(name)),
                    format!(
                        "owl:equivalentClass [ a owl:Class ; owl:unionOf ( {} ) ]",
                        refs.join(" ")
                    ),
                ],
                Some(&format!("ex:{name}")),
            )]
        }
        _ => vec![owl_defined_type_block(name, &underlying)],
    }
}

fn owl_enumeration_blocks(
    schema: &Value,
    name: &str,
    enumeration: &Value,
    seen: &mut Vec<usize>,
) -> Vec<String> {
    let key = enumeration
        .as_object()
        .map(|o| o as *const _ as usize)
        .unwrap_or(0);
    if seen.contains(&key) {
        return Vec::new();
    }
    seen.push(key);
    let mut blocks = vec![owl_block(
        &[
            "a owl:Class".to_string(),
            format!("rdfs:label {}", quote(name)),
        ],
        Some(&format!("ex:{name}")),
    )];
    for value in owl_enumeration_values(schema, enumeration, seen) {
        blocks.push(format!("ex:{value} a owl:NamedIndividual, ex:{name} ."));
    }
    blocks
}

#[allow(clippy::only_used_in_recursion)]
fn owl_enumeration_values(
    schema: &Value,
    enumeration: &Value,
    seen: &mut Vec<usize>,
) -> Vec<String> {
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
                values.extend(owl_enumeration_values(schema, &underlying, seen));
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

fn owl_select_items(schema: &Value, select: &Value, seen: &mut Vec<usize>) -> Vec<String> {
    let key = select
        .as_object()
        .map(|o| o as *const _ as usize)
        .unwrap_or(0);
    if seen.contains(&key) {
        return Vec::new();
    }
    seen.push(key);
    let mut names: Vec<String> = Vec::new();
    if let Some(based_on) = select.get("based_on") {
        if let Some(base_type) = owl_resolve(schema, based_on) {
            let underlying = base_type
                .get("underlying_type")
                .cloned()
                .unwrap_or(Value::Null);
            if underlying.get("_class").and_then(Value::as_str)
                == Some("Expressir::Model::DataTypes::Select")
            {
                names.extend(owl_select_items(schema, &underlying, seen));
            }
        }
    }
    if let Some(items) = select.get("items").and_then(Value::as_array) {
        names.extend(
            items
                .iter()
                .filter_map(|i| i.get("id").and_then(Value::as_str))
                .map(str::to_string),
        );
    }
    names.dedup();
    names
}

fn owl_defined_type_block(name: &str, underlying: &Value) -> String {
    let class = underlying
        .get("_class")
        .and_then(Value::as_str)
        .unwrap_or("");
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
        let id = underlying.get("id").and_then(Value::as_str).unwrap_or("");
        lines.push(format!("rdfs:subClassOf ex:{id}"));
    } else {
        lines.push("rdfs:subClassOf rdf:List".to_string());
    }
    owl_block(&lines, Some(&format!("ex:{name}")))
}

fn owl_object_property(schema: &Value, type_node: &Value, seen: &mut Vec<String>) -> bool {
    let class = type_node
        .get("_class")
        .and_then(Value::as_str)
        .unwrap_or("");
    match class {
        "Expressir::Model::DataTypes::List"
        | "Expressir::Model::DataTypes::Array"
        | "Expressir::Model::DataTypes::Set"
        | "Expressir::Model::DataTypes::Bag"
        | "Expressir::Model::DataTypes::Select"
        | "Expressir::Model::DataTypes::Enumeration" => true,
        "Expressir::Model::References::SimpleReference" => {
            let id = type_node.get("id").and_then(Value::as_str).unwrap_or("");
            if seen.iter().any(|s| s == id) {
                return false;
            }
            match owl_resolve(schema, type_node) {
                Some(target) => {
                    let target_class = target.get("_class").and_then(Value::as_str).unwrap_or("");
                    match target_class {
                        "Expressir::Model::Declarations::Entity" => true,
                        "Expressir::Model::Declarations::Type" => {
                            seen.push(id.to_string());
                            let underlying = target
                                .get("underlying_type")
                                .cloned()
                                .unwrap_or(Value::Null);
                            owl_object_property(schema, &underlying, seen)
                        }
                        _ => false,
                    }
                }
                None => false,
            }
        }
        _ => false,
    }
}

fn owl_range(type_node: &Value) -> String {
    let class = type_node
        .get("_class")
        .and_then(Value::as_str)
        .unwrap_or("");
    match class {
        "Expressir::Model::DataTypes::List"
        | "Expressir::Model::DataTypes::Array"
        | "Expressir::Model::DataTypes::Set"
        | "Expressir::Model::DataTypes::Bag" => "rdf:List".to_string(),
        "Expressir::Model::DataTypes::Enumeration" | "Expressir::Model::DataTypes::Select" => {
            "rdfs:Resource".to_string()
        }
        "Expressir::Model::References::SimpleReference" => {
            format!(
                "ex:{}",
                type_node.get("id").and_then(Value::as_str).unwrap_or("")
            )
        }
        _ => primitive_range(class)
            .unwrap_or("rdfs:Resource")
            .to_string(),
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

/// The delegation entry: a schema wire + the base IRI (empty = the
/// default) in, the Turtle text out.
pub fn owl_json(schema_json: &str, base_iri: &str) -> Result<String, String> {
    let schema: Value =
        serde_json::from_str(schema_json).map_err(|e| format!("schema json: {e}"))?;
    let id = schema.get("id").and_then(Value::as_str).unwrap_or("");
    let base = if base_iri.is_empty() {
        format!("https://expressir.org/owl/{id}#")
    } else {
        base_iri.to_string()
    };
    Ok(owl_export(&schema, &base))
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
