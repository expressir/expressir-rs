//! SARIF 2.1.0 parity (expressir#1102).
//!
//! The golden files under `tests/fixtures/sarif/` are the canonical
//! Ruby bytes (`Expressir::Express::CheckSarif` at tool version
//! 2.5.54 over the same sources):
//!
//! - `<stem>.sarif` — the core-note lane (`validate check --format
//!   sarif` with the native checker): every region falls back to the
//!   schema declaration.
//! - `<stem>.nodes.sarif` — the Ruby-walk lane: every finding carries
//!   its offending node and marks its identifier.
//! - `<stem>.1994.sarif` / `.1994.nodes.sarif` — the same pair with
//!   the 1994 dialect.
//!
//! `sarif_matches_ruby_over_fixtures` replays the Ruby lane live when
//! `EXPRESSIR_DIR` points at an expressir checkout (skipped otherwise).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

const TOOL_VERSION: &str = "2.5.54";

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sarif")
}

fn read_lf(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
        .replace("\r\n", "\n")
}

fn source_of(stem: &str) -> String {
    read_lf(&fixture_dir().join(format!("{stem}.exp")))
}

fn golden(name: &str) -> String {
    read_lf(&fixture_dir().join(name))
}

fn wire_of(stem: &str, source: &str) -> Value {
    let tree = expressir::ParsedTree::parse(source).expect("fixture parses");
    tree.to_model_json(&format!("{stem}.exp"))
        .expect("fixture wire")
}

fn options(stem: &str, source: &str, tool_version: &str) -> expressir::sarif::SarifOptions {
    let mut sources = serde_json::Map::new();
    sources.insert(format!("{stem}.exp"), Value::String(source.to_string()));
    expressir::sarif::SarifOptions {
        tool_version: Some(tool_version.to_string()),
        cwd: None,
        sources: Some(Value::Object(sources)),
        pretty: true,
    }
}

const FIXTURES: &[&str] = &[
    "clean_schema",
    "constructs",
    "dialect_1994",
    "rich_violations",
    "unresolved_use",
];

#[test]
fn schema_fallback_and_node_regions_match_the_ruby_goldens() {
    for stem in FIXTURES {
        let source = source_of(stem);
        let opts = options(stem, &source, TOOL_VERSION);
        let mut wire = wire_of(stem, &source);
        let core = expressir::sarif::check_sarif_for_wire_json(&mut wire, None, &opts, false)
            .expect("core-lane SARIF");
        assert_eq!(
            core,
            golden(&format!("{stem}.sarif")),
            "{stem}: schema-fallback SARIF differs from the Ruby golden"
        );
        let mut wire = wire_of(stem, &source);
        let nodes = expressir::sarif::check_sarif_for_wire_json(&mut wire, None, &opts, true)
            .expect("walk-lane SARIF");
        assert_eq!(
            nodes,
            golden(&format!("{stem}.nodes.sarif")),
            "{stem}: node-region SARIF differs from the Ruby golden"
        );
    }
}

#[test]
fn dialect_1994_matches_the_ruby_goldens() {
    let source = source_of("dialect_1994");
    let opts = options("dialect_1994", &source, TOOL_VERSION);
    let mut wire = wire_of("dialect_1994", &source);
    let core = expressir::sarif::check_sarif_for_wire_json(&mut wire, Some("1994"), &opts, false)
        .expect("dialect core SARIF");
    assert_eq!(core, golden("dialect_1994.1994.sarif"));
    let mut wire = wire_of("dialect_1994", &source);
    let nodes = expressir::sarif::check_sarif_for_wire_json(&mut wire, Some("1994"), &opts, true)
        .expect("dialect nodes SARIF");
    assert_eq!(nodes, golden("dialect_1994.1994.nodes.sarif"));
}

#[test]
fn findings_honor_node_objects_and_wire_pointers() {
    // The ruby check_sarif_spec "marks the offending node" case: an
    // entity node marks `point` on line 2 columns 8..13.
    let source = "SCHEMA geo;\nENTITY point;\n  x : REAL;\nEND_ENTITY;\nEND_SCHEMA;\n";
    let tree = expressir::ParsedTree::parse(source).expect("geo parses");
    let wire = tree.to_model_json("geo.exp").expect("geo wire");
    let mut sources = serde_json::Map::new();
    sources.insert("geo.exp".into(), Value::String(source.to_string()));
    let opts = expressir::sarif::SarifOptions {
        tool_version: Some("9.9.9".into()),
        cwd: None,
        sources: Some(Value::Object(sources)),
        pretty: true,
    };
    for node in [
        json!({"source_offset": 19, "source_length": 5, "id": "point"}),
        json!("/schemas/0/entities/0"),
    ] {
        let findings = json!([{
            "id": "check_agg_type",
            "severity": "error",
            "schema": "geo",
            "message": "aggregate bounds",
            "node": node,
        }]);
        let doc = expressir::sarif::check_sarif(&wire, &findings, &opts).expect("sarif");
        let region = &doc["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["region"];
        assert_eq!(region["startLine"], 2);
        assert_eq!(region["startColumn"], 8);
        assert_eq!(region["endLine"], 2);
        assert_eq!(region["endColumn"], 13);
    }
    // Without a node the schema declaration is marked (line 1, `geo`).
    let findings = json!([{
        "id": "check_agg_type",
        "severity": "error",
        "schema": "geo",
        "message": "aggregate bounds",
    }]);
    let doc = expressir::sarif::check_sarif(&wire, &findings, &opts).expect("sarif");
    let region = &doc["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["region"];
    assert_eq!(region["startLine"], 1);
    assert_eq!(region["startColumn"], 8);
    assert_eq!(region["endColumn"], 11);
}

#[test]
fn unknown_and_non_error_severities_map_like_ruby() {
    let source = "SCHEMA s; ENTITY e; x : STRING; END_ENTITY; END_SCHEMA;";
    let tree = expressir::ParsedTree::parse(source).expect("parse");
    let wire = tree.to_model_json("s.exp").expect("wire");
    let opts = expressir::sarif::SarifOptions {
        tool_version: Some("9.9.9".into()),
        cwd: None,
        sources: None,
        pretty: true,
    };
    let findings = json!([
        {"id": "future_check", "severity": "note", "schema": "s", "message": "n"},
        {"id": "check_expr_operand_domain", "severity": "info", "schema": "s",
         "message": "indexing requires an aggregate operand (12.6.1, 12.3.1, 12.5.1) (string)"},
        {"id": "check_agg_type", "severity": "hint", "schema": "s", "message": "plain"},
    ]);
    let doc = expressir::sarif::check_sarif(&wire, &findings, &opts).expect("sarif");
    let run = &doc["runs"][0];
    let results = run["results"].as_array().expect("results");
    assert!(results.iter().all(|r| r["level"] == "note"));
    let rules = run["tool"]["driver"]["rules"].as_array().expect("rules");
    let future = rules
        .iter()
        .find(|r| r["id"] == "future_check")
        .expect("fallback rule");
    assert_eq!(future["shortDescription"]["text"], "future check");
    assert!(future.get("properties").is_none());
    let operand = rules
        .iter()
        .find(|r| r["id"] == "check_expr_operand_domain")
        .expect("rule");
    assert_eq!(
        operand["properties"]["clause"],
        "12.1, 12.2, 12.3, 12.4, 12.5, 12.6, 13.5, 13.6"
    );
    let by_rule: BTreeMap<&str, &Value> = results
        .iter()
        .map(|r| (r["ruleId"].as_str().unwrap_or(""), r))
        .collect();
    assert_eq!(
        by_rule["check_expr_operand_domain"]["properties"]["clause"],
        "12.6.1, 12.3.1, 12.5.1"
    );
    assert!(by_rule["check_agg_type"]["properties"]
        .get("clause")
        .is_none());
    // Results are sorted by location then rule id/message.
    let ids: Vec<&str> = results
        .iter()
        .map(|r| r["ruleId"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        ids,
        vec![
            "check_agg_type",
            "check_expr_operand_domain",
            "future_check"
        ]
    );
}

#[test]
fn compact_and_option_surface_work() {
    let source = source_of("unresolved_use");
    let mut wire = wire_of("unresolved_use", &source);
    let request = expressir::sarif::parse_options(Some(
        r#"{"tool_version":"9.9.9","pretty":false,"node_regions":true,"sources":{"unresolved_use.exp":"x"}}"#,
    ))
    .expect("options parse");
    assert!(!request.options.pretty);
    assert!(request.node_regions);
    assert!(request.options.sources.is_some());
    let findings = json!([]);
    let compact = expressir::sarif::check_sarif(
        &wire,
        &findings,
        &expressir::sarif::SarifOptions {
            tool_version: Some("9.9.9".into()),
            cwd: None,
            sources: None,
            pretty: false,
        },
    )
    .expect("compact");
    assert!(!expressir::sarif::render_json(&compact, false)
        .unwrap()
        .contains('\n'));
    let err = expressir::sarif::parse_options(Some("[]")).unwrap_err();
    assert!(err.contains("options must be a JSON object"), "{err}");
    let err = expressir::sarif::parse_options(Some("{bad")).unwrap_err();
    assert!(err.contains("options json"), "{err}");
    let err =
        expressir::sarif::check_sarif_request(wire.clone(), Some("{bad"), None, None).unwrap_err();
    assert!(err.contains("findings json"), "{err}");
    // NULL findings run the core checker.
    wire = wire_of("unresolved_use", &source);
    let rendered =
        expressir::sarif::check_sarif_request(wire, None, None, None).expect("checker run");
    assert!(rendered.contains("\"ruleId\": \"check_unresolved_ref\""));
}

// ---------------------------------------------------------------------
// Live Ruby parity (EXPRESSIR_DIR)
// ---------------------------------------------------------------------

const RUBY_HARNESS: &str = r####"
require "json"
root = ARGV[0]
$LOAD_PATH.unshift(File.join(root, "lib"))
require "expressir"

request = JSON.parse($stdin.read)
Dir.chdir(request["dir"])
core_available = Expressir::Express::Core.bind?(:check_model_hash)
out = { "version" => Expressir::VERSION, "core_available" => core_available, "sarifs" => {} }
request["fixtures"].each do |row|
  stem = row["stem"]
  dialect = row["dialect"]
  repo = Expressir::Express::Parser.from_file("#{stem}.exp")
  # Without a native extension the default checker falls back to the Ruby
  # walk when this runs in CI; only compare the core lane when the core
  # checker actually ran (the golden fixtures cover the core bytes there).
  core_notes = if core_available
                 Expressir::Express::Checker.new(repo, dialect: dialect).check.notes
               end
  walk_notes = Expressir::Express::Checker.new(repo, dialect: dialect, use_core: false).check.notes
  out["sarifs"][stem] = {
    "core" => core_notes && Expressir::Express::CheckSarif.new(repo, core_notes, tool_version: Expressir::VERSION).to_json,
    "nodes" => Expressir::Express::CheckSarif.new(repo, walk_notes, tool_version: Expressir::VERSION).to_json
  }
end
$stdout.write(JSON.generate(out))
"####;

#[test]
fn sarif_matches_ruby_over_fixtures() {
    let Some(expressir_dir) = std::env::var_os("EXPRESSIR_DIR").map(PathBuf::from) else {
        eprintln!("EXPRESSIR_DIR unset — skipping the live SARIF parity run");
        return;
    };
    let fixtures: Vec<Value> = FIXTURES
        .iter()
        .map(|stem| json!({"stem": stem, "dialect": null}))
        .chain(std::iter::once(
            json!({"stem": "dialect_1994", "dialect": "10303-11:1994"}),
        ))
        .collect();
    let request = json!({
        "dir": fixture_dir().to_string_lossy(),
        "fixtures": fixtures,
    });
    let mut child = Command::new("bundle")
        .arg("exec")
        .arg("ruby")
        .arg("-e")
        .arg(RUBY_HARNESS)
        .arg(&expressir_dir)
        .current_dir(&expressir_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("bundle exec ruby runs");
    {
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(request.to_string().as_bytes())
            .expect("write request");
    }
    let output = child.wait_with_output().expect("ruby output");
    if !output.status.success() {
        panic!(
            "ruby harness failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let parsed: Value = serde_json::from_slice(&output.stdout).expect("harness json");
    let version = parsed["version"].as_str().expect("version");
    let core_available = parsed["core_available"].as_bool().unwrap_or(false);
    for row in [
        "clean_schema",
        "constructs",
        "rich_violations",
        "unresolved_use",
    ] {
        let source = source_of(row);
        let opts = options(row, &source, version);
        let mut wire = wire_of(row, &source);
        let core = expressir::sarif::check_sarif_for_wire_json(&mut wire, None, &opts, false)
            .expect("core sarif");
        if core_available {
            let expected_core = parsed["sarifs"][row]["core"].as_str().expect("core");
            assert_eq!(core, expected_core, "{row}: core SARIF drifted from Ruby");
        }
        let mut wire = wire_of(row, &source);
        let nodes = expressir::sarif::check_sarif_for_wire_json(&mut wire, None, &opts, true)
            .expect("nodes sarif");
        let expected_nodes = parsed["sarifs"][row]["nodes"].as_str().expect("nodes");
        assert_eq!(nodes, expected_nodes, "{row}: node SARIF drifted from Ruby");
    }
    let source = source_of("dialect_1994");
    let opts = options("dialect_1994", &source, version);
    let mut wire = wire_of("dialect_1994", &source);
    let core = expressir::sarif::check_sarif_for_wire_json(&mut wire, Some("1994"), &opts, false)
        .expect("dialect core");
    if core_available {
        assert_eq!(
            core,
            parsed["sarifs"]["dialect_1994"]["core"]
                .as_str()
                .expect("dialect core")
        );
    }
    let mut wire = wire_of("dialect_1994", &source);
    let nodes = expressir::sarif::check_sarif_for_wire_json(&mut wire, Some("1994"), &opts, true)
        .expect("dialect nodes");
    assert_eq!(
        nodes,
        parsed["sarifs"]["dialect_1994"]["nodes"]
            .as_str()
            .expect("dialect nodes")
    );
}
