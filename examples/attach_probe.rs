//! Stage probe for remark attachment: the CPU split of the attached
//! pipeline on annotated schemas.
//!
//! Stages (each measured with process CPU time, load-immune, best-of-N
//! on a pristine wire rebuilt per arm):
//! - `scan`    — `remark::scan_with`: remark extraction only;
//! - `index`   — `attach::WireIndex::build`: the node span index;
//! - `tagged`  — `attach_tagged_remarks`: scan + index + the S1-S4
//!   strategy chain over the tagged remarks;
//! - `untagged`— `attach_untagged_remarks`: scan + index + the body
//!   comment lookups over the untagged remarks;
//! - `attach`  — both attach passes back to back on one wire;
//! - `full`    — parse + wire + both attach passes (the attached
//!   parse the LSP/FFI lanes run).
//!
//! Usage: `cargo run --release --example attach_probe -- [--reps N] <file.exp>...`
//!        (`--reps` defaults to 3; `--no-full` skips the parse arm.)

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
    use std::sync::OnceLock;
    use std::time::Instant;

    pub fn cpu_secs() -> f64 {
        static BASE: OnceLock<Instant> = OnceLock::new();
        let base = BASE.get_or_init(Instant::now);
        base.elapsed().as_secs_f64()
    }
}

fn cpu_secs() -> f64 {
    cpu::cpu_secs()
}

use expressir::attach::{attach_tagged_remarks, attach_untagged_remarks, WireIndex};
use expressir::ParsedTree;
use serde_json::Value;

fn wire_for(source: &str, path: &str) -> Value {
    ParsedTree::parse(source)
        .expect("parse")
        .to_model_json(path)
        .expect("wire")
}

fn best(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[0]
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut reps = 3usize;
    let mut run_full = true;
    let mut files: Vec<String> = Vec::new();
    while let Some(arg) = args.first() {
        match arg.as_str() {
            "--reps" => {
                args.remove(0);
                reps = args.first().expect("--reps N").parse().expect("--reps N");
                args.remove(0);
            }
            "--no-full" => {
                run_full = false;
                args.remove(0);
            }
            _ => {
                files.push(args.remove(0));
            }
        }
    }
    assert!(
        !files.is_empty(),
        "usage: attach_probe [--reps N] <file.exp>..."
    );

    for file in &files {
        let source = std::fs::read_to_string(file).expect("read input");
        let base_wire = wire_for(&source, file);

        let mut scan_ms = Vec::new();
        let mut index_ms = Vec::new();
        let mut tagged_ms = Vec::new();
        let mut untagged_ms = Vec::new();
        let mut attach_ms = Vec::new();
        let mut full_ms = Vec::new();
        let mut tagged_n = 0usize;
        let mut untagged_n = 0usize;

        for rep in 0..reps {
            // Rotate the stage order across reps so a load spike does not
            // land on the same stage every time.
            let order: [usize; 5] = match rep % 5 {
                0 => [0, 1, 2, 3, 4],
                1 => [1, 2, 3, 4, 0],
                2 => [2, 3, 4, 0, 1],
                3 => [3, 4, 0, 1, 2],
                _ => [4, 0, 1, 2, 3],
            };
            for stage in order {
                match stage {
                    0 => {
                        let t0 = cpu_secs();
                        let remarks = expressir::remark::scan_with(&source, false);
                        let t1 = cpu_secs();
                        scan_ms.push((t1 - t0) * 1e3);
                        tagged_n = remarks.iter().filter(|r| r.tag.is_some()).count();
                        untagged_n = remarks.iter().filter(|r| r.tag.is_none()).count();
                    }
                    1 => {
                        let t0 = cpu_secs();
                        let index = WireIndex::build(&base_wire, &source);
                        let t1 = cpu_secs();
                        index_ms.push((t1 - t0) * 1e3);
                        std::hint::black_box(index.entries.len());
                    }
                    2 => {
                        let mut wire = base_wire.clone();
                        let t0 = cpu_secs();
                        let attached = attach_tagged_remarks(&mut wire, &source, false);
                        let t1 = cpu_secs();
                        tagged_ms.push((t1 - t0) * 1e3);
                        std::hint::black_box(attached.len());
                    }
                    3 => {
                        let mut wire = base_wire.clone();
                        let t0 = cpu_secs();
                        let attached = attach_untagged_remarks(&mut wire, &source, false);
                        let t1 = cpu_secs();
                        untagged_ms.push((t1 - t0) * 1e3);
                        std::hint::black_box(attached.len());
                    }
                    4 => {
                        let mut wire = base_wire.clone();
                        let t0 = cpu_secs();
                        attach_tagged_remarks(&mut wire, &source, false);
                        let t1 = cpu_secs();
                        attach_untagged_remarks(&mut wire, &source, false);
                        let t2 = cpu_secs();
                        attach_ms.push((t1 - t0 + t2 - t1) * 1e3);
                        std::hint::black_box(wire);
                    }
                    _ => unreachable!(),
                }
            }
            if run_full {
                let t0 = cpu_secs();
                let mut wire = wire_for(&source, file);
                attach_tagged_remarks(&mut wire, &source, false);
                attach_untagged_remarks(&mut wire, &source, false);
                let t1 = cpu_secs();
                full_ms.push((t1 - t0) * 1e3);
                std::hint::black_box(wire);
            }
        }

        let med = |v: &mut Vec<f64>| median(v);
        println!(
            "{file}: {} KiB, {} tagged + {} untagged remarks",
            source.len() / 1024,
            tagged_n,
            untagged_n,
        );
        println!(
            "  scan {:.1} ms | index {:.1} ms | attach_tagged {:.1} ms | attach_untagged {:.1} ms",
            best(&mut scan_ms),
            best(&mut index_ms),
            best(&mut tagged_ms),
            best(&mut untagged_ms),
        );
        if run_full {
            println!(
                "  attach (tagged+untagged) {:.1} ms | full attached parse {:.1} ms",
                best(&mut attach_ms),
                med(&mut full_ms),
            );
        } else {
            println!("  attach (tagged+untagged) {:.1} ms", best(&mut attach_ms));
        }
    }
}
