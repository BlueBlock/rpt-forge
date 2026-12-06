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
    Db,
    Mirr,
    Xnpv,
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
        B::Db => Ok(Value::Number(db(name, args)?)),
        B::Mirr => {
            let flows = num_array(name, args.first())?;
            let (frate, rrate) = (num_arg(name, args, 1)?, num_arg(name, args, 2)?);
            Ok(Value::Number(mirr(&flows, frate, rrate)?))
        }
        B::Xnpv => {
            let rate = num_arg(name, args, 0)?;
            let flows = num_array(name, args.get(1))?;
            let dates = date_array(name, args.get(2))?;
            Ok(Value::Number(xnpv(name, rate, &flows, &dates)?))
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

/// Fixed-declining-balance depreciation for one `period` — Excel's `DB`. The rate is fixed once,
/// at `1 − (salvage / cost)^(1/life)` **rounded to three decimal places**; the first period covers
/// only `month` of its year; the period after the life (`life + 1`, which exists only when the
/// first year was short) takes the months left over. Every other period is that rate on what has
/// not been depreciated yet.
///
/// Excel's `#NUM!` conditions all become [`EvalError::BadArg`] here, since the engine has no
/// `#NUM!`. A zero cost is folded into the positive-cost check rather than allowed to form a rate
/// from `salvage / 0`. A fractional `period` reads as the whole period it falls in, the same
/// reading [`ddb`] uses. With a full first year (`month` = 12, the default) there is no short tail,
/// so the schedule stops at `life` — Excel's rule for a period past `life` when `month` is omitted.
fn db(name: &str, args: &[Value]) -> Result<f64, EvalError> {
    let (cost, salvage, life, period) = (
        num_arg(name, args, 0)?,
        num_arg(name, args, 1)?,
        num_arg(name, args, 2)?,
        num_arg(name, args, 3)?,
    );
    let month = opt_num(args, 4).unwrap_or(12.0);
    if cost <= 0.0 {
        return Err(bad_arg(name, "cost must be positive"));
    }
    if salvage < 0.0 {
        return Err(bad_arg(name, "salvage must not be negative"));
    }
    if life <= 0.0 {
        return Err(bad_arg(name, "life must be positive"));
    }
    if period < 1.0 {
        return Err(bad_arg(name, "period must be at least 1"));
    }
    if month <= 0.0 || month > 12.0 {
        return Err(bad_arg(name, "month must be between 1 and 12"));
    }
    // A period past the end of the schedule is Excel's `#NUM!`. With a full first year the
    // schedule is exactly `life` periods; a short first year leaves an extra short period.
    let p = period.trunc();
    if p > life + 1.0 || (month == 12.0 && p > life) {
        return Err(bad_arg(name, "period is past the end of the schedule"));
    }

    // Excel rounds the rate itself to three places before applying it, so the whole series runs on
    // that rounded number, not on the unrounded root.
    let rate = ((1.0 - (salvage / cost).powf(1.0 / life)) * 1000.0).round() / 1000.0;

    let first = cost * rate * month / 12.0;
    if p == 1.0 {
        return Ok(first);
    }
    // What is still undepreciated at the start of the period: that balance falls geometrically
    // from `cost − first`, so it has a closed form instead of a walk back through `p − 1` periods.
    let base = (cost - first) * (1.0 - rate).powf(p - 2.0);
    if p == life + 1.0 && month < 12.0 {
        Ok(base * rate * (12.0 - month) / 12.0)
    } else {
        Ok(base * rate)
    }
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

/// The modified internal rate of return — Excel's `MIRR`. Every outlay is discounted back to the
/// start at `frate`, every receipt compounded forward to the end at `rrate`, and the single rate
/// that grows the resulting present value into the resulting future value over `n = len − 1`
/// periods is the answer. The schedule needs at least one payment and one receipt: without them
/// Excel reports `#DIV/0!`, which is [`EvalError::DivideByZero`] here, and that same guard is what
/// keeps `n` at least one and the ratio positive — `fv` comes only from receipts, `-pv` only from
/// payments.
fn mirr(flows: &[f64], frate: f64, rrate: f64) -> Result<f64, EvalError> {
    if !flows.iter().any(|c| *c < 0.0) || !flows.iter().any(|c| *c > 0.0) {
        return Err(EvalError::DivideByZero);
    }
    let n = flows.len() as f64 - 1.0;
    let mut pv = 0.0;
    let mut fv = 0.0;
    for (i, cf) in flows.iter().copied().enumerate() {
        let i = i as f64;
        if cf < 0.0 {
            pv += cf / (1.0 + frate).powf(i);
        } else {
            // A receipt sits `n − i` periods short of the end, so its position in the schedule
            // matters even though the rate is the same for every one of them.
            fv += cf * (1.0 + rrate).powf(n - i);
        }
    }
    Ok((fv / -pv).powf(1.0 / n) - 1.0)
}

/// Net present value of cash flows at their own dates — Excel's `XNPV`. Each flow is discounted by
/// the whole days between its date and the **first** date, on a 365-day year, so a flow on the
/// start date is never discounted and a leap year contributes 366 days. The flows may be listed in
/// any order as long as no date runs before the first one (Excel's `#NUM!`), and the two schedules
/// must line up (also `#NUM!`); an empty schedule has no start date to discount from at all.
fn xnpv(name: &str, rate: f64, flows: &[f64], dates: &[Date]) -> Result<f64, EvalError> {
    if flows.is_empty() {
        return Err(bad_arg(name, "values must contain at least one cash flow"));
    }
    if flows.len() != dates.len() {
        return Err(bad_arg(name, "values and dates must have the same length"));
    }
    let start = dates[0].to_days();
    let mut sum = 0.0;
    for (cf, d) in flows.iter().zip(dates) {
        let days = d.to_days() - start;
        if days < 0 {
            return Err(bad_arg(name, "a date precedes the first payment date"));
        }
        sum += cf / (1.0 + rate).powf(days as f64 / 365.0);
    }
    Ok(sum)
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

/// The array-of-dates argument of `XNPV`, read element by element so one bad entry names its type.
fn date_array(name: &str, arg: Option<&Value>) -> Result<Vec<Date>, EvalError> {
    match arg {
        Some(Value::Array(a)) => a.iter().map(|v| date_of(name, v)).collect(),
        Some(v) => Err(mismatch(name, v)),
        None => Err(bad_arg(name, "expects an array of payment dates")),
    }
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
    fn modified_internal_rate() {
        // Microsoft's example: a 120 000 outlay, five returns, 10% on the money used and 12% on
        // what is reinvested. The sheet shows 13%.
        approx(
            "MIRR([-120000, 39000, 30000, 21000, 37000, 46000], 0.1, 0.12)",
            0.13,
        );
        // Stopping after the third return leaves less to reinvest than the loan cost, so the
        // modified rate goes negative (the sheet shows -5%).
        approx("MIRR([-120000, 39000, 30000, 21000], 0.1, 0.12)", -0.05);
        // An outlay repaid in one sum two periods later: the receipt has nothing left after it to
        // compound, so both rates drop out and the answer is the square root of 1.21 − 1.
        approx("MIRR([-100, 0, 121], 0.05, 0.11)", 0.10);
        // The same numbers with the receipt one period earlier: it now compounds at rrate for one
        // of the two periods, so 121 × 1.11 = 134.31 grows over two periods → √1.3431 − 1.
        approx("MIRR([-100, 121, 0], 0.05, 0.11)", 0.1589);
        // With the two rates equal, MIRR is the rate that turns the outlay into the receipts over
        // the whole schedule: 1.1³ = 1.331.
        approx("MIRR([-100, 0, 0, 133.1], 0.1, 0.1)", 0.10);
    }

    #[test]
    fn xnpv_discounts_by_actual_days() {
        // Microsoft's example: 10 000 out on 1 Jan 2008 and four receipts through 1 Apr 2009, at
        // 9% on a 365-day year.
        approx(
            "XNPV(0.09, [-10000, 2750, 4250, 3250, 2750], \
             [Date(2008,1,1), Date(2008,3,1), Date(2008,10,30), Date(2009,2,15), Date(2009,4,1)])",
            2086.65,
        );
        // A whole year of days discounts exactly one period: 2023 has 365 days, so 1100 a year
        // after a 1000 outlay at 10% nets to nothing.
        approx(
            "XNPV(0.1, [-1000, 1100], [Date(2023,1,1), Date(2024,1,1)])",
            0.0,
        );
        // The count is real days, not a 30/360 convention: Jan 1 to Jul 1 of the leap year 2024 is
        // 182 days, which discounts 1100 to 1048.95.
        approx(
            "XNPV(0.1, [-1000, 1100], [Date(2024,1,1), Date(2024,7,1)])",
            48.95,
        );
        // Dates may be listed out of order, so long as none precedes the first: the 181-day flow
        // is discounted on its own day count, and the year-long one still nets to zero.
        approx(
            "XNPV(0.1, [-1000, 1100, 100], [Date(2023,1,1), Date(2024,1,1), Date(2023,7,1)])",
            95.38,
        );
        // Flows on the start date are never discounted: the exponents count from d₁, not from a
        // calendar epoch.
        approx(
            "XNPV(0.1, [100, 200, 300], [Date(2024,1,1), Date(2024,1,1), Date(2024,1,1)])",
            600.0,
        );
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
    fn fixed_declining_balance() {
        // Microsoft's DB example: $1 000 000 cost, $100 000 salvage, a 6-year life and 7 months in
        // the first year. The rate is 1 − 0.1^(1/6) = 0.318708…, rounded to 0.319, and every period
        // below runs on that rounded number.
        approx("DB(1000000, 100000, 6, 1, 7)", 186083.33);
        approx("DB(1000000, 100000, 6, 2, 7)", 259639.42);
        approx("DB(1000000, 100000, 6, 3, 7)", 176814.44);
        approx("DB(1000000, 100000, 6, 4, 7)", 120410.64);
        approx("DB(1000000, 100000, 6, 5, 7)", 81999.64);
        approx("DB(1000000, 100000, 6, 6, 7)", 55841.76);
        // The seventh year is the short tail: 5 of its 12 months are left after the first year's 7.
        approx("DB(1000000, 100000, 6, 7, 7)", 15845.10);
        // With month omitted the first year is full, so period 1 is no longer a special case and
        // the series runs the plain declining balance down to salvage (Excel's own worked table for
        // 1000 cost, 200 salvage, 4 years → 331.00 / 221.44 / 148.14 / 99.11).
        approx("DB(1000, 200, 4, 1)", 331.00);
        approx("DB(1000, 200, 4, 2)", 221.44);
        approx("DB(1000, 200, 4, 4)", 99.11);
        // A short first year of 6 months makes the fifth period the tail: 249.86 is left after
        // four periods, and only its last 6 months are depreciated — 249.86 × 0.331 × 6/12.
        approx("DB(1000, 200, 4, 5, 6)", 41.35);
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

    #[test]
    fn db_mirr_xnpv_reject_bad_schedules() {
        // A period past the end of the schedule, an out-of-range `month`, and a non-positive cost
        // are all Excel's `#NUM!`; here they name themselves instead of returning a number.
        assert!(matches!(
            run("DB(1000, 200, 4, 5)"),
            Err(EvalError::BadArg(_))
        ));
        assert!(matches!(
            run("DB(1000, 200, 4, 6, 6)"),
            Err(EvalError::BadArg(_))
        ));
        assert!(matches!(
            run("DB(1000, 200, 4, 1, 13)"),
            Err(EvalError::BadArg(_))
        ));
        assert!(matches!(run("DB(0, 200, 4, 1)"), Err(EvalError::BadArg(_))));
        assert!(matches!(
            run("DB(1000, -1, 4, 1)"),
            Err(EvalError::BadArg(_))
        ));
        // MIRR needs a payment and a receipt in the schedule — Excel's `#DIV/0!` — which a
        // one-sided schedule, or a single cash flow, can never supply.
        assert_eq!(
            run("MIRR([100, 200], 0.1, 0.1)"),
            Err(EvalError::DivideByZero)
        );
        assert_eq!(
            run("MIRR([-100, -200], 0.1, 0.1)"),
            Err(EvalError::DivideByZero)
        );
        assert_eq!(run("MIRR([100], 0.1, 0.1)"), Err(EvalError::DivideByZero));
        // XNPV discounts from the first date, so a date before it has nothing to count back to;
        // the two schedules must also line up, and a non-date is Excel's `#VALUE!`.
        assert!(matches!(
            run("XNPV(0.1, [-1000, 1100], [Date(2024,1,1), Date(2023,1,1)])"),
            Err(EvalError::BadArg(_))
        ));
        assert!(matches!(
            run("XNPV(0.1, [-1000, 1100], [Date(2024,1,1)])"),
            Err(EvalError::BadArg(_))
        ));
        assert!(matches!(
            run("XNPV(0.1, [-1000, 1100], [Date(2024,1,1), 45000])"),
            Err(EvalError::TypeMismatch { .. })
        ));
        // The tightened signatures reject a wrong argument count before any arithmetic runs.
        assert!(matches!(
            run("DB(1000, 200, 4)"),
            Err(EvalError::Arity { .. })
        ));
        assert!(matches!(
            run("MIRR([-100, 121], 0.1)"),
            Err(EvalError::Arity { .. })
        ));
        assert!(matches!(
            run("XNPV(0.1, [-1000, 1100])"),
            Err(EvalError::Arity { .. })
        ));
    }
}
