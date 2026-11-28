#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let report = dendri_files::fuzz_paths(data);
    assert!(
        report.violations.is_empty(),
        "dendri-files path confinement violation: {:?}",
        report.violations
    );
});
