//! Property-based invariants for `rpt-format-value`:
//!
//! 1. **Civil / OLE / Julian calendar bijections and monotonicity** on `Date` and `Time`.
//! 2. **Number & currency formatting totality and sign-style invariants** across all `f64` classes
//!    (normal, subnormal, `-0.0`, `±Inf`, `NaN`) and format specs.
//! 3. **Picture parser & picture formatter totality** on arbitrary UTF-8 input and structured
//!    numeric picture strings.

use proptest::prelude::*;
use rpt_format_value::{
    format_currency, format_date_in, format_number, format_picture, format_time_in,
    parse_number_picture, CurrencyFormat, CurrencyPosition, Date, DateFormat, Locale,
    NegativeStyle, NumberFormat, Time, TimeFormat,
};

fn cfg() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

fn neg_style() -> impl Strategy<Value = NegativeStyle> {
    prop_oneof![
        Just(NegativeStyle::LeadingMinus),
        Just(NegativeStyle::Parens),
        Just(NegativeStyle::TrailingMinus),
    ]
}

fn cur_pos() -> impl Strategy<Value = CurrencyPosition> {
    prop_oneof![
        Just(CurrencyPosition::LeadingNoSpace),
        Just(CurrencyPosition::LeadingSpace),
        Just(CurrencyPosition::TrailingNoSpace),
        Just(CurrencyPosition::TrailingSpace),
    ]
}

fn any_f64_including_edge_cases() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<f64>(),
        Just(0.0),
        Just(-0.0),
        Just(f64::NAN),
        Just(f64::INFINITY),
        Just(f64::NEG_INFINITY),
        Just(f64::MIN),
        Just(f64::MAX),
        Just(f64::MIN_POSITIVE),
        Just(f64::EPSILON),
    ]
}

proptest! {
    #![proptest_config(cfg())]

    #[test]
    fn date_civil_ole_julian_round_trips_and_weekday_advances(z in -719_000i64..=2_000_000) {
        let d = Date::from_days(z);
        prop_assert_eq!(d.to_days(), z);
        prop_assert!((1..=12).contains(&d.month));
        prop_assert!((1..=31).contains(&d.day));

        let dow = d.day_of_week();
        prop_assert!((1..=7).contains(&dow));

        let next = Date::from_days(z + 1);
        prop_assert_eq!(next.day_of_week(), (dow % 7) + 1);
        prop_assert!(d < next);

        prop_assert_eq!(Date::from_ole_days(d.to_ole_days()), d);
        prop_assert_eq!(Date::from_julian_serial(d.to_julian_serial()), d);
    }

    #[test]
    fn time_seconds_wrap_and_round_trip(s in -1_000_000i64..=1_000_000) {
        let t = Time::from_seconds(s);
        prop_assert!(t.hour < 24);
        prop_assert!(t.minute < 60);
        prop_assert!(t.second < 60);
        prop_assert_eq!(t.to_seconds(), s.rem_euclid(86_400));
        prop_assert_eq!(Time::from_seconds(t.to_seconds()), t);
    }

    #[test]
    fn format_number_never_panics_on_any_f64(
        v in any_f64_including_edge_cases(),
        decimals in 0u32..=12,
        use_thousands in any::<bool>(),
        leading_zero in any::<bool>(),
        negative in neg_style(),
        suppress_if_zero in any::<bool>(),
    ) {
        let spec = NumberFormat {
            decimals,
            use_thousands,
            leading_zero,
            negative,
            suppress_if_zero,
            ..NumberFormat::default()
        };
        let _ = format_number(v, &spec);
    }

    #[test]
    fn format_number_negative_styles_wrap_strictly_negative_values(
        v in 1.0f64..1e12,
        decimals in 0u32..=6,
        use_thousands in any::<bool>(),
        negative in neg_style(),
    ) {
        let spec = NumberFormat {
            decimals,
            use_thousands,
            negative,
            ..NumberFormat::default()
        };
        let pos = format_number(v, &spec);
        let neg = format_number(-v, &spec);
        match negative {
            NegativeStyle::LeadingMinus => {
                prop_assert!(!pos.starts_with('-'));
                prop_assert!(neg.starts_with('-'));
                prop_assert_eq!(&neg[1..], pos.as_str());
            }
            NegativeStyle::TrailingMinus => {
                prop_assert!(!pos.ends_with('-'));
                prop_assert!(neg.ends_with('-'));
                prop_assert_eq!(&neg[..neg.len() - 1], pos.as_str());
            }
            NegativeStyle::Parens => {
                prop_assert!(!pos.starts_with('('));
                prop_assert!(neg.starts_with('(') && neg.ends_with(')'));
                prop_assert_eq!(&neg[1..neg.len() - 1], pos.as_str());
            }
        }
    }

    #[test]
    fn format_currency_never_panics_and_includes_symbol_for_nonzero(
        v in any_f64_including_edge_cases(),
        decimals in 0u32..=6,
        position in cur_pos(),
        negative in neg_style(),
    ) {
        let spec = CurrencyFormat {
            number: NumberFormat {
                decimals,
                negative,
                ..NumberFormat::default()
            },
            symbol: "$".into(),
            position,
        };
        let out = format_currency(v, &spec);
        if v.is_finite() && v.abs() >= 1.0 {
            prop_assert!(out.contains('$'), "currency output `{out}` missing symbol for {v}");
        }
    }

    #[test]
    fn numeric_picture_parser_round_trips_spec_fields(
        use_thousands in any::<bool>(),
        leading_zero in any::<bool>(),
        decimals in 0u32..=6,
    ) {
        let int_part = match (use_thousands, leading_zero) {
            (true, true) => "#,##0",
            (true, false) => "#,###",
            (false, true) => "0",
            (false, false) => "#",
        };
        let pic = if decimals == 0 {
            int_part.to_string()
        } else {
            format!("{int_part}.{}", "0".repeat(decimals as usize))
        };
        let parsed = parse_number_picture(&pic).expect("valid synthetic picture");
        prop_assert_eq!(parsed.use_thousands, use_thousands);
        prop_assert_eq!(parsed.leading_zero, leading_zero);
        prop_assert_eq!(parsed.decimals, decimals);
    }

    #[test]
    fn arbitrary_picture_and_locale_formatting_never_panic(
        pattern in proptest::collection::vec(any::<char>(), 0..48)
            .prop_map(|cs| cs.into_iter().collect::<String>()),
        z in -36_500i64..=100_000,
        s in 0i64..86_400,
    ) {
        let d = Date::from_days(z);
        let t = Time::from_seconds(s);
        let _ = parse_number_picture(&pattern);
        let _ = format_picture(Some(d), Some(t), &pattern);
        for tag in ["en-US", "en-GB", "de-DE", "fr-FR", "es-ES", "it-IT", "nb-NO"] {
            let loc = Locale::lookup(tag).expect("built-in locale");
            let _ = format_date_in(d, &DateFormat::default(), &loc);
            let _ = format_time_in(t, &TimeFormat::default(), &loc);
        }
    }
}
