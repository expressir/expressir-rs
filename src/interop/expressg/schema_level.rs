//! The ISO 10303-11:2004 Annex D schema-level diagram as a DIM 0.2
//! document — a port of `Expressir::Interop::Expressg::SchemaLevel`.

use std::collections::HashMap;

use serde_json::Value;

use super::dim::{self, EdgeSpec, Label, NodeSpec, Placement};
use super::model;
use super::TextOption;

/// One schema entry of a schema-level diagram: a loaded schema model
/// or an unloaded interface target name.
#[derive(Clone)]
pub(crate) enum Entry<'a> {
    Loaded(&'a Value),
    Name(String),
}

impl<'a> Entry<'a> {
    fn schema(&self) -> Option<&'a Value> {
        match self {
            Entry::Loaded(schema) => Some(schema),
            Entry::Name(_) => None,
        }
    }

    fn display_id(&self) -> String {
        match self {
            Entry::Loaded(schema) => model::id_text(schema).unwrap_or_default(),
            Entry::Name(name) => name.clone(),
        }
    }

    fn key(&self) -> String {
        self.display_id().to_lowercase()
    }
}

pub(crate) fn find_schema<'a>(repository: &[&'a Value], name: &str) -> Option<&'a Value> {
    repository
        .iter()
        .copied()
        .find(|candidate| model::id_text(candidate).is_some_and(|id| model::case_eq(&id, name)))
}

/// The CLI's schema-level entry set (`schema_level_entries`): the
/// loaded schemas, followed by the `USE`/`REFERENCE` interface targets
/// that are not loaded in the repository, in first-seen order.
pub(crate) fn entries_for<'a>(loaded: &[&'a Value]) -> Vec<Entry<'a>> {
    let mut ids: Vec<String> = loaded
        .iter()
        .map(|schema| model::id_text(schema).unwrap_or_default())
        .collect();
    let mut entries: Vec<Entry<'a>> = loaded.iter().map(|schema| Entry::Loaded(schema)).collect();
    for schema in loaded {
        for interface in model::interfaces(schema) {
            let Some(name) = model::interface_schema_id(interface) else {
                continue;
            };
            if ids.iter().any(|id| model::case_eq(id, &name)) {
                continue;
            }
            ids.push(name.clone());
            entries.push(Entry::Name(name));
        }
    }
    entries
}

fn instance_tokens(
    entry: &Entry<'_>,
    instances: Option<&HashMap<String, Vec<Option<String>>>>,
) -> Vec<Option<String>> {
    if let Some(tokens) = instances.and_then(|map| map.get(&entry.key())) {
        if !tokens.is_empty() {
            return tokens.clone();
        }
    }
    vec![None]
}

fn instance_id(entry: &Entry<'_>, index: usize) -> String {
    let base = format!("schema-{}", entry.display_id());
    if index == 0 {
        base
    } else {
        format!("{base}-occ{}", index + 1)
    }
}

fn schema_node(entry: &Entry<'_>, node_id: &str, href: Option<&str>) -> Value {
    dim::node(&NodeSpec {
        id: node_id,
        content: &[dim::label(&entry.display_id(), "title")],
        shape: Some("rect"),
        stroke: None,
        bars: None,
        frame: None,
        divider: true,
        link: href,
    })
}

fn pick_instance(
    entry: &Entry<'_>,
    instances: Option<&HashMap<String, Vec<Option<String>>>>,
    cursors: &mut HashMap<String, usize>,
) -> String {
    let count = instance_tokens(entry, instances).len().max(1);
    let cursor = cursors.entry(entry.key()).or_insert(0);
    let index = *cursor % count;
    *cursor += 1;
    instance_id(entry, index)
}

/// Ruby `(x).round(3)` over a positive fraction.
fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn interface_labels(interface: &Value) -> Vec<Label> {
    let items = model::interface_items(interface);
    if items.is_empty() {
        return Vec::new();
    }
    let texts: Vec<String> = items
        .iter()
        .map(|item| {
            if model::case_eq(&item.alias, &item.original) {
                item.original.clone()
            } else {
                format!("{} > {}", item.original, item.alias)
            }
        })
        .collect();
    let kind = model::str_field(interface, "kind");
    let side = if kind == Some("REFERENCE") {
        "below"
    } else {
        "above"
    };
    let total = texts.len();
    texts
        .into_iter()
        .enumerate()
        .map(|(index, text)| {
            let placement = if total == 1 {
                Placement::Text("middle".to_string())
            } else {
                Placement::Fraction(round3((index + 1) as f64 / (total + 1) as f64))
            };
            Label::at(text, placement, side)
        })
        .collect()
}

fn build_edges(
    entries: &[Entry<'_>],
    instances: Option<&HashMap<String, Vec<Option<String>>>>,
) -> Vec<Value> {
    let mut edges: Vec<Value> = Vec::new();
    let mut seen_ids: HashMap<String, usize> = HashMap::new();
    let mut cursors: HashMap<String, usize> = HashMap::new();
    let open_circle = dim::Ends::target("open-circle");
    for source_entry in entries {
        let Some(source_schema) = source_entry.schema() else {
            continue;
        };
        for interface in model::interfaces(source_schema) {
            let Some(target_name) = model::interface_schema_id(interface) else {
                continue;
            };
            let target_key = target_name.to_lowercase();
            let Some(target_entry) = entries.iter().find(|entry| entry.key() == target_key) else {
                continue;
            };
            let kind = model::str_field(interface, "kind").unwrap_or("");
            let mut edge_id = format!(
                "{}-{}-{}",
                kind.to_lowercase(),
                source_entry.display_id(),
                target_entry.display_id()
            );
            let count = seen_ids.entry(edge_id.clone()).or_insert(0);
            *count += 1;
            if *count > 1 {
                edge_id = format!("{edge_id}-{count}");
            }
            let source_id = pick_instance(source_entry, instances, &mut cursors);
            let target_id = pick_instance(target_entry, instances, &mut cursors);
            let reference = kind == "REFERENCE";
            let labels = interface_labels(interface);
            edges.push(dim::edge(&EdgeSpec {
                id: &edge_id,
                sources: &[source_id],
                targets: &[target_id],
                style: if reference {
                    "reference"
                } else {
                    "association"
                },
                line: if reference { "dashed" } else { "solid" },
                ends: &open_circle,
                labels: &labels,
                link: None,
            }));
        }
    }
    edges
}

/// `SchemaLevel#export` with the optional per-entry instance token lists
/// (the page-scoped hotspot occurrences).
pub(crate) fn build(
    entries: &[Entry<'_>],
    title: TextOption,
    description: TextOption,
    graph_id: Option<&str>,
    instances: Option<&HashMap<String, Vec<Option<String>>>>,
) -> Value {
    let mut children: Vec<Value> = Vec::new();
    for entry in entries {
        for (index, href) in instance_tokens(entry, instances).iter().enumerate() {
            children.push(schema_node(
                entry,
                &instance_id(entry, index),
                href.as_deref(),
            ));
        }
    }
    let ids: Vec<String> = entries.iter().map(Entry::display_id).collect();
    let title = title.resolve(|| {
        format!(
            "Complete schema level diagram of {} (Page 1 of 1)",
            ids.join(", ")
        )
    });
    let description =
        description.resolve(|| format!("EXPRESS-G schema level diagram of {}", ids.join(", ")));
    let graph_id = graph_id
        .map(str::to_string)
        .unwrap_or_else(|| format!("schemas-{}", ids.join("-")));
    let edges = build_edges(entries, instances);
    dim::document(
        &graph_id,
        children,
        edges,
        title.as_deref(),
        description.as_deref(),
    )
}
