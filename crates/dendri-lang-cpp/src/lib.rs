//! 100% pure-Rust Arduino C++ subset frontend (`dendri-lang-cpp`) implementing
//! [`dendri_frontend_core::LanguageFrontend`] (`docs/lbc/cpp.md`, `04-frontends-visual-and-sync.md`).
//!
//! Zero C/FFI dependencies, zero banned machine magic comments, zero `M = 10^9`
//! literal leaks, strict `[cpu] int_bits` fidelity, three-level `Foreign` preservation + `F1` pack
//! resolution, and full ADR-027 verbatim comment conservation (`C1–C5`).

mod board_pins;
mod cpp_ast;
mod emitter;
mod lexer;
mod matrix;
mod parser;
mod sema;
mod tabs;
mod types;

pub use emitter::{emit_codec_conversion_cpp, emit_fixed_adc_read_cpp};
pub use matrix::feature_matrix_entries;
pub use tabs::merge_arduino_tabs;

use dendri_ast::{
    BoardPresentation, BoardProgram, Comment, CommentAnchor, CommentEncoding, CommentStyle,
    ModuleDecl, NodeId, PouBody, Stmt, StmtKind, TypeDecl,
};
use dendri_frontend_core::comments::{matches_comment_with_caps, render_comment_for_language};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, CommentPlacement, FrontendOutput, FrontendResult,
    LanguageCapabilities, LanguageFrontend, LanguageId, Paradigm, RenderedComment,
};
use std::collections::{BTreeMap, BTreeSet};

/// Wave 1 pure-Rust Arduino C++ subset frontend plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CppFrontend {
    comment_encoding: CommentEncoding,
}

impl CppFrontend {
    /// Constructs a [`CppFrontend`] with the default [`CommentEncoding::Utf8Passthrough`] policy.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            comment_encoding: CommentEncoding::Utf8Passthrough,
        }
    }

    /// Constructs a [`CppFrontend`] with an explicit [`CommentEncoding`] policy.
    #[must_use]
    pub const fn with_comment_encoding(comment_encoding: CommentEncoding) -> Self {
        Self { comment_encoding }
    }
}

impl LanguageFrontend for CppFrontend {
    fn id(&self) -> LanguageId {
        LanguageId::Cpp
    }

    fn paradigm(&self) -> Paradigm {
        Paradigm::Textual
    }

    fn parse(&self, src: &str, ctx: &BoardContext) -> FrontendResult<BoardProgramBundle> {
        let lexed = lexer::lex_cpp(src, &ctx.board_id)?;
        if ctx.sibling_modules.is_empty() {
            let unit = parser::parse_cpp_tokens(src, &lexed.tokens, &ctx.board_id)?;
            return sema::lower_and_check(src, &unit, &lexed, ctx);
        }
        let mut known_types = BTreeSet::new();
        for sib in &ctx.sibling_modules {
            for (s, _) in &sib.structs {
                known_types.insert(s.clone());
            }
            for (e, _, _) in &sib.enums {
                known_types.insert(e.clone());
            }
            for (i, _, _) in &sib.interfaces {
                known_types.insert(i.clone());
            }
            for fb in &sib.fbs {
                known_types.insert(fb.name.clone());
            }
        }
        let unit = parser::parse_cpp_tokens_with_known_types(
            src,
            &lexed.tokens,
            &ctx.board_id,
            &known_types,
        )?;
        let mut externals = sema::ExternalCppDecls::default();
        externals.absorb_siblings(&ctx.sibling_modules);
        sema::lower_and_check_with_externals(src, &unit, &lexed, ctx, &externals)
    }

    fn emit(&self, bundle: &BoardProgramBundle, ctx: &BoardContext) -> FrontendResult<String> {
        emitter::emit_cpp(bundle, ctx)
    }

    fn render_comment(
        &self,
        text: &str,
        style: CommentStyle,
        placement: CommentPlacement,
        ctx: &BoardContext,
    ) -> RenderedComment {
        render_comment_for_language(LanguageId::Cpp, text, style, placement, ctx)
    }

    fn matches_comment(&self, rendered: &str, stored_text: &str) -> bool {
        matches_comment_with_caps(LanguageId::Cpp, &self.capabilities(), rendered, stored_text)
    }

    fn capabilities(&self) -> LanguageCapabilities {
        LanguageCapabilities::cpp(self.comment_encoding)
    }
}

/// Parses a multi-file Arduino sketch containing `.ino` tabs plus optional `.h` / `.cpp` tab pairs
/// (`docs/lbc/cpp.md` §5), mapping `.h` / `.cpp` pairs 1:1 to embedded `[[boards.program.modules]]`
/// and populating `[boards.presentation.origin_files]`.
pub fn parse_multi_file_sketch(
    tabs: &[(&str, &str)],
    ctx: &BoardContext,
) -> FrontendResult<BoardProgramBundle> {
    let mut ino_tabs: Vec<(&str, &str)> = Vec::new();
    let mut header_tabs: BTreeMap<String, (&str, &str)> = BTreeMap::new();
    let mut cpp_tabs: BTreeMap<String, (&str, &str)> = BTreeMap::new();

    for &(name, content) in tabs {
        if tabs::has_extension_ignore_ascii_case(name, ".ino") {
            ino_tabs.push((name, content));
        } else if tabs::has_extension_ignore_ascii_case(name, ".h")
            || tabs::has_extension_ignore_ascii_case(name, ".hpp")
        {
            let mod_name = module_name_from_path(name);
            header_tabs.insert(mod_name, (name, content));
        } else if tabs::has_extension_ignore_ascii_case(name, ".cpp") {
            let mod_name = module_name_from_path(name);
            cpp_tabs.insert(mod_name, (name, content));
        } else {
            ino_tabs.push((name, content));
        }
    }

    // Standard C++ / PlatformIO / bare-metal projects without `.ino` files use `main.cpp`
    // (or `src/main.cpp`) as the root entry point rather than an embedded sub-module.
    if ino_tabs.is_empty() {
        let entry_key = cpp_tabs
            .keys()
            .find(|k| k.eq_ignore_ascii_case("main") || k.eq_ignore_ascii_case("src.main"))
            .or_else(|| {
                cpp_tabs.iter().find_map(|(k, (_, src))| {
                    if src.contains("int main(")
                        || src.contains("void main(")
                        || src.contains("void setup(")
                        || src.contains("void loop(")
                    {
                        Some(k)
                    } else {
                        None
                    }
                })
            })
            .cloned();
        if let Some(k) = entry_key
            && let Some(entry_tab) = cpp_tabs.remove(&k)
        {
            ino_tabs.push(entry_tab);
        }
    }

    // Parse each `.h` / `.cpp` module unit pair in topological `#include` order so base headers
    // (e.g. `drivers/pico_i2c_lcd.h`, `actuators/base.h`) always lower before modules that include them.
    let mut raw_stems: Vec<String> = header_tabs.keys().chain(cpp_tabs.keys()).cloned().collect();
    raw_stems.sort();
    raw_stems.dedup();
    let mod_stems = sort_cpp_modules_by_includes(&raw_stems, &header_tabs, &cpp_tabs);

    // Pre-scan all headers/sources for top-level struct & enum names so parser recognizes types
    // declared in sibling headers.
    let mut known_types: BTreeSet<String> = BTreeSet::new();
    for (_, (_, src)) in header_tabs.iter().chain(cpp_tabs.iter()) {
        if let Ok(lexed) = lexer::lex_cpp(src, &ctx.board_id)
            && let Ok(unit) = parser::parse_cpp_tokens(src, &lexed.tokens, &ctx.board_id)
        {
            collect_known_cpp_types(&unit.items, &mut known_types);
        }
    }

    let mut parsed_modules: Vec<(String, String, Vec<String>, BoardProgramBundle)> = Vec::new();
    let mut mod_diags: Vec<dendri_span::Diagnostic> = Vec::new();
    let mut externals = sema::ExternalCppDecls::default();

    for stem in &mod_stems {
        let mut exports = Vec::new();
        let mut combined_mod_src = String::new();
        let mut origin_file = format!("{}.cpp", stem.replace('.', "/"));

        if let Some(&(h_name, h_src)) = header_tabs.get(stem) {
            origin_file = h_name.to_owned();
            if let Ok(h_lexed) = lexer::lex_cpp(h_src, &ctx.board_id)
                && let Ok(h_unit) = parser::parse_cpp_tokens_with_known_types(
                    h_src,
                    &h_lexed.tokens,
                    &ctx.board_id,
                    &known_types,
                )
            {
                collect_cpp_header_exports(&h_unit.items, &mut exports);
            }
            combined_mod_src.push_str(h_src);
            combined_mod_src.push('\n');
        }
        if let Some(&(c_name, c_src)) = cpp_tabs.get(stem) {
            origin_file = c_name.to_owned();
            combined_mod_src.push_str(c_src);
        }

        let lexed = lexer::lex_cpp(&combined_mod_src, &ctx.board_id)?;
        let unit = parser::parse_cpp_tokens_with_known_types(
            &combined_mod_src,
            &lexed.tokens,
            &ctx.board_id,
            &known_types,
        )?;
        let mod_out = sema::lower_and_check_with_externals(
            &combined_mod_src,
            &unit,
            &lexed,
            ctx,
            &externals,
        )?;
        mod_diags.extend(mod_out.diagnostics);
        externals.absorb_program(&mod_out.value.program);
        for d in &mod_out.value.program.data {
            if !exports.contains(&d.name) {
                exports.push(d.name.clone());
            }
        }
        for pou in &mod_out.value.program.pous {
            if !matches!(pou.kind, dendri_ast::PouKind::Method { .. })
                && !exports.contains(&pou.name)
            {
                exports.push(pou.name.clone());
            }
        }
        parsed_modules.push((stem.clone(), origin_file, exports, mod_out.value));
    }

    let merged_ino = merge_arduino_tabs(&ino_tabs);
    let main_lexed = lexer::lex_cpp(&merged_ino, &ctx.board_id)?;
    let main_unit = parser::parse_cpp_tokens_with_known_types(
        &merged_ino,
        &main_lexed.tokens,
        &ctx.board_id,
        &known_types,
    )?;
    let mut main_out = sema::lower_and_check_with_externals(
        &merged_ino,
        &main_unit,
        &main_lexed,
        ctx,
        &externals,
    )?;
    main_out.diagnostics.extend(mod_diags);

    for (idx, (stem, origin_file, exports, mut mod_bundle)) in
        parsed_modules.into_iter().enumerate()
    {
        let mod_num = idx.saturating_add(1);
        let prefix = format!("m{mod_num}_");
        prefix_bundle_ids(&mut mod_bundle, &prefix);

        let mod_id = NodeId::new(format!("n_mod_{mod_num:04}"));
        main_out
            .value
            .presentation
            .origin_files
            .insert(mod_id.clone(), origin_file.clone());
        for pou in &mod_bundle.program.pous {
            main_out
                .value
                .presentation
                .origin_files
                .insert(pou.id.clone(), origin_file.clone());
        }
        for c in &mut mod_bundle.comments {
            if matches!(c.anchor, CommentAnchor::Board { .. }) {
                c.anchor = CommentAnchor::Node { id: mod_id.clone() };
            }
        }

        let imports: Vec<String> = mod_bundle
            .program
            .imports
            .into_iter()
            .filter(|imp| imp != &format!("project.{stem}"))
            .collect();

        main_out.value.program.modules.push(ModuleDecl {
            id: mod_id,
            name: stem,
            imports,
            exports,
            types: mod_bundle.program.types,
            data: mod_bundle.program.data,
            pous: mod_bundle.program.pous,
            span: dendri_span::Span::default(),
        });
        main_out.value.comments.extend(mod_bundle.comments);
    }

    Ok(FrontendOutput::with_diagnostics(
        main_out.value,
        main_out.diagnostics,
    ))
}

/// Emits a modular [`BoardProgramBundle`] back into a map of relative `.ino` + `.h` files.
pub fn emit_multi_file_sketch(
    bundle: &BoardProgramBundle,
    ctx: &BoardContext,
) -> FrontendResult<BTreeMap<String, String>> {
    let fe = CppFrontend::new();
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut diagnostics = Vec::new();

    let mut all_mod_nodes: BTreeSet<NodeId> = BTreeSet::new();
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

    let root_program = BoardProgram {
        imports: bundle.program.imports.clone(),
        hardware: bundle.program.hardware.clone(),
        types: bundle.program.types.clone(),
        data: bundle.program.data.clone(),
        modules: Vec::new(),
        pous: bundle.program.pous.clone(),
    };
    let root_bundle = BoardProgramBundle {
        program: root_program,
        comments: root_comments,
        assumptions: bundle.assumptions.clone(),
        presentation: bundle.presentation.clone(),
    };
    let root_ctx = ctx.with_sibling_modules(&bundle.program.modules, None);
    let root_out = fe.emit(&root_bundle, &root_ctx)?;
    diagnostics.extend(root_out.diagnostics);
    let ino_name = format!("{}.ino", ctx.board_id);
    files.insert(ino_name, root_out.value);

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
            .filter(|p| {
                tabs::has_extension_ignore_ascii_case(p, ".h")
                    || tabs::has_extension_ignore_ascii_case(p, ".hpp")
                    || tabs::has_extension_ignore_ascii_case(p, ".cpp")
            })
            .cloned()
            .unwrap_or_else(|| format!("{}.h", m.name.replace('.', "/")));
        files.insert(rel, mod_out.value);
    }

    Ok(FrontendOutput::with_diagnostics(files, diagnostics))
}

fn sort_cpp_modules_by_includes(
    stems: &[String],
    header_tabs: &BTreeMap<String, (&str, &str)>,
    cpp_tabs: &BTreeMap<String, (&str, &str)>,
) -> Vec<String> {
    let stem_set: BTreeSet<&str> = stems.iter().map(String::as_str).collect();
    let mut deps_by_mod: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut rev_deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for s in stems {
        deps_by_mod.insert(s.clone(), BTreeSet::new());
    }

    for s in stems {
        let parent_prefix = s.rsplit_once('.').map(|(p, _)| p);
        let srcs = [
            header_tabs.get(s).map(|(_, src)| *src),
            cpp_tabs.get(s).map(|(_, src)| *src),
        ];
        for src in srcs.into_iter().flatten() {
            for line in src.lines() {
                let trimmed = line.trim_start();
                let Some(rest) = trimmed.strip_prefix("#include") else {
                    continue;
                };
                let rest = rest.trim_start();
                let Some(after_q) = rest.strip_prefix('"') else {
                    continue;
                };
                let Some(end_q) = after_q.find('"') else {
                    continue;
                };
                let Some(inc_path) = after_q.get(..end_q) else {
                    continue;
                };
                let raw_dep = module_name_from_path(inc_path);
                let resolved = if stem_set.contains(raw_dep.as_str()) {
                    Some(raw_dep)
                } else if let Some(prefix) = parent_prefix {
                    let sib = format!("{prefix}.{raw_dep}");
                    if stem_set.contains(sib.as_str()) {
                        Some(sib)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(dep) = resolved
                    && dep != *s
                    && let Some(entry) = deps_by_mod.get_mut(s)
                    && entry.insert(dep.clone())
                {
                    rev_deps.entry(dep).or_default().push(s.clone());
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
    let mut ordered = Vec::with_capacity(stems.len());
    while let Some(next) = ready.pop_first() {
        ordered.push(next.clone());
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
    if ordered.len() < stems.len() {
        for s in stems {
            if !ordered.contains(s) {
                ordered.push(s.clone());
            }
        }
    }
    ordered
}

fn collect_module_node_ids(module: &ModuleDecl, out: &mut BTreeSet<NodeId>) {
    out.insert(module.id.clone());
    for td in &module.types {
        match td {
            TypeDecl::Struct { id, .. }
            | TypeDecl::Enum { id, .. }
            | TypeDecl::Interface { id, .. }
            | TypeDecl::Extends { id, .. }
            | TypeDecl::Implements { id, .. }
            | TypeDecl::Foreign { id, .. } => {
                out.insert(id.clone());
            }
        }
    }
    for d in &module.data {
        out.insert(d.id.clone());
    }
    for pou in &module.pous {
        out.insert(pou.id.clone());
        for l in &pou.locals {
            out.insert(l.id.clone());
        }
        if let PouBody::Statements(stmts) = &pou.body {
            collect_stmt_node_ids(stmts, out);
        }
    }
}

fn collect_stmt_node_ids(stmts: &[Stmt], out: &mut BTreeSet<NodeId>) {
    for stmt in stmts {
        out.insert(stmt.id.clone());
        match &stmt.kind {
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_stmt_node_ids(then_body, out);
                for arm in elif_arms {
                    collect_stmt_node_ids(&arm.body, out);
                }
                collect_stmt_node_ids(else_body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_stmt_node_ids(&c.body, out);
                }
                if let Some(d) = default {
                    collect_stmt_node_ids(d, out);
                }
            }
            StmtKind::For { body, .. } | StmtKind::While { body, .. } => {
                collect_stmt_node_ids(body, out);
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
                for case in cases {
                    prefix_stmts(&mut case.body, prefix);
                }
                if let Some(def) = default {
                    prefix_stmts(def, prefix);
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
            | TypeDecl::Extends { id, .. }
            | TypeDecl::Implements { id, .. }
            | TypeDecl::Foreign { id, .. } => prefix_node_id(id, prefix),
        }
    }
    for d in &mut bundle.program.data {
        prefix_node_id(&mut d.id, prefix);
    }
    for pou in &mut bundle.program.pous {
        prefix_node_id(&mut pou.id, prefix);
        for l in &mut pou.locals {
            prefix_node_id(&mut l.id, prefix);
        }
        match &mut pou.body {
            PouBody::Statements(stmts) => prefix_stmts(stmts, prefix),
            PouBody::Network(net) => {
                for rung in &mut net.rungs {
                    prefix_node_id(&mut rung.id, prefix);
                }
            }
            PouBody::Chart(chart) => {
                for step in &mut chart.steps {
                    prefix_node_id(&mut step.id, prefix);
                    for act in &mut step.actions {
                        prefix_node_id(&mut act.id, prefix);
                    }
                }
                for tr in &mut chart.transitions {
                    prefix_node_id(&mut tr.id, prefix);
                }
            }
        }
    }
    for comment in &mut bundle.comments {
        comment.id = format!("{prefix}{}", comment.id);
        match &mut comment.anchor {
            CommentAnchor::Node { id } => prefix_node_id(id, prefix),
            CommentAnchor::Board { .. }
            | CommentAnchor::Project
            | CommentAnchor::Component { .. }
            | CommentAnchor::Wire { .. } => {}
        }
    }
}

fn collect_known_cpp_types(items: &[cpp_ast::CppTopItem], known_types: &mut BTreeSet<String>) {
    for item in items {
        match item {
            cpp_ast::CppTopItem::Struct { name, .. }
            | cpp_ast::CppTopItem::Class { name, .. }
            | cpp_ast::CppTopItem::Enum { name, .. } => {
                known_types.insert(name.clone());
            }
            cpp_ast::CppTopItem::NamespaceBlock { items: inner, .. } => {
                collect_known_cpp_types(inner, known_types);
            }
            cpp_ast::CppTopItem::Include { .. }
            | cpp_ast::CppTopItem::DefineConst { .. }
            | cpp_ast::CppTopItem::GlobalVar { .. }
            | cpp_ast::CppTopItem::FunctionProto { .. }
            | cpp_ast::CppTopItem::NamespaceAlias { .. }
            | cpp_ast::CppTopItem::UsingDirective { .. }
            | cpp_ast::CppTopItem::Function { .. }
            | cpp_ast::CppTopItem::ForeignDecl { .. } => {}
        }
    }
}

fn collect_cpp_header_exports(items: &[cpp_ast::CppTopItem], exports: &mut Vec<String>) {
    for item in items {
        match item {
            cpp_ast::CppTopItem::FunctionProto { name, .. }
            | cpp_ast::CppTopItem::Function { name, .. }
            | cpp_ast::CppTopItem::Struct { name, .. }
            | cpp_ast::CppTopItem::Class { name, .. }
            | cpp_ast::CppTopItem::Enum { name, .. }
            | cpp_ast::CppTopItem::GlobalVar { name, .. }
            | cpp_ast::CppTopItem::DefineConst { name, .. } => {
                if !exports.contains(name) {
                    exports.push(name.clone());
                }
            }
            cpp_ast::CppTopItem::NamespaceBlock { items: inner, .. } => {
                collect_cpp_header_exports(inner, exports);
            }
            cpp_ast::CppTopItem::Include { .. }
            | cpp_ast::CppTopItem::NamespaceAlias { .. }
            | cpp_ast::CppTopItem::UsingDirective { .. }
            | cpp_ast::CppTopItem::ForeignDecl { .. } => {}
        }
    }
}

fn module_name_from_path(path: &str) -> String {
    let norm = path.replace('\\', "/");
    let trimmed = norm.trim_start_matches("./").trim_start_matches('/');
    let without_ext = trimmed.rsplit_once('.').map_or(trimmed, |(stem, _)| stem);
    without_ext
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(".")
}
