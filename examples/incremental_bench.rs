//! Incremental-session receipts (#254): the full-parse reference vs the
//! session's cold open vs the edit-apply loop, summed over the given
//! files (best of 3, process CPU time — load-immune).
//!
//! Usage: `cargo run --release --example incremental_bench -- <file.exp|dir>...`

use std::path::{Path, PathBuf};

use expressir::{IncrementalSession, ParsedTree};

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

    /// Process CPU time (user+sys), load-immune — wall clock is useless on
    /// a shared box.
    pub fn cpu_secs() -> f64 {
        let mut ts = Timespec { sec: 0, nsec: 0 };
        // CLOCK_PROCESS_CPUTIME_ID: 12 on darwin, 2 on linux.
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
    use std::time::Instant;

    /// MSVC exports no clock_gettime symbol; fall back to wall clock
    /// measured from the first call.
    pub fn cpu_secs() -> f64 {
        static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        BASE.get_or_init(Instant::now).elapsed().as_secs_f64()
    }
}

fn cpu_secs() -> f64 {
    cpu::cpu_secs()
}

fn collect_exp_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            collect_exp_files(&entry.path(), out);
        }
    } else if path.extension().is_some_and(|ext| ext == "exp") {
        out.push(path.to_path_buf());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    assert!(
        !args.is_empty(),
        "usage: incremental_bench <file.exp|dir>..."
    );
    let mut paths = Vec::new();
    for arg in &args {
        collect_exp_files(Path::new(arg), &mut paths);
    }
    paths.sort();
    paths.dedup();

    let mut sources = Vec::new();
    let mut unparsable = 0usize;
    for path in &paths {
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        if ParsedTree::parse(&source).is_ok() {
            sources.push(source);
        } else {
            unparsable += 1;
        }
    }
    let kb: usize = sources.iter().map(|s| s.len()).sum::<usize>() / 1024;
    println!(
        "{} files, {} KB, {} unparsable skipped",
        sources.len(),
        kb,
        unparsable
    );

    let runs = 3;

    let mut full = f64::MAX;
    for _ in 0..runs {
        let t0 = cpu_secs();
        for source in &sources {
            let tree = ParsedTree::parse(source).expect("parse");
            let wire = tree.to_model_json("x.exp").expect("wire");
            std::hint::black_box(wire);
        }
        full = full.min(cpu_secs() - t0);
    }

    let mut open = f64::MAX;
    for _ in 0..runs {
        let t0 = cpu_secs();
        for source in &sources {
            let session = IncrementalSession::new(source).expect("session");
            let wire = session.to_model_json("x.exp").expect("wire");
            std::hint::black_box(wire);
        }
        open = open.min(cpu_secs() - t0);
    }

    let mut edit = f64::MAX;
    for _ in 0..runs {
        // The sessions are opened outside the timed loop: the edit is
        // the LSP keystroke, not the document open.
        let mut sessions: Vec<IncrementalSession> = sources
            .iter()
            .map(|source| IncrementalSession::new(source).expect("session"))
            .collect();
        let t0 = cpu_secs();
        for (session, source) in sessions.iter_mut().zip(&sources) {
            let note = format!("-- incremental note\n{source}");
            session
                .apply_edit(0, 0, note.len() - source.len(), &note)
                .expect("edit");
            let wire = session.to_model_json("x.exp").expect("wire");
            std::hint::black_box(wire);
        }
        edit = edit.min(cpu_secs() - t0);
    }

    println!("  full parse + wire    : {:6.2} s", full);
    println!("  session open + wire  : {:6.2} s", open);
    println!(
        "  edit + wire          : {:6.2} s ({:.0}x the full parse)",
        edit,
        full / edit
    );
}
