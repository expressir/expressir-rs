//! VM memo + arena probe: counts lookups/hits/stores and pool lens
//! for one file, `rounds` times.
//!
//! Usage: `memo_probe <file.exp> [rounds]`

use std::time::Instant;

use parsanol::portable::bytecode::vm::{BytecodeVM, VMConfig};
use parsanol::portable::{compile_bytecode, AstArena};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: memo_probe <file.exp> [rounds]");
    let rounds: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(3);
    let source = std::fs::read_to_string(&path).expect("read");
    let program = compile_bytecode(expressir::grammar().clone()).expect("compile");
    for round in 0..rounds {
        let mut arena = AstArena::for_input(source.len());
        arena.set_input(source.clone());
        let t = Instant::now();
        let mut vm = BytecodeVM::new(&program, &source, &mut arena, VMConfig::default());
        vm.enable_profiling();
        let r = vm.run().expect("vm parse");
        let dt = t.elapsed().as_secs_f64();
        let s = vm.memo_stats().expect("profiling");
        let (arr, hash) = arena.pool_lens();
        println!(
            "round {round}: {dt:.3}s end={} lookups={} hits={} misses={} stores={} max={} gated={} arr={}/{} hash={} mem={}",
            r.end_pos,
            s.lookups,
            s.hits_success,
            s.misses,
            s.stores_success,
            s.max_entries,
            s.gated_rules,
            arr,
            arena.capacity(),
            hash,
            arena.memory_usage()
        );
    }
}
