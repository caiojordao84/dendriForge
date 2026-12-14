//! Phase 4.2 automated cross-bank audit across C++, MicroPython, and Structured Text
//! (plus LD/SFC mirrors and lexical/negative/boundary probes).
//!
//! Outputs a UTF-8 TSV report capturing the exact first divergence stage, diagnostic code,
//! 1-based line:col, byte span, foreign count, TOML persistence status, self round-trip, and
//! 4-target cross-translation matrix (`cpp`, `micropython`, `st`, `rust`) per source file.

#![forbid(unsafe_code)]

use dendri_ast::{
    AuthoringLanguage, Board, BoardLayout, BoardProgram, ExecutionKind, PouKind, Project,
    ProjectMeta, TypeDecl,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, LanguageFrontend, LanguageId, PackChecksums, PackManifest,
    assert_c1_multiset_invariant, assert_c5_comment_fields, collect_foreign_sites,
    contains_analog_full_scale_literal, contains_banned_magic_comment, verify_frontend_roundtrip,
};
use dendri_lang_cpp::CppFrontend;
use dendri_lang_ladder::LadderFrontend;
use dendri_lang_micropython::MicropythonFrontend;
use dendri_lang_rust::RustFrontend;
use dendri_lang_sfc::SfcFrontend;
use dendri_lang_st::StFrontend;
use dendri_span::{Diagnostic, ErrorCode, Severity, Span};
use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write as _};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Clone, Copy)]
enum SourceLang {
    Cpp,
    Micropython,
    St,
    Ladder,
    Sfc,
}

impl SourceLang {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Cpp => "cpp",
            Self::Micropython => "micropython",
            Self::St => "st",
            Self::Ladder => "ladder",
            Self::Sfc => "sfc",
        }
    }

    const fn to_authoring(self) -> AuthoringLanguage {
        match self {
            Self::Cpp => AuthoringLanguage::Cpp,
            Self::Micropython => AuthoringLanguage::Micropython,
            Self::St => AuthoringLanguage::St,
            Self::Ladder => AuthoringLanguage::Ladder,
            Self::Sfc => AuthoringLanguage::Sfc,
        }
    }

    fn frontend(self) -> Box<dyn LanguageFrontend> {
        match self {
            Self::Cpp => Box::new(CppFrontend::new()),
            Self::Micropython => Box::new(MicropythonFrontend::new()),
            Self::St => Box::new(StFrontend::new()),
            Self::Ladder => Box::new(LadderFrontend::new()),
            Self::Sfc => Box::new(SfcFrontend::new()),
        }
    }
}

struct AuditTarget {
    bank: &'static str,
    kind: &'static str,
    case_id: String,
    variant: String,
    rel_path: String,
    abs_path: PathBuf,
    lang: SourceLang,
    profile_id: &'static str,
    execution: ExecutionKind,
    scan_period_us: Option<u64>,
}

struct CrossStatus {
    to_cpp: String,
    to_mpy: String,
    to_st: String,
    to_rust: String,
}

impl CrossStatus {
    fn all(status: &str) -> Self {
        Self {
            to_cpp: status.to_owned(),
            to_mpy: status.to_owned(),
            to_st: status.to_owned(),
            to_rust: status.to_owned(),
        }
    }
}

fn repo_root() -> Result<PathBuf, String> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(root) = manifest_dir.parent().and_then(Path::parent) else {
        return Err("failed to resolve workspace root from CARGO_MANIFEST_DIR".to_owned());
    };
    Ok(root.to_path_buf())
}

fn load_packs(root: &Path) -> Vec<PackManifest> {
    let packs_dir = root.join("assets/packs");
    let Ok(checksums_raw) = fs::read_to_string(packs_dir.join("checksums.toml")) else {
        return Vec::new();
    };
    let Ok(checksums) = PackChecksums::parse_str(&checksums_raw) else {
        return Vec::new();
    };
    let mut packs = Vec::new();
    for lock in &checksums.packs {
        let pack_path = packs_dir.join(format!("{}.pack.toml", lock.id));
        if let Ok(manifest) = PackManifest::from_file_verified(&pack_path, lock) {
            packs.push(manifest);
        }
    }
    packs
}

fn collect_files_sorted(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("__pycache__") {
                continue;
            }
            collect_files_sorted(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

fn collect_subdirectories_sorted(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            dirs.push(p);
        }
    }
    dirs.sort();
    dirs
}

fn classify_cpp_variant(case_id: &str, rel_inside_case: &str) -> (&'static str, &'static str) {
    let lower = rel_inside_case.to_ascii_lowercase();
    let profile = if lower.contains("esp32") || case_id == "CPP-021" || case_id == "CPP-026" {
        "esp32-devkitc-v4"
    } else {
        "arduino-uno-r3"
    };
    let variant = if lower.contains("arduino") {
        "arduino"
    } else if lower.contains("esp32") {
        "esp32"
    } else if lower.ends_with(".ino") {
        "sketch"
    } else if lower.contains('/') {
        "module"
    } else {
        "mcu-agnostic"
    };
    (variant, profile)
}

fn classify_mpy_variant(rel_inside_case: &str) -> (&'static str, &'static str) {
    let lower = rel_inside_case.to_ascii_lowercase();
    let profile = if lower.contains("pico") {
        "raspberry-pi-pico"
    } else {
        "esp32-devkitc-v4"
    };
    let variant = if lower.contains("pico") {
        "pico"
    } else if lower.starts_with("mpy-") {
        "main"
    } else {
        "module"
    };
    (variant, profile)
}

fn rel_to_root(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn discover_targets(root: &Path) -> Vec<AuditTarget> {
    let mut targets = Vec::new();
    let scripts_dir = root.join("docs/scripts");

    // 1. C++ bank cases + lexical + negative
    let cpp_root = scripts_dir.join("cpp");
    for case_dir in collect_subdirectories_sorted(&cpp_root) {
        let Some(case_name) = case_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !case_name.starts_with("CPP-") {
            continue;
        }
        let mut files = Vec::new();
        collect_files_sorted(&case_dir, &mut files);
        for file in files {
            let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext != "cpp" && ext != "ino" {
                continue;
            }
            let rel_case = file
                .strip_prefix(&case_dir)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            let (variant, profile) = classify_cpp_variant(case_name, &rel_case);
            targets.push(AuditTarget {
                bank: "cpp",
                kind: "case",
                case_id: case_name.to_owned(),
                variant: variant.to_owned(),
                rel_path: rel_to_root(root, &file),
                abs_path: file,
                lang: SourceLang::Cpp,
                profile_id: profile,
                execution: ExecutionKind::Cooperative,
                scan_period_us: None,
            });
        }
    }
    for (subdir, kind) in [("lexical", "lexical"), ("negative", "negative")] {
        let mut files = Vec::new();
        collect_files_sorted(&cpp_root.join(subdir), &mut files);
        for file in files {
            if file.extension().and_then(|e| e.to_str()) != Some("cpp") {
                continue;
            }
            let stem = file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(kind)
                .to_owned();
            targets.push(AuditTarget {
                bank: "cpp",
                kind,
                case_id: stem,
                variant: subdir.to_owned(),
                rel_path: rel_to_root(root, &file),
                abs_path: file,
                lang: SourceLang::Cpp,
                profile_id: "arduino-uno-r3",
                execution: ExecutionKind::Cooperative,
                scan_period_us: None,
            });
        }
    }

    // 2. MicroPython bank cases + lexical + negative
    let mpy_root = scripts_dir.join("micropython");
    for case_dir in collect_subdirectories_sorted(&mpy_root) {
        let Some(case_name) = case_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !case_name.starts_with("MPY-") {
            continue;
        }
        let mut files = Vec::new();
        collect_files_sorted(&case_dir, &mut files);
        for file in files {
            if file.extension().and_then(|e| e.to_str()) != Some("py") {
                continue;
            }
            let rel_case = file
                .strip_prefix(&case_dir)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            let (variant, profile) = classify_mpy_variant(&rel_case);
            targets.push(AuditTarget {
                bank: "micropython",
                kind: "case",
                case_id: case_name.to_owned(),
                variant: variant.to_owned(),
                rel_path: rel_to_root(root, &file),
                abs_path: file,
                lang: SourceLang::Micropython,
                profile_id: profile,
                execution: ExecutionKind::Cooperative,
                scan_period_us: None,
            });
        }
    }
    for (subdir, kind) in [("lexical", "lexical"), ("negative", "negative")] {
        let mut files = Vec::new();
        collect_files_sorted(&mpy_root.join(subdir), &mut files);
        for file in files {
            if file.extension().and_then(|e| e.to_str()) != Some("py") {
                continue;
            }
            let stem = file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(kind)
                .to_owned();
            targets.push(AuditTarget {
                bank: "micropython",
                kind,
                case_id: stem,
                variant: subdir.to_owned(),
                rel_path: rel_to_root(root, &file),
                abs_path: file,
                lang: SourceLang::Micropython,
                profile_id: "esp32-devkitc-v4",
                execution: ExecutionKind::Cooperative,
                scan_period_us: None,
            });
        }
    }

    // 3. Structured Text bank cases (st, ld, sfc) + probes + exceptions
    let st_root = scripts_dir.join("st");
    for case_dir in collect_subdirectories_sorted(&st_root) {
        let Some(case_name) = case_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !case_name.starts_with("ST-") {
            continue;
        }
        let mut files = Vec::new();
        collect_files_sorted(&case_dir, &mut files);
        for file in files {
            let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
            let fname = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
            match ext {
                "st" => {
                    let is_probe = fname.starts_with("probe_");
                    targets.push(AuditTarget {
                        bank: "st",
                        kind: if is_probe { "probe" } else { "case" },
                        case_id: case_name.to_owned(),
                        variant: if is_probe {
                            "probe".to_owned()
                        } else {
                            "st".to_owned()
                        },
                        rel_path: rel_to_root(root, &file),
                        abs_path: file,
                        lang: SourceLang::St,
                        profile_id: "plc-1200-open-1214",
                        execution: ExecutionKind::PlcScan,
                        scan_period_us: Some(10_000),
                    });
                }
                "ladder" => {
                    targets.push(AuditTarget {
                        bank: "st",
                        kind: "case",
                        case_id: case_name.to_owned(),
                        variant: "ladder".to_owned(),
                        rel_path: rel_to_root(root, &file),
                        abs_path: file,
                        lang: SourceLang::Ladder,
                        profile_id: "plc-1200-open-1214",
                        execution: ExecutionKind::PlcScan,
                        scan_period_us: Some(10_000),
                    });
                }
                "sfc" => {
                    targets.push(AuditTarget {
                        bank: "st",
                        kind: "case",
                        case_id: case_name.to_owned(),
                        variant: "sfc".to_owned(),
                        rel_path: rel_to_root(root, &file),
                        abs_path: file,
                        lang: SourceLang::Sfc,
                        profile_id: "plc-1200-open-1214",
                        execution: ExecutionKind::PlcScan,
                        scan_period_us: Some(10_000),
                    });
                }
                _ => {}
            }
        }
    }
    let mut exc_files = Vec::new();
    collect_files_sorted(&st_root.join("exceptions"), &mut exc_files);
    for file in exc_files {
        if file.extension().and_then(|e| e.to_str()) != Some("st") {
            continue;
        }
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("exception")
            .to_owned();
        targets.push(AuditTarget {
            bank: "st",
            kind: "probe",
            case_id: stem,
            variant: "exception".to_owned(),
            rel_path: rel_to_root(root, &file),
            abs_path: file,
            lang: SourceLang::St,
            profile_id: "plc-1200-open-1214",
            execution: ExecutionKind::PlcScan,
            scan_period_us: Some(10_000),
        });
    }

    targets
}

fn sanitize_tsv(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\t' | '\n' | '\r' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out.trim().to_owned()
}

fn line_col_and_snippet(source: &str, span: Option<Span>) -> (usize, usize, String, String) {
    let Some(span) = span else {
        return (0, 0, String::new(), String::new());
    };
    let max_len = source.len();
    let mut start = usize::try_from(span.start).unwrap_or(max_len).min(max_len);
    while start > 0 && !source.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = usize::try_from(span.end).unwrap_or(max_len).min(max_len);
    if end < start {
        end = start;
    }
    while end < max_len && !source.is_char_boundary(end) {
        end += 1;
    }

    let prefix = source.get(..start).unwrap_or("");
    let line_num = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map_or(0, |idx| idx + 1);
    let col_num = source
        .get(line_start..start)
        .map_or(1, |slice| slice.chars().count() + 1);
    let rest = source.get(line_start..).unwrap_or("");
    let line_end = rest.find('\n').map_or(source.len(), |idx| line_start + idx);
    let snippet = source.get(line_start..line_end).map_or_else(String::new, sanitize_tsv);
    let snippet_short: String = snippet.chars().take(120).collect();

    (
        line_num,
        col_num,
        format!("{start}..{end}"),
        snippet_short,
    )
}

fn build_context(profile_id: &str, board_id: &str, packs: &[PackManifest]) -> BoardContext {
    let mut ctx = match profile_id {
        "plc-1200-open-1214" => BoardContext::plc_1200_open_1214(board_id),
        "esp32-devkitc-v4" => BoardContext::esp32_devkitc_v4(board_id),
        "raspberry-pi-pico" => BoardContext::raspberry_pi_pico(board_id),
        _ => BoardContext::arduino_uno_r3(board_id),
    };
    ctx.allow_foreign_export = false;
    ctx.loaded_packs = packs.to_vec();
    ctx
}

fn program_uses_oop(program: &BoardProgram) -> bool {
    program
        .types
        .iter()
        .chain(program.modules.iter().flat_map(|m| m.types.iter()))
        .any(|td| {
            matches!(
                td,
                TypeDecl::Interface { .. } | TypeDecl::Extends { .. } | TypeDecl::Implements { .. }
            )
        })
        || program
            .pous
            .iter()
            .chain(program.modules.iter().flat_map(|m| m.pous.iter()))
            .any(|p| matches!(p.kind, PouKind::Method { .. }))
}

fn wrap_board(
    board_id: &str,
    profile: &str,
    lang: AuthoringLanguage,
    execution: ExecutionKind,
    scan_period_us: Option<u64>,
    bundle: &BoardProgramBundle,
) -> Project {
    let mut requires = vec!["asl-core@1".to_owned()];
    if program_uses_oop(&bundle.program) {
        requires.push("asl-oop@1".to_owned());
    }
    Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires,
            name: format!("Phase42_{board_id}"),
            author: String::new(),
            description: String::new(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        comments: Vec::new(),
        boards: vec![Board {
            id: board_id.to_owned(),
            profile: profile.to_owned(),
            authoring_language: lang,
            execution,
            scan_period_us,
            layout: BoardLayout::default(),
            program: bundle.program.clone(),
            comments: bundle.comments.clone(),
            assumptions: bundle.assumptions.clone(),
            presentation: bundle.presentation.clone(),
            span: Span::default(),
        }],
        components: Vec::new(),
        wires: Vec::new(),
    }
}

fn first_error_diag(diags: &[Diagnostic]) -> Option<&Diagnostic> {
    diags
        .iter()
        .find(|d| d.severity == Severity::Error)
        .or_else(|| diags.first())
}

#[allow(clippy::too_many_arguments)]
fn check_cross_target(
    src_fe: &dyn LanguageFrontend,
    dst_lang: LanguageId,
    dst_fe: &dyn LanguageFrontend,
    reopened_bundle: &BoardProgramBundle,
    board_id: &str,
    profile: &str,
    execution: ExecutionKind,
    scan_period_us: Option<u64>,
    ctx: &BoardContext,
    catalog: &MemoryProfileCatalog,
) -> String {
    let emitted = match dst_fe.emit(reopened_bundle, ctx) {
        Ok(out) => out,
        Err(diags) => {
            if let Some(diag) = first_error_diag(&diags) {
                if diag.code == ErrorCode::ErrForeignExportBlocked {
                    return "FOREIGN_BLOCKED".to_owned();
                }
                return format!("FAIL_EMIT:{}: {}", diag.code, sanitize_tsv(&diag.message));
            }
            return "FAIL_EMIT:EMPTY_DIAGS".to_owned();
        }
    };

    if contains_banned_magic_comment(&emitted.value) {
        return "FAIL_EMIT:ADR020_MAGIC_COMMENT".to_owned();
    }
    if contains_analog_full_scale_literal(&emitted.value) {
        return "FAIL_EMIT:ADR025_SCALE_LEAK".to_owned();
    }

    let reparsed = match dst_fe.parse(&emitted.value, ctx) {
        Ok(out) => out,
        Err(diags) => {
            if let Some(diag) = first_error_diag(&diags) {
                return format!("FAIL_REPARSE:{}: {}", diag.code, sanitize_tsv(&diag.message));
            }
            return "FAIL_REPARSE:EMPTY_DIAGS".to_owned();
        }
    };

    let dst_authoring = dst_lang.to_authoring_language();
    let dst_proj = wrap_board(
        board_id,
        profile,
        dst_authoring,
        execution,
        scan_period_us,
        &reparsed.value,
    );
    let bag = validate_project(&dst_proj, catalog, &ValidateOptions::default());
    if bag.has_errors() {
        if let Some(diag) = first_error_diag(bag.all()) {
            return format!(
                "FAIL_REVALIDATE:{}: {}",
                diag.code,
                sanitize_tsv(&diag.message)
            );
        }
        return "FAIL_REVALIDATE:UNKNOWN".to_owned();
    }

    match src_fe.emit(&reparsed.value, ctx) {
        Ok(back) => {
            if contains_banned_magic_comment(&back.value) {
                return "FAIL_BACK_EMIT:ADR020_MAGIC_COMMENT".to_owned();
            }
            if contains_analog_full_scale_literal(&back.value) {
                return "FAIL_BACK_EMIT:ADR025_SCALE_LEAK".to_owned();
            }
            "PASS".to_owned()
        }
        Err(diags) => {
            if let Some(diag) = first_error_diag(&diags) {
                format!(
                    "FAIL_BACK_EMIT:{}: {}",
                    diag.code,
                    sanitize_tsv(&diag.message)
                )
            } else {
                "FAIL_BACK_EMIT:EMPTY_DIAGS".to_owned()
            }
        }
    }
}

struct AuditOutcome {
    stage: &'static str,
    status: &'static str,
    diag_code: String,
    line: usize,
    col: usize,
    byte_span: String,
    message: String,
    snippet: String,
    pou_count: usize,
    comment_count: usize,
    foreign_count: usize,
    foreign_bytes: usize,
    source_bytes: usize,
    contracts_count: usize,
    native_decls: usize,
    toml_status: &'static str,
    self_rt_status: &'static str,
    cross: CrossStatus,
}

impl AuditOutcome {
    const fn classification(&self) -> &'static str {
        if !matches!(self.status.as_bytes(), b"PASS") {
            return self.status;
        }
        if self.foreign_count == 0 && self.contracts_count == 0 {
            "PASS_NATIVE"
        } else if self.foreign_count == 0 {
            "PASS_CONTRACT"
        } else {
            "PASS_WITH_F0"
        }
    }

    fn foreign_bytes_pct(&self) -> f64 {
        if self.source_bytes == 0 || self.foreign_bytes == 0 {
            0.0
        } else {
            (self.foreign_bytes as f64 * 100.0) / (self.source_bytes as f64)
        }
    }
}

fn collect_foreign_stats(program: &BoardProgram) -> (usize, usize) {
    let sites = collect_foreign_sites(program);
    let total_bytes: usize = sites.iter().map(|s| s.text.len()).sum();
    (sites.len(), total_bytes)
}

fn count_native_decls(program: &BoardProgram) -> usize {
    let root_types = program
        .types
        .iter()
        .filter(|t| !matches!(t, TypeDecl::Foreign { .. }))
        .count();
    let mod_types: usize = program
        .modules
        .iter()
        .map(|m| {
            m.types
                .iter()
                .filter(|t| !matches!(t, TypeDecl::Foreign { .. }))
                .count()
        })
        .sum();
    let mod_data: usize = program.modules.iter().map(|m| m.data.len()).sum();
    root_types + mod_types + program.data.len() + mod_data
}

fn run_single_target(
    target: &AuditTarget,
    packs: &[PackManifest],
    catalog: &MemoryProfileCatalog,
) -> AuditOutcome {
    let source = match fs::read_to_string(&target.abs_path) {
        Ok(s) => s,
        Err(err) => {
            return AuditOutcome {
                stage: "io",
                status: "FAIL",
                diag_code: "ERR_IO".to_owned(),
                line: 0,
                col: 0,
                byte_span: String::new(),
                message: sanitize_tsv(&err.to_string()),
                snippet: String::new(),
                pou_count: 0,
                comment_count: 0,
                foreign_count: 0,
                foreign_bytes: 0,
                source_bytes: 0,
                contracts_count: 0,
                native_decls: 0,
                toml_status: "SKIP",
                self_rt_status: "SKIP",
                cross: CrossStatus::all("SKIP"),
            };
        }
    };

    let source_bytes = source.len();

    let board_id = target.case_id.to_ascii_lowercase().replace('-', "_");
    let ctx = build_context(target.profile_id, &board_id, packs);
    let src_fe = target.lang.frontend();

    // 1. Parse source into canonical ASL IR
    let parsed = match src_fe.parse(&source, &ctx) {
        Ok(out) => out,
        Err(diags) => {
            let (code, line, col, span_str, msg, snip) =
                if let Some(diag) = first_error_diag(&diags) {
                    let (l, c, sp, sn) = line_col_and_snippet(&source, diag.span);
                    (
                        diag.code.to_string(),
                        l,
                        c,
                        sp,
                        sanitize_tsv(&diag.message),
                        sn,
                    )
                } else {
                    (
                        "ERR_PARSE".to_owned(),
                        0,
                        0,
                        String::new(),
                        "parse failed without diagnostic".to_owned(),
                        String::new(),
                    )
                };
            return AuditOutcome {
                stage: "parse",
                status: "FAIL",
                diag_code: code,
                line,
                col,
                byte_span: span_str,
                message: msg,
                snippet: snip,
                pou_count: 0,
                comment_count: 0,
                foreign_count: 0,
                foreign_bytes: 0,
                source_bytes,
                contracts_count: 0,
                native_decls: 0,
                toml_status: "BLOCKED",
                self_rt_status: "BLOCKED",
                cross: CrossStatus::all("BLOCKED"),
            };
        }
    };

    let pou_count = parsed.value.program.pous.len()
        + parsed
            .value
            .program
            .modules
            .iter()
            .map(|m| m.pous.len())
            .sum::<usize>();
    let comment_count = parsed.value.comments.len();
    let (foreign_count, foreign_bytes) = collect_foreign_stats(&parsed.value.program);
    let contracts_count = 0usize;
    let native_decls = count_native_decls(&parsed.value.program);

    // 2. Validate initial ASL project
    let project = wrap_board(
        &board_id,
        target.profile_id,
        target.lang.to_authoring(),
        target.execution,
        target.scan_period_us,
        &parsed.value,
    );
    let bag = validate_project(&project, catalog, &ValidateOptions::default());
    if bag.has_errors() {
        let (code, line, col, span_str, msg, snip) =
            if let Some(diag) = first_error_diag(bag.all()) {
                let (l, c, sp, sn) = line_col_and_snippet(&source, diag.span);
                (
                    diag.code.to_string(),
                    l,
                    c,
                    sp,
                    sanitize_tsv(&diag.message),
                    sn,
                )
            } else {
                (
                    "ERR_VALIDATE".to_owned(),
                    0,
                    0,
                    String::new(),
                    "validation failed without diagnostic".to_owned(),
                    String::new(),
                )
            };
        return AuditOutcome {
            stage: "validate",
            status: "FAIL",
            diag_code: code,
            line,
            col,
            byte_span: span_str,
            message: msg,
            snippet: snip,
            pou_count,
            comment_count,
            foreign_count,
            foreign_bytes,
            source_bytes,
            contracts_count,
            native_decls,
            toml_status: "BLOCKED",
            self_rt_status: "BLOCKED",
            cross: CrossStatus::all("BLOCKED"),
        };
    }

    // 3. Persist to TOML (asl_version = "0.0.1"), reopen, and validate again
    let encoded = match dendri_project::to_toml_string(&project) {
        Ok(s) => s,
        Err(err) => {
            return AuditOutcome {
                stage: "toml_save",
                status: "FAIL",
                diag_code: "ERR_TOML_SAVE".to_owned(),
                line: 0,
                col: 0,
                byte_span: String::new(),
                message: sanitize_tsv(&err.to_string()),
                snippet: String::new(),
                pou_count,
                comment_count,
                foreign_count,
                foreign_bytes,
                source_bytes,
                contracts_count,
                native_decls,
                toml_status: "FAIL",
                self_rt_status: "BLOCKED",
                cross: CrossStatus::all("BLOCKED"),
            };
        }
    };
    let reopened = match dendri_project::load_project_str(&encoded, None) {
        Ok(p) => p,
        Err(err) => {
            let (code, msg) = if let Some(diag) = err.as_diagnostic() {
                (diag.code.to_string(), sanitize_tsv(&diag.message))
            } else {
                ("ERR_TOML_LOAD".to_owned(), sanitize_tsv(&err.to_string()))
            };
            return AuditOutcome {
                stage: "toml_reopen",
                status: "FAIL",
                diag_code: code,
                line: 0,
                col: 0,
                byte_span: String::new(),
                message: msg,
                snippet: String::new(),
                pou_count,
                comment_count,
                foreign_count,
                foreign_bytes,
                source_bytes,
                contracts_count,
                native_decls,
                toml_status: "FAIL",
                self_rt_status: "BLOCKED",
                cross: CrossStatus::all("BLOCKED"),
            };
        }
    };
    if dendri_project::to_toml_string(&reopened).ok().as_ref() != Some(&encoded) {
        return AuditOutcome {
            stage: "toml_idempotence",
            status: "FAIL",
            diag_code: "ERR_TOML_IDEMPOTENCE".to_owned(),
            line: 0,
            col: 0,
            byte_span: String::new(),
            message: "reopened TOML re-serialization differed from saved TOML".to_owned(),
            snippet: String::new(),
            pou_count,
            comment_count,
            foreign_count,
            foreign_bytes,
            source_bytes,
            contracts_count,
            native_decls,
            toml_status: "FAIL",
            self_rt_status: "BLOCKED",
            cross: CrossStatus::all("BLOCKED"),
        };
    }
    let reopened_bag = validate_project(&reopened, catalog, &ValidateOptions::default());
    if reopened_bag.has_errors() {
        let (code, msg) = if let Some(diag) = first_error_diag(reopened_bag.all()) {
            (diag.code.to_string(), sanitize_tsv(&diag.message))
        } else {
            ("ERR_REOPEN_VALIDATE".to_owned(), "reopen validation failed".to_owned())
        };
        return AuditOutcome {
            stage: "toml_validate",
            status: "FAIL",
            diag_code: code,
            line: 0,
            col: 0,
            byte_span: String::new(),
            message: msg,
            snippet: String::new(),
            pou_count,
            comment_count,
            foreign_count,
            foreign_bytes,
            source_bytes,
            contracts_count,
            native_decls,
            toml_status: "FAIL",
            self_rt_status: "BLOCKED",
            cross: CrossStatus::all("BLOCKED"),
        };
    }

    let Some(reopened_board) = reopened.boards.first() else {
        return AuditOutcome {
            stage: "toml_reopen",
            status: "FAIL",
            diag_code: "ERR_TOML_NO_BOARD".to_owned(),
            line: 0,
            col: 0,
            byte_span: String::new(),
            message: "reopened project contained zero boards".to_owned(),
            snippet: String::new(),
            pou_count,
            comment_count,
            foreign_count,
            foreign_bytes,
            source_bytes,
            contracts_count,
            native_decls,
            toml_status: "FAIL",
            self_rt_status: "BLOCKED",
            cross: CrossStatus::all("BLOCKED"),
        };
    };

    let reopened_bundle = BoardProgramBundle {
        program: reopened_board.program.clone(),
        comments: reopened_board.comments.clone(),
        assumptions: reopened_board.assumptions.clone(),
        presentation: reopened_board.presentation.clone(),
    };

    // 4. Self round-trip + ADR-027 comment invariants on reopened bundle
    let mut self_rt_status = "PASS";
    let mut rt_diag_code = String::new();
    let mut rt_msg = String::new();

    if let Err(codes) = assert_c5_comment_fields(&reopened_bundle.comments) {
        self_rt_status = "FAIL";
        rt_diag_code = "ERR_C5_COMMENTS".to_owned();
        rt_msg = format!("C5 comment validation failed: {codes:?}");
    } else if let Err(diags) = src_fe.emit(&reopened_bundle, &ctx) {
        self_rt_status = "FAIL";
        if let Some(d) = first_error_diag(&diags) {
            rt_diag_code = d.code.to_string();
            rt_msg = sanitize_tsv(&d.message);
        } else {
            rt_diag_code = "ERR_SELF_EMIT".to_owned();
            rt_msg = "self emit failed".to_owned();
        }
    } else if let Err(err) = verify_frontend_roundtrip(src_fe.as_ref(), &reopened_bundle, &ctx) {
        self_rt_status = "FAIL";
        rt_diag_code = "ERR_SELF_ROUNDTRIP".to_owned();
        rt_msg = sanitize_tsv(&err).chars().take(240).collect();
    } else if let Ok(emitted_self) = src_fe.emit(&reopened_bundle, &ctx) {
        if contains_banned_magic_comment(&emitted_self.value) {
            self_rt_status = "FAIL";
            rt_diag_code = "ERR_ADR020_MAGIC".to_owned();
            rt_msg = "emitted self code contained ADR-020 magic comment".to_owned();
        } else if contains_analog_full_scale_literal(&emitted_self.value) {
            self_rt_status = "FAIL";
            rt_diag_code = "ERR_ADR025_SCALE".to_owned();
            rt_msg = "emitted self code leaked M=10^9 scale literal".to_owned();
        } else if let Ok(reparsed_self) = src_fe.parse(&emitted_self.value, &ctx)
            && let Err(err) =
                assert_c1_multiset_invariant(&reopened_bundle.comments, &reparsed_self.value.comments)
        {
            self_rt_status = "FAIL";
            rt_diag_code = "ERR_C1_COMMENTS".to_owned();
            rt_msg = sanitize_tsv(&err).chars().take(240).collect();
        }
    }

    // 5. Cross-language matrix across all 4 textual targets
    let cpp_fe = CppFrontend::new();
    let mpy_fe = MicropythonFrontend::new();
    let st_fe = StFrontend::new();
    let rust_fe = RustFrontend::new();

    let to_cpp = check_cross_target(
        src_fe.as_ref(),
        LanguageId::Cpp,
        &cpp_fe,
        &reopened_bundle,
        &board_id,
        target.profile_id,
        target.execution,
        target.scan_period_us,
        &ctx,
        catalog,
    );
    let to_mpy = check_cross_target(
        src_fe.as_ref(),
        LanguageId::Micropython,
        &mpy_fe,
        &reopened_bundle,
        &board_id,
        target.profile_id,
        target.execution,
        target.scan_period_us,
        &ctx,
        catalog,
    );
    let to_st = check_cross_target(
        src_fe.as_ref(),
        LanguageId::St,
        &st_fe,
        &reopened_bundle,
        &board_id,
        target.profile_id,
        target.execution,
        target.scan_period_us,
        &ctx,
        catalog,
    );
    let to_rust = check_cross_target(
        src_fe.as_ref(),
        LanguageId::Rust,
        &rust_fe,
        &reopened_bundle,
        &board_id,
        target.profile_id,
        target.execution,
        target.scan_period_us,
        &ctx,
        catalog,
    );

    if self_rt_status != "PASS" {
        return AuditOutcome {
            stage: "self_roundtrip",
            status: "FAIL",
            diag_code: rt_diag_code,
            line: 0,
            col: 0,
            byte_span: String::new(),
            message: rt_msg,
            snippet: String::new(),
            pou_count,
            comment_count,
            foreign_count,
            foreign_bytes,
            source_bytes,
            contracts_count,
            native_decls,
            toml_status: "PASS",
            self_rt_status,
            cross: CrossStatus {
                to_cpp,
                to_mpy,
                to_st,
                to_rust,
            },
        };
    }

    AuditOutcome {
        stage: "complete",
        status: "PASS",
        diag_code: String::new(),
        line: 0,
        col: 0,
        byte_span: String::new(),
        message: String::new(),
        snippet: String::new(),
        pou_count,
        comment_count,
        foreign_count,
        foreign_bytes,
        source_bytes,
        contracts_count,
        native_decls,
        toml_status: "PASS",
        self_rt_status: "PASS",
        cross: CrossStatus {
            to_cpp,
            to_mpy,
            to_st,
            to_rust,
        },
    }
}

fn main() -> ExitCode {
    let root = match repo_root() {
        Ok(r) => r,
        Err(err) => {
            eprintln!("phase42_audit error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mut out_path: Option<PathBuf> = None;
    let mut only_rel: Option<String> = None;
    let mut skip_rels: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut trace = false;
    let mut append = false;
    let mut list_only = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--trace" => trace = true,
            "--append" => append = true,
            "--list" => list_only = true,
            "--only" => {
                only_rel = args.next();
            }
            "--skip" => {
                if let Some(s) = args.next() {
                    for part in s.split(',') {
                        if !part.is_empty() {
                            skip_rels.insert(part.to_owned());
                        }
                    }
                }
            }
            "--skip-file" => {
                if let Some(path_str) = args.next()
                    && let Ok(content) = fs::read_to_string(&path_str)
                {
                    for line in content.lines() {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            skip_rels.insert(trimmed.to_owned());
                        }
                    }
                }
            }
            _ => {
                out_path = Some(PathBuf::from(arg));
            }
        }
    }

    let targets = discover_targets(&root);
    if list_only {
        for t in &targets {
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                t.bank,
                t.kind,
                t.case_id,
                t.variant,
                t.rel_path,
                t.lang.as_str(),
                t.profile_id
            );
        }
        return ExitCode::SUCCESS;
    }

    let packs = load_packs(&root);
    let catalog = MemoryProfileCatalog::builtin_reference();

    let mut writer: Box<dyn std::io::Write> = if let Some(ref path) = out_path {
        let open_res = if append {
            fs::OpenOptions::new().create(true).append(true).open(path)
        } else {
            File::create(path)
        };
        match open_res {
            Ok(f) => Box::new(BufWriter::new(f)),
            Err(err) => {
                eprintln!("failed to open `{}`: {err}", path.display());
                return ExitCode::FAILURE;
            }
        }
    } else {
        Box::new(BufWriter::new(io::stdout()))
    };

    if only_rel.is_none() && !append {
        let _ = writeln!(
            writer,
            "bank\tkind\tcase_id\tvariant\trel_path\tlang\tprofile\tstage\tstatus\tdiag_code\tline\tcol\tbyte_span\tmessage\tsnippet\tpous\tcomments\tforeigns\ttoml\tself_rt\tto_cpp\tto_mpy\tto_st\tto_rust\tclassification\tforeign_bytes_pct\tcontracts_count\tnative_decls"
        );
        let _ = writer.flush();
    }

    for target in &targets {
        if let Some(ref wanted) = only_rel
            && &target.rel_path != wanted
        {
            continue;
        }
        if skip_rels.contains(&target.rel_path) {
            continue;
        }
        if trace {
            eprintln!("START {} {}", target.lang.as_str(), target.rel_path);
            let _ = io::stderr().flush();
        }
        let outcome = match catch_unwind(AssertUnwindSafe(|| {
            run_single_target(target, &packs, &catalog)
        })) {
            Ok(res) => res,
            Err(_) => AuditOutcome {
                stage: "panic",
                status: "PANIC",
                diag_code: "ERR_PANIC".to_owned(),
                line: 0,
                col: 0,
                byte_span: String::new(),
                message: "frontend panicked during audit".to_owned(),
                snippet: String::new(),
                pou_count: 0,
                comment_count: 0,
                foreign_count: 0,
                foreign_bytes: 0,
                source_bytes: 0,
                contracts_count: 0,
                native_decls: 0,
                toml_status: "PANIC",
                self_rt_status: "PANIC",
                cross: CrossStatus::all("PANIC"),
            },
        };

        let _ = writeln!(
            writer,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.1}\t{}\t{}",
            target.bank,
            target.kind,
            target.case_id,
            target.variant,
            target.rel_path,
            target.lang.as_str(),
            target.profile_id,
            outcome.stage,
            outcome.status,
            outcome.diag_code,
            outcome.line,
            outcome.col,
            outcome.byte_span,
            outcome.message,
            outcome.snippet,
            outcome.pou_count,
            outcome.comment_count,
            outcome.foreign_count,
            outcome.toml_status,
            outcome.self_rt_status,
            outcome.cross.to_cpp,
            outcome.cross.to_mpy,
            outcome.cross.to_st,
            outcome.cross.to_rust,
            outcome.classification(),
            outcome.foreign_bytes_pct(),
            outcome.contracts_count,
            outcome.native_decls,
        );
        let _ = writer.flush();
    }

    ExitCode::SUCCESS
}
