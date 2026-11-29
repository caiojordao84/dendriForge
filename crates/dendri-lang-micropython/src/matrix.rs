//! Conformance-evidenced feature-matrix rows for `dendri-lang-micropython` (`04` §2).

use dendri_frontend_core::{FeatureMatrixEntry, FeatureSupport, LanguageId};

/// Returns all conformance-verified feature-matrix rows for `dendri-lang-micropython`.
#[must_use]
pub fn feature_matrix_entries() -> Vec<FeatureMatrixEntry> {
    let row = |category: &str,
               feature: &str,
               support: FeatureSupport,
               evidence_test: &str,
               notes: &str| FeatureMatrixEntry {
        category: category.to_owned(),
        feature: feature.to_owned(),
        language: LanguageId::Micropython,
        support,
        evidence_test: evidence_test.to_owned(),
        notes: notes.to_owned(),
    };

    vec![
        row(
            "POUs & Organization Blocks",
            "OB_STARTUP / OB_MAIN / OB_HW_INT & typed FC / FB POUs",
            FeatureSupport::Full,
            "mpy_roundtrip_esp32_and_pico_machine_io",
            "setup() <-> OB_STARTUP, loop() <-> OB_MAIN, pin.irq() <-> OB_HW_INT, typed def <-> FC",
        ),
        row(
            "Hardware & I/O",
            "Board I/O Tag Table binding (zero banned magic comments, ADR-020)",
            FeatureSupport::Full,
            "mpy_roundtrip_esp32_and_pico_machine_io",
            "machine.Pin / ADC / PWM reconciled cleanly against ESP32 & RP2040 board ports",
        ),
        row(
            "Structured Statements & Types",
            "Control flow (if/for/while/switch/case), expressions, fixed-width types, arrays, structs & enums",
            FeatureSupport::Full,
            "mpy_control_flow_types_and_expressions_roundtrip",
            "if/elif/else, while, for range(start, stop, step), break/continue, @dataclass, IntEnum, list[T]",
        ),
        row(
            "Numeric Contract",
            "Cross-platform reduced-rational ADC scaling (never emits M=10^9)",
            FeatureSupport::Full,
            "mpy_numeric_contract_read_u16_duty_u16_and_reduced_rational",
            "ADC.read_u16() / PWM.duty_u16() & ReducedRationalPlan::emit_micropython (zero M leakage)",
        ),
        row(
            "OOP (asl-oop@1)",
            "FB METHOD (PUBLIC/PRIVATE/PROTECTED), THIS, INTERFACE/EXTENDS, IMPLEMENTS",
            FeatureSupport::Full,
            "mpy_asl_oop_v1_classes_protocols_and_vm_execution",
            "class IFace(Protocol) <-> INTERFACE, class Motor(IFace) <-> FB + IMPLEMENTS + METHOD (self <-> THIS)",
        ),
        row(
            "Comments (ADR-027)",
            "C1-C5 verbatim conservation & hostile corpus (C3)",
            FeatureSupport::Full,
            "mpy_hostile_comment_corpus_c1_through_c5",
            "Verbatim # line comments, C3 hostile corpus, Trojan-Source bidi escaping, C4 idempotence",
        ),
        row(
            "Foreign & Packs",
            "Three-level Foreign (F0) & cross-language export guard",
            FeatureSupport::ForeignF0,
            "mpy_three_level_foreign_and_export_guard",
            "Unsupported imports/decorators/statements preserved verbatim as Foreign(F0); cross-lang gated",
        ),
        row(
            "Ladder (IEC 61131-3 LD)",
            "Derived projection (Network -> materialized power-flow ASL / ST / C++)",
            FeatureSupport::Full,
            "mpy_derived_projection_from_ladder_and_grafcet",
            "Projects PouBody::Network and PouBody::Chart cleanly into executable MicroPython",
        ),
        row(
            "Conformance",
            "LOSSLESS_ASL round-trip (proptest)",
            FeatureSupport::Full,
            "mpy_proptest_lossless_asl_roundtrip",
            "Randomized parse(emit(M)) == M structural identity on ESP32 & Pico targets",
        ),
        row(
            "Conformance",
            "Negative fixtures for every frozen ErrorCode",
            FeatureSupport::Full,
            "mpy_negative_fixtures_cover_all_error_codes",
            "Genuine negative fixture with exact byte span for every produced MicroPython ErrorCode",
        ),
    ]
}
