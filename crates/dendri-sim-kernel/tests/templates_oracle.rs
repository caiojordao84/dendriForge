//! Hash-locked starter templates validation and independent-oracle verification
//! (`docs/ui/DESIGN.md` §7.2 / `F3`).

use dendri_files::list_locked_templates;
use dendri_project::load_project_str;
use dendri_sim_kernel::{ElectricalBackend, InputTimeline, KernelConfig, SimKernel};
use dendri_span::Severity;
use dendri_validate::{MemoryProfileCatalog, ValidateOptions, validate_project};
use dendri_vm::{AnalogReading, ElectricalDigitalLevel, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn assets_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

#[test]
fn all_locked_templates_match_sha256_and_validate_cleanly() {
    let templates = list_locked_templates(&assets_dir()).expect("locked templates");
    let files: Vec<&str> = templates.iter().map(|t| t.file.as_str()).collect();
    assert!(
        files.contains(&"uno-button-led.toml"),
        "missing uno-button-led.toml in templates.lock: {files:?}"
    );
    assert!(
        files.contains(&"uno-plc-cell.toml"),
        "missing uno-plc-cell.toml in templates.lock: {files:?}"
    );

    let catalog = MemoryProfileCatalog::builtin_reference();
    for template in &templates {
        let text = std::fs::read_to_string(&template.path).expect("read template");
        let project = load_project_str(&text, None).expect("locked template must parse");
        let bag = validate_project(&project, &catalog, &ValidateOptions::default());
        let errors: Vec<_> = bag
            .all()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert!(
            errors.is_empty(),
            "locked template `{}` has validation errors: {errors:?}",
            template.file
        );
    }
}

#[test]
fn uno_plc_cell_template_matches_independent_timing_oracle() {
    let templates = list_locked_templates(&assets_dir()).expect("locked templates");
    let cell = templates
        .iter()
        .find(|t| t.file == "uno-plc-cell.toml")
        .expect("uno-plc-cell.toml");
    let text = std::fs::read_to_string(&cell.path).expect("read template");
    let project = load_project_str(&text, None).expect("parse template");

    let build_timeline = || {
        let mut timeline = InputTimeline::new();
        // Pulse 1 on PLC Ia.0 (t=15ms..35ms -> CTU CV=1, Qa.0 stays false).
        timeline.push_digital(15_000, "plc", "Ia.0", ElectricalDigitalLevel::High);
        timeline.push_digital(35_000, "plc", "Ia.0", ElectricalDigitalLevel::Low);
        // Rising edge on Uno D2 at t=30ms -> fires OnBtnPress ISR while OB_MAIN sleeps!
        timeline.push_digital(30_000, "uno", "D2", ElectricalDigitalLevel::High);
        timeline.push_digital(45_000, "uno", "D2", ElectricalDigitalLevel::Low);
        // Pulse 2 on PLC Ia.0 (t=115ms..135ms -> CTU CV=2 >= PV -> Qa.0 latches true).
        timeline.push_digital(115_000, "plc", "Ia.0", ElectricalDigitalLevel::High);
        timeline.push_digital(135_000, "plc", "Ia.0", ElectricalDigitalLevel::Low);
        timeline
    };

    // Independent hand-computed timing oracle:
    // - At t=60ms: PLC booted=true, 1 start pulse seen (Qa.0=false), Uno ISR saw 1 press (btn_presses=1).
    // - At t=250ms: Uno completed 2 full 100ms blink cycles (blink_cycles=2), PLC saw 2nd pulse (Qa.0=true).
    let mut kernel_a =
        SimKernel::new(&project, KernelConfig::default(), build_timeline()).expect("kernel a");
    kernel_a.run_until(60_000).expect("run 60ms");
    assert_eq!(
        kernel_a.board_global("plc", "booted"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        kernel_a.board_global("uno", "btn_presses"),
        Some(&Value::Dint(1))
    );
    assert_eq!(
        kernel_a
            .snapshot()
            .boards
            .get("plc")
            .and_then(|b| b.digital_outputs.get("Qa.0")),
        Some(&false)
    );

    kernel_a.run_until(250_000).expect("run 250ms");
    assert_eq!(
        kernel_a.board_global("uno", "blink_cycles"),
        Some(&Value::Dint(2))
    );
    assert_eq!(
        kernel_a.board_global("uno", "btn_presses"),
        Some(&Value::Dint(1))
    );
    let snap_a = kernel_a.snapshot();
    assert_eq!(
        snap_a
            .boards
            .get("plc")
            .and_then(|b| b.digital_outputs.get("Qa.0")),
        Some(&true)
    );

    // Bit-identical deterministic replay check on an independent kernel instance.
    let mut kernel_b =
        SimKernel::new(&project, KernelConfig::default(), build_timeline()).expect("kernel b");
    kernel_b.run_until(250_000).expect("replay 250ms");
    assert_eq!(kernel_b.snapshot(), snap_a);
}

#[derive(Default)]
struct ShortPulse {
    time_us: u64,
    solves: Arc<Mutex<Vec<u64>>>,
}

impl ElectricalBackend for ShortPulse {
    fn set_board_digital_out(&mut self, _: &str, _: &str, _: bool) {}
    fn set_board_analog_out(&mut self, _: &str, _: &str, _: i32) {}
    fn set_board_pwm_out(&mut self, _: &str, _: &str, _: u32) {}
    fn set_external_digital(&mut self, _: &str, _: &str, _: ElectricalDigitalLevel) {}
    fn clear_external_digital(&mut self, _: &str, _: &str) {}
    fn set_external_analog(&mut self, _: &str, _: &str, _: AnalogReading) {}

    fn solve_at(&mut self, time_us: u64) {
        assert!(time_us >= self.time_us, "electrical time moved backwards");
        self.time_us = time_us;
        self.solves
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(time_us);
    }

    fn next_electrical_event_us(&self) -> Option<u64> {
        [100, 110].into_iter().find(|time| *time > self.time_us)
    }

    fn read_board_digital_in(&self, board: &str, pin: &str) -> ElectricalDigitalLevel {
        if board == "uno" && pin == "D2" && (100..110).contains(&self.time_us) {
            ElectricalDigitalLevel::High
        } else {
            ElectricalDigitalLevel::Low
        }
    }

    fn read_board_analog_in(&self, _: &str, _: &str) -> AnalogReading {
        AnalogReading {
            analog: 0,
            status: dendri_ast::AnalogStatus::Ok,
        }
    }
}

#[test]
fn backend_pulse_dispatches_one_irq_independent_of_observation_limits() {
    let text = std::fs::read_to_string(assets_dir().join("templates/uno-plc-cell.toml")).unwrap();
    let project = load_project_str(&text, None).unwrap();
    let run = |limits: &[u64]| {
        let pulse = ShortPulse::default();
        let solves = Arc::clone(&pulse.solves);
        let mut kernel = SimKernel::with_backend(
            &project,
            KernelConfig::default(),
            InputTimeline::new(),
            Box::new(pulse),
        )
        .unwrap();
        for &limit in limits {
            kernel.run_until(limit).unwrap();
        }
        assert_eq!(
            kernel.board_global("uno", "btn_presses"),
            Some(&Value::Dint(1))
        );
        let times = solves.lock().unwrap().clone();
        assert!(times.contains(&100) && times.contains(&110));
        (kernel.snapshot(), kernel.trace().clone(), times)
    };
    assert_eq!(run(&[1000]), run(&[25, 99, 100, 105, 110, 550, 1000]));
}
