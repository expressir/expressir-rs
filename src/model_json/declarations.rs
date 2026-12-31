//! Schema-level declaration emission — mirrors entity_decl_builder.rb,
//! type_decl_builder.rb, function/procedure/rule_decl_builder.rb,
//! constant_builder.rb, interface_builder.rb,
//! subtype_constraint_builder.rb, and the where/unique clause
//! builders.

use serde_json::{Map, Value};

use parsanol::portable::{AstArena, AstNode};

use crate::walk::{array_items, hash_get, hash_iter, list_items, nested_text};

use super::data_types::{instantiable_type_json, parameter_type_json, underlying_type_json};
use super::expressions::{expression_value, qualified_attribute_json, supertype_expression_json};
use super::statements::stmts_json;
use super::{
    attach_offset, children_of, node, obj, put, put_list, simple_ref, unwrap_child, REF_ID_KEYS,
};

// Multi-name declaration groups (expressir#655): siblings of one source
// declaration share a group number so the formatters print the combined
// declaration. The Ruby builder numbers them from a per-thread counter
// reset at build start; this counter mirrors that exactly, so the wire
// numbers agree lane for lane.
thread_local! {
    static DECLARATION_GROUP_COUNTER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn reset_declaration_group_counter() {
    DECLARATION_GROUP_COUNTER.with(|c| c.set(0));
}

/// The current declaration-group counter (parsanol-rs#1212): the
/// incremental splice records the value at each declaration's start so
/// a cached fragment is reused only when its numbering context matches.
pub(crate) fn declaration_group_counter() -> u64 {
    DECLARATION_GROUP_COUNTER.with(|c| c.get())
}

/// Set the declaration-group counter (the splice restores the cached
/// fragment's numbering when it skips a declaration's builder).
pub(crate) fn set_declaration_group_counter(v: u64) {
    DECLARATION_GROUP_COUNTER.with(|c| c.set(v));
}

fn next_declaration_group(ids_len: usize) -> Option<u64> {
    if ids_len <= 1 {
        return None;
    }
    DECLARATION_GROUP_COUNTER.with(|c| {
        let next = c.get() + 1;
        c.set(next);
        Some(next)
    })
}

const CLASS_ENTITY: &str = "Expressir::Model::Declarations::Entity";
const CLASS_TYPE: &str = "Expressir::Model::Declarations::Type";
const CLASS_FUNCTION: &str = "Expressir::Model::Declarations::Function";
const CLASS_PROCEDURE: &str = "Expressir::Model::Declarations::Procedure";
const CLASS_RULE: &str = "Expressir::Model::Declarations::Rule";
const CLASS_SUBTYPE_CONSTRAINT: &str = "Expressir::Model::Declarations::SubtypeConstraint";
const CLASS_CONSTANT: &str = "Expressir::Model::Declarations::Constant";
const CLASS_VARIABLE: &str = "Expressir::Model::Declarations::Variable";
const CLASS_PARAMETER: &str = "Expressir::Model::Declarations::Parameter";
const CLASS_WHERE_RULE: &str = "Expressir::Model::Declarations::WhereRule";
const CLASS_UNIQUE_RULE: &str = "Expressir::Model::Declarations::UniqueRule";
const CLASS_ATTRIBUTE: &str = "Expressir::Model::Declarations::Attribute";
const CLASS_DERIVED_ATTRIBUTE: &str = "Expressir::Model::Declarations::DerivedAttribute";
const CLASS_INVERSE_ATTRIBUTE: &str = "Expressir::Model::Declarations::InverseAttribute";

/// The per-class collections schema_decl_builder sorts its children
/// into — the same buckets function/procedure/rule heads fill from
/// algorithmHead.
#[derive(Default)]
pub(crate) struct Declarations {
    types: Vec<Value>,
    entities: Vec<Value>,
    subtype_constraints: Vec<Value>,
    functions: Vec<Value>,
    rules: Vec<Value>,
    procedures: Vec<Value>,
    /// The declaration ids in the order of the source (#711). The
    /// schema emission and the algorithm heads (function, procedure
    /// and rule) write it into the wire.
    pub(crate) order: Vec<Value>,
}

/// Move the per-class buckets into the emitted node. Taking the
/// already-built `Value` trees moves them instead of deep-cloning every
/// declaration subtree (the former `&Declarations` form cloned the
/// whole schema body once more).
pub(crate) fn apply(map: &mut Map<String, Value>, decls: &mut Declarations) {
    put_list(map, "types", std::mem::take(&mut decls.types));
    put_list(map, "entities", std::mem::take(&mut decls.entities));
    put_list(
        map,
        "subtype_constraints",
        std::mem::take(&mut decls.subtype_constraints),
    );
    put_list(map, "functions", std::mem::take(&mut decls.functions));
    put_list(map, "rules", std::mem::take(&mut decls.rules));
    put_list(map, "procedures", std::mem::take(&mut decls.procedures));
}

/// What one schema-body declaration contributes to the wire: its bucket
/// element and (when the declaration carries an id) the
/// `declaration_order` entry.
pub(crate) struct DeclSlot {
    pub(crate) value: Value,
    pub(crate) id: Option<String>,
}

/// Wire emission backend: the plain `model_json` walk builds `Value`
/// trees; the incremental splice (`model_json::splice`) returns
/// placeholder markers and builds only the declarations that changed.
pub(crate) trait WireEmitter {
    /// Emit the wire element for one schema-body declaration of kind
    /// `key` at `value` (outer attach_offset applied). `None` for keys
    /// the wire does not emit as declarations (`constantDecl`).
    fn emit_declaration(
        &mut self,
        arena: &AstArena,
        key: &str,
        value: &AstNode,
    ) -> Option<DeclSlot>;
    /// Sink for the `source` field on schema-level attach_offset calls.
    fn source_sink(&mut self) -> &mut dyn super::SourceSink;
}

/// The plain emitter: builds the full `Value` tree exactly like the
/// pre-splice `model_json`.
pub(crate) struct ValueEmitter {
    source: super::PlainSource,
}

impl ValueEmitter {
    pub(crate) fn new() -> Self {
        Self {
            source: super::PlainSource,
        }
    }
}

impl WireEmitter for ValueEmitter {
    fn emit_declaration(
        &mut self,
        arena: &AstArena,
        key: &str,
        value: &AstNode,
    ) -> Option<DeclSlot> {
        let mut built = build_declaration(arena, key, value)?;
        attach_offset(arena, value, &mut built);
        let id = built.get("id").and_then(Value::as_str).map(str::to_string);
        Some(DeclSlot { value: built, id })
    }

    fn source_sink(&mut self) -> &mut dyn super::SourceSink {
        &mut self.source
    }
}

/// Whether `key` names a schema-body declaration the wire emits as a
/// declaration (the six buckets `apply` writes).
pub(crate) fn is_declaration_key(key: &str) -> bool {
    matches!(
        key,
        "entityDecl"
            | "typeDecl"
            | "functionDecl"
            | "procedureDecl"
            | "ruleDecl"
            | "subtypeConstraintDecl"
    )
}

/// Build one schema-body declaration's wire node (the outer
/// attach_offset is the caller's). `None` for keys the wire does not
/// emit as declarations.
pub(crate) fn build_declaration(arena: &AstArena, key: &str, value: &AstNode) -> Option<Value> {
    match key {
        "entityDecl" => Some(entity_json(arena, value)),
        "typeDecl" => Some(type_decl_json(arena, value)),
        "functionDecl" => Some(function_json(arena, value)),
        "procedureDecl" => Some(procedure_json(arena, value)),
        "ruleDecl" => Some(rule_json(arena, value)),
        "subtypeConstraintDecl" => Some(subtype_constraint_decl_json(arena, value)),
        _ => None,
    }
}

/// schemaBody → interfaceSpecification / constantDecl /
/// schemaBodyDeclaration dispatch.
pub(crate) fn schema_declarations_with<E: WireEmitter>(
    arena: &AstArena,
    body: &AstNode,
    decls: &mut Declarations,
    emitter: &mut E,
) {
    let Some(list) = hash_get(arena, body, "schemaBodyDeclaration") else {
        return;
    };
    for wrapped in list_items(arena, &list) {
        let Some(outer) = hash_get(arena, &wrapped, "schemaBodyDeclaration") else {
            continue;
        };
        // ruleDecl sits directly under the wrapper; the rest nest one
        // level deeper under "declaration".
        let declaration = hash_get(arena, &outer, "declaration").unwrap_or_else(|| outer.clone());
        dispatch_declaration(arena, &declaration, decls, emitter);
    }
}

fn dispatch_declaration<E: WireEmitter>(
    arena: &AstArena,
    declaration: &AstNode,
    decls: &mut Declarations,
    emitter: &mut E,
) {
    for (key, value) in hash_iter(arena, declaration) {
        let Some(slot) = emitter.emit_declaration(arena, key, &value) else {
            continue;
        };
        if let Some(id) = slot.id {
            decls.order.push(Value::String(id));
        }
        match key {
            "entityDecl" => decls.entities.push(slot.value),
            "typeDecl" => decls.types.push(slot.value),
            "functionDecl" => decls.functions.push(slot.value),
            "procedureDecl" => decls.procedures.push(slot.value),
            "ruleDecl" => decls.rules.push(slot.value),
            "subtypeConstraintDecl" => decls.subtype_constraints.push(slot.value),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------
// Interfaces
// ---------------------------------------------------------------------

pub(crate) fn interfaces_json(arena: &AstArena, body: &AstNode) -> Vec<Value> {
    let Some(list) = hash_get(arena, body, "interfaceSpecification") else {
        return Vec::new();
    };
    list_items(arena, &list)
        .filter_map(|wrapped| {
            let spec = hash_get(arena, &wrapped, "interfaceSpecification")?;
            let (kind, clause) = if let Some(rc) = hash_get(arena, &spec, "referenceClause") {
                ("REFERENCE", rc)
            } else {
                ("USE", hash_get(arena, &spec, "useClause")?)
            };
            let mut m = node(super::CLASS_INTERFACE);
            m.insert("kind".into(), Value::String(kind.into()));
            let mut schema = hash_get(arena, &clause, "schemaRef")
                .and_then(|sr| simple_ref(arena, &sr, REF_ID_KEYS))?;
            attach_offset(arena, &hash_get(arena, &clause, "schemaRef")?, &mut schema);
            m.insert("schema".into(), schema);
            let list_key = if kind == "REFERENCE" {
                "listOf_resourceOrRename"
            } else {
                "listOf_namedTypeOrRename"
            };
            let item_key = if kind == "REFERENCE" {
                "resourceOrRename"
            } else {
                "namedTypeOrRename"
            };
            // interface_builder always passes items: items.compact —
            // Schema#interfaced_items calls interface.items.empty?
            m.insert(
                "items".into(),
                Value::Array(interface_items(arena, &clause, list_key, item_key, kind)),
            );
            let mut v = obj(m);
            attach_offset(arena, &spec, &mut v);
            Some(v)
        })
        .collect()
}

fn interface_items(
    arena: &AstArena,
    clause: &AstNode,
    list_key: &str,
    item_key: &str,
    kind: &str,
) -> Vec<Value> {
    let Some(list) = hash_get(arena, clause, list_key) else {
        return Vec::new();
    };
    children_of(arena, &list, item_key)
        .map(|item| {
            let mut m = node(super::CLASS_INTERFACE_ITEM);
            let mut r = if kind == "REFERENCE" {
                hash_get(arena, &item, "resourceRef").and_then(|rr| {
                    let (k, v) = hash_iter(arena, &rr).next()?;
                    let mut r = simple_ref(arena, &v, REF_ID_KEYS)?;
                    attach_offset(arena, &v, &mut r);
                    if k == "entityRef" || k == "typeRef" {
                        // named resource refs attach at the innermost rule
                    }
                    Some(r)
                })
            } else {
                hash_get(arena, &item, "namedTypes").and_then(|nt| {
                    let inner = hash_get(arena, &nt, "entityRef")
                        .map(|er| (er, "entityRef"))
                        .or_else(|| hash_get(arena, &nt, "typeRef").map(|tr| (tr, "typeRef")))?;
                    let (node_val, _) = inner;
                    let mut r = simple_ref(arena, &node_val, REF_ID_KEYS)?;
                    attach_offset(arena, &node_val, &mut r);
                    Some(r)
                })
            };
            if let Some(r) = r.as_mut() {
                let _ = r;
            }
            put(&mut m, "ref", r);
            // renameId carries its own id kind (entityId/typeId/…); the
            // item id hydrates as a plain string.
            if let Some(rid) = hash_get(arena, &item, "renameId")
                .or_else(|| hash_get(arena, &item, "entityId"))
                .or_else(|| hash_get(arena, &item, "typeId"))
            {
                put(
                    &mut m,
                    "id",
                    hash_iter(arena, &rid)
                        .next()
                        .and_then(|(_, v)| nested_text(arena, &v))
                        .map(Value::String),
                );
            }
            let mut v = obj(m);
            attach_offset(arena, &item, &mut v);
            v
        })
        .collect()
}

// ---------------------------------------------------------------------
// Constants and local variables
// ---------------------------------------------------------------------

/// schemaBody's constants → Constant list.
///
/// ISO 10303-11 §5.1 puts schema-body items in any order (#847), so a
/// `CONSTANT` block rides the `schemaBodyDeclaration` list wherever it
/// sits; artifacts baked before #847 carry the leading body-slot
/// `constantDecl`, which keeps working alongside it.
pub(crate) fn constants_json(arena: &AstArena, body: &AstNode) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(decl) = hash_get(arena, body, "constantDecl") {
        out.extend(constant_body_json(arena, &decl));
    }
    if let Some(list) = hash_get(arena, body, "schemaBodyDeclaration") {
        for wrapped in list_items(arena, &list) {
            let Some(outer) = hash_get(arena, &wrapped, "schemaBodyDeclaration") else {
                continue;
            };
            let declaration =
                hash_get(arena, &outer, "declaration").unwrap_or_else(|| outer.clone());
            if let Some(decl) = hash_get(arena, &declaration, "constantDecl") {
                out.extend(constant_body_json(arena, &decl));
            }
        }
    }
    out
}

fn constant_body_json(arena: &AstArena, decl: &AstNode) -> Vec<Value> {
    let Some(list) = hash_get(arena, decl, "constantBody") else {
        return Vec::new();
    };
    children_of(arena, &list, "constantBody")
        .filter_map(|body| {
            let mut m = node(CLASS_CONSTANT);
            m.insert(
                "id".into(),
                Value::String(wrapped_id_text(arena, &body, "constantId")?),
            );
            put(
                &mut m,
                "type",
                hash_get(arena, &body, "instantiableType")
                    .and_then(|it| instantiable_type_json(arena, &it)),
            );
            put(
                &mut m,
                "expression",
                hash_get(arena, &body, "expression").and_then(|e| expression_value(arena, &e)),
            );
            let mut v = obj(m);
            attach_offset(arena, &body, &mut v);
            Some(v)
        })
        .collect()
}

/// algorithmHead split: declaration children by class, constants, and
/// local variables — shared by function, procedure, and rule.
struct AlgorithmHead {
    decls: Declarations,
    constants: Vec<Value>,
    variables: Vec<Value>,
}

fn algorithm_head_json(arena: &AstArena, head: Option<AstNode>) -> AlgorithmHead {
    let mut out = AlgorithmHead {
        decls: Declarations::default(),
        constants: Vec::new(),
        variables: Vec::new(),
    };
    let Some(head) = head else { return out };
    let mut emitter = ValueEmitter::new();
    for declaration in children_of(arena, &head, "declaration") {
        dispatch_declaration(arena, &declaration, &mut out.decls, &mut emitter);
    }
    if let Some(cd) = hash_get(arena, &head, "constantDecl") {
        out.constants = constant_body_json(arena, &cd);
    }
    if let Some(ld) = hash_get(arena, &head, "localDecl") {
        out.variables = local_variables_json(arena, &ld);
    }
    out
}

fn local_variables_json(arena: &AstArena, decl: &AstNode) -> Vec<Value> {
    let Some(list) = hash_get(arena, decl, "localVariable") else {
        return Vec::new();
    };
    children_of(arena, &list, "localVariable")
        .flat_map(|var| {
            let mut ids = Vec::new();
            for id in children_of(arena, &var, "listOf_variableId") {
                for id in children_of(arena, &id, "variableId") {
                    if let Some(t) = nested_text(arena, &id) {
                        ids.push(t);
                    }
                }
            }
            let ty = hash_get(arena, &var, "parameterType")
                .and_then(|pt| parameter_type_json(arena, &pt));
            let expr =
                hash_get(arena, &var, "expression").and_then(|e| expression_value(arena, &e));
            let group = next_declaration_group(ids.len());
            ids.into_iter().map(move |id| {
                let mut m = node(CLASS_VARIABLE);
                m.insert("id".into(), Value::String(id));
                put(&mut m, "type", ty.clone());
                put(&mut m, "expression", expr.clone());
                if let Some(g) = group {
                    m.insert("declaration_group".into(), Value::from(g));
                }
                obj(m)
            })
        })
        .collect()
}

/// formalParameter groups share one type across all ids.
/// The head's parameter wire member: `null` when the source had no
/// parentheses at all, `[]` for an explicit empty list, the id array
/// otherwise (syntax 253/316, expressir#558).
fn head_parameters_member(arena: &AstArena, head: &AstNode, list_key: &str) -> Value {
    match hash_get(arena, head, "function_head_parameter_group") {
        // an unmatched .maybe captures a nil (or empty) node — the
        // source had no parentheses at all
        Some(group) if is_absent_group(&group) => match hash_get(arena, head, list_key) {
            Some(_) => Value::Array(head_parameters_json(arena, head, list_key)),
            None => Value::Null,
        },
        Some(group) => match hash_get(arena, &group, list_key) {
            Some(_) => Value::Array(head_parameters_json(arena, &group, list_key)),
            None => Value::Array(Vec::new()),
        },
        None => match hash_get(arena, head, list_key) {
            Some(_) => Value::Array(head_parameters_json(arena, head, list_key)),
            None => Value::Null,
        },
    }
}

// True when the captured group holds nothing: a nil node or an empty
// hash — the group's .maybe did not match.
fn is_absent_group(group: &AstNode) -> bool {
    match group {
        AstNode::Nil => true,
        // the unmatched capture stores the token text at the position
        AstNode::StringRef { .. } => true,
        AstNode::Hash { length, .. } => *length == 0,
        _ => false,
    }
}

fn head_parameters_json(arena: &AstArena, host: &AstNode, list_key: &str) -> Vec<Value> {
    // syntax 253/316: the list may sit directly on the head (old
    // grammar) or inside the function_head_parameter_group capture
    // (#558)
    let list = hash_get(arena, host, list_key).or_else(|| {
        hash_get(arena, host, "function_head_parameter_group")
            .and_then(|group| hash_get(arena, &group, list_key))
    });
    let Some(list) = list else {
        return Vec::new();
    };
    children_of(arena, &list, "formalParameter")
        .flat_map(|param| {
            let param = unwrap_child(arena, &param, "procedureHeadParameter");
            let formal = unwrap_child(arena, &param, "formalParameter");
            let var = hash_get(arena, &param, "tVAR").is_some();
            let mut ids = Vec::new();
            for plist in children_of(arena, &formal, "listOf_parameterId") {
                for id in children_of(arena, &plist, "parameterId") {
                    if let Some(t) = nested_text(arena, &id) {
                        ids.push(t);
                    }
                }
            }
            let ty = hash_get(arena, &formal, "parameterType")
                .and_then(|pt| parameter_type_json(arena, &pt));
            let group = next_declaration_group(ids.len());
            ids.into_iter().map(move |id| {
                let mut m = node(CLASS_PARAMETER);
                m.insert("id".into(), Value::String(id));
                if var {
                    m.insert("var".into(), Value::Bool(true));
                }
                put(&mut m, "type", ty.clone());
                if let Some(g) = group {
                    m.insert("declaration_group".into(), Value::from(g));
                }
                obj(m)
            })
        })
        .collect()
}

// ---------------------------------------------------------------------
// Entities
// ---------------------------------------------------------------------

fn entity_json(arena: &AstArena, n: &AstNode) -> Value {
    let head = hash_get(arena, n, "entityHead");
    let body = hash_get(arena, n, "entityBody");

    let mut m = node(CLASS_ENTITY);
    if let Some(head) = &head {
        put(
            &mut m,
            "id",
            hash_get(arena, head, "entityId")
                .and_then(|e| nested_text(arena, &e))
                .map(Value::String),
        );
        if let Some(subsuper) = hash_get(arena, head, "subsuper") {
            put_supersuper(arena, &mut m, &subsuper);
        }
    }

    if let Some(body) = &body {
        let mut attributes = Vec::new();
        if let Some(explicit) = hash_get(arena, body, "explicitAttr") {
            for group in children_of(arena, &explicit, "explicitAttr") {
                attributes.append(&mut explicit_attrs_json(arena, &group));
            }
        }
        if let Some(derive) = hash_get(arena, body, "deriveClause") {
            for attr in children_of(arena, &derive, "derivedAttr") {
                if let Some(v) = derived_attr_json(arena, &attr) {
                    attributes.push(v);
                }
            }
        }
        if let Some(inverse) = hash_get(arena, body, "inverseClause") {
            for attr in children_of(arena, &inverse, "inverseAttr") {
                if let Some(v) = inverse_attr_json(arena, &attr) {
                    attributes.push(v);
                }
            }
        }
        put_list(&mut m, "attributes", attributes);
        put_list(&mut m, "unique_rules", unique_rules_json(arena, body));
        put_list(&mut m, "where_rules", where_rules_json(arena, body));
    }
    obj(m)
}

/// SUBTYPE OF / SUPERTYPE OF / ABSTRACT handling for entity heads.
fn put_supersuper(arena: &AstArena, m: &mut Map<String, Value>, subsuper: &AstNode) {
    let mut subtype_of: Option<Value> = None;
    let mut supertype_expression: Option<Value> = None;
    let mut is_abstract = false;
    let mut is_abstract_entity = false;

    if let Some(constraint) = hash_get(arena, subsuper, "supertypeConstraint") {
        let abstract_decl = hash_get(arena, &constraint, "abstractEntityDeclaration");
        let abstract_supertype = hash_get(arena, &constraint, "abstractSupertypeDeclaration");
        is_abstract = abstract_decl.is_some() || abstract_supertype.is_some();
        // The bare `ABSTRACT` form (ISO 10303-11:2004 abstract_entity_declaration)
        // is recorded apart from `ABSTRACT SUPERTYPE`, so the printer keeps the form.
        is_abstract_entity = abstract_decl.is_some();

        if let Some(rule) = hash_get(arena, &constraint, "supertypeRule") {
            // Family 2 (rs#567): the ruby builder chain re-attaches every
            // node over the outermost capture, so each supertype
            // REFERENCE inside the expression carries the capture's
            // start — the SUPERTYPE keyword — not its own name.
            let keyword = crate::walk::first_slice_offset(arena, &rule, 0);
            supertype_expression = hash_get(arena, &rule, "subtypeConstraint")
                .and_then(|sc| hash_get(arena, &sc, "supertypeExpression"))
                .and_then(|se| {
                    supertype_expression_json(arena, &se).map(|mut se_v| {
                        attach_offset(arena, &se, &mut se_v);
                        // The bare factor's reference rides the keyword
                        // (`SUPERTYPE OF (name)`); ONEOF members keep
                        // their own names (the ruby builder attaches
                        // those over their own refs, not the rule).
                        let bare = se_v
                            .get("_class")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|c| c.ends_with("SimpleReference"));
                        if bare {
                            if let Some(kw) = keyword {
                                stamp_reference_offsets(&mut se_v, kw);
                            }
                        }
                        se_v
                    })
                });
        } else if let Some(decl) = abstract_supertype {
            if let Some(constraint) = hash_get(arena, &decl, "subtypeConstraint") {
                supertype_expression =
                    if let Some(se) = hash_get(arena, &constraint, "supertypeExpression") {
                        supertype_expression_json(arena, &se).map(|mut se_v| {
                            attach_offset(arena, &se, &mut se_v);
                            se_v
                        })
                    } else if let Some(list) = hash_get(arena, &constraint, "listOf_entityRef") {
                        // A single ref collapses to the ref itself.
                        let refs: Vec<Value> = children_of(arena, &list, "entityRef")
                            .filter_map(|er| {
                                let mut r = simple_ref(arena, &er, REF_ID_KEYS)?;
                                attach_offset(arena, &er, &mut r);
                                Some(r)
                            })
                            .collect();
                        refs.first().cloned()
                    } else {
                        None
                    };
            }
        }
    }

    if let Some(decl) = hash_get(arena, subsuper, "subtypeDeclaration") {
        // SUBTYPE OF (a) flattens to a holder hash; SUBTYPE OF (a, b) to
        // an array of fragments (entityRef possibly merged with its
        // op_comma token). Collect entityRef from either shape (GH-341).
        let refs: Vec<Value> = match hash_get(arena, &decl, "listOf_entityRef") {
            Some(list) => match &list {
                parsanol::portable::AstNode::Array { .. } => array_items(arena, &list)
                    .into_iter()
                    .filter_map(|el| hash_get(arena, &el, "entityRef"))
                    .flat_map(|er| list_items(arena, &er))
                    .filter_map(|er| simple_ref(arena, &er, REF_ID_KEYS))
                    .collect(),
                _ => children_of(arena, &list, "entityRef")
                    .filter_map(|er| simple_ref(arena, &er, REF_ID_KEYS))
                    .collect(),
            },
            None => Vec::new(),
        };
        if !refs.is_empty() {
            subtype_of = Some(Value::Array(refs));
        }
    }

    if is_abstract {
        m.insert("abstract".into(), Value::Bool(true));
    }
    if is_abstract_entity {
        m.insert("abstract_entity".into(), Value::Bool(true));
    }
    put(m, "supertype_expression", supertype_expression);
    put(m, "subtype_of", subtype_of);
}

/// One explicitAttr group: `a, b : T` contributes one attribute per
/// id, sharing the type and OPTIONAL flag.
fn explicit_attrs_json(arena: &AstArena, group: &AstNode) -> Vec<Value> {
    let ty = hash_get(arena, group, "parameterType").and_then(|pt| parameter_type_json(arena, &pt));
    let optional = hash_get(arena, group, "tOPTIONAL").is_some();

    let mut out = Vec::new();
    let decls: Vec<AstNode> = match hash_get(arena, group, "listOf_attributeDecl") {
        Some(holder) => children_of(arena, &holder, "attributeDecl").collect(),
        None => children_of(arena, group, "attributeDecl").collect(),
    };
    let declaration_group = next_declaration_group(decls.len());
    for decl in decls {
        let mut m = node(CLASS_ATTRIBUTE);
        m.insert("kind".into(), Value::String("EXPLICIT".into()));
        if let Some(g) = declaration_group {
            m.insert("declaration_group".into(), Value::from(g));
        }
        let supertype_attribute = hash_get(arena, &decl, "redeclaredAttribute").and_then(|re| {
            hash_get(arena, &re, "qualifiedAttribute").and_then(|qa| {
                qualified_attribute_json(arena, &qa).map(|mut qa_v| {
                    attach_offset(arena, &qa, &mut qa_v);
                    qa_v
                })
            })
        });
        let id = redeclared_id(arena, &decl, &supertype_attribute);
        put(&mut m, "id", id.map(Value::String));
        put(&mut m, "supertype_attribute", supertype_attribute);
        if optional {
            m.insert("optional".into(), Value::Bool(true));
        }
        put(&mut m, "type", ty.clone());
        let mut v = obj(m);
        attach_offset(arena, &decl, &mut v);
        out.push(v);
    }
    out
}

/// attribute_decl_builder id resolution: the plain attributeId, else
/// the qualified attribute ref id, overridden by an explicit rename
/// (`SELF\e.attr RENAMED name`).
fn redeclared_id(
    arena: &AstArena,
    decl: &AstNode,
    supertype_attribute: &Option<Value>,
) -> Option<String> {
    let id = hash_get(arena, decl, "attributeId")
        .and_then(|a| nested_text(arena, &a))
        .or_else(|| {
            supertype_attribute.as_ref().and_then(|sa| {
                sa.get("attribute")
                    .and_then(|a| a.get("id"))
                    .and_then(|i| i.as_str().map(|s| s.to_string()))
            })
        });
    hash_get(arena, decl, "redeclaredAttribute")
        .and_then(|re| hash_get(arena, &re, "attributeId"))
        .and_then(|a| nested_text(arena, &a))
        .or(id)
}

fn derived_attr_json(arena: &AstArena, n: &AstNode) -> Option<Value> {
    let mut m = node(CLASS_DERIVED_ATTRIBUTE);
    m.insert("kind".into(), Value::String("DERIVED".into()));
    let decl = hash_get(arena, n, "attributeDecl")?;
    let supertype_attribute = hash_get(arena, &decl, "redeclaredAttribute").and_then(|re| {
        hash_get(arena, &re, "qualifiedAttribute").and_then(|qa| {
            qualified_attribute_json(arena, &qa).map(|mut qa_v| {
                attach_offset(arena, &qa, &mut qa_v);
                qa_v
            })
        })
    });
    let id = redeclared_id(arena, &decl, &supertype_attribute);
    put(&mut m, "id", id.map(Value::String));
    put(&mut m, "supertype_attribute", supertype_attribute);
    put(
        &mut m,
        "type",
        hash_get(arena, n, "parameterType").and_then(|pt| parameter_type_json(arena, &pt)),
    );
    put(
        &mut m,
        "expression",
        hash_get(arena, n, "expression").and_then(|e| expression_value(arena, &e)),
    );
    let mut v = obj(m);
    attach_offset(arena, n, &mut v);
    Some(v)
}

fn inverse_attr_json(arena: &AstArena, n: &AstNode) -> Option<Value> {
    let mut m = node(CLASS_INVERSE_ATTRIBUTE);
    m.insert("kind".into(), Value::String("INVERSE".into()));
    let decl = hash_get(arena, n, "attributeDecl")?;
    let supertype_attribute = hash_get(arena, &decl, "redeclaredAttribute").and_then(|re| {
        hash_get(arena, &re, "qualifiedAttribute")
            .and_then(|qa| qualified_attribute_json(arena, &qa))
    });
    let id = redeclared_id(arena, &decl, &supertype_attribute);
    put(&mut m, "id", id.map(Value::String));
    put(&mut m, "supertype_attribute", supertype_attribute);
    put(
        &mut m,
        "type",
        hash_get(arena, n, "inverseAttrType").and_then(|it| inverse_attr_type_json(arena, &it)),
    );
    put(&mut m, "expression", inverse_expression_json(arena, n));
    let mut v = obj(m);
    attach_offset(arena, n, &mut v);
    Some(v)
}

/// inverseAttrType: SET/BAG [bounds] OF entity | bare entity ref.
fn inverse_attr_type_json(arena: &AstArena, n: &AstNode) -> Option<Value> {
    let base = hash_get(arena, n, "entityRef").and_then(|er| simple_ref(arena, &er, REF_ID_KEYS));
    let (class, bounds) = if hash_get(arena, n, "tSET").is_some() {
        ("Expressir::Model::DataTypes::Set", true)
    } else if hash_get(arena, n, "tBAG").is_some() {
        ("Expressir::Model::DataTypes::Bag", true)
    } else {
        return base;
    };
    let mut m = node(class);
    if bounds {
        if let Some(spec) = hash_get(arena, n, "boundSpec") {
            put(
                &mut m,
                "bound1",
                hash_get(arena, &spec, "bound1")
                    .and_then(|b| hash_get(arena, &b, "numericExpression"))
                    .and_then(|ne| expression_value(arena, &ne)),
            );
            put(
                &mut m,
                "bound2",
                hash_get(arena, &spec, "bound2")
                    .and_then(|b| hash_get(arena, &b, "numericExpression"))
                    .and_then(|ne| expression_value(arena, &ne)),
            );
        }
    }
    put(&mut m, "base_type", base);
    Some(obj(m))
}

/// inverse expression: `SET OF (entity.attr)` | `attr`.
fn inverse_expression_json(arena: &AstArena, n: &AstNode) -> Option<Value> {
    if let Some(er) = hash_get(arena, n, "entityRef") {
        let mut r = simple_ref(arena, &er, REF_ID_KEYS)?;
        attach_offset(arena, &er, &mut r);
        let attr = hash_get(arena, n, "attributeRef").and_then(|ar| {
            let mut a = simple_ref(arena, &ar, REF_ID_KEYS)?;
            attach_offset(arena, &ar, &mut a);
            Some(a)
        });
        let mut m = node("Expressir::Model::References::AttributeReference");
        m.insert("ref".into(), r);
        m.insert("attribute".into(), attr?);
        return Some(obj(m));
    }
    hash_get(arena, n, "attributeRef").and_then(|ar| {
        let mut a = simple_ref(arena, &ar, REF_ID_KEYS)?;
        attach_offset(arena, &ar, &mut a);
        Some(a)
    })
}

fn where_rules_json(arena: &AstArena, host: &AstNode) -> Vec<Value> {
    let Some(clause) = hash_get(arena, host, "whereClause") else {
        return Vec::new();
    };
    let list = hash_get(arena, &clause, "listOf_domainRule")
        .or_else(|| hash_get(arena, &clause, "domainRule"));
    let Some(list) = list else {
        return Vec::new();
    };
    list_items(arena, &list)
        .map(|raw| {
            // The Ruby dispatch attaches with the raw wrapper element —
            // with the depth-capped find_slice that can resolve to the
            // trailing op_delim rather than the expression.
            let inner = unwrap_child(arena, &raw, "domainRule");
            let mut m = node(CLASS_WHERE_RULE);
            let id = hash_get(arena, &inner, "ruleLabelId").and_then(|r| nested_text(arena, &r));
            put(&mut m, "id", id.map(Value::String));
            put(
                &mut m,
                "expression",
                hash_get(arena, &inner, "expression").and_then(|e| expression_value(arena, &e)),
            );
            let mut v = obj(m);
            attach_offset(arena, &raw, &mut v);
            v
        })
        .collect()
}

fn unique_rules_json(arena: &AstArena, host: &AstNode) -> Vec<Value> {
    let Some(clause) = hash_get(arena, host, "uniqueClause") else {
        return Vec::new();
    };
    let list = hash_get(arena, &clause, "listOf_uniqueRule")
        .or_else(|| hash_get(arena, &clause, "uniqueRule"));
    let Some(list) = list else {
        return Vec::new();
    };
    list_items(arena, &list)
        .filter_map(|raw| {
            let inner = unwrap_child(arena, &raw, "uniqueRule");
            let id = hash_get(arena, &inner, "ruleLabelId").and_then(|r| nested_text(arena, &r));
            let mut attributes = Vec::new();
            if let Some(list) = hash_get(arena, &inner, "listOf_referencedAttribute") {
                for attr in children_of(arena, &list, "referencedAttribute") {
                    // Unbuildable fragments compact away per attribute
                    // rather than dropping the whole rule (GH-340).
                    let r = if let Some(ar) = hash_get(arena, &attr, "attributeRef") {
                        simple_ref(arena, &ar, REF_ID_KEYS).map(|mut r| {
                            attach_offset(arena, &ar, &mut r);
                            r
                        })
                    } else if let Some(qa) = hash_get(arena, &attr, "qualifiedAttribute") {
                        qualified_attribute_json(arena, &qa)
                    } else {
                        None
                    };
                    if let Some(r) = r {
                        attributes.push(r);
                    }
                }
            }
            // The separator repetition can yield a phantom rule
            // fragment (no label, no attributes); drop it so clean
            // output never emits a bare ";" (GH-340).
            if id.is_none() && attributes.is_empty() {
                return None;
            }
            let mut m = node(CLASS_UNIQUE_RULE);
            put(&mut m, "id", id.map(Value::String));
            put_list(&mut m, "attributes", attributes);
            let mut v = obj(m);
            attach_offset(arena, &raw, &mut v);
            Some(v)
        })
        .collect()
}

// ---------------------------------------------------------------------
// Types, functions, procedures, rules, subtype constraints
// ---------------------------------------------------------------------

fn type_decl_json(arena: &AstArena, n: &AstNode) -> Value {
    let mut m = node(CLASS_TYPE);
    put(
        &mut m,
        "id",
        hash_get(arena, n, "typeId")
            .and_then(|t| nested_text(arena, &t))
            .map(Value::String),
    );
    put(
        &mut m,
        "underlying_type",
        hash_get(arena, n, "underlyingType").and_then(|ut| underlying_type_json(arena, &ut)),
    );
    put_list(&mut m, "where_rules", where_rules_json(arena, n));
    obj(m)
}

fn function_json(arena: &AstArena, n: &AstNode) -> Value {
    let head = hash_get(arena, n, "functionHead");
    let mut m = node(CLASS_FUNCTION);
    if let Some(head) = &head {
        put(
            &mut m,
            "id",
            hash_get(arena, head, "functionId")
                .and_then(|f| nested_text(arena, &f))
                .map(Value::String),
        );
        m.insert(
            "parameters".into(),
            head_parameters_member(arena, head, "listOf_formalParameter"),
        );
        put(
            &mut m,
            "return_type",
            hash_get(arena, head, "parameterType").and_then(|pt| parameter_type_json(arena, &pt)),
        );
    }
    fill_algorithm(arena, &mut m, hash_get(arena, n, "algorithmHead"));
    put_list(&mut m, "statements", stmts_json(arena, n, "stmt"));
    obj(m)
}

fn procedure_json(arena: &AstArena, n: &AstNode) -> Value {
    let head = hash_get(arena, n, "procedureHead");
    let mut m = node(CLASS_PROCEDURE);
    if let Some(head) = &head {
        put(
            &mut m,
            "id",
            hash_get(arena, head, "procedureId")
                .and_then(|p| nested_text(arena, &p))
                .map(Value::String),
        );
        m.insert(
            "parameters".into(),
            head_parameters_member(arena, head, "listOf_procedureHeadParameter"),
        );
    }
    fill_algorithm(arena, &mut m, hash_get(arena, n, "algorithmHead"));
    put_list(&mut m, "statements", stmts_json(arena, n, "stmt"));
    obj(m)
}

fn rule_json(arena: &AstArena, n: &AstNode) -> Value {
    let head = hash_get(arena, n, "ruleHead");
    let mut m = node(CLASS_RULE);
    if let Some(head) = &head {
        put(
            &mut m,
            "id",
            hash_get(arena, head, "ruleId")
                .and_then(|r| nested_text(arena, &r))
                .map(Value::String),
        );
        let mut applies_to = Vec::new();
        if let Some(list) = hash_get(arena, head, "listOf_entityRef") {
            applies_to = children_of(arena, &list, "entityRef")
                .filter_map(|er| {
                    let mut r = simple_ref(arena, &er, REF_ID_KEYS)?;
                    attach_offset(arena, &er, &mut r);
                    Some(r)
                })
                .collect();
        }
        put_list(&mut m, "applies_to", applies_to);
    }
    fill_algorithm(arena, &mut m, hash_get(arena, n, "algorithmHead"));
    put_list(&mut m, "statements", stmts_json(arena, n, "stmt"));
    put_list(&mut m, "where_rules", where_rules_json(arena, n));
    obj(m)
}

fn subtype_constraint_decl_json(arena: &AstArena, n: &AstNode) -> Value {
    let head = hash_get(arena, n, "subtypeConstraintHead");
    let mut m = node(CLASS_SUBTYPE_CONSTRAINT);
    if let Some(head) = &head {
        put(
            &mut m,
            "id",
            hash_get(arena, head, "subtypeConstraintId")
                .and_then(|s| nested_text(arena, &s))
                .map(Value::String),
        );
        put(
            &mut m,
            "applies_to",
            hash_get(arena, head, "entityRef").and_then(|er| {
                let mut r = simple_ref(arena, &er, REF_ID_KEYS)?;
                attach_offset(arena, &er, &mut r);
                Some(r)
            }),
        );
    }
    if let Some(body) = hash_get(arena, n, "subtypeConstraintBody") {
        // subtype_constraint_builder passes abstract: false explicitly,
        // so the flag renders in to_hash either way.
        let is_abstract = hash_get(arena, &body, "abstractSupertype").is_some();
        m.insert("abstract".into(), Value::Bool(is_abstract));
        if let Some(total) = hash_get(arena, &body, "totalOver") {
            // TOTAL_OVER (a, b) nests the refs under listOf_entityRef
            // (each fragment carrying an entityRef, possibly merged with
            // its op_comma token). Read that level, mirroring the fixed
            // Ruby subtype_constraint_builder (GH-377 parity).
            let refs: Vec<Value> = match hash_get(arena, &total, "listOf_entityRef") {
                Some(list) => match &list {
                    parsanol::portable::AstNode::Array { .. } => array_items(arena, &list)
                        .into_iter()
                        .filter_map(|el| hash_get(arena, &el, "entityRef"))
                        .filter_map(|er| {
                            let mut r = simple_ref(arena, &er, REF_ID_KEYS)?;
                            attach_offset(arena, &er, &mut r);
                            Some(r)
                        })
                        .collect(),
                    _ => children_of(arena, &list, "entityRef")
                        .filter_map(|er| {
                            let mut r = simple_ref(arena, &er, REF_ID_KEYS)?;
                            attach_offset(arena, &er, &mut r);
                            Some(r)
                        })
                        .collect(),
                },
                None => Vec::new(),
            };
            put_list(&mut m, "total_over", refs);
        }
        put(
            &mut m,
            "supertype_expression",
            hash_get(arena, &body, "supertypeExpression").and_then(|se| {
                let mut v = supertype_expression_json(arena, &se)?;
                attach_offset(arena, &se, &mut v);
                Some(v)
            }),
        );
    }
    obj(m)
}

fn fill_algorithm(arena: &AstArena, m: &mut Map<String, Value>, head: Option<AstNode>) {
    let mut parsed = algorithm_head_json(arena, head);
    apply(m, &mut parsed.decls);
    put_list(m, "declaration_order", parsed.decls.order);
    put_list(m, "constants", parsed.constants);
    put_list(m, "variables", parsed.variables);
}

fn wrapped_id_text(arena: &AstArena, host: &AstNode, key: &str) -> Option<String> {
    hash_get(arena, host, key).and_then(|v| nested_text(arena, &v))
}

/// Overwrite every SimpleReference's `source_offset` inside a built
/// value with `offset` — the ruby outermost-attach semantic, where the
/// builder chain re-attaches nodes over the outermost capture so inner
/// references carry the capture's start (rs#567 family 2).
fn stamp_reference_offsets(value: &mut serde_json::Value, offset: u32) {
    match value {
        serde_json::Value::Object(map) => {
            let is_reference = map
                .get("_class")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|c| c.contains("References::"));
            if is_reference {
                map.insert(
                    "source_offset".into(),
                    serde_json::Value::from(u64::from(offset)),
                );
            }
            for child in map.values_mut() {
                stamp_reference_offsets(child, offset);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                stamp_reference_offsets(item, offset);
            }
        }
        _ => {}
    }
}
