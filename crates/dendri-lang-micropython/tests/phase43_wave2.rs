#![forbid(unsafe_code)]

use dendri_ast::{
    AuthoringLanguage, Board, BoardLayout, ExecutionKind, ExprKind, Literal, PouBody, Project,
    ProjectMeta, StmtKind, TypeDecl,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, LanguageFrontend, collect_foreign_sites,
    verify_frontend_roundtrip,
};
use dendri_lang_micropython::{
    MicropythonFrontend, emit_multi_file_project, parse_multi_file_project,
};
use dendri_span::{Severity, Span};
use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};
use std::path::Path;

fn validate(ctx: &BoardContext, bundle: &BoardProgramBundle) -> Result<(), String> {
    let project = Project {
        hmi: None,
        source: None,
        meta: ProjectMeta {
            asl_version: dendri_ast::ASL_VERSION.to_owned(),
            requires: vec!["asl-core@1".into(), "asl-oop@1".into()],
            name: "Wave 2".into(),
            author: "DendriForge".into(),
            description: String::new(),
        },
        libraries: vec![],
        packs: vec![],
        comments: vec![],
        components: vec![],
        wires: vec![],
        boards: vec![Board {
            id: ctx.board_id.clone(),
            profile: ctx.profile_id.clone(),
            authoring_language: AuthoringLanguage::Micropython,
            execution: ExecutionKind::Cooperative,
            scan_period_us: None,
            layout: BoardLayout::default(),
            program: bundle.program.clone(),
            comments: bundle.comments.clone(),
            assumptions: bundle.assumptions.clone(),
            presentation: bundle.presentation.clone(),
            span: Span::default(),
        }],
    };
    let bag = validate_project(
        &project,
        &MemoryProfileCatalog::builtin_reference(),
        &ValidateOptions::default(),
    );
    if let Some(error) = bag.all().iter().find(|d| d.severity == Severity::Error) {
        return Err(format!("{error:?}"));
    }
    Ok(())
}

fn checked(src: &str, ctx: &BoardContext) -> Result<BoardProgramBundle, String> {
    let fe = MicropythonFrontend::new();
    let bundle = fe.parse(src, ctx).map_err(|e| format!("{e:?}"))?.value;
    validate(ctx, &bundle)?;
    let rt = verify_frontend_roundtrip(&fe, &bundle, ctx)?;
    validate(ctx, &rt)?;
    Ok(bundle)
}

#[test]
fn time_resets_and_iec_calls_are_native() -> Result<(), String> {
    let mut ctx = BoardContext::esp32_devkitc_v4("board");
    ctx.scan_period_us = Some(2500);
    let src = r#"stamp: "TIME" = 0
period: "TIME" = 10000
level: bool = False
on: TON = 0
off: TOF = 0
pulse: TP = 0
up: CTU = 0
down: CTD = 0
both: CTUD = 0
rise: R_TRIG = 0
fall: F_TRIG = 0
set_first: SR = 0
reset_first: RS = 0

def loop() -> None:
    global stamp, level
    stamp = 0
    on(IN=level, PT=period)
    off(IN=on.Q, PT=10000)
    pulse(IN=off.Q, PT=period)
    up(CU=level, R=False, PV=3)
    down(CD=level, LD=False, PV=4)
    both(CU=level, CD=False, R=False, LD=False, PV=3)
    rise(CLK=level)
    fall(CLK=level)
    set_first(S1=rise.Q, R=False)
    reset_first(S=fall.Q, R1=False)
    level = (stamp < 5000) and (on.ET >= 0)
"#;
    let bundle = checked(src, &ctx)?;
    assert!(collect_foreign_sites(&bundle.program).is_empty());
    let Some(PouBody::Statements(body)) = bundle.program.pous.first().map(|p| &p.body) else {
        return Err("loop missing".into());
    };
    assert!(
        matches!(body.first().map(|s| &s.kind), Some(StmtKind::Assign { value, .. })
        if matches!(value.kind, ExprKind::Literal(Literal::TimeUs(0))))
    );
    assert_eq!(
        body.iter()
            .filter(|s| matches!(s.kind, StmtKind::FbInvoke { .. }))
            .count(),
        10
    );
    let code = MicropythonFrontend::new()
        .emit(&bundle, &ctx)
        .map_err(|e| format!("{e:?}"))?
        .value;
    assert!(code.contains("on: TON = TON(2500)"));
    assert!(code.contains("both: CTUD = CTUD()"));
    Ok(())
}

#[test]
fn dynamic_values_keep_source_while_scalar_functions_lower() -> Result<(), String> {
    let ctx = BoardContext::esp32_devkitc_v4("board");
    let source = r#"def allowed(month: int) -> bool:
    return month in (4, 6, 9, 11) and month not in [1, 2]

def packet(raw: bytes | None) -> tuple[int, bytes]:
    # Preserve this comment once.
    buf = bytearray(raw or b"\x00")
    first, rest = buf[0], buf[1:]
    return first, bytes(i for i in rest if i in (0, 1))

def twice(x: int) -> int:
    return x * 2
"#;
    let bundle = checked(source, &ctx)?;
    assert_eq!(bundle.program.pous.len(), 2);
    assert_eq!(collect_foreign_sites(&bundle.program).len(), 1);
    assert!(
        bundle
            .program
            .types
            .iter()
            .any(|d| matches!(d,TypeDecl::Foreign { text, .. }
        if text.contains("tuple[int, bytes]") && text.contains("bytes(i for i in rest")))
    );
    assert_eq!(bundle.comments.len(), 1);
    Ok(())
}

#[test]
fn sibling_constants_and_aliased_reads_stay_distinct() -> Result<(), String> {
    let ctx = BoardContext::esp32_devkitc_v4("board");
    let sources = [
        ("a.py", "PIN = 2\ndef first() -> int:\n    return PIN\n"),
        ("b.py", "PIN = 9\ndef second() -> int:\n    return PIN\n"),
        (
            "main.py",
            "from a import PIN as left\nimport b\nPIN = 3\ndef sum_pins() -> int:\n    return left + b.PIN + PIN\n",
        ),
    ];
    let bundle = parse_multi_file_project(&sources, &ctx)
        .map_err(|e| format!("{e:?}"))?
        .value;
    validate(&ctx, &bundle)?;
    let mut names = vec![];
    for (m, expected) in bundle.program.modules.iter().zip([2, 9]) {
        let d = m.data.first().ok_or("lost module constant")?;
        assert!(
            matches!(d.initial.as_ref().map(|e|&e.kind),Some(ExprKind::Literal(Literal::Int(v))) if *v==expected)
        );
        let Some(PouBody::Statements(body)) = m.pous.first().map(|p| &p.body) else {
            return Err("missing function".into());
        };
        assert!(
            matches!(body.first().map(|s|&s.kind),Some(StmtKind::Return{value:Some(e)}) if matches!(&e.kind, ExprKind::Ident(n) if *n == d.name))
        );
        names.push(&d.name);
    }
    assert_eq!(names.len(), 2);
    assert_ne!(names.first(), names.last());
    let files = emit_multi_file_project(&bundle, &ctx)
        .map_err(|e| format!("{e:?}"))?
        .value;
    let main = files.get("main.py").ok_or("lost entry point")?;
    assert!(
        main.contains("return ((_mpy_mod_0001.PIN + _mpy_mod_0002.PIN) + PIN)"),
        "{main}"
    );
    let reopened: Vec<_> = files
        .iter()
        .map(|(path, src)| (path.as_str(), src.as_str()))
        .collect();
    let again = parse_multi_file_project(&reopened, &ctx)
        .map_err(|e| format!("{e:?}"))?
        .value;
    validate(&ctx, &again)
}

fn python_files(root: &Path, dir: &Path, files: &mut Vec<(String, String)>) -> std::io::Result<()> {
    for item in std::fs::read_dir(dir)? {
        let path = item?.path();
        if path.is_dir() {
            python_files(root, &path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "py") {
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            files.push((name, std::fs::read_to_string(path)?));
        }
    }
    Ok(())
}

#[test]
fn bank_modules_and_projects() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/scripts/micropython");
    let ctx = BoardContext::esp32_devkitc_v4("board");
    let mut count = 0;
    for id in 1..=27 {
        let path = root.join(format!("MPY-{id:03}"));
        let mut files = Vec::new();
        python_files(&path, &path, &mut files).map_err(|e| e.to_string())?;
        files.sort();
        for (name, src) in &files {
            let board = if name.contains("pico") {
                BoardContext::raspberry_pi_pico("board")
            } else {
                ctx.clone()
            };
            checked(src, &board).map_err(|e| format!("{name}: {e}"))?;
            count += 1;
        }
        let sources: Vec<_> = files
            .iter()
            .map(|(p, s)| (p.as_str(), s.as_str()))
            .collect();
        let project = parse_multi_file_project(&sources, &ctx)
            .map_err(|e| format!("MPY-{id:03} {e:?}"))?
            .value;
        validate(&ctx, &project).map_err(|e| format!("MPY-{id:03} {e}"))?;
        let emitted = emit_multi_file_project(&project, &ctx)
            .map_err(|e| format!("MPY-{id:03} emit {e:?}"))?
            .value;
        let reopened: Vec<_> = emitted
            .iter()
            .map(|(p, s)| (p.as_str(), s.as_str()))
            .collect();
        let again = parse_multi_file_project(&reopened, &ctx)
            .map_err(|e| format!("MPY-{id:03} reparse {e:?}"))?
            .value;
        validate(&ctx, &again).map_err(|e| format!("MPY-{id:03} revalidate {e}"))?;
    }
    assert_eq!(count, 64);
    Ok(())
}

#[test]
fn rejects_negative_bank_and_malformed_dynamic_expressions() -> Result<(), String> {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/scripts/micropython/negative");
    let ctx = BoardContext::esp32_devkitc_v4("board");
    let fe = MicropythonFrontend::new();
    let mut files = Vec::new();
    python_files(&root, &root, &mut files).map_err(|e| e.to_string())?;
    assert_eq!(files.len(), 12);
    for (name, src) in files {
        assert!(fe.parse(&src, &ctx).is_err(), "{name}");
    }
    for src in [
        r#"bad = b"bad\x1""#,
        "bad = b'café'",
        "bad = b'x' 'y'",
        "bad = tuple(i for i in [1, 2)",
        "def broken(a: int | None):\n    return [a",
        "def broken(a: int | None):\n    return (a + )",
    ] {
        assert!(fe.parse(src, &ctx).is_err(), "{src}");
    }
    Ok(())
}

#[test]
fn bank_visual_projections_are_native_and_use_the_configured_scan() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/scripts/st");
    let mut ctx = BoardContext::esp32_devkitc_v4("board");
    ctx.scan_period_us = Some(2500);
    let sfc = dendri_lang_sfc::SfcFrontend::new();
    let ladder = dendri_lang_ladder::LadderFrontend::new();
    let fe = MicropythonFrontend::new();
    let inputs: [(&str, &str, &dyn LanguageFrontend); 2] =
        [("sfc", "sfc", &sfc), ("ld", "ladder", &ladder)];
    for id in 1..=27 {
        for (dir, ext, source) in inputs {
            let folder = root.join(format!("ST-{id:03}")).join(dir);
            let mut count = 0;
            for entry in std::fs::read_dir(folder).map_err(|e| e.to_string())? {
                let path = entry.map_err(|e| e.to_string())?.path();
                if !path.extension().is_some_and(|e| e == ext)
                    || path
                        .file_stem()
                        .is_some_and(|n| n.to_string_lossy().starts_with("probe_"))
                {
                    continue;
                }
                let src = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                let bundle = source
                    .parse(&src, &ctx)
                    .map_err(|e| format!("{path:?}: {e:?}"))?
                    .value;
                let code = fe
                    .emit(&bundle, &ctx)
                    .map_err(|e| format!("{path:?}: {e:?}"))?
                    .value;
                if dir == "sfc" {
                    assert!(code.contains("sfc_scan_dt: \"TIME\" = 2500"), "{path:?}");
                }
                let result = fe
                    .parse(&code, &ctx)
                    .map_err(|e| format!("{path:?}: {e:?}"))?
                    .value;
                validate(&ctx, &result).map_err(|e| format!("{path:?}: {e}"))?;
                assert!(
                    collect_foreign_sites(&result.program).is_empty(),
                    "{path:?}"
                );
                assert!(!result.program.pous.is_empty(), "{path:?}");
                count += 1;
            }
            assert_eq!(count, 1, "ST-{id:03} {dir}");
        }
    }
    Ok(())
}

#[test]
fn python_callers_retain_constructor_defaults_and_optional_results() -> Result<(), String> {
    let ctx = BoardContext::esp32_devkitc_v4("board");
    let source = r#"TOP = 5

class State:
    def __init__(self, floor: int = TOP, brake: bool = True):
        self.floor = floor
        self.brake = brake

def snapshot(valid: bool):
    if not valid:
        return None
    state = State()
    return state.floor, state.brake
"#;
    let bundle = checked(source, &ctx)?;
    let code = MicropythonFrontend::new()
        .emit(&bundle, &ctx)
        .map_err(|e| format!("{e:?}"))?
        .value;
    assert!(
        code.contains("def __init__(self, floor: int = 5, brake: bool = True)"),
        "{code}"
    );
    assert!(code.contains("return None"));
    Ok(())
}

#[test]
fn dynamic_unpacking_and_membership_preserve_evaluation_and_diagnostics() -> Result<(), String> {
    let ctx = BoardContext::esp32_devkitc_v4("board");
    let source = r#"def pair():
    return 4, 8

X, Y = pair()

def second() -> int:
    return Y

def buffer():
    return bytearray([1, 2])

def grouped(x: int) -> bool:
    return (x + 1) in (1, 2)

def empty(x: int) -> bool:
    return x in ()
"#;
    let bundle = checked(source, &ctx)?;
    let fe = MicropythonFrontend::new();
    let code = fe.emit(&bundle, &ctx).map_err(|e| format!("{e:?}"))?.value;
    for expr in [
        "X, Y = pair()",
        "bytearray([1, 2])",
        "(x + 1) in (1, 2)",
        "x in ()",
    ] {
        assert!(code.contains(expr), "{code}");
    }
    let unknown = fe
        .parse("def check(n: int) -> int:\n    return missing(n)\n", &ctx)
        .map_err(|e| format!("{e:?}"))?
        .value;
    assert!(collect_foreign_sites(&unknown.program).is_empty());
    assert!(validate(&ctx, &unknown).is_err());
    Ok(())
}
