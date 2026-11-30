//! Multi-file modular MicroPython project importer & emitter (`[[boards.program.modules]]`).
//!
//! Maps a package directory tree (e.g. `main.py`, `config.py`, `board.py`,
//! `control/level_controller.py`, `actuators/servo_valve.py`, `drivers/hcsr04.py`)
//! cleanly onto a single ASL v2 [`BoardProgramBundle`] with embedded `ModuleDecl`s
//! and `[boards.presentation.origin_files]` round-trip metadata.

use crate::emitter;
use crate::lexer::{TokenKind, lex_micropython};
use crate::parser::{ExternalMpyTypes, parse_micropython_with_context};
use dendri_ast::{
    BoardPresentation, BoardProgram, Comment, CommentAnchor, ModuleDecl, NodeId, PouBody, Stmt,
    StmtKind, TypeDecl,
};
use dendri_frontend_core::{BoardContext, BoardProgramBundle, FrontendOutput, FrontendResult};
use dendri_span::{Diagnostic, ErrorCode, Span};
use std::collections::{BTreeMap, BTreeSet};

/// Parses a multi-file modular MicroPython project (`(relative_path, source)` pairs) into
/// a single [`BoardProgramBundle`] with embedded `[[boards.program.modules]]` and
/// `[boards.presentation.origin_files]`.
///
/// Entry-point discovery order:
/// 1. `main.py`
/// 2. `boot.py`
/// 3. First top-level `.py` file (no directory separator)
/// 4. First `.py` file alphabetically
///
/// Empty `__init__.py` package marker files are skipped automatically; non-empty
/// `__init__.py` files become package modules.
pub fn parse_multi_file_project(
    files: &[(&str, &str)],
    ctx: &BoardContext,
) -> FrontendResult<BoardProgramBundle> {
    let mut normalized: BTreeMap<String, &str> = BTreeMap::new();
    for &(raw_path, content) in files {
        let rel = normalize_rel_path(raw_path);
        if rel.is_empty() || !has_py_extension(&rel) {
            continue;
        }
        if is_init_py(&rel) && content.trim().is_empty() {
            continue;
        }
        normalized.insert(rel, content);
    }

    if normalized.is_empty() {
        return Err(vec![
            Diagnostic::new(
                ErrorCode::ErrTomlSyntax,
                "no `.py` source files found in MicroPython project",
            )
            .with_board_id(&ctx.board_id),
        ]);
    }

    let entry_path = select_entry_file(&normalized).ok_or_else(|| {
        vec![
            Diagnostic::new(
                ErrorCode::ErrTomlSyntax,
                "unable to select MicroPython entry file",
            )
            .with_board_id(&ctx.board_id),
        ]
    })?;

    // Map every non-entry `.py` file to its Python dotted module name.
    let mut non_entry_modules: Vec<(String, String, &str)> = Vec::new();
    for (rel, &src) in &normalized {
        if rel == &entry_path {
            continue;
        }
        let mod_name = module_name_from_rel_path(rel);
        if !mod_name.is_empty() {
            non_entry_modules.push((rel.clone(), mod_name, src));
        }
    }

    // Build global import map (exact dotted name -> module name + unique leaf basename -> module name).
    let mut base_local_modules: BTreeMap<String, String> = BTreeMap::new();
    let mut leaf_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut leaf_to_mod: BTreeMap<String, String> = BTreeMap::new();
    for (_, mod_name, _) in &non_entry_modules {
        base_local_modules.insert(mod_name.clone(), mod_name.clone());
        let leaf = mod_name.rsplit('.').next().unwrap_or(mod_name).to_owned();
        let count = leaf_counts.entry(leaf.clone()).or_insert(0);
        *count = count.saturating_add(1);
        leaf_to_mod.insert(leaf, mod_name.clone());
    }
    for (leaf, count) in &leaf_counts {
        if *count == 1
            && !base_local_modules.contains_key(leaf)
            && let Some(full) = leaf_to_mod.get(leaf)
        {
            base_local_modules.insert(leaf.clone(), full.clone());
        }
    }

    // Pre-scan all files for `Protocol` interfaces and dataclasses/enums so cross-module
    // references resolve cleanly.
    let mut external_types = ExternalMpyTypes::default();
    for &src in normalized.values() {
        collect_protocol_names(src, &mut external_types.ifaces);
    }

    // 1. Parse each non-entry `.py` module FIRST so its declared FBs, interfaces, structs,
    //    and enums are known when parsing sibling modules and `main.py`!
    let mut parsed_non_entry: Vec<(String, String, FrontendOutput<BoardProgramBundle>)> =
        Vec::with_capacity(non_entry_modules.len());
    for (rel_path, mod_name, mod_src) in &non_entry_modules {
        let mod_local_mods =
            local_modules_for_dir(rel_path, &base_local_modules, &non_entry_modules);
        let mod_out =
            parse_micropython_with_context(mod_src, ctx, &mod_local_mods, &external_types)?;
        for td in &mod_out.value.program.types {
            match td {
                TypeDecl::Interface { name, .. } => {
                    external_types.ifaces.insert(name.clone());
                }
                TypeDecl::Struct { name, .. } => {
                    external_types.structs.insert(name.clone());
                }
                TypeDecl::Enum { name, .. } => {
                    external_types.enums.insert(name.clone());
                }
                TypeDecl::Implements { .. } | TypeDecl::Foreign { .. } => {}
            }
        }
        for pou in &mod_out.value.program.pous {
            if matches!(pou.kind, dendri_ast::PouKind::Fb) {
                external_types.fbs.insert(pou.name.clone());
            }
        }
        parsed_non_entry.push((rel_path.clone(), mod_name.clone(), mod_out));
    }

    // 2. Parse the entry file (`main.py`) with full awareness of sibling module FBs/interfaces/types.
    let entry_src = normalized.get(&entry_path).copied().unwrap_or("");
    let entry_mods = local_modules_for_dir(&entry_path, &base_local_modules, &non_entry_modules);
    let mut main_out =
        parse_micropython_with_context(entry_src, ctx, &entry_mods, &external_types)?;

    record_bundle_origin_files(&mut main_out.value, &entry_path);

    // 3. Attach each parsed non-entry `.py` module into `[[boards.program.modules]]`.
    let mut existing_hw_pins: BTreeSet<String> = main_out
        .value
        .program
        .hardware
        .iter()
        .map(|h| h.pin.clone())
        .collect();

    for (idx, (rel_path, mod_name, mut mod_out)) in parsed_non_entry.into_iter().enumerate() {
        main_out.diagnostics.extend(mod_out.diagnostics);

        let mod_num = idx.saturating_add(1);
        let prefix = format!("m{mod_num}_");
        prefix_bundle_ids(&mut mod_out.value, &prefix);

        let mod_id = NodeId::new(format!("mpy_mod_{mod_num:04}"));
        main_out
            .value
            .presentation
            .origin_files
            .insert(mod_id.clone(), rel_path.clone());
        for pou in &mod_out.value.program.pous {
            main_out
                .value
                .presentation
                .origin_files
                .insert(pou.id.clone(), rel_path.clone());
        }
        for d in &mod_out.value.program.data {
            main_out
                .value
                .presentation
                .origin_files
                .insert(d.id.clone(), rel_path.clone());
        }
        for td in &mod_out.value.program.types {
            main_out
                .value
                .presentation
                .origin_files
                .insert(type_decl_id(td).clone(), rel_path.clone());
        }

        // Lift any top-level hardware bindings declared inside a helper module (e.g. `pins.py`)
        // into board-wide hardware table while guarding against duplicate pins.
        for hw in std::mem::take(&mut mod_out.value.program.hardware) {
            if existing_hw_pins.insert(hw.pin.clone()) {
                main_out
                    .value
                    .presentation
                    .origin_files
                    .insert(hw.id.clone(), rel_path.clone());
                main_out.value.program.hardware.push(hw);
            }
        }

        // Re-map comments anchored to `Board` inside this module onto `mod_id` so they stay
        // attached to their originating module file instead of mixing into `main.py` headers!
        for comment in &mut mod_out.value.comments {
            if matches!(comment.anchor, CommentAnchor::Board { .. }) {
                comment.anchor = CommentAnchor::Node { id: mod_id.clone() };
            }
        }

        let exports = collect_module_exports(&mod_out.value.program);
        let imports: Vec<String> = mod_out
            .value
            .program
            .imports
            .into_iter()
            .filter(|imp| imp != &format!("project.{mod_name}"))
            .collect();

        main_out.value.program.modules.push(ModuleDecl {
            id: mod_id,
            name: mod_name,
            imports,
            exports,
            types: mod_out.value.program.types,
            data: mod_out.value.program.data,
            pous: mod_out.value.program.pous,
            span: Span::default(),
        });
        main_out.value.comments.extend(mod_out.value.comments);
        main_out.value.assumptions.extend(mod_out.value.assumptions);
    }

    Ok(FrontendOutput::with_diagnostics(
        main_out.value,
        main_out.diagnostics,
    ))
}

/// Emits a modular [`BoardProgramBundle`] back into a map of relative `.py` file paths
/// (`main.py` + every embedded module at its recorded `origin_files` path + empty package
/// `__init__.py` markers for any subdirectories).
pub fn emit_multi_file_project(
    bundle: &BoardProgramBundle,
    ctx: &BoardContext,
) -> FrontendResult<BTreeMap<String, String>> {
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    // Collect all NodeIds belonging to embedded modules so the root entry file only emits
    // root-owned comments.
    let mut all_module_nodes: BTreeSet<NodeId> = BTreeSet::new();
    for m in &bundle.program.modules {
        collect_module_node_ids(m, &mut all_module_nodes);
    }

    let root_comments: Vec<Comment> = bundle
        .comments
        .iter()
        .filter(|c| match &c.anchor {
            CommentAnchor::Node { id } => !all_module_nodes.contains(id),
            CommentAnchor::Project
            | CommentAnchor::Board { .. }
            | CommentAnchor::Component { .. }
            | CommentAnchor::Wire { .. } => true,
        })
        .cloned()
        .collect();

    let module_stubs: Vec<ModuleDecl> = bundle
        .program
        .modules
        .iter()
        .map(|m| ModuleDecl {
            id: m.id.clone(),
            name: m.name.clone(),
            imports: Vec::new(),
            exports: m.exports.clone(),
            types: Vec::new(),
            data: Vec::new(),
            pous: Vec::new(),
            span: m.span,
        })
        .collect();
    let root_bundle = BoardProgramBundle {
        program: BoardProgram {
            imports: bundle.program.imports.clone(),
            hardware: bundle.program.hardware.clone(),
            types: bundle.program.types.clone(),
            data: bundle.program.data.clone(),
            modules: module_stubs,
            pous: bundle.program.pous.clone(),
        },
        comments: root_comments,
        assumptions: bundle.assumptions.clone(),
        presentation: bundle.presentation.clone(),
    };
    let (root_src, root_diags) = emitter::emit_micropython(&root_bundle, ctx)?;
    diagnostics.extend(root_diags);
    let root_path = infer_root_entry_path(bundle);
    files.insert(root_path, root_src);

    let mut package_dirs: BTreeSet<String> = BTreeSet::new();
    for m in &bundle.program.modules {
        let mut mod_nodes: BTreeSet<NodeId> = BTreeSet::new();
        collect_module_node_ids(m, &mut mod_nodes);
        let mod_comments: Vec<Comment> = bundle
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
                if matches!(&c.anchor, CommentAnchor::Node { id } if *id == m.id) {
                    c.anchor = CommentAnchor::Board {
                        id: ctx.board_id.clone(),
                    };
                }
                c
            })
            .collect();

        let mod_bundle = BoardProgramBundle {
            program: BoardProgram {
                imports: m.imports.clone(),
                hardware: Vec::new(),
                types: m.types.clone(),
                data: m.data.clone(),
                modules: Vec::new(),
                pous: m.pous.clone(),
            },
            comments: mod_comments,
            assumptions: Vec::new(),
            presentation: BoardPresentation {
                eol_style: bundle.presentation.eol_style,
                ..BoardPresentation::default()
            },
        };
        let (mod_src, mod_diags) = emitter::emit_micropython(&mod_bundle, ctx)?;
        diagnostics.extend(mod_diags);

        let rel_path = rel_path_for_module(m, &bundle.presentation.origin_files);
        let mut prefix = String::new();
        let segments: Vec<&str> = rel_path.split('/').collect();
        for dir_seg in segments.iter().take(segments.len().saturating_sub(1)) {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(dir_seg);
            package_dirs.insert(prefix.clone());
        }
        files.insert(rel_path, mod_src);
    }

    for dir in package_dirs {
        let init_path = format!("{dir}/__init__.py");
        files.entry(init_path).or_default();
    }

    Ok(FrontendOutput::with_diagnostics(files, diagnostics))
}

/// Computes the relative `.py` file path for an embedded module, honoring
/// `[boards.presentation.origin_files]` when present.
#[must_use]
pub fn rel_path_for_module(module: &ModuleDecl, origin_files: &BTreeMap<NodeId, String>) -> String {
    if let Some(path) = origin_files.get(&module.id)
        && !path.is_empty()
        && has_py_extension(path)
    {
        return normalize_rel_path(path);
    }
    format!("{}.py", module.name.replace('.', "/"))
}

/// Converts a normalized relative `.py` file path into its Python dotted module name
/// (e.g. `"control/level_controller.py"` -> `"control.level_controller"`).
#[must_use]
pub fn module_name_from_rel_path(rel_path: &str) -> String {
    let norm = normalize_rel_path(rel_path);
    let without_ext = norm
        .strip_suffix(".py")
        .or_else(|| norm.strip_suffix(".PY"))
        .unwrap_or(&norm);
    let trimmed = without_ext.strip_suffix("/__init__").unwrap_or(without_ext);
    trimmed
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(".")
}

fn normalize_rel_path(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    let mut s = replaced.as_str();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    while let Some(rest) = s.strip_prefix('/') {
        s = rest;
    }
    s.to_owned()
}

fn has_py_extension(path: &str) -> bool {
    path.rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("py"))
}

fn is_init_py(rel: &str) -> bool {
    rel.eq_ignore_ascii_case("__init__.py")
        || rel
            .rsplit('/')
            .next()
            .is_some_and(|leaf| leaf.eq_ignore_ascii_case("__init__.py"))
}

fn select_entry_file(files: &BTreeMap<String, &str>) -> Option<String> {
    if let Some(found) = files.keys().find(|p| p.eq_ignore_ascii_case("main.py")) {
        return Some(found.clone());
    }
    if let Some(found) = files.keys().find(|p| p.eq_ignore_ascii_case("boot.py")) {
        return Some(found.clone());
    }
    if let Some(found) = files.keys().find(|p| !p.contains('/')) {
        return Some(found.clone());
    }
    files.keys().next().cloned()
}

fn local_modules_for_dir(
    current_rel: &str,
    base: &BTreeMap<String, String>,
    non_entry: &[(String, String, &str)],
) -> BTreeMap<String, String> {
    let mut map = base.clone();
    if let Some((dir, _)) = current_rel.rsplit_once('/') {
        let dir_prefix = format!("{dir}/");
        for (rel, mod_name, _) in non_entry {
            if let Some(rest) = rel.strip_prefix(&dir_prefix)
                && !rest.contains('/')
            {
                let sibling_stem = module_name_from_rel_path(rest);
                if !sibling_stem.is_empty() {
                    map.insert(sibling_stem, mod_name.clone());
                }
            }
        }
    }
    map
}

fn collect_protocol_names(src: &str, out: &mut BTreeSet<String>) {
    let Ok(lexed) = lex_micropython(src) else {
        return;
    };
    let tokens = &lexed.tokens;
    let mut idx = 0usize;
    while idx < tokens.len() {
        if matches!(tokens.get(idx).map(|t| &t.kind), Some(TokenKind::KwClass))
            && let Some(TokenKind::Ident(name)) = tokens.get(idx.saturating_add(1)).map(|t| &t.kind)
            && matches!(
                tokens.get(idx.saturating_add(2)).map(|t| &t.kind),
                Some(TokenKind::LParen)
            )
        {
            let mut k = idx.saturating_add(3);
            while let Some(tok) = tokens.get(k) {
                if matches!(tok.kind, TokenKind::RParen | TokenKind::Eof) {
                    break;
                }
                if let TokenKind::Ident(b) = &tok.kind
                    && b == "Protocol"
                {
                    out.insert(name.clone());
                    break;
                }
                k = k.saturating_add(1);
            }
        }
        idx = idx.saturating_add(1);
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
            TypeDecl::Implements { .. } | TypeDecl::Foreign { name: None, .. } => {}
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

fn infer_root_entry_path(bundle: &BoardProgramBundle) -> String {
    for pou in &bundle.program.pous {
        if let Some(p) = bundle.presentation.origin_files.get(&pou.id)
            && !p.is_empty()
            && has_py_extension(p)
        {
            return normalize_rel_path(p);
        }
    }
    for td in &bundle.program.types {
        if let Some(p) = bundle.presentation.origin_files.get(type_decl_id(td))
            && !p.is_empty()
            && has_py_extension(p)
        {
            return normalize_rel_path(p);
        }
    }
    "main.py".to_owned()
}

fn record_bundle_origin_files(bundle: &mut BoardProgramBundle, rel_path: &str) {
    for hw in &bundle.program.hardware {
        bundle
            .presentation
            .origin_files
            .insert(hw.id.clone(), rel_path.to_owned());
    }
    for td in &bundle.program.types {
        bundle
            .presentation
            .origin_files
            .insert(type_decl_id(td).clone(), rel_path.to_owned());
    }
    for d in &bundle.program.data {
        bundle
            .presentation
            .origin_files
            .insert(d.id.clone(), rel_path.to_owned());
    }
    for p in &bundle.program.pous {
        bundle
            .presentation
            .origin_files
            .insert(p.id.clone(), rel_path.to_owned());
    }
}

fn type_decl_id(td: &TypeDecl) -> &NodeId {
    match td {
        TypeDecl::Struct { id, .. }
        | TypeDecl::Enum { id, .. }
        | TypeDecl::Interface { id, .. }
        | TypeDecl::Implements { id, .. }
        | TypeDecl::Foreign { id, .. } => id,
    }
}

fn prefix_node_id(id: &mut NodeId, prefix: &str) {
    *id = NodeId::new(format!("{prefix}{}", id.as_str()));
}

fn prefix_stmts(stmts: &mut [Stmt], prefix: &str) {
    for stmt in stmts {
        prefix_node_id(&mut stmt.id, prefix);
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

fn prefix_bundle_ids(bundle: &mut BoardProgramBundle, prefix: &str) {
    for hw in &mut bundle.program.hardware {
        prefix_node_id(&mut hw.id, prefix);
    }
    for td in &mut bundle.program.types {
        match td {
            TypeDecl::Struct { id, .. }
            | TypeDecl::Enum { id, .. }
            | TypeDecl::Interface { id, .. }
            | TypeDecl::Implements { id, .. }
            | TypeDecl::Foreign { id, .. } => prefix_node_id(id, prefix),
        }
    }
    for d in &mut bundle.program.data {
        prefix_node_id(&mut d.id, prefix);
    }
    for p in &mut bundle.program.pous {
        prefix_node_id(&mut p.id, prefix);
        for l in &mut p.locals {
            prefix_node_id(&mut l.id, prefix);
        }
        if let PouBody::Statements(stmts) = &mut p.body {
            prefix_stmts(stmts, prefix);
        }
    }
    for c in &mut bundle.comments {
        c.id = format!("{prefix}{}", c.id);
        if let CommentAnchor::Node { id } = &mut c.anchor {
            prefix_node_id(id, prefix);
        }
    }
    for a in &mut bundle.assumptions {
        prefix_node_id(&mut a.node, prefix);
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
        out.insert(p.id.clone());
        for l in &p.locals {
            out.insert(l.id.clone());
        }
        if let PouBody::Statements(stmts) = &p.body {
            collect_stmt_ids(stmts, out);
        }
    }
}

fn collect_stmt_ids(stmts: &[Stmt], out: &mut BTreeSet<NodeId>) {
    for s in stmts {
        out.insert(s.id.clone());
        match &s.kind {
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_stmt_ids(then_body, out);
                for arm in elif_arms {
                    collect_stmt_ids(&arm.body, out);
                }
                collect_stmt_ids(else_body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_stmt_ids(&c.body, out);
                }
                if let Some(d) = default {
                    collect_stmt_ids(d, out);
                }
            }
            StmtKind::For { body, .. } | StmtKind::While { body, .. } => {
                collect_stmt_ids(body, out);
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
