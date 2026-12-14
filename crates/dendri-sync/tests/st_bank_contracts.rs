//! Native ST bank views, ASL persistence, and PLC scan trace contracts.

use dendri_ast::{
    AuthoringLanguage, Board, BoardLayout, ExecutionKind, PouBody, Project, ProjectMeta,
    StorageScope,
};
use dendri_frontend_core::{
    collect_foreign_sites, BoardContext, BoardProgramBundle, LanguageFrontend,
};
use dendri_lang_ladder::LadderFrontend;
use dendri_lang_sfc::SfcFrontend;
use dendri_lang_st::StFrontend;
use dendri_span::Span;
use dendri_validate::{validate_project, MemoryProfileCatalog, ValidateOptions};
use dendri_vm::{BoardVm, MemoryBoardIo, Value, VmConfig};
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn wrap_board(
    board_id: &str,
    profile: &str,
    lang: AuthoringLanguage,
    execution: ExecutionKind,
    scan_period_us: Option<u64>,
    bundle: &BoardProgramBundle,
) -> Project {
    Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: vec!["asl-core@1".to_owned()],
            name: format!("Contract_{board_id}"),
            author: String::new(),
            description: String::new(),
        },
        libraries: Vec::new(),
        packs: Vec::new(),
        comments: Vec::new(),
        boards: vec![Board {
            id: board_id.to_owned(),
            profile: profile.to_owned(),
            authoring_language: lang,
            execution,
            scan_period_us,
            layout: BoardLayout::default(),
            program: bundle.program.clone(),
            comments: bundle.comments.clone(),
            assumptions: bundle.assumptions.clone(),
            presentation: bundle.presentation.clone(),
            span: Span::default(),
        }],
        components: Vec::new(),
        wires: Vec::new(),
    }
}

fn assert_valid(project: &Project, label: &str) {
    let bag = validate_project(
        project,
        &MemoryProfileCatalog::builtin_reference(),
        &ValidateOptions::default(),
    );
    assert!(!bag.has_errors(), "{label}: validation errors: {bag:#?}");
}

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

fn assert_st_001_andon_trace(bundle: &BoardProgramBundle, lang: AuthoringLanguage, label: &str) {
    let trace =
        std::fs::read_to_string(repo_root().join("docs/scripts/st/ST-001/trace.csv")).unwrap();
    assert!(collect_foreign_sites(&bundle.program).is_empty(), "{label}");
    let project = wrap_board(
        "andon",
        "plc-1200-open-1214",
        lang,
        ExecutionKind::PlcScan,
        Some(10_000),
        bundle,
    );
    let encoded = dendri_project::to_toml_string(&project).unwrap();
    let reopened = dendri_project::load_project_str(&encoded, None).unwrap();
    assert_eq!(encoded, dendri_project::to_toml_string(&reopened).unwrap());
    assert_valid(&reopened, label);

    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    let mut previous_time = 0;
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [scenario, now, request, active_high, on, off, lamp, level] = columns.as_slice() else {
            panic!("Invalid trace row: {line}");
        };
        let now: u64 = now.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_time = now;
        }
        for (name, value) in [
            ("AlarmRequest", Value::Bool(*request == "1")),
            ("ActiveHigh", Value::Bool(*active_high == "1")),
            ("Now", Value::TimeUs(now.try_into().unwrap())),
            ("OnTime", Value::TimeUs(on.parse().unwrap())),
            ("OffTime", Value::TimeUs(off.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(now - previous_time, &mut io).unwrap();
        for (name, expected) in [("LampOn", *lamp), ("LampLevel", *level)] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected == "1")),
                "{label}: {name} at {scenario}/{now} us",
            );
        }
        previous_time = now;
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
#[ignore = "the ST re-import loses local SFC step state between VM scans"]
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
    let trace = std::fs::read_to_string(case.join("trace.csv")).unwrap();
    verify_st_case_views(&case, "encoder", "encoder", |bundle, lang, path| {
        let project = wrap_board(
            "encoder",
            "plc-1200-open-1214",
            lang,
            ExecutionKind::PlcScan,
            Some(10_000),
            bundle,
        );
        let encoded = dendri_project::to_toml_string(&project).unwrap();
        let reopened = dendri_project::load_project_str(&encoded, None).unwrap();
        assert_eq!(encoded, dendri_project::to_toml_string(&reopened).unwrap());
        assert_valid(&reopened, path);
        assert!(collect_foreign_sites(&reopened.boards[0].program).is_empty());

        let mut io = MemoryBoardIo::default();
        let mut vm = BoardVm::new(&reopened.boards[0], VmConfig::default()).unwrap();
        let mut previous_case = "";
        for line in trace.lines().skip(1) {
            let columns: Vec<_> = line.split(',').collect();
            let [scenario, scan, a, b, load, preset, publish, position, status, ready, octets @ ..] =
                columns.as_slice()
            else {
                panic!("Invalid trace row: {line}");
            };
            assert_eq!(octets.len(), 6, "{line}");
            if *scenario != previous_case {
                io = MemoryBoardIo::default();
                vm = BoardVm::new(&reopened.boards[0], VmConfig::default()).unwrap();
                vm.boot(&mut io).unwrap();
                previous_case = scenario;
            }
            for (name, value) in [
                ("ChannelA", Value::Bool(*a == "1")),
                ("ChannelB", Value::Bool(*b == "1")),
                ("LoadPosition", Value::Bool(*load == "1")),
                ("Preset", Value::Dint(preset.parse().unwrap())),
                ("Publish", Value::Bool(*publish == "1")),
            ] {
                assert!(vm.set_global(name, value), "{path}: missing {name}");
            }
            vm.run_plc_scan(10_000, &mut io).unwrap();
            let header = [
                ("Position", Value::Dint(position.parse().unwrap())),
                ("Status", Value::Uint(status.parse().unwrap())),
                ("FrameReady", Value::Bool(*ready == "1")),
            ];
            let bytes = ["Tx0", "Tx1", "Tx2", "Tx3", "Tx4", "Tx5"]
                .into_iter()
                .zip(octets)
                .map(|(name, byte)| (name, Value::Byte(u8::from_str_radix(byte, 16).unwrap())));
            for (name, value) in header.into_iter().chain(bytes) {
                assert_eq!(
                    vm.get_global(name),
                    Some(&value),
                    "{path}: {name} at {scenario}/{scan}",
                );
            }
        }
    });
}

fn assert_st_004_star_delta_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
) {
    let trace =
        std::fs::read_to_string(repo_root().join("docs/scripts/st/ST-004/trace.csv")).unwrap();
    assert!(collect_foreign_sites(&bundle.program).is_empty(), "{label}");
    let project = wrap_board(
        "star_delta",
        "plc-1200-open-1214",
        lang,
        ExecutionKind::PlcScan,
        Some(10_000),
        bundle,
    );
    let encoded = dendri_project::to_toml_string(&project).unwrap();
    let reopened = dendri_project::load_project_str(&encoded, None).unwrap();
    assert_eq!(encoded, dendri_project::to_toml_string(&reopened).unwrap());
    assert_valid(&reopened, label);

    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    let mut previous_time = 0u64;
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            now,
            start_cmd,
            emergency_ok,
            horn_us,
            star_us,
            dead_us,
            fan_us,
            main,
            star,
            delta,
            horn,
            fan,
            horn_et,
            star_et,
            delta_et,
            fan_et,
        ] = columns.as_slice()
        else {
            panic!("Invalid trace row: {line}");
        };
        let now: u64 = now.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_time = now;
        }
        for (name, value) in [
            ("StartCmd", Value::Bool(*start_cmd == "1")),
            ("EmergencyOk", Value::Bool(*emergency_ok == "1")),
            ("HornTime", Value::TimeUs(horn_us.parse().unwrap())),
            ("StarTime", Value::TimeUs(star_us.parse().unwrap())),
            ("DeadTime", Value::TimeUs(dead_us.parse().unwrap())),
            ("FanTime", Value::TimeUs(fan_us.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(now - previous_time, &mut io).unwrap();
        for (name, expected) in [
            ("MainContactor", *main == "1"),
            ("StarContactor", *star == "1"),
            ("DeltaContactor", *delta == "1"),
            ("WarningHorn", *horn == "1"),
            ("CoolingFan", *fan == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{now} us",
            );
        }
        for (name, expected) in [
            ("HornElapsed", *horn_et),
            ("StarElapsed", *star_et),
            ("DeltaElapsed", *delta_et),
            ("FanElapsed", *fan_et),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::TimeUs(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{now} us",
            );
        }
        previous_time = now;
    }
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

fn assert_st_015_pneumatic_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
) {
    let trace =
        std::fs::read_to_string(repo_root().join("docs/scripts/st/ST-015/trace.csv")).unwrap();
    assert!(collect_foreign_sites(&bundle.program).is_empty(), "{label}");
    let project = wrap_board(
        "pneumatic",
        "plc-1200-open-1214",
        lang,
        ExecutionKind::PlcScan,
        Some(10_000),
        bundle,
    );
    let encoded = dendri_project::to_toml_string(&project).unwrap();
    let reopened = dendri_project::load_project_str(&encoded, None).unwrap();
    assert_eq!(encoded, dendri_project::to_toml_string(&reopened).unwrap());
    assert_valid(&reopened, label);

    for retained in ["ActiveRecipe", "RetainedCycles", "LastFault"] {
        let decl = reopened.boards[0]
            .program
            .data
            .iter()
            .find(|d| d.name == retained)
            .unwrap_or_else(|| panic!("{label}: missing {retained}"));
        assert_eq!(decl.scope, StorageScope::Retain, "{label}: {retained}");
    }

    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    let mut previous_time = 0u64;
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            now,
            a0,
            a1,
            b0,
            b1,
            start_pb,
            stop_pb,
            emg_ok,
            reset_pb,
            recipe_sel,
            timeout_us,
            phase,
            fault,
            last_fault,
            active_recipe,
            cycles,
            va_ext,
            va_ret,
            vb_ext,
            vb_ret,
            run_light,
            fault_light,
            timeout_light,
        ] = columns.as_slice()
        else {
            panic!("Invalid trace row: {line}");
        };
        let now: u64 = now.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_time = now;
        }
        for (name, value) in [
            ("SensorA0", Value::Bool(*a0 == "1")),
            ("SensorA1", Value::Bool(*a1 == "1")),
            ("SensorB0", Value::Bool(*b0 == "1")),
            ("SensorB1", Value::Bool(*b1 == "1")),
            ("StartPb", Value::Bool(*start_pb == "1")),
            ("StopPb", Value::Bool(*stop_pb == "1")),
            ("EmergencyOk", Value::Bool(*emg_ok == "1")),
            ("ResetPb", Value::Bool(*reset_pb == "1")),
            ("RecipeSelect", Value::Dint(recipe_sel.parse().unwrap())),
            ("Now", Value::TimeUs(now.try_into().unwrap())),
            ("MoveTimeout", Value::TimeUs(timeout_us.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(now - previous_time, &mut io).unwrap();
        for (name, expected) in [
            ("Phase", *phase),
            ("Fault", *fault),
            ("LastFault", *last_fault),
            ("ActiveRecipe", *active_recipe),
            ("RetainedCycles", *cycles),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{now} us",
            );
        }
        for (name, expected) in [
            ("ValveAExt", *va_ext),
            ("ValveARet", *va_ret),
            ("ValveBExt", *vb_ext),
            ("ValveBRet", *vb_ret),
            ("RunLight", *run_light),
            ("FaultLight", *fault_light),
            ("TimeoutLight", *timeout_light),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected == "1")),
                "{label}: {name} at {scenario}/{now} us",
            );
        }
        previous_time = now;
    }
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
#[ignore = "dendri-validate and dendri-vm do not resolve TypeDecl::Enum variants yet"]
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

fn assert_st_005_latch_counter_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
) {
    let trace =
        std::fs::read_to_string(repo_root().join("docs/scripts/st/ST-005/trace.csv")).unwrap();
    assert!(collect_foreign_sites(&bundle.program).is_empty(), "{label}");
    let project = wrap_board(
        "latch_counter",
        "plc-1200-open-1214",
        lang,
        ExecutionKind::PlcScan,
        Some(10_000),
        bundle,
    );
    let encoded = dendri_project::to_toml_string(&project).unwrap();
    let reopened = dendri_project::load_project_str(&encoded, None).unwrap();
    assert_eq!(encoded, dendri_project::to_toml_string(&reopened).unwrap());
    assert_valid(&reopened, label);

    for retained in ["RetainedTotal", "ReleaseCount"] {
        let decl = reopened.boards[0]
            .program
            .data
            .iter()
            .find(|d| d.name == retained)
            .unwrap_or_else(|| panic!("{label}: missing {retained}"));
        assert_eq!(decl.scope, StorageScope::Retain, "{label}: {retained}");
    }

    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            start_btn,
            stop_btn,
            alarm_trip,
            alarm_ack,
            part_sensor,
            count_reset,
            batch_limit,
            alarm_active,
            motor_run,
            count_pulse,
            release_pulse,
            batch_reached,
            batch_count,
            retained_total,
            release_count,
        ] = columns.as_slice()
        else {
            panic!("Invalid trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("StartBtn", Value::Bool(*start_btn == "1")),
            ("StopBtn", Value::Bool(*stop_btn == "1")),
            ("AlarmTrip", Value::Bool(*alarm_trip == "1")),
            ("AlarmAck", Value::Bool(*alarm_ack == "1")),
            ("PartSensor", Value::Bool(*part_sensor == "1")),
            ("CountReset", Value::Bool(*count_reset == "1")),
            ("BatchLimit", Value::Dint(batch_limit.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("AlarmActive", *alarm_active == "1"),
            ("MotorRun", *motor_run == "1"),
            ("CountPulse", *count_pulse == "1"),
            ("ReleasePulse", *release_pulse == "1"),
            ("BatchReached", *batch_reached == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("BatchCount", *batch_count),
            ("RetainedTotal", *retained_total),
            ("ReleaseCount", *release_count),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }

    // Simulate warm restart: volatile outputs and batch counter reset while RETAIN values persist.
    let saved_total = vm.get_global("RetainedTotal").cloned().unwrap();
    let saved_rel = vm.get_global("ReleaseCount").cloned().unwrap();
    io = MemoryBoardIo::default();
    vm = BoardVm::new(board, VmConfig::default()).unwrap();
    vm.boot(&mut io).unwrap();
    assert!(vm.set_global("RetainedTotal", saved_total));
    assert!(vm.set_global("ReleaseCount", saved_rel));
    assert!(vm.set_global("StartBtn", Value::Bool(true)));
    assert!(vm.set_global("PartSensor", Value::Bool(true)));
    vm.run_plc_scan(10_000, &mut io).unwrap();
    assert_eq!(vm.get_global("MotorRun"), Some(&Value::Bool(true)));
    assert_eq!(vm.get_global("BatchCount"), Some(&Value::Dint(1)));
    assert_eq!(vm.get_global("RetainedTotal"), Some(&Value::Dint(4)));
    assert_eq!(vm.get_global("ReleaseCount"), Some(&Value::Dint(3)));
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

fn assert_st_007_dock_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let project = wrap_board(
        "dock",
        "plc-1200-open-1214",
        lang,
        ExecutionKind::PlcScan,
        Some(10_000),
        bundle,
    );
    let encoded = dendri_project::to_toml_string(&project).unwrap();
    let reopened = dendri_project::load_project_str(&encoded, None).unwrap();
    assert_eq!(encoded, dendri_project::to_toml_string(&reopened).unwrap());
    assert_valid(&reopened, label);

    let board = &reopened.boards[0];
    assert!(collect_foreign_sites(&board.program).is_empty(), "{label}");
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut io = MemoryBoardIo::default();
    let mut previous_case = "";
    let mut previous_time = 0u64;
    let mut scans = 0;
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            now,
            req_in,
            req_out,
            occupied,
            green_in,
            green_out,
            red_in,
            red_out,
            wait_in,
            wait_out,
            prefer_out,
            calls,
            start,
        ] = columns.as_slice()
        else {
            panic!("Invalid trace row: {line}");
        };
        let now: u64 = now.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_time = now;
        }
        for (name, value) in [
            ("Now", Value::TimeUs(now.try_into().unwrap())),
            ("ReqIn", Value::Bool(*req_in == "1")),
            ("ReqOut", Value::Bool(*req_out == "1")),
            ("Occupied", Value::Bool(*occupied == "1")),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(now - previous_time, &mut io).unwrap();
        for (name, value) in [
            ("InGreen", Value::Bool(*green_in == "1")),
            ("OutGreen", Value::Bool(*green_out == "1")),
            ("InRed", Value::Bool(*red_in == "1")),
            ("OutRed", Value::Bool(*red_out == "1")),
            ("WaitIn", Value::Bool(*wait_in == "1")),
            ("WaitOut", Value::Bool(*wait_out == "1")),
            ("PreferOut", Value::Bool(*prefer_out == "1")),
            ("GuardCalls", Value::Int(calls.parse().unwrap())),
            ("PhaseStart", Value::TimeUs(start.parse().unwrap())),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&value),
                "{label}: {name} at {scenario}/{now} us",
            );
        }
        assert!(*green_in != "1" || *green_out != "1", "{label}: {line}");
        previous_time = now;
        scans += 1;
    }
    assert!(scans > 0, "{label}: empty dock trace");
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

fn reopen_and_validate_board(
    board_id: &str,
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
) -> Project {
    assert!(collect_foreign_sites(&bundle.program).is_empty(), "{label}");
    let project = wrap_board(
        board_id,
        "plc-1200-open-1214",
        lang,
        ExecutionKind::PlcScan,
        Some(10_000),
        bundle,
    );
    let encoded = dendri_project::to_toml_string(&project).unwrap();
    let reopened = dendri_project::load_project_str(&encoded, None).unwrap();
    assert_eq!(encoded, dendri_project::to_toml_string(&reopened).unwrap());
    assert_valid(&reopened, label);
    reopened
}

fn assert_st_003_analog_scale_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("analog_scale", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            en,
            prof,
            raw_adc,
            out_en,
            under,
            over,
            mv,
            out_max,
            duty,
            num,
            den,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-003 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("Enable", Value::Bool(*en == "1")),
            ("Profile", Value::Dint(prof.parse().unwrap())),
            ("RawAdc", Value::Dint(raw_adc.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("OutputEnabled", *out_en == "1"),
            ("UnderRange", *under == "1"),
            ("OverRange", *over == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("VoltageMv", *mv),
            ("OutMax", *out_max),
            ("DutyOut", *duty),
            ("RatioNum", *num),
            ("RatioDen", *den),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_006_seven_seg_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("seven_seg", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    let mut previous_time = 0u64;
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            now,
            en,
            anode,
            val,
            dp,
            active_digit,
            glyph,
            seg_mask,
            sel_mask,
            hb,
            oor,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-006 trace row: {line}");
        };
        let now: u64 = now.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_time = now;
        }
        for (name, value) in [
            ("Now", Value::TimeUs(now.try_into().unwrap())),
            ("DisplayEnable", Value::Bool(*en == "1")),
            ("CommonAnode", Value::Bool(*anode == "1")),
            ("DisplayValue", Value::Dint(val.parse().unwrap())),
            ("DpDigit", Value::Dint(dp.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(now - previous_time, &mut io).unwrap();
        assert_eq!(
            vm.get_global("ActiveDigit"),
            Some(&Value::Dint(active_digit.parse().unwrap())),
            "{label}: ActiveDigit at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("CurrentGlyph"),
            Some(&Value::Dint(glyph.parse().unwrap())),
            "{label}: CurrentGlyph at {scenario}/{scan}",
        );
        let expected_sel = u8::from_str_radix(sel_mask, 16).unwrap();
        assert!(expected_sel.count_ones() <= 1, "{label}: one-hot violation");
        assert_eq!(
            vm.get_global("SegmentMask"),
            Some(&Value::Byte(u8::from_str_radix(seg_mask, 16).unwrap())),
            "{label}: SegmentMask at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("DigitSelectMask"),
            Some(&Value::Byte(expected_sel)),
            "{label}: DigitSelectMask at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("HeartbeatOn"),
            Some(&Value::Bool(*hb == "1")),
            "{label}: HeartbeatOn at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("OutOfRange"),
            Some(&Value::Bool(*oor == "1")),
            "{label}: OutOfRange at {scenario}/{scan}",
        );
        previous_time = now;
    }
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

fn assert_st_008_led_matrix_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("led_matrix", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    let mut previous_time = 0u64;
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            now,
            en,
            req,
            mode,
            spi_valid,
            active,
            row_idx,
            tx_addr,
            tx_mask,
            spi_word,
            invalid,
            frame_count,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-008 trace row: {line}");
        };
        let now: u64 = now.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_time = now;
        }
        for (name, value) in [
            ("Now", Value::TimeUs(now.try_into().unwrap())),
            ("Enable", Value::Bool(*en == "1")),
            ("RequestedDigit", Value::Dint(req.parse().unwrap())),
            ("RotateMode", Value::Dint(mode.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(now - previous_time, &mut io).unwrap();
        let addr_u8 = u8::from_str_radix(tx_addr, 16).unwrap();
        let mask_u8 = u8::from_str_radix(tx_mask, 16).unwrap();
        let word_u16 = u16::from_str_radix(spi_word, 16).unwrap();
        if *spi_valid == "1" {
            assert_eq!(word_u16, (u16::from(addr_u8) << 8) | u16::from(mask_u8));
        }
        for (name, value) in [
            ("SpiValid", Value::Bool(*spi_valid == "1")),
            ("ActiveDigit", Value::Dint(active.parse().unwrap())),
            ("RowIndex", Value::Dint(row_idx.parse().unwrap())),
            ("TxAddr", Value::Byte(addr_u8)),
            ("TxMask", Value::Byte(mask_u8)),
            ("SpiWord", Value::Word(word_u16)),
            ("InvalidDigit", Value::Bool(*invalid == "1")),
            ("FrameCount", Value::Dint(frame_count.parse().unwrap())),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&value),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        previous_time = now;
    }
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

fn assert_st_011_cold_room_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("cold_room", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    let mut previous_time = 0u64;
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            now,
            en,
            temp,
            rst,
            comp,
            fault,
            lockout,
            blocked,
            fcnt,
            off_et,
            run_et,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-011 trace row: {line}");
        };
        let now: u64 = now.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_time = now;
        }
        for (name, value) in [
            ("Enable", Value::Bool(*en == "1")),
            ("TempTenths", Value::Dint(temp.parse().unwrap())),
            ("FaultReset", Value::Bool(*rst == "1")),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(now - previous_time, &mut io).unwrap();
        for (name, expected) in [
            ("CompressorOn", *comp == "1"),
            ("SensorFault", *fault == "1"),
            ("RunLockout", *lockout == "1"),
            ("RestartBlocked", *blocked == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{now} us",
            );
        }
        assert_eq!(
            vm.get_global("FaultCount"),
            Some(&Value::Dint(fcnt.parse().unwrap())),
            "{label}: FaultCount at {scenario}/{now} us",
        );
        for (name, expected) in [("OffElapsed", *off_et), ("RunElapsed", *run_et)] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::TimeUs(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{now} us",
            );
        }
        previous_time = now;
    }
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

fn assert_st_012_conveyor_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("conveyor", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            start,
            stop,
            emerg,
            rst,
            ent,
            ex,
            target,
            state,
            m1,
            m2,
            grn,
            red,
            alm,
            parts,
            full,
            empty,
            done,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-012 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("StartPb", Value::Bool(*start == "1")),
            ("StopPb", Value::Bool(*stop == "1")),
            ("EmergencyOk", Value::Bool(*emerg == "1")),
            ("ResetPb", Value::Bool(*rst == "1")),
            ("EntrySensor", Value::Bool(*ent == "1")),
            ("ExitSensor", Value::Bool(*ex == "1")),
            ("BatchTarget", Value::Dint(target.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(20_000, &mut io).unwrap();
        for (name, expected) in [
            ("Motor1", *m1 == "1"),
            ("Motor2", *m2 == "1"),
            ("GreenLight", *grn == "1"),
            ("RedLight", *red == "1"),
            ("AlarmLight", *alm == "1"),
            ("BatchFull", *full == "1"),
            ("BeltEmpty", *empty == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("State", *state),
            ("ActiveParts", *parts),
            ("CompletedBatches", *done),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_009_label_printer_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("label_printer", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            send,
            dest,
            align,
            label_text,
            channel_val,
            sent,
            out_dest,
            truncated,
            payload_hex,
            byte_len,
            first_byte,
            last_byte,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-009 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("Send", Value::Bool(*send == "1")),
            ("Dest", Value::Dint(dest.parse().unwrap())),
            ("Align", Value::Dint(align.parse().unwrap())),
            (
                "LabelText",
                Value::String {
                    text: (*label_text).to_owned(),
                    max_len: 32,
                },
            ),
            ("ChannelVal", Value::Dint(channel_val.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        assert_eq!(
            vm.get_global("Sent"),
            Some(&Value::Bool(*sent == "1")),
            "{label}: Sent at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("OutDest"),
            Some(&Value::Dint(out_dest.parse().unwrap())),
            "{label}: OutDest at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("Truncated"),
            Some(&Value::Bool(*truncated == "1")),
            "{label}: Truncated at {scenario}/{scan}",
        );
        let Some(Value::String { text, .. }) = vm.get_global("Payload") else {
            panic!("{label}: missing String Payload at {scenario}/{scan}");
        };
        let actual_hex: String = text
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        assert_eq!(
            actual_hex, *payload_hex,
            "{label}: Payload at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("ByteLen"),
            Some(&Value::Dint(byte_len.parse().unwrap())),
            "{label}: ByteLen at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("FirstByte"),
            Some(&Value::Byte(first_byte.parse().unwrap())),
            "{label}: FirstByte at {scenario}/{scan}",
        );
        assert_eq!(
            vm.get_global("LastByte"),
            Some(&Value::Byte(last_byte.parse().unwrap())),
            "{label}: LastByte at {scenario}/{scan}",
        );
    }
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

fn assert_st_010_recipe_pages_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("recipe_pages", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            write_btn,
            page_index,
            byte_index,
            write_value,
            flush_btn,
            write_fail,
            clear_btn,
            cmd_issued,
            flushed_page,
            tx0,
            tx1,
            tx2,
            tx3,
            flush_busy,
            flush_err,
            dirty_mask,
            store_hex,
            header_active,
            header_last,
            header_pending,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-010 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("WriteBtn", Value::Bool(*write_btn == "1")),
            ("PageIndex", Value::Dint(page_index.parse().unwrap())),
            ("ByteIndex", Value::Dint(byte_index.parse().unwrap())),
            ("WriteValue", Value::Byte(write_value.parse().unwrap())),
            ("FlushBtn", Value::Bool(*flush_btn == "1")),
            ("WriteFail", Value::Bool(*write_fail == "1")),
            ("ClearBtn", Value::Bool(*clear_btn == "1")),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("CmdIssued", Value::Dint(cmd_issued.parse().unwrap())),
            ("FlushedPage", Value::Dint(flushed_page.parse().unwrap())),
            ("Tx0", Value::Byte(tx0.parse().unwrap())),
            ("Tx1", Value::Byte(tx1.parse().unwrap())),
            ("Tx2", Value::Byte(tx2.parse().unwrap())),
            ("Tx3", Value::Byte(tx3.parse().unwrap())),
            ("FlushBusy", Value::Bool(*flush_busy == "1")),
            ("FlushErr", Value::Bool(*flush_err == "1")),
            ("DirtyMask", Value::Byte(dirty_mask.parse().unwrap())),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&expected),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        let Some(Value::Array(items)) = vm.get_global("Store") else {
            panic!("{label}: missing Array Store at {scenario}/{scan}");
        };
        assert_eq!(items.len(), 8, "{label}: Store length at {scenario}/{scan}");
        let actual_store_hex: String = items
            .iter()
            .map(|item| match item {
                Value::Byte(b) => format!("{b:02X}"),
                other => panic!("{label}: non-Byte Store element {other:?}"),
            })
            .collect();
        assert_eq!(
            actual_store_hex, *store_hex,
            "{label}: Store at {scenario}/{scan}",
        );
        let Some(Value::Struct(fields)) = vm.get_global("Header") else {
            panic!("{label}: missing Struct Header at {scenario}/{scan}");
        };
        assert_eq!(
            fields.get("ActivePage"),
            Some(&Value::Dint(header_active.parse().unwrap())),
            "{label}: Header.ActivePage at {scenario}/{scan}",
        );
        assert_eq!(
            fields.get("LastVal"),
            Some(&Value::Byte(header_last.parse().unwrap())),
            "{label}: Header.LastVal at {scenario}/{scan}",
        );
        assert_eq!(
            fields.get("PendingDirty"),
            Some(&Value::Bool(*header_pending == "1")),
            "{label}: Header.PendingDirty at {scenario}/{scan}",
        );
    }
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

fn assert_st_016_vfd_modbus_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("vfd_modbus", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    let mut previous_time = 0u64;
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            now_us,
            emerg_ok,
            rx_valid,
            rx_byte,
            tx_budget,
            cw,
            sp,
            af,
            temp,
            fault,
            run_l,
            comm_l,
            crc_l,
            to_l,
            tx_flen,
            tx_cstart,
            tx_clen,
            tx_pend,
            tx_hex,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-016 trace row: {line}");
        };
        let now: u64 = now_us.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_time = now;
        }
        for (name, value) in [
            ("Now", Value::TimeUs(now.try_into().unwrap())),
            ("EmergencyOk", Value::Bool(*emerg_ok == "1")),
            ("RxByteValid", Value::Bool(*rx_valid == "1")),
            ("RxByte", Value::Byte(u8::from_str_radix(rx_byte, 16).unwrap())),
            ("TxBudget", Value::Dint(tx_budget.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(now - previous_time, &mut io).unwrap();
        for (name, expected) in [
            ("ControlWord", Value::Word(cw.parse().unwrap())),
            ("FreqSetpoint", Value::Word(sp.parse().unwrap())),
            ("ActualFreq", Value::Word(af.parse().unwrap())),
            ("MotorTemp", Value::Word(temp.parse().unwrap())),
            ("FaultStatus", Value::Word(fault.parse().unwrap())),
            ("MotorRunLight", Value::Bool(*run_l == "1")),
            ("CommOkLight", Value::Bool(*comm_l == "1")),
            ("CrcErrLight", Value::Bool(*crc_l == "1")),
            ("TimeoutLight", Value::Bool(*to_l == "1")),
            ("TxFrameLen", Value::Dint(tx_flen.parse().unwrap())),
            ("TxChunkStart", Value::Dint(tx_cstart.parse().unwrap())),
            ("TxChunkLen", Value::Dint(tx_clen.parse().unwrap())),
            ("TxPending", Value::Dint(tx_pend.parse().unwrap())),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&expected),
                "{label}: {name} at {scenario}/{now_us}",
            );
        }
        assert!(
            !(*run_l == "1" && fault != &"0"),
            "{label}: motor running while FaultStatus={fault} at {scenario}/{now_us}"
        );
        let expected_len: usize = tx_flen.parse().unwrap();
        let Some(Value::Array(items)) = vm.get_global("TxBuf") else {
            panic!("{label}: missing Array TxBuf at {scenario}/{now_us}");
        };
        let actual_hex: String = items
            .iter()
            .take(expected_len)
            .map(|item| match item {
                Value::Byte(b) => format!("{b:02X}"),
                other => panic!("{label}: non-Byte TxBuf element {other:?}"),
            })
            .collect();
        assert_eq!(
            actual_hex, *tx_hex,
            "{label}: TxBuf at {scenario}/{now_us}",
        );
        previous_time = now;
    }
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

fn assert_st_017_level_control_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("level_control", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            variant,
            start_pb,
            stop_pb,
            emerg_ok,
            reset_pb,
            silence_pb,
            high_cap,
            enable_purge,
            level_pct,
            s_low,
            s_high,
            s_crit,
            state,
            fill_cmd,
            purge_cmd,
            fill_light,
            ok_light,
            alarm_light,
            buzzer,
            fault_latched,
            buzzer_muted,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-017 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("PlantVariant", Value::Dint(variant.parse().unwrap())),
            ("StartPb", Value::Bool(*start_pb == "1")),
            ("StopPb", Value::Bool(*stop_pb == "1")),
            ("EmergencyOk", Value::Bool(*emerg_ok == "1")),
            ("ResetPb", Value::Bool(*reset_pb == "1")),
            ("SilencePb", Value::Bool(*silence_pb == "1")),
            ("HighCapacity", Value::Bool(*high_cap == "1")),
            ("EnablePurge", Value::Bool(*enable_purge == "1")),
            ("LevelPercent", Value::Dint(level_pct.parse().unwrap())),
            ("SensorLow", Value::Bool(*s_low == "1")),
            ("SensorHigh", Value::Bool(*s_high == "1")),
            ("SensorCrit", Value::Bool(*s_crit == "1")),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        assert!(
            !(*fill_cmd == "1" && *purge_cmd == "1"),
            "{label}: FillCmd and PurgeCmd active together at {scenario}/{scan}"
        );
        for (name, expected) in [
            ("State", Value::Dint(state.parse().unwrap())),
            ("FillCmd", Value::Bool(*fill_cmd == "1")),
            ("PurgeCmd", Value::Bool(*purge_cmd == "1")),
            ("FillLight", Value::Bool(*fill_light == "1")),
            ("LevelOkLight", Value::Bool(*ok_light == "1")),
            ("AlarmLight", Value::Bool(*alarm_light == "1")),
            ("Buzzer", Value::Bool(*buzzer == "1")),
            ("FaultLatched", Value::Bool(*fault_latched == "1")),
            ("BuzzerMuted", Value::Bool(*buzzer_muted == "1")),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&expected),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_013_greenhouse_sched_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("greenhouse_sched", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for (scan_idx, line) in trace.lines().skip(1).enumerate() {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            year,
            month,
            day,
            hour,
            minute,
            emerg_ok,
            tank_empty,
            cancel_cmd,
            temp_tenths,
            rain,
            maint0,
            maint1,
            maint2,
            maint3,
            win_key,
            slot,
            zone,
            cancel_key,
            v0,
            v1,
            v2,
            v3,
            pump,
            alarm,
            blocked,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-013 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("Year", Value::Dint(year.parse().unwrap())),
            ("Month", Value::Dint(month.parse().unwrap())),
            ("Day", Value::Dint(day.parse().unwrap())),
            ("Hour", Value::Dint(hour.parse().unwrap())),
            ("Minute", Value::Dint(minute.parse().unwrap())),
            ("EmergencyOk", Value::Bool(*emerg_ok == "1")),
            ("TankEmpty", Value::Bool(*tank_empty == "1")),
            ("CancelCmd", Value::Bool(*cancel_cmd == "1")),
            ("TempTenths", Value::Dint(temp_tenths.parse().unwrap())),
            ("RainDetected", Value::Bool(*rain == "1")),
            ("MaintZ0", Value::Bool(*maint0 == "1")),
            ("MaintZ1", Value::Bool(*maint1 == "1")),
            ("MaintZ2", Value::Bool(*maint2 == "1")),
            ("MaintZ3", Value::Bool(*maint3 == "1")),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        let open_valves = [*v0, *v1, *v2, *v3].into_iter().filter(|v| *v == "1").count();
        assert!(open_valves <= 1, "{label}: >1 valve open at {scenario}/{scan_idx}");
        assert_eq!(
            *pump == "1",
            open_valves == 1,
            "{label}: PumpOn safety invariant violated at {scenario}/{scan_idx}"
        );
        for (name, expected) in [
            ("WindowKey", win_key),
            ("ActiveSlot", slot),
            ("ActiveZone", zone),
            ("CancelWindowKey", cancel_key),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan_idx}",
            );
        }
        for (name, expected) in [
            ("Valve0", *v0 == "1"),
            ("Valve1", *v1 == "1"),
            ("Valve2", *v2 == "1"),
            ("Valve3", *v3 == "1"),
            ("PumpOn", *pump == "1"),
            ("AlarmLight", *alarm == "1"),
            ("BlockedLight", *blocked == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan_idx}",
            );
        }
    }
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

fn assert_st_014_bottling_line_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("bottling_line", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    let mut previous_ms = 0u64;
    for (scan_idx, line) in trace.lines().skip(1).enumerate() {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            start_cmd,
            stop_cmd,
            emerg_ok,
            fault_reset,
            bottle_present,
            fill_done,
            cap_done,
            label_done,
            eject_done,
            now_ms,
            stage_timeout_ms,
            stage,
            bottle_count,
            fault_code,
            alarm_light,
            buzzer,
            conveyor_run,
            fill_valve,
            capper_cmd,
            labeler_cmd,
            ejector_cmd,
            hmi_state,
            hmi_frame,
            r0,
            r1,
            r2,
            r3,
            r4,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-014 trace row: {line}");
        };
        let now: u64 = now_ms.parse().unwrap();
        let timeout_ms: i64 = stage_timeout_ms.parse().unwrap();
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
            previous_ms = now;
        }
        for (name, value) in [
            ("StartCmd", Value::Bool(*start_cmd == "1")),
            ("StopCmd", Value::Bool(*stop_cmd == "1")),
            ("EmergencyOk", Value::Bool(*emerg_ok == "1")),
            ("FaultReset", Value::Bool(*fault_reset == "1")),
            ("BottlePresent", Value::Bool(*bottle_present == "1")),
            ("FillDone", Value::Bool(*fill_done == "1")),
            ("CapDone", Value::Bool(*cap_done == "1")),
            ("LabelDone", Value::Bool(*label_done == "1")),
            ("EjectDone", Value::Bool(*eject_done == "1")),
            ("Now", Value::TimeUs((now * 1000).try_into().unwrap())),
            ("StageTimeout", Value::TimeUs(timeout_ms * 1000)),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan((now - previous_ms) * 1000, &mut io).unwrap();
        let active_stations = [*fill_valve, *capper_cmd, *labeler_cmd, *ejector_cmd]
            .into_iter()
            .filter(|v| *v == "1")
            .count();
        assert!(
            active_stations <= 1,
            "{label}: >1 station actuator active at {scenario}/{scan_idx}"
        );
        if *stage == "0" || *stage == "5" {
            assert_eq!(
                active_stations, 0,
                "{label}: actuator active in IDLE/FAULT at {scenario}/{scan_idx}"
            );
        }
        for (name, expected) in [
            ("Stage", stage),
            ("BottleCount", bottle_count),
            ("FaultCode", fault_code),
            ("HmiStateCode", hmi_state),
            ("HmiFrameIdx", hmi_frame),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan_idx}",
            );
        }
        for (name, expected) in [
            ("AlarmLight", *alarm_light == "1"),
            ("Buzzer", *buzzer == "1"),
            ("ConveyorRun", *conveyor_run == "1"),
            ("FillValve", *fill_valve == "1"),
            ("CapperCmd", *capper_cmd == "1"),
            ("LabelerCmd", *labeler_cmd == "1"),
            ("EjectorCmd", *ejector_cmd == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan_idx}",
            );
        }
        for (name, expected) in [
            ("HmiRow0", r0),
            ("HmiRow1", r1),
            ("HmiRow2", r2),
            ("HmiRow3", r3),
            ("HmiRow4", r4),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Byte(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan_idx}",
            );
        }
        previous_ms = now;
    }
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

fn assert_st_020_hydraulic_node_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("hydraulic_node", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for (scan_idx, line) in trace.lines().skip(1).enumerate() {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            _scan,
            now_ms,
            reset_cmd,
            raw_temp,
            raw_press,
            raw_curr,
            sampled,
            temp_avg,
            temp_c,
            temp_count,
            temp_low,
            temp_high,
            temp_fault,
            press_avg,
            press_bar,
            press_count,
            press_low,
            press_high,
            press_fault,
            curr_avg,
            curr_a,
            curr_count,
            curr_low,
            curr_high,
            curr_fault,
            any_proc,
            any_fault,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-020 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("NowMs", Value::Dint(now_ms.parse().unwrap())),
            ("ResetCmd", Value::Bool(*reset_cmd == "1")),
            ("RawTemp", Value::Dint(raw_temp.parse().unwrap())),
            ("RawPress", Value::Dint(raw_press.parse().unwrap())),
            ("RawCurr", Value::Dint(raw_curr.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("TempAvg", temp_avg),
            ("TempC", temp_c),
            ("TempCount", temp_count),
            ("PressAvg", press_avg),
            ("PressBar", press_bar),
            ("PressCount", press_count),
            ("CurrAvg", curr_avg),
            ("CurrA", curr_a),
            ("CurrCount", curr_count),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan_idx}",
            );
        }
        for (name, expected) in [
            ("SampledThisScan", *sampled == "1"),
            ("TempLowAlarm", *temp_low == "1"),
            ("TempHighAlarm", *temp_high == "1"),
            ("TempFault", *temp_fault == "1"),
            ("PressLowAlarm", *press_low == "1"),
            ("PressHighAlarm", *press_high == "1"),
            ("PressFault", *press_fault == "1"),
            ("CurrLowAlarm", *curr_low == "1"),
            ("CurrHighAlarm", *curr_high == "1"),
            ("CurrFault", *curr_fault == "1"),
            ("AnyProcessAlarm", *any_proc == "1"),
            ("AnySensorFault", *any_fault == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan_idx}",
            );
        }
    }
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

fn decode_hex_or_dash(hex: &str) -> String {
    if hex == "-" {
        return String::new();
    }
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    String::from_utf8(bytes).unwrap()
}

fn assert_st_021_http_telemetry_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("http_telemetry", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            now_ms,
            temp_tenths,
            press_tenths,
            ext_fault,
            rx_valid,
            rx_chunk_hex,
            pump_enabled,
            pump_output,
            setpoint_tenths,
            safety_lockout,
            request_count,
            response_ready,
            http_status,
            body_len,
            http_error_light,
            head_hex,
            body_hex,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-021 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("NowMs", Value::Dint(now_ms.parse().unwrap())),
            ("TempTenths", Value::Dint(temp_tenths.parse().unwrap())),
            ("PressTenths", Value::Dint(press_tenths.parse().unwrap())),
            ("ExtFault", Value::Bool(*ext_fault == "1")),
            ("RxChunkValid", Value::Bool(*rx_valid == "1")),
            (
                "RxChunk",
                Value::String {
                    text: decode_hex_or_dash(rx_chunk_hex),
                    max_len: 128,
                },
            ),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("PumpEnabled", *pump_enabled == "1"),
            ("PumpOutput", *pump_output == "1"),
            ("SafetyLockout", *safety_lockout == "1"),
            ("ResponseReady", *response_ready == "1"),
            ("HttpErrorLight", *http_error_light == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("SetpointTenths", setpoint_tenths),
            ("RequestCount", request_count),
            ("HttpStatus", http_status),
            ("BodyLen", body_len),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, want_hex) in [("ResponseHead", head_hex), ("ResponseBody", body_hex)] {
            let Some(Value::String { text, .. }) = vm.get_global(name) else {
                panic!("{label}: missing String {name} at {scenario}/{scan}");
            };
            let actual_hex = if text.is_empty() {
                "-".to_owned()
            } else {
                text.as_bytes()
                    .iter()
                    .map(|byte| format!("{byte:02X}"))
                    .collect()
            };
            assert_eq!(
                actual_hex, *want_hex,
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_018_modbus_tcp_cell_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("modbus_tcp_cell", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            seed_tx_id,
            link_carrier,
            run_switch,
            reset_pb,
            now_ms,
            dose_setpoint,
            batch_target,
            resp_ready,
            resp_tx_id,
            resp_proto_id,
            resp_unit_id,
            resp_fn,
            resp_byte_count,
            resp_len,
            resp_start_addr,
            resp_qty,
            resp_status,
            resp_actual_dose,
            resp_bottle_count,
            resp_heartbeat,
            link_state,
            tx_id,
            expected_tx_id,
            pending_fn,
            consec_failures,
            stale_frames,
            tx_ready,
            tx_frame_len,
            cmd_word,
            sync_complete,
            link_loss_alarm,
            sync_ok_light,
            cell_run_light,
            plc_fault_light,
            plc_status,
            actual_dose,
            bottle_count,
            plc_heartbeat,
            emergency_active,
            plc_running,
            plc_fault,
            frame_hex,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-018 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            let seed_tx: i32 = seed_tx_id.parse().unwrap();
            if seed_tx != 0 {
                assert!(vm.set_global("TxID", Value::Dint(seed_tx)), "{label}: missing TxID");
            }
            previous_case = scenario;
        }
        for (name, value) in [
            ("LinkCarrier", Value::Bool(*link_carrier == "1")),
            ("RunSwitch", Value::Bool(*run_switch == "1")),
            ("ResetPB", Value::Bool(*reset_pb == "1")),
            ("NowMs", Value::Dint(now_ms.parse().unwrap())),
            ("DoseSetpoint", Value::Dint(dose_setpoint.parse().unwrap())),
            ("BatchTarget", Value::Dint(batch_target.parse().unwrap())),
            ("ResponseReady", Value::Bool(*resp_ready == "1")),
            ("ResponseTxID", Value::Dint(resp_tx_id.parse().unwrap())),
            ("ResponseProtocolID", Value::Dint(resp_proto_id.parse().unwrap())),
            ("ResponseUnitID", Value::Dint(resp_unit_id.parse().unwrap())),
            ("ResponseFunction", Value::Dint(resp_fn.parse().unwrap())),
            ("ResponseByteCount", Value::Dint(resp_byte_count.parse().unwrap())),
            ("ResponseLength", Value::Dint(resp_len.parse().unwrap())),
            ("ResponseStartAddress", Value::Dint(resp_start_addr.parse().unwrap())),
            ("ResponseQuantity", Value::Dint(resp_qty.parse().unwrap())),
            ("ResponseStatus", Value::Dint(resp_status.parse().unwrap())),
            ("ResponseActualDose", Value::Dint(resp_actual_dose.parse().unwrap())),
            ("ResponseBottleCount", Value::Dint(resp_bottle_count.parse().unwrap())),
            ("ResponseHeartbeat", Value::Dint(resp_heartbeat.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("LinkState", link_state),
            ("TxID", tx_id),
            ("ExpectedTxID", expected_tx_id),
            ("PendingFunction", pending_fn),
            ("ConsecutiveFailures", consec_failures),
            ("StaleFrames", stale_frames),
            ("TxFrameLength", tx_frame_len),
            ("CmdWord", cmd_word),
            ("PLCStatus", plc_status),
            ("ActualDose", actual_dose),
            ("BottleCount", bottle_count),
            ("PLCHeartbeat", plc_heartbeat),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("TxReady", *tx_ready == "1"),
            ("SyncComplete", *sync_complete == "1"),
            ("LinkLossAlarm", *link_loss_alarm == "1"),
            ("SyncOKLight", *sync_ok_light == "1"),
            ("CellRunLight", *cell_run_light == "1"),
            ("PLCFaultLight", *plc_fault_light == "1"),
            ("EmergencyActive", *emergency_active == "1"),
            ("PLCRunning", *plc_running == "1"),
            ("PLCFault", *plc_fault == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        let expected_len: usize = tx_frame_len.parse().unwrap();
        let Some(Value::Array(items)) = vm.get_global("TxFrame") else {
            panic!("{label}: missing Array TxFrame at {scenario}/{scan}");
        };
        let actual_hex: String = items
            .iter()
            .take(expected_len)
            .map(|item| match item {
                Value::Byte(b) => format!("{b:02X}"),
                other => panic!("{label}: non-Byte TxFrame element {other:?}"),
            })
            .collect();
        assert_eq!(
            actual_hex, *frame_hex,
            "{label}: TxFrame at {scenario}/{scan}",
        );
    }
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

fn assert_st_019_freight_elevator_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("freight_elevator", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            now_ms,
            call_request,
            call_floor,
            call_from_cabin,
            cabin_key_1,
            cabin_key_2,
            current_floor,
            floor_aligned,
            door_closed,
            door_locked,
            door_open,
            door_obstruction,
            mains_power_ok,
            emergency_stop,
            reset_pb,
            state,
            target_floor,
            queue_head,
            queue_tail,
            queue_count,
            last_call_result,
            dwell_started_ms,
            fault_latched,
            power_fail_light,
            forced_door_alarm,
            fault_light,
            motor_up,
            motor_down,
            safety_brake,
            door_open_cmd,
            door_close_cmd,
            door_lock_cmd,
            queue_slots,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-019 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("NowMs", Value::Dint(now_ms.parse().unwrap())),
            ("CallRequest", Value::Bool(*call_request == "1")),
            ("CallFloor", Value::Dint(call_floor.parse().unwrap())),
            ("CallFromCabin", Value::Bool(*call_from_cabin == "1")),
            ("CabinKey1", Value::Bool(*cabin_key_1 == "1")),
            ("CabinKey2", Value::Bool(*cabin_key_2 == "1")),
            ("CurrentFloor", Value::Dint(current_floor.parse().unwrap())),
            ("FloorAligned", Value::Bool(*floor_aligned == "1")),
            ("DoorClosed", Value::Bool(*door_closed == "1")),
            ("DoorLocked", Value::Bool(*door_locked == "1")),
            ("DoorOpen", Value::Bool(*door_open == "1")),
            ("DoorObstruction", Value::Bool(*door_obstruction == "1")),
            ("MainsPowerOK", Value::Bool(*mains_power_ok == "1")),
            ("EmergencyStop", Value::Bool(*emergency_stop == "1")),
            ("ResetPB", Value::Bool(*reset_pb == "1")),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("State", state),
            ("TargetFloor", target_floor),
            ("QueueHead", queue_head),
            ("QueueTail", queue_tail),
            ("QueueCount", queue_count),
            ("LastCallResult", last_call_result),
            ("DwellStartedMs", dwell_started_ms),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("FaultLatched", *fault_latched == "1"),
            ("PowerFailLight", *power_fail_light == "1"),
            ("ForcedDoorAlarm", *forced_door_alarm == "1"),
            ("FaultLight", *fault_light == "1"),
            ("MotorUp", *motor_up == "1"),
            ("MotorDown", *motor_down == "1"),
            ("SafetyBrake", *safety_brake == "1"),
            ("DoorOpenCmd", *door_open_cmd == "1"),
            ("DoorCloseCmd", *door_close_cmd == "1"),
            ("DoorLockCmd", *door_lock_cmd == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        let Some(Value::Array(items)) = vm.get_global("Queue") else {
            panic!("{label}: missing Array Queue at {scenario}/{scan}");
        };
        let actual_slots: String = items
            .iter()
            .map(|item| match item {
                Value::Dint(slot) => slot.to_string(),
                other => panic!("{label}: non-Dint Queue element {other:?}"),
            })
            .collect::<Vec<_>>()
            .join(":");
        assert_eq!(
            actual_slots, *queue_slots,
            "{label}: QueueSlots at {scenario}/{scan}",
        );
    }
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

fn assert_st_024_ultrasonic_anticollision_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("ultrasonic_anticollision", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            variant,
            now_ms,
            emergency_ok,
            reset_cmd,
            echo_us,
            ping_fired,
            dist_cm,
            missed_reads,
            mode_state,
            servo_deg,
            servo_pulse_us,
            left_pwm,
            right_pwm,
            left_fwd,
            left_rev,
            right_fwd,
            right_rev,
            fault_latched,
            alarm_light,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-024 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("Variant", Value::Dint(variant.parse().unwrap())),
            ("NowMs", Value::Dint(now_ms.parse().unwrap())),
            ("EmergencyOk", Value::Bool(*emergency_ok == "1")),
            ("ResetCmd", Value::Bool(*reset_cmd == "1")),
            ("EchoUs", Value::Dint(echo_us.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("DistCm", dist_cm),
            ("MissedReads", missed_reads),
            ("ModeState", mode_state),
            ("ServoDeg", servo_deg),
            ("ServoPulseUs", servo_pulse_us),
            ("LeftPwmPct", left_pwm),
            ("RightPwmPct", right_pwm),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("PingFired", *ping_fired == "1"),
            ("LeftFwd", *left_fwd == "1"),
            ("LeftRev", *left_rev == "1"),
            ("RightFwd", *right_fwd == "1"),
            ("RightRev", *right_rev == "1"),
            ("FaultLatched", *fault_latched == "1"),
            ("AlarmLight", *alarm_light == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_025_vision_inspection_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("vision_inspection", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            now_ms,
            rx_byte_valid,
            rx_byte,
            range_valid,
            range_mm,
            camera_linked,
            last_seq,
            valid_frames,
            obs_valid,
            obs_offset,
            crc_errors,
            stale_seq,
            raw_dist_mm,
            filt_dist_mm,
            motion_active,
            link_lost_light,
            base_pwm,
            left_pwm,
            right_pwm,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-025 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("NowMs", Value::Dint(now_ms.parse().unwrap())),
            ("RxByteValid", Value::Bool(*rx_byte_valid == "1")),
            ("RxByte", Value::Byte(rx_byte.parse().unwrap())),
            ("RangeSampleValid", Value::Bool(*range_valid == "1")),
            ("RangeSampleMm", Value::Dint(range_mm.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("LastSeq", last_seq),
            ("ValidFrames", valid_frames),
            ("ObsOffset", obs_offset),
            ("CrcErrors", crc_errors),
            ("StaleSeqCount", stale_seq),
            ("RawDistMm", raw_dist_mm),
            ("FilteredDistMm", filt_dist_mm),
            ("BasePwm", base_pwm),
            ("LeftPwm", left_pwm),
            ("RightPwm", right_pwm),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("CameraLinked", *camera_linked == "1"),
            ("ObsValid", *obs_valid == "1"),
            ("MotionActive", *motion_active == "1"),
            ("LinkLostLight", *link_lost_light == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_026_chemical_dosing_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("chemical_dosing", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            now_ms,
            manual_cmd,
            reset_cmd,
            tank_low,
            raw_adc,
            i2c_ack,
            b0,
            b1,
            crct,
            b3,
            b4,
            crch,
            await_conv,
            temp_tenths,
            soil_pct,
            consec_errors,
            sensor_fault,
            frost_lock,
            valve_timeout,
            stall_fault,
            manual_rejected,
            valve_cmd,
            alarm_led,
            wdt_feed,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-026 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("NowMs", Value::Dint(now_ms.parse().unwrap())),
            ("ManualCmd", Value::Bool(*manual_cmd == "1")),
            ("ResetCmd", Value::Bool(*reset_cmd == "1")),
            ("TankLow", Value::Bool(*tank_low == "1")),
            ("RawAdc", Value::Dint(raw_adc.parse().unwrap())),
            ("I2cAck", Value::Bool(*i2c_ack == "1")),
            ("ShtB0", Value::Byte(b0.parse().unwrap())),
            ("ShtB1", Value::Byte(b1.parse().unwrap())),
            ("ShtCrcT", Value::Byte(crct.parse().unwrap())),
            ("ShtB3", Value::Byte(b3.parse().unwrap())),
            ("ShtB4", Value::Byte(b4.parse().unwrap())),
            ("ShtCrcH", Value::Byte(crch.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("TempTenths", temp_tenths),
            ("SoilPct", soil_pct),
            ("ConsecErrors", consec_errors),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("AwaitConv", *await_conv == "1"),
            ("SensorFault", *sensor_fault == "1"),
            ("FrostLock", *frost_lock == "1"),
            ("ValveTimeoutAlarm", *valve_timeout == "1"),
            ("StallFault", *stall_fault == "1"),
            ("ManualRejected", *manual_rejected == "1"),
            ("ValveCmd", *valve_cmd == "1"),
            ("AlarmLed", *alarm_led == "1"),
            ("WdtFeed", *wdt_feed == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_027_multi_profile_drive_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("multi_profile_drive", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            profile_id,
            now_ms,
            enable_cmd,
            dir_req,
            raw_adc,
            pwm_channel,
            fault_in,
            reset_cmd,
            adc_max,
            pwm_max,
            pwm_freq_hz,
            max_channels,
            target_pm,
            current_pm,
            active_dir,
            raw_pwm,
            drive_enabled,
            channel_fault,
            adc_fault,
            fault_latched,
            fault_light,
            rev_wait,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-027 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("ProfileId", Value::Dint(profile_id.parse().unwrap())),
            ("NowMs", Value::Dint(now_ms.parse().unwrap())),
            ("EnableCmd", Value::Bool(*enable_cmd == "1")),
            ("DirReq", Value::Bool(*dir_req == "1")),
            ("RawAdc", Value::Dint(raw_adc.parse().unwrap())),
            ("PwmChannel", Value::Dint(pwm_channel.parse().unwrap())),
            ("FaultIn", Value::Bool(*fault_in == "1")),
            ("ResetCmd", Value::Bool(*reset_cmd == "1")),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("AdcMax", adc_max),
            ("PwmMax", pwm_max),
            ("PwmFreqHz", pwm_freq_hz),
            ("MaxChannels", max_channels),
            ("TargetPermille", target_pm),
            ("CurrentPermille", current_pm),
            ("RawPwm", raw_pwm),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("ActiveDir", *active_dir == "1"),
            ("DriveEnabled", *drive_enabled == "1"),
            ("ChannelFault", *channel_fault == "1"),
            ("AdcFault", *adc_fault == "1"),
            ("FaultLatched", *fault_latched == "1"),
            ("FaultLight", *fault_light == "1"),
            ("ReversingWait", *rev_wait == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_022_tinyml_inference_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("tinyml_inference", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            f0,
            f1,
            f2,
            f3,
            f4,
            f5,
            f6,
            f7,
            inf_en,
            round_in,
            p_l0,
            p_l1,
            p_l2,
            p_l3,
            l0,
            l1,
            l2,
            l3,
            pred_class,
            bit0,
            bit1,
            alert_led,
            inf_count,
            round_res,
            probe_class,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-022 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        for (name, value) in [
            ("Feature0", Value::Dint(f0.parse().unwrap())),
            ("Feature1", Value::Dint(f1.parse().unwrap())),
            ("Feature2", Value::Dint(f2.parse().unwrap())),
            ("Feature3", Value::Dint(f3.parse().unwrap())),
            ("Feature4", Value::Dint(f4.parse().unwrap())),
            ("Feature5", Value::Dint(f5.parse().unwrap())),
            ("Feature6", Value::Dint(f6.parse().unwrap())),
            ("Feature7", Value::Dint(f7.parse().unwrap())),
            ("InferenceEnable", Value::Bool(*inf_en == "1")),
            ("RoundProbeInput", Value::Dint(round_in.parse().unwrap())),
            ("ProbeLogit0", Value::Dint(p_l0.parse().unwrap())),
            ("ProbeLogit1", Value::Dint(p_l1.parse().unwrap())),
            ("ProbeLogit2", Value::Dint(p_l2.parse().unwrap())),
            ("ProbeLogit3", Value::Dint(p_l3.parse().unwrap())),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("Logit0", l0),
            ("Logit1", l1),
            ("Logit2", l2),
            ("Logit3", l3),
            ("PredClass", pred_class),
            ("InferenceCount", inf_count),
            ("RoundProbeResult", round_res),
            ("ProbeClass", probe_class),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("ClassBit0", *bit0 == "1"),
            ("ClassBit1", *bit1 == "1"),
            ("AlertLed", *alert_led == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
    }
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

fn assert_st_023_rs232_console_trace(
    bundle: &BoardProgramBundle,
    lang: AuthoringLanguage,
    label: &str,
    trace: &str,
) {
    let reopened = reopen_and_validate_board("rs232_console", bundle, lang, label);
    let board = &reopened.boards[0];
    let mut io = MemoryBoardIo::default();
    let mut vm = BoardVm::new(board, VmConfig::default()).unwrap();
    let mut previous_case = "";
    for line in trace.lines().skip(1) {
        let columns: Vec<_> = line.split(',').collect();
        let [
            scenario,
            scan,
            rx_valid,
            rx_byte,
            tx_len,
            tx_hex,
            voltage_mv,
            err_code,
            status_led,
            err_led,
            line_len,
            overflowed,
        ] = columns.as_slice()
        else {
            panic!("Invalid ST-023 trace row: {line}");
        };
        if *scenario != previous_case {
            io = MemoryBoardIo::default();
            vm = BoardVm::new(board, VmConfig::default()).unwrap();
            vm.boot(&mut io).unwrap();
            previous_case = scenario;
        }
        let rx_u8: u8 = rx_byte.parse().unwrap();
        for (name, value) in [
            ("RxByteValid", Value::Bool(*rx_valid == "1")),
            ("RxByte", Value::Byte(rx_u8)),
        ] {
            assert!(vm.set_global(name, value), "{label}: missing {name}");
        }
        vm.run_plc_scan(10_000, &mut io).unwrap();
        for (name, expected) in [
            ("TxLen", tx_len),
            ("VoltageMv", voltage_mv),
            ("ErrCode", err_code),
            ("LineLen", line_len),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Dint(expected.parse().unwrap())),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        for (name, expected) in [
            ("StatusLed", *status_led == "1"),
            ("ErrLed", *err_led == "1"),
            ("Overflowed", *overflowed == "1"),
        ] {
            assert_eq!(
                vm.get_global(name),
                Some(&Value::Bool(expected)),
                "{label}: {name} at {scenario}/{scan}",
            );
        }
        let expected_len: usize = tx_len.parse().unwrap();
        let Some(Value::Array(items)) = vm.get_global("TxBuf") else {
            panic!("{label}: missing Array TxBuf at {scenario}/{scan}");
        };
        let actual_hex = if expected_len == 0 {
            "-".to_string()
        } else {
            items
                .iter()
                .take(expected_len)
                .map(|item| match item {
                    Value::Byte(b) => format!("{b:02X}"),
                    other => panic!("{label}: non-Byte TxBuf element {other:?}"),
                })
                .collect()
        };
        assert_eq!(
            actual_hex, *tx_hex,
            "{label}: TxBuf at {scenario}/{scan}",
        );
    }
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
