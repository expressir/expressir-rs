//! The allocation-lean normalizer, kept as the test-only regression
//! oracle for parsanol's `to_parslet_compatible`.
//!
//! The production parse path (`ParsedTree`, the incremental VM session)
//! delegates to parsanol's `portable::to_parslet_compatible` /
//! `NormalizeCache`; parsanol 1.8.40's rewrite picked up the
//! key-indexed, allocation-lean approach that originated here and
//! measures slightly faster, so this module is compiled under
//! `cfg(test)` only. Its unit test compares it against the upstream
//! function — deep-equal trees and byte-equal `model_json` wires — on
//! every `tests/fixtures` document and on the files named by
//! `INCREMENTAL_EXTRA_CORPUS` when set, which is what made the
//! delegation safe.
//!
//! History: the original port replaced parsanol 1.8.34's
//! `to_parslet_compatible`, whose stage cost on the SRL corpus
//! (TODO.expressir-rs/README, expressir#983) was ~1.8 s CPU of a ~5 s
//! parse→wire pipeline — ~2/3 inside the allocator: the owned arena
//! accessors (`get_array` — a `Vec` clone per visit; `get_hash_items` —
//! a `String` copy per key; `tag_text` — a `String` per tag probe),
//! a `String` per token it never joins, and a `HashMap` per sequence
//! node. This module was a line-for-line port of its semantics over
//! the arena's borrowed accessors (`array_item_at`, `hash_item_at`);
//! on parsanol 1.8.40 the key identity is the interned pool index
//! (`hash_key_index_at` / `hash_pair_indexed_at`) and single-key wraps
//! use `store_hash_indexed_key`, and the borrowed `hash_item` view is
//! never touched (the engine builds it lazily across the whole hash
//! pool and drops it on every pool write). The version is pinned
//! (`parsanol = "=1.8.40"` in Cargo.toml).

use parsanol::portable::{AstArena, AstNode};

/// Normalize `node` to parslet-compatible shapes. Semantically
/// identical to `parsanol::portable::to_parslet_compatible(node, arena,
/// input)`.
pub(crate) fn to_parslet_compatible(node: &AstNode, arena: &mut AstArena, input: &str) -> AstNode {
    Transform::new(arena, input).transform(node, false)
}

/// Whether a shape tag is one of the two special repetition wrappers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tag {
    Maybe,
    Repetition,
    Other,
}

/// A string-valued node's text, borrowed from the input or the
/// interned pool. `None` for non-string nodes and out-of-range input
/// refs.
#[inline]
fn node_text<'a>(node: &AstNode, arena: &'a AstArena) -> Option<&'a str> {
    match node {
        AstNode::StringRef { pool_index } => Some(arena.get_string(*pool_index as usize)),
        AstNode::InputRef { offset, length } => {
            let start = *offset as usize;
            let end = start + *length as usize;
            arena.get_input().get(start..end)
        }
        _ => None,
    }
}

#[inline]
fn is_tag_node(node: &AstNode, arena: &AstArena) -> bool {
    node_text(node, arena).is_some_and(|s| s.starts_with(':'))
}

/// First-element tag of an array-like shape probe: `:maybe`,
/// `:repetition`, or some other `:`-prefixed tag.
#[inline]
fn tag_kind(node: &AstNode, arena: &AstArena) -> Option<Tag> {
    let s = node_text(node, arena)?;
    if !s.starts_with(':') {
        return None;
    }
    Some(match s {
        ":maybe" => Tag::Maybe,
        ":repetition" => Tag::Repetition,
        _ => Tag::Other,
    })
}

/// Tag kind of an array node's first item (`:maybe`, `:repetition`, or
/// another `:`-prefixed tag). `None` for non-arrays, empty arrays, and
/// arrays whose first item is not a tag string.
fn array_tag(node: &AstNode, arena: &AstArena) -> Option<Tag> {
    let AstNode::Array { pool_index, length } = node else {
        return None;
    };
    if *length == 0 {
        return None;
    }
    let first = arena.array_item_at(*pool_index as usize, 0);
    tag_kind(&first, arena)
}

/// Empty string node (zero-length input ref or empty interned string).
fn is_empty_string_node(node: &AstNode, arena: &AstArena) -> bool {
    match node {
        AstNode::InputRef { length, .. } => *length == 0,
        AstNode::StringRef { pool_index } => arena.get_string(*pool_index as usize).is_empty(),
        _ => false,
    }
}

/// Single-pair hash carrying the interned key `key_index`.
///
/// Works on the interned key's pool index through `hash_key_index_at`
/// (parsanol 1.8.40): equal key text implies equal index, and the
/// borrowed `hash_item` view — which the engine builds lazily across
/// the whole hash pool and drops on every pool write — is never
/// touched (interleaving it with the stores below was quadratic).
fn is_hash_with_key(node: &AstNode, key_index: u32, arena: &AstArena) -> bool {
    if let AstNode::Hash { pool_index, length } = node {
        if *length == 1 {
            return arena.hash_key_index_at(*pool_index as usize, 0) == key_index;
        }
    }
    false
}

/// Every element of an array node is a single-key hash carrying the
/// interned key `key_index` (an empty array is not).
fn array_all_hash_with_key(node: &AstNode, key_index: u32, arena: &AstArena) -> bool {
    let AstNode::Array { pool_index, length } = node else {
        return false;
    };
    let len = *length as usize;
    if len == 0 {
        return false;
    }
    let start = *pool_index as usize;
    (0..len).all(|i| {
        let item = arena.array_item_at(start, i);
        is_hash_with_key(&item, key_index, arena)
    })
}

/// A capture whose raw child is an ABSENT optional (`[":maybe"]`
/// tagged empty array) flattens to nil, never "" — the named-maybe arm
/// of CanFlatten#flatten.
fn raw_value_is_absent_maybe(value: &AstNode, arena: &AstArena) -> bool {
    if !matches!(array_tag(value, arena), Some(Tag::Maybe)) {
        return false;
    }
    let AstNode::Array { pool_index, length } = value else {
        return false;
    };
    let start = *pool_index as usize;
    (0..*length as usize).all(|i| {
        let item = arena.array_item_at(start, i);
        is_tag_node(&item, arena)
    })
}

/// Ruby `CanFlatten#flatten_repetition`: flatten one level of nested
/// arrays, keep only hash items when any is present, else join the
/// string items.
fn flatten_repetition(items: &[AstNode], arena: &mut AstArena, input: &str) -> AstNode {
    // Fast path: a repetition whose items carry no nested array has
    // nothing to splice — normalize the slice in place instead of
    // cloning it into a scratch `Vec`.
    if !items
        .iter()
        .any(|item| matches!(item, AstNode::Array { .. }))
    {
        return flatten_repetition_flat(items, arena, input);
    }
    let mut flat: Vec<AstNode> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            AstNode::Array { pool_index, length } => {
                flat.extend(arena.array_iter_at(*pool_index as usize, *length as usize));
            }
            other => flat.push(other.clone()),
        }
    }
    flatten_repetition_flat(&flat, arena, input)
}

/// [`flatten_repetition`] over an already-flat item list (no nested
/// arrays left to splice).
fn flatten_repetition_flat(flat: &[AstNode], arena: &mut AstArena, input: &str) -> AstNode {
    if flat.is_empty() {
        return store_array_node(&[], arena);
    }
    // Parslet flatten law (V3, ruby#231): when any iteration is a map,
    // keep exactly the map iterations and drop text/other items.
    if flat.iter().any(|item| matches!(item, AstNode::Hash { .. })) {
        if flat.iter().all(|item| matches!(item, AstNode::Hash { .. })) {
            return store_array_node(flat, arena);
        }
        let hashes: Vec<AstNode> = flat
            .iter()
            .filter(|item| matches!(item, AstNode::Hash { .. }))
            .cloned()
            .collect();
        return store_array_node(&hashes, arena);
    }
    let mut parts: Vec<StrPart> = Vec::with_capacity(flat.len());
    let mut first_input_offset: Option<u32> = None;
    let mut next_expected: Option<u32> = None;
    let mut contiguous = true;
    for item in flat {
        match item {
            AstNode::InputRef { offset, length } => {
                if first_input_offset.is_none() {
                    first_input_offset = Some(*offset);
                }
                if next_expected.is_some_and(|expected| expected != *offset) {
                    contiguous = false;
                }
                next_expected = Some(offset + length);
                let start = *offset as usize;
                let end = start + *length as usize;
                if input.get(start..end).is_some() {
                    parts.push(StrPart::Input { start, end });
                }
            }
            AstNode::StringRef { pool_index } => {
                let s = arena.get_string(*pool_index as usize);
                if !s.starts_with(':') {
                    if !s.is_empty() {
                        contiguous = false;
                    }
                    parts.push(StrPart::Pool(*pool_index as usize));
                }
            }
            _ => return store_array_node(flat, arena),
        }
    }
    join_string_parts(&parts, input, first_input_offset, contiguous, arena)
}

fn store_array_node(items: &[AstNode], arena: &mut AstArena) -> AstNode {
    let (pool_index, length) = arena.store_array(items);
    AstNode::Array { pool_index, length }
}

/// One string token of a join, stored without copying: an input slice
/// range or an interned-pool index. Resolved only when the joined
/// string is actually built.
enum StrPart {
    Input { start: usize, end: usize },
    Pool(usize),
}

/// A short owned copy of a `&str` for the cases where an arena borrow
/// must end before the arena is mutated (interning a pool string).
struct StackText {
    buf: [u8; 64],
    len: usize,
    heap: Option<String>,
}

impl StackText {
    fn new(s: &str) -> Self {
        if s.len() <= 64 {
            let mut buf = [0u8; 64];
            buf[..s.len()].copy_from_slice(s.as_bytes());
            Self {
                buf,
                len: s.len(),
                heap: None,
            }
        } else {
            Self {
                buf: [0u8; 64],
                len: 0,
                heap: Some(s.to_string()),
            }
        }
    }

    fn as_str(&self) -> &str {
        match &self.heap {
            Some(heap) => heap.as_str(),
            // SAFETY: `new` copies `s[..len]` byte-for-byte from a
            // valid `&str` and nothing mutates `buf` afterwards, so
            // `buf[..len]` is valid UTF-8.
            None => unsafe { std::str::from_utf8_unchecked(&self.buf[..self.len]) },
        }
    }
}

fn join_string_parts(
    parts: &[StrPart],
    input: &str,
    first_input_offset: Option<u32>,
    contiguous: bool,
    arena: &mut AstArena,
) -> AstNode {
    if parts.len() == 1 {
        return match &parts[0] {
            StrPart::Input { start, end } => {
                let s = input.get(*start..*end).unwrap_or("");
                match first_input_offset {
                    Some(offset) => arena.intern_string_with_offset(s, offset),
                    None => arena.intern_string(s),
                }
            }
            StrPart::Pool(pool_index) => {
                let text = StackText::new(arena.get_string(*pool_index));
                match first_input_offset {
                    Some(offset) => arena.intern_string_with_offset(text.as_str(), offset),
                    None => arena.intern_string(text.as_str()),
                }
            }
        };
    }
    let total: usize = parts
        .iter()
        .map(|part| match part {
            StrPart::Input { start, end } => end - start,
            StrPart::Pool(pool_index) => arena.get_string(*pool_index).len(),
        })
        .sum();
    let mut joined = String::with_capacity(total);
    for part in parts {
        match part {
            StrPart::Input { start, end } => joined.push_str(&input[*start..*end]),
            StrPart::Pool(pool_index) => joined.push_str(arena.get_string(*pool_index)),
        }
    }
    // Only a consecutive input-slice run decodes exactly from the raw
    // input; across a consumed-but-valueless gap (Ignore/Trivia) the
    // offset-preserved InputRef would read the gap's bytes. Ruby keeps
    // the concatenated string — ride the pool when in doubt.
    match (contiguous, first_input_offset) {
        (true, Some(offset)) => arena.intern_string_with_offset(&joined, offset),
        _ => arena.intern_string(&joined),
    }
}

/// The recursive normalizer: the arena, the source it was parsed from,
/// and a reusable item stack. Each array node transforms its items onto
/// `scratch` instead of allocating a fresh `Vec<AstNode>` per node
/// (nested arrays push above their parent's range and truncate back on
/// exit).
struct Transform<'a> {
    arena: &'a mut AstArena,
    input: &'a str,
    scratch: Vec<AstNode>,
}

impl<'a> Transform<'a> {
    fn new(arena: &'a mut AstArena, input: &'a str) -> Self {
        Self {
            arena,
            input,
            scratch: Vec::new(),
        }
    }

    /// Transform `len` items of the array pool starting at `start` and
    /// push the results onto `self.scratch` (contiguously — nested
    /// arrays truncate their own range before returning).
    fn push_transformed_range(&mut self, start: usize, len: usize) {
        for i in 0..len {
            let item = self.arena.array_item_at(start, i);
            let transformed = self.transform(&item, false);
            self.scratch.push(transformed);
        }
    }

    /// Transform a single-key hash: the key is carried as its interned
    /// pool index across the recursive value transform (the common
    /// case; keys are short camelCase rule names) and re-stored with
    /// `store_hash_indexed_key` — no key-text interning per wrap.
    fn transform_single_key_hash(&mut self, key_index: u32, value: &AstNode) -> AstNode {
        let raw_tag = array_tag(value, self.arena);
        if matches!(raw_tag, Some(Tag::Maybe)) && raw_value_is_absent_maybe(value, self.arena) {
            return wrap_with_key(key_index, AstNode::Nil, self.arena);
        }
        let transformed = self.transform(value, true);

        // Short-circuit in cost order: the raw tag/empty checks are
        // O(1) and settle the common cases before the raw-value and
        // transformed-value scans.
        let is_tagged_repetition = matches!(raw_tag, Some(Tag::Repetition));
        let is_empty_repetition = matches!(value, AstNode::Array { length: 0, .. });
        let is_repetition = is_tagged_repetition
            || is_empty_repetition
            || raw_array_is_repetition(value, key_index, self.arena)
            || array_all_hash_with_key(&transformed, key_index, self.arena);

        if is_repetition {
            self.transform_repetition_value(key_index, &transformed)
        } else if matches!(&transformed, AstNode::Array { .. }) {
            self.transform_array_value(key_index, transformed)
        } else {
            wrap_with_key(key_index, transformed, self.arena)
        }
    }

    /// Port of the Ruby transformer's transform_repetition_value.
    fn transform_repetition_value(&mut self, key_index: u32, transformed: &AstNode) -> AstNode {
        let result = match transformed {
            AstNode::Array { pool_index, length } => {
                let len = *length as usize;
                let start = *pool_index as usize;
                if len == 0 {
                    store_array_node(&[], self.arena)
                } else if (0..len)
                    .all(|i| matches!(self.arena.array_item_at(start, i), AstNode::Hash { .. }))
                {
                    transformed.clone()
                } else {
                    let mut rewrapped: Vec<AstNode> = Vec::with_capacity(len);
                    for i in 0..len {
                        let item = self.arena.array_item_at(start, i);
                        rewrapped.push(wrap_with_key(key_index, item, self.arena));
                    }
                    store_array_node(&rewrapped, self.arena)
                }
            }
            other if is_empty_string_node(other, self.arena) => store_array_node(&[], self.arena),
            other => other.clone(),
        };
        wrap_with_key(key_index, result, self.arena)
    }

    /// Port of the Ruby transformer's transform_array_value (non-repetition
    /// arrays): empty arrays become an empty string, anything else is kept.
    fn transform_array_value(&mut self, key_index: u32, transformed: AstNode) -> AstNode {
        let value = if matches!(&transformed, AstNode::Array { length: 0, .. }) {
            self.arena.intern_string("")
        } else {
            transformed
        };
        wrap_with_key(key_index, value, self.arena)
    }

    fn transform_multi_key_hash(&mut self, pool_index: usize, length: usize) -> AstNode {
        let pairs = self.arena.get_hash_pairs_indexed(pool_index, length);
        let mut transformed: Vec<(u32, AstNode)> = Vec::with_capacity(pairs.len());
        for (key_index, value) in pairs {
            let value = if raw_value_is_absent_maybe(&value, self.arena) {
                AstNode::Nil
            } else {
                self.transform(&value, true)
            };
            transformed.push((key_index, value));
        }
        let (pool_idx, len) = self.arena.store_hash_indexed(&transformed);
        AstNode::Hash {
            pool_index: pool_idx,
            length: len,
        }
    }

    /// `to_parslet_compatible_in` — `named` is true exactly at a hash
    /// value (each key's value is a Named capture's direct value), false
    /// at sequence members and the root.
    fn transform(&mut self, node: &AstNode, named: bool) -> AstNode {
        match node {
            AstNode::Array { pool_index, length } => {
                let start = *pool_index as usize;
                let len = *length as usize;
                let tag = if len > 0 {
                    let first = self.arena.array_item_at(start, 0);
                    tag_kind(&first, self.arena)
                } else {
                    None
                };
                match tag {
                    // A maybe flattens to its single value, never to an array.
                    Some(Tag::Maybe) => {
                        if len <= 1 {
                            return self.arena.intern_string("");
                        }
                        let child = self.arena.array_item_at(start, 1);
                        self.transform(&child, false)
                    }
                    // Repetitions keep their items (joined only when every
                    // item is a string); they never merge named captures.
                    // The EMPTY repetition is ruby's zero-match marker:
                    // [] under a Named wrapper, "" (the zero-join) elsewhere.
                    Some(Tag::Repetition) => {
                        if len <= 1 {
                            if named {
                                return store_array_node(&[], self.arena);
                            }
                            return self.arena.intern_string("");
                        }
                        let base = self.scratch.len();
                        self.push_transformed_range(start + 1, len - 1);
                        let input = self.input;
                        let arena = &mut *self.arena;
                        let scratch = &mut self.scratch;
                        let out = flatten_repetition(&scratch[base..base + len - 1], arena, input);
                        scratch.truncate(base);
                        out
                    }
                    // An empty :sequence matched no content and flattens to
                    // "" (Ruby semantics; e.g. a labeled sequence of optional
                    // clauses with none present).
                    Some(Tag::Other) => {
                        if len <= 1 {
                            return self.arena.intern_string("");
                        }
                        let base = self.scratch.len();
                        self.push_transformed_range(start + 1, len - 1);
                        let input = self.input;
                        let arena = &mut *self.arena;
                        let scratch = &mut self.scratch;
                        let out = flatten_sequence(&scratch[base..base + len - 1], arena, input);
                        scratch.truncate(base);
                        out
                    }
                    None => {
                        if len == 0 {
                            return AstNode::Array {
                                pool_index: 0,
                                length: 0,
                            };
                        }
                        let base = self.scratch.len();
                        self.push_transformed_range(start, len);
                        let input = self.input;
                        let arena = &mut *self.arena;
                        let scratch = &mut self.scratch;
                        let out = flatten_sequence(&scratch[base..base + len], arena, input);
                        scratch.truncate(base);
                        out
                    }
                }
            }
            AstNode::Hash { pool_index, length } => {
                let start = *pool_index as usize;
                let len = *length as usize;
                if len == 1 {
                    let (key_index, value) = self.arena.hash_pair_indexed_at(start, 0);
                    self.transform_single_key_hash(key_index, &value)
                } else {
                    self.transform_multi_key_hash(start, len)
                }
            }
            other => other.clone(),
        }
    }
}

/// Raw array value: after dropping its tag items, every remaining item
/// is a single-key hash carrying the interned key `key_index`, and at
/// least one remains.
fn raw_array_is_repetition(value: &AstNode, key_index: u32, arena: &AstArena) -> bool {
    let AstNode::Array { pool_index, length } = value else {
        return false;
    };
    let start = *pool_index as usize;
    let mut count = 0usize;
    for i in 0..*length as usize {
        let item = arena.array_item_at(start, i);
        if is_tag_node(&item, arena) {
            continue;
        }
        if !is_hash_with_key(&item, key_index, arena) {
            return false;
        }
        count += 1;
    }
    count > 0
}

/// Re-wrap `value` under the already-interned key `key_index` — the
/// new hash's key is stored by pool index (`store_hash_indexed_key`),
/// skipping the per-wrap key interning lookup.
fn wrap_with_key(key_index: u32, value: AstNode, arena: &mut AstArena) -> AstNode {
    let (pool_idx, len) = arena.store_hash_indexed_key(key_index, value);
    AstNode::Hash {
        pool_index: pool_idx,
        length: len,
    }
}

/// Flatten a sequence according to Parslet semantics:
/// 1. Merge named captures into single hash
/// 2. Discard unnamed strings when named captures present
/// 3. Handle repetition vs wrapper patterns
fn flatten_sequence(items: &[AstNode], arena: &mut AstArena, input: &str) -> AstNode {
    if items.is_empty() {
        return AstNode::Array {
            pool_index: 0,
            length: 0,
        };
    }

    // Ruby CanFlatten#flatten_sequence is a left fold of merge_fold.
    // Critically, Hash+Array hoists (`[hash] + array`) rather than
    // splicing the array first — that distinction is what keeps
    // `item >> (sep >> item).repeat` as a list when `sep` is a named
    // capture (EXPRESS `op_comma`, `op_delim`).
    if items
        .iter()
        .any(|i| matches!(i, AstNode::Array { .. } | AstNode::Nil))
    {
        return fold_sequence_ruby(items, arena, input);
    }

    if items.len() == 1 {
        // A single hash keeps its repetition structure.
        if matches!(items[0], AstNode::Hash { .. }) {
            return store_array_node(items, arena);
        }
        return items[0].clone();
    }

    // FIRST PASS: detect a repetition pattern — any key appearing more
    // than once across the sibling hashes. Top-level Array items never
    // reach here (diverted to fold_sequence_ruby above), so the keys
    // are exactly the hash items' keys.
    if has_repeated_key(items, arena) {
        // TRUE REPETITION: keep as array. With no Array items present
        // the upstream one-level flatten is the identity.
        return store_array_node(items, arena);
    }

    // SEQUENCE PATTERN: merge named captures, collect unnamed strings.
    let mut merged_hash: Vec<(u32, AstNode)> = Vec::new();
    let mut string_parts: Vec<StrPart> = Vec::new();
    let mut first_input_offset: Option<u32> = None;
    let mut next_expected: Option<u32> = None;
    let mut contiguous = true;
    let mut hash_count = 0usize;
    let mut total_items = 0usize;

    for item in items {
        match item {
            AstNode::Hash { pool_index, length } => {
                let pairs = arena.get_hash_pairs_indexed(*pool_index as usize, *length as usize);
                for (k, v) in pairs {
                    if let Some(pos) = merged_hash.iter().position(|(key, _)| *key == k) {
                        merged_hash[pos] = (k, v);
                    } else {
                        merged_hash.push((k, v));
                    }
                }
                hash_count += 1;
                total_items += 1;
            }
            AstNode::InputRef { offset, length } => {
                if first_input_offset.is_none() {
                    first_input_offset = Some(*offset);
                }
                if next_expected.is_some_and(|expected| expected != *offset) {
                    contiguous = false;
                }
                next_expected = Some(offset + length);
                let start = *offset as usize;
                let end = start + *length as usize;
                if input.get(start..end).is_some() {
                    string_parts.push(StrPart::Input { start, end });
                }
                total_items += 1;
            }
            AstNode::StringRef { pool_index } => {
                let s = arena.get_string(*pool_index as usize);
                // Skip tags (strings starting with ':') — metadata, not content.
                if !s.starts_with(':') {
                    string_parts.push(StrPart::Pool(*pool_index as usize));
                }
                total_items += 1;
            }
            AstNode::Array { .. } => {
                // Unreachable: any top-level array takes fold_sequence_ruby.
            }
            AstNode::Nil => {}
            _ => {
                total_items += 1;
            }
        }
    }

    // If ALL items are hashes, determine pattern type: all hashes with
    // the same single outer key are a repetition, not a merge.
    if hash_count == total_items && hash_count > 1 {
        let all_same_key = {
            match get_single_key(&items[0], arena) {
                Some(first_key) => items
                    .iter()
                    .all(|item| get_single_key(item, arena) == Some(first_key)),
                None => false,
            }
        };
        if all_same_key {
            return store_array_node(items, arena);
        }
    }

    // If there are named captures (hashes), return ONLY the merged hash.
    if !merged_hash.is_empty() {
        let (pool_idx, len) = arena.store_hash_indexed(&merged_hash);
        return AstNode::Hash {
            pool_index: pool_idx,
            length: len,
        };
    }

    // No named captures — handle strings.
    if !string_parts.is_empty() {
        return join_string_parts(&string_parts, input, first_input_offset, contiguous, arena);
    }

    // Only other items.
    if total_items == 0 {
        return AstNode::Array {
            pool_index: 0,
            length: 0,
        };
    }

    if items.len() == 1 {
        items[0].clone()
    } else {
        store_array_node(items, arena)
    }
}

/// Any key appears more than once across the sibling hashes (a hash's
/// own pair count included). Keys are interned, so their pool indexes
/// compare the key identity without touching the key text (or the
/// borrowed `hash_item` view, which parsanol 1.8.40 rebuilds on every
/// pool write). The common sequences carry only a handful of keys and
/// are checked on a stack array (no allocation); longer lists spill to
/// one `Vec` + sort instead of the upstream per-node `HashMap` with its
/// SipHash keys.
fn has_repeated_key(items: &[AstNode], arena: &AstArena) -> bool {
    const INLINE: usize = 16;
    let mut inline: [u32; INLINE] = [0; INLINE];
    let mut inline_len = 0usize;
    let mut spill: Vec<u32> = Vec::new();
    for item in items {
        if let AstNode::Hash { pool_index, length } = item {
            let start = *pool_index as usize;
            for i in 0..*length as usize {
                let key = arena.hash_key_index_at(start, i);
                if spill.is_empty() {
                    if inline_len < INLINE {
                        if inline[..inline_len].contains(&key) {
                            return true;
                        }
                        inline[inline_len] = key;
                        inline_len += 1;
                        continue;
                    }
                    spill.reserve(INLINE + 8);
                    spill.extend_from_slice(&inline[..inline_len]);
                }
                spill.push(key);
            }
        }
    }
    if spill.is_empty() {
        return false;
    }
    spill.sort_unstable();
    spill.windows(2).any(|pair| pair[0] == pair[1])
}

/// The interned key index of a single-key hash node, if it has exactly
/// one pair.
fn get_single_key(node: &AstNode, arena: &AstArena) -> Option<u32> {
    if let AstNode::Hash { pool_index, length } = node {
        if *length == 1 {
            return Some(arena.hash_key_index_at(*pool_index as usize, 0));
        }
    }
    None
}

/// Left-fold a sequence with Ruby CanFlatten#merge_fold semantics.
/// Preserves the Hash↔Array distinction that splicing would destroy:
/// `item >> (sep >> item).repeat` stays a list even when `sep` is named.
fn fold_sequence_ruby(items: &[AstNode], arena: &mut AstArena, input: &str) -> AstNode {
    let mut acc: Option<AstNode> = None;
    for item in items {
        // Drop bare nils and empty arrays (absent optionals / failed
        // maybes / zero-occurrence repetitions — Ruby can_flatten skips
        // both and merges siblings).
        if matches!(item, AstNode::Nil) {
            continue;
        }
        if matches!(item, AstNode::Array { length: 0, .. }) {
            continue;
        }
        acc = Some(match acc {
            None => item.clone(),
            Some(left) => merge_fold_ruby(left, item.clone(), arena, input),
        });
    }
    match acc {
        Some(node) => node,
        None => arena.intern_string(""),
    }
}

/// Ruby `CanFlatten#merge_fold` — equal types merge, unequal hoist.
fn merge_fold_ruby(left: AstNode, right: AstNode, arena: &mut AstArena, input: &str) -> AstNode {
    match (&left, &right) {
        // Hash + Hash → last-wins merge (duplicate .as labels in a pure sequence).
        (
            AstNode::Hash {
                pool_index: lp,
                length: ll,
            },
            AstNode::Hash {
                pool_index: rp,
                length: rl,
            },
        ) => {
            let mut merged: Vec<(u32, AstNode)> =
                arena.get_hash_pairs_indexed(*lp as usize, *ll as usize);
            for (k, v) in arena.get_hash_pairs_indexed(*rp as usize, *rl as usize) {
                if let Some(pos) = merged.iter().position(|(key, _)| *key == k) {
                    merged[pos] = (k, v);
                } else {
                    merged.push((k, v));
                }
            }
            let (pool_idx, len) = arena.store_hash_indexed(&merged);
            AstNode::Hash {
                pool_index: pool_idx,
                length: len,
            }
        }

        // Array + Array → concat.
        (
            AstNode::Array {
                pool_index: lp,
                length: ll,
            },
            AstNode::Array {
                pool_index: rp,
                length: rl,
            },
        ) => {
            let mut out: Vec<AstNode> = Vec::with_capacity(*ll as usize + *rl as usize);
            out.extend(arena.array_iter_at(*lp as usize, *ll as usize));
            out.extend(arena.array_iter_at(*rp as usize, *rl as usize));
            let (pool_idx, len) = arena.store_array(&out);
            AstNode::Array {
                pool_index: pool_idx,
                length: len,
            }
        }

        // Hash + Array → [hash] + array (list pattern: first item + repetition).
        (
            AstNode::Hash { .. },
            AstNode::Array {
                pool_index: rp,
                length: rl,
            },
        ) => {
            let mut out: Vec<AstNode> = Vec::with_capacity(1 + *rl as usize);
            out.push(left.clone());
            out.extend(arena.array_iter_at(*rp as usize, *rl as usize));
            let (pool_idx, len) = arena.store_array(&out);
            AstNode::Array {
                pool_index: pool_idx,
                length: len,
            }
        }

        // Array + Hash → array + [hash].
        (
            AstNode::Array {
                pool_index: lp,
                length: ll,
            },
            AstNode::Hash { .. },
        ) => {
            let mut out: Vec<AstNode> = Vec::with_capacity(1 + *ll as usize);
            out.extend(arena.array_iter_at(*lp as usize, *ll as usize));
            out.push(right.clone());
            let (pool_idx, len) = arena.store_array(&out);
            AstNode::Array {
                pool_index: pool_idx,
                length: len,
            }
        }

        // Structured + stringlike → keep structured (unnamed tokens
        // discarded when named captures / arrays are present).
        (AstNode::Hash { .. } | AstNode::Array { .. }, other) if is_stringlike(other, arena) => {
            left.clone()
        }
        (other, AstNode::Hash { .. } | AstNode::Array { .. }) if is_stringlike(other, arena) => {
            right.clone()
        }

        // Both stringlike: Slice+Slice concatenates keeping the left
        // offset; a plain String meeting a Slice loses ("the slice
        // wins"); two plain Strings concatenate without position.
        (l, r) if is_stringlike(l, arena) && is_stringlike(r, arena) => {
            let l_has_offset = matches!(l, AstNode::InputRef { .. });
            let r_has_offset = matches!(r, AstNode::InputRef { .. });
            match (l_has_offset, r_has_offset) {
                (true, true) => {
                    let (ls, lo) = stringlike_text(l, arena, input);
                    let (rs, _) = stringlike_text(r, arena, input);
                    let mut joined = String::with_capacity(ls.len() + rs.len());
                    joined.push_str(ls);
                    joined.push_str(rs);
                    // Two slices merge zero-copy only when they are
                    // contiguous: an InputRef decodes as the raw input
                    // slice, so across a consumed-but-valueless gap
                    // (Ignore/Trivia) it would read the gap's bytes.
                    let contiguous = match (&l, &r) {
                        (
                            AstNode::InputRef { offset, length },
                            AstNode::InputRef { offset: ro, .. },
                        ) => offset + length == *ro,
                        _ => false,
                    };
                    if contiguous {
                        arena.intern_string_with_offset(&joined, lo.unwrap())
                    } else {
                        arena.intern_string(&joined)
                    }
                }
                (true, false) => l.clone(),
                (false, true) => r.clone(),
                (false, false) => {
                    let (ls, _) = stringlike_text(l, arena, input);
                    let (rs, _) = stringlike_text(r, arena, input);
                    let mut joined = String::with_capacity(ls.len() + rs.len());
                    joined.push_str(ls);
                    joined.push_str(rs);
                    arena.intern_string(&joined)
                }
            }
        }

        // Fallback: prefer structured side, else right.
        (AstNode::Hash { .. } | AstNode::Array { .. }, _) => left.clone(),
        (_, AstNode::Hash { .. } | AstNode::Array { .. }) => right.clone(),
        _ => right,
    }
}

fn is_stringlike(node: &AstNode, arena: &AstArena) -> bool {
    match node {
        AstNode::InputRef { .. } => true,
        AstNode::StringRef { pool_index } => {
            !arena.get_string(*pool_index as usize).starts_with(':')
        }
        _ => false,
    }
}

fn stringlike_text<'a>(
    node: &AstNode,
    arena: &'a AstArena,
    input: &'a str,
) -> (&'a str, Option<u32>) {
    match node {
        AstNode::InputRef { offset, length } => {
            let start = *offset as usize;
            let end = start + *length as usize;
            (input.get(start..end).unwrap_or(""), Some(*offset))
        }
        AstNode::StringRef { pool_index } => (arena.get_string(*pool_index as usize), None),
        _ => ("", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parsanol::portable::PortableParser;

    fn deep_eq(a: &AstArena, x: &AstNode, b: &AstArena, y: &AstNode) -> bool {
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
            ) => po == qo && pl == ql,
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
                *pl == *ql
                    && (0..*pl as usize).all(|i| {
                        deep_eq(
                            a,
                            &a.array_item_at(*p as usize, i),
                            b,
                            &b.array_item_at(*q as usize, i),
                        )
                    })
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
                *pl == *ql
                    && (0..*pl as usize).all(|i| {
                        let (pk, pv) = a.hash_item_at(*p as usize, i);
                        let (qk, qv) = b.hash_item_at(*q as usize, i);
                        pk == qk && deep_eq(a, &pv, b, &qv)
                    })
            }
            _ => false,
        }
    }

    fn parse_raw(source: &str) -> (AstArena, AstNode) {
        let grammar = crate::grammar();
        let mut arena = AstArena::for_input(source.len());
        arena.set_input(source.to_string());
        let mut parser = PortableParser::new(grammar, source, &mut arena);
        // The parse-side dispatcher owns a 64 MiB parser stack: corpus
        // documents exceed a test thread's stack on the walker.
        parser.set_stack_dispatch(parsanol::portable::StackDispatch::Worker);
        let raw = parser.parse().expect("fixture parses");
        (arena, raw)
    }

    #[test]
    fn matches_upstream_on_every_fixture() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        let mut checked = 0usize;
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("fixtures dir")
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "exp"))
            .collect();
        // The optional corpus gate: `INCREMENTAL_EXTRA_CORPUS` (`:`
        // separated paths, the same variable the incremental parity
        // gate reads) extends the fixtures with a wider corpus.
        if let Some(extra) = std::env::var_os("INCREMENTAL_EXTRA_CORPUS") {
            for entry in std::env::split_paths(&extra) {
                if entry.is_file() && entry.extension().is_some_and(|ext| ext == "exp") {
                    entries.push(entry);
                }
            }
        }
        entries.sort();
        for path in entries {
            let source = std::fs::read_to_string(&path).expect("read fixture");
            let (mut a1, raw1) = parse_raw(&source);
            let (mut a2, raw2) = parse_raw(&source);
            let upstream = parsanol::portable::to_parslet_compatible(&raw1, &mut a1, &source);
            let fast = to_parslet_compatible(&raw2, &mut a2, &source);
            assert!(
                deep_eq(&a1, &upstream, &a2, &fast),
                "tree mismatch on {}",
                path.display()
            );
            let w1 = crate::model_json::model_json(&a1, &upstream, "x.exp").expect("wire upstream");
            let w2 = crate::model_json::model_json(&a2, &fast, "x.exp").expect("wire fast");
            assert_eq!(
                serde_json::to_string(&w1).expect("render"),
                serde_json::to_string(&w2).expect("render"),
                "wire mismatch on {}",
                path.display()
            );
            checked += 1;
        }
        assert!(checked >= 10, "expected the fixture corpus, saw {checked}");
        eprintln!(
            "normalize oracle: {checked} documents checked (trees and model_json wires equal)"
        );
    }
}
