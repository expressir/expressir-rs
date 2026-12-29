//! A/B bench: `ParsedTree::parse` over a file list, `rounds` passes.
//! Each round re-reads nothing (sources preloaded) and parses every
//! file once through the crate's public parse entry, reporting the
//! summed wall time and the summed arena `memory_usage()`.
//!
//! Usage: `vm_adopt_bench <rounds> <file.exp>...`

use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let rounds: usize = args
        .next()
        .and_then(|s| s.parse().ok())
        .expect("usage: vm_adopt_bench <rounds> <file.exp>...");
    let paths: Vec<String> = args.collect();
    assert!(
        !paths.is_empty(),
        "usage: vm_adopt_bench <rounds> <file.exp>..."
    );
    let sources: Vec<String> = paths
        .iter()
        .map(|p| std::fs::read_to_string(p).expect("read"))
        .collect();
    let bytes: usize = sources.iter().map(|s| s.len()).sum();
    for r in 0..rounds {
        let t0 = Instant::now();
        let mut arenas = 0usize;
        let mut ok = 0usize;
        for s in &sources {
            let tree = expressir::ParsedTree::parse(s).expect("parse");
            arenas += tree.arena().memory_usage();
            std::hint::black_box(&tree);
            ok += 1;
        }
        println!(
            "round {} parse={:.3}s files={} bytes={} sum_arena={}B",
            r,
            t0.elapsed().as_secs_f64(),
            ok,
            bytes,
            arenas
        );
    }
}
