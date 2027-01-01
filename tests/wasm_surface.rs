//! The wasm surface's plain JSON functions (expressir#620's tier
//! contract): the same operations the wasm-bindgen wrappers export
//! run natively here — schema parse, remark attach, format, check,
//! and the Part 21 population — so a regression in the wire behavior
//! is caught without a wasm toolchain.

use expressir::wasm;

const SCHEMA: &str = "SCHEMA demo;\nENTITY e;\n  a : STRING;\n  (*\"demo.e\" the note *)\nEND_ENTITY;\nEND_SCHEMA;\n";
const POPULATION: &str = "ISO-10303-21;\nHEADER;\nFILE_NAME('x');\nENDSEC;\nDATA;\n#1=E('v');\nENDSEC;\nEND-ISO-10303-21;\n";

#[test]
fn schema_parse_inventories_declarations() {
    let json = wasm::parse_schema_json(SCHEMA.to_string()).expect("schema parse");
    assert!(json.contains("\"name\":\"demo\""), "schemas: {json}");
    assert!(json.contains("\"a\""), "attributes: {json}");
}

#[test]
fn wire_schema_matches_the_c_abi_shape() {
    let json = wasm::wire_schema_json(SCHEMA.to_string()).expect("wire parse");
    assert!(
        json.contains("\"_class\":\"Expressir::Model::ExpFile\""),
        "model wire: {json}"
    );
}

#[test]
fn attach_format_check_round_trip() {
    // The model-hash wire — what attach/format/check consume — comes
    // from the wire_schema op (the C ABI's expr_parse_schema shape).
    let wire_json = wasm::wire_schema_json(SCHEMA.to_string()).expect("wire parse");

    let attached =
        wasm::attach_remarks_json(wire_json.clone(), SCHEMA.to_string(), false).expect("attach");
    assert!(attached.contains("the note"), "attached: {attached}");

    let text = wasm::format_json(attached.clone(), false).expect("format");
    assert!(text.contains("SCHEMA demo;"), "format: {text}");
    let stripped = wasm::format_json(attached, true).expect("format stripped");
    assert!(stripped.contains("END_ENTITY;"), "stripped: {stripped}");

    let findings = wasm::check_json(wire_json, None).expect("check");
    assert!(findings.starts_with('['), "findings: {findings}");
}

#[test]
fn resolve_fills_cross_schema_base_paths() {
    const TWO_SCHEMAS: &str = "SCHEMA base;\nENTITY base_entity;\nEND_ENTITY;\nEND_SCHEMA;\nSCHEMA user_schema;\nUSE FROM base;\nENTITY user_entity SUBTYPE OF (base_entity);\nEND_ENTITY;\nEND_SCHEMA;\n";
    let wire_json = wasm::wire_schema_json(TWO_SCHEMAS.to_string()).expect("wire parse");
    let resolved = wasm::resolve_json(wire_json).expect("resolve");
    assert!(
        resolved.contains("\"base_path\":\"source.exp.base.base_entity\""),
        "resolved: {resolved}"
    );
}

#[test]
fn round_trip_population_emits_canonical_text() {
    let src = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('DEMO'));\nENDSEC;\nDATA;\n#1=E('v');\nENDSEC;\nEND-ISO-10303-21;\n";
    let text = wasm::round_trip_population_json(src.to_string()).expect("round trip");
    assert!(text.contains("#1=E('v');"), "{text}");
}

#[test]
fn population_parse_and_validate() {
    let json = wasm::parse_population_json(POPULATION.to_string()).expect("population");
    assert!(json.contains("E"), "population: {json}");
    let verdict = wasm::validate_population_json("[\"E\"]".to_string(), POPULATION.to_string())
        .expect("validate");
    assert!(verdict.contains("\"valid\""), "verdict: {verdict}");
}

#[test]
fn p21_tooling_surfaces() {
    let src = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('DEMO'));\nENDSEC;\nDATA;\n#1=E('v');\nENDSEC;\nEND-ISO-10303-21;\n".to_string();
    let wire = wasm::population_wire_json(src.clone()).expect("population wire");
    assert!(wire.contains("\"E\""), "{wire}");

    let diff = wasm::diff_population_json(src.clone(), src).expect("diff");
    assert!(diff.contains("\"added\":[]"), "{diff}");
}

#[test]
fn coverage_surface_classifies_entities() {
    let attached = wasm::attach_remarks_json(
        wasm::wire_schema_json(SCHEMA.to_string()).expect("wire parse"),
        SCHEMA.to_string(),
        false,
    )
    .expect("attach");
    let report = wasm::coverage_json(attached, "[]".to_string()).expect("coverage");
    assert!(report.contains("\"e\""), "rows: {report}");
    assert!(report.contains("\"documented\""), "rows: {report}");
}

#[test]
fn writer_and_symbol_surfaces() {
    let wire = wasm::wire_schema_json(SCHEMA.to_string()).expect("wire parse");

    let xsd = wasm::xsd_xml_json(wire.clone()).expect("xsd");
    assert!(xsd.starts_with("<xs:schema"), "{xsd}");

    let uos = wasm::uos_xml_json(
        "{\"instances\":{}}".to_string(),
        wire,
        "{\"id\":\"uos01\",\"target_namespace\":\"urn:t\",\"prefix\":\"t\"}".to_string(),
    )
    .expect("uos");
    assert!(uos.contains("<t:uos"), "{uos}");

    let symbols = wasm::lsp_symbols_json(SCHEMA.to_string()).expect("symbols");
    assert!(symbols.contains("\"kind\":"), "{symbols}");

    let inventory = wasm::lsp_inventory_json(SCHEMA.to_string()).expect("inventory");
    assert!(inventory.contains("\"declarations\""), "{inventory}");

    let edits = wasm::lsp_rename_edits_json(SCHEMA.to_string(), "document.exp.demo.e".to_string())
        .expect("edits");
    assert!(edits.contains("sel_start"), "{edits}");
}

#[test]
fn xref_renders_the_eengine_report() {
    let report = wasm::xref_json(SCHEMA.to_string(), POPULATION.to_string()).expect("xref");
    assert!(report.contains("/* Schemata: DEMO */"), "report: {report}");
    assert!(report.contains("    E.a: 'v'\n"), "report: {report}");
}

#[test]
fn concat_schema_falls_back_to_the_wire_carried_source() {
    let arm = "SCHEMA arm;\n  ENTITY a;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let mim = "SCHEMA mim;\n  USE FROM arm;\nEND_SCHEMA;\n";
    let arm_wire: serde_json::Value =
        serde_json::from_str(&wasm::wire_schema_json(arm.to_string()).expect("arm wire"))
            .expect("arm json");
    let mim_wire: serde_json::Value =
        serde_json::from_str(&wasm::wire_schema_json(mim.to_string()).expect("mim wire"))
            .expect("mim json");
    let mut arm_schema = arm_wire["schemas"][0].clone();
    let mut mim_schema = mim_wire["schemas"][0].clone();
    for schema in [&mut arm_schema, &mut mim_schema] {
        let source = schema["source"]
            .as_str()
            .expect("the parse wire carries the schema source");
        assert!(source.starts_with("SCHEMA"), "source: {source}");
        // Without a readable file (wasm32 has no host filesystem), the
        // artifact writer embeds the wire-carried source.
        schema
            .as_object_mut()
            .expect("schema object")
            .remove("file");
    }
    let repository = serde_json::json!({ "schemas": [mim_schema, arm_schema] });
    let out = wasm::concat_schema_json(repository.to_string(), "mim".to_string()).expect("concat");
    let out: serde_json::Value = serde_json::from_str(&out).expect("result json");
    assert_eq!(out["ids"], serde_json::json!(["arm", "mim"]), "{out}");
    let artifact = out["artifact"].as_str().expect("artifact");
    assert!(artifact.contains("SCHEMA arm;"), "{artifact}");
    assert!(artifact.contains("SCHEMA mim;"), "{artifact}");
    assert!(artifact.contains("ENTITY a;"), "{artifact}");
}

/// The first schema node of `source` as JSON — what the schema-taking
/// expansion entries consume.
fn schema_node_json(source: &str) -> String {
    let wire = wasm::wire_schema_json(source.to_string()).expect("wire parse");
    let wire: serde_json::Value = serde_json::from_str(&wire).expect("wire json");
    wire["schemas"][0].to_string()
}

#[test]
fn scan_remarks_surface() {
    let source = "SCHEMA demo;\n  (*\"demo.e\" the note *)\nEND_SCHEMA;\n";
    let json = wasm::scan_remarks_json(source.to_string(), false).expect("remarks");
    let rows: serde_json::Value = serde_json::from_str(&json).expect("remark rows");
    assert_eq!(rows[0]["format"], "embedded", "{json}");
    assert_eq!(rows[0]["tag"], "demo.e", "{json}");
    assert_eq!(rows[0]["text"], "the note", "{json}");
    assert_eq!(
        json,
        serde_json::to_string(&expressir::remark::scan_with(source, false)).unwrap()
    );
    let annotated = "SCHEMA demo;\n  --- a schema annotation\nEND_SCHEMA;\n";
    let rows: serde_json::Value =
        serde_json::from_str(&wasm::scan_remarks_json(annotated.to_string(), true).unwrap())
            .expect("annotation rows");
    assert_eq!(rows[0]["format"], "tail_annotation", "{rows}");
}

#[test]
fn p28_reader_surfaces() {
    let schema = schema_node_json(
        "SCHEMA demo;\n  ENTITY thing;\n    label : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );
    let uos = "<ep:uos id=\"uos01\" express=\"demo\" xmlns:ep=\"URN:demo\">\
<ep:thing id=\"id1\"><Label>gadget</Label></ep:thing>\
</ep:uos>";
    let json = wasm::uos_parse_json(uos.to_string(), schema.clone()).expect("uos parse");
    assert_eq!(json, expressir::p28::uos_parse_json(uos, &schema).unwrap());
    let value: serde_json::Value = serde_json::from_str(&json).expect("population json");
    assert_eq!(value["instances"][0]["id"], 1, "{json}");
    assert_eq!(
        value["instances"][0]["records"][0]["keyword"], "THING",
        "{json}"
    );
    assert_eq!(
        value["instances"][0]["records"][0]["params"][0], "gadget",
        "{json}"
    );
    assert!(wasm::uos_parse_json("<wrong_root/>".to_string(), schema).is_err());

    let document = "<iso_10303_28>\
<express id=\"x1\" schema_name=\"demo\">SCHEMA demo; ENTITY thing; label : STRING; END_ENTITY; END_SCHEMA;</express>\
<uos schema=\"x1\"><thing id=\"id1\"><Label>gadget</Label></thing></uos>\
</iso_10303_28>";
    let json = wasm::document_parse_json(document.to_string()).expect("document parse");
    assert_eq!(json, expressir::p28::document_parse_json(document).unwrap());
    let value: serde_json::Value = serde_json::from_str(&json).expect("document json");
    assert_eq!(value["express"][0]["id"], "x1", "{json}");
    assert_eq!(value["express"][0]["schema_name"], "demo", "{json}");
    assert_eq!(
        value["units"]["x1"]["instances"][0]["records"][0]["keyword"], "THING",
        "{json}"
    );
    assert!(wasm::document_parse_json("<wrong_root/>".to_string()).is_err());
}

#[test]
fn interop_surfaces() {
    let source = "SCHEMA demo;\n  TYPE color = ENUMERATION OF (red, green);\n  END_TYPE;\n  ENTITY thing;\n    label : STRING;\n    tint : color;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let schema = schema_node_json(source);

    let json_schema = wasm::json_schema_json(schema.clone()).expect("json schema");
    assert_eq!(
        json_schema,
        expressir::interop::json_schema_json(&schema).unwrap()
    );
    let value: serde_json::Value = serde_json::from_str(&json_schema).expect("json schema");
    assert_eq!(
        value["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert!(value["$defs"].get("thing").is_some(), "{json_schema}");
    assert!(wasm::json_schema_json("{not json".to_string()).is_err());

    let owl = wasm::owl_json(schema.clone(), None).expect("owl");
    assert_eq!(owl, expressir::interop::owl_json(&schema, "").unwrap());
    assert!(
        owl.contains("@prefix ex: <https://expressir.org/owl/demo#> ."),
        "{owl}"
    );
    assert!(owl.contains("ex:thing"), "{owl}");
    let owl_iri = wasm::owl_json(schema.clone(), Some("https://example.org/x#".to_string()))
        .expect("owl iri");
    assert_eq!(
        owl_iri,
        expressir::interop::owl_json(&schema, "https://example.org/x#").unwrap()
    );
    assert!(
        owl_iri.contains("@prefix ex: <https://example.org/x#> ."),
        "{owl_iri}"
    );
    assert!(wasm::owl_json("{not json".to_string(), None).is_err());

    let two = "SCHEMA base;\n  ENTITY b;\n  END_ENTITY;\nEND_SCHEMA;\nSCHEMA user_schema;\n  USE FROM base;\n  ENTITY u;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let wire = wasm::wire_schema_json(two.to_string()).expect("two-schema wire");
    let resolved = wasm::resolve_json(wire).expect("resolve");
    let dot = wasm::interface_dot_json(resolved.clone(), 1, None).expect("dot");
    assert_eq!(
        dot,
        expressir::interop::interface_dot_json(&resolved, 1, None).unwrap()
    );
    assert!(
        dot.contains(&format!("//    {}\n", env!("CARGO_PKG_VERSION"))),
        "{dot}"
    );
    assert!(dot.contains("edge [color=blue];"), "{dot}");
    assert!(dot.contains("edge [color=green];"), "{dot}");
    assert!(dot.contains("user_schema -> base"), "{dot}");
    let options = Some(
        r#"{"iface":"use","uf_color":"red","rf_color":"orange","depth":1,"prune":[],"version":"9.9.9"}"#
            .to_string(),
    );
    let dot_use = wasm::interface_dot_json(resolved.clone(), 1, options.clone()).expect("dot use");
    assert_eq!(
        dot_use,
        expressir::interop::interface_dot_json(&resolved, 1, options.as_deref()).unwrap()
    );
    assert!(dot_use.contains("//    9.9.9\n"), "{dot_use}");
    assert!(dot_use.contains("edge [color=red];"), "{dot_use}");
    assert!(!dot_use.contains("edge [color=orange];"), "{dot_use}");
    assert!(wasm::interface_dot_json(
        resolved.clone(),
        1,
        Some(r#"{"iface":"sideways"}"#.to_string())
    )
    .is_err());
    assert!(wasm::interface_dot_json(resolved, 1, Some("{".to_string())).is_err());
    assert!(wasm::interface_dot_json("not json".to_string(), 0, None).is_err());
}

#[test]
fn eval_surfaces() {
    let literal_expr = r#"{"_class":"Expressir::Model::Expressions::BinaryExpression","operator":"ADDITION","operand1":{"_class":"Expressir::Model::Literals::Integer","value":"3"},"operand2":{"_class":"Expressir::Model::Literals::Integer","value":"4"}}"#;
    let result = wasm::eval_expression_json(literal_expr.to_string(), "{}".to_string())
        .expect("eval expression");
    assert_eq!(result, "7");
    assert_eq!(
        result,
        expressir::eval::evaluate_json(literal_expr, "{}").unwrap()
    );
    let var_expr = r#"{"_class":"Expressir::Model::Expressions::BinaryExpression","operator":"ADDITION","operand1":{"_class":"Expressir::Model::References::SimpleReference","id":"x"},"operand2":{"_class":"Expressir::Model::Literals::Integer","value":"2"}}"#;
    assert_eq!(
        wasm::eval_expression_json(var_expr.to_string(), r#"{"x":5}"#.to_string()).unwrap(),
        "7"
    );
    assert!(wasm::eval_expression_json(var_expr.to_string(), "{}".to_string()).is_err());

    let schema = schema_node_json(
        "SCHEMA demo;\n  FUNCTION add(a : INTEGER; b : INTEGER) : INTEGER;\n    RETURN (a + b);\n  END_FUNCTION;\nEND_SCHEMA;\n",
    );
    let result = wasm::eval_call_json(schema.clone(), "add".to_string(), "[3,4]".to_string())
        .expect("eval call");
    assert_eq!(result, "7");
    assert_eq!(
        result,
        expressir::eval_interpreter::call_json(&schema, "add", "[3,4]").unwrap()
    );
    assert!(wasm::eval_call_json(schema, "mystery_fn".to_string(), "[1]".to_string()).is_err());

    let rules_schema = schema_node_json(
        "SCHEMA eval_rules_gate;\n  ENTITY base;\n    code : INTEGER;\n  END_ENTITY;\n  ENTITY node SUBTYPE OF (base);\n    label : STRING;\n  WHERE\n    named : label <> '';\n    check_code : code > 0;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );
    let population = r#"{"instances":[{"id":1,"records":[{"keyword":"NODE","params":[{"number":"5"},"a"]}]},{"id":2,"records":[{"keyword":"NODE","params":[{"number":"0"},""]}]}]}"#;
    let checked = wasm::eval_rules_check_json(rules_schema.clone(), population.to_string())
        .expect("rules check");
    assert_eq!(
        checked,
        expressir::eval_rules::check_json(&rules_schema, population).unwrap()
    );
    let value: serde_json::Value = serde_json::from_str(&checked).expect("rules result json");
    assert_eq!(
        value["results"].as_array().map(Vec::len),
        Some(4),
        "{checked}"
    );
    assert!(wasm::eval_rules_check_json(rules_schema, "{}".to_string()).is_err());

    let pop_schema = schema_node_json(
        "SCHEMA pop_demo;\n  ENTITY base ABSTRACT SUPERTYPE;\n    code : INTEGER;\n  END_ENTITY;\n  ENTITY material SUBTYPE OF (base);\n    UNIQUE u1 : code;\n    WHERE nonneg : code >= 0;\n  END_ENTITY;\n  ENTITY special SUBTYPE OF (material);\n  END_ENTITY;\n  ENTITY document SUBTYPE OF (base);\n    text : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );
    let duplicate = r#"{"instances":[{"id":1,"records":[{"keyword":"MATERIAL","params":[{"number":"9"}]}]},{"id":2,"records":[{"keyword":"SPECIAL","params":[{"number":"9"}]}]}]}"#;
    let findings = wasm::eval_population_check_json(pop_schema.clone(), duplicate.to_string())
        .expect("population check");
    assert_eq!(
        findings,
        expressir::eval_rules::population_check_json(&pop_schema, duplicate).unwrap()
    );
    let value: serde_json::Value = serde_json::from_str(&findings).expect("findings json");
    assert!(
        !value["findings"]
            .as_array()
            .expect("findings array")
            .is_empty(),
        "{findings}"
    );
    let clean =
        r#"{"instances":[{"id":1,"records":[{"keyword":"MATERIAL","params":[{"number":"5"}]}]}]}"#;
    let clean_findings = wasm::eval_population_check_json(pop_schema.clone(), clean.to_string())
        .expect("clean population check");
    let value: serde_json::Value = serde_json::from_str(&clean_findings).expect("findings json");
    assert!(
        value["findings"]
            .as_array()
            .expect("findings array")
            .is_empty(),
        "{clean_findings}"
    );
    assert!(wasm::eval_population_check_json(pop_schema, "not json".to_string()).is_err());

    let abs = wasm::eval_builtin_json("ABS".to_string(), "[-5]".to_string()).expect("builtin");
    assert_eq!(abs, "5");
    assert_eq!(
        abs,
        expressir::eval_builtins::call_builtin_json("ABS", "[-5]").unwrap()
    );
    assert_eq!(
        wasm::eval_builtin_json("ODD".to_string(), "[7]".to_string()).unwrap(),
        r#"{"logical":"TRUE"}"#
    );
    assert!(wasm::eval_builtin_json("NO_SUCH_BUILTIN".to_string(), "[1]".to_string()).is_err());
    assert!(wasm::eval_builtin_json("ABS".to_string(), "not json".to_string()).is_err());
}

#[test]
fn schema_compare_patch_surfaces() {
    let base = schema_node_json(
        "SCHEMA demo;\n  ENTITY part;\n    name : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );
    let revised = schema_node_json(
        "SCHEMA demo;\n  ENTITY part;\n    name : STRING;\n    code : INTEGER;\n  END_ENTITY;\n  ENTITY bundle;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );

    let deltas = wasm::schema_compare_json(base.clone(), revised.clone()).expect("compare");
    assert_eq!(
        deltas,
        expressir::schema_compare::compare_json(&base, &revised).unwrap()
    );
    let value: serde_json::Value = serde_json::from_str(&deltas).expect("deltas json");
    let ops: Vec<&str> = value["deltas"]
        .as_array()
        .expect("delta array")
        .iter()
        .filter_map(|delta| delta["op"].as_str())
        .collect();
    assert!(ops.contains(&"added"), "{deltas}");
    assert!(deltas.contains("\"bundle\""), "{deltas}");
    assert!(deltas.contains("\"code\""), "{deltas}");

    let patched = wasm::schema_patch_json(base.clone(), deltas.clone()).expect("patch");
    assert_eq!(
        patched,
        expressir::schema_compare::patch_json(&base, &deltas).unwrap()
    );
    let value: serde_json::Value = serde_json::from_str(&patched).expect("patched schema");
    let entities = value["entities"].as_array().expect("entities");
    assert!(
        entities.iter().any(|entity| entity["id"] == "bundle"),
        "{patched}"
    );
    let part = entities
        .iter()
        .find(|entity| entity["id"] == "part")
        .expect("part entity");
    assert!(
        part["attributes"]
            .as_array()
            .expect("attributes")
            .iter()
            .any(|attribute| attribute["id"] == "code"),
        "{patched}"
    );

    assert!(wasm::schema_compare_json("not json".to_string(), revised.clone()).is_err());
    assert!(wasm::schema_compare_json(base.clone(), "not json".to_string()).is_err());
    assert!(wasm::schema_patch_json("not json".to_string(), deltas.clone()).is_err());
    assert!(wasm::schema_patch_json(base, "not json".to_string()).is_err());
}

#[test]
fn format_with_options_surface() {
    const SOURCE: &str = "SCHEMA inline_probe;\nUSE FROM other_schema; -- ISO/TS 10303-1001\nENTITY point;\n  x : REAL; -- the abscissa\nEND_ENTITY;\nEND_SCHEMA;\n";
    let wire_json = wasm::wire_schema_json(SOURCE.to_string()).expect("wire parse");
    let attached = wasm::attach_remarks_json(wire_json, SOURCE.to_string(), false).expect("attach");
    let wire: serde_json::Value = serde_json::from_str(&attached).expect("attached json");

    // The flag pair mirrors formatter::format_with_keep.
    let plain = wasm::format_with_options_json(attached.clone(), true, true).expect("plain");
    assert_eq!(
        plain,
        expressir::formatter::format_with_keep(&wire, true, true)
    );
    assert!(plain.contains("-- ISO/TS 10303-1001"), "plain: {plain}");
    assert!(plain.contains("-- the abscissa"), "plain: {plain}");

    let stripped = wasm::format_with_options_json(attached.clone(), true, false).expect("stripped");
    assert_eq!(
        stripped,
        expressir::formatter::format_with_keep(&wire, true, false)
    );
    assert!(
        !stripped.contains("-- the abscissa"),
        "stripped: {stripped}"
    );
    assert_ne!(plain, stripped);
    // The existing format export is the keep_untagged_remarks = false call.
    assert_eq!(stripped, wasm::format_json(attached.clone(), true).unwrap());

    // With no_remarks off, the keep flag is inert and matches format.
    let with_remarks = wasm::format_with_options_json(attached.clone(), false, true).unwrap();
    assert_eq!(with_remarks, wasm::format_json(attached, false).unwrap());

    assert!(wasm::format_with_options_json("not json".to_string(), true, true).is_err());
}

#[test]
fn session_state_surface() {
    const SRC: &str = "SCHEMA demo;\n  ENTITY e;\n    a : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let mut session = wasm::SessionState::new(SRC.to_string()).expect("session new");
    assert_eq!(session.source(), SRC);

    // The initial wire is the wire_schema wire for the source.
    let wire = session.wire().expect("initial wire");
    let parse_wire = wasm::wire_schema_json(SRC.to_string()).expect("wire parse");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&wire).unwrap(),
        serde_json::from_str::<serde_json::Value>(&parse_wire).unwrap()
    );

    // Insert an attribute before END_ENTITY; the edited wire matches a
    // fresh parse of the edited source.
    let insert_at = SRC.find("  END_ENTITY;").unwrap();
    let result = session
        .apply_edit(insert_at, insert_at, "  b : INTEGER;\n".to_string())
        .expect("edit result");
    let value: serde_json::Value = serde_json::from_str(&result).expect("edit result json");
    assert_eq!(value["ok"], true, "{result}");
    let edited = format!("{}  b : INTEGER;\n{}", &SRC[..insert_at], &SRC[insert_at..]);
    assert_eq!(session.source(), edited);
    let edited_wire = session.wire().expect("edited wire");
    let fresh = wasm::wire_schema_json(edited.clone()).expect("fresh wire");
    let fresh_value: serde_json::Value = serde_json::from_str(&fresh).expect("fresh wire json");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&edited_wire).unwrap(),
        fresh_value
    );
    assert!(edited_wire.contains("\"b\""), "wire: {edited_wire}");

    // A broken edit reports ok=false with the error, and the session
    // holds no tree until a repair re-seeds from a full parse.
    let semi = edited.rfind(';').unwrap();
    let broken = session
        .apply_edit(semi, semi + 1, String::new())
        .expect("broken edit result");
    let value: serde_json::Value = serde_json::from_str(&broken).expect("broken result json");
    assert_eq!(value["ok"], false, "{broken}");
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| !error.is_empty()),
        "{broken}"
    );
    let error = session.wire().expect_err("failed edit leaves no tree");
    assert!(error.contains("no tree"), "{error}");

    let repaired = session
        .apply_edit(semi, semi, ";".to_string())
        .expect("repaired edit result");
    let value: serde_json::Value = serde_json::from_str(&repaired).expect("repaired result json");
    assert_eq!(value["ok"], true, "{repaired}");
    let repaired_wire = session.wire().expect("repaired wire");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&repaired_wire).unwrap(),
        fresh_value
    );

    // Shape errors leave the session untouched.
    let before = session.source().to_string();
    let error = session
        .apply_edit(0, 99_999, "x".to_string())
        .expect_err("out-of-bounds edit");
    assert!(error.contains("out of bounds"), "{error}");
    let error = session
        .apply_edit(4, 2, "x".to_string())
        .expect_err("reversed range edit");
    assert!(error.contains("out of bounds"), "{error}");
    assert_eq!(session.source(), before);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&session.wire().unwrap()).unwrap(),
        fresh_value
    );

    // A span that splits a UTF-8 character is rejected, not sliced.
    let multibyte = "SCHEMA demo;\n-- Příliš\nEND_SCHEMA;\n";
    let mut mb_session = wasm::SessionState::new(multibyte.to_string()).expect("multibyte session");
    let split = multibyte.find('ř').unwrap() + 1;
    let error = mb_session
        .apply_edit(split, split + 1, "x".to_string())
        .expect_err("mid-character span");
    assert!(error.contains("UTF-8"), "{error}");
    assert_eq!(mb_session.source(), multibyte);

    // New rejects unparsable sources.
    assert!(wasm::SessionState::new("not express at all".to_string()).is_err());
}

#[test]
fn shacl_and_jsonld_surfaces() {
    let wire = wasm::wire_schema_json(SCHEMA.to_string()).expect("wire parse");
    let turtle = wasm::shacl_json(wire.clone(), None, None, true).expect("shacl");
    assert!(
        turtle.contains("@prefix sh: <http://www.w3.org/ns/shacl#> ."),
        "{turtle}"
    );
    assert!(turtle.contains("ex:eShape a sh:NodeShape"), "{turtle}");
    let custom = wasm::shacl_json(
        wire.clone(),
        Some("https://example.org/x#".to_string()),
        Some("turtle".to_string()),
        true,
    )
    .expect("shacl custom base");
    assert!(
        custom.contains("@prefix ex: <https://example.org/x#> ."),
        "{custom}"
    );
    let jsonld = wasm::shacl_json(wire.clone(), None, Some("jsonld".to_string()), true)
        .expect("shacl jsonld");
    assert!(jsonld.contains("\"@graph\": ["), "{jsonld}");
    let compact = wasm::shacl_json(wire.clone(), None, Some("jsonld".to_string()), false)
        .expect("shacl compact");
    assert!(!compact.contains('\n'), "{compact}");
    let context = wasm::jsonld_json(wire.clone(), None, true).expect("jsonld");
    assert_eq!(
        context,
        expressir::interop::jsonld_context_json(&wire, "", true).unwrap()
    );
    assert!(context.contains("\"@vocab\""), "{context}");
    assert!(context.contains("\"a\": \"ex:a\""), "{context}");
    let custom_context = wasm::jsonld_json(
        wire.clone(),
        Some("https://example.org/x#".to_string()),
        false,
    )
    .expect("jsonld custom");
    assert!(
        custom_context.contains("\"@vocab\":\"https://example.org/x#\""),
        "{custom_context}"
    );
    let err = wasm::shacl_json(wire, None, Some("yaml".to_string()), true).unwrap_err();
    assert!(err.contains("unsupported format 'yaml'"), "{err}");
    assert!(wasm::shacl_json("{not json".to_string(), None, None, true).is_err());
    assert!(wasm::jsonld_json("{not json".to_string(), None, true).is_err());
}

fn expressg_fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/expressg/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read {path}: {err}"))
        .replace("\r\n", "\n")
}

#[test]
fn expressg_surfaces() {
    // The wasm surface exposes DIM emission only (no process execution
    // for the etassia renderer): entity, schema and page documents.
    let source = expressg_fixture("annex_j1.exp");
    let wire = wasm::wire_schema_json(source.clone()).expect("wire parse");
    let entity = wasm::expressg_entity_json(wire.clone(), None, None).expect("expressg entity");
    assert_eq!(
        format!("{entity}\n"),
        expressg_fixture("annex_j1.entity.json")
    );
    let no_title = wasm::expressg_entity_json(
        wire.clone(),
        None,
        Some(r#"{"title": false, "description": false}"#.to_string()),
    )
    .expect("expressg no title");
    let no_title_doc: serde_json::Value = serde_json::from_str(&no_title).expect("json");
    assert!(no_title_doc.get("title").is_none(), "{no_title}");
    let pages =
        wasm::expressg_pages_json(wire.clone(), None, Some(r#"{"max_nodes": 2}"#.to_string()))
            .expect("expressg pages");
    assert_eq!(
        format!("{pages}\n"),
        expressg_fixture("annex_j1.pages_max2.json")
    );
    let err = wasm::expressg_entity_json(wire.clone(), Some("nope".to_string()), None).unwrap_err();
    assert!(err.contains("no schema 'nope'"), "{err}");
    let err = wasm::expressg_pages_json(wire, None, Some(r#"{"plan": "magic"}"#.to_string()))
        .unwrap_err();
    assert!(err.contains("options json: plan"), "{err}");

    let example_source = expressg_fixture("j_example1.exp");
    let example_wire = wasm::wire_schema_json(example_source).expect("wire parse");
    let schema_doc = wasm::expressg_schema_json(example_wire, None, None).expect("expressg schema");
    assert_eq!(
        format!("{schema_doc}\n"),
        expressg_fixture("j_example1.schema.json")
    );

    // Explicit page plans read the attached `__expressg` remark items.
    let set_theory_source = expressg_fixture("set_theory_schema.exp");
    let set_theory_wire = wasm::wire_schema_json(set_theory_source.clone()).expect("wire");
    let attached =
        wasm::attach_remarks_json(set_theory_wire, set_theory_source, false).expect("attach");
    let remark_pages =
        wasm::expressg_pages_json(attached, None, None).expect("expressg remark pages");
    assert_eq!(
        format!("{remark_pages}\n"),
        expressg_fixture("set_theory.pages.json")
    );
}

#[test]
fn sarif_and_receipt_surfaces() {
    use serde_json::json;
    let source = "SCHEMA demo;\n  USE FROM missing_schema;\n  ENTITY e;\n    x : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let wire = wasm::wire_schema_json(source.to_string()).expect("wire parse");
    let options = json!({
        "tool_version": "9.9.9",
        "sources": { "source.exp": source },
    });
    let sarif =
        wasm::check_sarif_json(wire.clone(), None, Some(options.to_string()), None).expect("sarif");
    assert!(sarif.contains("\"version\": \"9.9.9\""), "{sarif}");
    assert!(
        sarif.contains("\"ruleId\": \"check_unresolved_ref\""),
        "{sarif}"
    );
    assert!(sarif.contains("\"startLine\": 1"), "{sarif}");
    let node_options = json!({
        "tool_version": "9.9.9",
        "sources": { "source.exp": source },
        "node_regions": true,
        "pretty": false,
    });
    let noded = wasm::check_sarif_json(wire.clone(), None, Some(node_options.to_string()), None)
        .expect("sarif nodes");
    assert!(!noded.contains('\n'), "{noded}");
    assert!(noded.contains("\"startLine\":2"), "{noded}");
    let findings = wasm::check_json(wire.clone(), None).expect("findings");
    let via_findings = wasm::check_sarif_json(
        wire.clone(),
        Some(findings),
        Some(options.to_string()),
        None,
    )
    .expect("sarif via findings");
    assert_eq!(sarif, via_findings);
    assert!(wasm::check_sarif_json("{not json".to_string(), None, None, None).is_err());

    // Canonical JSON / digest over the same surface.
    let canonical =
        wasm::receipt_canonical_json(r#"{"b":1,"a":2}"#.to_string()).expect("canonical");
    assert_eq!(canonical, r#"{"a":2,"b":1}"#);
    let digest = wasm::receipt_digest_json(canonical.clone()).expect("digest");
    assert_eq!(
        digest,
        expressir::compiled_set::sha256_hex(canonical.as_bytes())
    );
    assert!(wasm::receipt_canonical_json("{bad".to_string()).is_err());

    // Build, verify, sign and attach entirely through the wasm surface.
    let input = json!({
        "files": [{"path": "demo.exp", "source": source}],
        "tool_version": "9.9.9",
    });
    let receipt = wasm::receipt_build_json(input.to_string()).expect("receipt build");
    let receipt_value: serde_json::Value = serde_json::from_str(&receipt).unwrap();
    assert_eq!(receipt_value["findings"][0]["line"], 2);
    assert_eq!(receipt_value["findings"][0]["column"], 3);
    let bytes = wasm::receipt_signature_bytes_json(receipt.clone()).expect("sign bytes");
    assert_eq!(bytes, receipt);
    let signature =
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==";
    let signed = wasm::receipt_attach_signature_json(
        receipt.clone(),
        "ed25519".to_string(),
        signature.to_string(),
    )
    .expect("attach");
    let verify_options = json!({
        "files": [{"path": "demo.exp", "source": source}],
        "signature_valid": true,
    });
    let report = wasm::receipt_verify_json(signed.clone(), Some(verify_options.to_string()))
        .expect("verify");
    let report_value: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report_value["verified"], true, "{report}");
    assert_eq!(report_value["checks"]["signature"], "verified");
    let report = wasm::receipt_verify_json(signed, None).expect("verify no files");
    let report_value: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report_value["checks"]["files"][0]["status"], "missing");
    assert!(wasm::receipt_verify_json("{bad".to_string(), None).is_err());
}
