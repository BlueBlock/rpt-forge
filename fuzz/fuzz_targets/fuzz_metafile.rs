#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = metafile::collect_emf(data);
    let _ = metafile::collect_wmf(data);
});
