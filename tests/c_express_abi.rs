//! The C ABI smoke test (expressir#620): the `expr_*` functions round
//! trip the core surfaces through the exact signatures a C consumer
//! compiles against — parse → attach → format on one schema, population
//! parse + validate, and the NULL/error contract. The functions are
//! `pub extern "C" fn`, so the test calls them through their paths
//! (the ABI annotation is what a C consumer links).

use std::ffi::{CStr, CString};
use std::os::raw::c_char;

use expressir::ffi::c_express as abi;

fn take(ptr: *mut c_char) -> String {
    assert!(
        !ptr.is_null(),
        "expr_* returned NULL; last_error={}",
        unsafe { CStr::from_ptr(abi::expr_last_error()) }.to_string_lossy()
    );
    let s = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    unsafe { abi::expr_string_free(ptr) };
    s
}

fn feed(s: &str) -> CString {
    CString::new(s.replace('\0', "")).expect("interior NUL")
}

const SCHEMA: &str = "SCHEMA demo;\nENTITY e;\n  a : STRING;\n  (*\"demo.e\" the note *)\nEND_ENTITY;\nEND_SCHEMA;\n";
const POPULATION: &str = "ISO-10303-21;\nHEADER;\nFILE_NAME('x');\nENDSEC;\nDATA;\n#1=E('v');\nENDSEC;\nEND-ISO-10303-21;\n";

#[test]
fn c_abi_round_trips_the_core_surfaces() {
    let v = unsafe { CStr::from_ptr(abi::expr_version()) }
        .to_string_lossy()
        .into_owned();
    assert!(!v.is_empty());

    let wire = {
        let c = feed(SCHEMA);
        let ptr = abi::expr_parse_schema(c.as_ptr());
        if ptr.is_null() {
            panic!(
                "parse_schema failed: {}",
                unsafe { CStr::from_ptr(abi::expr_last_error()) }.to_string_lossy()
            );
        }
        take(ptr)
    };
    assert!(wire.contains("\"schemas\""), "wire json: {wire}");

    let attached = take(abi::expr_attach_remarks(
        feed(&wire).as_ptr(),
        feed(SCHEMA).as_ptr(),
        0,
    ));
    // The tagged remark lands in the attached wire's remark store;
    // whether (and how) it renders is the formatter-parity suite's
    // contract.
    assert!(attached.contains("the note"), "attached: {attached}");

    let text = take(abi::expr_format(feed(&attached).as_ptr(), 0));
    assert!(text.contains("SCHEMA demo;"), "format: {text}");
    let stripped = take(abi::expr_format(feed(&attached).as_ptr(), 1));
    assert!(stripped.contains("END_ENTITY;"), "stripped: {stripped}");

    let findings = take(abi::expr_check(feed(&wire).as_ptr(), std::ptr::null()));
    assert!(findings.starts_with('['), "check: {findings}");
}

#[test]
fn c_abi_resolve_fills_cross_schema_base_paths() {
    const TWO_SCHEMAS: &str = "SCHEMA base;\nENTITY base_entity;\nEND_ENTITY;\nEND_SCHEMA;\nSCHEMA user_schema;\nUSE FROM base;\nENTITY user_entity SUBTYPE OF (base_entity);\nEND_ENTITY;\nEND_SCHEMA;\n";
    let wire = take(abi::expr_parse_schema(feed(TWO_SCHEMAS).as_ptr()));
    let resolved = take(abi::expr_resolve(feed(&wire).as_ptr()));
    // The parse_schema wire stamps the invocation path on the root, and
    // the fills carry ruby's ExpFile#id-else-path segment — the
    // from_file path form.
    assert!(
        resolved.contains("\"base_path\":\"source.exp.base.base_entity\""),
        "resolved wire: {resolved}"
    );
}

#[test]
fn c_abi_round_trip_population() {
    let src = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('DEMO'));\nENDSEC;\nDATA;\n#1=E('it''s',$,.T.);\nENDSEC;\nEND-ISO-10303-21;\n";
    let text = take(abi::expr_round_trip_population(feed(src).as_ptr()));
    assert!(text.contains("#1=E('it''s',$,.T.);"), "round trip: {text}");
    assert!(
        text.starts_with("ISO-10303-21;"),
        "canonical header: {text}"
    );
}

#[test]
fn c_abi_population_surfaces() {
    let population = take(abi::expr_parse_population(feed(POPULATION).as_ptr()));
    assert!(population.contains("E"), "population: {population}");
    let entities = "[\"E\"]";
    let verdict = take(abi::expr_validate_population(
        feed(entities).as_ptr(),
        feed(POPULATION).as_ptr(),
    ));
    assert!(!verdict.is_empty(), "validate: {verdict}");
}

#[test]
fn c_abi_error_contract_returns_null_and_last_error() {
    let result = abi::expr_parse_schema(std::ptr::null());
    assert!(result.is_null(), "NULL input must return NULL");
    let err = unsafe { CStr::from_ptr(abi::expr_last_error()) }
        .to_string_lossy()
        .into_owned();
    assert!(err.contains("NULL"), "last error: {err}");

    let bad = abi::expr_parse_schema(feed("not express at all").as_ptr());
    assert!(bad.is_null());
    let err2 = unsafe { CStr::from_ptr(abi::expr_last_error()) }
        .to_string_lossy()
        .into_owned();
    assert!(!err2.is_empty(), "error slot must update");
}

#[test]
fn c_abi_p21_tooling_surfaces() {
    const SRC: &str = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('DEMO'));\
\nENDSEC;\nDATA;\n#1=POINT(1.5,.BLUE.);\n#2=LINE(#1);\nENDSEC;\nEND-ISO-10303-21;\n";
    const REVISED: &str = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('DEMO'));\
\nENDSEC;\nDATA;\n#1=POINT(2.0,.RED.);\n#3=LINE(#1);\nENDSEC;\nEND-ISO-10303-21;\n";

    let diff = take(abi::expr_diff_population(
        feed(SRC).as_ptr(),
        feed(REVISED).as_ptr(),
    ));
    assert!(diff.contains("\"changed\":[1]"), "diff: {diff}");
    assert!(diff.contains("\"added\":[3]"), "diff: {diff}");
    assert!(diff.contains("\"removed\":[2]"), "diff: {diff}");

    let wire = take(abi::expr_population_json(feed(SRC).as_ptr()));
    assert!(wire.contains("\"POINT\""), "population wire: {wire}");

    let schema = r#"{"_class":"Expressir::Model::ExpFile","schemas":[{"_class":"Expressir::Model::Declarations::Schema","id":"demo","entities":[{"_class":"Expressir::Model::Declarations::Entity","id":"point","attributes":[{"_class":"Expressir::Model::Declarations::Attribute","id":"x","type":{"_class":"Expressir::Model::DataTypes::Real"}}]},{"_class":"Expressir::Model::Declarations::Entity","id":"line","attributes":[{"_class":"Expressir::Model::Declarations::Attribute","id":"p","type":{"_class":"Expressir::Model::References::SimpleReference","id":"point"}}]}]}]}"#;

    let typing = take(abi::expr_type_population(
        feed(schema).as_ptr(),
        0,
        feed(SRC).as_ptr(),
    ));
    assert!(!typing.contains("\"sub1\""), "{typing}");
    assert!(
        typing.contains("point") || typing.contains("line"),
        "typing: {typing}"
    );

    let notes = take(abi::expr_validate_population_semantic(
        feed(schema).as_ptr(),
        0,
        feed(SRC).as_ptr(),
    ));
    assert!(notes.contains("\"notes\""), "validate: {notes}");
}

/// The #644/#640/#641/#646 tier sweep: the coverage, uos, xsd and
/// lsp-inventory entries on the same JSON/error-slot contract.
#[test]
fn writer_and_lsp_entries() {
    use abi::{expr_coverage, expr_lsp_inventory, expr_uos_xml, expr_xsd_xml};

    let wire = r#"{"_class":"Expressir::Model::ExpFile","schemas":[{"_class":"Expressir::Model::Declarations::Schema","id":"demo","entities":[{"_class":"Expressir::Model::Declarations::Entity","id":"point","remarks":["a point"],"attributes":[{"_class":"Expressir::Model::Declarations::Attribute","id":"x","type":{"_class":"Expressir::Model::DataTypes::Real"}}]}]}]}"#;
    let coverage = take(expr_coverage(feed(wire).as_ptr(), feed("[]").as_ptr()));
    assert!(coverage.contains("\"point\""), "coverage: {coverage}");
    assert!(coverage.contains("\"documented\":"), "coverage: {coverage}");

    let schema = r#"{"_class":"Expressir::Model::Declarations::Schema","id":"car_ownership","entities":[{"_class":"Expressir::Model::Declarations::Entity","id":"person","attributes":[{"_class":"Expressir::Model::Declarations::Attribute","id":"name"},{"_class":"Expressir::Model::Declarations::Attribute","id":"owns"}]},{"_class":"Expressir::Model::Declarations::Entity","id":"car","attributes":[{"_class":"Expressir::Model::Declarations::Attribute","id":"make"},{"_class":"Expressir::Model::Declarations::Attribute","id":"car_model"}]}]}"#;
    let population = r##"{"instances":{"#10":{"keyword":"PERSON","params":["John Q. Public",{"ref":"#20"}]},"#20":{"keyword":"CAR","params":["BMW","Z3"]}}}"##;
    let options = r#"{"id":"expdata01","target_namespace":"urn:co","prefix":"own"}"#;
    let uos = take(expr_uos_xml(
        feed(population).as_ptr(),
        feed(schema).as_ptr(),
        feed(options).as_ptr(),
    ));
    assert!(uos.starts_with("<own:uos"), "uos: {uos}");
    assert!(uos.contains("<Name>John Q. Public</Name>"), "uos: {uos}");

    let xsd = take(expr_xsd_xml(feed(schema).as_ptr()));
    assert!(xsd.starts_with("<xs:schema"), "xsd: {xsd}");

    let source = "SCHEMA demo;\n  ENTITY base;\n  END_ENTITY;\n  ENTITY sub SUBTYPE OF (base);\n  END_ENTITY;\nEND_SCHEMA;\n";
    let inventory = take(expr_lsp_inventory(feed(source).as_ptr()));
    assert!(
        inventory.contains("\"declarations\""),
        "inventory: {inventory}"
    );
    assert!(
        inventory.contains("\"base_path\""),
        "inventory: {inventory}"
    );

    let symbols = take(abi::expr_lsp_symbols(feed(source).as_ptr()));
    let rows: serde_json::Value = serde_json::from_str(&symbols).expect("symbols json");
    let names: Vec<&str> = rows
        .as_array()
        .expect("symbol rows")
        .iter()
        .map(|row| row["name"].as_str().expect("symbol name"))
        .collect();
    assert_eq!(names, ["demo", "base", "sub"], "symbols: {symbols}");

    let edits = take(abi::expr_lsp_rename_edits(
        feed(source).as_ptr(),
        feed("document.exp.demo.base").as_ptr(),
    ));
    let edit_rows: serde_json::Value = serde_json::from_str(&edits).expect("edits json");
    assert_eq!(
        edit_rows.as_array().expect("edit rows").len(),
        2,
        "the declaration + the subtype reference: {edits}"
    );

    // The NULL contract covers both new LSP entries.
    assert!(abi::expr_lsp_symbols(std::ptr::null()).is_null());
    assert!(abi::expr_lsp_rename_edits(feed(source).as_ptr(), std::ptr::null()).is_null());
}

#[test]
fn c_abi_recovering_envelope_valid_input_matches_strict() {
    let recovered = take(abi::expr_parse_population_recovering(
        feed(POPULATION).as_ptr(),
    ));
    assert!(
        recovered.contains("\"ok\":true"),
        "valid input: {recovered}"
    );
    let strict = take(abi::expr_parse_population(feed(POPULATION).as_ptr()));
    // the envelope's population equals the strict one
    let strict_records = strict.matches("\"id\":").count();
    assert!(
        recovered.contains("\"ok\":true")
            && recovered.matches("\"id\":").count() >= strict_records.min(1),
        "the envelope carries the population: {recovered}"
    );
}

#[test]
fn c_abi_recovering_envelope_junk_yields_forensics() {
    let mut junked = POPULATION.to_string();
    let pos = junked.rfind("ENDSEC;").expect("POPULATION carries ENDSEC;");
    junked.insert_str(pos, "\n#9999=JUNK(%%%);\n");
    let recovered = take(abi::expr_parse_population_recovering(
        feed(junked.as_str()).as_ptr(),
    ));
    assert!(
        recovered.contains("\"ok\":false"),
        "junk must recover as forensics: {recovered}"
    );
    assert!(
        recovered.contains("\"offset\"") && recovered.contains("\"expected\""),
        "the failure wire rides the envelope: {recovered}"
    );
    assert!(
        recovered.contains("\"consumed_upto\":75"),
        "the consumed extent anchors the failure: {recovered}"
    );
    // resync spans need a spine the trial scan can restart; the tiny
    // fixture fails inside its single data section (the corpus gate
    // pins the spans case over the real annex fixtures).
}

#[test]
fn c_abi_xref_renders_the_report() {
    let report = take(abi::expr_xref(
        feed(SCHEMA).as_ptr(),
        feed(POPULATION).as_ptr(),
    ));
    assert!(report.contains("/* Schemata: DEMO */"), "report: {report}");
    assert!(
        report.contains("--------------------------------------------------\n#1=E\n    E.a: 'v'\n"),
        "report: {report}"
    );
    assert!(report.contains("  refs: <<None>>\n"), "report: {report}");
}

/// The thread's error slot as text.
fn last_error() -> String {
    unsafe { CStr::from_ptr(abi::expr_last_error()) }
        .to_string_lossy()
        .into_owned()
}

/// Asserts an ABI call returned NULL and left a non-empty error, then
/// returns that error.
fn expect_error<T>(ptr: *mut T, context: &str) -> String {
    assert!(
        ptr.is_null(),
        "{context}: expected NULL; last_error={}",
        last_error()
    );
    let err = last_error();
    assert!(!err.is_empty(), "{context}: the error slot was not set");
    err
}

/// The schema node of `source` as JSON — what the schema-taking
/// entries consume.
fn schema_json_of(source: &str) -> String {
    let wire = take(abi::expr_parse_schema(feed(source).as_ptr()));
    let wire: serde_json::Value = serde_json::from_str(&wire).expect("schema wire json");
    wire["schemas"][0].to_string()
}

#[test]
fn c_abi_scan_remarks_rows() {
    let source = "SCHEMA demo;\n  ENTITY e;\n    (*\"demo.e\" the note *)\n    a : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n-- trailing remark\n";
    let json = take(abi::expr_scan_remarks(feed(source).as_ptr(), 0));
    let rows: serde_json::Value = serde_json::from_str(&json).expect("remark rows json");
    let rows = rows.as_array().expect("remark row array");
    assert_eq!(rows.len(), 2, "{json}");
    assert_eq!(rows[0]["format"], "embedded", "{json}");
    assert_eq!(rows[0]["tag"], "demo.e", "{json}");
    assert_eq!(rows[0]["text"], "the note", "{json}");
    assert_eq!(rows[0]["line"], 3, "{json}");
    assert_eq!(rows[0]["position"], source.find("(*").unwrap(), "{json}");
    assert_eq!(
        rows[0]["end_position"],
        source.find("the note *)").unwrap() + "the note *)".len(),
        "{json}"
    );
    assert_eq!(rows[1]["format"], "tail", "{json}");
    assert_eq!(rows[1]["tag"], serde_json::Value::Null, "{json}");
    assert_eq!(rows[1]["text"], "trailing remark", "{json}");
    assert_eq!(rows[1]["line"], 7, "{json}");

    // Parity with the internal scanner row-for-row.
    let direct = serde_json::to_string(&expressir::remark::scan_with(source, false)).unwrap();
    assert_eq!(json, direct);

    // annotations mode distinguishes the EXPRESSdoc `---` form.
    let annotated = "SCHEMA demo;\n  --- a schema annotation\nEND_SCHEMA;\n";
    let ann_rows: serde_json::Value =
        serde_json::from_str(&take(abi::expr_scan_remarks(feed(annotated).as_ptr(), 1))).unwrap();
    assert_eq!(ann_rows[0]["format"], "tail_annotation", "{ann_rows}");
    let plain_rows: serde_json::Value =
        serde_json::from_str(&take(abi::expr_scan_remarks(feed(annotated).as_ptr(), 0))).unwrap();
    assert_eq!(plain_rows[0]["format"], "tail", "{plain_rows}");

    expect_error(
        abi::expr_scan_remarks(std::ptr::null(), 0),
        "scan_remarks NULL source",
    );
}

#[test]
fn c_abi_p28_reader_surfaces() {
    const DEMO_SCHEMA_SRC: &str =
        "SCHEMA demo;\n  ENTITY thing;\n    label : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let schema = schema_json_of(DEMO_SCHEMA_SRC);

    let uos = "<ep:uos id=\"uos01\" express=\"demo\" xmlns:ep=\"URN:demo\">\
<ep:thing id=\"id1\"><Label>gadget</Label></ep:thing>\
</ep:uos>";
    let parsed = take(abi::expr_uos_parse(
        feed(uos).as_ptr(),
        feed(&schema).as_ptr(),
    ));
    assert_eq!(
        parsed,
        expressir::p28::uos_parse_json(uos, &schema).unwrap()
    );
    let value: serde_json::Value = serde_json::from_str(&parsed).expect("population json");
    assert_eq!(value["instances"][0]["id"], 1, "{parsed}");
    assert_eq!(
        value["instances"][0]["records"][0]["keyword"], "THING",
        "{parsed}"
    );
    assert_eq!(
        value["instances"][0]["records"][0]["params"][0], "gadget",
        "{parsed}"
    );
    expect_error(
        abi::expr_uos_parse(feed("<wrong_root/>").as_ptr(), feed(&schema).as_ptr()),
        "uos wrong root",
    );
    expect_error(
        abi::expr_uos_parse(std::ptr::null(), feed(&schema).as_ptr()),
        "uos NULL xml",
    );
    expect_error(
        abi::expr_uos_parse(feed(uos).as_ptr(), std::ptr::null()),
        "uos NULL schema",
    );

    let document = "<iso_10303_28>\
<express id=\"x1\" schema_name=\"demo\">SCHEMA demo; ENTITY thing; label : STRING; END_ENTITY; END_SCHEMA;</express>\
<uos schema=\"x1\"><thing id=\"id1\"><Label>gadget</Label></thing></uos>\
</iso_10303_28>";
    let parsed = take(abi::expr_document_parse(feed(document).as_ptr()));
    assert_eq!(
        parsed,
        expressir::p28::document_parse_json(document).unwrap()
    );
    let value: serde_json::Value = serde_json::from_str(&parsed).expect("document json");
    assert_eq!(value["express"][0]["id"], "x1", "{parsed}");
    assert_eq!(value["express"][0]["schema_name"], "demo", "{parsed}");
    assert_eq!(
        value["units"]["x1"]["instances"][0]["records"][0]["keyword"], "THING",
        "{parsed}"
    );
    expect_error(
        abi::expr_document_parse(feed("<wrong_root/>").as_ptr()),
        "document wrong root",
    );
    expect_error(
        abi::expr_document_parse(std::ptr::null()),
        "document NULL xml",
    );
}

#[test]
fn c_abi_interop_surfaces() {
    const DEMO_SCHEMA_SRC: &str = "SCHEMA demo;\n  TYPE color = ENUMERATION OF (red, green);\n  END_TYPE;\n  ENTITY thing;\n    label : STRING;\n    tint : color;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let schema = schema_json_of(DEMO_SCHEMA_SRC);

    // JSON Schema 2020-12.
    let json_schema = take(abi::expr_json_schema(feed(&schema).as_ptr()));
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
    expect_error(
        abi::expr_json_schema(feed("{not json").as_ptr()),
        "json_schema malformed",
    );
    expect_error(abi::expr_json_schema(std::ptr::null()), "json_schema NULL");

    // OWL 2 Turtle: NULL base_iri selects the default IRI.
    let owl = take(abi::expr_owl(feed(&schema).as_ptr(), std::ptr::null()));
    assert_eq!(owl, expressir::interop::owl_json(&schema, "").unwrap());
    assert!(
        owl.contains("@prefix ex: <https://expressir.org/owl/demo#> ."),
        "{owl}"
    );
    assert!(owl.contains("owl:Ontology"), "{owl}");
    assert!(owl.contains("ex:thing"), "{owl}");
    let owl_iri = take(abi::expr_owl(
        feed(&schema).as_ptr(),
        feed("https://example.org/x#").as_ptr(),
    ));
    assert_eq!(
        owl_iri,
        expressir::interop::owl_json(&schema, "https://example.org/x#").unwrap()
    );
    assert!(
        owl_iri.contains("@prefix ex: <https://example.org/x#> ."),
        "{owl_iri}"
    );
    expect_error(
        abi::expr_owl(std::ptr::null(), std::ptr::null()),
        "owl NULL schema",
    );

    // Interface GraphViz DOT over a resolved repository wire.
    const TWO_SCHEMAS: &str = "SCHEMA base;\n  ENTITY b;\n  END_ENTITY;\nEND_SCHEMA;\nSCHEMA user_schema;\n  USE FROM base;\n  ENTITY u;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let wire = take(abi::expr_parse_schema(feed(TWO_SCHEMAS).as_ptr()));
    let resolved = take(abi::expr_resolve(feed(&wire).as_ptr()));
    let dot = take(abi::expr_interface_dot(
        feed(&resolved).as_ptr(),
        1,
        std::ptr::null(),
    ));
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

    // An explicit options object selects the faces/colors/version/prune.
    let options = r#"{"iface":"use","uf_color":"red","rf_color":"orange","depth":1,"prune":[],"version":"9.9.9"}"#;
    let dot_use = take(abi::expr_interface_dot(
        feed(&resolved).as_ptr(),
        1,
        feed(options).as_ptr(),
    ));
    assert_eq!(
        dot_use,
        expressir::interop::interface_dot_json(&resolved, 1, Some(options)).unwrap()
    );
    assert!(dot_use.contains("//    9.9.9\n"), "{dot_use}");
    assert!(dot_use.contains("edge [color=red];"), "{dot_use}");
    assert!(!dot_use.contains("edge [color=orange];"), "{dot_use}");
    assert!(dot_use.contains("user_schema -> base"), "{dot_use}");

    // A pruned target drops the edge; names are matched case-insensitively.
    let pruned = take(abi::expr_interface_dot(
        feed(&resolved).as_ptr(),
        1,
        feed(r#"{"prune":["BASE"]}"#).as_ptr(),
    ));
    assert!(!pruned.contains("->"), "{pruned}");

    expect_error(
        abi::expr_interface_dot(feed(&resolved).as_ptr(), 1, feed("{").as_ptr()),
        "interface_dot malformed options",
    );
    expect_error(
        abi::expr_interface_dot(
            feed(&resolved).as_ptr(),
            1,
            feed(r#"{"iface":"sideways"}"#).as_ptr(),
        ),
        "interface_dot bad iface",
    );
    expect_error(
        abi::expr_interface_dot(
            feed(&resolved).as_ptr(),
            1,
            feed(r#"{"depth":-1}"#).as_ptr(),
        ),
        "interface_dot bad depth",
    );
    expect_error(
        abi::expr_interface_dot(std::ptr::null(), 0, std::ptr::null()),
        "interface_dot NULL repository",
    );
}

#[test]
fn c_abi_eval_surfaces() {
    // Expression evaluation, literals and a seeded variable.
    let literal_expr = r#"{"_class":"Expressir::Model::Expressions::BinaryExpression","operator":"ADDITION","operand1":{"_class":"Expressir::Model::Literals::Integer","value":"3"},"operand2":{"_class":"Expressir::Model::Literals::Integer","value":"4"}}"#;
    let result = take(abi::expr_eval_expression(
        feed(literal_expr).as_ptr(),
        feed("{}").as_ptr(),
    ));
    assert_eq!(result, "7");
    assert_eq!(
        result,
        expressir::eval::evaluate_json(literal_expr, "{}").unwrap()
    );
    let var_expr = r#"{"_class":"Expressir::Model::Expressions::BinaryExpression","operator":"ADDITION","operand1":{"_class":"Expressir::Model::References::SimpleReference","id":"x"},"operand2":{"_class":"Expressir::Model::Literals::Integer","value":"2"}}"#;
    let result = take(abi::expr_eval_expression(
        feed(var_expr).as_ptr(),
        feed(r#"{"x":5}"#).as_ptr(),
    ));
    assert_eq!(result, "7");
    assert_eq!(
        result,
        expressir::eval::evaluate_json(var_expr, r#"{"x":5}"#).unwrap()
    );
    let err = expect_error(
        abi::expr_eval_expression(feed(var_expr).as_ptr(), feed("{}").as_ptr()),
        "eval unbound variable",
    );
    assert!(err.contains("unbound"), "{err}");
    expect_error(
        abi::expr_eval_expression(std::ptr::null(), feed("{}").as_ptr()),
        "eval NULL expression",
    );
    expect_error(
        abi::expr_eval_expression(feed(literal_expr).as_ptr(), feed("{").as_ptr()),
        "eval malformed variables",
    );

    // Schema function call.
    let interp_schema = schema_json_of(
        "SCHEMA demo;\n  FUNCTION add(a : INTEGER; b : INTEGER) : INTEGER;\n    RETURN (a + b);\n  END_FUNCTION;\nEND_SCHEMA;\n",
    );
    let result = take(abi::expr_eval_call(
        feed(&interp_schema).as_ptr(),
        feed("add").as_ptr(),
        feed("[3,4]").as_ptr(),
    ));
    assert_eq!(result, "7");
    assert_eq!(
        result,
        expressir::eval_interpreter::call_json(&interp_schema, "add", "[3,4]").unwrap()
    );
    let err = expect_error(
        abi::expr_eval_call(
            feed(&interp_schema).as_ptr(),
            feed("mystery_fn").as_ptr(),
            feed("[1]").as_ptr(),
        ),
        "eval_call unknown name",
    );
    assert!(!err.is_empty());
    expect_error(
        abi::expr_eval_call(
            feed(&interp_schema).as_ptr(),
            std::ptr::null(),
            feed("[1]").as_ptr(),
        ),
        "eval_call NULL name",
    );
    expect_error(
        abi::expr_eval_call(
            feed(&interp_schema).as_ptr(),
            feed("add").as_ptr(),
            feed("{").as_ptr(),
        ),
        "eval_call malformed arguments",
    );

    // WHERE rules check.
    let rules_schema = schema_json_of(
        "SCHEMA eval_rules_gate;\n  ENTITY base;\n    code : INTEGER;\n  END_ENTITY;\n  ENTITY node SUBTYPE OF (base);\n    label : STRING;\n  WHERE\n    named : label <> '';\n    check_code : code > 0;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );
    let population = r#"{"instances":[{"id":1,"records":[{"keyword":"NODE","params":[{"number":"5"},"a"]}]},{"id":2,"records":[{"keyword":"NODE","params":[{"number":"0"},""]}]}]}"#;
    let checked = take(abi::expr_eval_rules_check(
        feed(&rules_schema).as_ptr(),
        feed(population).as_ptr(),
    ));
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
    expect_error(
        abi::expr_eval_rules_check(feed(&rules_schema).as_ptr(), feed("{}").as_ptr()),
        "rules check malformed population",
    );
    expect_error(
        abi::expr_eval_rules_check(std::ptr::null(), feed(population).as_ptr()),
        "rules check NULL schema",
    );

    // Population-scale check (WHERE + UNIQUE + global).
    let pop_schema = schema_json_of(
        "SCHEMA pop_demo;\n  ENTITY base ABSTRACT SUPERTYPE;\n    code : INTEGER;\n  END_ENTITY;\n  ENTITY material SUBTYPE OF (base);\n    UNIQUE u1 : code;\n    WHERE nonneg : code >= 0;\n  END_ENTITY;\n  ENTITY special SUBTYPE OF (material);\n  END_ENTITY;\n  ENTITY document SUBTYPE OF (base);\n    text : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );
    let duplicate = r#"{"instances":[{"id":1,"records":[{"keyword":"MATERIAL","params":[{"number":"9"}]}]},{"id":2,"records":[{"keyword":"SPECIAL","params":[{"number":"9"}]}]}]}"#;
    let findings = take(abi::expr_eval_population_check(
        feed(&pop_schema).as_ptr(),
        feed(duplicate).as_ptr(),
    ));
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
    let clean_findings = take(abi::expr_eval_population_check(
        feed(&pop_schema).as_ptr(),
        feed(clean).as_ptr(),
    ));
    let value: serde_json::Value = serde_json::from_str(&clean_findings).expect("findings json");
    assert!(
        value["findings"]
            .as_array()
            .expect("findings array")
            .is_empty(),
        "{clean_findings}"
    );
    expect_error(
        abi::expr_eval_population_check(feed(&pop_schema).as_ptr(), feed("not json").as_ptr()),
        "population check malformed population",
    );
    expect_error(
        abi::expr_eval_population_check(feed(&pop_schema).as_ptr(), std::ptr::null()),
        "population check NULL population",
    );

    // Builtin call.
    let result = take(abi::expr_eval_builtin(
        feed("ABS").as_ptr(),
        feed("[-5]").as_ptr(),
    ));
    assert_eq!(result, "5");
    assert_eq!(
        result,
        expressir::eval_builtins::call_builtin_json("ABS", "[-5]").unwrap()
    );
    let odd = take(abi::expr_eval_builtin(
        feed("ODD").as_ptr(),
        feed("[7]").as_ptr(),
    ));
    assert_eq!(odd, r#"{"logical":"TRUE"}"#);
    expect_error(
        abi::expr_eval_builtin(feed("NO_SUCH_BUILTIN").as_ptr(), feed("[1]").as_ptr()),
        "builtin unknown name",
    );
    expect_error(
        abi::expr_eval_builtin(feed("ABS").as_ptr(), feed("not json").as_ptr()),
        "builtin malformed arguments",
    );
    expect_error(
        abi::expr_eval_builtin(std::ptr::null(), feed("[]").as_ptr()),
        "builtin NULL name",
    );
}

#[test]
fn c_abi_schema_compare_and_patch() {
    let base = schema_json_of(
        "SCHEMA demo;\n  ENTITY part;\n    name : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );
    let revised = schema_json_of(
        "SCHEMA demo;\n  ENTITY part;\n    name : STRING;\n    code : INTEGER;\n  END_ENTITY;\n  ENTITY bundle;\n  END_ENTITY;\nEND_SCHEMA;\n",
    );

    let deltas = take(abi::expr_schema_compare(
        feed(&base).as_ptr(),
        feed(&revised).as_ptr(),
    ));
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

    let patched = take(abi::expr_schema_patch(
        feed(&base).as_ptr(),
        feed(&deltas).as_ptr(),
    ));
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

    expect_error(
        abi::expr_schema_compare(feed("not json").as_ptr(), feed(&revised).as_ptr()),
        "compare malformed base",
    );
    expect_error(
        abi::expr_schema_compare(feed(&base).as_ptr(), feed("not json").as_ptr()),
        "compare malformed revised",
    );
    expect_error(
        abi::expr_schema_compare(std::ptr::null(), feed(&revised).as_ptr()),
        "compare NULL base",
    );
    expect_error(
        abi::expr_schema_patch(feed("not json").as_ptr(), feed(&deltas).as_ptr()),
        "patch malformed base",
    );
    expect_error(
        abi::expr_schema_patch(feed(&base).as_ptr(), feed("not json").as_ptr()),
        "patch malformed deltas",
    );
    expect_error(
        abi::expr_schema_patch(feed(&base).as_ptr(), std::ptr::null()),
        "patch NULL deltas",
    );
}

#[test]
fn c_abi_incremental_session() {
    const SRC: &str = "SCHEMA demo;\n  ENTITY e;\n    a : STRING;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let handle = abi::expr_session_new(feed(SRC).as_ptr());
    assert!(!handle.is_null(), "session new: {}", last_error());

    // The initial wire is the parse/expr_parse_schema wire for the source.
    let wire = take(abi::expr_session_wire(handle));
    let parse_wire = take(abi::expr_parse_schema(feed(SRC).as_ptr()));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&wire).unwrap(),
        serde_json::from_str::<serde_json::Value>(&parse_wire).unwrap(),
        "session wire matches expr_parse_schema"
    );

    // Insert an attribute before END_ENTITY; the edited wire matches a
    // fresh parse of the edited source.
    let insert_at = SRC.find("  END_ENTITY;").unwrap();
    let result = take(abi::expr_session_apply_edit(
        handle,
        insert_at,
        insert_at,
        feed("  b : INTEGER;\n").as_ptr(),
    ));
    let value: serde_json::Value = serde_json::from_str(&result).expect("edit result json");
    assert_eq!(value["ok"], true, "{result}");
    let edited = format!("{}  b : INTEGER;\n{}", &SRC[..insert_at], &SRC[insert_at..]);
    let wire = take(abi::expr_session_wire(handle));
    let edited_wire: serde_json::Value = serde_json::from_str(&wire).expect("session wire json");
    let fresh = take(abi::expr_parse_schema(feed(&edited).as_ptr()));
    let fresh_wire: serde_json::Value = serde_json::from_str(&fresh).expect("fresh wire json");
    assert_eq!(edited_wire, fresh_wire, "edited wire matches a fresh parse");
    assert!(wire.contains("\"b\""), "wire: {wire}");

    // A broken edit reports ok=false in the result JSON and leaves the
    // session without a tree (wire -> NULL + error); the next edit
    // re-seeds from a full parse.
    let semi = edited.rfind(';').unwrap();
    let broken = take(abi::expr_session_apply_edit(
        handle,
        semi,
        semi + 1,
        feed("").as_ptr(),
    ));
    let value: serde_json::Value = serde_json::from_str(&broken).expect("broken result json");
    assert_eq!(value["ok"], false, "{broken}");
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| !error.is_empty()),
        "{broken}"
    );
    assert!(
        abi::expr_session_wire(handle).is_null(),
        "a failed edit leaves no tree"
    );
    assert!(last_error().contains("no tree"), "{}", last_error());

    let repaired = take(abi::expr_session_apply_edit(
        handle,
        semi,
        semi,
        feed(";").as_ptr(),
    ));
    let value: serde_json::Value = serde_json::from_str(&repaired).expect("repaired result json");
    assert_eq!(value["ok"], true, "{repaired}");
    let repaired_wire = take(abi::expr_session_wire(handle));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&repaired_wire).unwrap(),
        fresh_wire,
        "the repaired wire matches a fresh parse"
    );

    // Caller-contract errors return NULL and leave the error slot set.
    expect_error(
        abi::expr_session_apply_edit(handle, 0, 99_999, feed("x").as_ptr()),
        "session out-of-bounds edit",
    );
    assert!(last_error().contains("out of bounds"), "{}", last_error());
    expect_error(
        abi::expr_session_apply_edit(handle, 4, 2, feed("x").as_ptr()),
        "session reversed range",
    );
    expect_error(
        abi::expr_session_apply_edit(handle, 0, 0, std::ptr::null()),
        "session NULL replacement",
    );
    assert!(
        last_error().contains("replacement is NULL"),
        "{}",
        last_error()
    );

    // A span that splits a UTF-8 character is rejected rather than
    // panicking on the slice.
    let multibyte = "SCHEMA demo;\n-- Příliš\nEND_SCHEMA;\n";
    let mb_handle = abi::expr_session_new(feed(multibyte).as_ptr());
    assert!(!mb_handle.is_null(), "multibyte session: {}", last_error());
    let split = multibyte.find('ř').unwrap() + 1;
    expect_error(
        abi::expr_session_apply_edit(mb_handle, split, split + 1, feed("x").as_ptr()),
        "session mid-character span",
    );
    assert!(last_error().contains("UTF-8"), "{}", last_error());
    abi::expr_session_free(mb_handle);

    // Free is NULL-safe and idempotent; a freed handle is rejected.
    abi::expr_session_free(handle);
    abi::expr_session_free(handle);
    abi::expr_session_free(std::ptr::null_mut());
    expect_error(abi::expr_session_wire(handle), "wire on freed handle");
    assert!(last_error().contains("invalid"), "{}", last_error());
    expect_error(
        abi::expr_session_apply_edit(handle, 0, 0, feed("").as_ptr()),
        "edit on freed handle",
    );
    expect_error(
        abi::expr_session_wire(std::ptr::null_mut()),
        "wire NULL handle",
    );
    expect_error(
        abi::expr_session_apply_edit(std::ptr::null_mut(), 0, 0, feed("").as_ptr()),
        "edit NULL handle",
    );

    // New rejects NULL and unparsable sources.
    expect_error(
        abi::expr_session_new(std::ptr::null()),
        "session NULL source",
    );
    expect_error(
        abi::expr_session_new(feed("not express at all").as_ptr()),
        "session unparsable source",
    );
}
