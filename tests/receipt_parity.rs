//! Clause-cited validation receipt parity (expressir#1102).
//!
//! The golden files under `tests/fixtures/receipt/` are the canonical
//! Ruby bytes (`Expressir::ValidationReceipt.generate(files,
//! timestamp: false)` at expressir 2.5.54, and
//! `Expressir::Receipt.generate(verify_result)` for the verification
//! reports):
//!
//! - `<stem>.exp` — the EXPRESS inputs;
//! - `<stem>.receipt.json` — the canonical receipt bytes;
//! - `<stem>.verify.json` — the canonical verification report over the
//!   unchanged sources.
//!
//! The live parity tests replay the Ruby lane when `EXPRESSIR_DIR`
//! points at an expressir checkout (skipped otherwise), including the
//! Ed25519 signing boundary: Ruby signs the Rust-produced signature
//! bytes and verifies the Rust-attached receipt.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/receipt")
}

fn read_lf(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
        .replace("\r\n", "\n")
}

fn source_of(name: &str) -> String {
    read_lf(&fixture_dir().join(format!("{name}.exp")))
}

fn golden(name: &str) -> String {
    read_lf(&fixture_dir().join(name))
}

fn build_input(version: &str, files: &[&str], dialect: Option<&str>) -> Value {
    let entries: Vec<Value> = files
        .iter()
        .map(|name| json!({"path": format!("{name}.exp"), "source": source_of(name)}))
        .collect();
    let mut input = json!({
        "files": entries,
        "tool_version": version,
    });
    if let Some(dialect) = dialect {
        input["dialect"] = json!(dialect);
    }
    input
}

struct ReceiptFixture {
    stem: &'static str,
    files: &'static [&'static str],
    dialect: Option<&'static str>,
}

const FIXTURES: &[ReceiptFixture] = &[
    ReceiptFixture {
        stem: "clean_schema",
        files: &["clean_schema"],
        dialect: None,
    },
    ReceiptFixture {
        stem: "constructs",
        files: &["constructs"],
        dialect: None,
    },
    ReceiptFixture {
        stem: "dialect_1994",
        files: &["dialect_1994"],
        dialect: Some("10303-11:1994"),
    },
    ReceiptFixture {
        stem: "rich_violations",
        files: &["rich_violations"],
        dialect: None,
    },
    ReceiptFixture {
        stem: "two_files",
        files: &["clean_schema", "unresolved_use"],
        dialect: None,
    },
    ReceiptFixture {
        stem: "unresolved_use",
        files: &["unresolved_use"],
        dialect: None,
    },
];

fn golden_version(stem: &str) -> String {
    let receipt: Value = serde_json::from_str(&golden(&format!("{stem}.receipt.json")))
        .expect("golden receipt parses");
    receipt["tool"]["version"]
        .as_str()
        .expect("golden tool version")
        .to_string()
}

#[test]
fn receipts_match_the_ruby_goldens_byte_for_byte() {
    for fixture in FIXTURES {
        let version = golden_version(fixture.stem);
        let input = build_input(&version, fixture.files, fixture.dialect);
        let actual =
            expressir::receipt::build_receipt_json(&input.to_string()).expect("receipt build");
        let expected = golden(&format!("{}.receipt.json", fixture.stem));
        assert_eq!(
            actual, expected,
            "{}: receipt bytes differ from the Ruby golden",
            fixture.stem
        );
        // The golden is canonical JSON (sorted keys, compact).
        assert_eq!(
            expressir::receipt::canonical_json_text(&expected).unwrap(),
            expected.trim_end(),
            "{}: golden is not canonical",
            fixture.stem
        );
    }
}

#[test]
fn verification_matches_the_ruby_goldens() {
    for fixture in FIXTURES {
        let stem = fixture.stem;
        let receipt = golden(&format!("{stem}.receipt.json"));
        let files: Vec<Value> = fixture
            .files
            .iter()
            .map(|name| json!({"path": format!("{name}.exp"), "source": source_of(name)}))
            .collect();
        let options = json!({"files": files});
        let report =
            expressir::receipt::verify_receipt_json(receipt.trim_end(), Some(&options.to_string()))
                .expect("verify");
        let expected = golden(&format!("{stem}.verify.json"));
        assert_eq!(
            report, expected,
            "{stem}: verification report differs from the Ruby golden"
        );
    }
}

#[test]
fn tampering_changed_sources_and_missing_files_are_reported() {
    let version = golden_version("unresolved_use");
    let receipt_text = expressir::receipt::build_receipt_json(
        &build_input(&version, &["unresolved_use"], None).to_string(),
    )
    .unwrap();
    let receipt: Value = serde_json::from_str(&receipt_text).unwrap();

    // Tampering a finding breaks the digest and the findings check
    // (the current source still matches the recorded file digest).
    let mut tampered = receipt.clone();
    tampered["findings"][0]["message"] = json!("rewritten");
    let tamper_files =
        json!({"files": [{"path": "unresolved_use.exp", "source": source_of("unresolved_use")}]});
    let report = expressir::receipt::verify_receipt(
        &tampered,
        &expressir::receipt::parse_verify_options(&tamper_files).unwrap(),
    );
    assert_eq!(report["verified"], false);
    assert_eq!(report["checks"]["receipt_digest"], "mismatch");
    assert_eq!(report["checks"]["findings"], "mismatch");
    assert!(report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e.as_str().unwrap_or("").contains("receipt_digest mismatch")));

    // Changed file content: digest, findings and summary mismatch.
    let changed = "SCHEMA demo;\nENTITY e;\n  x : INTEGER;\nEND_ENTITY;\nEND_SCHEMA;\n";
    let options = json!({"files": [{"path": "demo.exp", "source": changed}]});
    // A receipt over the file's original bytes (one unresolved
    // reference) compared against the changed source.
    let original = "SCHEMA demo;\nENTITY e;\n  x : missing_type;\nEND_ENTITY;\nEND_SCHEMA;\n";
    let original_input = json!({
        "files": [{"path": "demo.exp", "source": original}],
        "tool_version": version,
    });
    let original_receipt =
        expressir::receipt::build_receipt_json(&original_input.to_string()).unwrap();
    let report =
        expressir::receipt::verify_receipt_json(&original_receipt, Some(&options.to_string()))
            .unwrap();
    let report: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["verified"], false);
    assert_eq!(report["checks"]["files"][0]["status"], "mismatch");
    assert_ne!(
        report["checks"]["files"][0]["expected_sha256"],
        report["checks"]["files"][0]["actual_sha256"]
    );
    assert_eq!(report["checks"]["findings"], "mismatch");
    assert_eq!(report["checks"]["summary"], "mismatch");
    assert!(report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e.as_str().unwrap_or("").contains("file digest mismatch")));

    // Missing files (no current sources supplied).
    let report = expressir::receipt::verify_receipt_json(&receipt_text, None).unwrap();
    let report: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["verified"], false);
    assert_eq!(report["checks"]["files"][0]["status"], "missing");
    assert_eq!(report["checks"]["findings"], "skipped");
    assert_eq!(report["checks"]["summary"], "skipped");
    assert!(report["errors"][0]
        .as_str()
        .unwrap_or("")
        .contains("file missing: unresolved_use.exp"));

    // Naming a different file with the same basename still mismatches
    // the digest; verify_signature requires a signature.
    let report = expressir::receipt::verify_receipt_json(
        &receipt_text,
        Some(r#"{"verify_signature":true}"#),
    )
    .unwrap();
    let report: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["checks"]["signature"], "unsigned");
    assert!(report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e.as_str().unwrap_or("").contains("not signed")));
}

#[test]
fn signing_boundary_attaches_and_verifies() {
    let version = golden_version("unresolved_use");
    let receipt_text = expressir::receipt::build_receipt_json(
        &build_input(&version, &["unresolved_use"], None).to_string(),
    )
    .unwrap();
    let receipt: Value = serde_json::from_str(&receipt_text).unwrap();

    // The signing bytes are the canonical receipt without `signature`.
    let bytes = expressir::receipt::signature_bytes(&receipt).unwrap();
    assert_eq!(bytes, receipt_text);
    assert_eq!(bytes, expressir::receipt::canonical_json(&receipt));

    // A signature value is attached as {alg, value} and canonicalized.
    let signature_b64 =
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==";
    let signed =
        expressir::receipt::attach_signature_json(&receipt_text, "ed25519", signature_b64).unwrap();
    let signed_value: Value = serde_json::from_str(&signed).unwrap();
    assert_eq!(signed_value["signature"]["alg"], "ed25519");
    assert_eq!(signed_value["signature"]["value"], signature_b64);
    // The attachment does not change the signing message: the unsigned
    // content is still covered by receipt_digest.
    let signed_bytes = expressir::receipt::signature_bytes(&signed_value).unwrap();
    assert_eq!(signed_bytes, receipt_text);
    let files =
        json!({"files": [{"path": "unresolved_use.exp", "source": source_of("unresolved_use")}]});

    // Host-verified signature -> verified; host-rejected -> invalid.
    let options = |valid: Option<bool>| {
        let mut value = files.clone();
        value["signature_valid"] = match valid {
            Some(flag) => json!(flag),
            None => Value::Null,
        };
        if valid.is_none() {
            value.as_object_mut().unwrap().remove("signature_valid");
        }
        value
    };
    let report: Value = serde_json::from_str(
        &expressir::receipt::verify_receipt_json(&signed, Some(&options(Some(true)).to_string()))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(report["verified"], true, "{report}");
    assert_eq!(report["checks"]["signature"], "verified");
    assert_eq!(report["checks"]["receipt_digest"], "ok");

    let report: Value = serde_json::from_str(
        &expressir::receipt::verify_receipt_json(&signed, Some(&options(Some(false)).to_string()))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(report["verified"], false);
    assert_eq!(report["checks"]["signature"], "invalid");
    assert!(report["errors"].as_array().unwrap().iter().any(|e| e
        .as_str()
        .unwrap_or("")
        .contains("signature verification failed")));

    // No host verdict behaves like the ruby no-key path.
    let report: Value = serde_json::from_str(
        &expressir::receipt::verify_receipt_json(&signed, Some(&options(None).to_string()))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(report["verified"], false);
    assert_eq!(report["checks"]["signature"], "missing_key");

    // Unsupported algorithm and malformed signature values.
    let unsupported =
        expressir::receipt::attach_signature_json(&receipt_text, "rsa", signature_b64).unwrap();
    let report: Value = serde_json::from_str(
        &expressir::receipt::verify_receipt_json(
            &unsupported,
            Some(&options(Some(true)).to_string()),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["checks"]["signature"], "unsupported");
    let malformed =
        expressir::receipt::attach_signature_json(&receipt_text, "ed25519", "!!notbase64").unwrap();
    let report: Value = serde_json::from_str(
        &expressir::receipt::verify_receipt_json(
            &malformed,
            Some(&options(Some(true)).to_string()),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["checks"]["signature"], "invalid");
    assert!(report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e.as_str().unwrap_or("").contains("not valid base64")));

    let mut not_object = receipt.clone();
    not_object["signature"] = json!("nope");
    let report: Value = serde_json::from_str(
        &expressir::receipt::verify_receipt_json(
            &not_object.to_string(),
            Some(&options(Some(true)).to_string()),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["checks"]["signature"], "invalid");
    assert!(report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e.as_str().unwrap_or("").contains("malformed")));

    // A tampered finding breaks both digest and the host signature.
    let mut tampered = signed_value.clone();
    tampered["findings"][0]["severity"] = json!("warning");
    let report: Value = serde_json::from_str(
        &expressir::receipt::verify_receipt_json(
            &tampered.to_string(),
            Some(&options(Some(false)).to_string()),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["checks"]["receipt_digest"], "mismatch");
    assert_eq!(report["checks"]["signature"], "invalid");
}

#[test]
fn build_errors_match_ruby_contract() {
    let err = expressir::receipt::build_receipt_json(r#"{"files": []}"#).unwrap_err();
    assert!(
        err.contains("at least one EXPRESS file is required"),
        "{err}"
    );
    let err = expressir::receipt::build_receipt_json(r#"{"files": "nope"}"#).unwrap_err();
    assert!(err.contains("files must be"), "{err}");
    let err = expressir::receipt::build_receipt_json(
        r#"{"files": [{"path": "a.exp", "source": "not express at all!!"}], "dialect": "bogus"}"#,
    )
    .unwrap_err();
    assert!(err.contains("dialect"), "{err}");
    let err = expressir::receipt::build_receipt_json(
        r#"{"files": [{"path": "a.exp", "source": "not express at all!!"}]}"#,
    )
    .unwrap_err();
    assert!(err.contains("1 file(s) failed to parse: a.exp"), "{err}");
    let err = expressir::receipt::verify_receipt_json("{not json", None).unwrap_err();
    assert!(err.contains("invalid receipt JSON"), "{err}");
}

#[test]
fn canonical_and_digest_match_ruby_json() {
    // Escaping and sorting over a value the ruby JSON generator renders
    // identically (control characters, unicode, nested arrays/objects).
    let value = json!({
        "z": "héllo\u{0001}\u{001f}\n\t\"\\/<>",
        "a": [{"y": 1, "x": 2}, [], {}],
        "m": {"b": true, "a": null}
    });
    let canonical = expressir::receipt::canonical_json(&value);
    assert_eq!(
        canonical,
        r#"{"a":[{"x":2,"y":1},[],{}],"m":{"a":null,"b":true},"z":"héllo\u0001\u001f\n\t\"\\/<>"}"#
    );
    assert_eq!(
        expressir::receipt::canonical_json_text(&canonical).unwrap(),
        canonical
    );
    let digest = expressir::receipt::digest_for(&value);
    assert_eq!(
        digest,
        expressir::compiled_set::sha256_hex(canonical.as_bytes())
    );
    let summary = expressir::receipt::summarize(&json!([
        {"severity": "error"}, {"severity": "warning"}, {"severity": "info"}
    ]))
    .unwrap();
    assert_eq!(summary["errors"], 1);
    assert_eq!(summary["warnings"], 1);
    assert_eq!(summary["notes"], 1);
    assert_eq!(summary["total"], 3);
    assert_eq!(summary["ok"], false);
    assert_eq!(
        expressir::receipt::normalize_dialect(Some("1994"))
            .unwrap()
            .as_deref(),
        Some("10303-11:1994")
    );
    assert_eq!(
        expressir::receipt::normalize_dialect(Some("2004"))
            .unwrap()
            .as_deref(),
        Some("10303-11:2004")
    );
    assert_eq!(expressir::receipt::normalize_dialect(None).unwrap(), None);
    assert!(expressir::receipt::normalize_dialect(Some("bogus")).is_err());
}

// ---------------------------------------------------------------------
// Live Ruby parity (EXPRESSIR_DIR)
// ---------------------------------------------------------------------

const RUBY_HARNESS: &str = r####"
require "base64"
require "json"
require "openssl"
require "tmpdir"

root = ARGV[0]
$LOAD_PATH.unshift(File.join(root, "lib"))
require "expressir"

request = JSON.parse($stdin.read)
Dir.chdir(request["dir"])

case request["action"]
when "generate"
  out = { "version" => Expressir::VERSION, "receipts" => {} }
  request["cases"].each do |row|
    receipt = Expressir::ValidationReceipt.generate(
      row["files"], dialect: row["dialect"], timestamp: false
    )
    out["receipts"][row["stem"]] = receipt
  end
  $stdout.write(JSON.generate(out))
when "verify"
  receipt = JSON.parse(request["receipt"])
  result = Expressir::ValidationReceipt.verify(
    receipt, files: request["files"]
  )
  $stdout.write(JSON.generate({
    "report" => Expressir::Receipt.generate(result)
  }))
when "sign"
  receipt = JSON.parse(request["receipt"])
  result = Expressir::ValidationReceipt.verify(
    receipt, files: request["files"]
  )
  begin
    key = OpenSSL::PKey.generate_key("ED25519")
  rescue StandardError => e
    $stdout.write(JSON.generate({
      "report" => Expressir::Receipt.generate(result),
      "unavailable" => "#{e.class}: #{e.message}"
    }))
    exit 0
  end
  bytes = Expressir::ValidationReceipt.canonical_json(receipt.except("signature"))
  signature = key.sign(nil, bytes)
  $stdout.write(JSON.generate({
    "report" => Expressir::Receipt.generate(result),
    "signature" => Base64.strict_encode64(signature),
    "public_pem" => key.public_to_pem
  }))
when "verify_signed"
  Dir.mktmpdir("receipt-key-") do |dir|
    key_path = File.join(dir, "public.pem")
    File.write(key_path, request["public_pem"])
    verify = lambda do |text|
      Expressir::ValidationReceipt.verify(
        JSON.parse(text), files: request["files"], key: key_path
      )
    end
    $stdout.write(JSON.generate({
      "report" => Expressir::Receipt.generate(verify.call(request["receipt"])),
      "tampered" => Expressir::Receipt.generate(verify.call(request["tampered"]))
    }))
  end
end
"####;

fn ruby_harness(expressir_dir: &Path, request: &Value, dir: &Path) -> Value {
    let mut payload = request.clone();
    payload["dir"] = json!(dir.to_string_lossy());
    let mut child = Command::new("bundle")
        .arg("exec")
        .arg("ruby")
        .arg("-e")
        .arg(RUBY_HARNESS)
        .arg(expressir_dir)
        .current_dir(expressir_dir)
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
            .write_all(payload.to_string().as_bytes())
            .expect("write request");
    }
    let output = child.wait_with_output().expect("ruby output");
    if !output.status.success() {
        panic!(
            "ruby harness failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    serde_json::from_slice(&output.stdout).expect("harness json")
}

#[test]
fn receipts_match_ruby_live_including_the_signing_boundary() {
    let Some(expressir_dir) = std::env::var_os("EXPRESSIR_DIR").map(PathBuf::from) else {
        eprintln!("EXPRESSIR_DIR unset — skipping the live receipt parity run");
        return;
    };
    let cases: Vec<Value> = FIXTURES
        .iter()
        .map(|fixture| {
            let files: Vec<String> = fixture
                .files
                .iter()
                .map(|name| format!("{name}.exp"))
                .collect();
            json!({"stem": fixture.stem, "files": files, "dialect": fixture.dialect})
        })
        .collect();
    let generated = ruby_harness(
        &expressir_dir,
        &json!({"action": "generate", "cases": cases}),
        &fixture_dir(),
    );
    let version = generated["version"].as_str().expect("version").to_string();
    let mut receipts: BTreeMap<String, String> = BTreeMap::new();
    for fixture in FIXTURES {
        let input = build_input(&version, fixture.files, fixture.dialect);
        let actual =
            expressir::receipt::build_receipt_json(&input.to_string()).expect("receipt build");
        let expected = generated["receipts"][fixture.stem]
            .as_str()
            .expect("ruby receipt")
            .to_string();
        assert_eq!(
            actual, expected,
            "{}: receipt drifted from the live Ruby lane",
            fixture.stem
        );
        receipts.insert(fixture.stem.to_string(), actual);
    }

    // Ruby verifies the Rust-built receipt byte-compatibly.
    let unresolved = &receipts["unresolved_use"];
    let files = vec!["unresolved_use.exp".to_string()];
    let verified = ruby_harness(
        &expressir_dir,
        &json!({"action": "verify", "receipt": unresolved, "files": files}),
        &fixture_dir(),
    );
    let expected_report = golden("unresolved_use.verify.json");
    assert_eq!(
        verified["report"].as_str().expect("report"),
        expected_report.trim_end(),
        "Ruby verification report over the Rust receipt differs"
    );

    // Signing boundary: the host signs Rust's signature bytes; Rust
    // attaches the signature; Ruby verifies the attached receipt.
    let signed = ruby_harness(
        &expressir_dir,
        &json!({"action": "sign", "receipt": unresolved, "files": files}),
        &fixture_dir(),
    );
    let report: Value =
        serde_json::from_str(signed["report"].as_str().expect("ruby report")).expect("report json");
    assert_eq!(report["verified"], true, "{report}");
    if let Some(reason) = signed.get("unavailable").and_then(Value::as_str) {
        eprintln!(
            "Ed25519 unavailable in this Ruby/OpenSSL build ({reason}) — skipping the signed half"
        );
        return;
    }
    let signature = signed["signature"].as_str().expect("signature");
    let public_pem = signed["public_pem"].as_str().expect("public pem");
    let attached =
        expressir::receipt::attach_signature_json(unresolved, "ed25519", signature).unwrap();
    let mut tampered: Value = serde_json::from_str(&attached).unwrap();
    tampered["findings"][0]["severity"] = json!("warning");
    let checked = ruby_harness(
        &expressir_dir,
        &json!({
            "action": "verify_signed",
            "receipt": attached,
            "tampered": tampered.to_string(),
            "public_pem": public_pem,
            "files": files,
        }),
        &fixture_dir(),
    );
    let signed_report: Value =
        serde_json::from_str(checked["report"].as_str().expect("signed report"))
            .expect("signed report json");
    assert_eq!(signed_report["verified"], true, "{signed_report}");
    assert_eq!(signed_report["checks"]["signature"], "verified");
    let tampered_report: Value =
        serde_json::from_str(checked["tampered"].as_str().expect("tampered report"))
            .expect("tampered report json");
    assert_eq!(tampered_report["verified"], false);
    assert_eq!(tampered_report["checks"]["receipt_digest"], "mismatch");
    assert_eq!(tampered_report["checks"]["signature"], "invalid");

    // And Rust verifies the Ruby-signed receipt when the host supplies
    // the Ed25519 verdict (here: the earlier unsigned receipt, whose
    // bytes match the signed message).
    let rust_report: Value = serde_json::from_str(
        &expressir::receipt::verify_receipt_json(
            &attached,
            Some(
                &json!({
                    "files": [{"path": "unresolved_use.exp", "source": source_of("unresolved_use")}],
                    "signature_valid": true,
                })
                .to_string(),
            ),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(rust_report["verified"], true, "{rust_report}");
    assert_eq!(rust_report["checks"]["signature"], "verified");
}
