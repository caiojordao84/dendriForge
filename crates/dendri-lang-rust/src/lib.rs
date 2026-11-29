//! Wave 3 Rust Dendri HAL frontend (`dendri-lang-rust`, `docs/lbc/rust.md`).
//!
//! 100% pure Rust (zero external parser/C bindings):
//! - Edition 2024, zero-`unsafe` idiomatic `pub struct Program` + `dendri_hal::prelude::*` bindings
//! - `trait` / `impl Trait for Fb` / `impl Fb` mapping cleanly onto `asl-oop@1`
//! - Exact reduced-rational ADC/PWM scaling via [`dendri_frontend_core::ReducedRationalPlan::emit_rust`]
//!   (NEVER emits `ASL_ANALOG_FULL_SCALE` / `M = 10^9`)
//! - Full `ADR-027` verbatim comments (`//`, `///`, `//!`, nested `/* ... */`, `/** ... */`, `/*! ... */`)
//! - Three-level `Foreign(F0)` preservation + cross-language export guard
//! - Derived projections from IEC Ladder (`PouBody::Network`) and GRAFCET (`PouBody::Chart`).

mod board_pins;
mod emitter;
mod lexer;
mod matrix;
mod parser;
mod project;

pub use matrix::feature_matrix_entries;
pub use project::{emit_multi_file_project, parse_multi_file_project};

use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, CommentPlacement, FrontendOutput, FrontendResult,
    LanguageCapabilities, LanguageFrontend, LanguageId, Paradigm, RenderedComment,
    matches_comment_with_ctx, render_comment_for_language,
};

/// Canonical Wave 3 Rust Dendri HAL language frontend.
#[derive(Debug, Default, Clone, Copy)]
pub struct RustFrontend;

impl RustFrontend {
    /// Creates a new [`RustFrontend`] instance.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl LanguageFrontend for RustFrontend {
    fn id(&self) -> LanguageId {
        LanguageId::Rust
    }

    fn paradigm(&self) -> Paradigm {
        Paradigm::Textual
    }

    fn capabilities(&self) -> LanguageCapabilities {
        LanguageCapabilities::rust(dendri_ast::CommentEncoding::Utf8Passthrough)
    }

    fn parse(&self, src: &str, ctx: &BoardContext) -> FrontendResult<BoardProgramBundle> {
        parser::parse_rust(src, ctx)
    }

    fn emit(&self, bundle: &BoardProgramBundle, ctx: &BoardContext) -> FrontendResult<String> {
        let (code, diagnostics) = emitter::emit_rust(bundle, ctx)?;
        Ok(FrontendOutput::with_diagnostics(code, diagnostics))
    }

    fn render_comment(
        &self,
        text: &str,
        style: dendri_ast::CommentStyle,
        placement: CommentPlacement,
        ctx: &BoardContext,
    ) -> RenderedComment {
        render_comment_for_language(LanguageId::Rust, text, style, placement, ctx)
    }

    fn matches_comment(&self, rendered: &str, expected_verbatim: &str) -> bool {
        let ctx = BoardContext::esp32_devkitc_v4("comment_check");
        matches_comment_with_ctx(LanguageId::Rust, &ctx, rendered, expected_verbatim)
    }
}
