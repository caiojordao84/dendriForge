//! Language-agnostic bidirectional sync pipeline (`SyncEngine`), cross-language `Foreign`
//! export guard, and validated multi-domain mutation transactions (`04-frontends-visual-and-sync.md` §4.3, §6).

use crate::command::{BoardTransaction, EditDomain, SyncCommand, UndoRedoOutcome};
use crate::doc::{BoardDoc, DirtyViewBuffer, HardwareDecl, PresentationStore};
use crate::merge::{
    MergeOutcome, NodeTopology, collect_board_topology, collect_pou_topology,
    merge_bundle_into_board, orphan_comments_for_deleted_set,
};
use dendri_ast::{
    Assumption, AuthoringLanguage, Board, BoardLayout, BoardProgram, Comment, CommentAnchor,
    CommentPlacement as AstCommentPlacement, DataDecl, EolStyle, ExecutionKind, ModuleDecl, NodeId,
    Pou, PouBody, Stmt, StmtKind, TypeDecl, TypeRef,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, FrontendOutput, FrontendResult, LanguageFrontend, Paradigm,
    check_program_foreign_export, normalize_eol_to_lf, relocate_inner_comments, restore_eol,
};
use dendri_span::{Diagnostic, ErrorCode, FileId, Severity};
use dendri_validate::{ProfileCatalog, ValidateOptions, validate_project};
use std::collections::BTreeSet;
use thiserror::Error;

/// Configuration parameters controlling validation performed by [`SyncEngine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncConfig {
    /// Static call-graph recursion depth limit passed to `dendri-validate`.
    pub max_call_depth: usize,
    /// Optional [`FileId`] attached to validation diagnostics.
    pub file_id: Option<FileId>,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            max_call_depth: 64,
            file_id: None,
        }
    }
}

/// Target specification for [`SyncEngine::apply_module_edit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleEdit<'a> {
    /// Logical editor view key used for dirty-buffer tracking (e.g. `"micropython::config"`).
    pub view_key: &'a str,
    /// Embedded module `name` or `NodeId` string inside `[[boards.program.modules]]`.
    pub module_name: &'a str,
    /// Edited source text for that single module file.
    pub source: &'a str,
}

/// Target scope for [`SyncEngine::export_view`] and [`SyncEngine::project_view_or_dirty`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportScope<'a> {
    /// Export the entire board program (all POUs, modules, hardware, types, data, comments).
    Board,
    /// Export only the root entry file of a board, excluding comments/assumptions anchored
    /// inside embedded `[[boards.program.modules]]`.
    Root,
    /// Export a single POU matched by exact POU `name` or `NodeId` string.
    Pou(&'a str),
    /// Export a single embedded module matched by exact module `name` or `NodeId` string.
    Module(&'a str),
}

/// Result returned when opening/switching to a view tab without clobbering uncommitted edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewProjection {
    /// View has no dirty buffer; freshly projected from the authoritative [`BoardDoc`].
    Clean(FrontendOutput<String>),
    /// View retains an uncommitted invalid buffer with inline diagnostics until fixed or reverted.
    Dirty(DirtyViewBuffer),
}

/// Summary returned upon a committed [`SyncEngine::apply_view_edit`] or [`SyncEngine::apply_command`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncApplyReport {
    /// New monotonically incremented `BoardDoc.revision`.
    pub revision: u64,
    /// ID of the [`BoardTransaction`] pushed onto `BoardDoc.undo_stack`.
    pub transaction_id: u64,
    /// Domain of the committed edit.
    pub domain: EditDomain,
    /// Non-fatal warnings and informational diagnostics (e.g. `INFO_COMMENT_ORPHANED`, `WARN_ASSUMPTION_ACTIVE`).
    pub diagnostics: Vec<Diagnostic>,
    /// POU names created or updated by this edit (empty for non-POU table edits).
    pub updated_pous: Vec<String>,
}

/// Structured error returned when an edit or command is rejected without modifying `BoardDoc.board`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SyncEditError {
    /// Frontend failed to parse the view buffer; buffer and diagnostics are retained in `dirty_buffers`.
    #[error("parse failed for view `{view_key}` ({} diagnostic(s))", diagnostics.len())]
    ParseFailed {
        view_key: String,
        diagnostics: Vec<Diagnostic>,
    },
    /// Static semantic validation rejected the candidate board; authoritative board & revision are untouched.
    #[error("validation failed ({} diagnostic(s))", diagnostics.len())]
    ValidationFailed {
        view_key: Option<String>,
        diagnostics: Vec<Diagnostic>,
    },
    /// Targeted entity (`hardware_tag`, `data_decl`, `pou`, `comment`, `assumption`) does not exist.
    #[error("{entity} `{id}` not found")]
    NotFound { entity: String, id: String },
}

impl SyncEditError {
    /// Borrows all structured diagnostics attached to this failure (empty for [`Self::NotFound`]).
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        match self {
            Self::ParseFailed { diagnostics, .. } | Self::ValidationFailed { diagnostics, .. } => {
                diagnostics
            }
            Self::NotFound { .. } => &[],
        }
    }
}

/// Language-agnostic non-destructive bidirectional sync engine (`04-frontends-visual-and-sync.md` §6).
///
/// Driven strictly through `&dyn LanguageFrontend` so `dendri-sync` has zero dependency on
/// individual language crates.
#[derive(Debug, Clone, Default)]
pub struct SyncEngine {
    config: SyncConfig,
}

impl SyncEngine {
    /// Creates a [`SyncEngine`] with default validation configuration.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`SyncEngine`] with explicit [`SyncConfig`].
    #[must_use]
    pub const fn with_config(config: SyncConfig) -> Self {
        Self { config }
    }

    /// Returns the active [`SyncConfig`].
    #[must_use]
    pub const fn config(&self) -> &SyncConfig {
        &self.config
    }

    /// Executes the full bidirectional view edit pipeline:
    /// `Parse -> Non-Destructive Diff/Merge into candidate -> Validate -> Commit & Increment revision`.
    ///
    /// Guarantees:
    /// - Parse or validation failure leaves `doc.board`, `doc.revision`, and `doc.undo_stack`
    ///   completely untouched, and retains `src` + inline diagnostics in `doc.dirty_buffers[view_key]`.
    /// - Successful commit updates ONLY the edited POU(s) while preserving untouched OBs
    ///   (`OB_STARTUP`, `OB_HW_INT`), sibling POUs, `Foreign` nodes, `[[boards.assumptions]]`,
    ///   `[boards.presentation]`, and board metadata.
    /// - Enforces `C4` comment re-import idempotence (`frontend.matches_comment`) and `C2` orphan
    ///   preservation (`INFO_COMMENT_ORPHANED`).
    /// - Clears `doc.dirty_buffers[view_key]` on success without touching other dirty views.
    pub fn apply_view_edit(
        &self,
        doc: &mut BoardDoc,
        view_key: impl Into<String>,
        src: &str,
        frontend: &dyn LanguageFrontend,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        let view_key = view_key.into();

        // 1. Parse strictly via `&dyn LanguageFrontend`, supplying read-only sibling module
        //    signatures when the board contains embedded `[[boards.program.modules]]`.
        let parse_ctx = if !doc.board.program.modules.is_empty() && ctx.sibling_modules.is_empty() {
            ctx.with_sibling_modules(&doc.board.program.modules, None)
        } else {
            ctx.clone()
        };
        let parse_out = match frontend.parse(src, &parse_ctx) {
            Ok(out) => {
                if out.has_errors() {
                    doc.record_dirty_buffer(
                        view_key.clone(),
                        frontend.id(),
                        src.to_owned(),
                        out.diagnostics.clone(),
                    );
                    return Err(SyncEditError::ParseFailed {
                        view_key,
                        diagnostics: out.diagnostics,
                    });
                }
                out
            }
            Err(diags) => {
                doc.record_dirty_buffer(
                    view_key.clone(),
                    frontend.id(),
                    src.to_owned(),
                    diags.clone(),
                );
                return Err(SyncEditError::ParseFailed {
                    view_key,
                    diagnostics: diags,
                });
            }
        };

        // The native standalone file is authoritative. Editing a projection or a modular root
        // keeps the normal non-destructive merge for nodes that view cannot represent.
        let language = frontend.id().to_authoring_language();
        let own_source = doc.is_source()
            && doc.board.program.modules.is_empty()
            && doc
                .board
                .program
                .pous
                .iter()
                .all(|pou| matches!(pou.body, PouBody::Statements(_)))
            && (doc.board.authoring_language == AuthoringLanguage::Asl
                || doc.board.authoring_language == language);
        let merge_out = if own_source {
            let mut board = doc.board.clone();
            parse_out.value.apply_to_board(&mut board);
            board.authoring_language = language;
            if language == AuthoringLanguage::St {
                board.execution = ExecutionKind::PlcScan;
            }
            MergeOutcome {
                updated_pous: board
                    .program
                    .pous
                    .iter()
                    .map(|pou| pou.name.clone())
                    .collect(),
                board,
                diagnostics: Vec::new(),
                orphaned_comment_ids: BTreeSet::new(),
            }
        } else {
            merge_bundle_into_board(&doc.board, &parse_out.value, frontend, ctx)
        };

        // 3. Validate the merged candidate against board profile & semantics before committing
        let val_opts = self.validate_options(ctx);
        let val_project = doc.validation_project_for(&merge_out.board);
        let val_bag = validate_project(&val_project, catalog, &val_opts);

        let all_diags = combine_diagnostics(
            parse_out.diagnostics,
            merge_out.diagnostics,
            val_bag.all(),
            &merge_out.orphaned_comment_ids,
        );

        if val_bag.has_errors() {
            doc.record_dirty_buffer(
                view_key.clone(),
                frontend.id(),
                src.to_owned(),
                all_diags.clone(),
            );
            return Err(SyncEditError::ValidationFailed {
                view_key: Some(view_key),
                diagnostics: all_diags,
            });
        }

        // 4. Commit atomically, clear this view's dirty buffer, bump revision, record transaction
        let before_board = doc.board.clone();
        let before_revision = doc.revision;
        doc.board = merge_out.board;
        doc.revision = doc.revision.saturating_add(1);
        doc.clear_dirty_buffer(&view_key);

        let updated_pous = merge_out.updated_pous;
        let command = SyncCommand::ViewEdit {
            view_key,
            language: frontend.id(),
            paradigm: frontend.paradigm(),
            updated_pous: updated_pous.clone(),
        };
        let domain = command.domain();
        let label = command.describe();
        let tx_id = doc.undo_stack.allocate_id();
        doc.undo_stack.push(BoardTransaction {
            id: tx_id,
            label,
            domain,
            command,
            before_revision,
            after_revision: doc.revision,
            before_board,
            after_board: doc.board.clone(),
            diagnostics: all_diags.clone(),
        });

        Ok(SyncApplyReport {
            revision: doc.revision,
            transaction_id: tx_id,
            domain,
            diagnostics: all_diags,
            updated_pous,
        })
    }

    /// Parses `edit.source` as the contents of a single embedded module (`edit.module_name`),
    /// reconciles only that module inside `doc.board.program.modules`, runs full board validation,
    /// and commits an undoable transaction (or retains a dirty buffer on parse/validation failure).
    pub fn apply_module_edit(
        &self,
        doc: &mut BoardDoc,
        edit: ModuleEdit<'_>,
        frontend: &dyn LanguageFrontend,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        let view_key = edit.view_key.to_owned();
        let module_name = edit.module_name;
        let src = edit.source;
        let Some(mod_idx) = doc
            .board
            .program
            .modules
            .iter()
            .position(|m| m.name == module_name || m.id.as_str() == module_name)
        else {
            return Err(SyncEditError::NotFound {
                entity: "module".to_owned(),
                id: module_name.to_owned(),
            });
        };

        // 1. Parse edited module source via the target frontend with sibling module context.
        let target_mod_name = doc
            .board
            .program
            .modules
            .get(mod_idx)
            .map(|m| m.name.as_str());
        let mod_ctx = ctx.with_sibling_modules(&doc.board.program.modules, target_mod_name);
        let parsed = match frontend.parse(src, &mod_ctx) {
            Ok(out) => out,
            Err(diags) => {
                doc.record_dirty_buffer(
                    view_key.clone(),
                    frontend.id(),
                    src.to_owned(),
                    diags.clone(),
                );
                return Err(SyncEditError::ParseFailed {
                    view_key,
                    diagnostics: diags,
                });
            }
        };

        let mut candidate = doc.board.clone();
        let existing_mod = match candidate.program.modules.get(mod_idx).cloned() {
            Some(m) => m,
            None => {
                return Err(SyncEditError::NotFound {
                    entity: "module".to_owned(),
                    id: module_name.to_owned(),
                });
            }
        };

        // Collect all old NodeIds belonging to this module so we cleanly replace its comments/origin_files.
        let mut old_mod_nodes = BTreeSet::new();
        collect_module_node_ids(&existing_mod, &mut old_mod_nodes);
        let origin_file = candidate
            .presentation
            .origin_files
            .get(&existing_mod.id)
            .cloned();

        // Prefix freshly parsed IDs deterministically so they never collide with root or sibling modules.
        let mut incoming = parsed.value;
        let mod_prefix = format!("m{}_", mod_idx.saturating_add(1));
        prefix_module_bundle_ids(&mut incoming, &mod_prefix);
        crate::merge::preserve_unrepresentable_param_defaults(
            &existing_mod.pous,
            &existing_mod.types,
            &mut incoming.program.pous,
            &mut incoming.program.types,
            frontend.id(),
        );

        // Resolve any local module imports written verbatim against sibling board modules.
        let sibling_names: BTreeSet<String> = candidate
            .program
            .modules
            .iter()
            .filter(|m| m.name != existing_mod.name)
            .map(|m| m.name.clone())
            .collect();
        let mut resolved_imports: BTreeSet<String> = std::mem::take(&mut incoming.program.imports)
            .into_iter()
            .collect();
        for td in &incoming.program.types {
            if let TypeDecl::Foreign { text, .. } = td
                && let Some(target) = extract_local_import_target(text, &sibling_names)
            {
                resolved_imports.insert(format!("project.{target}"));
            }
        }
        resolved_imports.remove(&format!("project.{}", existing_mod.name));

        // Re-anchor module-level `Board` comments onto `existing_mod.id` so they stay scoped to this module.
        for c in &mut incoming.comments {
            if matches!(c.anchor, CommentAnchor::Board { .. }) {
                c.anchor = CommentAnchor::Node {
                    id: existing_mod.id.clone(),
                };
            }
        }

        let exports = collect_module_exports(&incoming.program);
        let updated_pous: Vec<String> = incoming
            .program
            .pous
            .iter()
            .map(|p| p.name.clone())
            .collect();

        // Update origin_files for new module nodes.
        candidate
            .presentation
            .origin_files
            .retain(|id, _| !old_mod_nodes.contains(id) || *id == existing_mod.id);
        if let Some(ref rel) = origin_file {
            candidate
                .presentation
                .origin_files
                .insert(existing_mod.id.clone(), rel.clone());
            for td in &incoming.program.types {
                candidate
                    .presentation
                    .origin_files
                    .insert(type_decl_id(td).clone(), rel.clone());
            }
            for d in &incoming.program.data {
                candidate
                    .presentation
                    .origin_files
                    .insert(d.id.clone(), rel.clone());
            }
            for p in &incoming.program.pous {
                candidate
                    .presentation
                    .origin_files
                    .insert(p.id.clone(), rel.clone());
            }
        }

        // Replace comments and assumptions belonging to the old module with the updated module's set.
        candidate.comments.retain(|c| match &c.anchor {
            CommentAnchor::Node { id } => !old_mod_nodes.contains(id),
            CommentAnchor::Project
            | CommentAnchor::Board { .. }
            | CommentAnchor::Component { .. }
            | CommentAnchor::Wire { .. } => true,
        });
        candidate.comments.extend(incoming.comments);
        candidate
            .assumptions
            .retain(|a| !old_mod_nodes.contains(&a.node));
        candidate.assumptions.extend(incoming.assumptions);

        if let Some(slot) = candidate.program.modules.get_mut(mod_idx) {
            slot.imports = resolved_imports.into_iter().collect();
            slot.exports = exports;
            slot.types = incoming.program.types;
            slot.data = incoming.program.data;
            slot.pous = incoming.program.pous;
        }

        // Full board static validation (catches duplicate decls, cycles, invalid references).
        let val_opts = self.validate_options(ctx);
        let val_project = doc.validation_project_for(&candidate);
        let val_bag = validate_project(&val_project, catalog, &val_opts);
        let all_diags = combine_diagnostics(
            parsed.diagnostics,
            Vec::new(),
            val_bag.all(),
            &BTreeSet::new(),
        );
        if val_bag.has_errors() {
            doc.record_dirty_buffer(
                view_key.clone(),
                frontend.id(),
                src.to_owned(),
                all_diags.clone(),
            );
            return Err(SyncEditError::ValidationFailed {
                view_key: Some(view_key),
                diagnostics: all_diags,
            });
        }

        let before_board = doc.board.clone();
        let before_revision = doc.revision;
        doc.board = candidate;
        doc.revision = doc.revision.saturating_add(1);
        doc.clear_dirty_buffer(&view_key);

        let command = SyncCommand::ViewEdit {
            view_key,
            language: frontend.id(),
            paradigm: frontend.paradigm(),
            updated_pous: updated_pous.clone(),
        };
        let domain = command.domain();
        let label = format!("Edit module `{}` ({})", existing_mod.name, frontend.id());
        let tx_id = doc.undo_stack.allocate_id();
        doc.undo_stack.push(BoardTransaction {
            id: tx_id,
            label,
            domain,
            command,
            before_revision,
            after_revision: doc.revision,
            before_board,
            after_board: doc.board.clone(),
            diagnostics: all_diags.clone(),
        });

        Ok(SyncApplyReport {
            revision: doc.revision,
            transaction_id: tx_id,
            domain,
            diagnostics: all_diags,
            updated_pous,
        })
    }

    /// Adds a new empty embedded module (`[[boards.program.modules]]`) inside an undoable transaction.
    pub fn add_module(
        &self,
        doc: &mut BoardDoc,
        name: impl Into<String>,
        origin_file: Option<String>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        let name = name.into();
        let mut next_num = doc.board.program.modules.len().saturating_add(1);
        let mut mod_id = NodeId::new(format!("n_mod_{next_num:04}"));
        while doc.board.program.modules.iter().any(|m| m.id == mod_id) {
            next_num = next_num.saturating_add(1);
            mod_id = NodeId::new(format!("n_mod_{next_num:04}"));
        }
        self.apply_command(
            doc,
            SyncCommand::AddModule {
                id: mod_id,
                name,
                origin_file,
            },
            ctx,
            catalog,
        )
    }

    /// Applies any structured [`SyncCommand`] (I/O Tag Table, Data Table, POUs, Comments,
    /// Assumptions, PresentationStore, Canvas Layout, or atomic `Batch`) through static
    /// validation, monotonic revision bumping, and the unified [`crate::UndoStack`].
    ///
    /// Dirty buffers in open views are NEVER overwritten or cleared by table/metadata commands.
    pub fn apply_command(
        &self,
        doc: &mut BoardDoc,
        command: SyncCommand,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        let mut candidate = doc.board.clone();
        let mut pre_diags = Vec::new();
        let mut orphaned_ids = BTreeSet::new();
        let mut updated_pous = Vec::new();

        apply_command_to_candidate(
            &mut candidate,
            &command,
            &mut pre_diags,
            &mut orphaned_ids,
            &mut updated_pous,
        )?;

        let val_opts = self.validate_options(ctx);
        let val_project = doc.validation_project_for(&candidate);
        let val_bag = validate_project(&val_project, catalog, &val_opts);

        let all_diags = combine_diagnostics(Vec::new(), pre_diags, val_bag.all(), &orphaned_ids);

        if val_bag.has_errors() {
            return Err(SyncEditError::ValidationFailed {
                view_key: None,
                diagnostics: all_diags,
            });
        }

        let before_board = doc.board.clone();
        let before_revision = doc.revision;
        doc.board = candidate;
        doc.revision = doc.revision.saturating_add(1);

        let domain = command.domain();
        let label = command.describe();
        let tx_id = doc.undo_stack.allocate_id();
        doc.undo_stack.push(BoardTransaction {
            id: tx_id,
            label,
            domain,
            command,
            before_revision,
            after_revision: doc.revision,
            before_board,
            after_board: doc.board.clone(),
            diagnostics: all_diags.clone(),
        });

        Ok(SyncApplyReport {
            revision: doc.revision,
            transaction_id: tx_id,
            domain,
            diagnostics: all_diags,
            updated_pous,
        })
    }

    /// Projects `doc` into `frontend`'s target language with strict cross-language `Foreign` export
    /// gating (`check_program_foreign_export`) and `Inner` comment relocation (`INFO_COMMENT_RELOCATED`).
    ///
    /// - Exporting a board/POU containing `Foreign` to a *different* language returns
    ///   four-part `ERR_FOREIGN_EXPORT_BLOCKED` unless `allow_foreign == true`.
    /// - Same-language emission is NEVER blocked regardless of `allow_foreign`.
    /// - Never mutates `doc.board` or `doc.dirty_buffers`.
    pub fn export_view(
        &self,
        doc: &BoardDoc,
        scope: ExportScope<'_>,
        frontend: &dyn LanguageFrontend,
        ctx: &BoardContext,
        allow_foreign: bool,
    ) -> FrontendResult<String> {
        let mut bundle = build_export_bundle(&doc.board, scope)?;

        let mut effective_ctx = match scope {
            ExportScope::Board => ctx.clone(),
            ExportScope::Root | ExportScope::Pou(_) => {
                ctx.with_sibling_modules(&doc.board.program.modules, None)
            }
            ExportScope::Module(target) => {
                ctx.with_sibling_modules(&doc.board.program.modules, Some(target))
            }
        };
        effective_ctx.allow_foreign_export = allow_foreign;

        // Enforce cross-language Foreign export gate (same-language is NEVER blocked)
        check_program_foreign_export(&bundle.program, frontend.id(), &effective_ctx)?;

        // Projection-only relocation of Inner comments on cross-language / visual targets
        let (projected_comments, reloc_diags) =
            relocate_inner_comments(&bundle.comments, frontend.id(), Some(&doc.board.id));
        bundle.comments = projected_comments;

        let mut emit_out = frontend.emit(&bundle, &effective_ctx)?;

        // Restore original EOL style on same-language textual emission (`01` §7)
        if frontend.paradigm() == Paradigm::Textual
            && frontend.id().to_authoring_language() == doc.board.authoring_language
        {
            emit_out.value = restore_eol(&emit_out.value, doc.board.presentation.eol_style);
        }

        let mut all_diags = reloc_diags;
        all_diags.extend(emit_out.diagnostics);
        Ok(FrontendOutput::with_diagnostics(emit_out.value, all_diags))
    }

    /// Returns the retained [`DirtyViewBuffer`] if `view_key` is dirty (preventing silent discard
    /// on tab switch), or projects a clean view via [`Self::export_view`] otherwise.
    pub fn project_view_or_dirty(
        &self,
        doc: &BoardDoc,
        view_key: &str,
        scope: ExportScope<'_>,
        frontend: &dyn LanguageFrontend,
        ctx: &BoardContext,
        allow_foreign: bool,
    ) -> Result<ViewProjection, Vec<Diagnostic>> {
        if let Some(dirty) = doc.dirty_buffer(view_key) {
            return Ok(ViewProjection::Dirty(dirty.clone()));
        }
        let clean = self.export_view(doc, scope, frontend, ctx, allow_foreign)?;
        Ok(ViewProjection::Clean(clean))
    }

    /// Atomically undoes the latest transaction on `doc` (monotonic revision, dirty-buffer safe).
    pub fn undo(&self, doc: &mut BoardDoc) -> Option<UndoRedoOutcome> {
        doc.undo()
    }

    /// Atomically redoes the latest undone transaction on `doc` (monotonic revision, dirty-buffer safe).
    pub fn redo(&self, doc: &mut BoardDoc) -> Option<UndoRedoOutcome> {
        doc.redo()
    }

    // -----------------------------------------------------------------------
    // First-Class Domain Mutation Helpers (I/O Tag Table, Data, POUs,
    // Assumptions, Verbatim Comments, PresentationStore, Canvas Layout)
    // -----------------------------------------------------------------------

    /// Adds a hardware I/O tag declaration (`[[boards.program.hardware]]`).
    pub fn add_hardware_tag(
        &self,
        doc: &mut BoardDoc,
        decl: HardwareDecl,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::AddHardwareTag(decl), ctx, catalog)
    }

    /// Updates an existing hardware I/O tag declaration matched by `decl.id`.
    pub fn update_hardware_tag(
        &self,
        doc: &mut BoardDoc,
        decl: HardwareDecl,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::UpdateHardwareTag(decl), ctx, catalog)
    }

    /// Removes a hardware I/O tag declaration by `id` while preserving its comments (`INFO_COMMENT_ORPHANED`).
    pub fn remove_hardware_tag(
        &self,
        doc: &mut BoardDoc,
        id: NodeId,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::RemoveHardwareTag { id }, ctx, catalog)
    }

    /// Inserts or updates a global board variable / FB instance (`[[boards.program.data]]`).
    pub fn upsert_data_decl(
        &self,
        doc: &mut BoardDoc,
        decl: DataDecl,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::UpsertDataDecl(decl), ctx, catalog)
    }

    /// Removes a global board variable by `id` while preserving its comments (`INFO_COMMENT_ORPHANED`).
    pub fn remove_data_decl(
        &self,
        doc: &mut BoardDoc,
        id: NodeId,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::RemoveDataDecl { id }, ctx, catalog)
    }

    /// Inserts or updates a POU structurally while preserving all sibling POUs.
    pub fn upsert_pou(
        &self,
        doc: &mut BoardDoc,
        pou: Pou,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::UpsertPou(pou), ctx, catalog)
    }

    /// Explicitly removes a POU by `id`, preserving all comments inside it (`INFO_COMMENT_ORPHANED`).
    pub fn remove_pou(
        &self,
        doc: &mut BoardDoc,
        id: NodeId,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::RemovePou { id }, ctx, catalog)
    }

    /// Updates a POU's per-POU `preferred_view`.
    pub fn set_pou_preferred_view(
        &self,
        doc: &mut BoardDoc,
        pou_id: NodeId,
        preferred_view: Option<AuthoringLanguage>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(
            doc,
            SyncCommand::SetPouPreferredView {
                pou_id,
                preferred_view,
            },
            ctx,
            catalog,
        )
    }

    /// Records or updates an explicit simulation assumption (`[[boards.assumptions]]`).
    pub fn record_assumption(
        &self,
        doc: &mut BoardDoc,
        assumption: Assumption,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::RecordAssumption(assumption), ctx, catalog)
    }

    /// Removes a simulation assumption targeting `(node, expr_ordinal)`.
    pub fn remove_assumption(
        &self,
        doc: &mut BoardDoc,
        node: NodeId,
        expr_ordinal: Option<u32>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(
            doc,
            SyncCommand::RemoveAssumption { node, expr_ordinal },
            ctx,
            catalog,
        )
    }

    /// Appends a new first-class verbatim comment (`[[boards.comments]]`).
    pub fn add_comment(
        &self,
        doc: &mut BoardDoc,
        comment: Comment,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::AddComment(comment), ctx, catalog)
    }

    /// Updates a comment's verbatim text by `id`.
    pub fn update_comment_text(
        &self,
        doc: &mut BoardDoc,
        id: impl Into<String>,
        text: impl Into<String>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(
            doc,
            SyncCommand::UpdateCommentText {
                id: id.into(),
                text: text.into(),
            },
            ctx,
            catalog,
        )
    }

    /// Re-anchors or updates placement of an existing comment (e.g. adopting a `dangling` comment).
    #[allow(clippy::too_many_arguments)]
    pub fn reanchor_comment(
        &self,
        doc: &mut BoardDoc,
        id: impl Into<String>,
        anchor: CommentAnchor,
        placement: AstCommentPlacement,
        token_ordinal: Option<u32>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(
            doc,
            SyncCommand::ReanchorComment {
                id: id.into(),
                anchor,
                placement,
                token_ordinal,
            },
            ctx,
            catalog,
        )
    }

    /// Explicitly removes a comment by `id` (e.g., user action in Comments Panel).
    pub fn remove_comment(
        &self,
        doc: &mut BoardDoc,
        id: impl Into<String>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(
            doc,
            SyncCommand::RemoveComment { id: id.into() },
            ctx,
            catalog,
        )
    }

    /// Updates the board's preserved same-language EOL style in `[boards.presentation]`.
    pub fn set_eol_style(
        &self,
        doc: &mut BoardDoc,
        eol_style: EolStyle,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::SetEolStyle(eol_style), ctx, catalog)
    }

    /// Updates optional `blank_lines_before` spacing (`0..=2`) for `node` in [`PresentationStore`].
    pub fn set_blank_lines_before(
        &self,
        doc: &mut BoardDoc,
        node: NodeId,
        blank_lines: Option<u8>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(
            doc,
            SyncCommand::SetBlankLinesBefore { node, blank_lines },
            ctx,
            catalog,
        )
    }

    /// Updates multi-file `origin_files` path for `node` in [`PresentationStore`].
    pub fn set_origin_file(
        &self,
        doc: &mut BoardDoc,
        node: NodeId,
        path: Option<String>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::SetOriginFile { node, path }, ctx, catalog)
    }

    /// Updates visual diagram `(x, y)` coordinates for `node` in [`PresentationStore`].
    pub fn set_node_coords(
        &self,
        doc: &mut BoardDoc,
        node: NodeId,
        coords: Option<[f64; 2]>,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(
            doc,
            SyncCommand::SetNodeCoords { node, coords },
            ctx,
            catalog,
        )
    }

    /// Replaces the non-executable [`PresentationStore`] atomically (never touches comments or ASL).
    pub fn replace_presentation(
        &self,
        doc: &mut BoardDoc,
        presentation: PresentationStore,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(
            doc,
            SyncCommand::ReplacePresentation(presentation),
            ctx,
            catalog,
        )
    }

    /// Updates the board's canvas placement metadata (`[boards.layout]`).
    pub fn update_board_layout(
        &self,
        doc: &mut BoardDoc,
        layout: BoardLayout,
        ctx: &BoardContext,
        catalog: &dyn ProfileCatalog,
    ) -> Result<SyncApplyReport, SyncEditError> {
        self.apply_command(doc, SyncCommand::UpdateBoardLayout(layout), ctx, catalog)
    }

    fn validate_options(&self, ctx: &BoardContext) -> ValidateOptions {
        ValidateOptions {
            file_id: self.config.file_id,
            max_call_depth: self.config.max_call_depth,
            comment_encoding: ctx.comment_encoding,
            export_target_language: None,
            allow_foreign_export: ctx.allow_foreign_export,
        }
    }
}

fn apply_command_to_candidate(
    candidate: &mut Board,
    command: &SyncCommand,
    pre_diags: &mut Vec<Diagnostic>,
    orphaned_ids: &mut BTreeSet<String>,
    updated_pous: &mut Vec<String>,
) -> Result<(), SyncEditError> {
    match command {
        SyncCommand::ViewEdit { view_key, .. } => {
            return Err(SyncEditError::ValidationFailed {
                view_key: Some(view_key.clone()),
                diagnostics: vec![
                    Diagnostic::new(
                        ErrorCode::ErrUnknownField,
                        "SyncCommand::ViewEdit must be applied through SyncEngine::apply_view_edit",
                    )
                    .with_board_id(&candidate.id),
                ],
            });
        }
        SyncCommand::AddHardwareTag(decl) => {
            candidate.program.hardware.push(decl.clone());
        }
        SyncCommand::UpdateHardwareTag(decl) => {
            if let Some(slot) = candidate
                .program
                .hardware
                .iter_mut()
                .find(|h| h.id == decl.id)
            {
                *slot = decl.clone();
            } else {
                return Err(SyncEditError::NotFound {
                    entity: "hardware_tag".to_owned(),
                    id: decl.id.to_string(),
                });
            }
        }
        SyncCommand::RemoveHardwareTag { id } => {
            let before_topo = collect_board_topology(candidate);
            let Some(pos) = candidate.program.hardware.iter().position(|h| &h.id == id) else {
                return Err(SyncEditError::NotFound {
                    entity: "hardware_tag".to_owned(),
                    id: id.to_string(),
                });
            };
            candidate.program.hardware.remove(pos);
            let after_topo = collect_board_topology(candidate);
            let deleted: BTreeSet<NodeId> = [id.clone()].into_iter().collect();
            let (diags, newly_orphaned) = orphan_comments_for_deleted_set(
                &mut candidate.comments,
                &deleted,
                &before_topo.parent_of,
                &after_topo.all_nodes,
                &candidate.id,
            );
            pre_diags.extend(diags);
            orphaned_ids.extend(newly_orphaned);
            candidate.assumptions.retain(|a| &a.node != id);
        }
        SyncCommand::UpsertDataDecl(decl) => {
            let before_topo = collect_board_topology(candidate);
            let replaced_id = if let Some(slot) = candidate
                .program
                .data
                .iter_mut()
                .find(|d| d.id == decl.id || d.name == decl.name)
            {
                let old_id = slot.id.clone();
                *slot = decl.clone();
                (old_id != decl.id).then_some(old_id)
            } else {
                candidate.program.data.push(decl.clone());
                None
            };
            if let Some(old_id) = replaced_id {
                let after_topo = collect_board_topology(candidate);
                let deleted: BTreeSet<NodeId> = [old_id.clone()].into_iter().collect();
                let (diags, newly_orphaned) = orphan_comments_for_deleted_set(
                    &mut candidate.comments,
                    &deleted,
                    &before_topo.parent_of,
                    &after_topo.all_nodes,
                    &candidate.id,
                );
                pre_diags.extend(diags);
                orphaned_ids.extend(newly_orphaned);
                candidate.assumptions.retain(|a| a.node != old_id);
            }
        }
        SyncCommand::RemoveDataDecl { id } => {
            let before_topo = collect_board_topology(candidate);
            let Some(pos) = candidate.program.data.iter().position(|d| &d.id == id) else {
                return Err(SyncEditError::NotFound {
                    entity: "data_decl".to_owned(),
                    id: id.to_string(),
                });
            };
            candidate.program.data.remove(pos);
            let after_topo = collect_board_topology(candidate);
            let deleted: BTreeSet<NodeId> = [id.clone()].into_iter().collect();
            let (diags, newly_orphaned) = orphan_comments_for_deleted_set(
                &mut candidate.comments,
                &deleted,
                &before_topo.parent_of,
                &after_topo.all_nodes,
                &candidate.id,
            );
            pre_diags.extend(diags);
            orphaned_ids.extend(newly_orphaned);
            candidate.assumptions.retain(|a| &a.node != id);
        }
        SyncCommand::UpsertPou(pou) => {
            let before_topo = collect_board_topology(candidate);
            let mut old_pou_topo = NodeTopology::default();
            let mut replaced = false;

            if let Some(slot) = candidate
                .program
                .pous
                .iter_mut()
                .find(|p| p.id == pou.id || p.name == pou.name)
            {
                collect_pou_topology(slot, None, &mut old_pou_topo);
                *slot = pou.clone();
                replaced = true;
            } else {
                for module in &mut candidate.program.modules {
                    let mod_id = module.id.clone();
                    if let Some(slot) = module
                        .pous
                        .iter_mut()
                        .find(|p| p.id == pou.id || p.name == pou.name)
                    {
                        collect_pou_topology(slot, Some(&mod_id), &mut old_pou_topo);
                        *slot = pou.clone();
                        replaced = true;
                        break;
                    }
                }
            }

            if !replaced {
                candidate.program.pous.push(pou.clone());
            }
            updated_pous.push(pou.name.clone());

            if replaced {
                let after_topo = collect_board_topology(candidate);
                let deleted: BTreeSet<NodeId> = old_pou_topo
                    .all_nodes
                    .into_iter()
                    .filter(|nid| !after_topo.all_nodes.contains(nid))
                    .collect();
                if !deleted.is_empty() {
                    let (diags, newly_orphaned) = orphan_comments_for_deleted_set(
                        &mut candidate.comments,
                        &deleted,
                        &before_topo.parent_of,
                        &after_topo.all_nodes,
                        &candidate.id,
                    );
                    pre_diags.extend(diags);
                    orphaned_ids.extend(newly_orphaned);
                    candidate.assumptions.retain(|a| !deleted.contains(&a.node));
                }
            }
        }
        SyncCommand::RemovePou { id } => {
            let before_topo = collect_board_topology(candidate);
            let mut removed_topo = NodeTopology::default();
            let mut removed = false;

            if let Some(pos) = candidate.program.pous.iter().position(|p| &p.id == id) {
                let removed_pou = candidate.program.pous.remove(pos);
                collect_pou_topology(&removed_pou, None, &mut removed_topo);
                removed = true;
            } else {
                for module in &mut candidate.program.modules {
                    let mod_id = module.id.clone();
                    if let Some(pos) = module.pous.iter().position(|p| &p.id == id) {
                        let removed_pou = module.pous.remove(pos);
                        collect_pou_topology(&removed_pou, Some(&mod_id), &mut removed_topo);
                        removed = true;
                        break;
                    }
                }
            }

            if !removed {
                return Err(SyncEditError::NotFound {
                    entity: "pou".to_owned(),
                    id: id.to_string(),
                });
            }

            let after_topo = collect_board_topology(candidate);
            let (diags, newly_orphaned) = orphan_comments_for_deleted_set(
                &mut candidate.comments,
                &removed_topo.all_nodes,
                &before_topo.parent_of,
                &after_topo.all_nodes,
                &candidate.id,
            );
            pre_diags.extend(diags);
            orphaned_ids.extend(newly_orphaned);
            candidate
                .assumptions
                .retain(|a| !removed_topo.all_nodes.contains(&a.node));
        }
        SyncCommand::SetPouPreferredView {
            pou_id,
            preferred_view,
        } => {
            let mut found = false;
            if let Some(pou) = candidate.program.pous.iter_mut().find(|p| &p.id == pou_id) {
                pou.preferred_view = *preferred_view;
                updated_pous.push(pou.name.clone());
                found = true;
            } else {
                for module in &mut candidate.program.modules {
                    if let Some(pou) = module.pous.iter_mut().find(|p| &p.id == pou_id) {
                        pou.preferred_view = *preferred_view;
                        updated_pous.push(pou.name.clone());
                        found = true;
                        break;
                    }
                }
            }
            if !found {
                return Err(SyncEditError::NotFound {
                    entity: "pou".to_owned(),
                    id: pou_id.to_string(),
                });
            }
        }
        SyncCommand::RecordAssumption(assumption) => {
            if let Some(slot) = candidate
                .assumptions
                .iter_mut()
                .find(|a| a.node == assumption.node && a.expr_ordinal == assumption.expr_ordinal)
            {
                *slot = assumption.clone();
            } else {
                candidate.assumptions.push(assumption.clone());
            }
        }
        SyncCommand::RemoveAssumption { node, expr_ordinal } => {
            let Some(pos) = candidate
                .assumptions
                .iter()
                .position(|a| &a.node == node && a.expr_ordinal == *expr_ordinal)
            else {
                let id_desc = match expr_ordinal {
                    Some(ord) => format!("{node}#{ord}"),
                    None => node.to_string(),
                };
                return Err(SyncEditError::NotFound {
                    entity: "assumption".to_owned(),
                    id: id_desc,
                });
            };
            candidate.assumptions.remove(pos);
        }
        SyncCommand::AddComment(comment) => {
            let mut normalized = comment.clone();
            normalized.text = normalize_eol_to_lf(&normalized.text);
            candidate.comments.push(normalized);
        }
        SyncCommand::UpdateCommentText { id, text } => {
            if let Some(slot) = candidate.comments.iter_mut().find(|c| &c.id == id) {
                slot.text = normalize_eol_to_lf(text);
            } else {
                return Err(SyncEditError::NotFound {
                    entity: "comment".to_owned(),
                    id: id.clone(),
                });
            }
        }
        SyncCommand::ReanchorComment {
            id,
            anchor,
            placement,
            token_ordinal,
        } => {
            if let Some(slot) = candidate.comments.iter_mut().find(|c| &c.id == id) {
                slot.anchor = anchor.clone();
                slot.placement = *placement;
                slot.token_ordinal = *token_ordinal;
            } else {
                return Err(SyncEditError::NotFound {
                    entity: "comment".to_owned(),
                    id: id.clone(),
                });
            }
        }
        SyncCommand::RemoveComment { id } => {
            let Some(pos) = candidate.comments.iter().position(|c| &c.id == id) else {
                return Err(SyncEditError::NotFound {
                    entity: "comment".to_owned(),
                    id: id.clone(),
                });
            };
            candidate.comments.remove(pos);
        }
        SyncCommand::SetEolStyle(eol) => {
            candidate.presentation.eol_style = *eol;
        }
        SyncCommand::SetBlankLinesBefore { node, blank_lines } => match blank_lines {
            Some(lines) => {
                candidate
                    .presentation
                    .blank_lines_before
                    .insert(node.clone(), (*lines).min(2));
            }
            None => {
                let _ = candidate.presentation.blank_lines_before.remove(node);
            }
        },
        SyncCommand::SetOriginFile { node, path } => match path {
            Some(p) => {
                candidate
                    .presentation
                    .origin_files
                    .insert(node.clone(), p.clone());
            }
            None => {
                let _ = candidate.presentation.origin_files.remove(node);
            }
        },
        SyncCommand::SetNodeCoords { node, coords } => match coords {
            Some(xy) => {
                candidate.presentation.node_coords.insert(node.clone(), *xy);
            }
            None => {
                let _ = candidate.presentation.node_coords.remove(node);
            }
        },
        SyncCommand::ReplacePresentation(pres) => {
            let mut clamped = pres.clone();
            for val in clamped.blank_lines_before.values_mut() {
                *val = (*val).min(2);
            }
            candidate.presentation = clamped;
        }
        SyncCommand::UpdateBoardLayout(layout) => {
            candidate.layout = layout.clone();
        }
        SyncCommand::AddModule {
            id,
            name,
            origin_file,
        } => {
            if let Some(path) = origin_file {
                candidate
                    .presentation
                    .origin_files
                    .insert(id.clone(), path.clone());
            }
            candidate.program.modules.push(ModuleDecl {
                id: id.clone(),
                name: name.clone(),
                imports: vec!["std.iec.*".to_owned()],
                exports: Vec::new(),
                types: Vec::new(),
                data: Vec::new(),
                pous: Vec::new(),
                span: dendri_span::Span::default(),
            });
        }
        SyncCommand::Batch { label: _, commands } => {
            for sub in commands {
                apply_command_to_candidate(candidate, sub, pre_diags, orphaned_ids, updated_pous)?;
            }
        }
    }
    Ok(())
}

/// Combines parse, merge, and validation diagnostics while deduplicating redundant
/// `INFO_COMMENT_ORPHANED` messages already emitted with richer node-deletion context.
fn combine_diagnostics(
    parse_diags: Vec<Diagnostic>,
    merge_diags: Vec<Diagnostic>,
    validation_diags: &[Diagnostic],
    newly_orphaned_comment_ids: &BTreeSet<String>,
) -> Vec<Diagnostic> {
    let mut all = Vec::with_capacity(
        parse_diags
            .len()
            .saturating_add(merge_diags.len())
            .saturating_add(validation_diags.len()),
    );
    all.extend(parse_diags);
    all.extend(merge_diags);
    for diag in validation_diags {
        if diag.code == ErrorCode::InfoCommentOrphaned
            && diag.severity == Severity::Info
            && newly_orphaned_comment_ids
                .iter()
                .any(|cid| diag.message.contains(&format!("`{cid}`")))
        {
            continue;
        }
        all.push(diag.clone());
    }
    all
}

fn build_export_bundle(
    board: &Board,
    scope: ExportScope<'_>,
) -> Result<BoardProgramBundle, Vec<Diagnostic>> {
    match scope {
        ExportScope::Board => Ok(BoardProgramBundle::from_board(board)),
        ExportScope::Root => {
            let mut module_nodes = BTreeSet::new();
            for m in &board.program.modules {
                collect_module_node_ids(m, &mut module_nodes);
            }
            let root_comments: Vec<Comment> = board
                .comments
                .iter()
                .filter(|c| match &c.anchor {
                    CommentAnchor::Node { id } => !module_nodes.contains(id),
                    CommentAnchor::Project
                    | CommentAnchor::Board { .. }
                    | CommentAnchor::Component { .. }
                    | CommentAnchor::Wire { .. } => true,
                })
                .cloned()
                .collect();
            let root_assumptions: Vec<Assumption> = board
                .assumptions
                .iter()
                .filter(|a| !module_nodes.contains(&a.node))
                .cloned()
                .collect();
            Ok(BoardProgramBundle {
                program: BoardProgram {
                    imports: board.program.imports.clone(),
                    hardware: board.program.hardware.clone(),
                    types: board.program.types.clone(),
                    data: board.program.data.clone(),
                    modules: Vec::new(),
                    pous: board.program.pous.clone(),
                },
                comments: root_comments,
                assumptions: root_assumptions,
                presentation: board.presentation.clone(),
            })
        }
        ExportScope::Module(target) => {
            let Some(module) = board
                .program
                .modules
                .iter()
                .find(|m| m.name == target || m.id.as_str() == target)
            else {
                return Err(vec![
                    Diagnostic::new(
                        ErrorCode::ErrUndeclaredSymbol,
                        format!("module `{target}` not found on board `{}`", board.id),
                    )
                    .with_board_id(&board.id),
                ]);
            };

            let mut mod_nodes = BTreeSet::new();
            collect_module_node_ids(module, &mut mod_nodes);

            let scoped_comments: Vec<Comment> = board
                .comments
                .iter()
                .filter(|c| match &c.anchor {
                    CommentAnchor::Node { id } => mod_nodes.contains(id),
                    CommentAnchor::Project
                    | CommentAnchor::Board { .. }
                    | CommentAnchor::Component { .. }
                    | CommentAnchor::Wire { .. } => false,
                })
                .cloned()
                .map(|mut c| {
                    if matches!(&c.anchor, CommentAnchor::Node { id } if *id == module.id) {
                        c.anchor = CommentAnchor::Board {
                            id: board.id.clone(),
                        };
                    }
                    c
                })
                .collect();

            let scoped_assumptions: Vec<Assumption> = board
                .assumptions
                .iter()
                .filter(|a| mod_nodes.contains(&a.node))
                .cloned()
                .collect();

            Ok(BoardProgramBundle {
                program: BoardProgram {
                    imports: module.imports.clone(),
                    hardware: Vec::new(),
                    types: module.types.clone(),
                    data: module.data.clone(),
                    modules: Vec::new(),
                    pous: module.pous.clone(),
                },
                comments: scoped_comments,
                assumptions: scoped_assumptions,
                presentation: board.presentation.clone(),
            })
        }
        ExportScope::Pou(target) => {
            let found_pou = board
                .program
                .pous
                .iter()
                .find(|p| p.name == target || p.id.as_str() == target)
                .or_else(|| {
                    board.program.modules.iter().find_map(|m| {
                        m.pous
                            .iter()
                            .find(|p| p.name == target || p.id.as_str() == target)
                    })
                });

            let Some(pou) = found_pou else {
                return Err(vec![
                    Diagnostic::new(
                        ErrorCode::ErrUndeclaredSymbol,
                        format!("POU `{target}` not found on board `{}`", board.id),
                    )
                    .with_board_id(&board.id),
                ]);
            };

            let mut pou_topo = NodeTopology::default();
            collect_pou_topology(pou, None, &mut pou_topo);

            let referenced_type_names = collect_pou_named_types(pou);
            let scoped_types: Vec<TypeDecl> = board
                .program
                .types
                .iter()
                .filter(|td| match td {
                    TypeDecl::Struct { .. }
                    | TypeDecl::Enum { .. }
                    | TypeDecl::Interface { .. }
                    | TypeDecl::Extends { .. }
                    | TypeDecl::Implements { .. } => true,
                    TypeDecl::Foreign { name, .. } => name
                        .as_deref()
                        .is_some_and(|n| referenced_type_names.contains(n)),
                })
                .cloned()
                .collect();

            let scoped_comments: Vec<Comment> = board
                .comments
                .iter()
                .filter(|c| match &c.anchor {
                    CommentAnchor::Node { id } => pou_topo.all_nodes.contains(id),
                    CommentAnchor::Project
                    | CommentAnchor::Board { .. }
                    | CommentAnchor::Component { .. }
                    | CommentAnchor::Wire { .. } => false,
                })
                .cloned()
                .collect();

            let scoped_assumptions: Vec<Assumption> = board
                .assumptions
                .iter()
                .filter(|a| pou_topo.all_nodes.contains(&a.node))
                .cloned()
                .collect();

            Ok(BoardProgramBundle {
                program: BoardProgram {
                    imports: board.program.imports.clone(),
                    hardware: board.program.hardware.clone(),
                    types: scoped_types,
                    data: board.program.data.clone(),
                    modules: Vec::new(),
                    pous: vec![pou.clone()],
                },
                comments: scoped_comments,
                assumptions: scoped_assumptions,
                presentation: board.presentation.clone(),
            })
        }
    }
}

fn collect_pou_named_types(pou: &Pou) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for param in &pou.params {
        collect_type_ref_names(&param.ty, &mut names);
    }
    for local in &pou.locals {
        collect_type_ref_names(&local.ty, &mut names);
    }
    if let dendri_ast::PouKind::Fc { return_type } = &pou.kind {
        collect_type_ref_names(return_type, &mut names);
    }
    names
}

fn collect_type_ref_names(ty: &TypeRef, out: &mut BTreeSet<String>) {
    match ty {
        TypeRef::Void | TypeRef::Scalar { .. } | TypeRef::Fb { .. } => {}
        TypeRef::Named { name } => {
            out.insert(name.clone());
        }
        TypeRef::Array { elem, len: _ } => collect_type_ref_names(elem, out),
    }
}

fn type_decl_id(td: &TypeDecl) -> &NodeId {
    match td {
        TypeDecl::Struct { id, .. }
        | TypeDecl::Enum { id, .. }
        | TypeDecl::Interface { id, .. }
        | TypeDecl::Extends { id, .. }
        | TypeDecl::Implements { id, .. }
        | TypeDecl::Foreign { id, .. } => id,
    }
}

fn collect_module_node_ids(m: &ModuleDecl, out: &mut BTreeSet<NodeId>) {
    out.insert(m.id.clone());
    for td in &m.types {
        out.insert(type_decl_id(td).clone());
    }
    for d in &m.data {
        out.insert(d.id.clone());
    }
    for p in &m.pous {
        let mut topo = NodeTopology::default();
        collect_pou_topology(p, None, &mut topo);
        out.extend(topo.all_nodes);
    }
}

fn prefix_id(id: &mut NodeId, prefix: &str) {
    *id = NodeId::new(format!("{prefix}{}", id.as_str()));
}

fn prefix_stmts(stmts: &mut [Stmt], prefix: &str) {
    for stmt in stmts {
        prefix_id(&mut stmt.id, prefix);
        match &mut stmt.kind {
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                prefix_stmts(then_body, prefix);
                for arm in elif_arms {
                    prefix_stmts(&mut arm.body, prefix);
                }
                prefix_stmts(else_body, prefix);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    prefix_stmts(&mut c.body, prefix);
                }
                if let Some(d) = default {
                    prefix_stmts(d, prefix);
                }
            }
            StmtKind::For { body, .. } | StmtKind::While { body, .. } => {
                prefix_stmts(body, prefix);
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn prefix_module_bundle_ids(bundle: &mut BoardProgramBundle, prefix: &str) {
    for td in &mut bundle.program.types {
        match td {
            TypeDecl::Struct { id, .. }
            | TypeDecl::Enum { id, .. }
            | TypeDecl::Interface { id, .. }
            | TypeDecl::Extends { id, .. }
            | TypeDecl::Implements { id, .. }
            | TypeDecl::Foreign { id, .. } => prefix_id(id, prefix),
        }
    }
    for d in &mut bundle.program.data {
        prefix_id(&mut d.id, prefix);
    }
    for p in &mut bundle.program.pous {
        prefix_id(&mut p.id, prefix);
        for l in &mut p.locals {
            prefix_id(&mut l.id, prefix);
        }
        if let PouBody::Statements(stmts) = &mut p.body {
            prefix_stmts(stmts, prefix);
        }
    }
    for c in &mut bundle.comments {
        c.id = format!("{prefix}{}", c.id);
        if let CommentAnchor::Node { id } = &mut c.anchor {
            prefix_id(id, prefix);
        }
    }
    for a in &mut bundle.assumptions {
        prefix_id(&mut a.node, prefix);
    }
}

fn collect_module_exports(prog: &BoardProgram) -> Vec<String> {
    let mut exports = Vec::new();
    let mut push_unique = |name: &str| {
        if !name.is_empty()
            && !name.starts_with('_')
            && !name.starts_with("import_")
            && !name.starts_with("mpy_")
            && !exports.iter().any(|e: &String| e == name)
        {
            exports.push(name.to_owned());
        }
    };
    for td in &prog.types {
        match td {
            TypeDecl::Struct { name, .. }
            | TypeDecl::Enum { name, .. }
            | TypeDecl::Interface { name, .. } => push_unique(name),
            TypeDecl::Foreign { name: Some(n), .. } => push_unique(n),
            TypeDecl::Extends { .. }
            | TypeDecl::Implements { .. }
            | TypeDecl::Foreign { name: None, .. } => {}
        }
    }
    for d in &prog.data {
        push_unique(&d.name);
    }
    for p in &prog.pous {
        if !matches!(p.kind, dendri_ast::PouKind::Method { .. }) {
            push_unique(&p.name);
        }
    }
    exports
}

fn extract_local_import_target(raw: &str, siblings: &BTreeSet<String>) -> Option<String> {
    let trimmed = raw.trim();
    let candidate = if let Some(rest) = trimmed.strip_prefix("from ") {
        rest.split_whitespace().next()?
    } else {
        let rest = trimmed.strip_prefix("import ")?;
        rest.split_whitespace().next()?.trim_end_matches(',')
    };
    let clean = candidate.trim_start_matches('.');
    if siblings.contains(clean) {
        return Some(clean.to_owned());
    }
    let mut matches = siblings
        .iter()
        .filter(|s| s.rsplit('.').next() == Some(clean));
    let first = matches.next()?;
    if matches.next().is_none() {
        Some(first.clone())
    } else {
        None
    }
}
