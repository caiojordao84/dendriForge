//! Multi-file modular MicroPython project importer & emitter (`[[boards.program.modules]]`).
//!
//! Maps a package directory tree (e.g. `main.py`, `config.py`, `board.py`,
//! `control/level_controller.py`, `actuators/servo_valve.py`, `drivers/hcsr04.py`)
//! cleanly onto a single ASL v2 [`BoardProgramBundle`] with embedded `ModuleDecl`s
//! and `[boards.presentation.origin_files]` round-trip metadata.

use crate::emitter;
use crate::lexer::{TokenKind, lex_micropython};
use crate::parser::{ExternalMpyTypes, extract_wiring_factories, parse_micropython_with_context};
use dendri_ast::{
    BoardPresentation, BoardProgram, Comment, CommentAnchor, ModuleDecl, NodeId, PouBody, Stmt,
    StmtKind, StorageScope, TypeDecl, TypeRef,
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
/// 3. First top-level script defining `setup` or `loop`
/// 4. First top-level `.py` file (no directory separator)
/// 5. First `.py` file alphabetically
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
    let (collisions, mut reserved) = module_bindings(&normalized)?;
    for &src in normalized.values() {
        collect_protocol_names(src, &mut external_types.ifaces);
    }

    // Order non-entry modules bottom-up by local module imports (Kahn's topological sort with
    // alphabetical tie-breaking) so base classes (`*/base.py`), `config.py`, and drivers parse
    // before subclasses and wiring factories (`board.py`).
    let ordered_non_entry = sort_modules_by_dependencies(&non_entry_modules, &base_local_modules);

    // 1. Parse each non-entry `.py` module FIRST so its declared FBs, inheritance relations,
    //    interfaces, structs, enums, and static wiring factories are known to downstream modules
    //    and `main.py`!
    let mut parsed_non_entry: Vec<(String, String, FrontendOutput<BoardProgramBundle>)> =
        Vec::with_capacity(ordered_non_entry.len());
    for (rel_path, mod_name, mod_src) in &ordered_non_entry {
        let mod_local_mods =
            local_modules_for_dir(rel_path, &base_local_modules, &non_entry_modules);
        let mut mod_out =
            parse_micropython_with_context(mod_src, ctx, &mod_local_mods, &external_types)?;
        // ASL checks data names board-wide. Qualify *only* names that occur in
        // different files, never coalesce values or hide a same-file duplicate.
        let program = &mut mod_out.value.program;
        let number = parsed_non_entry.len().saturating_add(1);
        let mut renames = BTreeMap::new();
        for decl in &program.data {
            if collisions.contains(&decl.name) && !renames.contains_key(&decl.name) {
                let mut unique = format!("mpy_mod_{number:04}__{}", decl.name);
                let mut counter = 0usize;
                while !reserved.insert(unique.clone()) {
                    counter = counter.saturating_add(1);
                    unique = format!("mpy_mod_{number:04}__{counter}__{}", decl.name);
                }
                renames.insert(decl.name.clone(), unique);
            }
        }
        for (original, unique) in &renames {
            crate::parser::rename_global(program, original, unique);
        }
        if !renames.is_empty() {
            external_types
                .scoped_globals
                .insert(mod_name.clone(), renames);
        }
        for td in &program.types {
            if let TypeDecl::Foreign {
                name: Some(name), ..
            } = td
            {
                external_types
                    .dynamic_exports
                    .entry(mod_name.clone())
                    .or_default()
                    .insert(name.clone());
            }
        }
        for td in &mod_out.value.program.types {
            match td {
                TypeDecl::Interface { name, methods, .. } => {
                    external_types.ifaces.insert(name.clone());
                    for m in methods {
                        external_types
                            .method_returns
                            .insert((name.clone(), m.name.clone()), m.return_type.clone());
                        external_types
                            .method_params
                            .insert((name.clone(), m.name.clone()), m.params.clone());
                    }
                }
                TypeDecl::Struct { name, .. } => {
                    external_types.structs.insert(name.clone());
                }
                TypeDecl::Enum { name, .. } => {
                    external_types.enums.insert(name.clone());
                }
                TypeDecl::Extends {
                    fb_name, base_fb, ..
                } => {
                    external_types
                        .fb_extends
                        .insert(fb_name.clone(), base_fb.clone());
                }
                TypeDecl::Implements { .. } | TypeDecl::Foreign { .. } => {}
            }
        }
        for d in &mod_out.value.program.data {
            external_types.globals.insert(d.name.clone());
        }
        for pou in &mod_out.value.program.pous {
            match &pou.kind {
                dendri_ast::PouKind::Fb => {
                    external_types.fbs.insert(pou.name.clone());
                    let mut fields: BTreeMap<String, TypeRef> = BTreeMap::new();
                    if let Some(base_fb) = external_types.fb_extends.get(&pou.name).cloned()
                        && let Some(base_fields) = external_types.fb_fields.get(&base_fb)
                    {
                        for (k, v) in base_fields {
                            fields.insert(k.clone(), v.clone());
                        }
                    }
                    for l in &pou.locals {
                        fields.insert(l.name.clone(), l.ty.clone());
                        if l.scope == StorageScope::Const
                            && let Some(ref init_e) = l.initial
                        {
                            external_types
                                .fb_const_inits
                                .insert((pou.name.clone(), l.name.clone()), init_e.clone());
                        }
                    }
                    external_types.fb_fields.insert(pou.name.clone(), fields);
                    if let Some(base_fb) = external_types.fb_extends.get(&pou.name).cloned() {
                        let base_rets: Vec<(String, TypeRef)> = external_types
                            .method_returns
                            .iter()
                            .filter(|((owner, _), _)| owner == &base_fb)
                            .map(|((_, m), r)| (m.clone(), r.clone()))
                            .collect();
                        for (m, r) in base_rets {
                            external_types
                                .method_returns
                                .entry((pou.name.clone(), m))
                                .or_insert(r);
                        }
                        let base_params: Vec<(String, Vec<dendri_ast::ParamDecl>)> = external_types
                            .method_params
                            .iter()
                            .filter(|((owner, _), _)| owner == &base_fb)
                            .map(|((_, m), ps)| (m.clone(), ps.clone()))
                            .collect();
                        for (m, ps) in base_params {
                            external_types
                                .method_params
                                .entry((pou.name.clone(), m))
                                .or_insert(ps);
                        }
                    }
                }
                dendri_ast::PouKind::Fc { .. } => {
                    external_types.funcs.insert(pou.name.clone());
                }
                dendri_ast::PouKind::Method {
                    owner_fb,
                    return_type,
                    ..
                } => {
                    if pou.name == "init" {
                        external_types.fb_has_init.insert(owner_fb.clone());
                    }
                    external_types
                        .method_returns
                        .insert((owner_fb.clone(), pou.name.clone()), return_type.clone());
                    external_types
                        .method_params
                        .insert((owner_fb.clone(), pou.name.clone()), pou.params.clone());
                }
                dendri_ast::PouKind::Ob { .. } => {}
            }
        }
        let mut mod_factories = BTreeMap::new();
        extract_wiring_factories(
            mod_name,
            mod_src,
            ctx,
            &mod_local_mods,
            &external_types,
            &mut mod_factories,
        );
        external_types.wiring_factories.extend(mod_factories);
        parsed_non_entry.push((rel_path.clone(), mod_name.clone(), mod_out));
    }

    // 2. Parse the entry file (`main.py`) with full awareness of sibling module FBs/interfaces/types.
    let entry_src = normalized.get(&entry_path).copied().unwrap_or("");
    let entry_mods = local_modules_for_dir(&entry_path, &base_local_modules, &non_entry_modules);
    let mut main_out =
        parse_micropython_with_context(entry_src, ctx, &entry_mods, &external_types)?;

    // Determine which wiring factories have every single constructed class lowered to a concrete
    // native ASL FB AND were fully lowered in `main.py` (no remaining Foreign call to that factory).
    let main_has_any_foreign_stmt = main_out
        .value
        .program
        .pous
        .iter()
        .any(|p| matches!(&p.body, PouBody::Statements(stmts) if stmts_contain_foreign(stmts)));
    let fully_lowered_factories: BTreeSet<(String, String)> = if main_has_any_foreign_stmt {
        BTreeSet::new()
    } else {
        external_types
            .wiring_factories
            .iter()
            .filter(|(_, entries)| {
                !entries.is_empty()
                    && entries
                        .values()
                        .all(|e| external_types.fbs.contains(&e.class_name))
            })
            .map(|(key, _)| key.clone())
            .collect()
    };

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
        // Strip Foreign stub of static wiring factory functions that were 100% lowered into
        // `main.py`'s concrete globals + `OB_STARTUP` `.init(...)` calls, re-anchoring any
        // comments attached to stripped stubs onto the module board anchor cleanly.
        let mut stripped_ids: BTreeSet<NodeId> = BTreeSet::new();
        mod_out.value.program.types.retain(|td| {
            if let TypeDecl::Foreign {
                id,
                name: Some(fn_name),
                ..
            } = td
                && fully_lowered_factories.contains(&(mod_name.clone(), fn_name.clone()))
            {
                stripped_ids.insert(id.clone());
                return false;
            }
            true
        });
        if !stripped_ids.is_empty() {
            for comment in &mut mod_out.value.comments {
                if let CommentAnchor::Node { id } = &comment.anchor
                    && stripped_ids.contains(id)
                {
                    comment.anchor = CommentAnchor::Board {
                        id: ctx.board_id.clone(),
                    };
                }
            }
        }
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

        let mut exports = collect_module_exports(&mod_out.value.program);
        if let Some(renames) = external_types.scoped_globals.get(&mod_name) {
            for original in renames.keys() {
                if !original.starts_with('_') && !exports.contains(original) {
                    exports.push(original.clone());
                }
            }
        }
        let imports: Vec<String> = mod_out
            .value
            .program
            .imports
            .into_iter()
            .filter(|imp| imp != &format!("project.{mod_name}"))
            .collect();
        for imp in &imports {
            if imp.starts_with("std.") && !main_out.value.program.imports.contains(imp) {
                main_out.value.program.imports.push(imp.clone());
            }
        }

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

    let root_ctx = ctx.with_sibling_modules(&bundle.program.modules, None);
    let mut root_bundle = BoardProgramBundle {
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
    let (root_src, root_diags) =
        emit_module(&mut root_bundle, &root_ctx, &bundle.program.modules, None)?;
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

        let mod_ctx = ctx.with_sibling_modules(&bundle.program.modules, Some(&m.name));
        let mut mod_bundle = BoardProgramBundle {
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
        let (mod_src, mod_diags) = emit_module(
            &mut mod_bundle,
            &mod_ctx,
            &bundle.program.modules,
            Some(&m.name),
        )?;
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

/// Collect top-level assignments per file, reserving even local spellings so
/// generated module names can never capture an existing Python identifier.
fn module_bindings(
    files: &BTreeMap<String, &str>,
) -> Result<(BTreeSet<String>, BTreeSet<String>), Vec<Diagnostic>> {
    let mut all = BTreeSet::new();
    let mut reserved = BTreeSet::new();
    let mut repeated = BTreeSet::new();
    for src in files.values() {
        let lexed = lex_micropython(src)?;
        let mut depth = 0usize;
        let mut first = true;
        let mut names = BTreeSet::new();
        for (i, t) in lexed.tokens.iter().enumerate() {
            if matches!(t.kind, TokenKind::Indent) {
                depth = depth.saturating_add(1);
            } else if matches!(t.kind, TokenKind::Dedent) {
                depth = depth.saturating_sub(1);
            } else if let TokenKind::Ident(name) = &t.kind {
                reserved.insert(name.clone());
                if depth == 0
                    && first
                    && matches!(
                        lexed.tokens.get(i.saturating_add(1)).map(|t| &t.kind),
                        Some(TokenKind::Assign | TokenKind::Colon)
                    )
                {
                    names.insert(name.clone());
                }
            }
            first = matches!(t.kind, TokenKind::Dedent | TokenKind::Newline);
        }
        repeated.extend(all.intersection(&names).cloned());
        all.extend(names);
    }
    Ok((repeated, reserved))
}

// Within the defining file the Python name is unchanged. For consumers,
// qualify native references so two imports can never shadow one another.
fn emit_module(
    bundle: &mut BoardProgramBundle,
    ctx: &BoardContext,
    modules: &[ModuleDecl],
    owner: Option<&str>,
) -> Result<(String, Vec<Diagnostic>), Vec<Diagnostic>> {
    let mut imports = String::new();
    for module in modules {
        let local = Some(module.name.as_str()) == owner;
        if !local
            && !bundle
                .program
                .imports
                .contains(&format!("project.{}", module.name))
        {
            continue;
        }
        let prefix = format!("{}__", module.id.as_str());
        let mut imported = false;
        for decl in &module.data {
            let Some(name) = decl.name.strip_prefix(&prefix) else {
                continue;
            };
            let name = name.split_once("__").map_or(name, |(counter, suffix)| {
                if !counter.is_empty() && counter.bytes().all(|c| c.is_ascii_digit()) {
                    suffix
                } else {
                    name
                }
            });
            let python_name = if local {
                name.to_owned()
            } else {
                if !imported {
                    imports.push_str(&format!(
                        "import {} as _{}\n",
                        module.name,
                        module.id.as_str()
                    ));
                    imported = true;
                }
                format!("_{}.{name}", module.id.as_str())
            };
            crate::parser::rename_global(&mut bundle.program, &decl.name, &python_name);
        }
    }
    let (mut text, diagnostics) = emitter::emit_micropython(bundle, ctx)?;
    text.insert_str(
        0,
        &dendri_frontend_core::restore_eol(&imports, bundle.presentation.eol_style),
    );
    Ok((text, diagnostics))
}

fn select_entry_file(files: &BTreeMap<String, &str>) -> Option<String> {
    if let Some(found) = files.keys().find(|p| p.eq_ignore_ascii_case("main.py")) {
        return Some(found.clone());
    }
    if let Some(found) = files.keys().find(|p| p.eq_ignore_ascii_case("boot.py")) {
        return Some(found.clone());
    }
    // Prefer a lifecycle script over an alphabetically earlier library.
    if let Some((path, _)) = files.iter().find(|(path, src)| {
        !path.contains('/')
            && src
                .lines()
                .any(|line| line.starts_with("def setup(") || line.starts_with("def loop("))
    }) {
        return Some(path.clone());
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
                    map.insert(sibling_stem.clone(), mod_name.clone());
                    map.insert(format!(".{sibling_stem}"), mod_name.clone());
                }
            }
        }
        // Support parent-relative imports (`from ..config import MIN_LEVEL`)
        let parent_dir = dir.rsplit_once('/').map_or("", |(p, _)| p);
        for (rel, mod_name, _) in non_entry {
            let parent_match = if parent_dir.is_empty() {
                !rel.contains('/')
            } else {
                rel.strip_prefix(&format!("{parent_dir}/"))
                    .is_some_and(|r| !r.contains('/'))
            };
            if parent_match {
                let stem = if parent_dir.is_empty() {
                    module_name_from_rel_path(rel)
                } else {
                    module_name_from_rel_path(
                        rel.strip_prefix(&format!("{parent_dir}/")).unwrap_or(rel),
                    )
                };
                if !stem.is_empty() {
                    map.insert(format!("..{stem}"), mod_name.clone());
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
            TypeDecl::Implements { .. }
            | TypeDecl::Extends { .. }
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

fn infer_root_entry_path(bundle: &BoardProgramBundle) -> String {
    for pou in &bundle.program.pous {
        if let Some(p) = bundle.presentation.origin_files.get(&pou.id)
            && !p.is_empty()
            && has_py_extension(p)
        {
            return normalize_rel_path(p);
        }
    }
    for decl in &bundle.program.data {
        if let Some(p) = bundle.presentation.origin_files.get(&decl.id)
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

pub(crate) fn type_decl_id(td: &TypeDecl) -> &NodeId {
    match td {
        TypeDecl::Struct { id, .. }
        | TypeDecl::Enum { id, .. }
        | TypeDecl::Interface { id, .. }
        | TypeDecl::Implements { id, .. }
        | TypeDecl::Extends { id, .. }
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
            | TypeDecl::Extends { id, .. }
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

fn stmts_contain_foreign(stmts: &[Stmt]) -> bool {
    for s in stmts {
        match &s.kind {
            StmtKind::Foreign { .. } => return true,
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                if stmts_contain_foreign(then_body)
                    || elif_arms.iter().any(|a| stmts_contain_foreign(&a.body))
                    || stmts_contain_foreign(else_body)
                {
                    return true;
                }
            }
            StmtKind::Switch { cases, default, .. } => {
                if cases.iter().any(|c| stmts_contain_foreign(&c.body))
                    || default.as_ref().is_some_and(|d| stmts_contain_foreign(d))
                {
                    return true;
                }
            }
            StmtKind::For { body, .. } | StmtKind::While { body, .. } => {
                if stmts_contain_foreign(body) {
                    return true;
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. } => {}
        }
    }
    false
}

/// Topologically orders non-entry MicroPython modules bottom-up by their local module imports
/// (Kahn's algorithm with deterministic alphabetical tie-breaking). Any cycles fall back to
/// alphabetical order.
fn sort_modules_by_dependencies<'a>(
    modules: &[(String, String, &'a str)],
    base_local_modules: &BTreeMap<String, String>,
) -> Vec<(String, String, &'a str)> {
    let mut by_name: BTreeMap<String, (String, String, &'a str)> = BTreeMap::new();
    let mut in_degree: BTreeMap<String, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (rel, mod_name, src) in modules {
        by_name.insert(mod_name.clone(), (rel.clone(), mod_name.clone(), *src));
        in_degree.insert(mod_name.clone(), 0);
        dependents.entry(mod_name.clone()).or_default();
    }

    for (rel, mod_name, src) in modules {
        let mod_local = local_modules_for_dir(rel, base_local_modules, modules);
        let deps = collect_local_import_deps(src, &mod_local);
        for dep in deps {
            if dep != *mod_name && by_name.contains_key(&dep) {
                if let Some(deg) = in_degree.get_mut(mod_name) {
                    *deg = deg.saturating_add(1);
                }
                dependents.entry(dep).or_default().push(mod_name.clone());
            }
        }
    }

    let mut ready: BTreeSet<String> = in_degree
        .iter()
        .filter(|(_, deg)| **deg == 0)
        .map(|(name, _)| name.clone())
        .collect();
    let mut ordered: Vec<(String, String, &'a str)> = Vec::with_capacity(modules.len());
    let mut emitted: BTreeSet<String> = BTreeSet::new();

    while let Some(next_name) = ready.pop_first() {
        if !emitted.insert(next_name.clone()) {
            continue;
        }
        if let Some(entry) = by_name.get(&next_name) {
            ordered.push(entry.clone());
        }
        if let Some(users) = dependents.get(&next_name) {
            for u in users {
                if let Some(deg) = in_degree.get_mut(u) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(u.clone());
                    }
                }
            }
        }
    }

    // Deterministic fallback for any cyclic modules.
    for (name, entry) in by_name {
        if emitted.insert(name) {
            ordered.push(entry);
        }
    }
    ordered
}

fn collect_local_import_deps(
    src: &str,
    local_modules: &BTreeMap<String, String>,
) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    let Ok(lexed) = lex_micropython(src) else {
        return deps;
    };
    let tokens = &lexed.tokens;
    let mut idx = 0usize;
    while let Some(tok) = tokens.get(idx) {
        if matches!(tok.kind, TokenKind::KwFrom) {
            let mut k = idx.saturating_add(1);
            let mut key = String::new();
            while let Some(t) = tokens.get(k) {
                if matches!(t.kind, TokenKind::Dot) {
                    key.push('.');
                } else if let TokenKind::Ident(seg) = &t.kind {
                    key.push_str(seg);
                } else if matches!(
                    t.kind,
                    TokenKind::KwImport | TokenKind::Newline | TokenKind::Eof
                ) {
                    break;
                }
                k = k.saturating_add(1);
            }
            let stripped = key.trim_start_matches('.');
            if let Some(resolved) = local_modules
                .get(&key)
                .or_else(|| local_modules.get(stripped))
            {
                deps.insert(resolved.clone());
            }
            idx = k;
            continue;
        }
        if matches!(tok.kind, TokenKind::KwImport) {
            let mut k = idx.saturating_add(1);
            let mut key = String::new();
            while let Some(t) = tokens.get(k) {
                if matches!(t.kind, TokenKind::Dot) {
                    key.push('.');
                } else if let TokenKind::Ident(seg) = &t.kind {
                    key.push_str(seg);
                } else if matches!(
                    t.kind,
                    TokenKind::KwAs | TokenKind::Comma | TokenKind::Newline | TokenKind::Eof
                ) {
                    break;
                }
                k = k.saturating_add(1);
            }
            if let Some(resolved) = local_modules.get(&key) {
                deps.insert(resolved.clone());
            }
            idx = k;
            continue;
        }
        idx = idx.saturating_add(1);
    }
    deps
}
