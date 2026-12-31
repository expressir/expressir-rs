//! Incremental model wire emission (parsanol-rs#1212): the exact bytes
//! [`super::model_json`] plus `serde_json::to_string` produces, but
//! across edits only the declarations whose normalized arena handle
//! changed are re-emitted.
//!
//! # How the splice stays byte-identical
//!
//! The normalizer (`parsanol::NormalizeCache`) shares the normalized
//! subtree of every untouched declaration across edits, so a declaration
//! the edit did not touch keeps the same arena handle
//! (`pool_index`, `length`, container kind). The splice keys one cached
//! **fragment** per declaration handle:
//!
//! - the declaration's serialized JSON value, byte for byte as it sits
//!   inside the full wire;
//! - the byte spans and values of every `source_offset` /
//!   `source_end_offset` decimal it contains;
//! - its source span and its declaration-group counter state (multi-name
//!   declaration groups are numbered in source order by a thread-local
//!   counter the wire reproduces; a fragment is reusable only when its
//!   starting counter matches);
//! - its declaration id for `declaration_order`.
//!
//! An edit shifts every absolute source offset at or after the edit's
//! old end by the edit delta. A declaration is reused when:
//!
//! - its handle is unchanged and its counter state matches;
//! - it lies wholly before the edit (every recorded offset is at or
//!   before the edit start) — copied verbatim, or
//! - it lies wholly after the edit (every recorded offset is at or
//!   after the edit's old end) — every recorded decimal is rewritten
//!   with the shifted value.
//!
//! A declaration overlapping the edit, a changed handle, or any
//! inconsistency is re-built from the tree with the plain builders.
//!
//! The schema and root objects also embed the whole input text in their
//! `source` fields. Those two fields are emitted from a maintained
//! JSON-escaped template of the input (a sparse expansion map turns raw
//! byte positions into escaped positions) with the edit's replacement
//! spliced into it, instead of re-escaping the document per edit.
//!
//! The skeleton (the root/schema objects around the declarations) is
//! built through the same `schema_json_with` walk as the plain path with
//! a placeholder string in each declaration slot, then serialized and
//! split on the placeholders. A ranked arena compaction translates the
//! cached handles through the arena's retained slot map instead of
//! rebuilding; anything unexpected (a replaced arena, a compaction the
//! arena kept no map for, an edit that does not fit the previous input,
//! a failed placeholder round-trip) falls back to a plain full emit.

use std::collections::HashMap;
use std::sync::Arc;

use parsanol::portable::{AstArena, AstNode};
use parsanol::Edit;
use serde_json::Value;

use super::declarations::{self, DeclSlot, WireEmitter};
use super::{root_json_with, ModelJsonError, SourceSink};

/// Counters of the most recent [`ModelJsonSplice`] emission.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpliceStats {
    /// Declarations served from cached fragments.
    pub fragments_reused: usize,
    /// Declarations rebuilt from the normalized tree.
    pub fragments_rebuilt: usize,
    /// Recorded offset decimals rewritten by the edit delta.
    pub offsets_shifted: usize,
    /// Emissions that built everything from scratch (cold or fallback).
    pub full_emits: usize,
}

/// Placeholder literal for piece `index`: a JSON string value whose
/// serialized form is `"\u0001MJS<8 hex>\u0002"`. The control characters
/// keep the byte pattern out of ordinary source text; a false match
/// would still fail the permutation check in `assemble` and fall back
/// to a full emit.
const MARKER_PREFIX: &[u8] = b"\"\\u0001MJS";
/// Closing bytes of a serialized marker (without the 8 hex digits).
const MARKER_SUFFIX: &[u8] = b"\\u0002\"";
const MARKER_HEX_DIGITS: usize = 8;

fn marker(index: usize) -> Value {
    Value::String(format!("\u{1}MJS{index:08x}\u{2}"))
}

/// Identity of a normalized container node: the arena slots it names.
/// Stable across edits for untouched subtrees; invalidated wholesale by
/// the arena token (id, rollback generation, layout epoch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Handle {
    is_hash: bool,
    pool_index: u32,
    length: u32,
}

impl Handle {
    fn of(node: &AstNode) -> Option<Self> {
        match node {
            AstNode::Array { pool_index, length } if *length > 0 => Some(Self {
                is_hash: false,
                pool_index: *pool_index,
                length: *length,
            }),
            AstNode::Hash { pool_index, length } if *length > 0 => Some(Self {
                is_hash: true,
                pool_index: *pool_index,
                length: *length,
            }),
            _ => None,
        }
    }
}

/// One recorded decimal offset in a serialized declaration fragment.
#[derive(Clone, Copy)]
struct OffsetPatch {
    /// Byte offset of the first decimal digit in the fragment.
    pos: u32,
    /// Number of decimal digits.
    len: u8,
    /// The recorded offset value.
    value: u32,
}

/// One cached declaration fragment.
///
/// `bytes` and `patches` stay in the fragment's BASE frame (the input
/// it was built against); `shift_acc` is the total shift folded into
/// the fragment since then, so every patch value and the span read as
/// `base + shift_acc`. Shifting a fragment only bumps the accumulator
/// (no re-serialization, no scanning of its bytes) — the emitted bytes
/// rewrite each decimal as `value + shift_acc + emit shift` on the fly.
/// `span` is kept in the CURRENT frame for the overlap test.
struct Fragment {
    /// The declaration's serialized JSON value, in the base frame.
    bytes: Vec<u8>,
    /// Every `source_offset` / `source_end_offset` decimal it contains,
    /// positioned in `bytes` and carrying its base-frame value.
    patches: Vec<OffsetPatch>,
    /// The declaration's own source span (its outer attach_offset),
    /// in the current frame.
    span: Option<(u32, u32)>,
    /// Total shift folded into this fragment since it was built.
    shift_acc: i64,
    /// Declaration id for `declaration_order`.
    id: Option<Box<str>>,
    /// Declaration-group counter value when the fragment was built.
    counter_start: u64,
    /// Groups the declaration's builder consumed.
    counter_delta: u64,
}

/// A slot of the assembled output, in the order placeholders are
/// created (the marker encodes the index into this vector).
enum Piece {
    Fragment {
        frag: Arc<Fragment>,
        shift: i64,
    },
    /// A root/schema `source` field: the JSON-escaped slice
    /// `input[start..stop]`, emitted with its surrounding quotes.
    Source {
        start: usize,
        stop: usize,
    },
}

/// The edit between the previous emission and the current tree.
#[derive(Clone, Copy)]
struct EditInfo {
    offset: usize,
    old_end: usize,
    delta: i64,
}

/// Incremental model wire emitter: caches one serialized fragment per
/// declaration handle and splices them across edits, patching recorded
/// source offsets by the edit delta.
///
/// The output is byte-identical to
/// `serde_json::to_string(&model_json(arena, root, path)?)`. The splice
/// is bound to the arena it was emitted from: a replaced arena, a
/// rollback or a reset invalidates the cached handles. A ranked
/// compaction translates them through [`AstArena::remap_handle`]; a
/// compaction whose slot map the arena does not retain rebuilds
/// everything on the next emission.
#[derive(Default)]
pub struct ModelJsonSplice {
    fragments: HashMap<Handle, Arc<Fragment>>,
    arena_id: Option<usize>,
    generation: u32,
    layout_epoch: u64,
    /// Previous input length and text (for edit validation and the
    /// escaped-template bookkeeping).
    prev_len: usize,
    prev_input: String,
    /// JSON-escaped body (no surrounding quotes) of the previous input.
    escaped: Vec<u8>,
    /// Sparse expansion map: `(raw_end, cumulative_delta)` after every
    /// byte whose JSON escape is longer than one byte. The escaped byte
    /// position of a raw position `p` is `p + cum_delta(p)`.
    expansions: Vec<(u32, u32)>,
    stats: SpliceStats,
}

impl ModelJsonSplice {
    /// An empty splice state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Counters of the most recent emission.
    pub fn stats(&self) -> SpliceStats {
        self.stats
    }

    /// Emit the full wire for `root`, caching per-declaration fragments
    /// for later [`Self::emit_edit`] calls.
    pub fn emit(
        &mut self,
        arena: &AstArena,
        root: &AstNode,
        path: &str,
    ) -> Result<String, ModelJsonError> {
        self.stats = SpliceStats::default();
        self.full_emit(arena, root, path)
    }

    /// Emit the wire after `edit` — replacing the byte span
    /// `[edit.offset, edit.offset + edit.old_length)` of the previously
    /// emitted input with `edit.new_length` bytes (the new text is the
    /// arena's stored input) — splicing cached fragments for untouched
    /// declarations and rewriting their recorded source offsets by the
    /// edit delta.
    ///
    /// Falls back to a full emission (still byte-identical) when the
    /// cached state does not apply: a different arena, a reset or
    /// rollback, a compaction whose slot map the arena no longer
    /// retains, an edit outside the previous input, or any failed
    /// consistency check. Call [`Self::stats`] to tell a spliced
    /// emission from a full one.
    pub fn emit_edit(
        &mut self,
        arena: &AstArena,
        root: &AstNode,
        path: &str,
        edit: Edit,
    ) -> Result<String, ModelJsonError> {
        self.stats = SpliceStats::default();
        let input = arena.get_input();
        let diag = diag_enabled();
        macro_rules! diag_emit {
            () => {
                if diag {
                    eprintln!(
                        "SPLICE edit off={} old_end={} delta={} reused={} rebuilt={} offs_shifted={} full={}",
                        edit.offset,
                        edit.offset + edit.old_length,
                        edit.new_length as i64 - edit.old_length as i64,
                        self.stats.fragments_reused,
                        self.stats.fragments_rebuilt,
                        self.stats.offsets_shifted,
                        self.stats.full_emits
                    );
                }
            };
        }
        if !self.cache_matches(arena) && !self.remap_fragments(arena) {
            return self.full_emit(arena, root, path);
        }
        let Some(edit_info) = self.update_template(input, edit) else {
            self.stats = SpliceStats::default();
            return self.full_emit(arena, root, path);
        };
        let mut pieces: Vec<Piece> = Vec::new();
        let mut shifted: Vec<(Handle, i64)> = Vec::new();
        let skeleton_value = {
            let mut emitter = SpliceEmitter {
                edit: Some(edit_info),
                cache: &mut self.fragments,
                pieces: &mut pieces,
                shifted: &mut shifted,
                stats: &mut self.stats,
            };
            declarations::reset_declaration_group_counter();
            root_json_with(arena, root, path, &mut emitter)?
        };
        let Ok(skeleton) = serde_json::to_vec(&skeleton_value) else {
            self.stats = SpliceStats::default();
            return self.full_emit(arena, root, path);
        };
        match self.assemble(&skeleton, &pieces) {
            Some(bytes) => {
                // Reused fragments whose recorded offsets were rewritten
                // now live in the new coordinate system: fold the shift
                // into the cache entry so the next edit classifies
                // against the coordinates of the input just emitted.
                drop(pieces);
                for (handle, shift) in shifted {
                    if shift == 0 {
                        continue;
                    }
                    let kept = match self.fragments.get_mut(&handle) {
                        None => false,
                        Some(arc) => match Arc::get_mut(arc) {
                            Some(frag) => advance_fragment(frag, shift),
                            None => false,
                        },
                    };
                    if !kept {
                        self.fragments.remove(&handle);
                    }
                }
                diag_emit!();
                Ok(into_string(bytes))
            }
            None => {
                self.stats = SpliceStats::default();
                self.full_emit(arena, root, path)
            }
        }
    }

    /// Whether the cached handles belong to this arena and layout.
    fn cache_matches(&self, arena: &AstArena) -> bool {
        self.arena_id == Some(arena.id())
            && self.generation == arena.generation()
            && self.layout_epoch == arena.layout_epoch()
            && !self.fragments.is_empty()
    }

    /// Translate the cached handles across a compaction that happened
    /// since the last emission, through the arena's retained ranked
    /// old→new slot map. Entries whose slot did not survive are dropped
    /// (the declaration rebuilds); returns `false` when the arena or
    /// generation changed, the epoch is unknown (a reset, rollback or
    /// non-ranked compaction intervened), or the cache is empty — the
    /// caller then emits fully.
    fn remap_fragments(&mut self, arena: &AstArena) -> bool {
        if self.arena_id != Some(arena.id())
            || self.generation != arena.generation()
            || self.fragments.is_empty()
        {
            return false;
        }
        let from = self.layout_epoch;
        let to = arena.layout_epoch();
        if from == to {
            return true;
        }
        if !arena.knows_layout_epoch(from) {
            return false;
        }
        let mut remapped: Vec<(Handle, Arc<Fragment>)> = Vec::with_capacity(self.fragments.len());
        for (&handle, frag) in self.fragments.iter() {
            if let Some(pool_index) = arena.remap_handle(from, handle.is_hash, handle.pool_index) {
                remapped.push((
                    Handle {
                        pool_index,
                        ..handle
                    },
                    Arc::clone(frag),
                ));
            }
        }
        self.fragments = remapped.into_iter().collect();
        self.layout_epoch = to;
        true
    }

    /// Emission that builds every declaration from scratch and
    /// repopulates the fragment cache and the escaped template.
    fn full_emit(
        &mut self,
        arena: &AstArena,
        root: &AstNode,
        path: &str,
    ) -> Result<String, ModelJsonError> {
        self.stats.full_emits += 1;
        self.fragments.clear();
        self.reset_template(arena.get_input());
        self.arena_id = Some(arena.id());
        self.generation = arena.generation();
        self.layout_epoch = arena.layout_epoch();
        let mut pieces: Vec<Piece> = Vec::new();
        let skeleton_value = {
            let mut emitter = SpliceEmitter {
                edit: None,
                cache: &mut self.fragments,
                pieces: &mut pieces,
                shifted: &mut Vec::new(),
                stats: &mut self.stats,
            };
            declarations::reset_declaration_group_counter();
            root_json_with(arena, root, path, &mut emitter)?
        };
        let Ok(skeleton) = serde_json::to_vec(&skeleton_value) else {
            return plain_emit(arena, root, path);
        };
        match self.assemble(&skeleton, &pieces) {
            Some(bytes) => Ok(into_string(bytes)),
            None => plain_emit(arena, root, path),
        }
    }

    /// Rebuild the escaped template from scratch for `input`.
    fn reset_template(&mut self, input: &str) {
        let quoted = serde_json::to_vec(input).unwrap_or_default();
        self.escaped = if quoted.len() >= 2 {
            quoted[1..quoted.len() - 1].to_vec()
        } else {
            Vec::new()
        };
        let mut expansions: Vec<(u32, u32)> = Vec::new();
        let mut extra = 0u32;
        for (i, &b) in input.as_bytes().iter().enumerate() {
            let el = escaped_len(b);
            if el != 1 {
                extra += (el - 1) as u32;
                expansions.push(((i + 1) as u32, extra));
            }
        }
        self.expansions = expansions;
        self.prev_len = input.len();
        self.prev_input.clear();
        self.prev_input.push_str(input);
    }

    /// Validate `edit` against the previous input and splice the new
    /// input's replacement into the escaped template and expansion map.
    /// Returns the edit in absolute terms, or `None` when the edit does
    /// not fit the previous input (the caller falls back to a full
    /// emit).
    fn update_template(&mut self, input: &str, edit: Edit) -> Option<EditInfo> {
        let offset = edit.offset;
        let old_end = offset.checked_add(edit.old_length)?;
        let new_end = offset.checked_add(edit.new_length)?;
        let delta = edit.new_length as i64 - edit.old_length as i64;
        if old_end > self.prev_len
            || new_end > input.len()
            || self.prev_len as i64 + delta != input.len() as i64
            || self.prev_input.len() != self.prev_len
        {
            return None;
        }
        if !self.prev_input.is_char_boundary(offset)
            || !self.prev_input.is_char_boundary(old_end)
            || !input.is_char_boundary(offset)
            || !input.is_char_boundary(new_end)
        {
            return None;
        }
        let cd_offset = self.cum_delta(offset);
        let cd_old_end = self.cum_delta(old_end);
        let esc_offset = offset + cd_offset as usize;
        let esc_old_end = old_end + cd_old_end as usize;
        if esc_offset > esc_old_end || esc_old_end > self.escaped.len() {
            return None;
        }
        // The escaped replacement (a serde_json string body).
        let replacement = &input[offset..new_end];
        let mut quoted_repl = serde_json::to_vec(replacement).ok()?;
        if quoted_repl.len() < 2 {
            return None;
        }
        quoted_repl.remove(0);
        quoted_repl.pop();
        let new_escaped_len = self.escaped.len() - (esc_old_end - esc_offset) + quoted_repl.len();
        let mut escaped = Vec::with_capacity(new_escaped_len);
        escaped.extend_from_slice(&self.escaped[..esc_offset]);
        escaped.extend_from_slice(&quoted_repl);
        escaped.extend_from_slice(&self.escaped[esc_old_end..]);
        // Rebuild the expansion map: entries before the edit stay,
        // entries inside the replaced span drop, entries after it shift
        // in both coordinates, and the replacement's own expansions are
        // inserted in between.
        let mut expansions: Vec<(u32, u32)> = Vec::with_capacity(self.expansions.len() + 16);
        for &(raw_end, delta_so_far) in &self.expansions {
            if raw_end as usize <= offset {
                expansions.push((raw_end, delta_so_far));
            }
        }
        let mut extra = cd_offset;
        let mut raw_pos = offset;
        for &b in replacement.as_bytes() {
            raw_pos += 1;
            let el = escaped_len(b);
            if el != 1 {
                extra = extra.checked_add((el - 1) as u32)?;
                if raw_pos > u32::MAX as usize {
                    return None;
                }
                expansions.push((raw_pos as u32, extra));
            }
        }
        let cd_new_end = extra;
        let extra_diff = cd_new_end as i64 - cd_old_end as i64;
        for &(raw_end, delta_so_far) in &self.expansions {
            if raw_end as usize > old_end {
                let nr = raw_end as i64 + delta;
                let new_delta = delta_so_far as i64 + extra_diff;
                if nr < 0 || nr > u32::MAX as i64 || new_delta < 0 || new_delta > u32::MAX as i64 {
                    return None;
                }
                expansions.push((nr as u32, new_delta as u32));
            }
        }
        self.prev_input.replace_range(offset..old_end, replacement);
        self.escaped = escaped;
        self.expansions = expansions;
        self.prev_len = input.len();
        Some(EditInfo {
            offset,
            old_end,
            delta,
        })
    }

    /// Cumulative expansion delta at raw byte position `p` of the
    /// previous input: `escaped_pos(p) = p + cum_delta(p)`.
    fn cum_delta(&self, p: usize) -> u32 {
        let idx = self
            .expansions
            .partition_point(|&(raw_end, _)| (raw_end as usize) <= p);
        if idx == 0 {
            0
        } else {
            self.expansions[idx - 1].1
        }
    }

    fn escaped_pos(&self, p: usize) -> usize {
        p + self.cum_delta(p) as usize
    }

    /// Reassemble the wire from the serialized skeleton by substituting
    /// each placeholder with its piece. `None` when the placeholders do
    /// not form a permutation of the pieces or a piece does not fit the
    /// escaped template (the caller falls back to a full emit).
    fn assemble(&self, skeleton: &[u8], pieces: &[Piece]) -> Option<Vec<u8>> {
        let mut capacity = skeleton.len();
        for piece in pieces {
            match piece {
                Piece::Fragment { frag, .. } => capacity += frag.bytes.len(),
                Piece::Source { start, stop } => {
                    if start > stop || *stop > self.prev_len {
                        return None;
                    }
                    if !self.prev_input.is_char_boundary(*start)
                        || !self.prev_input.is_char_boundary(*stop)
                    {
                        return None;
                    }
                    let (es, ee) = (self.escaped_pos(*start), self.escaped_pos(*stop));
                    if es > ee || ee > self.escaped.len() {
                        return None;
                    }
                    capacity += 2 + (ee - es);
                }
            }
        }
        let mut out: Vec<u8> = Vec::with_capacity(capacity);
        let mut seen = vec![false; pieces.len()];
        let mut cursor = 0usize;
        let mut remaining = pieces.len();
        while remaining > 0 {
            let pos = find_sub(skeleton, cursor, MARKER_PREFIX)?;
            let hex_start = pos + MARKER_PREFIX.len();
            let hex_end = hex_start + MARKER_HEX_DIGITS;
            let marker_end = hex_end + MARKER_SUFFIX.len();
            if marker_end > skeleton.len() {
                return None;
            }
            let mut index = 0usize;
            for &b in &skeleton[hex_start..hex_end] {
                let d = match b {
                    b'0'..=b'9' => b - b'0',
                    b'a'..=b'f' => b - b'a' + 10,
                    _ => return None,
                };
                index = (index << 4) | d as usize;
            }
            if &skeleton[hex_end..marker_end] != MARKER_SUFFIX
                || index >= pieces.len()
                || seen[index]
            {
                return None;
            }
            seen[index] = true;
            out.extend_from_slice(&skeleton[cursor..pos]);
            match &pieces[index] {
                Piece::Fragment { frag, shift } => emit_fragment(&mut out, frag, *shift)?,
                Piece::Source { start, stop } => {
                    let (es, ee) = (self.escaped_pos(*start), self.escaped_pos(*stop));
                    if es > ee || ee > self.escaped.len() {
                        return None;
                    }
                    out.push(b'"');
                    out.extend_from_slice(&self.escaped[es..ee]);
                    out.push(b'"');
                }
            }
            cursor = marker_end;
            remaining -= 1;
        }
        if find_sub(skeleton, cursor, MARKER_PREFIX).is_some() {
            return None;
        }
        out.extend_from_slice(&skeleton[cursor..]);
        Some(out)
    }
}

/// The declaration emitter of the splice: reuse a cached fragment when
/// the edit leaves it untouched and its counter state matches, otherwise
/// rebuild it and refresh the cache entry.
struct SpliceEmitter<'a> {
    edit: Option<EditInfo>,
    cache: &'a mut HashMap<Handle, Arc<Fragment>>,
    pieces: &'a mut Vec<Piece>,
    /// Handles reused with a non-zero delta shift (their cache entry's
    /// recorded coordinates move to the new tile after assembly).
    shifted: &'a mut Vec<(Handle, i64)>,
    stats: &'a mut SpliceStats,
}

impl WireEmitter for SpliceEmitter<'_> {
    fn emit_declaration(
        &mut self,
        arena: &AstArena,
        key: &str,
        value: &AstNode,
    ) -> Option<DeclSlot> {
        if !declarations::is_declaration_key(key) {
            return None;
        }
        let counter_now = declarations::declaration_group_counter();
        let handle = Handle::of(value);
        if let (Some(edit), Some(h)) = (self.edit, handle) {
            if let Some((frag, shift)) = self.cache.get(&h).and_then(|frag| {
                reusable_shift(frag, edit, counter_now).map(|shift| (Arc::clone(frag), shift))
            }) {
                declarations::set_declaration_group_counter(counter_now + frag.counter_delta);
                if shift != 0 {
                    self.stats.offsets_shifted += frag.patches.len();
                    self.shifted.push((h, shift));
                }
                self.stats.fragments_reused += 1;
                let id = frag.id.as_ref().map(|s| s.to_string());
                self.pieces.push(Piece::Fragment { frag, shift });
                let index = self.pieces.len() - 1;
                return Some(DeclSlot {
                    value: marker(index),
                    id,
                });
            }
        }
        // Rebuild from the normalized tree.
        let mut built = declarations::build_declaration(arena, key, value)?;
        super::attach_offset(arena, value, &mut built);
        let id = built.get("id").and_then(Value::as_str).map(str::to_string);
        let bytes = serde_json::to_vec(&built).ok()?;
        let patches = scan_patches(&bytes);
        let span = span_of(&built);
        let counter_after = declarations::declaration_group_counter();
        let frag = Arc::new(Fragment {
            bytes,
            patches,
            span,
            shift_acc: 0,
            id: id.as_deref().map(Box::from),
            counter_start: counter_now,
            counter_delta: counter_after.saturating_sub(counter_now),
        });
        if let Some(h) = handle {
            self.cache.insert(h, Arc::clone(&frag));
        }
        self.stats.fragments_rebuilt += 1;
        self.pieces.push(Piece::Fragment { frag, shift: 0 });
        let index = self.pieces.len() - 1;
        Some(DeclSlot {
            value: marker(index),
            id,
        })
    }

    fn source_sink(&mut self) -> &mut dyn SourceSink {
        self
    }
}

impl SourceSink for SpliceEmitter<'_> {
    fn source(&mut self, _input: &str, start: usize, stop: usize) -> Value {
        self.pieces.push(Piece::Source { start, stop });
        marker(self.pieces.len() - 1)
    }
}

/// The offset shift a cached fragment can be reused with, or `None`
/// when it must be rebuilt: `Some(0)` for a declaration wholly before
/// the edit, `Some(edit.delta)` for one wholly after it.
fn reusable_shift(frag: &Fragment, edit: EditInfo, counter_now: u64) -> Option<i64> {
    if frag.counter_start != counter_now {
        return None;
    }
    let (start, end) = frag.span?;
    let (start, end) = (start as usize, end as usize);
    if start < edit.old_end && end > edit.offset {
        // The edit overlaps the declaration: its subtree changed.
        return None;
    }
    if end <= edit.offset {
        // Wholly before the edit: offsets unchanged.
        if frag.patches.iter().all(|p| p.value as usize <= edit.offset) {
            Some(0)
        } else {
            None
        }
    } else if start >= edit.old_end {
        // Wholly after the edit: every recorded offset shifts.
        if frag
            .patches
            .iter()
            .all(|p| p.value as usize >= edit.old_end)
        {
            Some(edit.delta)
        } else {
            None
        }
    } else {
        None
    }
}

/// Move a cached fragment's recorded coordinates into the next input
/// system after its offsets were emitted shifted by `shift`. Only the
/// shift accumulator and the span move; the base bytes and patch
/// positions stay valid, so a shift is O(patches) with no copy of the
/// declaration bytes (parsanol-rs#1212). Returns `false` when a value
/// would leave the `u32` offset range (the cache entry is dropped and
/// rebuilt on the next edit).
fn advance_fragment(frag: &mut Fragment, shift: i64) -> bool {
    let new_acc = frag.shift_acc + shift;
    for p in &frag.patches {
        let nv = p.value as i64 + new_acc;
        if nv < 0 || nv > u32::MAX as i64 {
            return false;
        }
    }
    if let Some((s, e)) = frag.span.as_mut() {
        let ns = *s as i64 + shift;
        let ne = *e as i64 + shift;
        if ns < 0 || ns > u32::MAX as i64 || ne < 0 || ne > u32::MAX as i64 {
            return false;
        }
        *s = ns as u32;
        *e = ne as u32;
    }
    frag.shift_acc = new_acc;
    true
}

/// The declaration's source span from its outer attach_offset fields.
fn span_of(value: &Value) -> Option<(u32, u32)> {
    let start = value.get("source_offset")?.as_u64()?;
    let end = value.get("source_end_offset")?.as_u64()?;
    if start > u32::MAX as u64 || end > u32::MAX as u64 {
        return None;
    }
    Some((start as u32, end as u32))
}

/// The JSON escape length of one input byte under serde_json's string
/// escaping: `"` `\` and the short escapes take 2 bytes, other control
/// bytes `\u00XX` take 6, everything else passes through as one byte.
#[inline]
fn escaped_len(b: u8) -> usize {
    match b {
        0x08 | 0x09 | 0x0A | 0x0C | 0x0D | b'"' | b'\\' => 2,
        0x00..=0x1F => 6,
        _ => 1,
    }
}

/// Append the decimal rendering of `v` to `out`.
fn push_u32(out: &mut Vec<u8>, mut v: u32) {
    if v == 0 {
        out.push(b'0');
        return;
    }
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    out.extend_from_slice(&buf[i..]);
}

/// Emit one fragment into `out`, rewriting every recorded offset
/// decimal by `shift`.
fn emit_fragment(out: &mut Vec<u8>, frag: &Fragment, shift: i64) -> Option<()> {
    let bytes = &frag.bytes;
    let total = frag.shift_acc.checked_add(shift)?;
    if total == 0 {
        out.extend_from_slice(bytes);
        return Some(());
    }
    let mut cursor = 0usize;
    for p in &frag.patches {
        let start = p.pos as usize;
        let end = start + p.len as usize;
        if start < cursor || end > bytes.len() {
            return None;
        }
        out.extend_from_slice(&bytes[cursor..start]);
        let shifted = p.value as i64 + total;
        if shifted < 0 || shifted > u32::MAX as i64 {
            return None;
        }
        push_u32(out, shifted as u32);
        cursor = end;
    }
    out.extend_from_slice(&bytes[cursor..]);
    Some(())
}

/// Position of the first occurrence of `needle` in `haystack[from..]`.
fn find_sub(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= haystack.len() || needle.is_empty() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

const KEY_SOURCE_OFFSET: &[u8] = b"\"source_offset\":";
const KEY_SOURCE_END_OFFSET: &[u8] = b"\"source_end_offset\":";

/// Record every `source_offset` / `source_end_offset` decimal in a
/// serialized declaration fragment. JSON string contents escape their
/// quotes, so the raw key pattern can only match real object keys.
fn scan_patches(bytes: &[u8]) -> Vec<OffsetPatch> {
    let mut out = Vec::new();
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        let Some(q) = next_quote(bytes, i) else { break };
        let rest = &bytes[q..];
        let key_len = if rest.starts_with(KEY_SOURCE_OFFSET) {
            KEY_SOURCE_OFFSET.len()
        } else if rest.starts_with(KEY_SOURCE_END_OFFSET) {
            KEY_SOURCE_END_OFFSET.len()
        } else {
            i = q + 1;
            continue;
        };
        let mut p = q + key_len;
        let start = p;
        let mut value: u32 = 0;
        while p < n && bytes[p].is_ascii_digit() {
            value = value
                .wrapping_mul(10)
                .wrapping_add((bytes[p] - b'0') as u32);
            p += 1;
        }
        if p > start {
            out.push(OffsetPatch {
                pos: start as u32,
                len: (p - start) as u8,
                value,
            });
        }
        i = p;
    }
    out
}

/// Offset of the first `"` byte at or after `i` (8-byte SWAR scan).
#[inline]
fn next_quote(bytes: &[u8], mut i: usize) -> Option<usize> {
    let n = bytes.len();
    while i + 8 <= n {
        let word = u64::from_le_bytes([
            bytes[i],
            bytes[i + 1],
            bytes[i + 2],
            bytes[i + 3],
            bytes[i + 4],
            bytes[i + 5],
            bytes[i + 6],
            bytes[i + 7],
        ]);
        let x = word ^ 0x2222_2222_2222_2222u64;
        let m = x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080;
        if m != 0 {
            return Some(i + (m.trailing_zeros() / 8) as usize);
        }
        i += 8;
    }
    while i < n {
        if bytes[i] == b'"' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Whether the splice diagnostics (`EXPRESSIR_SPLICE_DIAG`) are on.
fn diag_enabled() -> bool {
    static DIAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DIAG.get_or_init(|| std::env::var("EXPRESSIR_SPLICE_DIAG").is_ok())
}

/// The plain path: full value build plus `serde_json::to_string`.
fn plain_emit(arena: &AstArena, root: &AstNode, path: &str) -> Result<String, ModelJsonError> {
    let value = super::model_json(arena, root, path)?;
    serde_json::to_string(&value).map_err(|_| ModelJsonError::MissingNode)
}

/// Convert the assembled wire bytes to a `String` without re-validating
/// the whole buffer.
fn into_string(bytes: Vec<u8>) -> String {
    debug_assert!(std::str::from_utf8(&bytes).is_ok());
    // SAFETY: every byte is either serde_json output (valid UTF-8: the
    // skeleton literals and the fragment values) or a slice of the
    // escaped-input template, which is the body of a serde_json string
    // (valid UTF-8 by construction). Escape digraphs are ASCII, and
    // non-ASCII bytes pass through unchanged, so the concatenation is
    // valid UTF-8.
    unsafe { String::from_utf8_unchecked(bytes) }
}
