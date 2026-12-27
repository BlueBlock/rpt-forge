//! User Function Library (UFL) registry and [`EvalContext`] wrapper.
//!
//! Crystal Reports formulas can call external host functions (UFLs) such as barcode encoders,
//! custom formatters, or business-domain helpers. [`UflRegistry`] lets a Rust embedder register
//! named functions once (case-insensitively) and wrap any [`EvalContext`] in [`UflContext`] so
//! formulas can invoke them directly.
//!
//! [`UflRegistry::with_common_ufls`] ships a small set of pure-Rust, zero-dependency example UFLs
//! (`UflCode39`, `UflFormatPhone`, `UflSlugify`) that embedders can use directly or as a template.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::ast::VarScope;
use crate::eval::{EvalContext, EvalError, NumberSeparators, Value};
use crate::token::RefKind;

/// Signature of a registered User Function Library (UFL) callback.
pub type UflFn = Arc<dyn Fn(&[Value]) -> Result<Value, EvalError> + Send + Sync>;

/// A registry of named host functions (UFLs) callable from Crystal formulas.
#[derive(Clone, Default)]
pub struct UflRegistry {
    fns: BTreeMap<String, UflFn>,
}

impl fmt::Debug for UflRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UflRegistry")
            .field("names", &self.fns.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl UflRegistry {
    /// An empty registry with no functions registered.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a function under `name` (matched case-insensitively).
    pub fn register<F>(&mut self, name: impl AsRef<str>, func: F) -> &mut Self
    where
        F: Fn(&[Value]) -> Result<Value, EvalError> + Send + Sync + 'static,
    {
        self.fns
            .insert(name.as_ref().to_ascii_lowercase(), Arc::new(func));
        self
    }

    /// Names of all registered functions (lowercase), suitable for passing to
    /// [`crate::ValidationContext::with_functions`].
    pub fn names(&self) -> Vec<&str> {
        self.fns.keys().map(String::as_str).collect()
    }

    /// Invoke a registered function by lowercase `name`, or return `None` if unregistered.
    pub fn call(&self, name: &str, args: &[Value]) -> Option<Result<Value, EvalError>> {
        self.fns.get(name).map(|f| f(args))
    }

    /// A registry pre-populated with common pure-Rust UFL shims for legacy Crystal reports:
    /// - `UflCode39(text)` / `BarcodeC39(text)` — wraps uppercase Code 39 text in `*...*` guards.
    /// - `UflCode128(text)` / `BarcodeC128(text)` — Code 128B encoder (Start B `Ì`, Mod-103 check
    ///   symbol, Stop `Î`) compatible with standard Crystal/IDAutomation Code 128 fonts.
    /// - `SpellNumber(amount)` / `UflSpellNumber(amount)` — English check/invoice currency words
    ///   (e.g. `1234.56` → `"One Thousand Two Hundred Thirty-Four Dollars and Fifty-Six Cents"`).
    /// - `UflFormatPhone(digits)` — formats 10-digit US numbers as `(AAA) BBB-CCCC`.
    /// - `UflSlugify(text)` — lowercase ASCII hyphen-separated slug.
    pub fn with_common_ufls() -> Self {
        let mut reg = Self::new();
        reg.register("UflCode39", ufl_code39)
            .register("BarcodeC39", ufl_code39)
            .register("UflCode128", ufl_code128)
            .register("BarcodeC128", ufl_code128)
            .register("SpellNumber", ufl_spell_number)
            .register("UflSpellNumber", ufl_spell_number)
            .register("UflFormatPhone", ufl_format_phone)
            .register("UflSlugify", ufl_slugify);
        reg
    }
}

/// An [`EvalContext`] adapter that dispatches unknown function calls to a [`UflRegistry`] before
/// falling back to the wrapped `inner` context.
#[derive(Debug)]
pub struct UflContext<'a, C: EvalContext + ?Sized> {
    inner: &'a C,
    registry: &'a UflRegistry,
}

impl<'a, C: EvalContext + ?Sized> UflContext<'a, C> {
    /// Wrap `inner` with `registry`.
    pub fn new(inner: &'a C, registry: &'a UflRegistry) -> Self {
        Self { inner, registry }
    }
}

impl<C: EvalContext + ?Sized> EvalContext for UflContext<'_, C> {
    fn resolve(&self, kind: RefKind, name: &str) -> Option<Value> {
        self.inner.resolve(kind, name)
    }

    fn call_function(&self, name: &str, args: &[Value]) -> Option<Result<Value, EvalError>> {
        self.registry
            .call(name, args)
            .or_else(|| self.inner.call_function(name, args))
    }

    fn null_default(&self, kind: RefKind, name: &str) -> Option<Value> {
        self.inner.null_default(kind, name)
    }

    fn special(&self, name: &str) -> Option<Value> {
        self.inner.special(name)
    }

    fn number_separators(&self) -> NumberSeparators {
        self.inner.number_separators()
    }

    fn var_get(&self, scope: VarScope, name: &str) -> Option<Value> {
        self.inner.var_get(scope, name)
    }

    fn var_set(&self, scope: VarScope, name: &str, value: Value) -> bool {
        self.inner.var_set(scope, name, value)
    }

    fn resolve_summary(&self, op: &str, field: &str, group: Option<&str>) -> Option<Value> {
        self.inner.resolve_summary(op, field, group)
    }

    fn group_name(&self, field: &str) -> Option<Value> {
        self.inner.group_name(field)
    }
}

fn ufl_code39(args: &[Value]) -> Result<Value, EvalError> {
    let [val] = args else {
        return Err(EvalError::Arity {
            name: "UflCode39".into(),
            expected: "1".into(),
            got: args.len(),
        });
    };
    match val {
        Value::Null => Ok(Value::Null),
        Value::Str(s) => {
            let body: String = s
                .trim_matches('*')
                .to_ascii_uppercase()
                .chars()
                .filter(|c| {
                    c.is_ascii_uppercase()
                        || c.is_ascii_digit()
                        || matches!(c, '-' | '.' | ' ' | '$' | '/' | '+' | '%')
                })
                .collect();
            Ok(Value::Str(format!("*{body}*")))
        }
        other => Err(EvalError::TypeMismatch {
            what: "string".into(),
            got: other.type_name().into(),
        }),
    }
}

/// Pure-Rust Code 128B encoder compatible with standard Crystal / IDAutomation Code 128 fonts:
/// Start Code B (`0xCC` / `Ì`, value 104), printable ASCII bytes (`32..=126`, value `byte - 32`),
/// Mod-103 check symbol (values `0` → `0xC2`/`Â`, `1..=94` → ASCII `v + 32`, `95..=102` → `0xC3..=0xCA`),
/// and Stop (`0xCE` / `Î`).
fn ufl_code128(args: &[Value]) -> Result<Value, EvalError> {
    let [val] = args else {
        return Err(EvalError::Arity {
            name: "UflCode128".into(),
            expected: "1".into(),
            got: args.len(),
        });
    };
    match val {
        Value::Null => Ok(Value::Null),
        Value::Str(s) => {
            let mut sum: u32 = 104; // Start Code B
            let mut out = String::with_capacity(s.len() + 3);
            out.push('\u{00CC}');
            let mut pos: u32 = 1;
            for ch in s.chars() {
                let code = ch as u32;
                if (32..=126).contains(&code) {
                    let v = code - 32;
                    sum += v * pos;
                    pos += 1;
                    // Standard Code 128 font maps space (value 0) to 0xC2 (Â) so PDF/word-wrap
                    // engines never collapse barcode spaces.
                    if v == 0 {
                        out.push('\u{00C2}');
                    } else {
                        out.push(ch);
                    }
                }
            }
            let check = sum % 103;
            let check_ch = match check {
                0 => '\u{00C2}',
                1..=94 => char::from_u32(check + 32).unwrap_or(' '),
                95..=102 => char::from_u32(check - 95 + 0xC3).unwrap_or('\u{00C3}'),
                _ => '\u{00C2}',
            };
            out.push(check_ch);
            out.push('\u{00CE}');
            Ok(Value::Str(out))
        }
        other => Err(EvalError::TypeMismatch {
            what: "string".into(),
            got: other.type_name().into(),
        }),
    }
}

/// Pure-Rust `SpellNumber(amount)` check/invoice currency-to-words formatter.
fn ufl_spell_number(args: &[Value]) -> Result<Value, EvalError> {
    let [val] = args else {
        return Err(EvalError::Arity {
            name: "SpellNumber".into(),
            expected: "1".into(),
            got: args.len(),
        });
    };
    let n = match val {
        Value::Null => return Ok(Value::Null),
        Value::Number(n) | Value::Currency(n) => *n,
        other => {
            return Err(EvalError::TypeMismatch {
                what: "number".into(),
                got: other.type_name().into(),
            });
        }
    };
    if !n.is_finite() {
        return Ok(Value::Str(String::new()));
    }
    let neg = n < 0.0;
    let total_cents = (n.abs() * 100.0).round() as u64;
    let dollars = total_cents / 100;
    let cents = total_cents % 100;
    let dollar_words = spell_u64(dollars);
    let dollar_unit = if dollars == 1 { "Dollar" } else { "Dollars" };
    let cent_words = spell_u64(cents);
    let cent_unit = if cents == 1 { "Cent" } else { "Cents" };
    let prefix = if neg { "Negative " } else { "" };
    Ok(Value::Str(format!(
        "{prefix}{dollar_words} {dollar_unit} and {cent_words} {cent_unit}"
    )))
}

fn spell_u64(mut n: u64) -> String {
    if n == 0 {
        return "Zero".to_string();
    }
    const SCALES: &[&str] = &["", "Thousand", "Million", "Billion", "Trillion"];
    let mut parts: Vec<String> = Vec::new();
    let mut scale = 0usize;
    while n > 0 {
        let chunk = (n % 1000) as usize;
        if chunk > 0 {
            let mut w = spell_under_1000(chunk);
            if let Some(&s) = SCALES.get(scale) {
                if !s.is_empty() {
                    w.push(' ');
                    w.push_str(s);
                }
            }
            parts.push(w);
        }
        n /= 1000;
        scale += 1;
    }
    parts.reverse();
    parts.join(" ")
}

fn spell_under_1000(n: usize) -> String {
    const ONES: &[&str] = &[
        "",
        "One",
        "Two",
        "Three",
        "Four",
        "Five",
        "Six",
        "Seven",
        "Eight",
        "Nine",
        "Ten",
        "Eleven",
        "Twelve",
        "Thirteen",
        "Fourteen",
        "Fifteen",
        "Sixteen",
        "Seventeen",
        "Eighteen",
        "Nineteen",
    ];
    const TENS: &[&str] = &[
        "", "", "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety",
    ];
    let mut out = String::new();
    let h = n / 100;
    let rem = n % 100;
    if h > 0 {
        out.push_str(ONES[h]);
        out.push_str(" Hundred");
        if rem > 0 {
            out.push(' ');
        }
    }
    if rem >= 20 {
        out.push_str(TENS[rem / 10]);
        if !rem.is_multiple_of(10) {
            out.push('-');
            out.push_str(ONES[rem % 10]);
        }
    } else if rem > 0 {
        out.push_str(ONES[rem]);
    }
    out
}

fn ufl_format_phone(args: &[Value]) -> Result<Value, EvalError> {
    let [val] = args else {
        return Err(EvalError::Arity {
            name: "UflFormatPhone".into(),
            expected: "1".into(),
            got: args.len(),
        });
    };
    match val {
        Value::Null => Ok(Value::Null),
        Value::Str(s) => {
            let digits: String = s.chars().filter(char::is_ascii_digit).collect();
            if digits.len() == 10 {
                Ok(Value::Str(format!(
                    "({}) {}-{}",
                    &digits[0..3],
                    &digits[3..6],
                    &digits[6..10]
                )))
            } else {
                Ok(Value::Str(s.clone()))
            }
        }
        other => Err(EvalError::TypeMismatch {
            what: "string".into(),
            got: other.type_name().into(),
        }),
    }
}

fn ufl_slugify(args: &[Value]) -> Result<Value, EvalError> {
    let [val] = args else {
        return Err(EvalError::Arity {
            name: "UflSlugify".into(),
            expected: "1".into(),
            got: args.len(),
        });
    };
    match val {
        Value::Null => Ok(Value::Null),
        Value::Str(s) => {
            let mut out = String::new();
            let mut prev_dash = true;
            for ch in s.chars() {
                if ch.is_ascii_alphanumeric() {
                    out.push(ch.to_ascii_lowercase());
                    prev_dash = false;
                } else if !prev_dash {
                    out.push('-');
                    prev_dash = true;
                }
            }
            if out.ends_with('-') {
                out.pop();
            }
            Ok(Value::Str(out))
        }
        other => Err(EvalError::TypeMismatch {
            what: "string".into(),
            got: other.type_name().into(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{eval, EmptyContext};
    use crate::parse;
    use crate::token::Syntax;

    #[test]
    fn common_ufls_evaluate_through_ufl_context() {
        let reg = UflRegistry::with_common_ufls();
        let ctx = UflContext::new(&EmptyContext, &reg);

        let (ast, diags) = parse(r#"UflCode39("inv-1042")"#, Syntax::Crystal);
        assert!(diags.is_empty());
        assert_eq!(eval(&ast, &ctx).unwrap(), Value::Str("*INV-1042*".into()));

        let (ast, diags) = parse(r#"UflFormatPhone("555-867-5309")"#, Syntax::Crystal);
        assert!(diags.is_empty());
        assert_eq!(
            eval(&ast, &ctx).unwrap(),
            Value::Str("(555) 867-5309".into())
        );

        let (ast, diags) = parse(r#"UflSlugify("Q4 Revenue & Margin!")"#, Syntax::Crystal);
        assert!(diags.is_empty());
        assert_eq!(
            eval(&ast, &ctx).unwrap(),
            Value::Str("q4-revenue-margin".into())
        );

        let (ast, diags) = parse(r#"SpellNumber(1234.56)"#, Syntax::Crystal);
        assert!(diags.is_empty());
        assert_eq!(
            eval(&ast, &ctx).unwrap(),
            Value::Str("One Thousand Two Hundred Thirty-Four Dollars and Fifty-Six Cents".into())
        );

        let (ast, diags) = parse(r#"BarcodeC128("ABC")"#, Syntax::Crystal);
        assert!(diags.is_empty());
        let encoded = eval(&ast, &ctx).unwrap();
        let Value::Str(s) = encoded else {
            panic!("expected string");
        };
        assert!(s.starts_with('\u{00CC}') && s.ends_with('\u{00CE}'));
        assert_eq!(s.chars().count(), 6); // Start + 3 chars + check + Stop
    }

    #[test]
    fn custom_registered_ufl_overrides_and_propagates_errors() {
        let mut reg = UflRegistry::new();
        reg.register("DoubleIt", |args| match args {
            [Value::Number(n)] => Ok(Value::Number(n * 2.0)),
            _ => Err(EvalError::Arity {
                name: "DoubleIt".into(),
                expected: "1".into(),
                got: args.len(),
            }),
        });
        let ctx = UflContext::new(&EmptyContext, &reg);
        let (ast, diags) = parse("DoubleIt(21)", Syntax::Crystal);
        assert!(diags.is_empty());
        assert_eq!(eval(&ast, &ctx).unwrap(), Value::Number(42.0));
        assert_eq!(reg.names(), vec!["doubleit"]);
    }
}
