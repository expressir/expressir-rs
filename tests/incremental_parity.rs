//! Incremental-session parity (lutaml/expressir-rs#254).
//!
//! After every edit the session's model wire must be byte-identical to
//! a fresh full parse of the same text: the session exists only to
//! skip re-parsing what the edit did not touch, never to change the
//! result. Also covers the syntax-error path: a failed edit leaves the
//! session without a tree, and the next edit re-seeds via a full parse.

use expressir::{IncrementalSession, ParsedTree};

fn fixture(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    std::fs::read_to_string(format!("{dir}/{name}.exp"))
        .unwrap_or_else(|e| panic!("read {name}.exp: {e}"))
}

fn assert_wire_parity(session: &IncrementalSession, text: &str, label: &str) {
    let fresh = ParsedTree::parse(text).unwrap_or_else(|e| panic!("fresh parse ({label}): {e:?}"));
    let expected = fresh.to_model_json("x.exp").expect("fresh wire");
    let actual = session
        .to_model_json("x.exp")
        .unwrap_or_else(|e| panic!("session wire ({label}): {e:?}"));
    assert_eq!(actual, expected, "wire mismatch after {label}");
}

#[test]
fn incremental_edits_match_full_parse() {
    for name in [
        "eval_gate",
        "abstract_entity_declaration",
        "derived_attribute",
        "geometry_schema",
    ] {
        let source = fixture(name);
        let mut session =
            IncrementalSession::new(&source).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_wire_parity(&session, &source, &format!("{name}: initial"));

        // Insert a comment line at the start.
        let note = format!("-- incremental note\n{source}");
        session
            .apply_edit(0, 0, note.len() - source.len(), &note)
            .unwrap_or_else(|e| panic!("{name}: insert comment: {e:?}"));
        assert_wire_parity(&session, &note, &format!("{name}: insert comment"));

        // Insert a space after the first SCHEMA keyword.
        let pos = note.find("SCHEMA").expect("a SCHEMA keyword") + "SCHEMA".len();
        let spaced = format!("{} {}", &note[..pos], &note[pos..]);
        session
            .apply_edit(pos, 0, 1, &spaced)
            .unwrap_or_else(|e| panic!("{name}: insert space: {e:?}"));
        assert_wire_parity(&session, &spaced, &format!("{name}: insert space"));

        // Delete the comment line back out (its bytes are the prefix).
        let cut = "-- incremental note\n".len();
        let back = spaced[cut..].to_string();
        session
            .apply_edit(0, cut, 0, &back)
            .unwrap_or_else(|e| panic!("{name}: delete comment: {e:?}"));
        assert_wire_parity(&session, &back, &format!("{name}: delete comment"));
    }
}

#[test]
fn syntax_error_edit_then_recovery_matches_full_parse() {
    let source = fixture("eval_gate");
    let mut session = IncrementalSession::new(&source).expect("initial parse");

    // Break the text: drop the final semicolon of END_SCHEMA.
    let semi = source.rfind(';').expect("a semicolon");
    let broken = format!("{}{}", &source[..semi], &source[semi + 1..]);
    let failed = session.apply_edit(semi, 1, 0, &broken);
    assert!(failed.is_err(), "the broken text must fail to parse");
    assert!(!session.has_tree(), "a failed edit leaves no tree");

    // Repair it with a second edit: no-tree sessions full-parse.
    let repaired = source.clone();
    session
        .apply_edit(semi, 0, 1, &repaired)
        .unwrap_or_else(|e| panic!("recovery edit: {e:?}"));
    assert!(session.has_tree());
    assert_wire_parity(&session, &repaired, "recovery");
}
