#![no_main]

use libfuzzer_sys::fuzz_target;
use rpt_formula::eval::{eval, MapContext};
use rpt_formula::{parse, parse_date_literal, references, validate, Syntax, ValidationContext};

fuzz_target!(|data: &[u8]| {
    let Ok(src) = std::str::from_utf8(data) else {
        return;
    };
    if src.len() > 8192 {
        return;
    }
    let val_ctx = ValidationContext::default();
    let eval_ctx = MapContext::default();
    for syntax in [Syntax::Crystal, Syntax::Basic] {
        let (ast, _diags) = parse(src, syntax);
        let _ = validate(&ast, &val_ctx);
        let _ = eval(&ast, &eval_ctx);
    }
    let _ = references(src).count();
    let _ = parse_date_literal(src);
});
