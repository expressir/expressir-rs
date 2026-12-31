//! Navigation helpers over the parsanol arena AST.
//!
//! The Ruby-tier grammar serializes named rules as single-key hashes
//! (camelCase rule name → child value) and repetitions as arrays. These
//! helpers mirror the shapes the EXPRESS grammar produces without
//! forcing the extractor to pattern-match on `AstNode` variants.
//!
//! Every helper reads the arena through its borrowed accessors
//! (`hash_item`/`hash_item_at`, `array_item_at`/`array_iter_at`): the
//! owned counterparts (`get_hash_items`, `get_array`) allocate a `Vec`
//! and copy every key `String` per call, which dominated `model_json`
//! extraction (the walk issues many lookups per emitted node).

use parsanol::portable::{AstArena, AstNode};

/// Value stored under `key` in a hash node. Allocation-free: keys are
/// compared through their interned pool index (parsanol 1.8.40's
/// `hash_key_index_at`, O(1) per slot) and only the matched value is
/// resolved. The borrowed `hash_item` view is avoided: the engine
/// builds it lazily across the whole hash pool.
pub fn hash_get(arena: &AstArena, node: &AstNode, key: &str) -> Option<AstNode> {
    match node {
        AstNode::Hash { pool_index, length } => {
            let start = *pool_index as usize;
            for i in 0..*length as usize {
                let key_index = arena.hash_key_index_at(start, i);
                if arena.get_string(key_index as usize) == key {
                    return Some(arena.hash_item_at(start, i).1);
                }
            }
            None
        }
        _ => None,
    }
}

/// Number of pairs in a hash node (0 for anything else).
pub fn hash_len(node: &AstNode) -> usize {
    match node {
        AstNode::Hash { length, .. } => *length as usize,
        _ => 0,
    }
}

/// Iterate a hash node's `(key, value)` pairs in insertion order.
/// Keys borrow the arena's interned pool; values are resolved. Yields
/// nothing for non-hash nodes.
pub fn hash_iter<'a>(
    arena: &'a AstArena,
    node: &AstNode,
) -> impl Iterator<Item = (&'a str, AstNode)> + 'a {
    let (start, len) = match node {
        AstNode::Hash { pool_index, length } => (*pool_index as usize, *length as usize),
        _ => (0, 0),
    };
    (0..len).map(move |i| arena.hash_item_at(start, i))
}

/// Keys present in a hash node.
pub fn hash_keys(arena: &AstArena, node: &AstNode) -> Vec<String> {
    hash_iter(arena, node).map(|(k, _)| k.to_string()).collect()
}

/// All key-value pairs of a hash node, in insertion order.
pub fn hash_pairs(arena: &AstArena, node: &AstNode) -> Vec<(String, AstNode)> {
    hash_iter(arena, node)
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

/// Elements of an array node (empty for anything else).
pub fn array_items(arena: &AstArena, node: &AstNode) -> Vec<AstNode> {
    match node {
        AstNode::Array { pool_index, length } => arena
            .array_iter_at(*pool_index as usize, *length as usize)
            .collect(),
        _ => Vec::new(),
    }
}

/// Iterator over [`as_list`]'s elements without the intermediate `Vec`.
///
/// Arrays yield their elements (resolved), `Nil` yields nothing, and a
/// present non-array node yields itself — the grammar's maybe/one-or-more
/// wrapping collapses single occurrences.
pub struct ListIter<'a> {
    arena: &'a AstArena,
    start: usize,
    next: usize,
    end: usize,
    single: Option<AstNode>,
}

impl Iterator for ListIter<'_> {
    type Item = AstNode;

    #[inline]
    fn next(&mut self) -> Option<AstNode> {
        if let Some(single) = self.single.take() {
            return Some(single);
        }
        if self.next < self.end {
            let item = self.arena.array_item_at(self.start, self.next);
            self.next += 1;
            Some(item)
        } else {
            None
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = (self.end - self.next) + usize::from(self.single.is_some());
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for ListIter<'_> {}

/// Treat a node as a list, lazily (the iterator form of [`as_list`]).
pub fn list_items<'a>(arena: &'a AstArena, node: &AstNode) -> ListIter<'a> {
    match node {
        AstNode::Array { pool_index, length } => ListIter {
            arena,
            start: *pool_index as usize,
            next: 0,
            end: *length as usize,
            single: None,
        },
        AstNode::Nil => ListIter {
            arena,
            start: 0,
            next: 0,
            end: 0,
            single: None,
        },
        other => ListIter {
            arena,
            start: 0,
            next: 0,
            end: 0,
            single: Some(other.clone()),
        },
    }
}

/// A one-element list iterator over `node`.
pub fn single_item<'a>(arena: &'a AstArena, node: &AstNode) -> ListIter<'a> {
    ListIter {
        arena,
        start: 0,
        next: 0,
        end: 0,
        single: Some(node.clone()),
    }
}

/// Treat a node as a list. Arrays yield their elements; a present
/// non-array node yields itself (the grammar's maybe/one-or-more
/// wrapping collapses single occurrences); nil yields nothing.
pub fn as_list(arena: &AstArena, node: &AstNode) -> Vec<AstNode> {
    list_items(arena, node).collect()
}

/// Resolve a node to its source text: input refs slice the original
/// input, string refs read the interned pool.
pub fn text(arena: &AstArena, node: &AstNode) -> Option<String> {
    match node {
        AstNode::StringRef { pool_index } => {
            Some(arena.get_string(*pool_index as usize).to_string())
        }
        AstNode::InputRef { offset, length } => {
            let input = arena.get_input();
            input
                .get(*offset as usize..(*offset + *length) as usize)
                .map(|s| s.to_string())
        }
        _ => None,
    }
}

/// Depth-first first `str` found under `node` (hash values and array
/// elements in insertion order) — mirrors the builders'
/// extract_nested_text, minus the Parsanol::Slice special case.
pub fn nested_text(arena: &AstArena, node: &AstNode) -> Option<String> {
    match node {
        AstNode::Hash { .. } => {
            if let Some(s) = hash_get(arena, node, "str").and_then(|s| text(arena, &s)) {
                return Some(s);
            }
            hash_iter(arena, node).find_map(|(_, v)| nested_text(arena, &v))
        }
        AstNode::Array { .. } => list_items(arena, node).find_map(|v| nested_text(arena, &v)),
        _ => text(arena, node),
    }
}

/// Mirror of Builder#find_slice: the offset of the first input slice
/// under `node`, depth-first. A hash's `str` wins over its `spaces`;
/// `spaces` keys are otherwise skipped. Depth-capped like the Ruby.
pub fn first_slice_offset(arena: &AstArena, node: &AstNode, depth: usize) -> Option<u32> {
    if depth > 10 {
        return None;
    }
    match node {
        AstNode::InputRef { offset, .. } => Some(*offset),
        AstNode::Hash { pool_index, length } => {
            if let Some(AstNode::InputRef { offset, .. }) = hash_get(arena, node, "str").as_ref() {
                return Some(*offset);
            }
            let start = *pool_index as usize;
            for i in 0..*length as usize {
                let (key, value) = arena.hash_item_at(start, i);
                if key == "spaces" {
                    continue;
                }
                if let AstNode::InputRef { offset, .. } = value {
                    return Some(offset);
                }
                if let Some(found) = first_slice_offset(arena, &value, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        AstNode::Array { .. } => {
            list_items(arena, node).find_map(|v| first_slice_offset(arena, &v, depth + 1))
        }
        _ => None,
    }
}

/// Recursively yield every hash node reachable from `node`, including
/// `node` itself when it is a hash.
pub fn self_and_descendant_hashes(
    arena: &AstArena,
    node: &AstNode,
    out: &mut Vec<(String, AstNode)>,
) {
    match node {
        AstNode::Hash { pool_index, length } => {
            for i in 0..*length as usize {
                let (key, value) = arena.hash_item_at(*pool_index as usize, i);
                out.push((key.to_string(), value.clone()));
                self_and_descendant_hashes(arena, &value, out);
            }
        }
        AstNode::Array { .. } => {
            for item in list_items(arena, node) {
                self_and_descendant_hashes(arena, &item, out);
            }
        }
        _ => {}
    }
}

/// The end offset (offset + length) of the LAST input slice under
/// `node`, depth-first from the last child — the complement of
/// `first_slice_offset`; together the two bound a subtree's byte span.
/// `spaces` keys are skipped, mirroring `first_slice_offset`.
pub fn last_slice_end(arena: &AstArena, node: &AstNode, depth: usize) -> Option<u32> {
    if depth > 10 {
        return None;
    }
    match node {
        AstNode::InputRef { offset, length } => Some(offset + length),
        AstNode::Hash { pool_index, length } => {
            let mut end = None;
            let start = *pool_index as usize;
            for i in 0..*length as usize {
                let (key, value) = arena.hash_item_at(start, i);
                if key == "spaces" {
                    continue;
                }
                if let AstNode::InputRef { offset, length } = value {
                    end = Some(offset + length);
                } else if let Some(found) = last_slice_end(arena, &value, depth + 1) {
                    end = Some(found);
                }
            }
            end
        }
        AstNode::Array { .. } => {
            let mut end = None;
            for v in list_items(arena, node) {
                if let Some(found) = last_slice_end(arena, &v, depth + 1) {
                    end = Some(found);
                }
            }
            end
        }
        _ => None,
    }
}
