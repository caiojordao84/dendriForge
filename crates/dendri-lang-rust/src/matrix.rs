//! Conformance-evidenced feature-matrix rows for `dendri-lang-rust` (`04` §2, Wave 3).

use dendri_frontend_core::{FeatureMatrixEntry, FeatureSupport, LanguageId};

/// Returns all conformance-verified feature-matrix rows for `dendri-lang-rust`.
#[must_use]
pub fn feature_matrix_entries() -> Vec<FeatureMatrixEntry> {
    let row = |category: &str,
               feature: &str,
               support: FeatureSupport,
               evidence_test: &str,
               notes: &str| FeatureMatrixEntry {
        category: category.to_owned(),
        feature: feature.to_owned(),
        language: LanguageId::Rust,
        support,
        evidence_test: evidence_test.to_owned(),
        notes: notes.to_owned(),
    };

    vec![
        row(
            "POUs & Organization Blocks",
            "OB_STARTUP / OB_MAIN / OB_HW_INT & typed FC / FB POUs",
            FeatureSupport::Full,
            "rust_roundtrip_esp32_and_pico_hal_io",
            "Program::setup/loop_tick <-> OB_STARTUP/OB_MAIN, #[irq] <-> OB_HW_INT, pub fn <-> FC (zero unsafe)",
        ),
        row(
            "Hardware & I/O",
            "Board I/O Tag Table binding (zero banned magic comments, ADR-020)",
            FeatureSupport::Full,
            "rust_roundtrip_esp32_and_pico_hal_io",
            "PinOut / PinIn / AdcPin / PwmPin reconciled from dendri_hal::prelude::* constructors",
        ),
        row(
            "Structured Statements & Types",
            "Control flow (if/for/while/switch/case), expressions, fixed-width types, arrays, structs & enums",
            FeatureSupport::Full,
            "rust_control_flow_types_and_expressions_roundtrip",
            "if/else if/else, while, for i in a..b / a..=b, match, struct, enum, fixed-size [T; N]",
        ),
        row(
            "Numeric Contract",
            "Cross-platform reduced-rational ADC scaling (never emits M=10^9)",
            FeatureSupport::Full,
            "rust_numeric_contract_and_reduced_rational",
            "AdcPin::read_code / PwmPin::write_duty_code & ReducedRationalPlan::emit_rust (zero M leakage)",
        ),
        row(
            "OOP (asl-oop@1)",
            "FB METHOD (PUBLIC/PRIVATE/PROTECTED), THIS, INTERFACE/EXTENDS, IMPLEMENTS",
            FeatureSupport::Full,
            "rust_asl_oop_v1_traits_impls_and_vm_execution",
            "trait <-> INTERFACE, struct + impl Trait for Fb <-> FB + IMPLEMENTS + METHOD (&mut self <-> THIS)",
        ),
        row(
            "Comments (ADR-027)",
            "C1-C5 verbatim conservation & hostile corpus (C3)",
            FeatureSupport::Full,
            "rust_hostile_comment_corpus_c1_through_c5",
            "Verbatim //, ///, //!, nested /* ... */, C3 hostile corpus, bidi escape, C4 idempotence",
        ),
        row(
            "Foreign & Packs",
            "Three-level Foreign (F0) & cross-language export guard",
            FeatureSupport::ForeignF0,
            "rust_three_level_foreign_and_export_guard",
            "Unsupported Rust items/statements/macros preserved verbatim as Foreign(F0); cross-lang gated",
        ),
        row(
            "Ladder (IEC 61131-3 LD)",
            "Derived projection (Network -> materialized power-flow ASL / ST / C++)",
            FeatureSupport::Full,
            "rust_derived_projection_from_ladder_and_grafcet",
            "Projects PouBody::Network and PouBody::Chart cleanly into zero-unsafe Edition 2024 Rust",
        ),
        row(
            "Conformance",
            "LOSSLESS_ASL round-trip (proptest)",
            FeatureSupport::Full,
            "rust_proptest_lossless_asl_roundtrip",
            "Randomized parse(emit(M)) == M structural identity on ESP32 & Pico targets",
        ),
        row(
            "Conformance",
            "Negative fixtures for every frozen ErrorCode",
            FeatureSupport::Full,
            "rust_negative_fixtures_cover_all_error_codes",
            "Genuine negative fixture with exact byte span for every produced Rust ErrorCode",
        ),
    ]
}
