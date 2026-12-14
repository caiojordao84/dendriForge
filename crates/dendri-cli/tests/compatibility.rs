use std::fs;
use std::path::Path;
use std::process::Command;

const STARTER: &str = include_str!("../../../assets/templates/uno-button-led.toml");

#[test]
fn language_help_matches_cli_snapshots() {
    for (command, snapshot) in [
        ("translate", include_str!("fixtures/translate-help.txt")),
        ("roundtrip", include_str!("fixtures/roundtrip-help.txt")),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_dendri"))
            .args([command, "--help"])
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), snapshot);
    }
}

#[test]
fn incompatible_projects_are_refused_without_rewriting_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("project.toml");
    let version = r#"asl_version = "0.0.1""#;
    let cases = [
        (
            STARTER.replace(version, r#"asl_version = "99.0.0""#),
            ["ERR_UNSUPPORTED_VERSION", "asl_version `99.0.0`"],
        ),
        (
            STARTER.replace(version, r#"asl_version = "0.1.0""#),
            ["ERR_UNSUPPORTED_VERSION", "asl_version `0.1.0`"],
        ),
        (
            STARTER.replace(version, ""),
            ["ERR_TOML_SYNTAX", "missing field `asl_version`"],
        ),
        (
            STARTER.replace("asl-core@1", "asl-core@99"),
            ["ERR_UNSUPPORTED_CAPABILITY", "asl-core@99"],
        ),
    ];
    for (input, needles) in cases {
        fs::write(&file, &input).unwrap();
        for command in ["validate", "sim"] {
            let result = Command::new(env!("CARGO_BIN_EXE_dendri"))
                .arg(command)
                .arg(&file)
                .output()
                .unwrap();
            assert!(!result.status.success(), "{command} accepted {needles:?}");
            let diagnostic = String::from_utf8_lossy(&result.stderr);
            for expected in needles {
                assert!(diagnostic.contains(expected), "{command}: {diagnostic}");
            }
            assert_eq!(fs::read_to_string(&file).unwrap(), input);
        }
    }
}

#[test]
fn legacy_schema_metadata_is_read_and_omitted_on_save() {
    let source = STARTER.replace(
        "[project]",
        concat!("[project]\n", r#"schema_version = "2.0""#),
    );
    let canonical = dendri_project::load_project_str(STARTER, None).unwrap();
    let imported = dendri_project::load_project_str(&source, None).unwrap();
    assert_eq!(imported.meta, canonical.meta);
    let output = dendri_project::to_toml_string(&imported).unwrap();
    assert!(output.contains(r#"asl_version = "0.0.1""#));
    assert!(!output.contains("schema_version"));
    assert_eq!(dendri_project::to_toml_string(&canonical).unwrap(), output);
}

#[test]
fn readme_quickstart_templates_produce_observable_outputs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let readme = include_str!("../../../README.md");
    for (file, expected_outputs) in [
        ("uno-button-led.toml", &[r#""D13": false"#][..]),
        (
            "uno-plc-cell.toml",
            &[r#""D13": true"#, r#""Qa.0": false"#][..],
        ),
        ("esp32-micropython-blink.toml", &[r#""GPIO2": false"#][..]),
        (
            "pico-rust-adc-pwm.toml",
            &[r#""GP25": false"#, r#""GP15": 499633700"#][..],
        ),
    ] {
        let relative = format!("assets/templates/{file}");
        assert!(readme.contains(&format!("sim {relative} --spice --duration-ms 50")));
        let template = fs::read_to_string(root.join(&relative)).unwrap();
        assert!(template.contains(r#"asl_version = "0.0.1""#));
        assert!(!template.contains("schema_version"));
        let result = Command::new(env!("CARGO_BIN_EXE_dendri"))
            .current_dir(&root)
            .args(["sim", &relative, "--spice", "--duration-ms", "50"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{file}: {stderr}");
        let stdout = String::from_utf8_lossy(&result.stdout);
        let counts = stdout.lines().next().unwrap();
        assert!(
            counts.contains("mode=spice-mna") && counts.contains("time_us=50000"),
            "{stdout}"
        );
        let (_, events) = counts.rsplit_once("trace_events=").unwrap();
        assert!(events.parse::<u64>().unwrap() > 0, "{stdout}");
        for expected in expected_outputs {
            assert!(stdout.contains(expected), "missing {expected} in {stdout}");
        }
    }
}
