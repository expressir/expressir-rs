//! Walker-vs-VM parity over a file list: `ParsedTree::parse` (VM-first)
//! must yield the same normalized tree and the same wire JSON as the
//! packrat walker path on every file.
//!
//! Usage: `vm_model_parity <file.exp>...`

use expressir::ParsedTree;
use parsanol::portable::{to_parslet_compatible, AstArena, AstNode, PortableParser};

/// Content-based deep equality across two arenas (pool indexes differ
/// by interning order, so every ref is resolved to its content).
fn deep_equal(a: &AstArena, x: &AstNode, b: &AstArena, y: &AstNode) -> bool {
    match (x, y) {
        (AstNode::Nil, AstNode::Nil) => true,
        (AstNode::Bool(p), AstNode::Bool(q)) => p == q,
        (AstNode::Int(p), AstNode::Int(q)) => p == q,
        (AstNode::Float(p), AstNode::Float(q)) => p == q,
        (AstNode::StringRef { pool_index: p }, AstNode::StringRef { pool_index: q }) => {
            a.get_string(*p as usize) == b.get_string(*q as usize)
        }
        (
            AstNode::InputRef {
                offset: po,
                length: pl,
            },
            AstNode::InputRef {
                offset: qo,
                length: ql,
            },
        ) => {
            // Both trees are built over the same source string, so an
            // input ref must carry the exact offset as well as length:
            // offsets feed first_slice_offset/last_slice_end and the
            // wire's source/source_offset stamps.
            po == qo && pl == ql
        }
        (
            AstNode::Array {
                pool_index: p,
                length: pl,
            },
            AstNode::Array {
                pool_index: q,
                length: ql,
            },
        ) => {
            pl == ql
                && a.get_array(*p as usize, *pl as usize)
                    .iter()
                    .zip(b.get_array(*q as usize, *ql as usize).iter())
                    .all(|(xi, yi)| deep_equal(a, xi, b, yi))
        }
        (
            AstNode::Hash {
                pool_index: p,
                length: pl,
            },
            AstNode::Hash {
                pool_index: q,
                length: ql,
            },
        ) => {
            pl == ql && {
                let ah = a.get_hash_items(*p as usize, *pl as usize);
                let bh = b.get_hash_items(*q as usize, *ql as usize);
                ah.iter()
                    .all(|(k, v)| bh.iter().any(|(k2, v2)| k == k2 && deep_equal(a, v, b, v2)))
            }
        }
        _ => false,
    }
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    assert!(!paths.is_empty(), "usage: vm_model_parity <file.exp>...");
    let grammar = expressir::grammar().clone();

    let mut files = 0usize;
    let mut tree_eq = 0usize;
    let mut json_eq = 0usize;
    let mut fails = 0usize;

    for path in &paths {
        let source = std::fs::read_to_string(path).expect("read");
        files += 1;

        // Packrat walker, normalized the way ParsedTree::parse shapes it.
        let mut wa = AstArena::for_input(source.len());
        wa.set_input(source.clone());
        let mut parser = PortableParser::new(&grammar, &source, &mut wa);
        let raw = match parser.parse() {
            Ok(r) => r,
            Err(e) => {
                println!("{path}: walker FAILED {e:?}");
                fails += 1;
                continue;
            }
        };
        let walker_root = to_parslet_compatible(&raw, &mut wa, &source);

        // The public entry — VM-first, walker fallback.
        let tree = match ParsedTree::parse(&source) {
            Ok(t) => t,
            Err(e) => {
                println!("{path}: ParsedTree::parse FAILED {e:?}");
                fails += 1;
                continue;
            }
        };

        let teq = deep_equal(&wa, &walker_root, tree.arena(), tree.root());
        tree_eq += teq as usize;

        let walker_json = expressir::model_json(&wa, &walker_root, "x.exp");
        let vm_json = tree.to_model_json("x.exp");
        let jeq = match (&walker_json, &vm_json) {
            (Ok(a), Ok(b)) => {
                serde_json::to_string(a).expect("render a")
                    == serde_json::to_string(b).expect("render b")
            }
            (Err(_), Err(_)) => true,
            _ => false,
        };
        json_eq += jeq as usize;

        if !teq || !jeq {
            println!("{path}: tree_equal={teq} model_json_equal={jeq}");
        }
    }

    println!(
        "files={files} tree_equal={tree_eq}/{files} model_json_equal={json_eq}/{files} failures={fails}"
    );
    if tree_eq != files || json_eq != files || fails != 0 {
        std::process::exit(1);
    }
}
