//! Feed one operation sequence from stdin to `dendri-wm` and report invariant breaks.
//!
//! Exit 0 when every applied step still satisfies the tiling invariants.
//! Exit 1 when a step reports an invariant violation.
//! Exit 2 when stdin cannot be read.

use std::io::{self, Read, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut data = Vec::new();
    if let Err(error) = io::stdin().read_to_end(&mut data) {
        let _ = writeln!(io::stderr(), "fuzz read failed: {error}");
        return ExitCode::from(2);
    }
    let (_shell, report) = dendri_wm::fuzz_operation_sequence(&data);
    if report.violations.is_empty() {
        let _ = writeln!(
            io::stdout(),
            "applied {} refused {}",
            report.applied,
            report.refused
        );
        ExitCode::SUCCESS
    } else {
        for violation in &report.violations {
            let _ = writeln!(io::stderr(), "{violation}");
        }
        ExitCode::from(1)
    }
}
