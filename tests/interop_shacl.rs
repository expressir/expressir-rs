//! SHACL 1.0 and JSON-LD export parity (expressir#1093).
//!
//! The golden files under `tests/fixtures/shacl/` are the canonical
//! Ruby bytes (`Expressir::Interop::Shacl` and
//! `Expressir::Interop::JsonLd` over the same sources): the default and
//! explicit base IRI, the pretty and compact JSON serializations, the
//! shapes graph in Turtle and JSON-LD, and the `@context` document. The
//! fixtures cover the 2027 vertical-profile schemas (`battery_passport`
//! for DPP/ESPR, `managed_model_sample` for AP242, `ifc_sample` for
//! IFC), the Annex H geometry schema, a construct-rich schema (based-on
//! enumerations, nested selects, defined types, nested aggregates,
//! bounds, inverse and derived attributes, abstract supertypes) and a
//! cross-schema `USE`/`REFERENCE FROM` pair (interface resolution).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

const CUSTOM_BASE: &str = "https://example.org/x#";

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shacl")
}

/// Reads a fixture with LF line endings. The golden outputs are
/// Ruby-generated strings (LF), so a CRLF checkout (the Windows
/// runners check text files out with CRLF endings) must not make
/// the byte comparisons fail; `.gitattributes` also marks the fixture
/// tree `-text` so the checkout stays LF.
fn read_lf(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
        .replace("\r\n", "\n")
}

fn fixture(name: &str) -> String {
    read_lf(&fixture_dir().join(name))
}

fn wire_of(stem: &str) -> Value {
    let path = fixture_dir().join(format!("{stem}.exp"));
    let source = read_lf(&path);
    let tree = expressir::ParsedTree::parse(&source).expect("fixture parses");
    tree.to_model_json(&path.to_string_lossy())
        .expect("fixture wire")
}

fn golden(stem: &str, suffix: &str) -> String {
    fixture(&format!("{stem}.{suffix}"))
}

const FIXTURES: &[&str] = &[
    "annex_h_schema",
    "battery_passport",
    "constructs",
    "cross_schema_use",
    "ifc_sample",
    "managed_model_sample",
];

#[test]
fn turtle_matches_the_ruby_goldens_for_default_and_explicit_base_iri() {
    for stem in FIXTURES {
        let wire = wire_of(stem).to_string();
        let default =
            expressir::interop::shacl_export_json(&wire, "", "turtle", true).expect("shacl turtle");
        assert_eq!(
            default,
            golden(stem, "turtle"),
            "{stem}: default-base SHACL Turtle differs from the Ruby golden"
        );
        let custom = expressir::interop::shacl_export_json(&wire, CUSTOM_BASE, "turtle", true)
            .expect("shacl turtle custom base");
        assert_eq!(
            custom,
            golden(stem, "custom.turtle"),
            "{stem}: custom-base SHACL Turtle differs from the Ruby golden"
        );
        // The direct entry and the format selector agree; an empty or
        // case-folded format name selects Turtle.
        assert_eq!(
            expressir::interop::shacl_json(&wire, CUSTOM_BASE).unwrap(),
            custom
        );
        assert_eq!(
            expressir::interop::shacl_export_json(&wire, CUSTOM_BASE, "", true).unwrap(),
            custom
        );
        assert_eq!(
            expressir::interop::shacl_export_json(&wire, CUSTOM_BASE, "TURTLE", true).unwrap(),
            custom
        );
    }
}

#[test]
fn jsonld_shapes_match_the_ruby_goldens_for_pretty_and_compact() {
    for stem in FIXTURES {
        let wire = wire_of(stem).to_string();
        let default =
            expressir::interop::shacl_export_json(&wire, "", "jsonld", true).expect("shacl jsonld");
        assert_eq!(
            default,
            golden(stem, "jsonld"),
            "{stem}: default-base SHACL JSON-LD differs from the Ruby golden"
        );
        let custom = expressir::interop::shacl_export_json(&wire, CUSTOM_BASE, "jsonld", true)
            .expect("shacl jsonld custom base");
        assert_eq!(
            custom,
            golden(stem, "custom.jsonld"),
            "{stem}: custom-base SHACL JSON-LD differs from the Ruby golden"
        );
        let compact = expressir::interop::shacl_export_json(&wire, CUSTOM_BASE, "jsonld", false)
            .expect("shacl jsonld compact");
        assert_eq!(
            compact,
            golden(stem, "custom.compact.jsonld"),
            "{stem}: compact SHACL JSON-LD differs from the Ruby golden"
        );
        assert!(!compact.contains('\n'), "{stem}: compact JSON has newlines");
        assert_eq!(
            expressir::interop::shacl_jsonld_json(&wire, CUSTOM_BASE, true).unwrap(),
            custom
        );
        assert_eq!(
            expressir::interop::shacl_export_json(&wire, CUSTOM_BASE, "JsonLd", true).unwrap(),
            custom
        );
        // The pretty and compact spellings are the same JSON structure.
        assert_eq!(
            serde_json::from_str::<Value>(&custom).unwrap(),
            serde_json::from_str::<Value>(&compact).unwrap()
        );
    }
}

#[test]
fn jsonld_context_matches_the_ruby_goldens_and_contract() {
    for stem in FIXTURES {
        let wire = wire_of(stem).to_string();
        let default = expressir::interop::shacl_export_json(&wire, "", "context", true)
            .expect("jsonld context");
        assert_eq!(
            default,
            golden(stem, "context.json"),
            "{stem}: default-base JSON-LD context differs from the Ruby golden"
        );
        let custom = expressir::interop::shacl_export_json(&wire, CUSTOM_BASE, "context", true)
            .expect("jsonld context custom base");
        assert_eq!(
            custom,
            golden(stem, "custom.context.json"),
            "{stem}: custom-base JSON-LD context differs from the Ruby golden"
        );
        let compact = expressir::interop::shacl_export_json(&wire, CUSTOM_BASE, "context", false)
            .expect("jsonld context compact");
        assert_eq!(
            compact,
            golden(stem, "custom.context.compact.json"),
            "{stem}: compact JSON-LD context differs from the Ruby golden"
        );
        assert_eq!(
            expressir::interop::jsonld_context_json(&wire, CUSTOM_BASE, true).unwrap(),
            custom
        );
        let document: Value = serde_json::from_str(&custom).expect("valid JSON");
        let context = document["@context"].as_object().expect("@context object");
        assert_eq!(context["@vocab"], json!(CUSTOM_BASE), "{stem}");
        assert_eq!(context["ex"], json!(CUSTOM_BASE), "{stem}");
        assert_eq!(context["owl"], json!("http://www.w3.org/2002/07/owl#"));
    }
}

#[test]
fn single_schema_node_and_full_expfile_wire_agree_without_interfaces() {
    for stem in FIXTURES {
        if *stem == "cross_schema_use" {
            continue;
        }
        let wire = wire_of(stem);
        let schema = wire["schemas"][0].to_string();
        assert_eq!(
            expressir::interop::shacl_json(&schema, "").unwrap(),
            golden(stem, "turtle"),
            "{stem}: single-schema Turtle differs from the Ruby golden"
        );
        assert_eq!(
            expressir::interop::shacl_jsonld_json(&schema, "", true).unwrap(),
            golden(stem, "jsonld"),
            "{stem}: single-schema JSON-LD differs from the Ruby golden"
        );
        assert_eq!(
            expressir::interop::jsonld_context_json(&schema, "", true).unwrap(),
            golden(stem, "context.json"),
            "{stem}: single-schema context differs from the Ruby golden"
        );
    }
}

#[test]
fn full_wire_resolves_use_and_reference_from_interfaces() {
    let wire = wire_of("cross_schema_use").to_string();
    let turtle =
        expressir::interop::shacl_export_json(&wire, "", "turtle", true).expect("cross turtle");
    assert_eq!(turtle, golden("cross_schema_use", "turtle"));
    assert!(turtle.contains("sh:path ex:length ;\n        sh:datatype xsd:double"));
    assert!(turtle.contains("sh:path ex:label ;\n        sh:datatype xsd:string"));

    // A lone schema node has no sibling schemas to resolve against, so
    // the imported types fall back to the class constraint (the ruby
    // behaviour with no parent ExpFile).
    let schema = wire_of("cross_schema_use")["schemas"][0].to_string();
    let lone = expressir::interop::shacl_json(&schema, "").expect("lone turtle");
    assert!(lone.contains("sh:path ex:length ;\n        sh:class ex:measure"));
    assert!(lone.contains("sh:path ex:label ;\n        sh:class ex:renamed_unit"));
}

#[test]
fn jsonld_context_keeps_reserved_terms_and_sorted_unique_terms() {
    let schema = json!({
        "id": "reserved",
        "entities": [
            {"_class": "Expressir::Model::Declarations::Entity", "id": "ex"},
            {"_class": "Expressir::Model::Declarations::Entity", "id": "sh"},
            {"_class": "Expressir::Model::Declarations::Entity", "id": "@id"},
            {"_class": "Expressir::Model::Declarations::Entity", "id": "widget",
             "attributes": [
                {"_class": "Expressir::Model::Declarations::Attribute", "id": "name"}
             ]}
        ],
        "types": [
            {"_class": "Expressir::Model::Declarations::Type", "id": "colour",
             "underlying_type": {
                "_class": "Expressir::Model::DataTypes::Enumeration",
                "items": [
                    {"_class": "Expressir::Model::Declarations::EnumerationItem", "id": "red"}
                ]
             }}
        ]
    });
    let text = expressir::interop::jsonld_context_json(&schema.to_string(), "", true).unwrap();
    let document: Value = serde_json::from_str(&text).unwrap();
    let context = document["@context"].as_object().unwrap();
    assert_eq!(
        context["ex"],
        json!("https://expressir.org/owl/reserved#"),
        "the ex prefix is not shadowed"
    );
    assert_eq!(context["sh"], json!("http://www.w3.org/ns/shacl#"));
    assert!(!context.contains_key("@id"), "@keywords are skipped");
    assert_eq!(context["widget"], json!("ex:widget"));
    assert_eq!(context["name"], json!("ex:name"));
    assert_eq!(context["colour"], json!("ex:colour"));
    assert_eq!(context["red"], json!("ex:red"));
    let keys: Vec<&String> = context.keys().collect();
    let terms = &keys[7..];
    let mut sorted: Vec<&String> = terms.to_vec();
    sorted.sort();
    assert_eq!(
        terms,
        sorted.as_slice(),
        "terms are sorted after the fixed prefix block"
    );
}

#[test]
fn empty_schema_emits_the_prefix_block_and_empty_graph() {
    let schema = json!({"id": "empty", "entities": [], "types": []});
    let turtle = expressir::interop::shacl_json(&schema.to_string(), "").unwrap();
    assert_eq!(
        turtle,
        "@prefix ex: <https://expressir.org/owl/empty#> .\n\
         @prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n\
         @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
         @prefix sh: <http://www.w3.org/ns/shacl#> .\n\
         @prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n"
    );
    let document: Value = serde_json::from_str(
        &expressir::interop::shacl_jsonld_json(&schema.to_string(), "", true).unwrap(),
    )
    .unwrap();
    assert_eq!(document["@graph"], json!([]));
}

#[test]
fn errors_cover_bad_json_bad_format_and_missing_schemas() {
    let wire = wire_of("managed_model_sample").to_string();
    let error = expressir::interop::shacl_export_json(&wire, "", "yaml", true).unwrap_err();
    assert_eq!(
        error,
        "unsupported format 'yaml' (expected: turtle, jsonld, context)"
    );
    let error = expressir::interop::shacl_jsonld_json("{not json", "", true).unwrap_err();
    assert!(error.starts_with("schema json:"), "{error}");
    let error = expressir::interop::jsonld_context_json("{not json", "", true).unwrap_err();
    assert!(error.starts_with("schema json:"), "{error}");
    let error = expressir::interop::shacl_json("{\"schemas\": []}", "").unwrap_err();
    assert_eq!(error, "no schema in the wire");
    let error = expressir::interop::shacl_json("[]", "").unwrap_err();
    assert!(error.contains("schema object"), "{error}");
    let error = expressir::interop::shacl_json("null", "").unwrap_err();
    assert!(error.contains("schema object"), "{error}");
}
