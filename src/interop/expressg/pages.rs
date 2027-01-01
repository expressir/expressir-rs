//! Composes page-level DIM 0.2 documents for a schema from a page plan
//! (explicit `__expressg` remark plan or automatic plan) — a port of
//! `Expressir::Interop::Expressg::Pages`.

use std::collections::HashMap;

use serde_json::Value;

use super::entity_graph::EntityGraph;
use super::entity_page_builder::EntityPageBuilder;
use super::model::{self, case_eq};
use super::page_plan::{self, AutoPlan, Diagram, OccKind, Occurrence, PageKind};
use super::schema_level::{self, Entry};
use super::TextOption;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlanMode {
    Default,
    Auto,
    Remarks,
}

pub(crate) struct PagesOptions {
    pub max_nodes: usize,
    pub include_schema_level: bool,
    pub plan: PlanMode,
}

impl PagesOptions {
    pub(crate) fn from_json(options_json: Option<&str>) -> Result<Self, String> {
        let mut options = PagesOptions {
            max_nodes: 20,
            include_schema_level: false,
            plan: PlanMode::Default,
        };
        let Some(map) = super::parse_options(options_json)? else {
            return Ok(options);
        };
        if let Some(value) = map.get("max_nodes") {
            if !value.is_null() {
                let number = value
                    .as_u64()
                    .ok_or("options json: max_nodes must be a positive integer")?;
                options.max_nodes = number.max(1) as usize;
            }
        }
        if let Some(value) = map.get("include_schema_level") {
            if !value.is_null() {
                options.include_schema_level = value
                    .as_bool()
                    .ok_or("options json: include_schema_level must be a boolean")?;
            }
        }
        if let Some(value) = map.get("plan") {
            if !value.is_null() {
                let plan = value
                    .as_str()
                    .ok_or("options json: plan must be a string or null")?;
                options.plan = match plan.to_lowercase().as_str() {
                    "auto" => PlanMode::Auto,
                    "remarks" => PlanMode::Remarks,
                    _ => {
                        return Err("options json: plan must be \"auto\" or \"remarks\"".to_string())
                    }
                };
            }
        }
        Ok(options)
    }
}

#[derive(Clone)]
pub(crate) struct PageSpec {
    pub kind: PageKind,
    pub page_number: usize,
    pub anchor: String,
    pub definition_keys: Vec<String>,
    pub schema_ids: Vec<String>,
    pub occurrences: Vec<Occurrence>,
    pub title: String,
    pub description: String,
}

pub(crate) struct RefInfo {
    pub target_key: String,
    pub page_number: usize,
    pub ref_: usize,
    pub origins: Vec<usize>,
}

pub(crate) struct CrossRefs {
    pub refs: Vec<RefInfo>,
    pub origins_by_page: Vec<(usize, Vec<usize>)>,
}

fn page_title(kind: PageKind, index: usize, total: usize, schema_id: &str) -> String {
    let kind_text = if kind == PageKind::Schema {
        "schema level"
    } else {
        "entity level"
    };
    format!("Complete {kind_text} diagram of {schema_id} (Page {index} of {total})")
}

fn page_description(kind: PageKind, anchor: &str, schema_id: &str) -> String {
    let kind_text = if kind == PageKind::Schema {
        "schema level"
    } else {
        "entity level"
    };
    format!("EXPRESS-G {kind_text} diagram of schema {schema_id} ({anchor})")
}

fn kind_counts(kinds: impl Iterator<Item = PageKind>) -> HashMap<PageKind, usize> {
    let mut counts: HashMap<PageKind, usize> = HashMap::new();
    for kind in kinds {
        *counts.entry(kind).or_insert(0) += 1;
    }
    counts
}

fn auto_specs(plan: &AutoPlan, schema_id: &str) -> Vec<PageSpec> {
    let counts = kind_counts(plan.pages.iter().map(|page| page.kind));
    let mut counters: HashMap<PageKind, usize> = HashMap::new();
    plan.pages
        .iter()
        .map(|page| {
            let counter = counters.entry(page.kind).or_insert(0);
            *counter += 1;
            let total = counts.get(&page.kind).copied().unwrap_or(0);
            PageSpec {
                kind: page.kind,
                page_number: page.page_number,
                anchor: page.anchor.clone(),
                definition_keys: page.definition_keys.clone(),
                schema_ids: page.schema_ids.clone(),
                occurrences: Vec::new(),
                title: page_title(page.kind, *counter, total, schema_id),
                description: page_description(page.kind, &page.anchor, schema_id),
            }
        })
        .collect()
}

fn entity_definition_keys(diagram: &Diagram, schema_id: &str, graph: &EntityGraph) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for occurrence in &diagram.occurrences {
        if occurrence.kind != OccKind::Definition {
            continue;
        }
        if !occurrence
            .schema
            .as_deref()
            .is_some_and(|schema| case_eq(schema, schema_id))
        {
            continue;
        }
        let Some(definition) = &occurrence.definition else {
            continue;
        };
        if let Some(key) = graph.definition_key(definition) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

fn schema_target_ids(diagram: &Diagram, schema_id: &str) -> Vec<String> {
    let mut ids: Vec<String> = diagram
        .occurrences
        .iter()
        .filter(|occurrence| occurrence.kind == OccKind::Schema)
        .filter_map(|occurrence| occurrence.schema.clone())
        .collect();
    if ids.is_empty() {
        ids.push(schema_id.to_string());
    }
    let mut ordered: Vec<String> = Vec::new();
    if let Some(own) = ids.iter().find(|id| case_eq(id, schema_id)) {
        ordered.push(own.clone());
    }
    for id in &ids {
        if !ordered.iter().any(|existing| case_eq(existing, id)) {
            ordered.push(id.clone());
        }
    }
    ordered
}

fn remark_specs(diagrams: &[&Diagram], schema_id: &str, graph: &EntityGraph) -> Vec<PageSpec> {
    let kinds: Vec<PageKind> = diagrams
        .iter()
        .map(|diagram| {
            if diagram.schema_level() {
                PageKind::Schema
            } else {
                PageKind::Entity
            }
        })
        .collect();
    let counts = kind_counts(kinds.iter().copied());
    let mut counters: HashMap<PageKind, usize> = HashMap::new();
    let mut specs = Vec::new();
    for (diagram, kind) in diagrams.iter().zip(kinds) {
        let counter = counters.entry(kind).or_insert(0);
        *counter += 1;
        let total = counts.get(&kind).copied().unwrap_or(0);
        let definition_keys = if kind == PageKind::Entity {
            entity_definition_keys(diagram, schema_id, graph)
        } else {
            Vec::new()
        };
        let schema_ids = if kind == PageKind::Schema {
            schema_target_ids(diagram, schema_id)
        } else {
            Vec::new()
        };
        specs.push(PageSpec {
            kind,
            page_number: diagram.index,
            anchor: diagram.anchor.clone(),
            definition_keys,
            schema_ids,
            occurrences: diagram.occurrences.clone(),
            title: page_title(kind, *counter, total, schema_id),
            description: page_description(kind, &diagram.anchor, schema_id),
        });
    }
    specs
}

fn build_page_assignment(specs: &[PageSpec]) -> HashMap<String, usize> {
    let mut assignment: HashMap<String, usize> = HashMap::new();
    for spec in specs.iter().filter(|spec| spec.kind == PageKind::Entity) {
        for key in &spec.definition_keys {
            assignment.entry(key.clone()).or_insert(spec.page_number);
        }
    }
    assignment
}

fn build_cross_page_refs(
    specs: &[PageSpec],
    graph: &EntityGraph,
    assignment: &HashMap<String, usize>,
) -> CrossRefs {
    let mut refs: Vec<RefInfo> = Vec::new();
    let mut ref_index: HashMap<String, usize> = HashMap::new();
    let mut origins_by_page: Vec<(usize, Vec<usize>)> = Vec::new();
    for spec in specs.iter().filter(|spec| spec.kind == PageKind::Entity) {
        let origin_page = spec.page_number;
        for edge in &graph.edges {
            if assignment.get(&edge.source_key).copied() != Some(origin_page) {
                continue;
            }
            let Some(&target_page) = assignment.get(&edge.target_key) else {
                continue;
            };
            if target_page == origin_page {
                continue;
            }
            let index = match ref_index.get(&edge.target_key) {
                Some(&index) => index,
                None => {
                    let next_ref = refs
                        .iter()
                        .filter(|entry| entry.page_number == target_page)
                        .count()
                        + 1;
                    refs.push(RefInfo {
                        target_key: edge.target_key.clone(),
                        page_number: target_page,
                        ref_: next_ref,
                        origins: Vec::new(),
                    });
                    let index = refs.len() - 1;
                    ref_index.insert(edge.target_key.clone(), index);
                    index
                }
            };
            if !refs[index].origins.contains(&origin_page) {
                refs[index].origins.push(origin_page);
            }
            let position = match origins_by_page
                .iter()
                .position(|(page, _)| *page == origin_page)
            {
                Some(position) => position,
                None => {
                    origins_by_page.push((origin_page, Vec::new()));
                    origins_by_page.len() - 1
                }
            };
            let indices = &mut origins_by_page[position].1;
            if !indices.contains(&index) {
                indices.push(index);
            }
        }
    }
    CrossRefs {
        refs,
        origins_by_page,
    }
}

fn export_schema_page(spec: &PageSpec, schema: &Value, repository: &[&Value]) -> Value {
    let schema_id = model::id_text(schema).unwrap_or_default();
    let mut ids = spec.schema_ids.clone();
    if ids.is_empty() {
        ids.push(schema_id.clone());
    }
    let entries: Vec<Entry> = ids
        .iter()
        .map(|id| match schema_level::find_schema(repository, id) {
            Some(found) => Entry::Loaded(found),
            None => Entry::Name(id.clone()),
        })
        .collect();
    let mut instances: Option<HashMap<String, Vec<Option<String>>>> = None;
    if !spec.occurrences.is_empty() {
        let mut map: HashMap<String, Vec<Option<String>>> = HashMap::new();
        for occurrence in &spec.occurrences {
            if occurrence.kind != OccKind::Schema {
                continue;
            }
            let schema_name = occurrence.schema.clone().unwrap_or_default();
            map.entry(schema_name.to_lowercase())
                .or_default()
                .push(Some(occurrence.href()));
        }
        instances = Some(map);
    }
    let graph_id = format!("schema-{schema_id}-page-{}", spec.page_number);
    schema_level::build(
        &entries,
        TextOption::Custom(spec.title.clone()),
        TextOption::Custom(spec.description.clone()),
        Some(&graph_id),
        instances.as_ref(),
    )
}

/// The page documents of one schema (the ruby `Pages#export`).
pub(crate) fn build(
    schema: &Value,
    repository: &[&Value],
    options: &PagesOptions,
) -> Result<Vec<Value>, String> {
    let schema_id = model::id_text(schema).unwrap_or_default();
    let mut graph = EntityGraph::new(schema, repository);
    let known: Vec<String> = repository
        .iter()
        .map(|entry| model::id_text(entry).unwrap_or_default())
        .collect();
    let known_schemas: Option<&[String]> = if known.is_empty() { None } else { Some(&known) };
    let use_auto = match options.plan {
        PlanMode::Auto => true,
        PlanMode::Remarks => false,
        PlanMode::Default => !model::array_field(schema, "remark_items")
            .iter()
            .any(|item| model::str_field(item, "id") == Some("__expressg")),
    };
    let (specs, plan_diagrams): (Vec<PageSpec>, Vec<(String, Vec<Occurrence>)>) = if use_auto {
        let plan = page_plan::auto(
            schema,
            repository,
            options.max_nodes,
            options.include_schema_level,
        );
        let diagrams = plan
            .pages
            .iter()
            .map(|page| (page.anchor.clone(), Vec::new()))
            .collect();
        (auto_specs(&plan, &schema_id), diagrams)
    } else {
        let plan = page_plan::from_schema(schema, known_schemas);
        let schema_diagrams: Vec<&Diagram> = plan
            .diagrams
            .iter()
            .filter(|diagram| case_eq(&diagram.schema_id, &schema_id))
            .collect();
        let specs = remark_specs(&schema_diagrams, &schema_id, &graph);
        let diagrams = plan
            .diagrams
            .iter()
            .map(|diagram| (diagram.anchor.clone(), diagram.occurrences.clone()))
            .collect();
        (specs, diagrams)
    };
    let assignment = build_page_assignment(&specs);
    let cross = build_cross_page_refs(&specs, &graph, &assignment);
    let mut documents = Vec::new();
    for spec in &specs {
        let document = if spec.kind == PageKind::Schema {
            export_schema_page(spec, schema, repository)
        } else {
            let builder = EntityPageBuilder::new(
                schema,
                repository,
                &mut graph,
                spec,
                &plan_diagrams,
                &assignment,
                &cross,
            );
            builder.export()
        };
        documents.push(document);
    }
    Ok(documents)
}
