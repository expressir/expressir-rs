//! Arena composition probe: pool occupancy/capacity and the final
//! normalized tree's node counts, for the packrat walker and the VM.
//!
//! Usage: `arena_probe <file.exp>`

use parsanol::portable::{compile_bytecode, parse_with_vm};
use parsanol::portable::{to_parslet_compatible, AstArena, AstNode, PortableParser};

fn count(a: &AstArena, n: &AstNode, c: &mut [usize; 6]) {
    match n {
        AstNode::Nil => c[0] += 1,
        AstNode::Bool(_) | AstNode::Int(_) | AstNode::Float(_) => c[1] += 1,
        AstNode::StringRef { .. } => c[2] += 1,
        AstNode::InputRef { .. } => c[3] += 1,
        AstNode::Array {
            pool_index,
            length,
        } => {
            c[4] += 1;
            for x in a.get_array(*pool_index as usize, *length as usize) {
                count(a, &x, c);
            }
        }
        AstNode::Hash {
            pool_index,
            length,
        } => {
            c[5] += 1;
            for (_k, v) in a.get_hash_items(*pool_index as usize, *length as usize) {
                count(a, &v, c);
            }
        }
        _ => {}
    }
}

fn report(name: &str, a: &AstArena, root: &AstNode, input: usize) {
    let (arr, hash, strs, strdata) = a.pool_stats();
    let mut c = [0usize; 6];
    count(a, root, &mut c);
    let mem = a.memory_usage();
    println!(
        "{name}: mem={mem}B ({:.1}x input) arr_len={arr} arr_cap={} hash_len={hash} str={strs} strdata={strdata}",
        mem as f64 / input as f64,
        a.capacity()
    );
    println!(
        "  tree: nil={} prim={} strref={} inputref={} array={} hash={}",
        c[0], c[1], c[2], c[3], c[4], c[5]
    );
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: arena_probe <file.exp>");
    let source = std::fs::read_to_string(&path).expect("read");
    let grammar = expressir::grammar().clone();

    // Packrat walker
    let mut wa = AstArena::for_input(source.len());
    wa.set_input(source.clone());
    let mut parser = PortableParser::new(&grammar, &source, &mut wa);
    let raw = parser.parse().expect("walker parse");
    report("walker raw", &wa, &raw, source.len());
    let norm = to_parslet_compatible(&raw, &mut wa, &source);
    report("walker norm", &wa, &norm, source.len());

    // Bytecode VM
    let program = compile_bytecode(grammar).expect("compile");
    let mut va = AstArena::for_input(source.len());
    va.set_input(source.clone());
    let res = parse_with_vm(&program, &source, &mut va).expect("vm parse");
    report("vm raw", &va, &res.value, source.len());
    let norm = to_parslet_compatible(&res.value, &mut va, &source);
    report("vm norm", &va, &norm, source.len());
}
