//! rs#1134 profiling probe: VM vs packrat time, opcode histogram,
//! memo counters and arena pool composition on the SRL files.
//!
//! Usage: `vm_profile <file.exp>...`

use std::collections::HashMap;
use std::time::Instant;

use parsanol::portable::bytecode::vm::{BytecodeVM, VMConfig};
use parsanol::portable::bytecode::{compile_bytecode, Instruction, Opcode, Program};
use parsanol::portable::{AstArena, Atom, Grammar, PortableParser};

fn rule_name(grammar: &Grammar, atom_idx: usize) -> String {
    match grammar.get_atom(atom_idx) {
        Some(Atom::Named { name, .. }) => name.clone(),
        Some(Atom::Entity { atom }) => match grammar.get_atom(*atom) {
            Some(Atom::Named { name, .. }) => name.clone(),
            _ => format!("entity->{atom}"),
        },
        Some(other) => format!("{other:?}").chars().take(24).collect(),
        None => format!("atom{atom_idx}"),
    }
}

/// Control-flow successors inside one rule body (the same edges
/// `compute_rule_memoizable` walks).
fn successors(program: &Program, pc: usize) -> Vec<usize> {
    let n = program.instruction_count();
    let Some(instr) = program.get_instruction(pc) else {
        return Vec::new();
    };
    let next = pc + 1;
    let jump = |offset: i32| pc as i64 + 1 + offset as i64;
    let in_range = |t: i64| -> Option<usize> { (t >= 0 && t < n as i64).then_some(t as usize) };
    match instr {
        Instruction::Jump { offset } => in_range(jump(*offset)).into_iter().collect(),
        Instruction::Choice { offset }
        | Instruction::PredChoice { offset }
        | Instruction::TestChar { offset, .. }
        | Instruction::TestSet { offset, .. }
        | Instruction::TestAny { offset, .. } => {
            let mut v = Vec::new();
            if next < n {
                v.push(next);
            }
            if let Some(t) = in_range(jump(*offset)) {
                v.push(t);
            }
            v
        }
        Instruction::Commit { offset }
        | Instruction::PartialCommit { offset }
        | Instruction::BackCommit { offset } => {
            in_range(jump(*offset)).into_iter().collect()
        }
        Instruction::ByteDispatch { table_idx } => {
            let mut v = Vec::new();
            if next < n {
                v.push(next);
            }
            if let Some(table) = program.get_dispatch_table(*table_idx) {
                for &off in table.iter() {
                    if off != 0 {
                        if let Some(t) = in_range(jump(off)) {
                            v.push(t);
                        }
                    }
                }
            }
            v
        }
        Instruction::Call { .. }
        | Instruction::InvokeDynamic { .. }
        | Instruction::Custom { .. }
        | Instruction::Throw { .. }
        | Instruction::End => {
            if next < n {
                vec![next]
            } else {
                Vec::new()
            }
        }
        Instruction::Return | Instruction::ThrowRec { .. } => Vec::new(),
        _ => {
            if next < n {
                vec![next]
            } else {
                Vec::new()
            }
        }
    }
}

/// Rule call graph + cycle membership + static call-site counts.
struct CallGraph {
    /// Rule entry pc -> successor rule entry pcs it can call.
    edges: HashMap<usize, Vec<usize>>,
    /// entry pc -> number of static Call instructions targeting it.
    call_sites: HashMap<usize, usize>,
    /// entry pcs that lie on a call-graph cycle (self-reachable).
    cyclic: HashMap<usize, bool>,
}

fn build_graph(program: &Program) -> CallGraph {
    let n = program.instruction_count();
    let mut entries: Vec<usize> = program.rule_addresses().values().copied().collect();
    entries.push(program.entry_point());
    entries.sort_unstable();
    entries.dedup();
    let entry_set: HashMap<usize, usize> = entries.iter().enumerate().map(|(i, &e)| (e, i)).collect();

    let mut call_sites: HashMap<usize, usize> = HashMap::new();
    for pc in 0..n {
        if let Some(Instruction::Call { offset }) = program.get_instruction(pc) {
            let t = pc as i64 + 1 + *offset as i64;
            if t >= 0 {
                *call_sites.entry(t as usize).or_insert(0) += 1;
            }
        }
    }

    let mut edges: HashMap<usize, Vec<usize>> = HashMap::new();
    for &entry in &entries {
        let mut seen = vec![false; n];
        let mut stack = vec![entry];
        let mut callees: Vec<usize> = Vec::new();
        while let Some(pc) = stack.pop() {
            if pc >= n || seen[pc] {
                continue;
            }
            seen[pc] = true;
            if let Some(Instruction::Call { offset }) = program.get_instruction(pc) {
                let t = pc as i64 + 1 + *offset as i64;
                if t >= 0 && (t as usize) < n {
                    callees.push(t as usize);
                }
            }
            for s in successors(program, pc) {
                stack.push(s);
            }
        }
        callees.sort_unstable();
        callees.dedup();
        edges.insert(entry, callees);
    }

    // Self-reachability over the call graph (simple DFS per entry — the
    // graph is small: a few thousand entries, edges sparse).
    let mut cyclic: HashMap<usize, bool> = HashMap::new();
    for &entry in &entries {
        let mut seen: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut stack: Vec<usize> = edges.get(&entry).cloned().unwrap_or_default();
        let mut on_cycle = false;
        while let Some(node) = stack.pop() {
            if node == entry {
                on_cycle = true;
                break;
            }
            if !seen.insert(node) {
                continue;
            }
            if let Some(next) = edges.get(&node) {
                stack.extend(next.iter().copied());
            }
        }
        cyclic.insert(entry, on_cycle);
    }
    let _ = entry_set;
    CallGraph {
        edges,
        call_sites,
        cyclic,
    }
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    assert!(!paths.is_empty(), "usage: vm_profile <file.exp>...");

    let grammar = expressir::grammar();
    let program = compile_bytecode(grammar.clone()).expect("bytecode compile");
    println!(
        "program: instructions={} rules={} memoizable={:?}",
        program.instruction_count(),
        program.rule_addresses().len(),
        program.memoizable_rule_count()
    );

    // Opcode discriminant -> name map from the program's own instructions.
    let mut opnames: HashMap<u8, String> = HashMap::new();
    for i in 0..program.instruction_count() {
        if let Some(instr) = program.get_instruction(i) {
            let op: Opcode = instr.opcode();
            opnames.insert(op as u8, format!("{op:?}"));
        }
    }
    let mut pc_names: HashMap<usize, String> = HashMap::new();
    for (atom_idx, pc) in program.rule_addresses() {
        pc_names.insert(*pc, rule_name(grammar, *atom_idx));
    }
    let graph = build_graph(&program);
    let cyclic_entries = graph.cyclic.values().filter(|b| **b).count();
    println!(
        "call graph: entries={} cyclic={} reachable_rule_entries={}",
        graph.cyclic.len(),
        cyclic_entries,
        graph.edges.values().map(|v| v.len()).sum::<usize>()
    );
    let skip_packrat = std::env::var_os("SKIP_PACKRAT").is_some();

    for path in &paths {
        let source = std::fs::read_to_string(path).expect("read");
        println!("\n=== {} ({} B) ===", path, source.len());

        // Packrat walker
        if !skip_packrat {
            let mut arena = AstArena::for_input(source.len());
            arena.set_input(source.clone());
            let t = Instant::now();
            let mut parser = PortableParser::new(grammar, &source, &mut arena);
            let _pk = parser.parse().expect("packrat parse");
            let pk_t = t.elapsed().as_secs_f64();
            let (pa, ph, ps, pd) = arena.pool_stats();
            println!(
                "packrat: {:.3}s arena={}MB({}B) pools array={}/{} hash={} str={}/{}B",
                pk_t,
                arena.memory_usage() / 1048576,
                arena.memory_usage(),
                pa,
                arena.capacity(),
                ph,
                ps,
                pd
            );
        }

        // VM with profiling
        let mut vm_arena = AstArena::for_input(source.len());
        vm_arena.set_input(source.clone());
        let vm_t;
        let backtracks;
        let mut opcode_rows: Vec<(String, u64)> = Vec::new();
        let mut total_instr = 0u64;
        let mut per_rule_rows: Vec<(usize, String, u64, u64, u64)> = Vec::new();
        let mut memo: Option<parsanol::portable::bytecode::MemoStats> = None;
        {
            let mut vm = BytecodeVM::new(&program, &source, &mut vm_arena, VMConfig::default());
            vm.enable_profiling();
            let t = Instant::now();
            let _r = vm.run().expect("vm parse");
            vm_t = t.elapsed().as_secs_f64();
            backtracks = vm.backtrack_count();
            memo = vm.memo_stats();
            if let Some(counts) = vm.opcode_counts() {
                total_instr = counts.iter().sum();
                for (i, &c) in counts.iter().enumerate() {
                    if c > 0 {
                        let name = opnames
                            .get(&(i as u8))
                            .cloned()
                            .unwrap_or_else(|| format!("op{i}"));
                        opcode_rows.push((name, c));
                    }
                }
                opcode_rows.sort_by_key(|r| std::cmp::Reverse(r.1));
            }
            if let Some(per) = vm.memo_per_rule() {
                for (pc, st) in per.iter().enumerate() {
                    if st.calls > 0 {
                        let name = pc_names
                            .get(&pc)
                            .cloned()
                            .unwrap_or_else(|| format!("pc{pc}"));
                        per_rule_rows.push((pc, name, st.calls, st.hits, st.stores));
                    }
                }
            }
        }
        let (va, vh, vs, vd) = vm_arena.pool_stats();
        println!(
            "vm:      {:.3}s arena={}MB({}B) pools array={}/{} hash={} str={}/{}B backtracks={}",
            vm_t,
            vm_arena.memory_usage() / 1048576,
            vm_arena.memory_usage(),
            va,
            vm_arena.capacity(),
            vh,
            vs,
            vd,
            backtracks
        );
        if let Some(s) = memo {
            println!(
                "memo: lookups={} hits_ok={} misses={} stores_ok={} skipped={} max={} final={} init_cap={} gated={}",
                s.lookups,
                s.hits_success,
                s.misses,
                s.stores_success,
                s.stores_skipped,
                s.max_entries,
                s.final_entries,
                s.initial_capacity,
                s.gated_rules
            );
        }
        println!(
            "opcodes: total={} ({:.1} ns/instr)",
            total_instr,
            vm_t * 1e9 / total_instr.max(1) as f64
        );
        for (name, c) in opcode_rows.iter().take(14) {
            println!(
                "  {:10} {:6.02}%  {}",
                c,
                *c as f64 * 100.0 / total_instr.max(1) as f64,
                name
            );
        }

        per_rule_rows.sort_by_key(|r| std::cmp::Reverse(r.2));
        let mut zero_hit_calls = 0u64;
        let mut zero_hit_rules = 0usize;
        let mut total_calls = 0u64;
        let mut cyclic_calls = 0u64;
        let mut cyclic_hits = 0u64;
        let mut acyclic_calls = 0u64;
        let mut acyclic_hits = 0u64;
        for (pc, _, calls, hits, _) in &per_rule_rows {
            total_calls += calls;
            if *hits == 0 {
                zero_hit_calls += calls;
                zero_hit_rules += 1;
            }
            if graph.cyclic.get(pc).copied().unwrap_or(false) {
                cyclic_calls += calls;
                cyclic_hits += hits;
            } else {
                acyclic_calls += calls;
                acyclic_hits += hits;
            }
        }
        println!(
            "rule memo: distinct_called={} zero_hit_rules={} zero_hit_calls={} ({:.1}% of calls)",
            per_rule_rows.len(),
            zero_hit_rules,
            zero_hit_calls,
            zero_hit_calls as f64 * 100.0 / total_calls.max(1) as f64
        );
        println!(
            "  cyclic rules:   calls={} ({:.1}%) hits={} ({:.1}%)",
            cyclic_calls,
            cyclic_calls as f64 * 100.0 / total_calls.max(1) as f64,
            cyclic_hits,
            cyclic_hits as f64 * 100.0 / (cyclic_hits + acyclic_hits).max(1) as f64
        );
        println!(
            "  acyclic rules:  calls={} ({:.1}%) hits={} ({:.1}%)",
            acyclic_calls,
            acyclic_calls as f64 * 100.0 / total_calls.max(1) as f64,
            acyclic_hits,
            acyclic_hits as f64 * 100.0 / (cyclic_hits + acyclic_hits).max(1) as f64
        );
        for (pc, name, calls, hits, stores) in per_rule_rows.iter().take(20) {
            println!(
                "  rule {:38} calls={:9} hits={:9} stores={:9} cyclic={} sites={} ({:.1}% hits)",
                name,
                calls,
                hits,
                stores,
                graph.cyclic.get(pc).copied().unwrap_or(false),
                graph.call_sites.get(pc).copied().unwrap_or(0),
                *hits as f64 * 100.0 / (*calls).max(1) as f64
            );
        }
    }
}
