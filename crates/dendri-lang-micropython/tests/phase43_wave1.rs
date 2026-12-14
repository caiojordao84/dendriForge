use dendri_frontend_core::{BoardContext, LanguageFrontend};
use dendri_lang_micropython::MicropythonFrontend;

fn script(path: &str) -> String {
    let root = env!("CARGO_MANIFEST_DIR");
    let path = format!("{root}/../../docs/scripts/micropython/{path}");
    let source = std::fs::read_to_string(path).unwrap_or_default();
    assert!(!source.is_empty());
    source
}

#[test]
fn negative_lexical_probes_are_rejected() {
    let frontend = MicropythonFrontend::new();
    let context = BoardContext::esp32_devkitc_v4("negative_probes");
    for path in [
        "negative/neg-02-mixed-tabs-spaces.py",
        "negative/neg-03-invalid-line-continuation.py",
        "negative/neg-04-leading-zero-int.py",
        "negative/neg-05-invalid-int-separators.py",
    ] {
        assert!(frontend.parse(&script(path), &context).is_err(), "{path}");
    }
    for literal in ["0", "0x10", "0b101", "0o77", "1_000", "0x1a_2b"] {
        let source = format!("value = {literal}\n");
        assert!(frontend.parse(&source, &context).is_ok(), "{literal}");
    }
}

#[test]
fn problematic_modules_terminate() {
    let frontend = MicropythonFrontend::new();
    let context = BoardContext::esp32_devkitc_v4("hang_probes");
    for path in [
        "MPY-015/pneumatic_core.py",
        "MPY-020/sensor_node_core.py",
    ] {
        let result = frontend.parse(&script(path), &context);
        eprintln!("{path}: {:?}", result.as_ref().map(|output| output.value.program.pous.len()).map_err(|diags| diags.iter().take(2).map(|d| d.message.clone()).collect::<Vec<_>>()));
    }
}
