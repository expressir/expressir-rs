//! The standalone CLI (#645): every subcommand over the gate
//! fixtures through the compiled binary (CARGO_BIN_EXE), including
//! the error path and stdin input.

use std::process::{Command, Stdio};

fn run(args: &[&str]) -> (String, String, bool) {
    let output = Command::new(env!("CARGO_BIN_EXE_expressir"))
        .args(args)
        .output()
        .expect("binary runs");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.success(),
    )
}

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn cli_version_and_help() {
    let (out, _, ok) = run(&["version"]);
    assert!(ok);
    assert!(out.starts_with("expressir "), "version line: {out}");
    let (out, _, ok) = run(&["help"]);
    assert!(ok && out.contains("USAGE:"));
}

#[test]
fn cli_parse_and_format() {
    let path = fixture("eval_gate.exp");
    let (out, _, ok) = run(&["parse", &path]);
    assert!(ok);
    assert!(out.contains("\"_class\""));
    let (formatted, _, ok) = run(&["format", &path]);
    assert!(ok && formatted.contains("SCHEMA eval_gate;"));
    let (stripped, _, ok) = run(&["format-stripped", &path]);
    assert!(ok && !stripped.is_empty());
}

#[test]
fn cli_check_and_resolve() {
    let path = fixture("eval_gate.exp");
    let (out, _, ok) = run(&["check", &path]);
    assert!(ok && out.contains("\"id\""));
    let (out, _, ok) = run(&["resolve", &path]);
    assert!(ok && out.contains("_gate_fills"));
}

#[test]
fn cli_lsp_engines() {
    let path = fixture("eval_gate.exp");
    let (out, _, ok) = run(&["lsp-symbols", &path]);
    assert!(ok && out.contains("\"name\""));
    let (out, _, ok) = run(&["lsp-inventory", &path]);
    assert!(ok && out.contains("declarations"));
}

#[test]
fn cli_p21_round_trip() {
    let path = fixture("eval_rules_gate.p21");
    let (out, _, ok) = run(&["p21-parse", &path]);
    assert!(ok && out.contains("instances"));
    let (out, _, ok) = run(&["p21-write", &path]);
    assert!(ok && out.contains("ISO-10303-21;"));
}

#[test]
fn cli_xref_report() {
    let schema = fixture("xref_gate.exp");
    let population = fixture("xref_gate.p21");
    let (out, _, ok) = run(&["xref", &schema, &population]);
    assert!(ok, "xref runs");
    assert!(out.contains("/* Schemata: XREF_GATE */\n\n"));
    assert!(out.contains(
        "--------------------------------------------------\n#2=PRODUCT\n    BASE.id: 'p1'\n"
    ));
    // The inherited attribute chain is base-first; the holder's two
    // mentions of #2 dedupe to one refs entry.
    assert!(out.contains("  refs: #4<HOLDER>\n"));
    assert_eq!(out.matches("#4<HOLDER>").count(), 1);
    assert!(out.contains("  refs: <<None>>\n"));
}

#[test]
fn cli_exports() {
    let path = fixture("eval_gate.exp");
    let (out, _, ok) = run(&["owl", &path]);
    assert!(ok && out.contains("@prefix"));
    let (out, _, ok) = run(&["json-schema", &path]);
    assert!(ok && out.contains("$defs"));
    let (out, _, ok) = run(&["shacl", &path]);
    assert!(ok && out.contains("@prefix sh: <http://www.w3.org/ns/shacl#> ."));
    assert!(out.contains("a sh:NodeShape"));
    let (out, _, ok) = run(&["shacl", &path, "jsonld"]);
    assert!(ok && out.contains("\"@graph\""));
    let (out, _, ok) = run(&["shacl", &path, "context"]);
    assert!(ok && out.contains("\"@vocab\""));
    let (out, _, ok) = run(&["jsonld", &path]);
    assert!(ok && out.contains("\"@vocab\""));
    let (_, err, ok) = run(&["shacl", &path, "yaml"]);
    assert!(!ok && err.contains("unsupported format 'yaml'"));
}

#[test]
fn cli_stdin_and_errors() {
    let source = std::fs::read_to_string(fixture("eval_gate.exp")).unwrap();
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_expressir"))
        .args(["format", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(source.as_bytes())
        .expect("write");
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("SCHEMA eval_gate;"));

    let (_, err, ok) = run(&["nope"]);
    assert!(!ok && err.contains("unknown command"));
    let (_, err, ok) = run(&["format"]);
    assert!(!ok && err.contains("missing input"));
}

fn expressg_fixture(name: &str) -> String {
    format!(
        "{}/tests/fixtures/expressg/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn expressg_golden(name: &str) -> String {
    std::fs::read_to_string(expressg_fixture(name))
        .unwrap_or_else(|err| panic!("read {name}: {err}"))
        .replace("\r\n", "\n")
}

#[test]
fn cli_expressg_exports() {
    let path = expressg_fixture("annex_j1.exp");
    let (out, _, ok) = run(&["expressg", &path]);
    assert!(ok, "expressg entity runs");
    assert_eq!(out, expressg_golden("annex_j1.entity.json"));

    let (out, _, ok) = run(&["expressg", &path, "pages"]);
    assert!(ok, "expressg pages runs");
    assert_eq!(out, expressg_golden("annex_j1.pages_default.json"));

    let example = expressg_fixture("j_example1.exp");
    let (out, _, ok) = run(&["expressg", &example, "schema"]);
    assert!(ok, "expressg schema runs");
    assert_eq!(out, expressg_golden("j_example1.schema.json"));
    let (out, _, ok) = run(&["expressg", &example, "schema", "geom"]);
    assert!(ok, "expressg selected schema runs");
    assert_eq!(
        out.trim_end(),
        expressg_golden("j_example1.schema_geom.json").trim_end()
    );

    let (_, err, ok) = run(&["expressg", &path, "diagram"]);
    assert!(
        !ok && err.contains("unknown expressg scope 'diagram'"),
        "{err}"
    );

    // Renderer typed error through the CLI (invalid document).
    let (_, err, ok) = run(&[
        "expressg-render",
        &expressg_fixture("dim_broken_document.json"),
    ]);
    assert!(
        !ok && err.contains("expressg render [invalid_document]"),
        "{err}"
    );
    assert!(err.contains("renders DIM 0.2 documents only"), "{err}");
}

#[test]
fn cli_check_sarif_and_receipt() {
    let dir = format!("{}/tests/fixtures/receipt", env!("CARGO_MANIFEST_DIR"));
    let path = format!("{dir}/rich_violations.exp");
    let (out, err, ok) = run(&["check-sarif", &path]);
    assert!(ok, "check-sarif failed: {err}");
    let doc: serde_json::Value = serde_json::from_str(&out).expect("sarif json");
    assert_eq!(doc["version"], "2.1.0");
    let results = doc["runs"][0]["results"].as_array().expect("results");
    assert!(!results.is_empty());
    // The CLI writes the same SARIF as the Ruby native lane for the
    // fixture when the tool version matches.
    let (out, _, ok) = run(&["check-sarif", &path, "1994"]);
    assert!(ok && out.contains("\"version\": \"2.1.0\""));

    // A deterministic receipt over the same fixture (no timestamp).
    let (out, err, ok) = run(&["receipt", &path]);
    assert!(ok, "receipt failed: {err}");
    let receipt: serde_json::Value = serde_json::from_str(&out).expect("receipt json");
    assert_eq!(receipt["receipt_version"], 1);
    assert!(receipt.get("generated_at").is_none());
    assert!(
        receipt["findings"][0]["path"]
            .as_str()
            .unwrap_or("")
            .ends_with("rich_violations.exp"),
        "{}",
        receipt["findings"][0]["path"]
    );
    assert!(receipt["receipt_digest"].as_str().unwrap().len() == 64);

    // Dialect selection and multiple inputs (sorted by display path).
    let clean = format!("{dir}/clean_schema.exp");
    let (out, _, ok) = run(&["receipt", "--dialect", "10303-11:1994", &path, &clean]);
    assert!(ok);
    let receipt: serde_json::Value = serde_json::from_str(&out).expect("receipt json");
    assert_eq!(receipt["dialect"], "10303-11:1994");
    assert!(receipt["files"][0]["path"]
        .as_str()
        .unwrap_or("")
        .ends_with("clean_schema.exp"));
    assert!(receipt["files"][1]["path"]
        .as_str()
        .unwrap_or("")
        .ends_with("rich_violations.exp"));
    // Invalid dialect is an explicit error.
    let (_, err, ok) = run(&["receipt", "--dialect", "bogus", &path]);
    assert!(!ok && err.contains("dialect"), "{err}");
    let (_, err, ok) = run(&["receipt"]);
    assert!(!ok && err.contains("at least one EXPRESS file"), "{err}");
}
