//! Multi-file modular Rust HAL project importer & emitter (`[[boards.program.modules]]`).

use crate::RustFrontend;
use dendri_ast::{
    BoardPresentation, BoardProgram, Comment, CommentAnchor, ModuleDecl, NodeId, PouBody, Stmt,
    StmtKind, TypeDecl,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, FrontendOutput, FrontendResult, LanguageFrontend,
};
use dendri_span::{Diagnostic, ErrorCode, Span};
use std::collections::{BTreeMap, BTreeSet};

/// Parses a multi-file Rust HAL directory (`(relative_path, source)` pairs) into a single
/// [`BoardProgramBundle`] with embedded `[[boards.program.modules]]` and `origin_files`.
///
/// Entry-point discovery order: `src/main.rs` > `main.rs` > `src/lib.rs` > `lib.rs` > first `.rs`.
pub fn parse_multi_file_project(
    files: &[(&str, &str)],
    ctx: &BoardContext,
) -> FrontendResult<BoardProgramBundle> {
    let mut normalized: BTreeMap<String, &str> = BTreeMap::new();
    for &(raw_path, content) in files {
        let rel = normalize_rel_path(raw_path);
        if rel.is_empty() || !has_rs_extension(&rel) {
            continue;
        }
        normalized.insert(rel, content);
    }

    if normalized.is_empty() {
        return Err(vec![
            Diagnostic::new(
                ErrorCode::ErrTomlSyntax,
                "no `.rs` source files found in Rust HAL project",
            )
            .with_board_id(&ctx.board_id),
        ]);
    }

    let entry_path = select_entry_file(&normalized).ok_or_else(|| {
        vec![
            Diagnostic::new(
                ErrorCode::ErrTomlSyntax,
                "unable to select Rust HAL entry file",
            )
            .with_board_id(&ctx.board_id),
        ]
    })?;

    // Pre-scan all `.rs` files for `trait` and FB `struct` names and collect known module paths
    // so `use crate::control::helper::step_val;` cleanly separates module path from lowercase fn items.
    let mut external_fbs = BTreeSet::new();
    let mut external_ifaces = BTreeSet::new();
    for &src in normalized.values() {
        crate::parser::prescan_external_symbols(src, &mut external_fbs, &mut external_ifaces);
    }

    let mut non_entry: Vec<(String, String, &str)> = Vec::new();
    let mut known_modules: BTreeSet<String> = BTreeSet::new();
    for (rel, &src) in &normalized {
        if rel == &entry_path {
            continue;
        }
        let mod_name = module_name_from_rel_path(rel);
        if !mod_name.is_empty() {
            known_modules.insert(mod_name.clone());
            non_entry.push((rel.clone(), mod_name, src));
        }
    }

    let entry_src = normalized.get(&entry_path).copied().unwrap_or("");
    let mut main_out = crate::parser::parse_rust_with_context(
        entry_src,
        ctx,
        &external_fbs,
        &external_ifaces,
        &known_modules,
        None,
    )?;
    for p in &main_out.value.program.pous {
        main_out
            .value
            .presentation
            .origin_files
            .insert(p.id.clone(), entry_path.clone());
    }

    for (idx, (rel_path, mod_name, mod_src)) in non_entry.iter().enumerate() {
        let mut mod_out = crate::parser::parse_rust_with_context(
            mod_src,
            ctx,
            &external_fbs,
            &external_ifaces,
            &known_modules,
            Some(mod_name.as_str()),
        )?;
        main_out.diagnostics.extend(mod_out.diagnostics);

        let mod_num = idx.saturating_add(1);
        let prefix = format!("rsm{mod_num}_");
        prefix_bundle_ids(&mut mod_out.value, &prefix);

        let mod_id = NodeId::new(format!("rs_mod_{mod_num:04}"));
        main_out
            .value
            .presentation
            .origin_files
            .insert(mod_id.clone(), rel_path.clone());
        for p in &mod_out.value.program.pous {
            main_out
                .value
                .presentation
                .origin_files
                .insert(p.id.clone(), rel_path.clone());
        }
        for c in &mut mod_out.value.comments {
            if matches!(c.anchor, CommentAnchor::Board { .. }) {
                c.anchor = CommentAnchor::Node { id: mod_id.clone() };
            }
        }

        let mut exports = Vec::new();
        for p in &mod_out.value.program.pous {
            if !matches!(p.kind, dendri_ast::PouKind::Method { .. }) && !exports.contains(&p.name) {
                exports.push(p.name.clone());
            }
        }
        for d in &mod_out.value.program.data {
            if !exports.contains(&d.name) {
                exports.push(d.name.clone());
            }
        }

        main_out.value.program.modules.push(ModuleDecl {
            id: mod_id,
            name: mod_name.clone(),
            imports: mod_out.value.program.imports,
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

/// Emits a modular [`BoardProgramBundle`] back into a map of relative `.rs` file paths.
pub fn emit_multi_file_project(
    bundle: &BoardProgramBundle,
    ctx: &BoardContext,
) -> FrontendResult<BTreeMap<String, String>> {
    let fe = RustFrontend::new();
    let mut files = BTreeMap::new();
    let mut diagnostics = Vec::new();

    let mut all_mod_nodes = BTreeSet::new();
    for m in &bundle.program.modules {
        collect_module_node_ids(m, &mut all_mod_nodes);
    }

    let root_comments: Vec<Comment> = bundle
        .comments
        .iter()
        .filter(|c| match &c.anchor {
            CommentAnchor::Node { id } => !all_mod_nodes.contains(id),
            CommentAnchor::Project
            | CommentAnchor::Board { .. }
            | CommentAnchor::Component { .. }
            | CommentAnchor::Wire { .. } => true,
        })
        .cloned()
        .collect();
    let root_bundle = BoardProgramBundle {
        program: BoardProgram {
            imports: bundle.program.imports.clone(),
            hardware: bundle.program.hardware.clone(),
            types: bundle.program.types.clone(),
            data: bundle.program.data.clone(),
            modules: Vec::new(),
            pous: bundle.program.pous.clone(),
        },
        comments: root_comments,
        assumptions: bundle.assumptions.clone(),
        presentation: bundle.presentation.clone(),
    };
    let root_out = fe.emit(&root_bundle, ctx)?;
    diagnostics.extend(root_out.diagnostics);
    files.insert("src/main.rs".to_owned(), root_out.value);

    for m in &bundle.program.modules {
        let mut mod_nodes = BTreeSet::new();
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
        let mod_out = fe.emit(&mod_bundle, ctx)?;
        diagnostics.extend(mod_out.diagnostics);
        let rel = bundle
            .presentation
            .origin_files
            .get(&m.id)
            .filter(|p| has_rs_extension(p))
            .cloned()
            .unwrap_or_else(|| format!("src/{}.rs", m.name.replace('.', "/")));
        files.insert(normalize_rel_path(&rel), mod_out.value);
    }

    Ok(FrontendOutput::with_diagnostics(files, diagnostics))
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

fn has_rs_extension(path: &str) -> bool {
    path.rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
}

fn select_entry_file(files: &BTreeMap<String, &str>) -> Option<String> {
    for preferred in ["src/main.rs", "main.rs", "src/lib.rs", "lib.rs"] {
        if let Some(found) = files.keys().find(|p| p.eq_ignore_ascii_case(preferred)) {
            return Some(found.clone());
        }
    }
    files.keys().next().cloned()
}

fn module_name_from_rel_path(rel_path: &str) -> String {
    let norm = normalize_rel_path(rel_path);
    let stripped = norm.strip_prefix("src/").unwrap_or(&norm);
    let without_ext = stripped
        .strip_suffix(".rs")
        .or_else(|| stripped.strip_suffix(".RS"))
        .unwrap_or(stripped);
    let trimmed = without_ext.strip_suffix("/mod").unwrap_or(without_ext);
    trimmed
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(".")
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

fn prefix_bundle_ids(bundle: &mut BoardProgramBundle, prefix: &str) {
    for hw in &mut bundle.program.hardware {
        prefix_id(&mut hw.id, prefix);
    }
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
    }
}
