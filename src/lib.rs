//! Rust core for Expressir: parses EXPRESS schemas through the parsanol
//! engine (grammar embedded as the JSON the Ruby tier serializes) and
//! builds the declaration-level model skeleton.
//!
//! Phase 1 scope (TODO.max-perf/9): the grammar is loaded once, parses
//! run on the packrat engine, and the walk extracts declarations —
//! schema name/version, entities (with explicit attributes and WHERE
//! labels), types, functions, procedures, rules, and constants.
//! Subsequent phases deepen the model and move remark attachment.

pub mod attach;
pub mod batch;
pub mod checker;
pub mod compiled_set;
pub mod coverage;
pub mod eval;
pub mod eval_builtins;
pub mod eval_interpreter;
pub mod eval_rules;
pub mod expand;
pub mod extract;
pub mod ffi;
pub mod format_len;
pub mod formatter;
pub mod interop;
pub mod lsp;
pub mod model;
pub mod model_json;
/// The allocation-lean normalizer, kept as the regression oracle for
/// parsanol's `to_parslet_compatible` (the production parse path now
/// delegates to the upstream function; see
/// `normalize::tests::matches_upstream_on_every_fixture`).
#[cfg(test)]
mod normalize;
pub mod p21_typing;
pub mod p21_validator;
pub mod p28;
pub mod population;
pub mod receipt;
pub mod remark;
pub mod sarif;
pub mod schema_compare;
pub mod validate_ascii;
pub mod walk;
pub mod wasm;
pub mod xml_writer;
pub mod xref;
pub mod xsd;

pub use extract::extract_file;
pub use model::*;
pub use model_json::model_json;
pub use model_json::splice::{ModelJsonSplice, SpliceStats};

use std::sync::OnceLock;

#[cfg(not(target_arch = "wasm32"))]
use parsanol::portable::{compile_bytecode, Program};
use parsanol::portable::{to_parslet_compatible, AstArena, Grammar, PortableParser, StackDispatch};

/// The EXPRESS grammar source at edition 2 — the same .parg file the
/// Ruby tier ships (`grammar-parg/express-grammar.parg`, serialized
/// from the live DSL by grammar-parg/atoms_to_parg.rb). The parg
/// frontend compiles the entry to the portable Grammar the engine
/// consumes; the lossy serialize_grammar JSON dump is gone.
///
/// The grammar is SPLIT into logical components composed with
/// top-level `use` declarations (expressir#588): the four component
/// sources below merge into the main document before compilation —
/// the same expansion the Ruby artifact bakes.
const EXPRESS_GRAMMAR_PARG: &str = include_str!("../assets/express-grammar.parg");
const EXPRESS_KEYWORDS_PARG: &str = include_str!("../assets/express_keywords.parg");
const EXPRESS_OPERATORS_PARG: &str = include_str!("../assets/express_operators.parg");
const EXPRESS_REMARKS_PARG: &str = include_str!("../assets/express_remarks.parg");
const EXPRESS_LITERALS_PARG: &str = include_str!("../assets/express_literals.parg");

/// The entry rule the model extraction starts from.
const ENTRY_RULE: &str = "syntax";

/// Crate version, embedded for artifact headers.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// SHA-256 of the embedded grammar source — part of the compiled-set
/// identity (a grammar change invalidates every artifact).
pub fn grammar_digest() -> String {
    compiled_set::sha256_hex(EXPRESS_GRAMMAR_PARG.as_bytes())
}

pub fn grammar() -> &'static Grammar {
    static GRAMMAR: OnceLock<Grammar> = OnceLock::new();
    GRAMMAR.get_or_init(|| {
        use parsanol::parg::frontend;
        let mut parsed = frontend::parser::parse_grammar(EXPRESS_GRAMMAR_PARG)
            .expect("embedded EXPRESS grammar is valid");
        let sources = std::collections::BTreeMap::from([
            (
                "express_keywords".to_string(),
                EXPRESS_KEYWORDS_PARG.to_string(),
            ),
            (
                "express_operators".to_string(),
                EXPRESS_OPERATORS_PARG.to_string(),
            ),
            (
                "express_remarks".to_string(),
                EXPRESS_REMARKS_PARG.to_string(),
            ),
            (
                "express_literals".to_string(),
                EXPRESS_LITERALS_PARG.to_string(),
            ),
        ]);
        frontend::imports::merge_sources(&mut parsed.document, &sources, &mut parsed.atomic_rules)
            .expect("embedded EXPRESS components merge");
        let tables = frontend::compile::Tables::default();
        let mut compiler =
            frontend::compile::compiler_for(&parsed.document, &tables, &parsed.atomic_rules)
                .expect("embedded EXPRESS compiler builds");
        compiler
            .compile_entry_grammar(ENTRY_RULE)
            .expect("embedded EXPRESS grammar compiles")
    })
}

/// The embedded grammar's bytecode program, compiled once per process:
/// the engine's bytecode VM (success-only memo + adaptive rule gate,
/// parsanol-rs#1134/#1143) is the measured faster path on the SRL
/// corpus. `None` when the compiler declines the grammar — the walker
/// then serves every parse.
///
/// Not built for wasm32: the VM traps there (expressir-rs#279).
#[cfg(not(target_arch = "wasm32"))]
fn vm_program() -> Option<&'static Program> {
    static PROGRAM: OnceLock<Option<Program>> = OnceLock::new();
    PROGRAM
        .get_or_init(|| compile_bytecode(grammar().clone()).ok())
        .as_ref()
}

/// Parse `source` and return the parslet-shaped AST root plus the
/// arena it lives in. The raw tagged tree (`:sequence`/`:repetition`
/// arrays) is normalized with `to_parslet_compatible`, so the root
/// matches the tree Expressir's Ruby tier hydrates: single-key
/// camelCase rule hashes, arrays for repetitions, input refs for
/// strings. The arena owns the interned strings and the original
/// input; the tree and any extracted model borrow from it.
pub struct ParsedTree {
    arena: Box<AstArena>,
    root: parsanol::portable::AstNode,
    _grammar: &'static Grammar,
}

impl ParsedTree {
    /// Parse `source` with the bytecode VM when its program is
    /// available and the parse runs to a full match; `None` hands the
    /// parse to the walker (refusal, short match, or a VM error),
    /// which owns the error surface.
    ///
    /// Not built for wasm32: the VM traps there (expressir-rs#279).
    #[cfg(not(target_arch = "wasm32"))]
    fn parse_vm(source: &str) -> Option<Self> {
        use parsanol::portable::bytecode::{BytecodeVM, VMConfig};

        let grammar = grammar();
        let program = vm_program()?;
        let mut arena = Box::new(AstArena::for_input(source.len()));
        arena.set_input(source.to_string());
        // Drive the VM directly rather than through `parse_with_vm`:
        // that wrapper returns `parse_with_vm_diag(..).0` but still
        // materializes the furthest-failure diagnostics on every parse
        // that backtracked (the expected labels of the deepest failure),
        // which a full match never reads. `run` is the same
        // `BytecodeVM::new(.., VMConfig::default()).run()` the wrapper
        // invokes, so the result, arena writes and error are identical.
        let mut vm = BytecodeVM::new(program, source, arena.as_mut(), VMConfig::default());
        let result = vm.run().ok()?;
        if result.end_pos != source.len() {
            return None;
        }
        let root = to_parslet_compatible(&result.value, arena.as_mut(), source);
        Some(Self {
            arena,
            root,
            _grammar: grammar,
        })
    }

    /// Parse `source` into the parslet-shaped AST root plus its arena.
    ///
    /// The bytecode VM serves the parse when its program is compiled
    /// (it is iterative — no native-stack recursion — and its
    /// explicit-stack machine needs no dispatch worker). A refusal or
    /// short match falls through to the packrat walk.
    ///
    /// The packrat walk recurses per grammar depth, past the 1 MiB
    /// Windows main-thread stack and past Rust's 2 MiB default for a
    /// spawned thread (parsanol-rs#905). The caller's stack is unknown
    /// here — the magnus extension, the PyO3 module, batch workers and
    /// test threads all reach the engine through this entry — so every
    /// derivation is sent to the engine's parser stack: a scoped
    /// 64 MiB worker the engine owns, joins, and keeps re-entrant
    /// derivations inline on (`StackDispatch::Worker`). The browser
    /// tier has no threads and keeps its own call-depth budget.
    pub fn parse(source: &str) -> Result<Self, parsanol::portable::ParseError> {
        Self::parse_with_dispatch(source, StackDispatch::Worker)
    }

    /// Parse `source` on a stack policy the caller chooses.
    ///
    /// The bytecode VM runs first (it is iterative and ignores the
    /// stack policy) on every target except wasm32 — the VM traps in
    /// the wasm build (expressir-rs#279), so the browser tier stays on
    /// the walker with its raised call-depth budget below. A VM refusal
    /// falls back to the walker, where
    /// [`StackDispatch::Worker`] sends every derivation to the engine's
    /// parser stack (the default through [`Self::parse`]) and callers
    /// that provisioned a stack holding the depth budget — parsanol's
    /// own sizing puts that at 64 MiB to cover both build profiles —
    /// pass [`StackDispatch::Caller`] and keep the derivation on their
    /// thread, skipping the engine's per-parse worker dispatch. The
    /// batch workers do exactly that (see [`crate::batch`]).
    pub fn parse_with_dispatch(
        source: &str,
        policy: StackDispatch,
    ) -> Result<Self, parsanol::portable::ParseError> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(tree) = Self::parse_vm(source) {
            return Ok(tree);
        }
        let grammar = grammar();
        let mut arena = Box::new(AstArena::for_input(source.len()));
        arena.set_input(source.to_string());
        let mut parser = PortableParser::new(grammar, source, &mut arena);
        parser.set_stack_dispatch(policy);
        // The wasm32 host call stack is the constraint behind
        // parsanol's 1024 default, and the string-literal grammar
        // spends frames per character, so real schemas need the
        // raised budget on the browser tier.
        #[cfg(target_arch = "wasm32")]
        parser.set_max_call_depth(8192);
        let raw = parser.parse()?;
        let root = to_parslet_compatible(&raw, arena.as_mut(), source);
        Ok(Self {
            arena,
            root,
            _grammar: grammar,
        })
    }

    pub fn root(&self) -> &parsanol::portable::AstNode {
        &self.root
    }

    pub fn arena(&self) -> &AstArena {
        &self.arena
    }

    /// Extract the declaration-level model from this tree.
    pub fn to_model(&self) -> Repository {
        extract_file(self)
    }

    /// Emit the sparse lutaml-model wire JSON for this tree: the exact
    /// shape `Expressir::Model::ExpFile#to_hash` produces on the Ruby
    /// side, ready for `from_hash` hydration.
    pub fn to_model_json(
        &self,
        path: &str,
    ) -> Result<serde_json::Value, crate::model_json::ModelJsonError> {
        model_json(self.arena(), self.root(), path)
    }
}

/// An incremental parse session over the EXPRESS grammar
/// (lutaml/expressir-rs#254).
///
/// Keeps parsanol's incremental parse state across edits, so an edit
/// re-parses only what the edit invalidated, while the model wire
/// stays byte-identical to a fresh [`ParsedTree::parse`] (the parity
/// gate in `tests/incremental_parity.rs`).
///
/// On native targets the session is parsanol's edit-aware bytecode-VM
/// session ([`parsanol::portable::bytecode::VmSession`], parsanol
/// 1.8.40): it carries the VM rule-call memo and the arena across
/// edits, and its `VmSession::normalize` reuses normalized subtrees
/// keyed by raw arena node identity, so both the parse and the
/// normalize step skip the untouched regions. The EXPRESS grammar
/// compiles to a reusable program (no lookbehind, word-boundary, LR
/// run or host callbacks). Where the VM program does not compile, the
/// session falls back to the incremental walker
/// ([`parsanol::IncrementalParser`]). On wasm32 the session instead
/// re-parses the full source per edit through [`ParsedTree::parse`]:
/// parsanol's incremental cache compaction calls `std::time::Instant`
/// (panics on wasm32-unknown-unknown, "time not implemented on this
/// platform"), which trapped the wasm `Session` on construction.
///
/// The session holds the source the tree currently reflects. After a
/// failed edit the session has no tree and the next edit runs a full
/// parse (re-seeding the cache), so a live editor can keep editing
/// through syntax errors.
pub struct IncrementalSession {
    backend: SessionBackend,
    source: String,
}

/// The outcome of a byte-range edit applied through
/// [`IncrementalSession::apply_edit_range`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditOutcome {
    /// The edited source parsed; the session holds the new tree.
    Applied,
    /// The edited source did not parse; the session kept the edited
    /// source and holds no tree, so the next edit re-seeds from a full
    /// parse. The payload is the parse error's debug rendering.
    ParseFailed(String),
}

/// The session's parse engine: the edit-aware bytecode-VM session when
/// the VM program compiles (native targets), the incremental walker
/// otherwise.
enum SessionBackend {
    #[cfg(not(target_arch = "wasm32"))]
    Vm(Box<parsanol::portable::bytecode::VmSession>),
    #[cfg(not(target_arch = "wasm32"))]
    Walker {
        parser: Box<parsanol::IncrementalParser<'static>>,
        arena: Box<AstArena>,
        root: Option<parsanol::portable::AstNode>,
    },
    /// wasm32: full walker re-parse per edit (the incremental walker's
    /// cache compaction needs `std::time::Instant`, absent on
    /// wasm32-unknown-unknown).
    #[cfg(target_arch = "wasm32")]
    Full {
        arena: Box<AstArena>,
        root: Option<parsanol::portable::AstNode>,
    },
}

impl IncrementalSession {
    /// Parse `source` and keep the session's cache for later edits.
    pub fn new(source: &str) -> Result<Self, parsanol::portable::ParseError> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(program) = vm_program() {
            use parsanol::portable::bytecode::VmSession;

            let mut vm = VmSession::new(program.clone());
            vm.parse(source)?;
            vm.normalize(source);
            return Ok(Self {
                backend: SessionBackend::Vm(Box::new(vm)),
                source: source.to_string(),
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let tree = ParsedTree::parse(source)?;
            return Ok(Self {
                backend: SessionBackend::Full {
                    arena: tree.arena,
                    root: Some(tree.root),
                },
                source: source.to_string(),
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut parser = parsanol::IncrementalParser::owned(grammar().clone());
            let mut arena = Box::new(AstArena::for_input(source.len()));
            arena.set_input(source.to_string());
            let raw = parser.parse(source, arena.as_mut())?;
            let root = to_parslet_compatible(&raw, arena.as_mut(), source);
            Ok(Self {
                backend: SessionBackend::Walker {
                    parser: Box::new(parser),
                    arena,
                    root: Some(root),
                },
                source: source.to_string(),
            })
        }
    }

    /// The text the session's tree currently reflects.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether the session holds a tree (false after a failed edit).
    pub fn has_tree(&self) -> bool {
        match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            SessionBackend::Vm(vm) => vm.has_tree(),
            #[cfg(not(target_arch = "wasm32"))]
            SessionBackend::Walker { root, .. } => root.is_some(),
            #[cfg(target_arch = "wasm32")]
            SessionBackend::Full { root, .. } => root.is_some(),
        }
    }

    /// Apply one edit — replace the byte span `[offset, offset +
    /// old_length)` with `new_length` bytes to produce `new_source` —
    /// and re-parse (incrementally when the session holds a tree, from
    /// scratch after a failure).
    ///
    /// `new_source` must be the session's source with exactly that span
    /// replaced. The cache stays consistent with the parse that
    /// produced `new_source` whether or not the parse succeeds.
    pub fn apply_edit(
        &mut self,
        offset: usize,
        old_length: usize,
        new_length: usize,
        new_source: &str,
    ) -> Result<(), parsanol::portable::ParseError> {
        #[cfg(target_arch = "wasm32")]
        let _ = (offset, old_length, new_length);
        let outcome = match &mut self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            SessionBackend::Vm(vm) => {
                let outcome = if vm.has_tree() {
                    let edit = parsanol::Edit::replace(offset, old_length, new_length);
                    vm.parse_with_edit(new_source, edit)
                } else {
                    vm.parse(new_source)
                };
                // Re-normalize through the session's normalize cache:
                // only the edited region and its path to the root
                // re-normalize; untouched subtrees are shared with the
                // previous result.
                outcome.map(|_| {
                    vm.normalize(new_source);
                })
            }
            #[cfg(not(target_arch = "wasm32"))]
            SessionBackend::Walker {
                parser,
                arena,
                root,
            } => {
                let mut new_arena = Box::new(AstArena::for_input(new_source.len()));
                new_arena.set_input(new_source.to_string());
                let outcome = if root.is_some() {
                    let edit = parsanol::Edit::replace(offset, old_length, new_length);
                    parser
                        .parse_with_edit(new_source, new_arena.as_mut(), edit)
                        .map(|result| result.ast)
                } else {
                    parser.parse(new_source, new_arena.as_mut())
                };
                match outcome {
                    Ok(raw) => {
                        let new_root = to_parslet_compatible(&raw, new_arena.as_mut(), new_source);
                        *arena = new_arena;
                        *root = Some(new_root);
                        Ok(())
                    }
                    Err(error) => {
                        *root = None;
                        Err(error)
                    }
                }
            }
            #[cfg(target_arch = "wasm32")]
            SessionBackend::Full { arena, root } => match ParsedTree::parse(new_source) {
                Ok(tree) => {
                    *arena = tree.arena;
                    *root = Some(tree.root);
                    Ok(())
                }
                Err(error) => {
                    *root = None;
                    Err(error)
                }
            },
        };
        self.source = new_source.to_string();
        outcome
    }

    /// Applies one byte-range edit — replace the bytes `[start_byte,
    /// end_byte)` of the session's source with `replacement` — and
    /// re-parses incrementally.
    ///
    /// This is the source-tracking edit the FFI session surfaces (the
    /// C ABI [`expr_session_apply_edit`](crate::ffi::c_express) and
    /// the wasm `Session` class) offer, shared so both validate the
    /// span the same way. A reversed or out-of-range span, or one whose
    /// ends are not UTF-8 character boundaries, is `Err(message)` and
    /// leaves the session untouched. A parse failure is
    /// `Ok(EditOutcome::ParseFailed(message))`: the session keeps the
    /// edited source and holds no tree, exactly as [`Self::apply_edit`]
    /// leaves it.
    pub fn apply_edit_range(
        &mut self,
        start_byte: usize,
        end_byte: usize,
        replacement: &str,
    ) -> Result<EditOutcome, String> {
        if start_byte > end_byte || end_byte > self.source.len() {
            return Err(format!(
                "edit range [{start_byte}, {end_byte}) is out of bounds for source length {}",
                self.source.len()
            ));
        }
        if !self.source.is_char_boundary(start_byte) || !self.source.is_char_boundary(end_byte) {
            return Err(format!(
                "edit range [{start_byte}, {end_byte}) is not on UTF-8 character boundaries"
            ));
        }
        let old_length = end_byte - start_byte;
        let mut new_source =
            String::with_capacity(self.source.len() - old_length + replacement.len());
        new_source.push_str(&self.source[..start_byte]);
        new_source.push_str(replacement);
        new_source.push_str(&self.source[end_byte..]);
        match self.apply_edit(start_byte, old_length, replacement.len(), &new_source) {
            Ok(()) => Ok(EditOutcome::Applied),
            Err(err) => Ok(EditOutcome::ParseFailed(format!("{err:?}"))),
        }
    }

    /// The parslet-shaped model root of the current tree, if any.
    pub fn root(&self) -> Option<&parsanol::portable::AstNode> {
        match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            SessionBackend::Vm(vm) => vm.normalized_root(),
            #[cfg(not(target_arch = "wasm32"))]
            SessionBackend::Walker { root, .. } => root.as_ref(),
            #[cfg(target_arch = "wasm32")]
            SessionBackend::Full { root, .. } => root.as_ref(),
        }
    }

    /// The arena the current tree lives in, if any.
    pub fn arena(&self) -> Option<&AstArena> {
        match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            SessionBackend::Vm(vm) => vm.normalized_root().map(|_| vm.arena()),
            #[cfg(not(target_arch = "wasm32"))]
            SessionBackend::Walker { arena, root, .. } => root.as_ref().map(|_| arena.as_ref()),
            #[cfg(target_arch = "wasm32")]
            SessionBackend::Full { arena, root } => root.as_ref().map(|_| arena.as_ref()),
        }
    }

    /// Emit the sparse lutaml-model wire JSON for the current tree —
    /// the same shape [`ParsedTree::to_model_json`] emits.
    pub fn to_model_json(
        &self,
        path: &str,
    ) -> Result<serde_json::Value, crate::model_json::ModelJsonError> {
        let Some(root) = self.root() else {
            return Err(crate::model_json::ModelJsonError::MissingNode);
        };
        let Some(arena) = self.arena() else {
            return Err(crate::model_json::ModelJsonError::MissingNode);
        };
        model_json(arena, root, path)
    }
}
