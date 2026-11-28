//! Feed path bytes from stdin through confinement and report any escape.
//!
//! Exit 0 when every accepted path stays inside the temporary root.
//! Exit 1 when a path escapes.
//! Exit 2 when stdin cannot be read.

use std::io::{self, Read, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut data = Vec::new();
    if let Err(error) = io::stdin().read_to_end(&mut data) {
        let _ = writeln!(io::stderr(), "fuzz read failed: {error}");
        return ExitCode::from(2);
    }
    let report = dendri_files::fuzz_paths(&data);
    if report.violations.is_empty() {
        let _ = writeln!(
            io::stdout(),
            "checked {} confined {} refused {}",
            report.checked,
            report.confined,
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
