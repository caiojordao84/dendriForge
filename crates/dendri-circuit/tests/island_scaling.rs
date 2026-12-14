use dendri_circuit::{
    CapacitorParams, Circuit, CircuitConfig, CircuitError, ComponentSpec, DiodeParams,
    ResistorParams, VoltageSourceDcParams,
};
#[cfg(feature = "performance-benchmarks")]
use std::time::Instant;

fn ladder(size: usize, sparse: bool, mixed: bool) -> Result<(Circuit, String), CircuitError> {
    let mut circuit = Circuit::new(CircuitConfig {
        sparse_min_unknowns: if sparse { Some(128) } else { None },
        ..CircuitConfig::default()
    });
    circuit.add_component("ground", ComponentSpec::Ground)?;
    circuit.add_component(
        "source",
        ComponentSpec::VoltageSourceDc(VoltageSourceDcParams::ideal(10.0)),
    )?;
    circuit.connect("source", "NEG", "ground", "GND");
    let mut previous = "source".to_owned();
    for index in 0..size {
        let id = format!("r{index:04}");
        circuit.add_component(&id, ComponentSpec::Resistor(ResistorParams::new(1_000.0)))?;
        circuit.connect(&previous, if index == 0 { "POS" } else { "B" }, &id, "A");
        previous = id;
    }
    circuit.connect(&previous, "B", "ground", "GND");
    let middle = format!("r{:04}", size / 2);
    if mixed {
        circuit.add_component(
            "cap",
            ComponentSpec::Capacitor(CapacitorParams::ideal(1e-6)),
        )?;
        circuit.connect("cap", "A", &middle, "A");
        circuit.connect("cap", "B", "ground", "GND");
        circuit.add_component("clamp", ComponentSpec::Diode(DiodeParams::led_red()))?;
        circuit.connect("clamp", "A", &middle, "A");
        circuit.connect("clamp", "K", "ground", "GND");
    }
    circuit.compile_topology();
    Ok((circuit, middle))
}

#[test]
fn sparse_islands_match_dense_dc_and_nonlinear_transient() {
    for mixed in [false, true] {
        let (mut dense, middle) = ladder(128, false, mixed).unwrap();
        let (mut sparse, _) = ladder(128, true, mixed).unwrap();
        for time_us in [0, 100, 1_000] {
            let a = dense.step_to(time_us);
            let b = sparse.step_to(time_us);
            assert!(a.faults.is_empty());
            assert_eq!(a, b);
            let expected = dense.terminal_voltage(&middle, "A");
            assert!((sparse.terminal_voltage(&middle, "A") - expected).abs() < 1e-10);
            if !mixed {
                assert!((expected - 5.0).abs() < 0.001);
            }
        }
    }
}

#[test]
#[cfg(feature = "performance-benchmarks")]
fn mna_island_scaling() {
    for size in [32, 64, 128, 256, 512] {
        let mut median = [0; 2];
        for (index, sparse) in [false, true].into_iter().enumerate() {
            let (mut circuit, middle) = ladder(size, sparse, false).unwrap();
            let _warm = circuit.solve_dc_op();
            let mut timings = Vec::new();
            for _ in 0..31 {
                let started = Instant::now();
                let report = circuit.solve_dc_op();
                timings.push(started.elapsed().as_nanos());
                assert!(report.faults.is_empty());
                assert!((circuit.terminal_voltage(&middle, "A") - 5.0).abs() < 0.001);
            }
            timings.sort_unstable();
            median[index] = timings[15];
        }
        println!(
            "size={size} dense_ns={} adaptive_ns={}",
            median[0], median[1]
        );
    }
}
