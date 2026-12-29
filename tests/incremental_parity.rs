//! Incremental-session parity (lutaml/expressir-rs#254).
//!
//! After every edit the session's model wire must be byte-identical to
//! a fresh full parse of the same text: the session exists only to
//! skip re-parsing what the edit did not touch, never to change the
//! result. Also covers the syntax-error path: a failed edit leaves the
//! session without a tree, and the next edit re-seeds via a full parse.

use std::path::{Path, PathBuf};

use expressir::{IncrementalSession, ParsedTree};

fn fixture(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    std::fs::read_to_string(format!("{dir}/{name}.exp"))
        .unwrap_or_else(|e| panic!("read {name}.exp: {e}"))
}

fn session_wire(session: &IncrementalSession, label: &str) -> serde_json::Value {
    session
        .to_model_json("x.exp")
        .unwrap_or_else(|e| panic!("session wire ({label}): {e:?}"))
}

fn fresh_wire(text: &str, label: &str) -> serde_json::Value {
    let fresh = ParsedTree::parse(text).unwrap_or_else(|e| panic!("fresh parse ({label}): {e:?}"));
    fresh.to_model_json("x.exp").expect("fresh wire")
}

fn assert_wire_parity(session: &IncrementalSession, text: &str, label: &str) {
    assert_eq!(
        session_wire(session, label),
        fresh_wire(text, label),
        "wire mismatch after {label}"
    );
}

fn collect_exp_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_exp_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "exp") {
            out.push(path);
        }
    }
}

/// The corpus documents: `EXPRESSIR_DIR` (the expressir checkout's own
/// fixtures) plus `INCREMENTAL_EXTRA_CORPUS` (a `:`-separated path list —
/// point it at the SRL resource library). Empty without either.
fn corpus_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Some(dir) = std::env::var_os("EXPRESSIR_DIR") {
        collect_exp_files(Path::new(&dir), &mut files);
    }
    if let Some(extra) = std::env::var_os("INCREMENTAL_EXTRA_CORPUS") {
        for entry in std::env::split_paths(&extra) {
            if entry.is_file() {
                files.push(entry);
            } else {
                collect_exp_files(&entry, &mut files);
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

/// The offset just past the `SCHEMA` keyword of the declaration line —
/// the corpus carries `SCHEMA` in its license remarks too, so a plain
/// `str::find` would edit a comment.
fn schema_keyword_end(source: &str) -> Option<usize> {
    source.match_indices("SCHEMA").find_map(|(at, _)| {
        let line_start = source[..at].rfind('\n').map_or(0, |nl| nl + 1);
        source[line_start..at]
            .trim()
            .is_empty()
            .then_some(at + "SCHEMA".len())
    })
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

/// The #254 SRL-corpus gate: over every parseable corpus document
/// (`EXPRESSIR_DIR` and/or `INCREMENTAL_EXTRA_CORPUS`), the session's
/// wire after each edit equals a fresh full parse of the edited text.
/// Skipped without either variable, like the other corpus gates.
///
/// Practical only with a parsanol carrying the session-parser rollback
/// fix (parsanol-rs#1150): on 1.8.27 a session's first parse on an SRL
/// file runs 25-60x the plain full parse.
#[test]
fn incremental_edits_match_full_parse_over_the_corpus() {
    let files = corpus_files();
    if files.is_empty() {
        eprintln!("skipped: set EXPRESSIR_DIR and/or INCREMENTAL_EXTRA_CORPUS");
        return;
    }

    let mut parsed = 0usize;
    let mut unparsable = 0usize;
    let mut schema_edits = 0usize;

    for path in &files {
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(fresh) = ParsedTree::parse(&source) else {
            unparsable += 1;
            continue;
        };
        parsed += 1;
        let label = path.display().to_string();

        let mut session =
            IncrementalSession::new(&source).unwrap_or_else(|e| panic!("{label}: session: {e:?}"));
        let tree_wire = fresh.to_model_json("x.exp").expect("fresh wire");
        assert_eq!(
            session_wire(&session, &label),
            tree_wire,
            "wire mismatch: {label}: initial"
        );

        let mut text = source.clone();

        // Insert a comment line at the start.
        let note = format!("-- incremental note\n{text}");
        session
            .apply_edit(0, 0, note.len() - text.len(), &note)
            .unwrap_or_else(|e| panic!("{label}: insert comment: {e:?}"));
        assert_wire_parity(&session, &note, &format!("{label}: insert comment"));
        text = note;

        // Insert a space after the SCHEMA keyword of the declaration line.
        if let Some(pos) = schema_keyword_end(&text) {
            schema_edits += 1;
            let spaced = format!("{} {}", &text[..pos], &text[pos..]);
            session
                .apply_edit(pos, 0, 1, &spaced)
                .unwrap_or_else(|e| panic!("{label}: insert space: {e:?}"));
            assert_wire_parity(&session, &spaced, &format!("{label}: insert space"));
            text = spaced;
        }

        // Delete the comment line back out (its bytes are the prefix).
        let cut = "-- incremental note\n".len();
        let back = text[cut..].to_string();
        session
            .apply_edit(0, cut, 0, &back)
            .unwrap_or_else(|e| panic!("{label}: delete comment: {e:?}"));
        assert_wire_parity(&session, &back, &format!("{label}: delete comment"));
    }

    eprintln!(
        "incremental corpus: {parsed} parsed, {unparsable} unparsable, {schema_edits} schema edits, {} files",
        files.len()
    );
    assert!(parsed > 0, "no corpus document parsed");
}
