//! Property-based invariants for `rpt-formula`:
//!
//! 1. **VM vs. tree-walker differential equivalence** over arbitrarily nested generated Crystal
//!    expressions (arithmetic, comparisons, boolean logic, `If/Then/Else`, string builtins,
//!    numeric builtins, and local variable bindings). Any divergence shrinks automatically to a
//!    minimal formula reproducer.
//! 2. **Algebraic & round-trip laws** (commutativity, double negation, string concatenation length,
//!    and `#date#` / `#datetime#` literal round-trips).
//! 3. **Parser/validator consistency** (`validate_str` matches `parse` + `validate` for arbitrary
//!    source strings under both Crystal and Basic syntax).

use proptest::prelude::*;

use crate::eval::{eval, Date, EmptyContext, Evaluator, MapContext, Time, Value};
use crate::{
    parse, parse_date_literal, validate, validate_str, RefKind, Syntax, ValidationContext,
};

fn cfg() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

/// NaN-aware value comparison so `Value::Number(NaN)` matches `Value::Number(NaN)` between the
/// bytecode VM and the tree-walking reference evaluator.
fn values_agree(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x.is_nan() && y.is_nan()) || x == y,
        (Value::Array(xs), Value::Array(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| values_agree(x, y))
        }
        _ => a == b,
    }
}

/// Generate a recursive numeric Crystal expression (leaves are small integers, decimals, or
/// bound fields; branches cover unary/binary ops, builtins, and conditional branches).
fn num_expr() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        (-500i32..=500).prop_map(|n| n.to_string()),
        Just("{t.x}".to_string()),
        Just("{t.y}".to_string()),
        Just("{t.zero}".to_string()),
    ];
    leaf.prop_recursive(4, 32, 3, |inner| {
        prop_oneof![
            inner.clone().prop_map(|e| format!("(-({e}))")),
            inner.clone().prop_map(|e| format!("Abs({e})")),
            inner.clone().prop_map(|e| format!("Sgn({e})")),
            inner.clone().prop_map(|e| format!("Int({e})")),
            inner.clone().prop_map(|e| format!("Truncate({e})")),
            (inner.clone(), 0u8..=3).prop_map(|(e, p)| format!("Round({e}, {p})")),
            (
                inner.clone(),
                prop_oneof![
                    Just("+"),
                    Just("-"),
                    Just("*"),
                    Just("/"),
                    Just("\\"),
                    Just("Mod")
                ],
                inner.clone(),
            )
                .prop_map(|(a, op, b)| format!("({a} {op} {b})")),
            (
                inner.clone(),
                prop_oneof![
                    Just("="),
                    Just("<>"),
                    Just("<"),
                    Just("<="),
                    Just(">"),
                    Just(">=")
                ],
                inner.clone(),
                inner.clone(),
                inner.clone(),
            )
                .prop_map(|(a, cmp, b, t, f)| format!("(If {a} {cmp} {b} Then {t} Else {f})")),
            (inner.clone(), inner.clone())
                .prop_map(|(init, body)| format!("(Local NumberVar v := {init}; v + ({body}))")),
        ]
    })
}

/// Generate a recursive boolean Crystal expression.
fn bool_expr() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        Just("True".to_string()),
        Just("False".to_string()),
        (
            num_expr(),
            prop_oneof![
                Just("="),
                Just("<>"),
                Just("<"),
                Just("<="),
                Just(">"),
                Just(">=")
            ],
            num_expr(),
        )
            .prop_map(|(a, cmp, b)| format!("({a} {cmp} {b})")),
    ];
    leaf.prop_recursive(3, 16, 2, |inner| {
        prop_oneof![
            inner.clone().prop_map(|e| format!("(Not {e})")),
            (
                inner.clone(),
                prop_oneof![Just("And"), Just("Or")],
                inner.clone()
            )
                .prop_map(|(a, op, b)| format!("({a} {op} {b})")),
            (inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(c, t, f)| format!("(If {c} Then {t} Else {f})")),
        ]
    })
}

/// Safe ASCII string characters (no quotes or control chars) for string-expression generation.
fn safe_ascii() -> impl Strategy<Value = String> {
    proptest::collection::vec(prop::sample::select(b"abcXYZ012 -_".to_vec()), 0..16)
        .prop_map(|bytes| String::from_utf8(bytes).expect("ASCII bytes"))
}

/// Generate a recursive string Crystal expression exercising concatenation and string builtins.
fn str_expr() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        safe_ascii().prop_map(|s| format!("\"{s}\"")),
        Just("{t.name}".to_string()),
    ];
    leaf.prop_recursive(3, 16, 2, |inner| {
        prop_oneof![
            (inner.clone(), inner.clone()).prop_map(|(a, b)| format!("({a} & {b})")),
            inner.clone().prop_map(|s| format!("UpperCase({s})")),
            inner.clone().prop_map(|s| format!("LowerCase({s})")),
            inner.clone().prop_map(|s| format!("Trim({s})")),
            (inner.clone(), 0i32..=8).prop_map(|(s, n)| format!("Left({s}, {n})")),
            (inner.clone(), 0i32..=8).prop_map(|(s, n)| format!("Right({s}, {n})")),
            (inner.clone(), 1i32..=8, 0i32..=8)
                .prop_map(|(s, start, len)| format!("Mid({s}, {start}, {len})")),
        ]
    })
}

fn days_in_month(year: i32, month: u8) -> u8 {
    let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => unreachable!(),
    }
}

fn valid_date() -> impl Strategy<Value = Date> {
    (1900i32..=2100, 1u8..=12).prop_flat_map(|(y, m)| {
        let max_d = days_in_month(y, m);
        (Just(y), Just(m), 1u8..=max_d).prop_map(|(y, m, d)| Date::new(y, m, d))
    })
}

fn valid_time() -> impl Strategy<Value = Time> {
    (0u8..24, 0u8..60, 0u8..60).prop_map(|(h, m, s)| Time::new(h, m, s))
}

fn assert_vm_matches_tree(src: &str, ctx: &MapContext) {
    let (ast, diags) = parse(src, Syntax::Crystal);
    assert!(
        diags.is_empty(),
        "generated formula failed to parse: `{src}` → {diags:?}"
    );
    let vm_res = eval(&ast, ctx);
    let tree_res = Evaluator::new(ctx).eval(&ast);
    match (&vm_res, &tree_res) {
        (Ok(v), Ok(t)) => assert!(
            values_agree(v, t),
            "VM vs tree-walker mismatch on `{src}`:\n  vm:   {v:?}\n  tree: {t:?}"
        ),
        (Err(_), Err(_)) => {}
        _ => panic!(
            "VM vs tree-walker error mismatch on `{src}`:\n  vm:   {vm_res:?}\n  tree: {tree_res:?}"
        ),
    }
}

proptest! {
    #![proptest_config(cfg())]

    #[test]
    fn vm_matches_tree_walker_on_numeric_expressions(
        expr in num_expr(),
        x in -100i32..=100,
        y in -100i32..=100,
    ) {
        let ctx = MapContext::default()
            .with_field(RefKind::Field, "t.x", Value::Number(f64::from(x)))
            .with_field(RefKind::Field, "t.y", Value::Number(f64::from(y)))
            .with_field(RefKind::Field, "t.zero", Value::Number(0.0));
        assert_vm_matches_tree(&expr, &ctx);
    }

    #[test]
    fn vm_matches_tree_walker_on_boolean_expressions(
        expr in bool_expr(),
        x in -50i32..=50,
        y in -50i32..=50,
    ) {
        let ctx = MapContext::default()
            .with_field(RefKind::Field, "t.x", Value::Number(f64::from(x)))
            .with_field(RefKind::Field, "t.y", Value::Number(f64::from(y)))
            .with_field(RefKind::Field, "t.zero", Value::Number(0.0));
        assert_vm_matches_tree(&expr, &ctx);
    }

    #[test]
    fn vm_matches_tree_walker_on_string_expressions(
        expr in str_expr(),
        name in safe_ascii(),
    ) {
        let ctx = MapContext::default()
            .with_field(RefKind::Field, "t.name", Value::Str(name));
        assert_vm_matches_tree(&expr, &ctx);
    }

    #[test]
    fn arithmetic_commutativity_and_double_negation(a in -10_000i32..=10_000, b in -10_000i32..=10_000) {
        let eval_num = |s: &str| {
            let (ast, diags) = parse(s, Syntax::Crystal);
            assert!(diags.is_empty());
            eval(&ast, &EmptyContext).unwrap()
        };
        prop_assert_eq!(eval_num(&format!("({a}) + ({b})")), eval_num(&format!("({b}) + ({a})")));
        prop_assert_eq!(eval_num(&format!("({a}) * ({b})")), eval_num(&format!("({b}) * ({a})")));
        prop_assert_eq!(eval_num(&format!("-(-({a}))")), Value::Number(f64::from(a)));
    }

    #[test]
    fn string_concat_length_is_additive(a in safe_ascii(), b in safe_ascii()) {
        let src = format!("Length(\"{a}\" & \"{b}\")");
        let (ast, diags) = parse(&src, Syntax::Crystal);
        prop_assert!(diags.is_empty());
        let expected = (a.chars().count() + b.chars().count()) as f64;
        prop_assert_eq!(eval(&ast, &EmptyContext).unwrap(), Value::Number(expected));
    }

    #[test]
    fn date_and_datetime_literals_round_trip(d in valid_date(), t in valid_time()) {
        let iso = format!("#{:04}-{:02}-{:02}#", d.year, d.month, d.day);
        prop_assert_eq!(parse_date_literal(&iso).unwrap(), Value::Date(d));

        let mdy = format!("#{}/{}/{:04}#", d.month, d.day, d.year);
        prop_assert_eq!(parse_date_literal(&mdy).unwrap(), Value::Date(d));

        let dt = format!(
            "#{:04}-{:02}-{:02} {:02}:{:02}:{:02}#",
            d.year, d.month, d.day, t.hour, t.minute, t.second
        );
        prop_assert_eq!(parse_date_literal(&dt).unwrap(), Value::DateTime(d, t));
    }

    #[test]
    fn validate_str_agrees_with_parse_then_validate(
        src in proptest::collection::vec(any::<char>(), 0..64)
            .prop_map(|cs| cs.into_iter().collect::<String>()),
    ) {
        let ctx = ValidationContext::default();
        for syntax in [Syntax::Crystal, Syntax::Basic] {
            let (ast, mut expected) = parse(&src, syntax);
            expected.extend(validate(&ast, &ctx));
            prop_assert_eq!(validate_str(&src, syntax, &ctx), expected);
        }
    }
}
