use dendri_physics::runtime::{RuntimeBackend, digital_wire_notices};
use dendri_project::load_project_str;
use dendri_sim_kernel::{InputTimeline, KernelConfig};
use dendri_validate::{ValidateOptions, validate_for_execution};

#[test]
fn shared_runtime_matches_whole_run_and_desktop_slices() {
    let source = include_str!("fixtures/runtime-parity.toml");
    let project = load_project_str(source, None).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let catalog = dendri_assets::execution_catalog(&root, &root.join("assets"));
    let (diagnostics, validated) =
        validate_for_execution(&project, catalog.as_ref(), &ValidateOptions::default());
    let validated = validated.unwrap_or_else(|| panic!("{:?}", diagnostics.all()));
    let (mut whole, headless) =
        RuntimeBackend::install(&validated, KernelConfig::default(), InputTimeline::new()).unwrap();
    let (mut sliced, desktop) =
        RuntimeBackend::install(&validated, KernelConfig::default(), InputTimeline::new()).unwrap();
    whole.run_until(60_000).unwrap();
    for time in [20_000, 40_000, 60_000] {
        sliced.run_until(time).unwrap();
    }

    assert_eq!(whole.snapshot(), sliced.snapshot());
    assert_eq!(
        whole.trace().iter().collect::<Vec<_>>(),
        sliced.trace().iter().collect::<Vec<_>>()
    );
    let pico = &whole.snapshot().boards["pico"];
    assert_eq!(
        pico.digital_outputs.get("GP16"),
        Some(&true),
        "UART receive handler"
    );
    assert!(pico.pwm_outputs["GP15"] > 0);
    let plant = desktop.telemetry();
    let voltage = plant.pin_voltages["pico.GP26"];
    assert!(
        (voltage - 1.65).abs() < 0.02,
        "loaded ADC voltage {voltage}"
    );
    assert!(plant.physics["valve"]["spool_pos"] > 0.5);
    assert!(plant.physics["cylinder"]["stroke_norm"] > 0.0);
    assert_eq!(plant.physics, headless.telemetry().physics);
    assert_eq!(headless.take_serial(), vec!["ready\n"]);
    assert!(headless.notices().is_empty(), "{:?}", headless.notices());
    assert_eq!(digital_wire_notices(&project).len(), 3);
}
