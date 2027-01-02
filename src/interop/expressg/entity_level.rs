//! The ISO 10303-11:2004 Annex D entity-level diagram of one schema as
//! a DIM 0.2 document — a port of
//! `Expressir::Interop::Expressg::EntityLevel`.

use std::collections::HashMap;

use serde_json::Value;

use super::dim::{self, EdgeSpec, NodeSpec};
use super::entity_graph::EntityGraph;
use super::model;
use super::TextOption;

pub(crate) fn build(
    schema: &Value,
    repository: &[&Value],
    title: TextOption,
    description: TextOption,
) -> Value {
    let schema_id = model::id_text(schema).unwrap_or_default();
    let graph = EntityGraph::new(schema, repository);
    let id_by_key: HashMap<&str, String> = graph
        .nodes
        .iter()
        .map(|node| (node.key.as_str(), dim::sanitize_id(&node.id)))
        .collect();
    let edges: Vec<Value> = graph
        .edges
        .iter()
        .filter_map(|edge| {
            let source = id_by_key.get(edge.source_key.as_str())?.clone();
            let target = id_by_key.get(edge.target_key.as_str())?.clone();
            Some(dim::edge(&EdgeSpec {
                id: &edge.key,
                sources: &[source],
                targets: &[target],
                style: &edge.style,
                line: &edge.line,
                ends: &edge.ends,
                labels: &edge.labels,
                link: None,
            }))
        })
        .collect();
    let mut children: Vec<Value> = graph
        .nodes
        .iter()
        .map(|node| {
            dim::node(&NodeSpec {
                id: &node.id,
                content: &node.content,
                shape: node.shape.as_deref(),
                stroke: node.stroke.as_deref(),
                bars: node.bars.as_deref(),
                frame: node.frame.as_deref(),
                divider: node.divider,
                link: None,
            })
        })
        .collect();
    dim::apply_port_heights(&mut children, &edges);
    let title =
        title.resolve(|| format!("Complete entity level diagram of {schema_id} (Page 1 of 1)"));
    let description =
        description.resolve(|| format!("EXPRESS-G entity level diagram of schema {schema_id}"));
    dim::document(
        &format!("schema-{schema_id}"),
        children,
        edges,
        title.as_deref(),
        description.as_deref(),
    )
}
