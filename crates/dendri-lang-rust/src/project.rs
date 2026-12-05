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
    let ordered_non_entry = sort_rust_modules_by_uses(&non_entry, &known_modules);

    let mut parsed_modules: Vec<ModuleDecl> = Vec::with_capacity(ordered_non_entry.len());
    let mut mod_comments: Vec<Comment> = Vec::new();
    let mut mod_assumptions = Vec::new();
    let mut mod_origin_files: BTreeMap<NodeId, String> = BTreeMap::new();
    let mut mod_diags = Vec::new();

    for (idx, (rel_path, mod_name, mod_src)) in ordered_non_entry.iter().enumerate() {
        let mod_ctx = ctx.with_sibling_modules(&parsed_modules, None);
        let mut mod_out = crate::parser::parse_rust_with_context(
            mod_src,
            &mod_ctx,
            &external_fbs,
            &external_ifaces,
            &known_modules,
            Some(mod_name.as_str()),
        )?;
        mod_diags.extend(mod_out.diagnostics);

        let mod_num = idx.saturating_add(1);
        let prefix = format!("rsm{mod_num}_");
        prefix_bundle_ids(&mut mod_out.value, &prefix);

        let mod_id = NodeId::new(format!("rs_mod_{mod_num:04}"));
        mod_origin_files.insert(mod_id.clone(), rel_path.clone());
        for p in &mod_out.value.program.pous {
            mod_origin_files.insert(p.id.clone(), rel_path.clone());
        }
        for c in &mut mod_out.value.comments {
            if matches!(c.anchor, CommentAnchor::Board { .. }) {
                c.anchor = CommentAnchor::Node { id: mod_id.clone() };
            }
        }

        let mut exports = Vec::new();
        for td in &mod_out.value.program.types {
            match td {
                TypeDecl::Struct { name, .. }
                | TypeDecl::Enum { name, .. }
                | TypeDecl::Interface { name, .. } => {
                    if !exports.contains(name) {
                        exports.push(name.clone());
                    }
                }
                TypeDecl::Extends { .. }
                | TypeDecl::Implements { .. }
                | TypeDecl::Foreign { .. } => {}
            }
        }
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

        parsed_modules.push(ModuleDecl {
            id: mod_id,
            name: mod_name.clone(),
            imports: mod_out.value.program.imports,
            exports,
            types: mod_out.value.program.types,
            data: mod_out.value.program.data,
            pous: mod_out.value.program.pous,
            span: Span::default(),
        });
        mod_comments.extend(mod_out.value.comments);
        mod_assumptions.extend(mod_out.value.assumptions);
    }

    let entry_src = normalized.get(&entry_path).copied().unwrap_or("");
    let entry_ctx = ctx.with_sibling_modules(&parsed_modules, None);
    let mut main_out = crate::parser::parse_rust_with_context(
        entry_src,
        &entry_ctx,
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
    main_out
        .value
        .presentation
        .origin_files
        .extend(mod_origin_files);
    main_out.value.program.modules.extend(parsed_modules);
    main_out.value.comments.extend(mod_comments);
    main_out.value.assumptions.extend(mod_assumptions);
    main_out.diagnostics.extend(mod_diags);

    Ok(FrontendOutput::with_diagnostics(
        main_out.value,
        main_out.diagnostics,
    ))
}

fn sort_rust_modules_by_uses<'a>(
    modules: &[(String, String, &'a str)],
    known_modules: &BTreeSet<String>,
) -> Vec<(String, String, &'a str)> {
    let mut by_name: BTreeMap<String, (String, &'a str)> = BTreeMap::new();
    let mut deps_by_mod: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut rev_deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (rel, name, src) in modules {
        by_name.insert(name.clone(), (rel.clone(), *src));
        deps_by_mod.insert(name.clone(), BTreeSet::new());
    }

    for (_, name, src) in modules {
        for line in src.lines() {
            let trimmed = line.trim_start();
            let Some(rest) = trimmed.strip_prefix("use crate::") else {
                continue;
            };
            let path_part = rest.split(';').next().unwrap_or("").trim();
            let segs: Vec<&str> = path_part
                .split("::")
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "*")
                .collect();
            for prefix_len in (1..=segs.len()).rev() {
                let candidate = segs
                    .get(..prefix_len)
                    .map(|sl| sl.join("."))
                    .unwrap_or_default();
                if known_modules.contains(&candidate) && candidate != *name {
                    if let Some(entry) = deps_by_mod.get_mut(name)
                        && entry.insert(candidate.clone())
                    {
                        rev_deps.entry(candidate).or_default().push(name.clone());
                    }
                    break;
                }
            }
        }
    }

    let mut in_deg: BTreeMap<String, usize> = deps_by_mod
        .iter()
        .map(|(k, ds)| (k.clone(), ds.len()))
        .collect();
    let mut ready: BTreeSet<String> = in_deg
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(k, _)| k.clone())
        .collect();
    let mut ordered = Vec::with_capacity(modules.len());
    while let Some(next) = ready.pop_first() {
        if let Some((rel, src)) = by_name.get(&next) {
            ordered.push((rel.clone(), next.clone(), *src));
        }
        if let Some(dependents) = rev_deps.get(&next) {
            for dep_mod in dependents {
                if let Some(deg) = in_deg.get_mut(dep_mod) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(dep_mod.clone());
                    }
                }
            }
        }
    }
    if ordered.len() < modules.len() {
        for (rel, name, src) in modules {
            if !ordered.iter().any(|(_, n, _)| n == name) {
                ordered.push((rel.clone(), name.clone(), *src));
            }
        }
    }
    ordered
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
    let root_ctx = ctx.with_sibling_modules(&bundle.program.modules, None);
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
    let root_out = fe.emit(&root_bundle, &root_ctx)?;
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
        let mod_ctx = ctx.with_sibling_modules(&bundle.program.modules, Some(&m.name));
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
        let mod_out = fe.emit(&mod_bundle, &mod_ctx)?;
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
