//! AI Engineering Copilot (BYOK) workstation app (`05-ide-and-roadmap.md` §2 Wave C, Phase 9).
//!
//! Enforces two mandatory architectural invariants:
//! 1. **Pre-Apply Validation Gate**: Every proposed code or ASL edit MUST parse through
//!    its real language frontend and pass `dendri_validate::validate_project` with zero
//!    errors before Apply is permitted. Invalid proposals are hard-blocked with exact
//!    [`ErrorCode`] diagnostics.
//! 2. **`ml_restricted = true` Exclusion Gate (`03-asset-and-profile-contract.md` §4.1)**:
//!    Every board or component asset marked `ml_restricted = true` in its `[provenance]`
//!    metadata is strictly excluded from all Copilot prompts, context payloads, and
//!    outbound provider requests.
//!
//! API keys are Bring-Your-Own-Key (BYOK), read strictly from environment variables or an
//! ephemeral in-memory input field, and are NEVER persisted to disk.

use super::DendriEditorApp;
use super::copilot_transport::{ProviderHttpRequest, ProviderTask};
use crate::prefs::{CopilotPref, CopilotProvider};
use crate::theme::{self, MIN_TARGET_PX, RADIUS_SM};
use dendri_ast::{AuthoringLanguage, Board, Project, SourceProgram};
use dendri_frontend_core::{BoardContext, LanguageFrontend};
use dendri_lang_cpp::CppFrontend;
use dendri_lang_micropython::MicropythonFrontend;
use dendri_lang_rust::RustFrontend;
use dendri_lang_st::StFrontend;
use dendri_project::load_project_str;
use dendri_span::{Diagnostic, ErrorCode, Severity};
use dendri_theme::ThemePalette;
use dendri_validate::{ProfileCatalog, ValidateOptions, validate_project};
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Target authoring representation for a Copilot code proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProposalLanguage {
    Cpp,
    St,
    Micropython,
    Rust,
    Asl,
}

impl ProposalLanguage {
    const ALL: [Self; 5] = [
        Self::Cpp,
        Self::St,
        Self::Micropython,
        Self::Rust,
        Self::Asl,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Cpp => "C++",
            Self::St => "IEC ST",
            Self::Micropython => "MicroPython",
            Self::Rust => "Rust",
            Self::Asl => "ASL",
        }
    }

    const fn authoring(self) -> AuthoringLanguage {
        match self {
            Self::Cpp => AuthoringLanguage::Cpp,
            Self::St => AuthoringLanguage::St,
            Self::Micropython => AuthoringLanguage::Micropython,
            Self::Rust => AuthoringLanguage::Rust,
            Self::Asl => AuthoringLanguage::Asl,
        }
    }
}

/// Asset provenance record used by the `ml_restricted` exclusion gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AssetProvenanceRecord {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) ml_restricted: bool,
    pub(super) summary: String,
}

/// Indexed provenance catalog across boards and components.
#[derive(Debug, Clone, Default)]
pub(super) struct AssetProvenanceIndex {
    records: BTreeMap<String, AssetProvenanceRecord>,
}

#[derive(Debug, Deserialize)]
struct RawProfileEnvelope {
    meta: Option<RawProfileMeta>,
    provenance: Option<RawProvenance>,
}

#[derive(Debug, Deserialize)]
struct RawProfileMeta {
    id: Option<String>,
    name: Option<String>,
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawProvenance {
    ml_restricted: bool,
}

impl AssetProvenanceIndex {
    /// Registers one asset provenance entry (used by asset loader and automated tests).
    pub(super) fn register(&mut self, record: AssetProvenanceRecord) {
        self.records.insert(record.id.clone(), record);
    }

    /// Scans `<assets>/{boards,components,screens}/**/profile.toml` for `[provenance]`.
    #[must_use]
    pub(super) fn load_from_assets(assets_root: &Path) -> Self {
        let mut index = Self::default();
        for kind in ["boards", "components", "screens"] {
            let dir = assets_root.join(kind);
            if !dir.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            collect_profile_tomls(&dir, &mut files);
            files.sort();
            for path in files {
                let Ok(raw) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(env) = toml::from_str::<RawProfileEnvelope>(&raw) else {
                    continue;
                };
                let Some(prov) = env.provenance else {
                    continue;
                };
                let fallback_id = path
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("unknown")
                    .to_owned();
                let id = env
                    .meta
                    .as_ref()
                    .and_then(|m| m.id.clone())
                    .unwrap_or(fallback_id);
                let summary = env
                    .meta
                    .as_ref()
                    .and_then(|m| m.description.clone().or_else(|| m.name.clone()))
                    .unwrap_or_else(|| id.clone());
                index.register(AssetProvenanceRecord {
                    id,
                    kind: kind.to_owned(),
                    ml_restricted: prov.ml_restricted,
                    summary,
                });
            }
        }
        index
    }

    #[must_use]
    pub(super) fn is_ml_restricted(&self, profile_id: &str) -> bool {
        self.records
            .get(profile_id)
            .is_some_and(|rec| rec.ml_restricted)
    }

    #[must_use]
    pub(super) fn allowed_summary(&self, profile_id: &str) -> Option<&str> {
        let rec = self.records.get(profile_id)?;
        if rec.ml_restricted {
            None
        } else {
            Some(rec.summary.as_str())
        }
    }

    #[must_use]
    pub(super) fn total_ml_restricted_in_catalog(&self) -> usize {
        self.records.values().filter(|r| r.ml_restricted).count()
    }
}

fn collect_profile_tomls(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_profile_tomls(&path, out);
        } else if path.file_name().and_then(|s| s.to_str()) == Some("profile.toml") {
            out.push(path);
        }
    }
}

/// Sanitized, provenance-filtered project context safe to pass to any AI provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CopilotContext {
    pub(super) prompt_text: String,
    pub(super) included_boards: Vec<String>,
    pub(super) included_components: Vec<String>,
    pub(super) excluded_ml_restricted_count: usize,
    pub(super) audit_notes: Vec<String>,
}

/// Builds a sanitized [`CopilotContext`] that strictly excludes all `ml_restricted = true` assets.
pub(super) struct CopilotContextBuilder;

impl CopilotContextBuilder {
    #[must_use]
    pub(super) fn build(
        project: &Project,
        provenance: &AssetProvenanceIndex,
        focused_board_id: Option<&str>,
    ) -> CopilotContext {
        let mut lines = Vec::new();
        let mut included_boards = Vec::new();
        let mut included_components = Vec::new();
        let mut excluded_instance_ids = BTreeSet::new();
        let mut audit_notes = Vec::new();
        let mut excluded_ml_restricted_count = 0usize;

        lines.push(format!("Project: {}", project.meta.name));
        lines.push(format!("ASL Version: {}", project.meta.asl_version));
        if focused_board_id.is_none() {
            lines.push("Target: independent project code".to_owned());
            if let Some(source) = &project.source {
                for pou in &source.program.pous {
                    lines.push(format!("  POU `{}` ({:?})", pou.name, pou.kind));
                }
            }
        }

        for (idx, board) in project.boards.iter().enumerate() {
            if provenance.is_ml_restricted(&board.profile) {
                excluded_ml_restricted_count = excluded_ml_restricted_count.saturating_add(1);
                excluded_instance_ids.insert(board.id.clone());
                audit_notes.push(format!(
                    "Excluded board #{} from AI context (provenance.ml_restricted = true)",
                    idx + 1
                ));
                continue;
            }
            included_boards.push(board.id.clone());
            let focus_mark = if focused_board_id == Some(board.id.as_str()) {
                " [focused]"
            } else {
                ""
            };
            let desc = provenance
                .allowed_summary(&board.profile)
                .map(|s| format!(" — {s}"))
                .unwrap_or_default();
            lines.push(format!(
                "Board `{}` (profile: `{}`{desc}, execution: {:?}){focus_mark}",
                board.id, board.profile, board.execution
            ));
            for hw in &board.program.hardware {
                lines.push(format!(
                    "  Hardware tag `{}`: {:?} on pin `{}`",
                    hw.label, hw.kind, hw.pin
                ));
            }
            for pou in &board.program.pous {
                lines.push(format!("  POU `{}` ({:?})", pou.name, pou.kind));
            }
        }

        for (idx, comp) in project.components.iter().enumerate() {
            if provenance.is_ml_restricted(&comp.profile) {
                excluded_ml_restricted_count = excluded_ml_restricted_count.saturating_add(1);
                excluded_instance_ids.insert(comp.id.clone());
                audit_notes.push(format!(
                    "Excluded component #{} from AI context (provenance.ml_restricted = true)",
                    idx + 1
                ));
                continue;
            }
            included_components.push(comp.id.clone());
            let desc = provenance
                .allowed_summary(&comp.profile)
                .map(|s| format!(" — {s}"))
                .unwrap_or_default();
            lines.push(format!(
                "Component `{}` (profile: `{}`{desc})",
                comp.id, comp.profile
            ));
        }

        for wire in &project.wires {
            let from_inst = wire.from.split('.').next().unwrap_or("");
            let to_inst = wire.to.split('.').next().unwrap_or("");
            if excluded_instance_ids.contains(from_inst) || excluded_instance_ids.contains(to_inst)
            {
                continue;
            }
            lines.push(format!("Wire `{}`: {} -> {}", wire.id, wire.from, wire.to));
        }

        if excluded_ml_restricted_count > 0 {
            lines.push(format!(
                "Note: {excluded_ml_restricted_count} ML-restricted asset(s) were omitted per provenance policy."
            ));
        }

        CopilotContext {
            prompt_text: lines.join("\n"),
            included_boards,
            included_components,
            excluded_ml_restricted_count,
            audit_notes,
        }
    }
}

/// Structured diagnostic surfaced by the mandatory pre-apply validation gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProposalDiagnostic {
    pub(super) code: ErrorCode,
    pub(super) severity: Severity,
    pub(super) message: String,
}

impl ProposalDiagnostic {
    fn from_diag(d: &Diagnostic) -> Self {
        Self {
            code: d.code,
            severity: d.severity,
            message: d.message.clone(),
        }
    }

    #[must_use]
    pub(super) fn display_line(&self) -> String {
        format!(
            "{} [{}]: {}",
            self.severity.as_str(),
            self.code,
            self.message
        )
    }
}

/// Result of running a Copilot proposal through parsing + `dendri-validate`.
#[derive(Debug, Clone)]
pub(super) enum ProposalValidation {
    Valid {
        patch: ProposalPatch,
        warnings: Vec<ProposalDiagnostic>,
    },
    Rejected {
        diagnostics: Vec<ProposalDiagnostic>,
    },
}

#[derive(Debug, Clone)]
pub(super) enum ProposalPatch {
    Board {
        before: Box<Board>,
        after: Box<Board>,
    },
    Source {
        before: Option<Box<SourceProgram>>,
        after: Option<Box<SourceProgram>>,
    },
    Project {
        before: Box<Project>,
        after: Box<Project>,
    },
}

macro_rules! board_code_sections {
    ($visit:ident) => {
        $visit!(program.imports, "imports");
        $visit!(program.hardware, "hardware tags");
        $visit!(program.types, "types");
        $visit!(program.data, "globals");
        $visit!(program.modules, "modules");
        $visit!(program.pous, "POUs");
        $visit!(comments, "comments");
        $visit!(assumptions, "assumptions");
        $visit!(presentation, "source presentation");
    };
}

impl ProposalPatch {
    fn apply(&self, current: &Project) -> Result<Project, String> {
        let mut candidate = current.clone();
        match self {
            Self::Board { before, after } => {
                let board = candidate
                    .boards
                    .iter_mut()
                    .find(|board| board.id == before.id)
                    .ok_or_else(|| {
                        format!("Proposal conflict: board `{}` was removed", before.id)
                    })?;
                if board.profile != before.profile
                    || board.execution != before.execution
                    || board.scan_period_us != before.scan_period_us
                {
                    return Err(format!(
                        "Proposal conflict: the execution profile for `{}` changed",
                        board.id
                    ));
                }
                macro_rules! apply_section {
                    ($($field:ident).+, $label:literal) => {
                        apply_section(&mut board.$($field).+, &before.$($field).+, &after.$($field).+, $label)?;
                    };
                }
                board_code_sections!(apply_section);
            }
            Self::Source { before, after } => {
                apply_section(&mut candidate.source, before, after, "project code")?;
            }
            Self::Project { before, after } => {
                apply_section(
                    &mut candidate,
                    before.as_ref(),
                    after.as_ref(),
                    "whole project",
                )?;
            }
        }
        Ok(candidate)
    }

    fn scope(&self) -> String {
        match self {
            Self::Board { before, after } => {
                let mut changed = Vec::new();
                macro_rules! describe_section {
                    ($($field:ident).+, $label:literal) => {
                        if before.$($field).+ != after.$($field).+ {
                            changed.push($label);
                        }
                    };
                }
                board_code_sections!(describe_section);
                changed.join(", ")
            }
            Self::Source { .. } => "project code".to_owned(),
            Self::Project { .. } => "whole project".to_owned(),
        }
    }
}

fn apply_section<T: Clone + PartialEq>(
    current: &mut T,
    before: &T,
    after: &T,
    label: &str,
) -> Result<(), String> {
    if before != after && current != after {
        if current != before {
            return Err(format!(
                "Proposal conflict: {label} changed since validation"
            ));
        }
        current.clone_from(after);
    }
    Ok(())
}

/// One proposed edit produced by the Copilot and gated by `dendri-validate`.
#[derive(Debug, Clone)]
pub(super) struct CopilotProposal {
    pub(super) id: u32,
    pub(super) title: String,
    pub(super) language: ProposalLanguage,
    target_board_id: Option<String>,
    pub(super) proposed_source: String,
    pub(super) validation: ProposalValidation,
    pub(super) applied: bool,
    document_id: u64,
}

impl CopilotProposal {
    /// Returns `true` ONLY if the proposal passed parsing AND `dendri-validate` with zero errors.
    #[must_use]
    pub(super) const fn can_apply(&self) -> bool {
        matches!(self.validation, ProposalValidation::Valid { .. })
    }

    #[must_use]
    pub(super) fn diagnostics(&self) -> &[ProposalDiagnostic] {
        match &self.validation {
            ProposalValidation::Valid { warnings, .. } => warnings.as_slice(),
            ProposalValidation::Rejected { diagnostics } => diagnostics.as_slice(),
        }
    }
}

/// Runs the mandatory `dendri-validate` pre-apply gate on any proposed code or ASL edit.
#[must_use]
pub(super) fn validate_proposal(
    base_project: &Project,
    target_board_id: Option<&str>,
    language: ProposalLanguage,
    proposed_source: &str,
    catalog: &dyn ProfileCatalog,
) -> ProposalValidation {
    let (candidate, patch) = match language {
        ProposalLanguage::Asl => match load_project_str(proposed_source, None) {
            Ok(proj) => (
                proj.clone(),
                ProposalPatch::Project {
                    before: Box::new(base_project.clone()),
                    after: Box::new(proj),
                },
            ),
            Err(err) => {
                let diag = err.as_diagnostic().map_or_else(
                    || ProposalDiagnostic {
                        code: ErrorCode::ErrTomlSyntax,
                        severity: Severity::Error,
                        message: err.to_string(),
                    },
                    ProposalDiagnostic::from_diag,
                );
                return ProposalValidation::Rejected {
                    diagnostics: vec![diag],
                };
            }
        },
        ProposalLanguage::Cpp
        | ProposalLanguage::St
        | ProposalLanguage::Micropython
        | ProposalLanguage::Rust => {
            let Some(doc) =
                dendri_sync::BoardDoc::from_project_target(base_project, target_board_id)
            else {
                return ProposalValidation::Rejected {
                    diagnostics: vec![ProposalDiagnostic {
                        code: ErrorCode::ErrUndeclaredSymbol,
                        severity: Severity::Error,
                        message: format!(
                            "target board `{}` not found in project",
                            target_board_id.unwrap_or_default()
                        ),
                    }],
                };
            };
            let board = doc.board;
            let ctx = BoardContext::for_profile(&board.id, board.profile.as_str());
            let parsed = match language {
                ProposalLanguage::Cpp => CppFrontend::new().parse(proposed_source, &ctx),
                ProposalLanguage::St => StFrontend::new().parse(proposed_source, &ctx),
                ProposalLanguage::Micropython => {
                    MicropythonFrontend::new().parse(proposed_source, &ctx)
                }
                ProposalLanguage::Rust => RustFrontend::new().parse(proposed_source, &ctx),
                ProposalLanguage::Asl => unreachable!(),
            };
            let bundle = match parsed {
                Ok(out) if !out.has_errors() => out.value,
                Ok(out) => {
                    return ProposalValidation::Rejected {
                        diagnostics: out
                            .diagnostics
                            .iter()
                            .map(ProposalDiagnostic::from_diag)
                            .collect(),
                    };
                }
                Err(errs) => {
                    let diagnostics = errs.iter().map(ProposalDiagnostic::from_diag).collect();
                    return ProposalValidation::Rejected { diagnostics };
                }
            };
            let mut next = base_project.clone();
            let mut after = board.clone();
            bundle.apply_to_board(&mut after);
            let patch = if let Some(slot) = next
                .boards
                .iter_mut()
                .find(|board| Some(board.id.as_str()) == target_board_id)
            {
                *slot = after.clone();
                ProposalPatch::Board {
                    before: Box::new(board),
                    after: Box::new(after),
                }
            } else {
                after.authoring_language = language.authoring();
                next.source = Some(Box::new(SourceProgram::from_document_board(&after)));
                ProposalPatch::Source {
                    before: base_project.source.clone(),
                    after: next.source.clone(),
                }
            };
            (next, patch)
        }
    };

    let bag = validate_project(&candidate, catalog, &ValidateOptions::default());
    if bag.has_errors() {
        let diagnostics = bag
            .all()
            .iter()
            .map(ProposalDiagnostic::from_diag)
            .collect();
        ProposalValidation::Rejected { diagnostics }
    } else {
        let warnings = bag
            .all()
            .iter()
            .map(ProposalDiagnostic::from_diag)
            .collect();
        ProposalValidation::Valid { patch, warnings }
    }
}

/// One entry in the Copilot chat transcript.
#[derive(Debug, Clone)]
struct ChatMessage {
    role: &'static str,
    body: String,
}

/// Builds a provider request from provenance-filtered context.
fn build_provider_request(
    pref: &CopilotPref,
    api_key: Option<&str>,
    context: &CopilotContext,
    user_prompt: &str,
    target_language: ProposalLanguage,
) -> Result<ProviderHttpRequest, &'static str> {
    let mut system_prompt = format!(
        "You are dendriForge AI Engineering Copilot. Target language: {}. Respond with clean, valid code inside one fenced code block.",
        target_language.label(),
    );
    if target_language == ProposalLanguage::Asl {
        system_prompt.push_str(&format!(
            " Set asl_version = \"{}\" in the [project] table and list the capabilities used.",
            dendri_ast::ASL_VERSION,
        ));
    }
    system_prompt.push_str("\n\nProject context:\n");
    system_prompt.push_str(&context.prompt_text);
    ProviderHttpRequest::new(pref, api_key, &system_prompt, user_prompt)
}

fn extract_fenced_code(response_text: &str) -> Option<String> {
    let start = response_text.find("```")?;
    let rest = response_text.get(start + 3..)?;
    let body_start = rest.find('\n').map_or(0, |idx| idx + 1);
    let after_lang = rest.get(body_start..)?;
    let end = after_lang.find("```")?;
    Some(after_lang.get(..end)?.trim().to_owned())
}

/// Stateful AI Engineering Copilot (BYOK) workstation app.
pub(super) struct CopilotApp {
    provenance: AssetProvenanceIndex,
    provenance_loaded: bool,
    ephemeral_api_key: String,
    target_language: ProposalLanguage,
    prompt_draft: String,
    draft_code: String,
    messages: Vec<ChatMessage>,
    proposals: Vec<CopilotProposal>,
    next_proposal_id: u32,
    last_context_excluded: usize,
    document_id: u64,
    pending_reply: Option<PendingReply>,
}

struct PendingReply {
    transport: ProviderTask,
    base: Project,
    target: Option<String>,
    language: ProposalLanguage,
    title: String,
}

impl CopilotApp {
    #[must_use]
    pub(super) fn new() -> Self {
        Self {
            provenance: AssetProvenanceIndex::default(),
            provenance_loaded: false,
            ephemeral_api_key: String::new(),
            target_language: ProposalLanguage::Cpp,
            prompt_draft: String::new(),
            draft_code: String::new(),
            messages: vec![ChatMessage {
                role: "Copilot",
                body: "Ready. Configure any BYOK provider (OpenAI, Anthropic, Gemini, Ollama) or run locally offline. All proposals pass through dendri-validate before Apply, and ml_restricted assets are strictly excluded from AI context.".to_owned(),
            }],
            proposals: Vec::new(),
            next_proposal_id: 1,
            last_context_excluded: 0,
            document_id: 0,
            pending_reply: None,
        }
    }

    pub(super) fn ensure_provenance_loaded(&mut self, assets_root: Option<&Path>) {
        if self.provenance_loaded {
            return;
        }
        if let Some(root) = assets_root {
            self.provenance = AssetProvenanceIndex::load_from_assets(root);
        }
        self.provenance_loaded = true;
    }

    #[must_use]
    pub(super) fn resolve_api_key(&self, pref: &CopilotPref) -> Option<String> {
        let trimmed = self.ephemeral_api_key.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
        let env_name = pref.api_key_env.trim();
        if env_name.is_empty() {
            return None;
        }
        std::env::var(env_name)
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    }

    /// Runs `dendri-validate` on the active project and posts an engineering diagnostic report.
    pub(super) fn run_project_diagnosis(
        &mut self,
        project: Option<&Project>,
        focused_board: Option<&str>,
    ) {
        let Some(project) = project else {
            self.messages.push(ChatMessage {
                role: "Copilot",
                body: "No project is currently loaded.".to_owned(),
            });
            return;
        };
        let ctx = CopilotContextBuilder::build(project, &self.provenance, focused_board);
        self.last_context_excluded = ctx.excluded_ml_restricted_count;
        let bag = validate_project(
            project,
            super::files::execution_catalog(),
            &ValidateOptions::default(),
        );
        let report = if bag.all().is_empty() {
            format!(
                "Validation passed cleanly (0 diagnostics). Context boards: {} | ML-restricted excluded: {}.",
                ctx.included_boards.len(),
                ctx.excluded_ml_restricted_count
            )
        } else {
            let mut lines = vec![format!(
                "Found {} diagnostic(s) (ML-restricted excluded: {}):",
                bag.all().len(),
                ctx.excluded_ml_restricted_count
            )];
            for diag in bag.all() {
                lines.push(format!(
                    "- {} [{}]: {}",
                    diag.severity.as_str(),
                    diag.code,
                    diag.message
                ));
            }
            lines.join("\n")
        };
        self.messages.push(ChatMessage {
            role: "Copilot",
            body: report,
        });
    }

    /// Submits a candidate edit directly through the mandatory `dendri-validate` gate.
    pub(super) fn submit_proposal(
        &mut self,
        project: &Project,
        target_board_id: Option<&str>,
        language: ProposalLanguage,
        title: String,
        proposed_source: String,
    ) -> usize {
        let validation = validate_proposal(
            project,
            target_board_id,
            language,
            &proposed_source,
            super::files::execution_catalog(),
        );
        let id = self.next_proposal_id;
        self.next_proposal_id = self.next_proposal_id.saturating_add(1);
        self.proposals.push(CopilotProposal {
            id,
            title,
            language,
            target_board_id: target_board_id.map(str::to_owned),
            proposed_source,
            validation,
            applied: false,
            document_id: self.document_id,
        });
        self.proposals.len().saturating_sub(1)
    }

    /// Attempts to apply proposal `index`. Hard-refuses any proposal that did not pass
    /// `dendri-validate` with zero errors.
    pub(super) fn apply_proposal(
        &mut self,
        index: usize,
        current: &Project,
    ) -> Result<Project, String> {
        let Some(proposal) = self.proposals.get_mut(index) else {
            return Err("proposal index out of range".to_owned());
        };
        if proposal.document_id != self.document_id {
            return Err("Proposal conflict: it belongs to a different project session".to_owned());
        }
        if proposal.applied {
            return Err("This proposal was already applied".to_owned());
        }
        let ProposalValidation::Valid { patch, .. } = &proposal.validation else {
            let first = proposal
                .diagnostics()
                .first()
                .map(ProposalDiagnostic::display_line)
                .unwrap_or_else(|| "validation failed".to_owned());
            return Err(format!("blocked by dendri-validate gate: {first}"));
        };
        let candidate = patch.apply(current)?;
        let diagnostics = validate_project(
            &candidate,
            super::files::execution_catalog(),
            &ValidateOptions::default(),
        );
        if let Some(first) = diagnostics
            .all()
            .iter()
            .find(|diag| diag.severity == Severity::Error)
        {
            return Err(format!(
                "Proposal no longer validates: {}",
                ProposalDiagnostic::from_diag(first).display_line()
            ));
        }
        proposal.applied = true;
        Ok(candidate)
    }

    fn bind_document(&mut self, document_id: u64) {
        if self.document_id != document_id {
            self.document_id = document_id;
            self.pending_reply = None;
        }
    }

    fn cancel_reply(&mut self) {
        if self.pending_reply.take().is_some() {
            self.messages.push(ChatMessage {
                role: "Copilot",
                body: "Request cancelled.".to_owned(),
            });
        }
    }

    fn poll_provider(&mut self) {
        let Some(result) = self
            .pending_reply
            .as_ref()
            .and_then(|pending| pending.transport.poll())
        else {
            return;
        };
        let Some(pending) = self.pending_reply.take() else {
            return;
        };
        let body = match result {
            Ok(mut reply) => {
                if let Some(code) = extract_fenced_code(&reply) {
                    let idx = self.submit_proposal(
                        &pending.base,
                        pending.target.as_deref(),
                        pending.language,
                        pending.title,
                        code,
                    );
                    if self
                        .proposals
                        .get(idx)
                        .is_some_and(CopilotProposal::can_apply)
                    {
                        reply.push_str("\n\n[Passed dendri-validate pre-apply gate.]");
                    } else {
                        reply.push_str("\n\n[Blocked by dendri-validate pre-apply gate.]");
                    }
                }
                reply
            }
            Err(error) => error,
        };
        self.messages.push(ChatMessage {
            role: "Copilot",
            body,
        });
    }

    /// Handles a user prompt in either LocalOffline synthesis mode or live BYOK provider mode.
    pub(super) fn submit_prompt(
        &mut self,
        pref: &CopilotPref,
        project: Option<&Project>,
        focused_board_id: Option<&str>,
        egui_ctx: &egui::Context,
    ) {
        if self.pending_reply.is_some() {
            return;
        }
        let prompt = self.prompt_draft.trim().to_owned();
        if prompt.is_empty() {
            return;
        }
        self.messages.push(ChatMessage {
            role: "Engineer",
            body: prompt.clone(),
        });
        self.prompt_draft.clear();

        let Some(project) = project else {
            self.messages.push(ChatMessage {
                role: "Copilot",
                body: "Open or create a project before requesting code proposals.".to_owned(),
            });
            return;
        };

        let ctx = CopilotContextBuilder::build(project, &self.provenance, focused_board_id);
        self.last_context_excluded = ctx.excluded_ml_restricted_count;

        let Some(doc) = dendri_sync::BoardDoc::from_project_target(project, focused_board_id)
        else {
            self.messages.push(ChatMessage {
                role: "Copilot",
                body: "The selected board is unavailable.".to_owned(),
            });
            return;
        };
        let target = focused_board_id.unwrap_or("Project code");

        if pref.provider == CopilotProvider::LocalOffline {
            let synthesized = if doc.is_source() {
                synthesize_standalone_proposal(project, self.target_language)
            } else {
                synthesize_local_proposal(&doc.board, self.target_language, &prompt)
            };
            let idx = self.submit_proposal(
                project,
                focused_board_id,
                self.target_language,
                format!(
                    "Local {} proposal for `{}`",
                    self.target_language.label(),
                    target
                ),
                synthesized,
            );
            let status = if self
                .proposals
                .get(idx)
                .is_some_and(CopilotProposal::can_apply)
            {
                "Proposal validated cleanly via dendri-validate. Click Apply to Project to install."
            } else {
                "Proposal was blocked by dendri-validate. Inspect diagnostics below."
            };
            self.messages.push(ChatMessage {
                role: "Copilot",
                body: format!(
                    "{status} (Context ML-restricted excluded: {})",
                    ctx.excluded_ml_restricted_count
                ),
            });
            return;
        }

        let api_key = self.resolve_api_key(pref);
        if pref.provider.requires_api_key() && api_key.is_none() {
            let env_hint = if pref.api_key_env.trim().is_empty() {
                pref.provider.default_api_key_env()
            } else {
                pref.api_key_env.trim()
            };
            self.messages.push(ChatMessage {
                role: "Copilot",
                body: format!(
                    "{} requires an API key. Set `{env_hint}` in your environment or enter a session key above (never saved to disk).",
                    pref.provider.label()
                ),
            });
            return;
        }

        let request = build_provider_request(
            pref,
            api_key.as_deref(),
            &ctx,
            &prompt,
            self.target_language,
        );
        match request.and_then(|request| ProviderTask::start(request, egui_ctx.clone())) {
            Ok(transport) => {
                self.pending_reply = Some(PendingReply {
                    transport,
                    base: project.clone(),
                    target: focused_board_id.map(str::to_owned),
                    language: self.target_language,
                    title: format!(
                        "{} {} proposal for `{target}`",
                        pref.provider.label(),
                        self.target_language.label()
                    ),
                });
            }
            Err(err) => {
                self.messages.push(ChatMessage {
                    role: "Copilot",
                    body: format!("BYOK transport error: {err}"),
                });
            }
        }
    }

    #[must_use]
    pub(super) fn status_parts(&self, pref: &CopilotPref) -> (&'static str, u32, u32) {
        let proposals = u32::try_from(self.proposals.len()).unwrap_or(u32::MAX);
        let excluded = u32::try_from(
            self.last_context_excluded
                .max(self.provenance.total_ml_restricted_in_catalog()),
        )
        .unwrap_or(u32::MAX);
        (pref.provider.label(), proposals, excluded)
    }
}

fn synthesize_local_proposal(board: &Board, language: ProposalLanguage, prompt: &str) -> String {
    let note = prompt.replace(['\r', '\n'], " ");
    let is_esp32 = board.profile.contains("esp32");
    let is_pico = board.profile.contains("pico");

    match language {
        ProposalLanguage::Cpp => {
            let (in_pin, out_pin) = if is_esp32 {
                (4, 2)
            } else if is_pico {
                (14, 25)
            } else {
                (2, 13)
            };
            format!(
                "// Copilot proposal: {note}\n#include <Arduino.h>\n\n#define CMD_IN {in_pin}\n#define STATUS_OUT {out_pin}\n\nvoid setup() {{\n  pinMode(CMD_IN, INPUT_PULLUP);\n  pinMode(STATUS_OUT, OUTPUT);\n}}\n\nvoid loop() {{\n  bool active = !digitalRead(CMD_IN);\n  digitalWrite(STATUS_OUT, active);\n}}\n"
            )
        }
        ProposalLanguage::St => {
            format!(
                "// Copilot proposal: {note}\nVAR_GLOBAL\n    CmdIn AT %IX0.0 : BOOL;\n    StatusOut AT %QX0.0 : BOOL;\nEND_VAR\n\nPROGRAM OB_MAIN\n    StatusOut := CmdIn;\nEND_PROGRAM\n"
            )
        }
        ProposalLanguage::Micropython => {
            let (in_pin, out_pin) = if is_pico {
                (15, 25)
            } else if is_esp32 {
                (4, 2)
            } else {
                (2, 13)
            };
            format!(
                "# Copilot proposal: {note}\nfrom machine import Pin\n\ncmd_in = Pin({in_pin}, Pin.IN, Pin.PULL_UP)\nstatus_out = Pin({out_pin}, Pin.OUT)\n\ndef loop():\n    status_out.value(not cmd_in.value())\n"
            )
        }
        ProposalLanguage::Rust => {
            let (in_pin, out_pin) = if is_pico {
                ("PinId::Gp15", "PinId::Gp25")
            } else if is_esp32 {
                ("PinId::Gpio4", "PinId::Gpio2")
            } else {
                ("PinId::D2", "PinId::D13")
            };
            format!(
                "// Copilot proposal: {note}\nuse dendri_hal::prelude::*;\n\npub struct Program {{\n    pub cmd_in: PinIn,\n    pub status_out: PinOut,\n}}\n\nimpl Program {{\n    pub fn new() -> Self {{\n        Self {{\n            cmd_in: PinIn::new({in_pin}, Pull::Up),\n            status_out: PinOut::new({out_pin}),\n        }}\n    }}\n\n    pub fn loop_tick(&mut self) {{\n        self.status_out.write(!self.cmd_in.read());\n    }}\n}}\n"
            )
        }
        ProposalLanguage::Asl => format!(
            "# Copilot proposal: {note}\n[project]\nasl_version = \"{version}\"\nrequires = [\"asl-core@1\"]\nname = \"Copilot ASL\"\n\n[[boards]]\nid = \"{}\"\nprofile = \"{}\"\nauthoring_language = \"cpp\"\nexecution = \"cooperative\"\n",
            board.id,
            board.profile,
            version = dendri_ast::ASL_VERSION
        ),
    }
}

fn synthesize_standalone_proposal(project: &Project, language: ProposalLanguage) -> String {
    let example = match language {
        ProposalLanguage::Cpp => "int increment(int value) { return value + 1; }\n",
        ProposalLanguage::St => {
            "FUNCTION increment : DINT\nVAR_INPUT\n    value : DINT;\nEND_VAR\n    increment := value + 1;\nEND_FUNCTION\n"
        }
        ProposalLanguage::Micropython => {
            "def increment(value: int) -> int:\n    return value + 1\n"
        }
        ProposalLanguage::Rust => "pub fn increment(value: i32) -> i32 { return value + 1; }\n",
        ProposalLanguage::Asl => {
            return dendri_project::to_toml_string(project).unwrap_or_default();
        }
    };
    example.to_owned()
}

impl DendriEditorApp {
    pub(super) fn sync_copilot(&mut self) {
        self.copilot.bind_document(self.session.document_id());
        self.copilot
            .ensure_provenance_loaded(super::files::asset_root().as_deref());
        self.copilot.poll_provider();
        let (provider, proposals, excluded) = self.copilot.status_parts(&self.prefs.copilot);
        self.session
            .set_copilot_status(provider, proposals, excluded);
    }

    pub(super) fn paint_copilot(&mut self, ui: &mut egui::Ui) {
        self.sync_copilot();
        let colors = theme::palette_of(ui.ctx());
        let outline = theme::outline_color(&colors);
        let full = ui.max_rect();
        let header_h = 34.0;
        let header_rect = Rect::from_min_size(full.min, Vec2::new(full.width(), header_h));
        let body_rect = Rect::from_min_max(egui::pos2(full.left(), header_rect.bottom()), full.max);

        // 1. Header bar: Provider selector + Target language + Provenance & Validate badges
        let mut prefs_changed = false;
        ui.painter()
            .rect_filled(header_rect, 0.0, theme::to_color32(colors.bg_main));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(header_rect.shrink2(Vec2::new(8.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(header_rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.x = 6.0;
                for provider in CopilotProvider::ALL {
                    let active = self.prefs.copilot.provider == provider;
                    if theme::tab_button(ui, provider.label(), active, &colors).clicked() {
                        self.prefs.copilot.provider = provider;
                        self.prefs.copilot.model = provider.default_model().to_owned();
                        self.prefs.copilot.endpoint_url = provider.default_endpoint().to_owned();
                        self.prefs.copilot.api_key_env = provider.default_api_key_env().to_owned();
                        prefs_changed = true;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::badge_chip(
                        ui,
                        "dendri-validate gate: ON",
                        colors.status_running,
                        colors.status_running,
                        &colors,
                    );
                    theme::badge_chip(
                        ui,
                        &format!(
                            "ML-restricted excluded: {}",
                            self.copilot.last_context_excluded
                        ),
                        colors.accent_cyan,
                        colors.accent_cyan,
                        &colors,
                    );
                });
            },
        );
        ui.painter().hline(
            header_rect.x_range(),
            header_rect.bottom() - 0.5,
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        // 2. Main vertical split: BYOK config & prompt (left) + Validated Proposals & Draft Gate (right)
        let split_x = body_rect.left() + (body_rect.width() * 0.5).max(200.0);
        let left_rect = Rect::from_min_max(body_rect.min, egui::pos2(split_x, body_rect.bottom()));
        let right_rect = Rect::from_min_max(egui::pos2(split_x, body_rect.top()), body_rect.max);

        // Left pane: BYOK Config + Transcript + Prompt Composer
        theme::clipped_pane(
            ui,
            left_rect,
            colors.bg_surface,
            egui::Margin::same(10),
            |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if self.prefs.copilot.provider != CopilotProvider::LocalOffline {
                    egui::Frame::NONE
                        .fill(theme::to_color32(colors.bg_panel))
                        .stroke(Stroke::new(1.0, theme::to_color32(outline)))
                        .corner_radius(CornerRadius::same(RADIUS_SM))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let lbl = ui.label("Model:");
                                if ui
                                    .text_edit_singleline(&mut self.prefs.copilot.model)
                                    .labelled_by(lbl.id)
                                    .changed()
                                {
                                    prefs_changed = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                let lbl = ui.label("Endpoint:");
                                if ui
                                    .text_edit_singleline(&mut self.prefs.copilot.endpoint_url)
                                    .labelled_by(lbl.id)
                                    .changed()
                                {
                                    prefs_changed = true;
                                }
                            });
                            if self.prefs.copilot.provider.requires_api_key() {
                                ui.horizontal(|ui| {
                                    let env_lbl = ui.label("Key Env:");
                                    if ui
                                        .text_edit_singleline(&mut self.prefs.copilot.api_key_env)
                                        .labelled_by(env_lbl.id)
                                        .changed()
                                    {
                                        prefs_changed = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let key_lbl = ui.label("Session Key (RAM only):");
                                    ui.add(
                                        egui::TextEdit::singleline(
                                            &mut self.copilot.ephemeral_api_key,
                                        )
                                        .password(true),
                                    )
                                    .labelled_by(key_lbl.id);
                                });
                            }
                        });
                }

                ui.horizontal(|ui| {
                    if copilot_btn(ui, "Diagnose project", &colors).clicked() {
                        let project = self.session.project().cloned();
                        let board = self.session.authoring_board_id().map(str::to_owned);
                        self.copilot
                            .run_project_diagnosis(project.as_ref(), board.as_deref());
                    }
                    for lang in ProposalLanguage::ALL {
                        let selected = self.copilot.target_language == lang;
                        if theme::tab_button(ui, lang.label(), selected, &colors).clicked() {
                            self.copilot.target_language = lang;
                        }
                    }
                });

                let chat_h = (ui.available_height() - 88.0).max(80.0);
                egui::ScrollArea::vertical()
                    .id_salt("copilot_chat_scroll")
                    .max_height(chat_h)
                    .show(ui, |ui| {
                        for msg in &self.copilot.messages {
                            let role_color = if msg.role == "Engineer" {
                                colors.accent_sky
                            } else {
                                colors.accent_cyan
                            };
                            ui.label(
                                egui::RichText::new(msg.role)
                                    .size(11.0)
                                    .strong()
                                    .color(theme::to_color32(role_color)),
                            );
                            ui.label(
                                egui::RichText::new(&msg.body)
                                    .size(11.5)
                                    .color(theme::to_color32(colors.text_main)),
                            );
                            ui.add_space(4.0);
                        }
                    });

                let prompt_lbl = ui.label(
                    egui::RichText::new("Prompt")
                        .size(11.0)
                        .strong()
                        .color(theme::to_color32(colors.text_muted)),
                );
                ui.horizontal(|ui| {
                    let edit = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.copilot.prompt_draft)
                                .desired_width((ui.available_width() - 92.0).max(80.0)),
                        )
                        .labelled_by(prompt_lbl.id);
                    let send = if self.copilot.pending_reply.is_some() {
                        if copilot_btn(ui, "Cancel request", &colors).clicked() {
                            self.copilot.cancel_reply();
                        }
                        false
                    } else {
                        copilot_btn(ui, "Propose", &colors).clicked()
                    };
                    if send || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        let project = self.session.project().cloned();
                        let board = self.session.authoring_board_id().map(str::to_owned);
                        self.copilot.submit_prompt(
                            &self.prefs.copilot,
                            project.as_ref(),
                            board.as_deref(),
                            ui.ctx(),
                        );
                    }
                });
            },
        );

        ui.painter().vline(
            split_x - 0.5,
            body_rect.y_range(),
            Stroke::new(1.0, theme::to_color32(outline)),
        );

        // Right pane: Draft Pre-Apply Validator + Proposal Queue (with hard-gated Apply)
        let mut apply_index: Option<usize> = None;
        theme::clipped_pane(
            ui,
            right_rect,
            colors.bg_main,
            egui::Margin::same(10),
            |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let draft_lbl = ui.label(
                    egui::RichText::new("Validate Draft Proposal (Pre-Apply Gate)")
                        .size(12.0)
                        .strong()
                        .color(theme::to_color32(colors.text_heading)),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut self.copilot.draft_code)
                        .desired_rows(4)
                        .desired_width(ui.available_width().max(160.0))
                        .font(egui::TextStyle::Monospace),
                )
                .labelled_by(draft_lbl.id);
                if copilot_btn(ui, "Validate draft", &colors).clicked()
                    && let Some(project) = self.session.project().cloned()
                {
                    let board_id = self.session.authoring_board_id();
                    let target = board_id.unwrap_or("Project code");
                    let src = self.copilot.draft_code.clone();
                    let lang = self.copilot.target_language;
                    let _ = self.copilot.submit_proposal(
                        &project,
                        board_id,
                        lang,
                        format!("Draft {} for `{target}`", lang.label()),
                        src,
                    );
                }

                ui.separator();
                ui.label(
                    egui::RichText::new("Validated Proposals")
                        .size(12.0)
                        .strong()
                        .color(theme::to_color32(colors.text_heading)),
                );

                egui::ScrollArea::vertical()
                    .id_salt("copilot_proposals_scroll")
                    .max_height(ui.available_height().max(60.0))
                    .show(ui, |ui| {
                        if self.copilot.proposals.is_empty() {
                            ui.label(
                                egui::RichText::new(
                                    "No proposals yet. Click Propose or Validate draft.",
                                )
                                .size(11.5)
                                .color(theme::to_color32(colors.text_muted)),
                            );
                            return;
                        }
                        for (idx, proposal) in self.copilot.proposals.iter().enumerate().rev() {
                            let valid = proposal.can_apply();
                            let badge_color = if valid {
                                colors.status_running
                            } else {
                                colors.status_fault
                            };
                            let badge_text = if proposal.applied {
                                "APPLIED"
                            } else if valid {
                                "VALIDATED (dendri-validate OK)"
                            } else {
                                "BLOCKED (dendri-validate FAILED)"
                            };
                            egui::Frame::NONE
                                .fill(theme::to_color32(colors.bg_panel))
                                .stroke(Stroke::new(1.0, theme::to_color32(badge_color)))
                                .corner_radius(CornerRadius::same(RADIUS_SM))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width().max(150.0));
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "#{} {}",
                                                proposal.id, proposal.title
                                            ))
                                            .size(11.5)
                                            .strong()
                                            .color(theme::to_color32(colors.text_heading)),
                                        );
                                        theme::badge_chip(
                                            ui,
                                            badge_text,
                                            badge_color,
                                            badge_color,
                                            &colors,
                                        );
                                    });
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Target: {} · Language: {}",
                                            proposal
                                                .target_board_id
                                                .as_deref()
                                                .unwrap_or("Project code"),
                                            proposal.language.label()
                                        ))
                                        .size(10.5)
                                        .color(theme::to_color32(colors.text_muted)),
                                    );
                                    if let ProposalValidation::Valid { patch, .. } =
                                        &proposal.validation
                                    {
                                        let scope = patch.scope();
                                        if !scope.is_empty() {
                                            ui.label(format!("Changes: {scope}"));
                                        }
                                    }
                                    let preview: String = proposal
                                        .proposed_source
                                        .lines()
                                        .take(4)
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    ui.label(
                                        egui::RichText::new(preview)
                                            .size(10.5)
                                            .family(egui::FontFamily::Monospace)
                                            .color(theme::to_color32(colors.text_main)),
                                    );
                                    for diag in proposal.diagnostics() {
                                        ui.label(
                                            egui::RichText::new(diag.display_line())
                                                .size(11.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(theme::to_color32(colors.status_fault)),
                                        );
                                    }
                                    ui.add_space(4.0);
                                    let apply_btn = ui.add_enabled(
                                        valid && !proposal.applied,
                                        egui::Button::new(
                                            egui::RichText::new("Apply to Project")
                                                .size(11.5)
                                                .color(theme::to_color32(if valid {
                                                    colors.text_heading
                                                } else {
                                                    colors.text_muted
                                                })),
                                        )
                                        .fill(theme::to_color32(colors.bg_low))
                                        .min_size(Vec2::new(120.0, MIN_TARGET_PX))
                                        .corner_radius(CornerRadius::same(RADIUS_SM)),
                                    );
                                    apply_btn.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            valid && !proposal.applied,
                                            format!("Apply proposal {}", proposal.id),
                                        )
                                    });
                                    if apply_btn.clicked() {
                                        apply_index = Some(idx);
                                    }
                                });
                            ui.add_space(6.0);
                        }
                    });
            },
        );

        if let Some(idx) = apply_index
            && let Some(current) = self.session.project()
        {
            match self.copilot.apply_proposal(idx, current) {
                Ok(project) => {
                    self.session.install_project(project);
                    self.push_toast("Applied validated Copilot proposal");
                }
                Err(err) => {
                    self.notice = Some(err);
                }
            }
        }
        if prefs_changed {
            self.persist();
        }
        let _ = ui.allocate_rect(full, Sense::hover());
        self.sync_copilot();
    }
}

fn copilot_btn(ui: &mut egui::Ui, label: &str, colors: &ThemePalette) -> egui::Response {
    let btn = ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(11.5)
                .color(theme::to_color32(colors.text_main)),
        )
        .fill(theme::to_color32(colors.bg_low))
        .min_size(Vec2::new(64.0, MIN_TARGET_PX))
        .corner_radius(CornerRadius::same(RADIUS_SM)),
    );
    btn.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    btn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Action;
    use crate::prefs::Preferences;

    const UNO_PROJECT: &str = r#"
[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Copilot Gate Fixture"

[[boards]]
id = "uno"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"
"#;

    #[test]
    fn validate_gate_blocks_invalid_proposals_and_allows_valid_proposals() {
        let project = load_project_str(UNO_PROJECT, None).expect("parse project");
        let mut copilot = CopilotApp::new();

        // 1. Invalid C++ proposal: analogWrite on non-PWM pin D2 -> ERR_UNSUPPORTED_PIN_CAPABILITY
        let bad_cpp = r#"#include <Arduino.h>
void setup() { pinMode(2, OUTPUT); }
void loop() { analogWrite(2, 128); }
"#;
        let bad_idx = copilot.submit_proposal(
            &project,
            Some("uno"),
            ProposalLanguage::Cpp,
            "Bad PWM pin".to_owned(),
            bad_cpp.to_owned(),
        );
        let bad_prop = &copilot.proposals[bad_idx];
        assert!(
            !bad_prop.can_apply(),
            "invalid proposal MUST be blocked from Apply"
        );
        assert!(
            bad_prop
                .diagnostics()
                .iter()
                .any(|d| d.code == ErrorCode::ErrPinCapabilityMismatch),
            "expected ErrPinCapabilityMismatch, got {:?}",
            bad_prop.diagnostics()
        );
        assert!(
            copilot.apply_proposal(bad_idx, &project).is_err(),
            "apply_proposal MUST refuse blocked proposal"
        );

        // 2. Valid C++ proposal: analogWrite on real PWM pin D9 -> passes dendri-validate!
        let good_cpp = r#"#include <Arduino.h>
void setup() { pinMode(9, OUTPUT); }
void loop() { analogWrite(9, 128); }
"#;
        let good_idx = copilot.submit_proposal(
            &project,
            Some("uno"),
            ProposalLanguage::Cpp,
            "Valid PWM pin".to_owned(),
            good_cpp.to_owned(),
        );
        assert!(
            copilot.proposals[good_idx].can_apply(),
            "valid proposal failed gate: {:?}",
            copilot.proposals[good_idx].diagnostics()
        );
        let applied = copilot
            .apply_proposal(good_idx, &project)
            .expect("valid proposal must apply");
        assert!(
            applied.boards[0]
                .program
                .hardware
                .iter()
                .any(|h| h.pin == "D9")
        );
    }

    #[test]
    fn applying_a_proposal_preserves_independent_edits_and_validates_the_current_project() {
        let mut base = load_project_str(UNO_PROJECT, None).unwrap();
        let mut peer = base.boards.first().unwrap().clone();
        peer.id = "peer".to_owned();
        base.boards.push(peer);
        let source = "int value = 0; void loop() { value = value + 1; }";
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        let index = app.copilot.submit_proposal(
            &base,
            Some("uno"),
            ProposalLanguage::Cpp,
            "Counter".to_owned(),
            source.to_owned(),
        );
        assert!(app.copilot.proposals[index].can_apply());

        let mut edited = base.clone();
        edited.boards[0].layout.x = 48.0;
        edited.boards[1].layout.y = 96.0;
        edited.meta.description = "edited while validating".to_owned();
        let mut invalid = edited.clone();
        invalid.meta.requires.push("future-capability@1".to_owned());
        assert!(
            app.copilot
                .apply_proposal(index, &invalid)
                .unwrap_err()
                .contains("no longer validates")
        );

        let mut conflicting = edited.clone();
        let additions = CppFrontend::new()
            .parse("bool other = true;", &BoardContext::arduino_uno_r3("uno"))
            .unwrap();
        conflicting.boards[0].program.data = additions.value.program.data;
        assert!(
            app.copilot
                .apply_proposal(index, &conflicting)
                .unwrap_err()
                .contains("globals changed")
        );
        assert!(!app.copilot.proposals[index].applied);

        app.session.install_project(edited.clone());
        let patched = app
            .copilot
            .apply_proposal(index, app.session.project().unwrap())
            .unwrap();
        assert_eq!(patched.boards[1], edited.boards[1]);
        assert_eq!(patched.boards[0].layout, edited.boards[0].layout);
        assert_eq!(patched.meta, edited.meta);
        assert!(
            patched.boards[0]
                .program
                .data
                .iter()
                .any(|decl| decl.name == "value")
        );
        app.session.install_project(patched);
        assert!(app.session.undo());
        assert_eq!(app.session.project(), Some(&edited));
    }

    #[test]
    fn project_code_proposals_respect_document_identity() {
        let mut app = DendriEditorApp::with_preferences(Preferences::default(), None, false);
        app.session.new_project();
        let base = app.session.project().unwrap().clone();
        app.copilot.bind_document(app.session.document_id());
        let index = app.copilot.submit_proposal(
            &base,
            None,
            ProposalLanguage::Micropython,
            "Standalone function".to_owned(),
            "def increment(n: int) -> int:\n    return n + 1\n".to_owned(),
        );
        let valid = app.copilot.apply_proposal(index, &base).unwrap();
        assert!(valid.boards.is_empty() && valid.source.is_some());
        let another = app.copilot.submit_proposal(
            &base,
            None,
            ProposalLanguage::Cpp,
            "Standalone function".to_owned(),
            "int increment(int n) { return n + 1; }".to_owned(),
        );
        app.session.new_project();
        app.copilot.bind_document(app.session.document_id());
        assert!(
            app.copilot
                .apply_proposal(another, app.session.project().unwrap())
                .unwrap_err()
                .contains("different project session")
        );
    }

    #[test]
    fn ml_restricted_assets_are_strictly_excluded_from_copilot_context_and_provider_payloads() {
        const MIXED_PROJECT: &str = r#"
[project]
asl_version = "0.0.1"
requires = ["asl-core@1"]
name = "Mixed Provenance Cell"

[[boards]]
id = "uno_open"
profile = "arduino-uno-r3"
authoring_language = "cpp"
execution = "cooperative"

[[boards]]
id = "secret_vendor_plc"
profile = "vendor-proprietary-plc-9000"
authoring_language = "st"
execution = "plc_scan"
scan_period_us = 10000

[[components]]
id = "open_led"
profile = "led"

[[components]]
id = "restricted_drive"
profile = "vendor-servo-restricted"

[[wires]]
id = "w_secret"
from = "secret_vendor_plc.Qa.0"
to = "restricted_drive.IN"
signal = "digital"
"#;
        let project = load_project_str(MIXED_PROJECT, None).expect("parse mixed project");
        let mut index = AssetProvenanceIndex::default();
        index.register(AssetProvenanceRecord {
            id: "arduino-uno-r3".to_owned(),
            kind: "boards".to_owned(),
            ml_restricted: false,
            summary: "Open Arduino Uno R3".to_owned(),
        });
        index.register(AssetProvenanceRecord {
            id: "vendor-proprietary-plc-9000".to_owned(),
            kind: "boards".to_owned(),
            ml_restricted: true,
            summary: "CONFIDENTIAL_VENDOR_BOARD_SECRET_42".to_owned(),
        });
        index.register(AssetProvenanceRecord {
            id: "led".to_owned(),
            kind: "components".to_owned(),
            ml_restricted: false,
            summary: "Standard LED".to_owned(),
        });
        index.register(AssetProvenanceRecord {
            id: "vendor-servo-restricted".to_owned(),
            kind: "components".to_owned(),
            ml_restricted: true,
            summary: "CONFIDENTIAL_VENDOR_DRIVE_SECRET_99".to_owned(),
        });

        let ctx = CopilotContextBuilder::build(&project, &index, Some("uno_open"));
        assert_eq!(ctx.excluded_ml_restricted_count, 2);
        assert_eq!(ctx.included_boards, vec!["uno_open".to_owned()]);
        assert_eq!(ctx.included_components, vec!["open_led".to_owned()]);

        // Assert ZERO leakage in prompt_text AND in outbound BYOK provider JSON payloads!
        let forbidden = [
            "vendor-proprietary-plc-9000",
            "secret_vendor_plc",
            "CONFIDENTIAL_VENDOR_BOARD_SECRET_42",
            "vendor-servo-restricted",
            "restricted_drive",
            "CONFIDENTIAL_VENDOR_DRIVE_SECRET_99",
            "w_secret",
        ];
        for needle in forbidden {
            assert!(
                !ctx.prompt_text.contains(needle),
                "ml_restricted token `{needle}` leaked into CopilotContext:\n{}",
                ctx.prompt_text
            );
        }
        assert!(ctx.prompt_text.contains("arduino-uno-r3"));
        assert!(ctx.prompt_text.contains("open_led"));

        for provider in [
            CopilotProvider::OpenAi,
            CopilotProvider::Anthropic,
            CopilotProvider::Gemini,
            CopilotProvider::Ollama,
        ] {
            let pref = CopilotPref {
                provider,
                model: provider.default_model().to_owned(),
                endpoint_url: provider.default_endpoint().to_owned(),
                api_key_env: provider.default_api_key_env().to_owned(),
            };
            let req = build_provider_request(
                &pref,
                Some("test-key"),
                &ctx,
                "Generate blink logic",
                ProposalLanguage::Cpp,
            )
            .expect("provider request");
            for needle in forbidden {
                assert!(
                    !req.body_json.contains(needle),
                    "ml_restricted token `{needle}` leaked into {:?} JSON payload",
                    provider
                );
            }
        }
    }

    #[test]
    fn copilot_window_enforces_validate_gate_in_live_shell() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|_cc| {
                let mut app =
                    DendriEditorApp::with_preferences(Preferences::default(), None, false);
                let project = load_project_str(UNO_PROJECT, None).expect("project");
                app.session.install_project(project);
                app.perform(Action::OpenCopilot);
                app.copilot.prompt_draft = "Toggle LED from button".to_owned();
                app
            });
        let _ = harness.run_ok();
        for label in [
            "Local (Offline)",
            "OpenAI",
            "Anthropic",
            "Gemini",
            "Ollama (Local)",
            "Diagnose project",
            "Propose",
            "Validate draft",
        ] {
            assert!(harness.query_by_label(label).is_some(), "missing {label}");
        }
        harness.get_by_label("Propose").click();
        let _ = harness.run_ok();
        assert_eq!(harness.state().copilot.proposals.len(), 1);
        assert!(harness.state().copilot.proposals[0].can_apply());
        harness.get_by_label("Apply proposal 1").click();
        let _ = harness.run_ok();
        assert!(harness.state().copilot.proposals[0].applied);
    }
}
