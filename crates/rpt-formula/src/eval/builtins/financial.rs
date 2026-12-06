//! Financial builtins — the time-value-of-money and depreciation functions. Argument order, the
//! `type` (0 = end of period, 1 = beginning) and `guess` defaults, and the cash-flow sign
//! convention (money paid out is negative) all follow the Excel/VB6 financial functions Crystal
//! mirrors.

use super::{bad_arg, mismatch, num_arg, opt_num};
use crate::eval::{Date, EvalError, Value};

/// The financial-family builtins. Wrapped by [`super::Builtin::Financial`] in the dispatch table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FinancialFn {
    Pmt,
    FV,
    PV,
    Npv,
    Irr,
    Rate,
    Ddb,
    Sln,
    Syd,
    Tbilleq,
    Tbillprice,
    Tbillyield,
}

/// Handle a financial builtin (routed here from [`super::call`]).
pub(super) fn call(b: FinancialFn, name: &str, args: &[Value]) -> Result<Value, EvalError> {
    use FinancialFn as B;
    match b {
        B::Pmt => {
            let (rate, nper, pv) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
            );
            let fv = opt_num(args, 3).unwrap_or(0.0);
            let typ = opt_num(args, 4).unwrap_or(0.0);
            Ok(Value::Number(pmt(rate, nper, pv, fv, typ)))
        }
        B::FV => {
            let (rate, nper, pmt_) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
            );
            let pv = opt_num(args, 3).unwrap_or(0.0);
            let typ = opt_num(args, 4).unwrap_or(0.0);
            Ok(Value::Number(fv(rate, nper, pmt_, pv, typ)))
        }
        B::PV => {
            let (rate, nper, pmt_) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
            );
            let fv_ = opt_num(args, 3).unwrap_or(0.0);
            let typ = opt_num(args, 4).unwrap_or(0.0);
            Ok(Value::Number(pv(rate, nper, pmt_, fv_, typ)))
        }
        B::Npv => {
            let rate = num_arg(name, args, 0)?;
            let flows = num_array(name, args.get(1))?;
            // Each cash flow is discounted from period 1 onward (Excel `NPV` convention).
            let n: f64 = flows
                .iter()
                .enumerate()
                .map(|(i, cf)| cf / (1.0 + rate).powi(i as i32 + 1))
                .sum();
            Ok(Value::Number(n))
        }
        B::Irr => {
            let flows = num_array(name, args.first())?;
            let guess = opt_num(args, 1).unwrap_or(0.1);
            // IRR discounts the first flow at period 0 (Excel convention), so the root of
            // `sum(cf[i] / (1+r)^i)` is what we solve for.
            let f = |r: f64| -> f64 {
                flows
                    .iter()
                    .enumerate()
                    .map(|(i, cf)| cf / (1.0 + r).powi(i as i32))
                    .sum()
            };
            solve(name, f, guess).map(Value::Number)
        }
        B::Rate => {
            let (nper, pmt_, pv_) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
            );
            let fv_ = opt_num(args, 3).unwrap_or(0.0);
            let typ = opt_num(args, 4).unwrap_or(0.0);
            let guess = opt_num(args, 5).unwrap_or(0.1);
            let f = |r: f64| tvm(r, nper, pmt_, pv_, fv_, typ);
            solve(name, f, guess).map(Value::Number)
        }
        B::Ddb => {
            let (cost, salvage, life, period) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
                num_arg(name, args, 3)?,
            );
            let factor = opt_num(args, 4).unwrap_or(2.0);
            Ok(Value::Number(ddb(cost, salvage, life, period, factor)))
        }
        B::Sln => {
            let (cost, salvage, life) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
            );
            if life == 0.0 {
                return Err(EvalError::DivideByZero);
            }
            Ok(Value::Number((cost - salvage) / life))
        }
        B::Syd => {
            let (cost, salvage, life, period) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
                num_arg(name, args, 3)?,
            );
            if life <= 0.0 {
                return Err(bad_arg(name, "life must be positive"));
            }
            Ok(Value::Number(
                (cost - salvage) * (life - period + 1.0) * 2.0 / (life * (life + 1.0)),
            ))
        }
        B::Tbilleq => {
            let days = bill_days(name, args)?;
            let discount = num_arg(name, args, 2)?;
            if discount <= 0.0 {
                return Err(bad_arg(name, "discount must be positive"));
            }
            // Bond-equivalent yield on the stated 360-day basis; the denominator vanishes at a
            // discount of exactly `360/days`, where the formula has no finite answer.
            let denom = 360.0 - discount * days;
            if denom == 0.0 {
                return Err(EvalError::DivideByZero);
            }
            Ok(Value::Number(365.0 * discount / denom))
        }
        B::Tbillprice => {
            let days = bill_days(name, args)?;
            let discount = num_arg(name, args, 2)?;
            if discount <= 0.0 {
                return Err(bad_arg(name, "discount must be positive"));
            }
            Ok(Value::Number(100.0 * (1.0 - discount * days / 360.0)))
        }
        B::Tbillyield => {
            let days = bill_days(name, args)?;
            let price = num_arg(name, args, 2)?;
            if price <= 0.0 {
                return Err(bad_arg(name, "price must be positive"));
            }
            // Unlike the other two, a bill that matures on the settlement date has nothing to
            // earn over, and the yield divides by that day count.
            if days == 0.0 {
                return Err(bad_arg(name, "maturity must be after settlement"));
            }
            Ok(Value::Number((100.0 - price) / price * (360.0 / days)))
        }
    }
}

/// The array-of-numbers argument shared by `NPV`/`IRR`.
fn num_array(name: &str, arg: Option<&Value>) -> Result<Vec<f64>, EvalError> {
    match arg {
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_number().ok_or_else(|| mismatch(name, v)))
            .collect(),
        Some(v) => Err(mismatch(name, v)),
        None => Err(bad_arg(name, "expects an array of cash flows")),
    }
}

/// The time-value-of-money identity, zero at the solved rate:
/// `pv·(1+r)ⁿ + pmt·(1+r·type)·((1+r)ⁿ−1)/r + fv`.
fn tvm(r: f64, nper: f64, pmt: f64, pv: f64, fv: f64, typ: f64) -> f64 {
    if r == 0.0 {
        pv + pmt * nper + fv
    } else {
        let p = (1.0 + r).powf(nper);
        pv * p + pmt * (1.0 + r * typ) * (p - 1.0) / r + fv
    }
}

fn pmt(rate: f64, nper: f64, pv: f64, fv: f64, typ: f64) -> f64 {
    if rate == 0.0 {
        -(pv + fv) / nper
    } else {
        let p = (1.0 + rate).powf(nper);
        -(pv * p + fv) * rate / ((1.0 + rate * typ) * (p - 1.0))
    }
}

fn fv(rate: f64, nper: f64, pmt: f64, pv: f64, typ: f64) -> f64 {
    if rate == 0.0 {
        -(pv + pmt * nper)
    } else {
        let p = (1.0 + rate).powf(nper);
        -(pv * p + pmt * (1.0 + rate * typ) * (p - 1.0) / rate)
    }
}

fn pv(rate: f64, nper: f64, pmt: f64, fv: f64, typ: f64) -> f64 {
    if rate == 0.0 {
        -(fv + pmt * nper)
    } else {
        let p = (1.0 + rate).powf(nper);
        -(fv + pmt * (1.0 + rate * typ) * (p - 1.0) / rate) / p
    }
}

/// Double-declining-balance depreciation for a single `period`: each period takes the lesser of the
/// declining-balance amount and the remaining depreciable value, so the balance never dips below
/// salvage.
fn ddb(cost: f64, salvage: f64, life: f64, period: f64, factor: f64) -> f64 {
    if life <= 0.0 {
        return 0.0;
    }
    let rate = factor / life;
    let mut book = cost;
    let mut dep = 0.0;
    let periods = period.max(0.0) as u64;
    for _ in 0..periods {
        dep = (book * rate).min((book - salvage).max(0.0));
        book -= dep;
    }
    dep
}

/// Newton's method (with a numeric derivative) for the rate at which `f` is zero — the engine used
/// by `IRR` and `Rate`. Fails cleanly if it does not converge.
fn solve(name: &str, f: impl Fn(f64) -> f64, guess: f64) -> Result<f64, EvalError> {
    const MAX_ITERS: usize = 128;
    const TOL: f64 = 1e-9;
    let mut r = guess;
    for _ in 0..MAX_ITERS {
        let y = f(r);
        if y.abs() < TOL {
            return Ok(r);
        }
        let h = 1e-6;
        let dy = (f(r + h) - f(r - h)) / (2.0 * h);
        if dy == 0.0 || !dy.is_finite() {
            break;
        }
        let next = r - y / dy;
        if !next.is_finite() {
            break;
        }
        if (next - r).abs() < TOL {
            return Ok(next);
        }
        r = next;
    }
    Err(bad_arg(name, "did not converge"))
}

/// The date view of an argument: a `Date`, or a `DateTime` read for its date, anything else a type
/// mismatch (Excel's `#VALUE!`). Same reading as the datetime family's own private reader — a bare
/// number is not taken as a date serial here either.
fn date_of(name: &str, v: &Value) -> Result<Date, EvalError> {
    match v {
        Value::Date(d) | Value::DateTime(d, _) => Ok(*d),
        other => Err(mismatch(name, other)),
    }
}

/// One of the two date arguments of a Treasury-bill function. `args` is already arity-checked, so
/// the missing case only names itself for whoever loosens that bound.
fn bill_date(name: &str, args: &[Value], i: usize) -> Result<Date, EvalError> {
    match args.get(i) {
        Some(v) => date_of(name, v),
        None => Err(bad_arg(name, "expects a settlement and a maturity date")),
    }
}

/// `DSM`, the day count all three Treasury-bill functions share: actual calendar days from
/// settlement to maturity. Both specs express it as "the number of days between settlement and
/// maturity computed according to the 360-days-per-year basis" (Basis 2, whose day count is the
/// Actual one — only the year length differs), and both truncate the arguments to whole dates
/// first, which reading a `DateTime` for its date does. A maturity before settlement, or more than
/// one calendar year after it, is outside every one of the three functions' constraints.
fn bill_days(name: &str, args: &[Value]) -> Result<f64, EvalError> {
    let settlement = bill_date(name, args, 0)?;
    let maturity = bill_date(name, args, 1)?;
    if maturity < settlement {
        return Err(bad_arg(name, "maturity must not come before settlement"));
    }
    if maturity > Date::new(settlement.year + 1, settlement.month, settlement.day) {
        return Err(bad_arg(
            name,
            "maturity must be within one year of settlement",
        ));
    }
    Ok((maturity.to_days() - settlement.to_days()) as f64)
}

#[cfg(test)]
mod tests {
    use crate::eval::{eval, EmptyContext, EvalError, Value};
    use crate::{parse, Syntax};

    fn run(src: &str) -> Result<Value, EvalError> {
        let (ast, diags) = parse(src, Syntax::Crystal);
        assert!(diags.is_empty(), "parse diagnostics for `{src}`: {diags:?}");
        eval(&ast, &EmptyContext)
    }
    fn num(src: &str) -> f64 {
        match run(src) {
            Ok(Value::Number(n)) => n,
            other => panic!("`{src}` → {other:?}"),
        }
    }
    fn approx(src: &str, expected: f64) {
        let got = num(src);
        assert!(
            (got - expected).abs() < 0.01,
            "`{src}` → {got}, expected ≈ {expected}"
        );
    }

    #[test]
    fn payment_and_annuity() {
        // A positive present value yields a negative payment (cash-out convention).
        approx("Pmt(0.05/12, 36, 10000)", -299.71);
        approx("FV(0.04/12, 60, -500)", 33149.49);
        // Zero-rate degenerate cases reduce to simple division.
        approx("Pmt(0, 10, 1000)", -100.0);
        approx("FV(0, 12, -100)", 1200.0);
        // PV is the inverse of FV under the same annuity.
        approx("PV(0, 10, -100)", 1000.0);
    }

    #[test]
    fn npv_and_irr() {
        approx("NPV(0.05, [1000, 2000, 1500, 1750])", 5501.93);
        // IRR of a cash-flow series with a sign change (default guess 0.1).
        approx("IRR([-1000, -500, 2000])", 0.1861);
    }

    #[test]
    fn rate_solves_for_the_periodic_rate() {
        // Inverse of the Pmt case: Pmt(0.05/12, 36, 10000) = -299.71, so the periodic
        // rate that produces that payment is 0.05/12.
        approx("Rate(36, -299.7085, 10000)", 0.05 / 12.0);
        // Paying back less (36 × 750 = 27000) than the 35000 borrowed implies a negative rate.
        approx("Rate(36, -750, 35000)", -0.0134);
    }

    #[test]
    fn depreciation() {
        approx("DDB(35000, 5000, 7, 5)", 2603.08);
        approx("SLN(30000, 7500, 10)", 2250.0);
        approx("SYD(30000, 7500, 10, 1)", 4090.91);
        approx("SYD(30000, 7500, 10, 10)", 409.09);
    }

    #[test]
    fn error_and_null_cases() {
        assert_eq!(run("SLN(1000, 100, 0)"), Err(EvalError::DivideByZero));
        // NPV/IRR need an array of cash flows, not a scalar.
        assert!(matches!(
            run("NPV(0.1, 5)"),
            Err(EvalError::TypeMismatch { .. })
        ));
    }

    /// A Treasury-bill assertion at the precision the formulas give: [`approx`]'s 0.01 window would
    /// let a wrong day count or a swapped 360/365 pass, and a rate that far off is exactly the bug.
    fn bill(src: &str, expected: f64) {
        let got = num(src);
        assert!(
            (got - expected).abs() < 1e-9,
            "`{src}` → {got}, expected ≈ {expected}"
        );
    }

    #[test]
    fn treasury_bill_examples_from_the_specs() {
        // Microsoft's worked example, three functions over the same terms: settlement 31 Mar 2008,
        // maturity 1 Jun 2008 — 62 days apart on the actual count. A 9% discount prices the bill at
        // 98.45 per 100, that price yields 9.14%, and a 9.14% discount is worth 9.42% bond-equivalent.
        bill("TBILLPRICE(Date(2008,3,31), Date(2008,6,1), 0.09)", 98.45);
        bill(
            "TBILLYIELD(Date(2008,3,31), Date(2008,6,1), 98.45)",
            0.091416962925343,
        );
        bill(
            "TBILLEQ(Date(2008,3,31), Date(2008,6,1), 0.0914)",
            0.094151493565943,
        );
    }

    #[test]
    fn treasury_bill_day_count_is_the_actual_one() {
        // Jan 1 to Mar 1 is 60 days across the leap year and 59 outside it; the price difference is
        // the whole evidence that the count is calendar days, not a 30-day-month one.
        bill(
            "TBILLPRICE(Date(2008,1,1), Date(2008,3,1), 0.04)",
            99.333_333_333_333_3,
        );
        bill(
            "TBILLPRICE(Date(2007,1,1), Date(2007,3,1), 0.04)",
            99.344_444_444_444_45,
        );
        // A bill maturing exactly one year out is still inside the constraint, and a leap year
        // gives it 366 days to earn over.
        bill("TBILLPRICE(Date(2008,1,1), Date(2009,1,1), 0.09)", 90.85);
        bill(
            "TBILLEQ(Date(2008,1,1), Date(2009,1,1), 0.09)",
            0.100440286186021,
        );
        // A 26-week bill: the same single formula, no second branch for the longer term.
        bill(
            "TBILLEQ(Date(2008,1,1), Date(2008,7,1), 0.05)",
            0.052009119407239,
        );
    }

    #[test]
    fn bill_price_and_yield_are_inverses() {
        // The price a discount buys back at is not the yield it earns: the yield divides by the
        // discounted price, so it is the discount over `1 − d·DSM/360`. Both sides of that identity
        // come from the same day count, which is what keeps the pair consistent.
        bill(
            "TBILLYIELD(Date(2008,3,31), Date(2008,6,1), \
             TBILLPRICE(Date(2008,3,31), Date(2008,6,1), 0.0914))",
            0.092861747078738,
        );
        // A bill priced above par pays less at maturity than it cost: a negative yield.
        bill(
            "TBILLYIELD(Date(2008,3,31), Date(2008,6,1), 101)",
            -0.057489619929735,
        );
    }

    #[test]
    fn treasury_bill_same_date_terms() {
        // Settlement on the maturity date is still a valid bill for price and bond-equivalent yield
        // (the discount simply has nothing to discount over); the yield function refuses it, since
        // its answer divides by that day count.
        bill("TBILLPRICE(Date(2008,3,31), Date(2008,3,31), 0.09)", 100.0);
        bill(
            "TBILLEQ(Date(2008,3,31), Date(2008,3,31), 0.05)",
            0.050694444444444,
        );
        assert!(matches!(
            run("TBILLYIELD(Date(2008,3,31), Date(2008,3,31), 98.45)"),
            Err(EvalError::BadArg(_))
        ));
    }

    #[test]
    fn treasury_bill_rejects_outside_their_constraints() {
        // A discount or price of zero (or less): nothing to discount, and a price that pays nothing.
        for src in [
            "TBILLEQ(Date(2008,3,31), Date(2008,6,1), 0)",
            "TBILLEQ(Date(2008,3,31), Date(2008,6,1), -0.01)",
            "TBILLPRICE(Date(2008,3,31), Date(2008,6,1), 0)",
            "TBILLYIELD(Date(2008,3,31), Date(2008,6,1), 0)",
            "TBILLYIELD(Date(2008,3,31), Date(2008,6,1), -1)",
        ] {
            assert!(
                matches!(run(src), Err(EvalError::BadArg(_))),
                "`{src}` should reject its rate argument"
            );
        }
        // Maturity before settlement, and a maturity more than one calendar year out, are outside
        // all three functions.
        for src in [
            "TBILLEQ(Date(2008,6,1), Date(2008,3,31), 0.09)",
            "TBILLPRICE(Date(2008,6,1), Date(2008,3,31), 0.09)",
            "TBILLYIELD(Date(2008,6,1), Date(2008,3,31), 98.45)",
            "TBILLEQ(Date(2008,1,1), Date(2009,1,2), 0.09)",
            "TBILLPRICE(Date(2008,1,1), Date(2009,1,2), 0.09)",
            "TBILLYIELD(Date(2008,1,1), Date(2009,1,2), 90.85)",
        ] {
            assert!(
                matches!(run(src), Err(EvalError::BadArg(_))),
                "`{src}` should reject its date pair"
            );
        }
        // A date that isn't a date — a string, or the serial number Excel would have taken — and a
        // wrong argument count.
        for src in [
            "TBILLEQ(\"1 Jun 2008\", Date(2008,6,1), 0.09)",
            "TBILLPRICE(Date(2008,3,31), 39562, 0.09)",
            "TBILLYIELD(Date(2008,3,31), Date(2008,6,1))",
            "TBILLEQ(Date(2008,3,31), Date(2008,6,1), 0.09, 0.1)",
        ] {
            assert!(
                matches!(
                    run(src),
                    Err(EvalError::TypeMismatch { .. }) | Err(EvalError::Arity { .. })
                ),
                "`{src}` should reject its arguments"
            );
        }
        // A 360-day bill at a full discount empties the bond-equivalent denominator; the formula has
        // no finite answer there, which is a divide-by-zero rather than an invented number.
        assert_eq!(
            run("TBILLEQ(Date(2008,1,1), Date(2008,12,26), 1)"),
            Err(EvalError::DivideByZero)
        );
    }
}
