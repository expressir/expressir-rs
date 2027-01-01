//! The EXPRESS-G logical graph of one schema — a port of
//! `Expressir::Interop::Expressg::EntityGraph`: definition symbols
//! (entities, types, subtype constraints), the simple data type and
//! inter-schema reference symbols they need, and the Annex D
//! relationship lines. No positions, no DIM bytes.

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::Value;

use super::dim::{self, Ends, Label, Placement};
use super::model::{self, case_eq};

#[derive(Clone, Debug)]
pub(crate) struct NodeRecord {
    pub key: String,
    pub id: String,
    pub content: Vec<Value>,
    pub shape: Option<String>,
    pub stroke: Option<String>,
    pub bars: Option<String>,
    pub frame: Option<String>,
    pub divider: bool,
    /// The definition id (`metadata[:definition_id]`): entity, type and
    /// subtype constraint records carry it; support symbols do not.
    pub definition_id: Option<String>,
    pub simple_type: Option<String>,
    pub renames: Vec<String>,
}

impl NodeRecord {
    fn new(key: String, id: String, content: Vec<Value>, shape: &str) -> Self {
        NodeRecord {
            key,
            id,
            content,
            shape: Some(shape.to_string()),
            stroke: None,
            bars: None,
            frame: None,
            divider: false,
            definition_id: None,
            simple_type: None,
            renames: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EdgeRecord {
    pub key: String,
    pub source_key: String,
    pub target_key: String,
    pub style: String,
    pub line: String,
    pub ends: Ends,
    pub labels: Vec<Label>,
}

#[derive(Clone, Copy)]
struct DirectInverse<'a> {
    inverse: &'a Value,
    owner: &'a Value,
}

pub(crate) struct EntityGraph<'a> {
    schema: &'a Value,
    repository: &'a [&'a Value],
    pub(crate) nodes: Vec<NodeRecord>,
    pub(crate) edges: Vec<EdgeRecord>,
    pub(crate) nodes_by_key: HashMap<String, usize>,
    edges_by_key: HashSet<String>,
    pub(crate) definition_keys: Vec<String>,
    local_keys: HashMap<String, String>,
    direct_inverses: HashMap<(String, String), Vec<DirectInverse<'a>>>,
    branch_groups: HashMap<String, Vec<model::BranchGroup>>,
    entity_rule_ids: Vec<String>,
    direct_inverse_ids: HashSet<usize>,
}

impl<'a> EntityGraph<'a> {
    pub(crate) fn new(schema: &'a Value, repository: &'a [&'a Value]) -> Self {
        let mut graph = EntityGraph {
            schema,
            repository,
            nodes: Vec::new(),
            edges: Vec::new(),
            nodes_by_key: HashMap::new(),
            edges_by_key: HashSet::new(),
            definition_keys: Vec::new(),
            local_keys: HashMap::new(),
            direct_inverses: HashMap::new(),
            branch_groups: HashMap::new(),
            entity_rule_ids: model::rule_constrained_entity_ids(schema),
            direct_inverse_ids: HashSet::new(),
        };
        graph.build();
        graph
    }

    /// The logical key (`entity:<id>`, `type:<id>`, `sc:<id>`) of a
    /// schema-local definition id, or nil.
    pub(crate) fn definition_key(&self, id: &str) -> Option<String> {
        self.local_keys.get(&id.to_lowercase()).cloned()
    }

    /// Canonical key of an inter-schema reference symbol.
    pub(crate) fn xref_key(schema_name: &str, definition_name: &str) -> String {
        format!(
            "xref:{}.{}",
            schema_name.to_lowercase(),
            definition_name.to_lowercase()
        )
    }

    /// The USE/REFERENCE interface kind by which the schema exposes the
    /// named definition of `target_schema_id`, or nil.
    pub(crate) fn interface_kind(
        &self,
        schema_name: &str,
        definition_name: &str,
    ) -> Option<String> {
        self.interface_kind_for(schema_name, definition_name, definition_name)
    }

    fn build(&mut self) {
        self.build_local_keys();
        self.build_definition_nodes();
        self.map_direct_inverses();
        self.compute_branch_groups();
        self.emit_subtype_edges();
        self.emit_attribute_edges();
        self.emit_type_edges();
        self.emit_subtype_constraint_edges();
    }

    fn build_local_keys(&mut self) {
        let schema = self.schema;
        for entity in model::entities(schema) {
            let id = model::id_text(entity).unwrap_or_default().to_lowercase();
            self.local_keys.insert(id.clone(), format!("entity:{id}"));
        }
        for type_node in model::types(schema) {
            let id = model::id_text(type_node).unwrap_or_default().to_lowercase();
            self.local_keys.insert(id.clone(), format!("type:{id}"));
        }
        for constraint in model::subtype_constraints(schema) {
            let id = model::id_text(constraint)
                .unwrap_or_default()
                .to_lowercase();
            self.local_keys.insert(id.clone(), format!("sc:{id}"));
        }
    }

    fn build_definition_nodes(&mut self) {
        let schema = self.schema;
        let entities: Vec<&'a Value> = model::entities(schema).iter().collect();
        for entity in entities {
            self.add_entity_node(entity);
        }
        let types: Vec<&'a Value> = model::types(schema).iter().collect();
        for type_node in types {
            self.add_type_node(type_node);
        }
        let constraints: Vec<&'a Value> = model::subtype_constraints(schema).iter().collect();
        for constraint in constraints {
            self.add_subtype_constraint_node(constraint);
        }
    }

    fn add_entity_node(&mut self, entity: &'a Value) {
        let id = model::id_text(entity).unwrap_or_default();
        let key = format!("entity:{}", id.to_lowercase());
        let mut name = id.clone();
        if self.entity_rule_ids.contains(&name.to_lowercase()) {
            name = format!("*{name}");
        }
        let mut content = Vec::new();
        if model::truthy_field(entity, "abstract_entity") {
            content.push(dim::label("(AE)", "title"));
        }
        if model::truthy_field(entity, "abstract")
            && !model::truthy_field(entity, "abstract_entity")
        {
            content.push(dim::label("(ABS)", "title"));
        }
        content.push(dim::label(&name, "title"));
        let mut record = NodeRecord::new(key.clone(), format!("entity-{id}"), content, "rect");
        record.definition_id = Some(id);
        self.register_definition(key, record);
    }

    fn add_type_node(&mut self, type_node: &'a Value) {
        let id = model::id_text(type_node).unwrap_or_default();
        let key = format!("type:{}", id.to_lowercase());
        let underlying = model::present_field(type_node, "underlying_type");
        let class = underlying.map(model::class_of).unwrap_or("");
        let mut record = NodeRecord::new(key.clone(), format!("type-{id}"), Vec::new(), "rect");
        record.stroke = Some("dashed".to_string());
        match class {
            "Expressir::Model::DataTypes::Select" => {
                record.bars = Some("left".to_string());
                let star = underlying
                    .is_some_and(|node| model::truthy_field(node, "generic_entity"))
                    || type_where_constrained(type_node);
                record.content = vec![dim::label(
                    &constructed_title(type_node, underlying, star),
                    "title",
                )];
            }
            "Expressir::Model::DataTypes::Enumeration" => {
                record.bars = Some("right".to_string());
                let star = type_where_constrained(type_node);
                record.content = vec![dim::label(
                    &constructed_title(type_node, underlying, star),
                    "title",
                )];
            }
            _ => {
                let star = type_where_constrained(type_node);
                let mut name = id.clone();
                if star {
                    name = format!("*{name}");
                }
                record.content = vec![dim::label(&name, "title")];
            }
        }
        record.definition_id = Some(id);
        self.register_definition(key, record);
    }

    fn add_subtype_constraint_node(&mut self, constraint: &'a Value) {
        let id = model::id_text(constraint).unwrap_or_default();
        let key = format!("sc:{}", id.to_lowercase());
        let mut content = Vec::new();
        if model::truthy_field(constraint, "abstract") {
            content.push(dim::label("(ABS)", "title"));
        }
        let mut name = id.clone();
        if model::present_field(constraint, "supertype_expression").is_some() {
            name = format!("*{name}");
        }
        content.push(dim::label(&name, "title"));
        let mut record = NodeRecord::new(key.clone(), format!("sc-{id}"), content, "ellipse");
        record.definition_id = Some(id);
        self.register_definition(key, record);
    }

    fn map_direct_inverses(&mut self) {
        let schema = self.schema;
        let entities: Vec<&'a Value> = model::entities(schema).iter().collect();
        let mut found: Vec<(String, String, &'a Value, &'a Value)> = Vec::new();
        for entity in entities {
            for inverse in model::inverse_attributes_of(entity) {
                if let Some((owner, attribute)) = self.direct_inverse_target(entity, inverse) {
                    let owner_id = model::id_text(owner).unwrap_or_default().to_lowercase();
                    let attribute_id = model::id_text(attribute).unwrap_or_default().to_lowercase();
                    found.push((owner_id, attribute_id, inverse, entity));
                }
            }
        }
        for (owner_id, attribute_id, inverse, owner) in found {
            self.direct_inverse_ids
                .insert(inverse as *const Value as usize);
            self.direct_inverses
                .entry((owner_id, attribute_id))
                .or_default()
                .push(DirectInverse { inverse, owner });
        }
    }

    fn direct_inverse_target(
        &self,
        entity: &'a Value,
        inverse: &'a Value,
    ) -> Option<(&'a Value, &'a Value)> {
        let expression = model::present_field(inverse, "expression")?;
        let explicit_name = model::reference_id(expression)?;
        let base = model::present_field(inverse, "type").and_then(model::unwrap_aggregate)?;
        let base_entity_name = model::reference_id(base)?;
        let base_entity = self.find_local_entity(&base_entity_name)?;
        let mut candidates: Vec<&'a Value> = vec![base_entity];
        candidates.extend(self.supertype_closure(base_entity));
        let entity_id = model::id_text(entity).unwrap_or_default();
        for candidate in candidates {
            for attribute in model::explicit_attributes(candidate) {
                let attr_id = model::id_text(attribute).unwrap_or_default();
                if !case_eq(&attr_id, &explicit_name) {
                    continue;
                }
                let Some(explicit_base) =
                    model::present_field(attribute, "type").and_then(model::unwrap_aggregate)
                else {
                    continue;
                };
                let Some(explicit_base_name) = model::reference_id(explicit_base) else {
                    continue;
                };
                if case_eq(&explicit_base_name, &entity_id) {
                    return Some((candidate, attribute));
                }
            }
        }
        None
    }

    fn compute_branch_groups(&mut self) {
        let schema = self.schema;
        let entities: Vec<&'a Value> = model::entities(schema).iter().collect();
        let mut all = HashMap::new();
        for entity in entities {
            let groups = model::branch_groups(schema, entity);
            let id = model::id_text(entity).unwrap_or_default().to_lowercase();
            all.insert(id, groups);
        }
        self.branch_groups = all;
    }

    fn emit_subtype_edges(&mut self) {
        let schema = self.schema;
        let entities: Vec<&'a Value> = model::entities(schema).iter().collect();
        let mut emitted_groups: HashSet<String> = HashSet::new();
        for entity in entities {
            let entity_id = model::id_text(entity).unwrap_or_default();
            for (index, reference) in model::array_field(entity, "subtype_of").iter().enumerate() {
                let Some(supertype_key) = self.resolve_reference(Some(reference), true) else {
                    continue;
                };
                let supertype_id = self
                    .nodes_by_key
                    .get(&supertype_key)
                    .and_then(|&position| self.nodes[position].definition_id.clone())
                    .or_else(|| model::reference_id(reference));
                let labels = match &supertype_id {
                    Some(supertype_id) => {
                        self.branch_marker_labels(supertype_id, entity, &mut emitted_groups)
                    }
                    None => Vec::new(),
                };
                self.add_edge(
                    format!("subtype-{entity_id}-{index}"),
                    supertype_key,
                    format!("entity:{}", entity_id.to_lowercase()),
                    "generalization",
                    "thick",
                    Ends::target("open-circle"),
                    labels,
                );
            }
        }
    }

    /// Labels the subtype edge with the marker (`1`/`&`) of every
    /// branch group it closes, once per group (on the group's first
    /// emitted subtype edge).
    fn branch_marker_labels(
        &self,
        supertype_id: &str,
        subtype_entity: &Value,
        emitted: &mut HashSet<String>,
    ) -> Vec<Label> {
        let supertype_key = supertype_id.to_lowercase();
        let subtype_id = model::id_text(subtype_entity)
            .unwrap_or_default()
            .to_lowercase();
        let mut labels = Vec::new();
        let Some(groups) = self.branch_groups.get(&supertype_key) else {
            return labels;
        };
        for (index, group) in groups.iter().enumerate() {
            if !group.members.contains(&subtype_id) {
                continue;
            }
            let key = format!("{supertype_key}:{index}");
            if !emitted.insert(key) {
                continue;
            }
            labels.push(Label::at(
                group.marker,
                Placement::Text("source".to_string()),
                "above",
            ));
        }
        labels
    }

    fn emit_attribute_edges(&mut self) {
        let schema = self.schema;
        let entities: Vec<&'a Value> = model::entities(schema).iter().collect();
        for entity in entities {
            let entity_id = model::id_text(entity).unwrap_or_default();
            let entity_key = format!("entity:{}", entity_id.to_lowercase());
            let attribute_names = self.constrained_attribute_names(entity);
            for attribute in model::entity_attributes(entity) {
                let attribute_id = model::id_text(attribute).unwrap_or_default();
                let kind = model::attribute_kind(attribute);
                if kind == "INVERSE" {
                    if self
                        .direct_inverse_ids
                        .contains(&(attribute as *const Value as usize))
                    {
                        continue;
                    }
                    self.emit_indirect_inverse(entity, attribute);
                    continue;
                }
                let Some(target_key) =
                    self.resolve_reference(model::present_field(attribute, "type"), false)
                else {
                    continue;
                };
                let suffix =
                    model::present_field(attribute, "type").and_then(model::aggregate_suffix);
                let constrained = attribute_names
                    .iter()
                    .any(|name| case_eq(name, &attribute_id));
                let line = if model::truthy_field(attribute, "optional") {
                    "dashed"
                } else {
                    "solid"
                };
                let mut labels = Vec::new();
                if kind == "DERIVED" {
                    labels.push(Label::at(
                        model::role_label(attribute, Some("(DER)"), constrained, suffix.as_deref()),
                        Placement::Text("source".to_string()),
                        "above",
                    ));
                    self.add_edge(
                        format!("derived-{entity_id}-{attribute_id}"),
                        entity_key.clone(),
                        target_key,
                        "association",
                        line,
                        Ends::target("open-circle"),
                        labels,
                    );
                } else {
                    labels.push(Label::at(
                        model::role_label(attribute, None, constrained, suffix.as_deref()),
                        Placement::Text("source".to_string()),
                        "above",
                    ));
                    let direct_key = (entity_id.to_lowercase(), attribute_id.to_lowercase());
                    if let Some(directs) = self.direct_inverses.get(&direct_key) {
                        let entries: Vec<DirectInverse<'a>> = directs.clone();
                        for direct in entries {
                            let inverse = direct.inverse;
                            let inverse_id = model::id_text(inverse).unwrap_or_default();
                            let owner_names = self.constrained_attribute_names(direct.owner);
                            let inverse_constrained =
                                owner_names.iter().any(|name| case_eq(name, &inverse_id));
                            let inverse_suffix = model::present_field(inverse, "type")
                                .and_then(model::aggregate_suffix);
                            labels.push(Label::at(
                                model::role_label(
                                    inverse,
                                    Some("(INV)"),
                                    inverse_constrained,
                                    inverse_suffix.as_deref(),
                                ),
                                Placement::Text("source".to_string()),
                                "below",
                            ));
                        }
                    }
                    self.add_edge(
                        format!("attr-{entity_id}-{attribute_id}"),
                        entity_key.clone(),
                        target_key,
                        "association",
                        line,
                        Ends::target("open-circle"),
                        labels,
                    );
                }
            }
        }
    }

    fn constrained_attribute_names(&self, entity: &Value) -> Vec<String> {
        let attributes = model::entity_attributes(entity);
        let unique_ids = model::unique_constrained_attribute_ids(entity);
        let where_ids = model::where_constrained_attribute_ids(entity, &attributes);
        let mut combined = unique_ids;
        for id in where_ids {
            if !combined.contains(&id) {
                combined.push(id);
            }
        }
        combined
    }

    fn emit_indirect_inverse(&mut self, entity: &'a Value, inverse: &'a Value) {
        let base = model::present_field(inverse, "type").and_then(model::unwrap_aggregate);
        let Some(target_key) = self.resolve_reference(base, false) else {
            return;
        };
        let entity_id = model::id_text(entity).unwrap_or_default();
        let inverse_id = model::id_text(inverse).unwrap_or_default();
        let constrained = self
            .constrained_attribute_names(entity)
            .iter()
            .any(|name| case_eq(name, &inverse_id));
        let suffix = model::present_field(inverse, "type").and_then(model::aggregate_suffix);
        let mut labels = vec![Label::at(
            model::role_label(inverse, Some("(INV)"), constrained, suffix.as_deref()),
            Placement::Text("target".to_string()),
            "above",
        )];
        if let Some((original_entity, original_attribute)) =
            self.original_explicit_attribute(inverse)
        {
            labels.push(Label::at(
                format!("({original_entity}.{original_attribute})"),
                Placement::Text("target".to_string()),
                "below",
            ));
        }
        self.add_edge(
            format!("inverse-{entity_id}-{inverse_id}"),
            target_key,
            format!("entity:{}", entity_id.to_lowercase()),
            "reference",
            "solid",
            Ends::target("open-circle"),
            labels,
        );
    }

    fn original_explicit_attribute(&self, inverse: &Value) -> Option<(String, String)> {
        let name = model::present_field(inverse, "expression").and_then(model::reference_id)?;
        let schema = self.schema;
        for candidate in model::entities(schema) {
            for attribute in model::explicit_attributes(candidate) {
                let attribute_id = model::id_text(attribute).unwrap_or_default();
                if case_eq(&attribute_id, &name) {
                    return Some((model::id_text(candidate).unwrap_or_default(), attribute_id));
                }
            }
        }
        None
    }

    fn emit_type_edges(&mut self) {
        let schema = self.schema;
        let types: Vec<&'a Value> = model::types(schema).iter().collect();
        for type_node in types {
            let id = model::id_text(type_node).unwrap_or_default();
            let type_key = format!("type:{}", id.to_lowercase());
            let underlying = model::present_field(type_node, "underlying_type");
            self.emit_constructed_extension(type_node, underlying);
            match underlying.map(model::class_of) {
                Some("Expressir::Model::DataTypes::Select") => {
                    if let Some(select) = underlying {
                        self.emit_select_edges(type_node, select);
                    }
                }
                Some("Expressir::Model::DataTypes::Enumeration") => {}
                _ => self.emit_defined_type_edge(type_node, underlying, &type_key),
            }
        }
    }

    fn emit_constructed_extension(&mut self, type_node: &'a Value, underlying: Option<&'a Value>) {
        let Some(underlying) = underlying else {
            return;
        };
        if !matches!(
            model::class_of(underlying),
            "Expressir::Model::DataTypes::Select" | "Expressir::Model::DataTypes::Enumeration"
        ) {
            return;
        }
        let Some(based_on) = model::present_field(underlying, "based_on") else {
            return;
        };
        let Some(base_key) = self.resolve_reference(Some(based_on), false) else {
            return;
        };
        let id = model::id_text(type_node).unwrap_or_default();
        self.add_edge(
            format!("extend-{id}"),
            base_key,
            format!("type:{}", id.to_lowercase()),
            "generalization",
            "thick",
            Ends::target("open-circle"),
            Vec::new(),
        );
    }

    fn emit_select_edges(&mut self, type_node: &'a Value, select: &'a Value) {
        let type_id = model::id_text(type_node).unwrap_or_default();
        let type_key = format!("type:{}", type_id.to_lowercase());
        for (index, item) in model::array_field(select, "items").iter().enumerate() {
            let Some(target_key) = self.resolve_reference(Some(item), false) else {
                continue;
            };
            let item_name = model::reference_id(item).unwrap_or_else(|| index.to_string());
            self.add_edge(
                format!("select-{type_id}-{item_name}"),
                type_key.clone(),
                target_key,
                "association",
                "solid",
                Ends::target("open-circle"),
                Vec::new(),
            );
        }
    }

    fn emit_defined_type_edge(
        &mut self,
        type_node: &'a Value,
        underlying: Option<&'a Value>,
        type_key: &str,
    ) {
        let Some(underlying) = underlying else {
            return;
        };
        let suffix = model::aggregate_suffix(underlying);
        let base = model::unwrap_aggregate(underlying);
        let Some(target_key) = self.resolve_reference(base, false) else {
            return;
        };
        let mut labels = Vec::new();
        if let Some(suffix) = suffix {
            labels.push(Label::at(
                suffix,
                Placement::Text("source".to_string()),
                "above",
            ));
        }
        let id = model::id_text(type_node).unwrap_or_default();
        self.add_edge(
            format!("type-{id}-repr"),
            type_key.to_string(),
            target_key,
            "association",
            "solid",
            Ends::target("open-circle"),
            labels,
        );
    }

    fn emit_subtype_constraint_edges(&mut self) {
        let schema = self.schema;
        let constraints: Vec<&'a Value> = model::subtype_constraints(schema).iter().collect();
        for constraint in constraints {
            let id = model::id_text(constraint).unwrap_or_default();
            let sc_key = format!("sc:{}", id.to_lowercase());
            if let Some(supertype_key) =
                self.resolve_reference(model::present_field(constraint, "applies_to"), true)
            {
                self.add_edge(
                    format!("sc-{id}-super"),
                    sc_key.clone(),
                    supertype_key,
                    "dependency",
                    "dashed",
                    Ends::target("open-arrow"),
                    Vec::new(),
                );
            }
            for reference in model::array_field(constraint, "total_over") {
                let Some(target_key) = self.resolve_reference(Some(reference), true) else {
                    continue;
                };
                let target_name = model::reference_id(reference).unwrap_or_default();
                self.add_edge(
                    format!("sc-{id}-total-{target_name}"),
                    sc_key.clone(),
                    target_key,
                    "dependency",
                    "solid",
                    Ends::target("open-arrow"),
                    Vec::new(),
                );
            }
        }
    }

    // ---- resolution ----

    fn resolve_reference(
        &mut self,
        reference: Option<&'a Value>,
        entity_only: bool,
    ) -> Option<String> {
        let node = reference?;
        if node.is_null() {
            return None;
        }
        if !reference_like(node) {
            return self.resolve_type(Some(node), entity_only);
        }
        let name = model::reference_id(node)?;
        if name.is_empty() {
            return None;
        }
        if let Some(local) = self.local_definition_key(&name, entity_only) {
            return Some(local);
        }
        if let Some(base) = model::base_path_parts(node) {
            if base.len() >= 2 {
                let schema_name = base[base.len() - 2].clone();
                let definition_name = base[base.len() - 1].clone();
                return Some(self.external_key_for(&schema_name, &definition_name, &name));
            }
        }
        self.resolve_through_interfaces(&name)
    }

    fn resolve_type(&mut self, type_node: Option<&'a Value>, entity_only: bool) -> Option<String> {
        let node = type_node?;
        if node.is_null() {
            return None;
        }
        if reference_like(node) {
            return self.resolve_reference(Some(node), entity_only);
        }
        if let Some(name) = model::simple_type_name(node) {
            return Some(self.ensure_simple_node(name));
        }
        if model::aggregate_kind(node).is_some() {
            return self.resolve_type(model::present_field(node, "base_type"), entity_only);
        }
        if let Some(id) = model::id_text(node) {
            if let Some(local) = self.local_definition_key(&id, entity_only) {
                return Some(local);
            }
        }
        None
    }

    fn ensure_simple_node(&mut self, name: &'static str) -> String {
        let key = format!("simple:{}", name.to_lowercase());
        if self.nodes_by_key.contains_key(&key) {
            return key;
        }
        let mut record = NodeRecord::new(
            key.clone(),
            format!("simple-{name}"),
            vec![dim::label(name, "title")],
            "rect",
        );
        record.bars = Some("right".to_string());
        record.simple_type = Some(name.to_string());
        self.register_node(record);
        key
    }

    fn local_definition_key(&self, name: &str, entity_only: bool) -> Option<String> {
        let key = self.local_keys.get(&name.to_lowercase())?;
        if entity_only && !key.starts_with("entity:") {
            return None;
        }
        Some(key.clone())
    }

    fn external_key_for(
        &mut self,
        schema_name: &str,
        definition_name: &str,
        referenced_name: &str,
    ) -> String {
        let kind = self.interface_kind_for(schema_name, definition_name, referenced_name);
        let alias_name = if !case_eq(referenced_name, definition_name) {
            Some(referenced_name.to_string())
        } else {
            None
        };
        self.ensure_xref_node(
            schema_name,
            definition_name,
            alias_name.as_deref(),
            kind.as_deref(),
            None,
            None,
        )
    }

    /// Adds an inter-schema reference symbol (the page builder calls
    /// this directly for a definition the schema's relationships do not
    /// reference but the page's svgmap lists).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ensure_xref_node(
        &mut self,
        schema_name: &str,
        definition_name: &str,
        alias_name: Option<&str>,
        kind: Option<&str>,
        display_schema: Option<&str>,
        display_definition: Option<&str>,
    ) -> String {
        let key = Self::xref_key(schema_name, definition_name);
        if let Some(&position) = self.nodes_by_key.get(&key) {
            let record = &mut self.nodes[position];
            if let Some(alias) = alias_name {
                if !case_eq(alias, definition_name) {
                    add_rename_label(record, alias);
                }
            }
            if let Some(kind) = kind {
                if record.frame.is_none() {
                    record.frame = frame_for(Some(kind)).map(str::to_string);
                }
            }
            return key;
        }

        let target_schema = self.find_schema(schema_name);
        let display_schema = display_schema.map(str::to_string).unwrap_or_else(|| {
            match target_schema.and_then(model::id_text) {
                Some(id) => id,
                None => schema_name.to_string(),
            }
        });
        let display_definition = display_definition.map(str::to_string).unwrap_or_else(|| {
            self.find_definition_in(target_schema, definition_name)
                .and_then(model::id_text)
                .unwrap_or_else(|| definition_name.to_string())
        });
        let mut content = vec![dim::label(
            &format!("{display_schema}.{display_definition}"),
            "title",
        )];
        if let Some(alias) = alias_name {
            if !case_eq(alias, &display_definition) {
                content.push(dim::label(alias, "member"));
            }
        }
        let frame = frame_for(kind).map(str::to_string);
        let mut record = NodeRecord::new(
            key.clone(),
            format!("xref-{display_schema}.{display_definition}"),
            content,
            "rounded",
        );
        record.frame = frame;
        self.register_node(record);
        key
    }

    fn resolve_through_interfaces(&mut self, name: &str) -> Option<String> {
        let schema = self.schema;
        let mut whole_schema: Option<(String, Option<String>)> = None;
        for interface in model::interfaces(schema) {
            let Some(target) = model::interface_schema_id(interface) else {
                continue;
            };
            let items = model::interface_items(interface);
            let kind = model::interface_kind(interface);
            if items.is_empty() {
                if whole_schema.is_none() {
                    whole_schema = Some((target.clone(), kind.clone()));
                }
                let found = self
                    .find_definition_in(self.find_schema(&target), name)
                    .is_some();
                if found {
                    return Some(self.ensure_xref_node(
                        &target,
                        name,
                        None,
                        kind.as_deref(),
                        None,
                        None,
                    ));
                }
                continue;
            }
            let item = items.iter().find(|candidate| {
                case_eq(&candidate.alias, name) || case_eq(&candidate.original, name)
            });
            let Some(item) = item else {
                continue;
            };
            let alias_name = if case_eq(name, &item.original) {
                None
            } else if !case_eq(&item.alias, &item.original) {
                Some(item.alias.clone())
            } else {
                None
            };
            return Some(self.ensure_xref_node(
                &target,
                &item.original,
                alias_name.as_deref(),
                kind.as_deref(),
                None,
                None,
            ));
        }
        if let Some((target, kind)) = whole_schema {
            if self.find_schema(&target).is_none() {
                return Some(self.ensure_xref_node(
                    &target,
                    name,
                    None,
                    kind.as_deref(),
                    None,
                    None,
                ));
            }
        }
        None
    }

    fn interface_kind_for(
        &self,
        schema_name: &str,
        definition_name: &str,
        referenced_name: &str,
    ) -> Option<String> {
        for interface in model::interfaces(self.schema) {
            let Some(target) = model::interface_schema_id(interface) else {
                continue;
            };
            if !case_eq(&target, schema_name) {
                continue;
            }
            let items = model::interface_items(interface);
            if items.is_empty() {
                return model::interface_kind(interface);
            }
            if items.iter().any(|item| {
                case_eq(&item.original, definition_name)
                    || case_eq(&item.alias, referenced_name)
                    || case_eq(&item.alias, definition_name)
            }) {
                return model::interface_kind(interface);
            }
        }
        None
    }

    fn find_local_entity(&self, name: &str) -> Option<&'a Value> {
        model::entities(self.schema)
            .iter()
            .find(|entity| model::id_text(entity).is_some_and(|id| case_eq(&id, name)))
    }

    fn find_schema(&self, name: &str) -> Option<&'a Value> {
        self.repository
            .iter()
            .copied()
            .find(|candidate| model::id_text(candidate).is_some_and(|id| case_eq(&id, name)))
    }

    fn find_definition_in(
        &self,
        target_schema: Option<&'a Value>,
        name: &str,
    ) -> Option<&'a Value> {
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

    fn supertype_closure(&self, entity: &'a Value) -> Vec<&'a Value> {
        let mut closure = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        if let Some(id) = model::id_text(entity) {
            visited.insert(id.to_lowercase());
        }
        let mut queue: VecDeque<String> = VecDeque::new();
        for reference in model::array_field(entity, "subtype_of") {
            let name = match reference {
                Value::String(text) => Some(text.clone()),
                other => model::id_text(other),
            };
            if let Some(name) = name {
                queue.push_back(name);
            }
        }
        while let Some(name) = queue.pop_front() {
            let key = name.to_lowercase();
            if visited.contains(&key) {
                continue;
            }
            let Some(supertype) = self.find_supertype_entity(&key) else {
                continue;
            };
            visited.insert(key);
            closure.push(supertype);
            for reference in model::array_field(supertype, "subtype_of") {
                let next = match reference {
                    Value::String(text) => Some(text.clone()),
                    other => model::id_text(other),
                };
                if let Some(next) = next {
                    queue.push_back(next);
                }
            }
        }
        closure
    }

    fn find_supertype_entity(&self, key: &str) -> Option<&'a Value> {
        for foreign in self.repository {
            for candidate in model::entities(foreign) {
                if model::id_text(candidate).is_some_and(|id| id.to_lowercase() == key) {
                    return Some(candidate);
                }
            }
        }
        None
    }

    // ---- registration ----

    fn register_definition(&mut self, key: String, record: NodeRecord) {
        self.definition_keys.push(key);
        self.register_node(record);
    }

    fn register_node(&mut self, record: NodeRecord) {
        let position = self.nodes.len();
        self.nodes_by_key.insert(record.key.clone(), position);
        self.nodes.push(record);
    }

    #[allow(clippy::too_many_arguments)]
    fn add_edge(
        &mut self,
        id: String,
        source_key: String,
        target_key: String,
        style: &str,
        line: &str,
        ends: Ends,
        labels: Vec<Label>,
    ) {
        if !self.nodes_by_key.contains_key(&source_key)
            || !self.nodes_by_key.contains_key(&target_key)
        {
            return;
        }
        let mut key = id.clone();
        if self.edges_by_key.contains(&key) {
            key = format!("{id}-{}", self.edges.len());
        }
        self.edges_by_key.insert(key.clone());
        self.edges.push(EdgeRecord {
            key,
            source_key,
            target_key,
            style: style.to_string(),
            line: line.to_string(),
            ends,
            labels,
        });
    }
}

fn type_where_constrained(type_node: &Value) -> bool {
    !model::array_field(type_node, "where_rules").is_empty()
}

fn constructed_title(type_node: &Value, underlying: Option<&Value>, star: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if underlying.is_some_and(|node| model::truthy_field(node, "extensible")) {
        parts.push("(EX)".to_string());
    }
    let mut name = model::id_text(type_node).unwrap_or_default();
    if star {
        name = format!("*{name}");
    }
    parts.push(name);
    parts.join(" ")
}

fn reference_like(node: &Value) -> bool {
    match node {
        Value::String(_) => true,
        Value::Object(_) => matches!(
            model::class_of(node),
            model::CLASS_SIMPLE_REFERENCE
                | model::CLASS_ATTRIBUTE_REFERENCE
                | model::CLASS_GROUP_REFERENCE
        ),
        _ => false,
    }
}

fn frame_for(kind: Option<&str>) -> Option<&'static str> {
    match kind {
        Some("USE") => Some("solid"),
        Some("REFERENCE") => Some("dashed"),
        _ => None,
    }
}

fn add_rename_label(record: &mut NodeRecord, alias_name: &str) {
    if record.renames.iter().any(|name| case_eq(name, alias_name)) {
        return;
    }
    if record.content.iter().any(|block| {
        block
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| case_eq(text, alias_name))
    }) {
        return;
    }
    record.renames.push(alias_name.to_string());
    record.content.push(dim::label(alias_name, "member"));
}
