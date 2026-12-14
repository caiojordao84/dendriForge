//! Native ST bank views, ASL persistence, and PLC scan trace contracts.
#[path = "support/st_traces.rs"]
mod st_traces;
use st_traces::*;
use dendri_ast::{AuthoringLanguage, ExecutionKind, PouBody};
use dendri_frontend_core::{BoardContext, BoardProgramBundle, LanguageFrontend};
use dendri_lang_ladder::LadderFrontend;
use dendri_lang_sfc::SfcFrontend;
use dendri_lang_st::StFrontend;
use std::path::Path;

fn verify_st_case_views(
    case: &Path,
    board_id: &str,
    stem: &str,
    mut check: impl FnMut(&BoardProgramBundle, AuthoringLanguage, &str),
) {
    let ctx = BoardContext::plc_1200_open_1214(board_id);
    let st = StFrontend::new();
    let ladder = LadderFrontend::new();
    let sfc = SfcFrontend::new();
    for (frontend, path) in [
        (&st as &dyn LanguageFrontend, format!("st/{stem}.st")),
        (&ladder, format!("ld/{stem}.ladder")),
        (&sfc, format!("sfc/{stem}.sfc")),
    ] {
        let source = std::fs::read_to_string(case.join(&path)).unwrap();
        let bundle = frontend.parse(&source, &ctx).unwrap().value;
        let main = bundle
            .program
            .pous
            .iter()
            .find(|pou| pou.name == "OB_MAIN")
            .unwrap();
        let lang = frontend.id().to_authoring_language();
        assert!(
            matches!(
                (lang, &main.body),
                (AuthoringLanguage::St, PouBody::Statements(_))
                    | (AuthoringLanguage::Ladder, PouBody::Network(_))
                    | (AuthoringLanguage::Sfc, PouBody::Chart(_))
            ),
            "{path}: lost native structure"
        );
        check(&bundle, lang, &path);
    }
}

#[test]
fn st_001_andon_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-001");
    let ctx = BoardContext::plc_1200_open_1214("andon");
    let st = StFrontend::new();
    verify_st_case_views(&case, "andon", "andon", |bundle, lang, path| {
        assert_st_001_andon_trace(&bundle, lang, path);

        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(&bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_001_andon_trace(&parsed, AuthoringLanguage::St, "LD -> ST");
        }
    });
}

#[test]
fn st_001_andon_sfc_projected_as_st_preserves_step_state_on_vm() {
    let ctx = BoardContext::plc_1200_open_1214("andon");
    let st = StFrontend::new();
    let source =
        std::fs::read_to_string(repo_root().join("docs/scripts/st/ST-001/sfc/andon.sfc")).unwrap();
    let chart = SfcFrontend::new().parse(&source, &ctx).unwrap().value;
    let generated = st.emit(&chart, &ctx).unwrap().value;
    let parsed = st.parse(&generated, &ctx).unwrap().value;
    assert_st_001_andon_trace(&parsed, AuthoringLanguage::St, "SFC -> ST");
}

#[test]
fn st_002_encoder_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-002");
    verify_st_case_views(&case, "encoder", "encoder", assert_st_002_encoder_trace);
}

#[test]
fn st_004_star_delta_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-004");
    let ctx = BoardContext::plc_1200_open_1214("star_delta");
    let st = StFrontend::new();
    verify_st_case_views(&case, "star_delta", "star-delta", |bundle, lang, path| {
        assert_st_004_star_delta_trace(bundle, lang, path);

        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_004_star_delta_trace(&parsed, AuthoringLanguage::St, "LD -> ST");
        }
    });
}

#[test]
fn st_015_pneumatic_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-015");
    let ctx = BoardContext::plc_1200_open_1214("pneumatic");
    let st = StFrontend::new();
    verify_st_case_views(&case, "pneumatic", "pneumatic", |bundle, lang, path| {
        assert_st_015_pneumatic_trace(bundle, lang, path);

        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_015_pneumatic_trace(&parsed, AuthoringLanguage::St, "LD -> ST");
        }
    });
}

#[test]
fn st_015_pneumatic_enum_probe_validates_on_asl() {
    let ctx = BoardContext::plc_1200_open_1214("pneumatic_probe");
    let source =
        std::fs::read_to_string(repo_root().join("docs/scripts/st/ST-015/st/probe_enum.st"))
            .unwrap();
    let bundle = StFrontend::new().parse(&source, &ctx).unwrap().value;
    let project = wrap_board(
        "pneumatic_probe",
        "plc-1200-open-1214",
        AuthoringLanguage::St,
        ExecutionKind::PlcScan,
        Some(10_000),
        &bundle,
    );
    assert_valid(&project, "ST-015/st/probe_enum.st");
}

#[test]
fn st_005_latch_counter_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-005");
    let ctx = BoardContext::plc_1200_open_1214("latch_counter");
    let st = StFrontend::new();
    verify_st_case_views(&case, "latch_counter", "latch-counter", |bundle, lang, path| {
        assert_st_005_latch_counter_trace(bundle, lang, path);

        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_005_latch_counter_trace(&parsed, AuthoringLanguage::St, "LD -> ST");
        }
    });
}

#[test]
fn st_007_dock_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-007");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("dock");
    let st = StFrontend::new();
    verify_st_case_views(&case, "dock", "dock", |bundle, lang, path| {
        assert_st_007_dock_trace(bundle, lang, path, &trace);
        if matches!(lang, AuthoringLanguage::St | AuthoringLanguage::Ladder) {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            let projection = format!("{path} -> ST");
            assert_st_007_dock_trace(&parsed, AuthoringLanguage::St, &projection, &trace);
        } else if lang == AuthoringLanguage::Sfc {
            // Neither grant may depend on the chart engine's tie-breaking order.
            let mut reversed = bundle.clone();
            let main = reversed
                .program
                .pous
                .iter_mut()
                .find(|pou| pou.name == "OB_MAIN")
                .unwrap();
            let PouBody::Chart(chart) = &mut main.body else {
                unreachable!()
            };
            chart.transitions.reverse();
            assert_st_007_dock_trace(&reversed, lang, "SFC reversed", &trace);
        }
    });
}

#[test]
fn st_003_analog_scale_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-003");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("analog_scale");
    let st = StFrontend::new();
    verify_st_case_views(&case, "analog_scale", "analog-scale", |bundle, lang, path| {
        assert_st_003_analog_scale_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_003_analog_scale_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_006_seven_seg_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-006");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("seven_seg");
    let st = StFrontend::new();
    verify_st_case_views(&case, "seven_seg", "seven-seg", |bundle, lang, path| {
        assert_st_006_seven_seg_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_006_seven_seg_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_008_led_matrix_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-008");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("led_matrix");
    let st = StFrontend::new();
    verify_st_case_views(&case, "led_matrix", "led-matrix", |bundle, lang, path| {
        assert_st_008_led_matrix_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_008_led_matrix_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_011_cold_room_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-011");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("cold_room");
    let st = StFrontend::new();
    verify_st_case_views(&case, "cold_room", "cold-room", |bundle, lang, path| {
        assert_st_011_cold_room_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_011_cold_room_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_012_conveyor_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-012");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("conveyor");
    let st = StFrontend::new();
    verify_st_case_views(&case, "conveyor", "conveyor", |bundle, lang, path| {
        assert_st_012_conveyor_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_012_conveyor_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_009_label_printer_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-009");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("label_printer");
    let st = StFrontend::new();
    verify_st_case_views(&case, "label_printer", "label-printer", |bundle, lang, path| {
        assert_st_009_label_printer_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_009_label_printer_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_010_recipe_pages_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-010");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("recipe_pages");
    let st = StFrontend::new();
    verify_st_case_views(&case, "recipe_pages", "recipe-pages", |bundle, lang, path| {
        assert_st_010_recipe_pages_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_010_recipe_pages_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_016_vfd_modbus_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-016");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("vfd_modbus");
    let st = StFrontend::new();
    verify_st_case_views(&case, "vfd_modbus", "vfd-modbus", |bundle, lang, path| {
        assert_st_016_vfd_modbus_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_016_vfd_modbus_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_017_level_control_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-017");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("level_control");
    let st = StFrontend::new();
    verify_st_case_views(&case, "level_control", "level-control", |bundle, lang, path| {
        assert_st_017_level_control_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_017_level_control_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_013_greenhouse_sched_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-013");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("greenhouse_sched");
    let st = StFrontend::new();
    verify_st_case_views(&case, "greenhouse_sched", "greenhouse-sched", |bundle, lang, path| {
        assert_st_013_greenhouse_sched_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_013_greenhouse_sched_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_014_bottling_line_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-014");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("bottling_line");
    let st = StFrontend::new();
    verify_st_case_views(&case, "bottling_line", "bottling-line", |bundle, lang, path| {
        assert_st_014_bottling_line_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_014_bottling_line_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_020_hydraulic_node_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-020");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("hydraulic_node");
    let st = StFrontend::new();
    verify_st_case_views(&case, "hydraulic_node", "hydraulic-node", |bundle, lang, path| {
        assert_st_020_hydraulic_node_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_020_hydraulic_node_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_021_http_telemetry_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-021");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("http_telemetry");
    let st = StFrontend::new();
    verify_st_case_views(&case, "http_telemetry", "http-telemetry", |bundle, lang, path| {
        assert_st_021_http_telemetry_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_021_http_telemetry_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_018_modbus_tcp_cell_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-018");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("modbus_tcp_cell");
    let st = StFrontend::new();
    verify_st_case_views(&case, "modbus_tcp_cell", "modbus-tcp-cell", |bundle, lang, path| {
        assert_st_018_modbus_tcp_cell_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_018_modbus_tcp_cell_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_019_freight_elevator_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-019");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("freight_elevator");
    let st = StFrontend::new();
    verify_st_case_views(&case, "freight_elevator", "freight-elevator", |bundle, lang, path| {
        assert_st_019_freight_elevator_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_019_freight_elevator_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_024_ultrasonic_anticollision_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-024");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("ultrasonic_anticollision");
    let st = StFrontend::new();
    verify_st_case_views(
        &case,
        "ultrasonic_anticollision",
        "ultrasonic-anticollision",
        |bundle, lang, path| {
            assert_st_024_ultrasonic_anticollision_trace(bundle, lang, path, &trace);
            if lang == AuthoringLanguage::Ladder {
                let generated = st.emit(bundle, &ctx).unwrap().value;
                let parsed = st.parse(&generated, &ctx).unwrap().value;
                assert_st_024_ultrasonic_anticollision_trace(
                    &parsed,
                    AuthoringLanguage::St,
                    "LD -> ST",
                    &trace,
                );
            }
        },
    );
}

#[test]
fn st_025_vision_inspection_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-025");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("vision_inspection");
    let st = StFrontend::new();
    verify_st_case_views(&case, "vision_inspection", "vision-inspection", |bundle, lang, path| {
        assert_st_025_vision_inspection_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_025_vision_inspection_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_026_chemical_dosing_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-026");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("chemical_dosing");
    let st = StFrontend::new();
    verify_st_case_views(&case, "chemical_dosing", "chemical-dosing", |bundle, lang, path| {
        assert_st_026_chemical_dosing_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_026_chemical_dosing_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_027_multi_profile_drive_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-027");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("multi_profile_drive");
    let st = StFrontend::new();
    verify_st_case_views(&case, "multi_profile_drive", "multi-profile-drive", |bundle, lang, path| {
        assert_st_027_multi_profile_drive_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_027_multi_profile_drive_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_022_tinyml_inference_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-022");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("tinyml_inference");
    let st = StFrontend::new();
    verify_st_case_views(&case, "tinyml_inference", "tinyml-inference", |bundle, lang, path| {
        assert_st_022_tinyml_inference_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_022_tinyml_inference_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

#[test]
fn st_023_rs232_console_native_views_match_trace_after_toml_reopen() {
    let case = repo_root().join("docs/scripts/st/ST-023");
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    let ctx = BoardContext::plc_1200_open_1214("rs232_console");
    let st = StFrontend::new();
    verify_st_case_views(&case, "rs232_console", "rs232-console", |bundle, lang, path| {
        assert_st_023_rs232_console_trace(bundle, lang, path, &trace);
        if lang == AuthoringLanguage::Ladder {
            let generated = st.emit(bundle, &ctx).unwrap().value;
            let parsed = st.parse(&generated, &ctx).unwrap().value;
            assert_st_023_rs232_console_trace(&parsed, AuthoringLanguage::St, "LD -> ST", &trace);
        }
    });
}

