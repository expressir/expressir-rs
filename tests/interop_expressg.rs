//! EXPRESS-G DIM 0.2 emission parity (expressir#1092).
//!
//! The golden files under `tests/fixtures/expressg/` are the canonical
//! Ruby bytes (`Expressir::Interop::Expressg` over the same sources):
//! the ISO 10303-11 Annex J fixtures (`annex_j1`-`annex_j4`), the
//! j-example schema/entity fixtures (`j_example1`, `j_example2`), the
//! `set_theory_schema` `__expressg` page block, the construct-rich
//! inline schemas (constructed types, subtype constraints, rules,
//! redeclarations, indirect inverses, every simple data type), the
//! unloaded-interface schema-level diagram, the remark plans (schema
//! pages, anchor page references, duplicate local occurrences), the
//! lone-schema-node (no repository) documents, the title/description
//! options and the DIM structural validator messages.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/expressg")
}

/// Reads a fixture with LF line endings (the goldens are Ruby-generated
/// LF bytes; the Windows runners would otherwise check text files out
/// with CRLF). `.gitattributes` also marks the tree `-text`.
fn read_lf(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
        .replace("\r\n", "\n")
}

fn fixture(name: &str) -> String {
    read_lf(&fixture_dir().join(name))
}

/// Parses a fixture source into the model wire with the remarks
/// attached (the product pipeline the `__expressg` page plan reads).
fn wire_of(stem: &str) -> Value {
    let path = fixture_dir().join(format!("{stem}.exp"));
    let source = read_lf(&path);
    let tree = expressir::ParsedTree::parse(&source).expect("fixture parses");
    let mut wire = tree
        .to_model_json(&path.to_string_lossy())
        .expect("fixture wire");
    expressir::attach::attach_tagged_remarks(&mut wire, &source, false);
    expressir::attach::attach_untagged_remarks(&mut wire, &source, false);
    wire
}

/// Asserts the emitter output equals the Ruby golden bytes (the golden
/// carries the trailing newline).
fn assert_golden(actual: &str, golden_name: &str) {
    let expected = fixture(golden_name);
    assert_eq!(
        format!("{actual}\n"),
        expected,
        "{golden_name}: emitted bytes differ from the Ruby golden"
    );
}

fn entity(wire: &Value, schema: &str, options: Option<&str>) -> String {
    expressir::interop::expressg::entity_json(&wire.to_string(), schema, options)
        .unwrap_or_else(|err| panic!("entity_json failed: {err}"))
}

fn schema_level(wire: &Value, schema: &str, options: Option<&str>) -> String {
    expressir::interop::expressg::schema_json(&wire.to_string(), schema, options)
        .unwrap_or_else(|err| panic!("schema_json failed: {err}"))
}

fn pages(wire: &Value, schema: &str, options: Option<&str>) -> String {
    expressir::interop::expressg::pages_json(&wire.to_string(), schema, options)
        .unwrap_or_else(|err| panic!("pages_json failed: {err}"))
}

#[test]
fn entity_documents_match_the_ruby_goldens() {
    for stem in ["annex_j1", "annex_j2", "annex_j3", "annex_j4"] {
        let wire = wire_of(stem);
        assert_golden(&entity(&wire, "", None), &format!("{stem}.entity.json"));
    }
    let wire = wire_of("j_example1");
    assert_golden(&entity(&wire, "top", None), "j_example1.entity.json");
    // The wire with the cross-schema USE/REFERENCE interfaces renders the
    // selected schema against the sibling schemas (the CLI entry set).
    let wire = wire_of("set_theory_schema");
    assert_golden(&entity(&wire, "", None), "set_theory.entity.json");
}

#[test]
fn inline_entity_schemas_match_the_ruby_goldens() {
    for stem in [
        "features",
        "decl",
        "simples",
        "annex_d_branches",
        "annex_d_constraints",
    ] {
        let wire = wire_of(stem);
        assert_golden(&entity(&wire, "", None), &format!("{stem}.entity.json"));
    }
}

#[test]
fn annex_d_branch_groups_and_constraint_marks_match_the_ruby_audit() {
    // The Annex D supertype-expression and constraint-mark audit
    // (expressir#1113): one marker per ONEOF/AND branch group, ANDOR
    // unmarked, AND chains flattened, nested ONEOF groups each marked,
    // and `*` on every constrained formation (rule parameter entities,
    // qualified UNIQUE references, WHERE-referenced explicit, derived
    // and inverse attributes, WHERE-constrained types, UNIQUE
    // aggregates).
    fn edge_labels(document: &Value, id: &str) -> Vec<String> {
        let edge = document["graph"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .find(|edge| edge["id"] == id)
            .unwrap_or_else(|| panic!("missing edge {id}"));
        edge["labels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|label| label["text"].as_str().unwrap().to_string())
            .collect()
    }
    fn node_text(document: &Value, id: &str) -> Vec<String> {
        document["graph"]["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["id"] == id)
            .unwrap_or_else(|| panic!("missing node {id}"))["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|block| block["text"].as_str().unwrap().to_string())
            .collect()
    }

    let branches = wire_of("annex_d_branches");
    let document: Value = serde_json::from_str(&entity(&branches, "", None)).unwrap();
    for (id, expected) in [
        ("subtype-a-0", vec!["1"]),
        ("subtype-b-0", vec![]),
        ("subtype-c-0", vec!["1"]),
        ("subtype-d-0", vec![]),
        ("subtype-e-0", vec![]),
        ("subtype-p-0", vec!["&"]),
        ("subtype-q-0", vec![]),
        ("subtype-r-0", vec![]),
        ("subtype-x-0", vec!["1"]),
        ("subtype-y-0", vec!["1"]),
        ("subtype-z-0", vec![]),
    ] {
        assert_eq!(edge_labels(&document, id), expected, "{id}");
    }

    let constraints = wire_of("annex_d_constraints");
    let document: Value = serde_json::from_str(&entity(&constraints, "", None)).unwrap();
    assert_eq!(node_text(&document, "entity-free"), vec!["*free"]);
    assert_eq!(
        node_text(&document, "type-constrained"),
        vec!["*constrained"]
    );
    assert_eq!(edge_labels(&document, "attr-sub-a"), vec!["(RT) *a"]);
    assert_eq!(edge_labels(&document, "attr-sub-b"), vec!["*b"]);
    assert_eq!(edge_labels(&document, "attr-sub-c"), vec!["*c"]);
    assert_eq!(
        edge_labels(&document, "derived-sub-dval"),
        vec!["(DER) *dval"]
    );
    assert_eq!(
        edge_labels(&document, "attr-sub-children"),
        vec!["children S[0:?]", "(INV) *parents S[0:2]"]
    );
    assert_eq!(
        edge_labels(&document, "type-values_type-repr"),
        vec!["*A[1:3]"]
    );
}

#[test]
fn lone_schema_node_documents_match_the_ruby_goldens() {
    // A lone schema node wire (the Python/TS `parse_schema(...)["schemas"][0]`
    // form) has no ExpFile parent: no repository scope, matching the
    // Ruby `Schema.from_hash` hydration.
    let annex = wire_of("annex_j1");
    let lone = annex["schemas"][0].to_string();
    let rendered = expressir::interop::expressg::entity_json(&lone, "", None).expect("lone j1");
    assert_golden(&rendered, "lone_j1.entity.json");

    let example = wire_of("j_example1");
    let top = example["schemas"]
        .as_array()
        .unwrap()
        .iter()
        .find(|schema| schema["id"] == "top")
        .expect("top schema")
        .to_string();
    let rendered = expressir::interop::expressg::entity_json(&top, "", None).expect("lone top");
    assert_golden(&rendered, "lone_example1_top.entity.json");
    // The schema-level CLI entry set adds the interface targets that are
    // not loaded in the lone node's repository.
    let rendered =
        expressir::interop::expressg::schema_json(&top, "", None).expect("lone top schema");
    assert_golden(&rendered, "lone_example1_top.schema.json");
}

#[test]
fn entity_title_and_description_options_match_the_ruby_goldens() {
    let wire = wire_of("simples");
    assert_golden(
        &entity(&wire, "", Some(r#"{"title": false, "description": false}"#)),
        "simples.no_title.json",
    );
    assert_golden(
        &entity(
            &wire,
            "",
            Some(r#"{"title": "Custom title", "description": "Custom desc"}"#),
        ),
        "simples.custom_title.json",
    );
    // An explicit empty string is kept (Ruby truthiness), unlike false.
    let empty = entity(&wire, "", Some(r#"{"title": "", "description": null}"#));
    let document: Value = serde_json::from_str(&empty).unwrap();
    assert_eq!(document["title"], "");
    assert_eq!(
        document["description"],
        "EXPRESS-G entity level diagram of schema simples"
    );
}

#[test]
fn schema_documents_match_the_ruby_goldens() {
    let wire = wire_of("j_example1");
    assert_golden(&schema_level(&wire, "", None), "j_example1.schema.json");
    assert_golden(
        &schema_level(&wire, "geom", None),
        "j_example1.schema_geom.json",
    );
    assert_golden(
        &schema_level(&wire, "", Some(r#"{"title": false, "description": false}"#)),
        "j_example1.schema_no_text.json",
    );

    let wire = wire_of("j_example2");
    assert_golden(&schema_level(&wire, "", None), "j_example2.schema.json");

    // Interface targets that are not loaded in the wire become named
    // schema boxes with the interface lines still drawn.
    let wire = wire_of("schema_unloaded");
    assert_golden(&schema_level(&wire, "", None), "schema_unloaded.json");
    assert_golden(
        &schema_level(&wire, "", Some(r#"{"graph_id": "custom-graph"}"#)),
        "schema_unloaded.custom_graph.json",
    );
}

#[test]
fn pages_match_the_ruby_goldens() {
    let wire = wire_of("annex_j1");
    assert_golden(&pages(&wire, "", None), "annex_j1.pages_default.json");
    assert_golden(
        &pages(&wire, "", Some(r#"{"max_nodes": 2}"#)),
        "annex_j1.pages_max2.json",
    );
    assert_golden(
        &pages(
            &wire,
            "",
            Some(r#"{"max_nodes": 2, "include_schema_level": true}"#),
        ),
        "annex_j1.pages_max2_schema.json",
    );

    // The explicit plan reads the schema's `__expressg` remark blocks
    // (default plan selection), including the svgmap hotspot links.
    let wire = wire_of("set_theory_schema");
    assert_golden(&pages(&wire, "", None), "set_theory.pages.json");

    let wire = wire_of("remark_app");
    assert_golden(&pages(&wire, "app", None), "pages_schema_remarks.json");

    let wire = wire_of("anchors");
    assert_golden(&pages(&wire, "", None), "pages_anchors.json");

    let wire = wire_of("duplicate");
    assert_golden(&pages(&wire, "", None), "pages_duplicate_local.json");
}

#[test]
fn pages_plan_option_overrides_the_default_selection() {
    let wire = wire_of("set_theory_schema");
    // "auto" ignores the schema's remark blocks.
    let auto: Value = serde_json::from_str(&pages(&wire, "", Some(r#"{"plan": "auto"}"#))).unwrap();
    let documents = auto.as_array().expect("page array");
    assert_eq!(documents.len(), 1);
    assert!(documents[0]["graph"]["id"]
        .as_str()
        .unwrap()
        .ends_with("-page-1"));
    // "remarks" on a schema without remarks yields no pages.
    let plain = wire_of("annex_j1");
    let remarks: Value =
        serde_json::from_str(&pages(&plain, "", Some(r#"{"plan": "remarks"}"#))).unwrap();
    assert_eq!(remarks.as_array().unwrap().len(), 0);
}

#[test]
fn dim_validation_accepts_every_golden_and_matches_ruby_errors() {
    let mut checked = 0usize;
    for entry in fs::read_dir(fixture_dir()).expect("fixture dir") {
        let path = entry.expect("dir entry").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".json")
            || name == "dim_errors_broken.json"
            || name == "dim_broken_document.json"
        {
            continue;
        }
        let text = read_lf(&path);
        let document: Value = serde_json::from_str(&text).expect("golden parses");
        if document.is_array() {
            for page in document.as_array().unwrap() {
                let errors = expressir::interop::expressg::dim::errors(page);
                assert!(errors.is_empty(), "{name}: {errors:?}");
                checked += 1;
            }
        } else {
            assert!(document.get("dim").is_some(), "{name}: not a DIM document");
            let errors = expressir::interop::expressg::dim::errors(&document);
            assert!(errors.is_empty(), "{name}: {errors:?}");
            checked += 1;
        }
    }
    assert!(
        checked >= 20,
        "expected the golden documents, checked {checked}"
    );

    let broken: Value = serde_json::from_str(&fixture("dim_broken_document.json")).unwrap();
    let expected: Vec<String> =
        serde_json::from_str(&fixture("dim_errors_broken.json")).expect("expected error list");
    assert_eq!(
        expressir::interop::expressg::dim::errors(&broken),
        expected,
        "DIM validator messages differ from the Ruby `Dim.errors`"
    );
}

#[test]
fn errors_cover_bad_wires_options_and_schema_selection() {
    let wire = wire_of("annex_j1");
    let json = wire.to_string();
    let err = expressir::interop::expressg::entity_json("{not json", "", None).unwrap_err();
    assert!(err.starts_with("wire json:"), "{err}");
    let err = expressir::interop::expressg::entity_json("[]", "", None).unwrap_err();
    assert_eq!(err, "wire json: expected a schema or ExpFile object");
    let err =
        expressir::interop::expressg::entity_json(r#"{"schemas": []}"#, "", None).unwrap_err();
    assert_eq!(err, "no schema in the wire");
    let err = expressir::interop::expressg::entity_json(&json, "nope", None).unwrap_err();
    assert_eq!(err, "no schema 'nope' in the wire");
    let err = expressir::interop::expressg::schema_json(&json, "nope", None).unwrap_err();
    assert_eq!(err, "no schema 'nope' in the wire");
    let err = expressir::interop::expressg::schema_json("[]", "", None).unwrap_err();
    assert_eq!(err, "wire json: expected a schema or ExpFile object");

    for bad in ["{not json", "[]", r#""text""#] {
        let err = expressir::interop::expressg::entity_json(&json, "", Some(bad)).unwrap_err();
        assert!(err.starts_with("options json:"), "{bad}: {err}");
    }
    let err =
        expressir::interop::expressg::entity_json(&json, "", Some(r#"{"title": 5}"#)).unwrap_err();
    assert_eq!(err, "options json: title must be a string, false or null");
    let err = expressir::interop::expressg::schema_json(&json, "", Some(r#"{"graph_id": 5}"#))
        .unwrap_err();
    assert_eq!(err, "options json: graph_id must be a string or null");
    let err = expressir::interop::expressg::pages_json(&json, "", Some(r#"{"max_nodes": -1}"#))
        .unwrap_err();
    assert_eq!(err, "options json: max_nodes must be a positive integer");
    let err = expressir::interop::expressg::pages_json(
        &json,
        "",
        Some(r#"{"include_schema_level": "yes"}"#),
    )
    .unwrap_err();
    assert_eq!(err, "options json: include_schema_level must be a boolean");
    let err = expressir::interop::expressg::pages_json(&json, "", Some(r#"{"plan": "magic"}"#))
        .unwrap_err();
    assert_eq!(err, "options json: plan must be \"auto\" or \"remarks\"");
    // A positive option set round-trips.
    let wire = wire_of("annex_j1");
    let out = pages(&wire, "", Some(r#"{"max_nodes": 2}"#));
    assert!(out.starts_with('['), "{out}");
}
