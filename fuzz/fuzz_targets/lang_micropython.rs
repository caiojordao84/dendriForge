#![no_main]

use dendri_frontend_core::{BoardContext, LanguageFrontend};
use dendri_lang_micropython::MicropythonFrontend;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data) {
        let fe = MicropythonFrontend::new();
        let ctx = BoardContext::esp32_devkitc_v4("fuzz_esp32");
        if let Ok(parsed) = fe.parse(src, &ctx) {
            let _ = fe.emit(&parsed.value, &ctx);
        }
    }
});
