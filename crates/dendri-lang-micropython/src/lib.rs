//! 100% pure-Rust MicroPython Wave 2 frontend (`dendri-lang-micropython`) implementing
//! [`dendri_frontend_core::LanguageFrontend`] (`docs/lbc/micropython.md`, `04-frontends-visual-and-sync.md`).
//!
//! Features:
//! - Indentation-sensitive Python/MicroPython lexer & recursive-descent + Pratt parser.
//! - Idiomatic `machine.Pin`, `machine.ADC` (`read_u16()` / `read()`), `machine.PWM` (`duty_u16()`),
//!   and `time.sleep_ms`/`sleep_us`/`ticks_ms`/`ticks_us`/`ticks_diff` reconciliation into the
//!   Board I/O Tag Table with zero banned machine magic comments (`ADR-020`).
//! - First-class `asl-oop@1` (`DEF-004`): `class IFace(Protocol):` -> `TypeDecl::Interface`,
//!   `class Motor(IFace):` -> `PouKind::Fb` + `TypeDecl::Implements` + `PouKind::Method` (`self` <-> `THIS`).
//! - Exact numeric contract: `read_u16`/`duty_u16` codecs (`mpy_adc_u16`, `mpy_pwm_u16`) and
//!   cross-platform reduced-rational scaling via [`dendri_frontend_core::ReducedRationalPlan::emit_micropython`]
//!   (never emits `M = 10^9`).
//! - Full `ADR-027` verbatim `#` human comment conservation (`C1–C5`), three-level `Foreign(F0)`
//!   preservation, cross-language export guard, and Ladder/GRAFCET derived projection.

#![forbid(unsafe_code)]

mod arithmetic;
mod board_pins;
mod emitter;
mod iec;
mod lexer;
mod matrix;
mod parser;
mod project;

pub use matrix::feature_matrix_entries;
pub use project::{
    emit_multi_file_project, module_name_from_rel_path, parse_multi_file_project,
    rel_path_for_module,
};

use dendri_ast::{CommentEncoding, CommentStyle};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, CommentPlacement, FrontendOutput, FrontendResult,
    LanguageCapabilities, LanguageFrontend, LanguageId, Paradigm, RenderedComment,
    matches_comment_with_caps, render_comment_for_language,
};

/// 100% pure-Rust MicroPython frontend (`LanguageId::Micropython`, `Paradigm::Textual`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicropythonFrontend {
    comment_encoding: CommentEncoding,
}

impl Default for MicropythonFrontend {
    fn default() -> Self {
        Self::new()
    }
}

impl MicropythonFrontend {
    /// Creates a MicroPython frontend with UTF-8 passthrough comment encoding.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            comment_encoding: CommentEncoding::Utf8Passthrough,
        }
    }

    /// Creates a MicroPython frontend with an explicit [`CommentEncoding`].
    #[must_use]
    pub const fn with_encoding(comment_encoding: CommentEncoding) -> Self {
        Self { comment_encoding }
    }
}

impl LanguageFrontend for MicropythonFrontend {
    fn id(&self) -> LanguageId {
        LanguageId::Micropython
    }

    fn paradigm(&self) -> Paradigm {
        Paradigm::Textual
    }

    fn parse(&self, src: &str, ctx: &BoardContext) -> FrontendResult<BoardProgramBundle> {
        parser::parse_micropython(src, ctx)
    }

    fn emit(&self, bundle: &BoardProgramBundle, ctx: &BoardContext) -> FrontendResult<String> {
        let mut eff = ctx.clone();
        if self.comment_encoding != CommentEncoding::Utf8Passthrough
            && eff.comment_encoding == CommentEncoding::Utf8Passthrough
        {
            eff.comment_encoding = self.comment_encoding;
        }
        let (code, diags) = emitter::emit_micropython(bundle, &eff)?;
        Ok(FrontendOutput::with_diagnostics(code, diags))
    }

    fn render_comment(
        &self,
        text: &str,
        style: CommentStyle,
        placement: CommentPlacement,
        ctx: &BoardContext,
    ) -> RenderedComment {
        render_comment_for_language(LanguageId::Micropython, text, style, placement, ctx)
    }

    fn matches_comment(&self, rendered: &str, stored_text: &str) -> bool {
        matches_comment_with_caps(
            LanguageId::Micropython,
            &self.capabilities(),
            rendered,
            stored_text,
        )
    }

    fn capabilities(&self) -> LanguageCapabilities {
        LanguageCapabilities::micropython(self.comment_encoding)
    }
}
