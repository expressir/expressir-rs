//! parsanol-rs#1212: end-to-end incremental reparse (edit + normalize +
//! spliced wire) on the 408 KB EXPRESS schema.
//!
//! Baseline / parity reference: a fresh full parse on the bytecode VM
//! (`parse_with_vm`) + the engine's `to_parslet_compatible` + the
//! consumer's `expressir::model_json` + `serde_json::to_string` — the
//! same four stages the edit path runs (edit parse + incremental
//! normalize + extract + serialize).
//!
//! (expressir origin/main's own `src/normalize.rs` is not used for the
//! reference: it calls the borrowed legacy `hash_item` accessor, whose
//! pool view is rebuilt after every store under parsanol 1.8.35+'s
//! packed slots, making it quadratic on this schema; the engine's
//! `to_parslet_compatible` is the normalized-tree definition both sides
//! compare against.)
//!
//! Usage:
//!   incremental_1212_probe <file.exp> [--quick]

use std::time::Instant;

use expressir::ModelJsonSplice;
use parsanol::portable::{compile_bytecode, parse_with_vm, to_parslet_compatible, AstArena};
use parsanol::{Edit, VmSession};

#[cfg(unix)]
mod cpu {
    use std::ffi::c_int;

    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }

    extern "C" {
        fn clock_gettime(clk: c_int, tp: *mut Timespec) -> c_int;
    }

    /// Process CPU time (user+sys), load-immune.
    pub fn cpu_secs() -> f64 {
        let mut ts = Timespec { sec: 0, nsec: 0 };
        #[cfg(target_os = "macos")]
        const CLK: c_int = 12;
        #[cfg(not(target_os = "macos"))]
        const CLK: c_int = 2;
        unsafe {
            clock_gettime(CLK, &mut ts);
        }
        ts.sec as f64 + ts.nsec as f64 / 1e9
    }
}

#[cfg(not(unix))]
mod cpu {
    use std::sync::OnceLock;
    use std::time::Instant;

    /// MSVC exports no clock_gettime symbol; fall back to wall clock
    /// measured from the first call.
    pub fn cpu_secs() -> f64 {
        static BASE: OnceLock<Instant> = OnceLock::new();
        BASE.get_or_init(Instant::now).elapsed().as_secs_f64()
    }
}

fn cpu_secs() -> f64 {
    cpu::cpu_secs()
}

fn apply(text: &str, offset: usize, old_len: usize, replacement: &str) -> String {
    let mut next = String::with_capacity(text.len() + replacement.len());
    next.push_str(&text[..offset]);
    next.push_str(replacement);
    next.push_str(&text[offset + old_len..]);
    next
}

struct FreshPhases {
    parse: f64,
    normalize: f64,
    extract: f64,
    serialize: f64,
    wire: String,
}

/// One fresh full pipeline over `source` (process CPU, ms per stage).
fn fresh_pipeline(program: &parsanol::portable::Program, source: &str) -> FreshPhases {
    let t = cpu_secs();
    let mut arena = AstArena::for_input(source.len());
    arena.set_input(source.to_string());
    let result = parse_with_vm(program, source, &mut arena).expect("fresh parse");
    assert_eq!(result.end_pos, source.len(), "fresh parse short match");
    let parse = (cpu_secs() - t) * 1e3;
    let t = cpu_secs();
    let root = to_parslet_compatible(&result.value, &mut arena, source);
    let normalize = (cpu_secs() - t) * 1e3;
    let t = cpu_secs();
    let value = expressir::model_json(&arena, &root, "x.exp").expect("fresh wire");
    let extract = (cpu_secs() - t) * 1e3;
    let t = cpu_secs();
    let wire = serde_json::to_string(&value).expect("json");
    let serialize = (cpu_secs() - t) * 1e3;
    FreshPhases {
        parse,
        normalize,
        extract,
        serialize,
        wire,
    }
}

fn fresh_wire(program: &parsanol::portable::Program, source: &str) -> String {
    fresh_pipeline(program, source).wire
}

struct EditSpec {
    label: String,
    offset: usize,
    old_len: usize,
    replacement: String,
}

fn run_scenario(
    program: &parsanol::portable::Program,
    source: &str,
    name: &str,
    edits: &[EditSpec],
    check_every: bool,
) -> bool {
    println!("\n== scenario: {name} ==");
    let mut session = VmSession::new(program.clone());
    let mut text = source.to_string();
    session.parse(&text).expect("cold parse");
    session.normalize(&text).expect("cold normalize");
    // Cold wire: caches the per-declaration fragments (the cold open
    // pays this once; scenario timings are the per-edit steps).
    let mut splice = ModelJsonSplice::new();
    {
        let root = session.normalized_root().cloned().expect("cold root");
        let wire = splice
            .emit(session.arena(), &root, "x.exp")
            .expect("cold wire");
        assert_eq!(wire, fresh_wire(program, &text), "cold wire parity");
    }
    let mut best = f64::MAX;
    let mut sum = 0.0;
    let mut worst = 0.0f64;
    let mut parity_ok = true;
    let mut edit_rows = Vec::new();
    for e in edits {
        let edit = Edit::replace(e.offset, e.old_len, e.replacement.len());
        let next = apply(&text, e.offset, e.old_len, &e.replacement);
        let t = cpu_secs();
        session
            .parse_with_edit(&next, edit)
            .unwrap_or_else(|err| panic!("edit parse: {err:?}"));
        let parse_ms = (cpu_secs() - t) * 1e3;
        let t = cpu_secs();
        let root = session.normalize(&next).expect("edit normalize: no tree");
        let norm_ms = (cpu_secs() - t) * 1e3;
        let stats = session.normalize_stats();
        let t = cpu_secs();
        let wire = splice
            .emit_edit(session.arena(), &root, "x.exp", edit)
            .expect("wire");
        let wire_ms = (cpu_secs() - t) * 1e3;
        let spl = splice.stats();
        let total = parse_ms + norm_ms + wire_ms;
        best = best.min(total);
        worst = worst.max(total);
        sum += total;
        if check_every {
            let want = fresh_wire(program, &next);
            if wire != want {
                parity_ok = false;
                println!("  PARITY MISMATCH at {}", e.label);
            }
        }
        let st = session.last_stats();
        edit_rows.push((
            e.label.clone(),
            parse_ms,
            norm_ms,
            wire_ms,
            total,
            stats.hits,
            stats.misses,
            stats.entries,
            st.hits,
            st.misses,
            session.arena().pool_lens(),
            session.compactions(),
            spl,
        ));
        text = next;
    }
    for (
        label,
        parse_ms,
        norm_ms,
        wire_ms,
        total,
        nhits,
        nmisses,
        nentries,
        hits,
        misses,
        pools,
        comps,
        spl,
    ) in &edit_rows
    {
        println!(
            "  {label:>24}: parse {parse_ms:6.2} | norm {norm_ms:5.2} (hits {nhits} misses {nmisses} cache {nentries}) | wire {wire_ms:5.2} (reused {} rebuilt {} shifted {} full {}) | total {total:6.2} ms | vm hits={hits} misses={misses} pools={pools:?} comp={comps}",
            spl.fragments_reused, spl.fragments_rebuilt, spl.offsets_shifted, spl.full_emits
        );
    }
    let avg = sum / edits.len() as f64;
    println!("  best {best:.2} ms | avg {avg:.2} ms | worst {worst:.2} ms | parity={parity_ok}");
    parity_ok
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .cloned()
        .expect("usage: bench <file.exp> [--quick] [--with-expressir-parse]");
    let quick = args.iter().any(|a| a == "--quick");
    let with_expressir_parse = args.iter().any(|a| a == "--with-expressir-parse");
    let source = std::fs::read_to_string(&path).expect("read");
    println!("file: {path} ({} bytes)", source.len());

    let t = Instant::now();
    let grammar = expressir::grammar().clone();
    let program = compile_bytecode(grammar).expect("compile");
    println!(
        "grammar + compile_bytecode: {:.2} s",
        t.elapsed().as_secs_f64()
    );

    // ---- Fresh full pipeline baseline (process CPU, best of rounds) ----
    let rounds = if quick { 1 } else { 5 };
    let mut best_full = f64::MAX;
    let mut best_parse = f64::MAX;
    let mut best_norm = f64::MAX;
    let mut best_extract = f64::MAX;
    let mut best_serialize = f64::MAX;
    let mut wire_len = 0usize;
    for _ in 0..rounds {
        let f = fresh_pipeline(&program, &source);
        wire_len = f.wire.len();
        let total = f.parse + f.normalize + f.extract + f.serialize;
        best_full = best_full.min(total);
        best_parse = best_parse.min(f.parse);
        best_norm = best_norm.min(f.normalize);
        best_extract = best_extract.min(f.extract);
        best_serialize = best_serialize.min(f.serialize);
    }
    println!(
        "fresh full pipeline: parse {:.2} | normalize {:.2} | extract {:.2} | to_string {:.2} | total {:.2} ms (wire {wire_len} bytes)",
        best_parse, best_norm, best_extract, best_serialize, best_full
    );
    if with_expressir_parse {
        // expressir origin/main's own `ParsedTree::parse` (its lean
        // normalize calls the legacy borrowed hash_item accessor, which
        // under 1.8.35+ packed pools rebuilds the whole-pool view after
        // every store — quadratic; recorded for the report).
        let t = cpu_secs();
        let tree = expressir::ParsedTree::parse(&source).expect("expressir parse");
        let expr_parse = (cpu_secs() - t) * 1e3;
        let t = cpu_secs();
        let value = tree.to_model_json("x.exp").expect("wire");
        let expr_extract = (cpu_secs() - t) * 1e3;
        let t = cpu_secs();
        let w = serde_json::to_string(&value).expect("json");
        let expr_serialize = (cpu_secs() - t) * 1e3;
        println!(
            "expressir ParsedTree::parse {:.1} ms | extract {:.2} | to_string {:.2} (wire = fresh_wire: {})",
            expr_parse,
            expr_extract,
            expr_serialize,
            w == fresh_wire(&program, &source)
        );
    }

    // ---- Session cold open (parse + normalize + spliced wire), best of rounds ----
    let mut best_open = f64::MAX;
    let mut best_open_parse = f64::MAX;
    let mut best_open_norm = f64::MAX;
    let mut best_open_wire = f64::MAX;
    for _ in 0..rounds {
        let t = cpu_secs();
        let mut session = VmSession::new(program.clone());
        let r = session.parse(&source).expect("cold parse");
        std::hint::black_box(&r);
        let p = (cpu_secs() - t) * 1e3;
        let t = cpu_secs();
        let root = session.normalize(&source).expect("cold normalize");
        let n = (cpu_secs() - t) * 1e3;
        let t = cpu_secs();
        let mut splice = ModelJsonSplice::new();
        let wire = splice
            .emit(session.arena(), &root, "x.exp")
            .expect("cold wire");
        let spl = splice.stats();
        let w = (cpu_secs() - t) * 1e3;
        assert_eq!(wire, fresh_wire(&program, &source), "cold wire parity");
        std::hint::black_box(wire.len());
        best_open = best_open.min(p + n + w);
        best_open_parse = best_open_parse.min(p);
        best_open_norm = best_open_norm.min(n);
        best_open_wire = best_open_wire.min(w);
        std::hint::black_box((spl.fragments_rebuilt, spl.full_emits));
    }
    println!(
        "VmSession cold open: parse {:.2} | normalize {:.2} | wire {:.2} | total {:.2} ms",
        best_open_parse, best_open_norm, best_open_wire, best_open
    );

    let mid = source.len() / 2;
    let mid_line = source[..mid].rfind('\n').map(|i| i + 1).unwrap_or(mid);
    let ent = source[mid..].find("ENTITY").map(|i| mid + i).unwrap_or(mid);
    let ent_name_start = source[ent..]
        .find(char::is_whitespace)
        .map(|i| ent + i)
        .unwrap_or(mid)
        + 1;
    let ent_name_len = source[ent_name_start..]
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(0);
    let ent_old = &source[ent_name_start..ent_name_start + ent_name_len];
    let ent_new = format!("{ent_old}_x");

    let scenarios = vec![
        (
            "insert comment at offset 0",
            vec![EditSpec {
                label: "insert comment".into(),
                offset: 0,
                old_len: 0,
                replacement: "-- incremental note\n".into(),
            }],
        ),
        (
            "insert comment at a middle declaration boundary",
            vec![EditSpec {
                label: "insert comment middle".into(),
                offset: mid_line,
                old_len: 0,
                replacement: "-- middle edit comment\n".into(),
            }],
        ),
        (
            "rename an entity in a middle declaration",
            vec![EditSpec {
                label: "rename entity".into(),
                offset: ent_name_start,
                old_len: ent_name_len,
                replacement: ent_new.clone(),
            }],
        ),
        ("rename a real entity in the first half", {
            let p = source[..mid_line]
                .find("\nENTITY ")
                .expect("an ENTITY declaration before the midpoint")
                + 1;
            let name_start = p + "ENTITY ".len();
            let name_len = source[name_start..]
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(0);
            let old = &source[name_start..name_start + name_len];
            vec![EditSpec {
                label: "rename real entity".into(),
                offset: name_start,
                old_len: name_len,
                replacement: format!("{old}_x"),
            }]
        }),
        ("20 repeated edits in the same region", {
            let mut edits = Vec::new();
            let mut cur_pos = mid_line;
            for k in 0..20 {
                if k % 2 == 0 {
                    let txt = format!("-- r{k}\n");
                    edits.push(EditSpec {
                        label: format!("insert {k}"),
                        offset: cur_pos,
                        old_len: 0,
                        replacement: txt.clone(),
                    });
                    cur_pos += txt.len();
                } else {
                    let len = format!("-- r{}\n", k - 1).len();
                    cur_pos -= len;
                    edits.push(EditSpec {
                        label: format!("remove {k}"),
                        offset: cur_pos,
                        old_len: len,
                        replacement: String::new(),
                    });
                }
            }
            edits
        }),
        (
            "prepend + append comments (both ends)",
            vec![
                EditSpec {
                    label: "prepend".into(),
                    offset: 0,
                    old_len: 0,
                    replacement: "-- head\n".into(),
                },
                EditSpec {
                    label: "append".into(),
                    offset: source.len() + "-- head\n".len(),
                    old_len: 0,
                    replacement: "-- tail\n".into(),
                },
            ],
        ),
    ];

    let mut all_ok = true;
    for (name, edits) in &scenarios {
        all_ok &= run_scenario(&program, &source, name, edits, !quick);
    }

    // ---- The 25-edit schema sequence (one continuous session) ----
    {
        let mut edits = Vec::new();
        edits.push(EditSpec {
            label: "01 insert at offset 0".into(),
            offset: 0,
            old_len: 0,
            replacement: "-- seq head\n".into(),
        });
        let shift = "-- seq head\n".len();
        let m = mid_line + shift;
        edits.push(EditSpec {
            label: "02 insert comment at middle".into(),
            offset: m,
            old_len: 0,
            replacement: "-- seq middle\n".into(),
        });
        edits.push(EditSpec {
            label: "03 remove middle comment".into(),
            offset: m,
            old_len: "-- seq middle\n".len(),
            replacement: String::new(),
        });
        edits.push(EditSpec {
            label: "04 rename entity".into(),
            offset: ent_name_start + shift,
            old_len: ent_name_len,
            replacement: ent_new.clone(),
        });
        let mut cur_pos = m + ent_new.len() - ent_name_len;
        for k in 0..20 {
            if k % 2 == 0 {
                let txt = format!("-- q{k}\n");
                edits.push(EditSpec {
                    label: format!("{:02} insert q{k}", 5 + k),
                    offset: cur_pos,
                    old_len: 0,
                    replacement: txt.clone(),
                });
                cur_pos += txt.len();
            } else {
                let len = format!("-- q{}\n", k - 1).len();
                cur_pos -= len;
                edits.push(EditSpec {
                    label: format!("{:02} remove q{}", 5 + k, k - 1),
                    offset: cur_pos,
                    old_len: len,
                    replacement: String::new(),
                });
            }
        }
        let tail_offset = source.len() + "-- seq head\n".len() + ent_new.len() - ent_name_len;
        edits.push(EditSpec {
            label: "25 append comment".into(),
            offset: tail_offset,
            old_len: 0,
            replacement: "-- seq tail\n".into(),
        });
        assert_eq!(edits.len(), 25, "the sequence is 25 edits");
        all_ok &= run_scenario(&program, &source, "25-edit schema sequence", &edits, !quick);
    }

    // ---- Interleaved A/B: fresh full pipeline vs session edit ----
    {
        println!("\n== interleaved A/B: fresh full pipeline vs session edit (middle insert) ==");
        let note = "-- ab middle edit\n";
        let edited = apply(&source, mid_line, 0, note);
        let edit = Edit::insert(mid_line, note.len());
        let ab_rounds = if quick { 2 } else { 7 };
        let mut full_times = Vec::new();
        let mut edit_times = Vec::new();
        let run_full = || {
            let t = cpu_secs();
            let w = fresh_wire(&program, &edited);
            let ms = (cpu_secs() - t) * 1e3;
            std::hint::black_box(w.len());
            ms
        };
        let run_edit = || {
            let mut session = VmSession::new(program.clone());
            session.parse(&source).expect("cold parse");
            let cold_root = session.normalize(&source).expect("cold normalize");
            let mut splice = ModelJsonSplice::new();
            let _ = splice
                .emit(session.arena(), &cold_root, "x.exp")
                .expect("cold wire");
            let t = cpu_secs();
            session.parse_with_edit(&edited, edit).expect("edit parse");
            let root = session.normalize(&edited).expect("normalize");
            let w = splice
                .emit_edit(session.arena(), &root, "x.exp", edit)
                .expect("wire");
            let ms = (cpu_secs() - t) * 1e3;
            std::hint::black_box(w.len());
            ms
        };
        for round in 0..ab_rounds {
            // Alternate arm order each round.
            if round % 2 == 0 {
                full_times.push(run_full());
                edit_times.push(run_edit());
            } else {
                edit_times.push(run_edit());
                full_times.push(run_full());
            }
        }
        full_times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        edit_times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let full_med = full_times[full_times.len() / 2];
        let edit_med = edit_times[edit_times.len() / 2];
        let full_best = full_times[0];
        let edit_best = edit_times[0];
        println!("  full ms: best {full_best:.2} median {full_med:.2} all {full_times:?}");
        println!("  edit ms: best {edit_best:.2} median {edit_med:.2} all {edit_times:?}");
        println!(
            "  ratio: best {:.1}x median {:.1}x (target >= 10x; best full/10 = {:.2} ms)",
            full_best / edit_best,
            full_med / edit_med,
            full_best / 10.0
        );
    }

    // ---- Memory stability: 200 same-region edits ----
    {
        println!("\n== memory: 200 same-region edits (parse only, no normalize) ==");
        let mut session = VmSession::new(program.clone());
        let mut text = source.clone();
        session.parse(&text).expect("cold parse");
        let base = session.arena().pool_lens();
        let anchor = mid_line;
        let mut repl_len = 0usize;
        for step in 0..200 {
            let repl = format!("-- {}{step}\n", "x".repeat(step % 7));
            let next = apply(&text, anchor, repl_len, &repl);
            let edit = Edit::replace(anchor, repl_len, repl.len());
            session.parse_with_edit(&next, edit).expect("edit");
            text = next;
            repl_len = repl.len();
            if step % 50 == 0 || step == 199 {
                let (a, h) = session.arena().pool_lens();
                println!(
                    "  step {:3}: pools={}+{}={} (+{:.1}% over cold) compactions={}",
                    step,
                    a,
                    h,
                    a + h,
                    100.0 * ((a + h) as f64 - (base.0 + base.1) as f64) / (base.0 + base.1) as f64,
                    session.compactions()
                );
            }
        }
    }
    {
        println!(
            "\n== memory: 200 same-region edits (parse + incremental normalize + spliced wire) =="
        );
        let mut session = VmSession::new(program.clone());
        let mut text = source.clone();
        session.parse(&text).expect("cold parse");
        let cold_root = session.normalize(&text).expect("cold normalize");
        let mut splice = ModelJsonSplice::new();
        let cold_wire = splice
            .emit(session.arena(), &cold_root, "x.exp")
            .expect("cold wire");
        assert_eq!(cold_wire, fresh_wire(&program, &text), "cold wire parity");
        let base = session.arena().pool_lens();
        let anchor = mid_line;
        let mut repl_len = 0usize;
        let mut total_ms = 0.0;
        let mut worst_ms = f64::MIN;
        let mut worst_step = 0usize;
        let mut worst_parts = (0.0f64, 0.0f64, 0.0f64, false);
        let mut worst_regular = (f64::MIN, 0usize);
        let mut spliced = 0usize;
        let mut full = 0usize;
        let mut reused = 0usize;
        let mut rebuilt = 0usize;
        let mut shifted = 0usize;
        for step in 0..200 {
            let repl = format!("-- {}{step}\n", "x".repeat(step % 7));
            let next = apply(&text, anchor, repl_len, &repl);
            let edit = Edit::replace(anchor, repl_len, repl.len());
            let t = cpu_secs();
            session.parse_with_edit(&next, edit).expect("edit");
            let parse_ms = (cpu_secs() - t) * 1e3;
            let t = cpu_secs();
            let root = session.normalize(&next).expect("normalize");
            let norm_ms = (cpu_secs() - t) * 1e3;
            let t = cpu_secs();
            let wire = splice
                .emit_edit(session.arena(), &root, "x.exp", edit)
                .expect("wire");
            let wire_ms = (cpu_secs() - t) * 1e3;
            let ms = parse_ms + norm_ms + wire_ms;
            let spl = splice.stats();
            if ms > worst_ms {
                worst_ms = ms;
                worst_step = step;
                worst_parts = (parse_ms, norm_ms, wire_ms, spl.full_emits > 0);
            }
            if spl.full_emits == 0 && ms > worst_regular.0 {
                worst_regular = (ms, step);
            }
            total_ms += ms;
            if spl.full_emits > 0 {
                full += 1;
            } else {
                spliced += 1;
            }
            reused += spl.fragments_reused;
            rebuilt += spl.fragments_rebuilt;
            shifted += spl.offsets_shifted;
            if step % 50 == 0 || step == 199 {
                // Parity checked at the sampled steps (a full fresh
                // pipeline is ~200 ms of CPU).
                assert_eq!(wire, fresh_wire(&program, &next), "parity at step {step}");
            }
            std::hint::black_box(wire.len());
            text = next;
            repl_len = repl.len();
            if step % 50 == 0 || step == 199 {
                let (a, h) = session.arena().pool_lens();
                println!(
                    "  step {:3}: pools={}+{}={} (+{:.1}% over cold) compactions={} cache={} spliced={} full={}",
                    step,
                    a,
                    h,
                    a + h,
                    100.0 * ((a + h) as f64 - (base.0 + base.1) as f64) / (base.0 + base.1) as f64,
                    session.compactions(),
                    session.normalize_cache_len(),
                    spliced,
                    full
                );
            }
        }
        println!(
            "  parse+normalize+wire: avg {:.2} ms/edit, worst {:.2} ms (step {worst_step}: parse {:.2} + norm {:.2} + wire {:.2}, full_emit {})",
            total_ms / 200.0,
            worst_ms,
            worst_parts.0,
            worst_parts.1,
            worst_parts.2,
            worst_parts.3
        );
        println!(
            "  worst spliced (no full emit): {:.2} ms (step {})",
            worst_regular.0, worst_regular.1
        );
        println!(
            "  splice: spliced edits {spliced}, full emits {full}, fragments reused {reused}, rebuilt {rebuilt}, offsets shifted {shifted}"
        );
    }

    println!(
        "\nall scenario parity: {}",
        if all_ok { "OK" } else { "MISMATCH" }
    );
}
