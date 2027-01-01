//! EXPRESS-G (ISO 10303-11:2004 Annex D) emission in DIM 0.2
//! (expressir#1055, #1056, #1092) — a port of
//! `Expressir::Interop::Expressg`: the entity-level emitter, the
//! schema-level emitter, the `__expressg` page plan, page composition
//! and the etassia renderer bridge. The emitters match the Ruby
//! `Expressir::Interop::Expressg` output byte-for-byte on the Ruby
//! goldens.

pub mod dim;

mod entity_graph;
mod entity_level;
mod entity_page_builder;
mod model;
mod page_plan;
mod pages;
mod renderer;
mod schema_level;

use serde_json::{Map, Value};

pub use renderer::{RenderError, RenderErrorKind};

/// A title/description option matching the ruby `title:`/`description:`
/// keyword: absent (default text), `false` (omit the field), or a
/// custom string (even empty).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TextOption {
    Default,
    Omit,
    Custom(String),
}

impl TextOption {
    fn resolve(self, default: impl FnOnce() -> String) -> Option<String> {
        match self {
            TextOption::Default => Some(default()),
            TextOption::Omit => None,
            TextOption::Custom(text) => Some(text),
        }
    }
}

/// The wire scope of one emission: the selected schema plus the
/// repository schema list (empty for a lone schema node wire, which has
/// no parent ExpFile — the ruby `schema_container` is then nil).
struct Scope<'a> {
    schema: &'a Value,
    schemas: Vec<&'a Value>,
}

fn parse_wire(wire_json: &str) -> Result<Value, String> {
    let value: Value = serde_json::from_str(wire_json).map_err(|e| format!("wire json: {e}"))?;
    if !value.is_object() {
        return Err("wire json: expected a schema or ExpFile object".to_string());
    }
    Ok(value)
}

fn schema_id_of(value: &Value) -> String {
    value
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn scope_of<'a>(root: &'a Value, schema: &str) -> Result<Scope<'a>, String> {
    if let Some(items) = root.get("schemas").and_then(Value::as_array) {
        let schemas: Vec<&Value> = items.iter().filter(|entry| entry.is_object()).collect();
        if schemas.is_empty() {
            return Err("no schema in the wire".to_string());
        }
        let selected = if schema.is_empty() {
            schemas[0]
        } else {
            schemas
                .iter()
                .copied()
                .find(|entry| model::case_eq(&schema_id_of(entry), schema))
                .ok_or_else(|| format!("no schema '{schema}' in the wire"))?
        };
        Ok(Scope {
            schema: selected,
            schemas,
        })
    } else {
        if !schema.is_empty() && !model::case_eq(&schema_id_of(root), schema) {
            return Err(format!("no schema '{schema}' in the wire"));
        }
        Ok(Scope {
            schema: root,
            schemas: Vec::new(),
        })
    }
}

fn parse_options(options_json: Option<&str>) -> Result<Option<Map<String, Value>>, String> {
    let Some(text) = options_json.filter(|text| !text.trim().is_empty()) else {
        return Ok(None);
    };
    let value: Value = serde_json::from_str(text).map_err(|e| format!("options json: {e}"))?;
    if value.is_null() {
        return Ok(None);
    }
    let Some(map) = value.as_object() else {
        return Err("options json: expected an object or null".to_string());
    };
    Ok(Some(map.clone()))
}

fn text_option(map: Option<&Map<String, Value>>, key: &str) -> Result<TextOption, String> {
    let Some(map) = map else {
        return Ok(TextOption::Default);
    };
    match map.get(key) {
        None | Some(Value::Null) => Ok(TextOption::Default),
        Some(Value::Bool(false)) => Ok(TextOption::Omit),
        Some(Value::String(text)) => Ok(TextOption::Custom(text.clone())),
        Some(_) => Err(format!(
            "options json: {key} must be a string, false or null"
        )),
    }
}

fn graph_id_option(map: Option<&Map<String, Value>>) -> Result<Option<String>, String> {
    let Some(map) = map else {
        return Ok(None);
    };
    match map.get("graph_id") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err("options json: graph_id must be a string or null".to_string()),
    }
}

/// The entity-level DIM 0.2 document as pretty-printed JSON — the ruby
/// `Expressir::Interop::Expressg.entity_json`. `schema` is the schema
/// id in an ExpFile/repository wire (empty selects the first schema);
/// `options_json` may carry `title` / `description` (string, `false` to
/// omit, or null for the default).
pub fn entity_json(
    wire_json: &str,
    schema: &str,
    options_json: Option<&str>,
) -> Result<String, String> {
    let root = parse_wire(wire_json)?;
    let scope = scope_of(&root, schema)?;
    let options = parse_options(options_json)?;
    let title = text_option(options.as_ref(), "title")?;
    let description = text_option(options.as_ref(), "description")?;
    let document = entity_level::build(scope.schema, &scope.schemas, title, description);
    dim::json(&document)
}

/// The schema-level DIM 0.2 document as pretty-printed JSON — the ruby
/// `Expressir::Interop::Expressg.schema_json` over the CLI's entry set
/// (the selected schema, or every schema of the wire, followed by the
/// `USE`/`REFERENCE` interface targets not loaded in the wire).
/// `options_json` may carry `title`, `description` (string, `false` to
/// omit, or null for the default) and `graph_id`.
pub fn schema_json(
    wire_json: &str,
    schema: &str,
    options_json: Option<&str>,
) -> Result<String, String> {
    let root = parse_wire(wire_json)?;
    let options = parse_options(options_json)?;
    let title = text_option(options.as_ref(), "title")?;
    let description = text_option(options.as_ref(), "description")?;
    let graph_id = graph_id_option(options.as_ref())?;

    let loaded: Vec<&Value> = if let Some(items) = root.get("schemas").and_then(Value::as_array) {
        let schemas: Vec<&Value> = items.iter().filter(|entry| entry.is_object()).collect();
        if schemas.is_empty() {
            return Err("no schema in the wire".to_string());
        }
        if schema.is_empty() {
            schemas
        } else {
            let selected = schemas
                .iter()
                .copied()
                .find(|entry| model::case_eq(&schema_id_of(entry), schema))
                .ok_or_else(|| format!("no schema '{schema}' in the wire"))?;
            vec![selected]
        }
    } else {
        if !schema.is_empty() && !model::case_eq(&schema_id_of(&root), schema) {
            return Err(format!("no schema '{schema}' in the wire"));
        }
        vec![&root]
    };

    let entries = schema_level::entries_for(&loaded);
    let document = schema_level::build(&entries, title, description, graph_id.as_deref(), None);
    dim::json(&document)
}

/// Page-level DIM 0.2 documents (a pretty-printed JSON array) — the
/// ruby `Expressir::Interop::Expressg::Pages#export_json`. `options_json`
/// may carry `max_nodes` (default 20), `include_schema_level` (default
/// false) and `plan` (`"auto"`, `"remarks"`, or null for the ruby
/// default: the `__expressg` remarks when the schema has them, else
/// automatic pagination).
pub fn pages_json(
    wire_json: &str,
    schema: &str,
    options_json: Option<&str>,
) -> Result<String, String> {
    let root = parse_wire(wire_json)?;
    let scope = scope_of(&root, schema)?;
    let options = pages::PagesOptions::from_json(options_json)?;
    let documents = pages::build(scope.schema, &scope.schemas, &options)?;
    let rendered = serde_json::to_string_pretty(&Value::Array(documents))
        .map_err(|e| format!("result json: {e}"))?;
    Ok(rendered)
}

/// Renders a DIM 0.2 document to SVG through an external etassia
/// executable (the ruby `Expressir::Interop::Expressg::Renderer`). The
/// typed errors match the ruby classes: invalid documents, an
/// unavailable engine, an engine that predates DIM 0.2, and render
/// failures.
pub fn render_svg(document_json: &str, options_json: Option<&str>) -> Result<String, RenderError> {
    let options = parse_options(options_json).map_err(RenderError::render)?;
    let env = renderer::env_from_options(options.as_ref()).map_err(RenderError::render)?;
    renderer::render(document_json, env.as_ref())
}
