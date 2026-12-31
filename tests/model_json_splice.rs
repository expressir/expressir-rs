//! Incremental model wire splice parity (parsanol-rs#1212).
//!
//! After every edit the spliced wire must be byte-identical to a fresh
//! full parse + `model_json` + `serde_json::to_string` of the same text —
//! the splice only skips re-emitting declarations the edit did not
//! touch and rewriting offsets by the edit delta.

use expressir::{grammar, ModelJsonSplice, ParsedTree};
use parsanol::portable::{compile_bytecode, Program};
use parsanol::{Edit, VmSession};

fn fixture(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    std::fs::read_to_string(format!("{dir}/{name}.exp"))
        .unwrap_or_else(|e| panic!("read {name}.exp: {e}"))
}

fn program() -> Program {
    compile_bytecode(grammar().clone()).expect("compile express grammar")
}

fn fresh_wire(source: &str) -> String {
    let tree = ParsedTree::parse(source).expect("fresh parse");
    let value = tree.to_model_json("x.exp").expect("fresh wire");
    serde_json::to_string(&value).expect("json")
}

fn apply(text: &str, offset: usize, old_len: usize, replacement: &str) -> String {
    let mut next = String::with_capacity(text.len() + replacement.len());
    next.push_str(&text[..offset]);
    next.push_str(replacement);
    next.push_str(&text[offset + old_len..]);
    next
}

/// One edit against the running text, checking the spliced wire against
/// a fresh full pipeline and returning the new text.
fn edit_and_check(
    session: &mut VmSession,
    splice: &mut ModelJsonSplice,
    text: String,
    offset: usize,
    old_len: usize,
    replacement: &str,
    label: &str,
) -> String {
    let edit = Edit::replace(offset, old_len, replacement.len());
    let next = apply(&text, offset, old_len, replacement);
    session
        .parse_with_edit(&next, edit)
        .unwrap_or_else(|e| panic!("edit parse ({label}): {e:?}"));
    let root = session
        .normalize(&next)
        .unwrap_or_else(|| panic!("normalize ({label}): no tree"));
    let wire = splice
        .emit_edit(session.arena(), &root, "x.exp", edit)
        .unwrap_or_else(|e| panic!("emit_edit ({label}): {e:?}"));
    let want = fresh_wire(&next);
    assert_eq!(
        wire, want,
        "spliced wire differs from a fresh pipeline after {label}"
    );
    next
}

fn open(source: &str, program: &Program) -> (VmSession, ModelJsonSplice) {
    let mut session = VmSession::new(program.clone());
    session.parse(source).expect("cold parse");
    let root = session.normalize(source).expect("cold normalize");
    let mut splice = ModelJsonSplice::new();
    let wire = splice
        .emit(session.arena(), &root, "x.exp")
        .expect("cold wire");
    assert_eq!(
        wire,
        fresh_wire(source),
        "cold spliced wire differs from a fresh pipeline"
    );
    (session, splice)
}

#[test]
fn splice_matches_fresh_pipeline_across_edits() {
    let program = program();
    for name in [
        "single",
        "syntax",
        "multiple",
        "geometry_schema",
        "abstract_entity_declaration",
        "derived_attribute",
    ] {
        let source = fixture(name);
        let (mut session, mut splice) = open(&source, &program);
        let mut text = source.clone();

        // Insert a comment at offset 0 (all offsets shift right).
        text = edit_and_check(
            &mut session,
            &mut splice,
            text,
            0,
            0,
            "-- head note\n",
            name,
        );
        assert_eq!(
            splice.stats().full_emits,
            0,
            "{name}: no fallback on head insert"
        );

        // Replace the schema name with a longer one.
        if let Some(pos) = text.find("SCHEMA ") {
            let mut p = pos + "SCHEMA ".len();
            while p < text.len() && text.as_bytes()[p].is_ascii_whitespace() {
                p += 1;
            }
            let s = p;
            while p < text.len()
                && (text.as_bytes()[p].is_ascii_alphanumeric() || text.as_bytes()[p] == b'_')
            {
                p += 1;
            }
            if p > s {
                let old = text[s..p].to_string();
                let new = format!("{old}_renamed");
                text = edit_and_check(&mut session, &mut splice, text, s, old.len(), &new, name);
            }
        }

        // Delete the inserted head comment.
        text = edit_and_check(
            &mut session,
            &mut splice,
            text,
            0,
            "-- head note\n".len(),
            "",
            name,
        );

        // Append a trailing comment.
        let end = text.len();
        text = edit_and_check(
            &mut session,
            &mut splice,
            text,
            end,
            0,
            "-- tail note\n",
            name,
        );

        // Replace the trailing comment with a same-length one (delta 0).
        if let Some(at) = text.find("-- tail note") {
            text = edit_and_check(
                &mut session,
                &mut splice,
                text,
                at,
                "-- tail note".len(),
                "-- TAIL NOTE",
                name,
            );
        }

        // Same-length rename of a declaration's entity name (delta 0
        // inside a declaration: its fragment must rebuild).
        let ent = text.match_indices("ENTITY ").find(|(i, _)| {
            *i == 0
                || !(text.as_bytes()[i - 1].is_ascii_alphanumeric()
                    || text.as_bytes()[i - 1] == b'_')
        });
        if let Some((ent, _)) = ent {
            let mut p = ent + "ENTITY ".len();
            while p < text.len() && text.as_bytes()[p].is_ascii_whitespace() {
                p += 1;
            }
            let s = p;
            while p < text.len()
                && (text.as_bytes()[p].is_ascii_alphanumeric() || text.as_bytes()[p] == b'_')
            {
                p += 1;
            }
            if p > s {
                let old = text[s..p].to_string();
                let mut bytes = old.clone().into_bytes();
                let last = bytes.len() - 1;
                bytes[last] = if bytes[last] == b'z' { b'y' } else { b'z' };
                let new = String::from_utf8(bytes).expect("ascii id");
                let _ = edit_and_check(&mut session, &mut splice, text, s, old.len(), &new, name);
            }
        }
    }
}

#[test]
fn splice_reuses_fragments_on_a_middle_insert() {
    let program = program();
    let source = fixture("syntax");
    let (mut session, mut splice) = open(&source, &program);
    let mid = source.len() / 2;
    let mid_line = source[..mid].rfind('\n').map(|i| i + 1).unwrap_or(mid);
    let stats = splice.stats();
    assert!(stats.fragments_rebuilt > 0, "cold emit builds fragments");
    let _ = edit_and_check(
        &mut session,
        &mut splice,
        source,
        mid_line,
        0,
        "-- middle note\n",
        "middle insert",
    );
    let stats = splice.stats();
    assert_eq!(stats.full_emits, 0, "middle insert splices");
    assert!(stats.fragments_reused > 0, "middle insert reuses fragments");
    assert!(
        stats.offsets_shifted > 0,
        "offsets after the edit are rewritten"
    );
    assert!(
        stats.fragments_rebuilt < stats.fragments_reused,
        "only the changed declaration is rebuilt"
    );
}

#[test]
fn splice_survives_compaction_and_repeated_edits() {
    let program = program();
    // A float literal would take the arena's dense compaction fallback;
    // an integer literal keeps the ranked compaction (the remap path).
    let source = fixture("syntax").replace("999.999", "999");
    let (mut session, mut splice) = open(&source, &program);
    let mid = source.len() / 2;
    let anchor = source[..mid].rfind('\n').map(|i| i + 1).unwrap_or(mid);
    let mut text = source;
    let mut repl_len = 0usize;
    let mut spliced = 0usize;
    let mut compactions_seen = 0usize;
    let mut ranked_compactions = 0usize;
    for step in 0..300 {
        let repl = format!("-- {}{step}\n", "x".repeat(step % 7));
        let edit = Edit::replace(anchor, repl_len, repl.len());
        let next = apply(&text, anchor, repl_len, &repl);
        let epoch_before = session.arena().layout_epoch();
        session
            .parse_with_edit(&next, edit)
            .unwrap_or_else(|e| panic!("edit parse step {step}: {e:?}"));
        let root = session.normalize(&next).expect("normalize");
        let wire = splice
            .emit_edit(session.arena(), &root, "x.exp", edit)
            .expect("emit_edit");
        let stats = splice.stats();
        if stats.full_emits == 0 {
            spliced += 1;
        }
        // A fresh full pipeline is slow in debug builds: check the
        // wire byte-for-byte at the first steps, around every
        // compaction and periodically through the sequence.
        let compacted_now = session.compactions() > compactions_seen;
        compactions_seen = session.compactions();
        if compacted_now && session.arena().knows_layout_epoch(epoch_before) {
            // The ranked compaction kept its slot map: the cached
            // fragments are translated, the untouched declarations are
            // reused and no full emit happens.
            ranked_compactions += 1;
            assert_eq!(
                stats.full_emits, 0,
                "a ranked compaction remaps the fragments (step {step})"
            );
            assert!(
                stats.fragments_reused > stats.fragments_rebuilt && stats.fragments_reused > 10,
                "declarations still reuse after the remap (step {step}): reused {} rebuilt {}",
                stats.fragments_reused,
                stats.fragments_rebuilt
            );
        }
        if step < 3 || compacted_now || step % 50 == 0 || step == 299 {
            assert_eq!(wire, fresh_wire(&next), "wire mismatch at step {step}");
        }
        text = next;
        repl_len = repl.len();
    }
    assert!(
        session.compactions() > 0,
        "the sequence trips arena compaction"
    );
    assert!(
        ranked_compactions > 0,
        "the sequence hits a ranked compaction with a retained remap"
    );
    assert!(
        spliced > 250,
        "most edits splice instead of rebuilding: {spliced}/300"
    );
}

#[test]
fn splice_escapes_quotes_backslashes_and_unicode() {
    let program = program();
    let source = "SCHEMA s;\n  CONSTANT\n    c : STRING := 'a\"b\\\\c';\n  END_CONSTANT;\n  (* block \"quote\" \\ slash ünïcode *)\n  ENTITY e;\n    x : INTEGER;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let (mut session, mut splice) = open(source, &program);
    let mut text = source.to_string();
    // Insert a text containing a quote, a backslash, a newline and
    // non-ASCII characters right after the schema header.
    let at = text.find("END_SCHEMA").unwrap();
    text = edit_and_check(
        &mut session,
        &mut splice,
        text,
        at,
        0,
        "-- \"quoted\" \\ back\\\\slash ünïcode\n  ",
        "special insert",
    );
    // Replace part of the inserted text with another special sequence.
    let q = text.find("quoted").unwrap();
    text = edit_and_check(
        &mut session,
        &mut splice,
        text,
        q,
        6,
        "replaced\\\"",
        "special replace",
    );
    // Delete the block comment.
    let b = text.find("(* block").unwrap();
    let e = text.find("*)").unwrap() + 2;
    let _ = edit_and_check(
        &mut session,
        &mut splice,
        text,
        b,
        e - b,
        "",
        "special delete",
    );
}

#[test]
fn splice_handles_declaration_group_counter_changes() {
    let program = program();
    let source = "SCHEMA s;\n  ENTITY e;\n    x, y : INTEGER;\n  END_ENTITY;\n  ENTITY f;\n    a, b : INTEGER;\n  END_ENTITY;\nEND_SCHEMA;\n";
    let (mut session, mut splice) = open(source, &program);
    // Insert another multi-name attribute group before `f`: the group
    // number of every declaration after it changes.
    let at = source.find("  ENTITY f").unwrap();
    let text = edit_and_check(
        &mut session,
        &mut splice,
        source.to_string(),
        at,
        0,
        "  ENTITY g;\n    p, q : INTEGER;\n  END_ENTITY;\n",
        "group insert",
    );
    // Remove it again.
    let end = text.find("  ENTITY f").unwrap();
    let _ = edit_and_check(
        &mut session,
        &mut splice,
        text,
        at,
        end - at,
        "",
        "group delete",
    );
}

#[test]
fn splice_falls_back_on_a_stale_edit() {
    let program = program();
    let source = fixture("single");
    let (session, mut splice) = open(&source, &program);
    let root = session.normalized_root().cloned().expect("normalized root");
    // An edit outside the previous input cannot be spliced: the splice
    // rebuilds from scratch and still matches a fresh pipeline.
    let bogus = Edit::replace(source.len() + 100, 0, 0);
    let wire = splice
        .emit_edit(session.arena(), &root, "x.exp", bogus)
        .expect("fallback emit");
    assert_eq!(splice.stats().full_emits, 1);
    assert_eq!(wire, fresh_wire(&source));
}
