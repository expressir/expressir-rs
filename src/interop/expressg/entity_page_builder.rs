//! Builds one entity-level page DIM 0.2 document — a port of
//! `Expressir::Interop::Expressg::EntityPageBuilder`: the definitions
//! assigned to the page, their support symbols, hotspot occurrence
//! instances, and cross-page origin/target page connectors.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::dim::{self, EdgeSpec, Ends, Label, NodeSpec};
use super::entity_graph::{EdgeRecord, EntityGraph, NodeRecord};
use super::model::{self, case_eq};
use super::page_plan::{OccKind, Occurrence};
use super::pages::{CrossRefs, PageSpec};

static ANCHOR_PAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"_expg(\d+)$").expect("anchor page regex"));

struct Instance {
    href: Option<String>,
    node_id: Option<String>,
}

struct EdgeDescriptor {
    id: String,
    source_key: String,
    target_key: String,
    style: String,
    line: String,
    ends: Ends,
    labels: Vec<Label>,
}

pub(crate) struct EntityPageBuilder<'a, 'g, 'p> {
    schema: &'a Value,
    repository: &'a [&'a Value],
    graph: &'g mut EntityGraph<'a>,
    spec: &'p PageSpec,
    plan_diagrams: &'p [(String, Vec<Occurrence>)],
    assignment: &'p HashMap<String, usize>,
    cross: &'p CrossRefs,
    instances: HashMap<String, Vec<Instance>>,
    key_order: Vec<String>,
    records: HashMap<String, NodeRecord>,
    origin_connectors: HashMap<String, String>,
    target_connectors: Vec<(String, String)>,
    cursors: HashMap<String, usize>,
    page_def_set: HashSet<String>,
}

impl<'a, 'g, 'p> EntityPageBuilder<'a, 'g, 'p> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        schema: &'a Value,
        repository: &'a [&'a Value],
        graph: &'g mut EntityGraph<'a>,
        spec: &'p PageSpec,
        plan_diagrams: &'p [(String, Vec<Occurrence>)],
        assignment: &'p HashMap<String, usize>,
        cross: &'p CrossRefs,
    ) -> Self {
        EntityPageBuilder {
            schema,
            repository,
            graph,
            spec,
            plan_diagrams,
            assignment,
            cross,
            instances: HashMap::new(),
            key_order: Vec::new(),
            records: HashMap::new(),
            origin_connectors: HashMap::new(),
            target_connectors: Vec::new(),
            cursors: HashMap::new(),
            page_def_set: HashSet::new(),
        }
    }

    pub(crate) fn export(mut self) -> Value {
        self.page_def_set = self.spec.definition_keys.iter().cloned().collect();
        self.collect_occurrences();
        self.collect_page_definitions();
        self.collect_connectors();
        let descriptors = self.build_edge_descriptors();
        let mut children = self.build_children();
        let edges: Vec<Value> = descriptors
            .iter()
            .filter_map(|descriptor| self.dim_edge(descriptor))
            .collect();
        dim::apply_port_heights(&mut children, &edges);
        let schema_id = model::id_text(self.schema).unwrap_or_default();
        let graph_id = format!("schema-{schema_id}-page-{}", self.spec.page_number);
        dim::document(
            &graph_id,
            children,
            edges,
            Some(&self.spec.title),
            Some(&self.spec.description),
        )
    }

    fn collect_occurrences(&mut self) {
        let occurrences = self.spec.occurrences.clone();
        for occurrence in &occurrences {
            match occurrence.kind {
                OccKind::Definition => self.collect_definition_occurrence(occurrence),
                OccKind::Schema => {
                    let schema_name = occurrence.schema.clone().unwrap_or_default();
                    let key = format!("schema:{}", schema_name.to_lowercase());
                    if !self.records.contains_key(&key) {
                        let record = self.schema_record(&schema_name);
                        self.records.insert(key.clone(), record);
                    }
                    self.add_instance(&key, Some(occurrence.href()));
                }
                OccKind::Diagram => {
                    let anchor = occurrence.anchor.clone().unwrap_or_default();
                    let key = format!("anchor:{}", anchor.to_lowercase());
                    if !self.records.contains_key(&key) {
                        let record = self.anchor_record(occurrence);
                        self.records.insert(key.clone(), record);
                    }
                    self.add_instance(&key, Some(occurrence.href()));
                }
                OccKind::Other => {
                    let key = format!("other:{}", occurrence.target);
                    if !self.records.contains_key(&key) {
                        let record = placeholder_record(&key, &occurrence.target);
                        self.records.insert(key.clone(), record);
                    }
                    self.add_instance(&key, Some(occurrence.href()));
                }
            }
        }
    }

    fn collect_definition_occurrence(&mut self, occurrence: &Occurrence) {
        let schema_id = model::id_text(self.schema).unwrap_or_default();
        let is_local = occurrence
            .schema
            .as_deref()
            .is_some_and(|schema| case_eq(schema, &schema_id));
        let key = if is_local {
            self.local_occurrence_key(occurrence)
        } else {
            self.external_key_for(occurrence)
        };
        self.add_instance(&key, Some(occurrence.href()));
    }

    fn local_occurrence_key(&mut self, occurrence: &Occurrence) -> String {
        if let Some(definition) = &occurrence.definition {
            if let Some(key) = self.graph.definition_key(definition) {
                return key;
            }
        }
        let key = format!("placeholder:{}", occurrence.target);
        if !self.records.contains_key(&key) {
            let record = placeholder_record(&key, &occurrence.target);
            self.records.insert(key.clone(), record);
        }
        key
    }

    fn collect_page_definitions(&mut self) {
        let keys = self.spec.definition_keys.clone();
        for key in keys {
            if !self.has_instances(&key) {
                self.add_instance(&key, None);
            }
        }
    }

    fn collect_connectors(&mut self) {
        let page = self.spec.page_number;
        let cross = self.cross;
        if let Some((_, ref_indices)) = cross
            .origins_by_page
            .iter()
            .find(|(origin_page, _)| *origin_page == page)
        {
            for &index in ref_indices {
                let info = &cross.refs[index];
                let key = format!("origin:{page}:{}:{}", info.page_number, info.ref_);
                self.origin_connectors
                    .insert(info.target_key.clone(), key.clone());
                if !self.records.contains_key(&key) {
                    let text = format!(
                        "{},{} {}",
                        info.page_number,
                        info.ref_,
                        self.display_name(&info.target_key)
                    );
                    let record = connector_record(&key, &text);
                    self.records.insert(key.clone(), record);
                }
                self.add_instance(&key, None);
            }
        }
        for info in &cross.refs {
            if info.page_number != page {
                continue;
            }
            let key = format!("target:{page}:{}", info.ref_);
            if !self.records.contains_key(&key) {
                let mut origins = info.origins.clone();
                origins.sort_unstable();
                let origins_list = origins
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let text = format!("{},{} ({})", info.page_number, info.ref_, origins_list);
                let record = connector_record(&key, &text);
                self.records.insert(key.clone(), record);
            }
            self.add_instance(&key, None);
            self.target_connectors.push((info.target_key.clone(), key));
        }
    }

    fn build_edge_descriptors(&mut self) -> Vec<EdgeDescriptor> {
        let mut descriptors: Vec<EdgeDescriptor> = Vec::new();
        let edges: Vec<EdgeRecord> = self.graph.edges.clone();
        for edge in &edges {
            if let Some(descriptor) = self.page_edge_descriptor(edge) {
                descriptors.push(descriptor);
            }
        }
        let page = self.spec.page_number;
        let target_connectors = self.target_connectors.clone();
        for (target_key, connector_key) in &target_connectors {
            if !self.has_instances(target_key) {
                continue;
            }
            let last = connector_key
                .rsplit(':')
                .next()
                .unwrap_or(connector_key.as_str());
            descriptors.push(EdgeDescriptor {
                id: format!("pageref-{page}-{last}-attach"),
                source_key: connector_key.clone(),
                target_key: target_key.clone(),
                style: "association".to_string(),
                line: "solid".to_string(),
                ends: Ends::target("open-circle"),
                labels: Vec::new(),
            });
        }
        descriptors
    }

    fn page_edge_descriptor(&mut self, edge: &EdgeRecord) -> Option<EdgeDescriptor> {
        let source_on_page = self.page_def_set.contains(&edge.source_key);
        let target_on_page = self.page_def_set.contains(&edge.target_key);
        if !source_on_page && !target_on_page {
            return None;
        }
        if source_on_page {
            if target_on_page || support_key(&edge.target_key) {
                return Some(self.descriptor_for(edge, &edge.target_key));
            }
            if let Some(&assigned) = self.assignment.get(&edge.target_key) {
                if assigned != self.spec.page_number {
                    if let Some(origin_key) = self.origin_connectors.get(&edge.target_key).cloned()
                    {
                        return Some(self.descriptor_for(edge, &origin_key));
                    }
                }
            }
            None
        } else if support_key(&edge.source_key) {
            Some(self.descriptor_for(edge, &edge.target_key))
        } else {
            None
        }
    }

    fn descriptor_for(&mut self, edge: &EdgeRecord, target_key: &str) -> EdgeDescriptor {
        self.ensure_endpoint_instance(&edge.source_key);
        self.ensure_endpoint_instance(target_key);
        EdgeDescriptor {
            id: edge.key.clone(),
            source_key: edge.source_key.clone(),
            target_key: target_key.to_string(),
            style: edge.style.clone(),
            line: edge.line.clone(),
            ends: edge.ends.clone(),
            labels: edge.labels.clone(),
        }
    }

    fn ensure_endpoint_instance(&mut self, key: &str) {
        if self.has_instances(key) {
            return;
        }
        if self.records.contains_key(key) || self.graph.nodes_by_key.contains_key(key) {
            self.add_instance(key, None);
        }
    }

    fn has_instances(&self, key: &str) -> bool {
        self.instances
            .get(key)
            .is_some_and(|instances| !instances.is_empty())
    }

    fn add_instance(&mut self, key: &str, href: Option<String>) {
        if !self.instances.contains_key(key) {
            self.key_order.push(key.to_string());
        }
        self.instances
            .entry(key.to_string())
            .or_default()
            .push(Instance {
                href,
                node_id: None,
            });
    }

    fn build_children(&mut self) -> Vec<Value> {
        let mut children = Vec::new();
        let keys = self.key_order.clone();
        for key in keys {
            let record = match self.records.get(&key) {
                Some(record) => record.clone(),
                None => match self.graph.nodes_by_key.get(&key) {
                    Some(&position) => self.graph.nodes[position].clone(),
                    None => continue,
                },
            };
            let count = self.instances.get(&key).map(Vec::len).unwrap_or(0);
            for index in 0..count {
                let base_id = dim::sanitize_id(&record.id);
                let node_id = if index == 0 {
                    base_id
                } else {
                    format!("{base_id}-occ{}", index + 1)
                };
                let href = match self.instances.get_mut(&key) {
                    Some(instances) if index < instances.len() => {
                        instances[index].node_id = Some(node_id.clone());
                        instances[index].href.clone()
                    }
                    _ => None,
                };
                children.push(dim::node(&NodeSpec {
                    id: &node_id,
                    content: &record.content,
                    shape: record.shape.as_deref(),
                    stroke: record.stroke.as_deref(),
                    bars: record.bars.as_deref(),
                    frame: record.frame.as_deref(),
                    divider: record.divider,
                    link: href.as_deref(),
                }));
            }
        }
        children
    }

    fn dim_edge(&mut self, descriptor: &EdgeDescriptor) -> Option<Value> {
        let source_id = self.endpoint_node_id(&descriptor.source_key, "source")?;
        let target_id = self.endpoint_node_id(&descriptor.target_key, "target")?;
        Some(dim::edge(&EdgeSpec {
            id: &descriptor.id,
            sources: &[source_id],
            targets: &[target_id],
            style: &descriptor.style,
            line: &descriptor.line,
            ends: &descriptor.ends,
            labels: &descriptor.labels,
            link: None,
        }))
    }

    fn endpoint_node_id(&mut self, key: &str, side: &str) -> Option<String> {
        let length = self.instances.get(key)?.len();
        if length == 0 {
            return None;
        }
        let index = if length == 1 {
            0
        } else {
            let cursor_key = format!("{key}:{side}");
            let cursor = self.cursors.entry(cursor_key).or_insert(0);
            let value = *cursor % length;
            *cursor += 1;
            value
        };
        self.instances.get(key)?.get(index)?.node_id.clone()
    }

    // ---- records ----

    fn schema_record(&self, schema_name: &str) -> NodeRecord {
        let display = self
            .find_schema(schema_name)
            .and_then(model::id_text)
            .unwrap_or_else(|| schema_name.to_string());
        NodeRecord {
            key: format!("schema:{}", schema_name.to_lowercase()),
            id: format!("schema-{display}"),
            content: vec![dim::label(&display, "title")],
            shape: Some("rect".to_string()),
            stroke: None,
            bars: None,
            frame: None,
            divider: true,
            definition_id: None,
            simple_type: None,
            renames: Vec::new(),
        }
    }

    fn anchor_record(&self, occurrence: &Occurrence) -> NodeRecord {
        let anchor = occurrence.anchor.clone().unwrap_or_default();
        let target_page = ANCHOR_PAGE_RE
            .captures(&anchor)
            .and_then(|captures| captures.get(1))
            .and_then(|capture| capture.as_str().parse::<usize>().ok());
        let text = self.anchor_connector_text(occurrence, &anchor, target_page);
        NodeRecord {
            key: format!("anchor:{}", anchor.to_lowercase()),
            id: format!("pageref-{anchor}"),
            content: vec![dim::label(&text, "title")],
            shape: Some("rounded".to_string()),
            stroke: None,
            bars: None,
            frame: None,
            divider: false,
            definition_id: None,
            simple_type: None,
            renames: Vec::new(),
        }
    }

    fn anchor_connector_text(
        &self,
        occurrence: &Occurrence,
        anchor: &str,
        target_page: Option<usize>,
    ) -> String {
        let Some(target_page) = target_page else {
            return occurrence.target.clone();
        };
        if target_page > self.spec.page_number {
            let reference = self
                .reciprocal_ordinal(anchor)
                .unwrap_or_else(|| occurrence.ordinal_token.clone());
            format!("{target_page}, {reference}")
        } else {
            format!(
                "{}, {} ({target_page})",
                self.spec.page_number, occurrence.ordinal_token
            )
        }
    }

    fn reciprocal_ordinal(&self, anchor: &str) -> Option<String> {
        let target_diagram = self
            .plan_diagrams
            .iter()
            .find(|(diagram_anchor, _)| case_eq(diagram_anchor, anchor))?;
        target_diagram
            .1
            .iter()
            .find(|entry| {
                entry.kind == OccKind::Diagram
                    && entry
                        .anchor
                        .as_deref()
                        .is_some_and(|entry_anchor| case_eq(entry_anchor, &self.spec.anchor))
            })
            .map(|entry| entry.ordinal_token.clone())
    }

    fn display_name(&self, key: &str) -> String {
        if let Some(&position) = self.graph.nodes_by_key.get(key) {
            if let Some(name) = &self.graph.nodes[position].definition_id {
                return name.clone();
            }
        }
        key.rsplit(':').next().unwrap_or(key).to_string()
    }

    // ---- external references ----

    fn external_key_for(&mut self, occurrence: &Occurrence) -> String {
        let schema_name = occurrence.schema.clone().unwrap_or_default();
        let definition_name = occurrence.definition.clone().unwrap_or_default();
        let mut alias_name: Option<String> = None;
        let mut lookup_definition = definition_name.clone();
        for interface in model::interfaces(self.schema) {
            let Some(target) = model::interface_schema_id(interface) else {
                continue;
            };
            if !case_eq(&target, &schema_name) {
                continue;
            }
            let items = model::interface_items(interface);
            let item = items
                .iter()
                .find(|entry| case_eq(&entry.original, &definition_name))
                .or_else(|| {
                    items
                        .iter()
                        .find(|entry| case_eq(&entry.alias, &definition_name))
                });
            let Some(item) = item else {
                continue;
            };
            lookup_definition = item.original.clone();
            if !case_eq(&item.alias, &item.original) && !case_eq(&item.alias, &lookup_definition) {
                alias_name = Some(item.alias.clone());
            }
            break;
        }
        let key = EntityGraph::xref_key(&schema_name, &lookup_definition);
        if self.graph.nodes_by_key.contains_key(&key) {
            return key;
        }
        let target_schema = self.find_schema(&schema_name);
        let display_schema = target_schema
            .and_then(model::id_text)
            .unwrap_or_else(|| schema_name.clone());
        let display_definition = self
            .find_definition(target_schema, &lookup_definition)
            .and_then(model::id_text)
            .unwrap_or_else(|| lookup_definition.clone());
        let kind = self.graph.interface_kind(&schema_name, &lookup_definition);
        self.graph.ensure_xref_node(
            &schema_name,
            &lookup_definition,
            alias_name.as_deref(),
            kind.as_deref(),
            Some(&display_schema),
            Some(&display_definition),
        )
    }

    fn find_schema(&self, name: &str) -> Option<&'a Value> {
        self.repository
            .iter()
            .copied()
            .find(|candidate| model::id_text(candidate).is_some_and(|id| case_eq(&id, name)))
    }

    fn find_definition(&self, target_schema: Option<&'a Value>, name: &str) -> Option<&'a Value> {
        let target = target_schema?;
        for key in ["entities", "types", "subtype_constraints"] {
            for candidate in model::array_field(target, key) {
                if model::id_text(candidate).is_some_and(|id| case_eq(&id, name)) {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

fn placeholder_record(key: &str, target: &str) -> NodeRecord {
    let suffix = key.splitn(2, ':').last().unwrap_or(key);
    NodeRecord {
        key: key.to_string(),
        id: format!("placeholder-{suffix}"),
        content: vec![dim::label(target, "title")],
        shape: Some("rounded".to_string()),
        stroke: None,
        bars: None,
        frame: None,
        divider: false,
        definition_id: None,
        simple_type: None,
        renames: Vec::new(),
    }
}

fn connector_record(key: &str, text: &str) -> NodeRecord {
    NodeRecord {
        key: key.to_string(),
        id: key.replace(':', "-"),
        content: vec![dim::label(text, "title")],
        shape: Some("rounded".to_string()),
        stroke: None,
        bars: None,
        frame: None,
        divider: false,
        definition_id: None,
        simple_type: None,
        renames: Vec::new(),
    }
}

fn support_key(key: &str) -> bool {
    key.starts_with("simple:") || key.starts_with("xref:")
}
