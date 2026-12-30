//! Sub-stage CPU split of the raw-parse path over a file list: the
//! arena setup (`AstArena::for_input` + `set_input`), the bytecode VM
//! driven directly (the `ParsedTree::parse_vm` contract), the same
//! parse through `parse_with_vm` (which also materializes the
//! furthest-failure diagnostics), `ParsedTree::parse` (VM + normalize)
//! and the upstream `to_parslet_compatible` for reference. Phases run
//! per file with the order rotated, best-of-3 by process CPU time.
//!
//! `--stats`: per-file and total `AstArena::pool_stats` after the raw
//! VM parse, as a ratio of input bytes — the inputs to `for_input`'s
//! sizing heuristics.
//!
//! `--arena-ab`: A/B of `AstArena::for_input(len)` against
//! `AstArena::with_capacity(k * len)` (k = 1, 2, 3; the array pool is
//! `2 * capacity` entries) over the same corpus, best-of-3 by process
//! CPU time.
//!
//! Usage: `cargo run --release --example parse_stage_probe -- <file.exp>...`
//!        `cargo run --release --example parse_stage_probe -- --stats <file.exp>...`
//!        `cargo run --release --example parse_stage_probe -- --arena-ab <file.exp>...`

use expressir::ParsedTree;
use parsanol::portable::bytecode::{BytecodeVM, VMConfig};
use parsanol::portable::{compile_bytecode, parse_with_vm, AstArena};

#[cfg(unix)]
fn cpu_seconds() -> f64 {
    #[cfg(target_os = "macos")]
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 12;
    #[cfg(not(target_os = "macos"))]
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 2;
    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }
    extern "C" {
        fn clock_gettime(clk_id: i32, tp: *mut Timespec) -> i32;
    }
    let mut ts = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let rc = unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    assert_eq!(rc, 0, "clock_gettime(CLOCK_PROCESS_CPUTIME_ID) failed");
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

#[cfg(not(unix))]
fn cpu_seconds() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let program = compile_bytecode(expressir::grammar().clone()).expect("compile");

    if args.first().map(|s| s.as_str()) == Some("--stats") {
        let mut sums = [0usize; 4];
        let mut max_ratio = [0.0f64; 4];
        let mut total_bytes = 0usize;
        for p in &args[1..] {
            let source = std::fs::read_to_string(p).expect("read");
            let mut arena = AstArena::for_input(source.len());
            arena.set_input(source.to_string());
            let mut vm = BytecodeVM::new(&program, &source, &mut arena, VMConfig::default());
            let r = vm.run().expect("vm");
            assert_eq!(r.end_pos, source.len());
            let (a, h, s, d) = arena.pool_stats();
            let stats = [a, h, s, d];
            for ((sum, max), &stat) in sums.iter_mut().zip(max_ratio.iter_mut()).zip(stats.iter()) {
                *sum += stat;
                *max = (*max).max(stat as f64 / source.len() as f64);
            }
            total_bytes += source.len();
            if source.len() > 400_000 {
                println!(
                    "{} len={} stats={:?} cap={} mem={}",
                    p,
                    source.len(),
                    stats,
                    arena.capacity(),
                    arena.memory_usage()
                );
            }
            std::hint::black_box(&r.value);
        }
        println!(
            "totals bytes={total_bytes} array={} ({:.2}/B) hash={} ({:.2}/B) strings={} ({:.2}/B) string_data={} ({:.2}/B)",
            sums[0], sums[0] as f64 / total_bytes as f64,
            sums[1], sums[1] as f64 / total_bytes as f64,
            sums[2], sums[2] as f64 / total_bytes as f64,
            sums[3], sums[3] as f64 / total_bytes as f64,
        );
        println!(
            "max ratios per file: array={:.2}/B hash={:.2}/B strings={:.2}/B string_data={:.2}/B",
            max_ratio[0], max_ratio[1], max_ratio[2], max_ratio[3]
        );
        return;
    }

    if args.first().map(|s| s.as_str()) == Some("--arena-ab") {
        let sources: Vec<String> = args[1..]
            .iter()
            .map(|p| std::fs::read_to_string(p).expect("read"))
            .collect();
        let mut best = [f64::MAX; 4];
        for round in 0..3 {
            let mut tot = [0.0f64; 4];
            for source in &sources {
                let len = source.len();
                for (k, slot) in tot.iter_mut().enumerate() {
                    let c0 = cpu_seconds();
                    let mut arena = match k {
                        0 => AstArena::for_input(len),
                        1 => AstArena::with_capacity(len),
                        2 => AstArena::with_capacity(len * 2),
                        3 => AstArena::with_capacity(len * 3),
                        _ => unreachable!(),
                    };
                    arena.set_input(source.to_string());
                    let mut vm = BytecodeVM::new(&program, source, &mut arena, VMConfig::default());
                    let r = vm.run().expect("vm");
                    assert_eq!(r.end_pos, len);
                    std::hint::black_box(&r.value);
                    *slot += cpu_seconds() - c0;
                }
            }
            for (b, t) in best.iter_mut().zip(tot) {
                *b = b.min(t);
            }
            println!("round {round}: {:?}", tot);
        }
        println!(
            "best: for_input={:.3} with_cap(1)={:.3} with_cap(2)={:.3} with_cap(3)={:.3}",
            best[0], best[1], best[2], best[3]
        );
        return;
    }

    let sources: Vec<String> = args
        .iter()
        .map(|p| std::fs::read_to_string(p).expect("read"))
        .collect();
    let bytes: usize = sources.iter().map(|s| s.len()).sum();
    println!("{} files, {} bytes", sources.len(), bytes);

    // arena memory usage after a plain VM parse (the largest file).
    {
        let (idx, big) = sources
            .iter()
            .enumerate()
            .max_by_key(|(_, s)| s.len())
            .unwrap();
        let mut arena = AstArena::for_input(big.len());
        arena.set_input(big.to_string());
        let r = parse_with_vm(&program, big, &mut arena).unwrap();
        println!(
            "largest file idx={idx} len={} memory_usage={} len={} capacity={}",
            big.len(),
            arena.memory_usage(),
            arena.len(),
            arena.capacity()
        );
        std::hint::black_box(&r.value);
    }

    // 0 arena setup; 1 vm direct; 2 parse_with_vm; 3 ParsedTree::parse;
    // 4 upstream to_parslet_compatible over the raw tree.
    let mut best = [f64::MAX; 5];
    for round in 0..3 {
        let mut tot = [0.0f64; 5];
        for (i, source) in sources.iter().enumerate() {
            let order: [usize; 5] = if (i + round) % 2 == 0 {
                [0, 1, 2, 4, 3]
            } else {
                [3, 4, 2, 1, 0]
            };
            for step in order {
                let c0 = cpu_seconds();
                match step {
                    0 => {
                        let mut arena = AstArena::for_input(source.len());
                        arena.set_input(source.to_string());
                        std::hint::black_box(&arena);
                    }
                    1 => {
                        let mut arena = AstArena::for_input(source.len());
                        arena.set_input(source.to_string());
                        let mut vm =
                            BytecodeVM::new(&program, source, &mut arena, VMConfig::default());
                        let r = vm.run().expect("vm run");
                        assert_eq!(r.end_pos, source.len());
                        std::hint::black_box(&r.value);
                    }
                    2 => {
                        let mut arena = AstArena::for_input(source.len());
                        arena.set_input(source.to_string());
                        let r = parse_with_vm(&program, source, &mut arena).expect("vm");
                        assert_eq!(r.end_pos, source.len());
                        std::hint::black_box(&r.value);
                    }
                    3 => {
                        let tree = ParsedTree::parse(source).expect("parse");
                        std::hint::black_box(tree.root());
                    }
                    4 => {
                        let mut arena = AstArena::for_input(source.len());
                        arena.set_input(source.to_string());
                        let r = parse_with_vm(&program, source, &mut arena).expect("vm");
                        let root =
                            parsanol::portable::to_parslet_compatible(&r.value, &mut arena, source);
                        std::hint::black_box(&root);
                    }
                    _ => unreachable!(),
                }
                tot[step] += cpu_seconds() - c0;
            }
        }
        for s in 0..5 {
            best[s] = best[s].min(tot[s]);
        }
        println!(
            "round {round}: arena={:.3} vm_direct={:.3} parse_with_vm={:.3} normalize_delta={:.3} parsed_tree={:.3} upstream_norm_total={:.3}",
            tot[0], tot[1], tot[2], tot[3] - tot[2], tot[3], tot[4]
        );
    }
    println!(
        "best: arena={:.3} vm_direct={:.3} parse_with_vm={:.3} diag_delta={:.3} normalize_delta={:.3} parsed_tree={:.3} upstream_norm_total={:.3}",
        best[0],
        best[1],
        best[2],
        best[2] - best[1],
        best[3] - best[2],
        best[3],
        best[4]
    );
}
