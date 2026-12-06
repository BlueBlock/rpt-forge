#![no_main]

use libfuzzer_sys::fuzz_target;
use rpt_reader::Rpt;

fuzz_target!(|data: &[u8]| {
    if let Ok(rpt) = Rpt::read(data) {
        let _ = rpt.report().objects().count();
        let _ = rpt.decode_coverage();
        let _ = rpt.inventory();
        let _ = rpt.saved_data();
    }
});
