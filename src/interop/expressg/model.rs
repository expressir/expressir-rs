//! Model-reading helpers shared by the EXPRESS-G emitters — a port of
//! `Expressir::Interop::Expressg::ModelSupport` over the model wire.
//! The wire carries one layout (every attribute kind in `attributes`);
//! the helpers also accept the split `derived_attributes` /
//! `inverse_attributes` layout that hydrated models may carry.

use std::collections::HashSet;

use serde_json::Value;

pub(crate) const CLASS_ATTRIBUTE: &str = "Expressir::Model::Declarations::Attribute";
pub(crate) const CLASS_DERIVED_ATTRIBUTE: &str = "Expressir::Model::Declarations::DerivedAttribute";
pub(crate) const CLASS_INVERSE_ATTRIBUTE: &str = "Expressir::Model::Declarations::InverseAttribute";
pub(crate) const CLASS_SIMPLE_REFERENCE: &str = "Expressir::Model::References::SimpleReference";
pub(crate) const CLASS_ATTRIBUTE_REFERENCE: &str =
    "Expressir::Model::References::AttributeReference";
pub(crate) const CLASS_GROUP_REFERENCE: &str = "Expressir::Model::References::GroupReference";
pub(crate) const CLASS_ONEOF_SUPERTYPE: &str =
    "Expressir::Model::SupertypeExpressions::OneofSupertypeExpression";
pub(crate) const CLASS_BINARY_SUPERTYPE: &str =
    "Expressir::Model::SupertypeExpressions::BinarySupertypeExpression";

pub(crate) fn class_of(value: &Value) -> &str {
    value.get("_class").and_then(Value::as_str).unwrap_or("")
}

pub(crate) fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// Ruby `read(value)`: a present, non-null attribute value.
pub(crate) fn present_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value.get(key) {
        None | Some(Value::Null) => None,
        Some(item) => Some(item),
    }
}

/// Ruby truthiness of an attribute value (nil and false are falsy; an
/// empty string is truthy).
pub(crate) fn truthy_field(value: &Value, key: &str) -> bool {
    match value.get(key) {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(_) => true,
    }
}

pub(crate) fn array_field<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Ruby `casecmp?`.
pub(crate) fn case_eq(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// Ruby `to_s` on a wire scalar.
pub(crate) fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        other => other.to_string(),
    }
}

/// `read(node.id)` as a string, when present.
pub(crate) fn id_text(value: &Value) -> Option<String> {
    match value.get("id") {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Number(number)) => Some(number.to_string()),
        _ => None,
    }
}

/// `reference_id`: a bare string reference, or a reference node's `id`.
pub(crate) fn reference_id(reference: &Value) -> Option<String> {
    match reference {
        Value::String(text) => Some(text.clone()),
        Value::Object(_) => id_text(reference),
        _ => None,
    }
}

pub(crate) fn entities(schema: &Value) -> &[Value] {
    array_field(schema, "entities")
}

pub(crate) fn types(schema: &Value) -> &[Value] {
    array_field(schema, "types")
}

pub(crate) fn subtype_constraints(schema: &Value) -> &[Value] {
    array_field(schema, "subtype_constraints")
}

pub(crate) fn interfaces(schema: &Value) -> &[Value] {
    array_field(schema, "interfaces")
}

pub(crate) fn rules(schema: &Value) -> &[Value] {
    array_field(schema, "rules")
}

fn derived_attributes<'a>(entity: &'a Value, raw: &'a [Value]) -> Vec<&'a Value> {
    let own = array_field(entity, "derived_attributes");
    if !own.is_empty() {
        return own.iter().collect();
    }
    raw.iter()
        .filter(|attribute| class_of(attribute) == CLASS_DERIVED_ATTRIBUTE)
        .collect()
}

fn inverse_attributes<'a>(entity: &'a Value, raw: &'a [Value]) -> Vec<&'a Value> {
    let own = array_field(entity, "inverse_attributes");
    if !own.is_empty() {
        return own.iter().collect();
    }
    raw.iter()
        .filter(|attribute| class_of(attribute) == CLASS_INVERSE_ATTRIBUTE)
        .collect()
}

pub(crate) fn explicit_attributes(entity: &Value) -> Vec<&Value> {
    array_field(entity, "attributes")
        .iter()
        .filter(|attribute| class_of(attribute) == CLASS_ATTRIBUTE)
        .collect()
}

pub(crate) fn entity_attributes(entity: &Value) -> Vec<&Value> {
    let raw = array_field(entity, "attributes");
    let mut out: Vec<&Value> = raw
        .iter()
        .filter(|attribute| class_of(attribute) == CLASS_ATTRIBUTE)
        .collect();
    out.extend(derived_attributes(entity, raw));
    out.extend(inverse_attributes(entity, raw));
    out
}

pub(crate) fn inverse_attributes_of(entity: &Value) -> Vec<&Value> {
    inverse_attributes(entity, array_field(entity, "attributes"))
}

pub(crate) fn attribute_kind(attribute: &Value) -> &str {
    if let Some(kind) = str_field(attribute, "kind") {
        return kind;
    }
    match class_of(attribute) {
        CLASS_DERIVED_ATTRIBUTE => "DERIVED",
        CLASS_INVERSE_ATTRIBUTE => "INVERSE",
        _ => "EXPLICIT",
    }
}

pub(crate) fn simple_type_name(node: &Value) -> Option<&'static str> {
    match class_of(node) {
        "Expressir::Model::DataTypes::String" => Some("STRING"),
        "Expressir::Model::DataTypes::Integer" => Some("INTEGER"),
        "Expressir::Model::DataTypes::Real" => Some("REAL"),
        "Expressir::Model::DataTypes::Boolean" => Some("BOOLEAN"),
        "Expressir::Model::DataTypes::Logical" => Some("LOGICAL"),
        "Expressir::Model::DataTypes::Binary" => Some("BINARY"),
        "Expressir::Model::DataTypes::Number" => Some("NUMBER"),
        "Expressir::Model::DataTypes::Generic" => Some("GENERIC"),
        "Expressir::Model::DataTypes::GenericEntity" => Some("GENERIC_ENTITY"),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AggregateKind {
    List,
    Set,
    Bag,
    Array,
    Aggregate,
}

pub(crate) fn aggregate_kind(node: &Value) -> Option<AggregateKind> {
    match class_of(node) {
        "Expressir::Model::DataTypes::List" => Some(AggregateKind::List),
        "Expressir::Model::DataTypes::Set" => Some(AggregateKind::Set),
        "Expressir::Model::DataTypes::Bag" => Some(AggregateKind::Bag),
        "Expressir::Model::DataTypes::Array" => Some(AggregateKind::Array),
        "Expressir::Model::DataTypes::Aggregate" => Some(AggregateKind::Aggregate),
        _ => None,
    }
}

pub(crate) fn unwrap_aggregate(node: &Value) -> Option<&Value> {
    let mut node = node;
    while aggregate_kind(node).is_some() {
        node = present_field(node, "base_type")?;
    }
    Some(node)
}

fn aggregate_letter(node: &Value) -> Option<&'static str> {
    match aggregate_kind(node) {
        Some(AggregateKind::List) => Some("L"),
        Some(AggregateKind::Set) => Some("S"),
        Some(AggregateKind::Bag) => Some("B"),
        Some(AggregateKind::Array) => Some("A"),
        _ => None,
    }
}

/// The Annex D cardinality suffix following the role name:
/// `A/B/L/S[l:u]`, `*A[1:3]` when UNIQUE, and `[]` for AGGREGATE.
pub(crate) fn aggregate_suffix(node: &Value) -> Option<String> {
    aggregate_kind(node)?;
    let letter = aggregate_letter(node);
    let prefix = if truthy_field(node, "unique") {
        "*"
    } else {
        ""
    };
    match letter {
        None => Some(format!("{prefix}[]")),
        Some(letter) => Some(format!("{prefix}{letter}{}", bound_suffix(node))),
    }
}

fn bound_suffix(node: &Value) -> String {
    let first = bound_text(present_field(node, "bound1"));
    let second = bound_text(present_field(node, "bound2"));
    if first.is_none() && second.is_none() {
        return String::new();
    }
    format!(
        "[{}:{}]",
        first.unwrap_or_default(),
        second.unwrap_or_default()
    )
}

fn bound_text(bound: Option<&Value>) -> Option<String> {
    let bound = bound?;
    if let Some(value) = bound.get("value") {
        if !matches!(value, Value::Null | Value::Bool(false)) {
            return Some(value_text(value));
        }
    }
    if class_of(bound) == CLASS_SIMPLE_REFERENCE {
        return str_field(bound, "id").map(str::to_string);
    }
    if let Some(source) = present_field(bound, "source") {
        return Some(value_text(source));
    }
    None
}

pub(crate) struct Redeclaration {
    #[allow(dead_code)]
    pub entity: Option<String>,
    pub attribute: Option<String>,
}

/// The (old entity, old attribute) pair a redeclared attribute's
/// `SELF\entity.attribute` names, or nil when not redeclared.
pub(crate) fn redeclaration(attribute: &Value) -> Option<Redeclaration> {
    let supertype = present_field(attribute, "supertype_attribute")?;
    if class_of(supertype) != CLASS_ATTRIBUTE_REFERENCE {
        return None;
    }
    let old_entity = present_field(supertype, "ref").and_then(|group| {
        if class_of(group) == CLASS_GROUP_REFERENCE {
            present_field(group, "entity").and_then(reference_id)
        } else {
            None
        }
    });
    let old_attribute = present_field(supertype, "attribute").and_then(reference_id);
    Some(Redeclaration {
        entity: old_entity,
        attribute: old_attribute,
    })
}

/// The role name without prefixes: the new name, or `old > new` when a
/// redeclaration renamed the attribute.
pub(crate) fn attribute_name_text(attribute: &Value) -> String {
    let new_name = present_field(attribute, "id")
        .map(value_text)
        .unwrap_or_default();
    match redeclaration(attribute).and_then(|entry| entry.attribute) {
        Some(old_name) if !case_eq(&old_name, &new_name) => format!("{old_name} > {new_name}"),
        _ => new_name,
    }
}

pub(crate) fn role_label(
    attribute: &Value,
    prefix: Option<&str>,
    constrained: bool,
    suffix: Option<&str>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if redeclaration(attribute).is_some() {
        parts.push("(RT)".to_string());
    }
    if let Some(prefix) = prefix {
        parts.push(prefix.to_string());
    }
    let mut name = attribute_name_text(attribute);
    if constrained {
        name = format!("*{name}");
    }
    parts.push(name);
    if let Some(suffix) = suffix {
        parts.push(suffix.to_string());
    }
    parts.join(" ")
}

pub(crate) fn base_path_parts(reference: &Value) -> Option<Vec<String>> {
    let path = str_field(reference, "base_path")?;
    if path.is_empty() {
        return None;
    }
    Some(
        path.split('.')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

pub(crate) fn interface_schema_id(interface: &Value) -> Option<String> {
    let schema = present_field(interface, "schema")?;
    if let Value::String(text) = schema {
        return Some(text.clone());
    }
    reference_id(schema)
}

pub(crate) fn interface_kind(interface: &Value) -> Option<String> {
    str_field(interface, "kind").map(str::to_string)
}

/// One `USE`/`REFERENCE` interface item: the visible alias and the
/// original definition name.
#[derive(Clone, Debug)]
pub(crate) struct InterfaceItem {
    pub alias: String,
    pub original: String,
}

pub(crate) fn interface_items(interface: &Value) -> Vec<InterfaceItem> {
    let mut items = Vec::new();
    for item in array_field(interface, "items") {
        let Some(original) = present_field(item, "ref").and_then(reference_id) else {
            continue;
        };
        let alias = str_field(item, "id")
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| original.clone());
        items.push(InterfaceItem { alias, original });
    }
    items
}

fn push_unique(target: &mut Vec<String>, value: String) {
    if !target.contains(&value) {
        target.push(value);
    }
}

pub(crate) fn rule_constrained_entity_ids(schema: &Value) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for rule in rules(schema) {
        for reference in array_field(rule, "applies_to") {
            if let Some(id) = reference_id(reference) {
                push_unique(&mut ids, id.to_lowercase());
            }
        }
        for entity in array_field(rule, "entities") {
            if let Some(id) = reference_id(entity) {
                push_unique(&mut ids, id.to_lowercase());
            }
        }
    }
    ids
}

/// The attribute name a UNIQUE rule item names: a bare attribute
/// reference or a qualified `SELF\entity.attribute` reference
/// (Annex D scls-d53 marks the constrained attribute with `*`).
fn attribute_reference_name(reference: &Value) -> Option<String> {
    if class_of(reference) == CLASS_ATTRIBUTE_REFERENCE {
        return present_field(reference, "attribute")
            .and_then(reference_id)
            .map(|id| id.to_lowercase());
    }
    reference_id(reference).map(|id| id.to_lowercase())
}

pub(crate) fn unique_constrained_attribute_ids(entity: &Value) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for rule in array_field(entity, "unique_rules") {
        for reference in array_field(rule, "attributes") {
            if let Some(id) = attribute_reference_name(reference) {
                push_unique(&mut ids, id);
            }
        }
    }
    ids
}

fn collect_simple_references(node: &Value, out: &mut Vec<String>) {
    match node {
        Value::Object(map) => {
            if class_of(node) == CLASS_SIMPLE_REFERENCE {
                if let Some(id) = str_field(node, "id") {
                    out.push(id.to_lowercase());
                }
            }
            for child in map.values() {
                collect_simple_references(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_simple_references(child, out);
            }
        }
        _ => {}
    }
}

pub(crate) fn where_constrained_attribute_ids(
    entity: &Value,
    attributes: &[&Value],
) -> Vec<String> {
    let names: Vec<String> = attributes
        .iter()
        .filter_map(|attribute| present_field(attribute, "id").and_then(reference_id))
        .map(|id| id.to_lowercase())
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let mut referenced: Vec<String> = Vec::new();
    for rule in array_field(entity, "where_rules") {
        if let Some(expression) = present_field(rule, "expression") {
            collect_simple_references(expression, &mut referenced);
        }
    }
    let mut unique: Vec<String> = Vec::new();
    for id in referenced {
        if names.contains(&id) {
            push_unique(&mut unique, id);
        }
    }
    unique
}

/// One branch group of a supertype's logical structure: the ONEOF
/// (`1`) or AND (`&`) marker and the subtype entity ids (downcased) it
/// closes.
#[derive(Clone, Debug)]
pub(crate) struct BranchGroup {
    pub marker: &'static str,
    pub members: Vec<String>,
}

/// Branch groups (`1` for ONEOF, `&` for AND) for a supertype's logical
/// structure, in expression order, derived from the supertype entity's
/// own SUPERTYPE OF expression and from each subtype constraint that
/// applies to it. ONEOF and AND are the only supertype expressions
/// EXPRESS-G can draw (ISO 10303-11 Annex D, "Subtype/supertype");
/// ANDOR and other boolean forms carry no marker, while any ONEOF/AND
/// groups nested inside them are still collected.
pub(crate) fn branch_groups(schema: &Value, supertype_entity: &Value) -> Vec<BranchGroup> {
    let mut groups: Vec<BranchGroup> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    if let Some(expression) = present_field(supertype_entity, "supertype_expression") {
        walk_branch_groups(expression, &mut groups, &mut seen);
    }
    let entity_id = id_text(supertype_entity).unwrap_or_default();
    for constraint in subtype_constraints(schema) {
        let applies_to = present_field(constraint, "applies_to").and_then(reference_id);
        if applies_to
            .as_deref()
            .is_some_and(|name| case_eq(name, &entity_id))
        {
            if let Some(expression) = present_field(constraint, "supertype_expression") {
                walk_branch_groups(expression, &mut groups, &mut seen);
            }
        }
    }
    groups
        .into_iter()
        .filter(|group| !group.members.is_empty())
        .collect()
}

fn walk_branch_groups(
    expression: &Value,
    groups: &mut Vec<BranchGroup>,
    seen: &mut HashSet<usize>,
) {
    let address = expression as *const Value as usize;
    if !seen.insert(address) {
        return;
    }
    match class_of(expression) {
        CLASS_ONEOF_SUPERTYPE => {
            let mut members: Vec<String> = Vec::new();
            for operand in array_field(expression, "operands") {
                register_branch_operand(operand, &mut members, groups, seen);
            }
            let members = unique_values(members);
            if !members.is_empty() {
                groups.push(BranchGroup {
                    marker: "1",
                    members,
                });
            }
        }
        CLASS_BINARY_SUPERTYPE => {
            if str_field(expression, "operator") == Some("AND") {
                let mut members: Vec<String> = Vec::new();
                collect_and_members(expression, &mut members, groups, seen, true);
                let members = unique_values(members);
                if !members.is_empty() {
                    groups.push(BranchGroup {
                        marker: "&",
                        members,
                    });
                }
            } else {
                for key in ["operand1", "operand2"] {
                    if let Some(operand) = present_field(expression, key) {
                        walk_nested_branch(operand, groups, seen);
                    }
                }
            }
        }
        _ => {}
    }
}

fn register_branch_operand(
    operand: &Value,
    members: &mut Vec<String>,
    groups: &mut Vec<BranchGroup>,
    seen: &mut HashSet<usize>,
) {
    if class_of(operand) == CLASS_SIMPLE_REFERENCE {
        if let Some(id) = str_field(operand, "id") {
            members.push(id.to_lowercase());
        }
    } else if operand.is_object() {
        walk_branch_groups(operand, groups, seen);
    }
}

fn walk_nested_branch(operand: &Value, groups: &mut Vec<BranchGroup>, seen: &mut HashSet<usize>) {
    if !operand.is_object() || class_of(operand) == CLASS_SIMPLE_REFERENCE {
        return;
    }
    walk_branch_groups(operand, groups, seen);
}

/// Flattens a chain of AND operators into one branch group (`a AND b
/// AND c` parses as `AND(AND(a, b), c)`); a nested ONEOF/ANDOR
/// expression becomes its own group.
fn collect_and_members(
    expression: &Value,
    members: &mut Vec<String>,
    groups: &mut Vec<BranchGroup>,
    seen: &mut HashSet<usize>,
    root: bool,
) {
    if expression.is_null() {
        return;
    }
    if class_of(expression) == CLASS_SIMPLE_REFERENCE {
        if let Some(id) = str_field(expression, "id") {
            members.push(id.to_lowercase());
        }
    } else if class_of(expression) == CLASS_BINARY_SUPERTYPE
        && str_field(expression, "operator") == Some("AND")
    {
        let address = expression as *const Value as usize;
        if !root && seen.contains(&address) {
            return;
        }
        seen.insert(address);
        if let Some(operand) = present_field(expression, "operand1") {
            collect_and_members(operand, members, groups, seen, false);
        }
        if let Some(operand) = present_field(expression, "operand2") {
            collect_and_members(operand, members, groups, seen, false);
        }
    } else if expression.is_object() {
        walk_branch_groups(expression, groups, seen);
    }
}

fn unique_values(values: Vec<String>) -> Vec<String> {
    let mut unique = Vec::new();
    for value in values {
        if !unique.contains(&value) {
            unique.push(value);
        }
    }
    unique
}
