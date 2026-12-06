//! Financial builtins — the time-value-of-money and depreciation functions. Argument order, the
//! `type` (0 = end of period, 1 = beginning) and `guess` defaults, and the cash-flow sign
//! convention (money paid out is negative) all follow the Excel/VB6 financial functions Crystal
//! mirrors.

use super::{bad_arg, mismatch, num_arg, opt_num};
use crate::eval::{EvalError, Value};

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
    CumIpmt,
    CumPrinc,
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
        B::CumIpmt => Ok(Value::Number(cumulative(name, args)?.0)),
        B::CumPrinc => Ok(Value::Number(cumulative(name, args)?.1)),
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

/// Cumulative interest and principal paid between two periods of an annuity that pays off to zero
/// — Excel's `CUMIPMT` and `CUMPRINC`, which take the same six arguments and read the same
/// schedule. Both halves are negative when `pv` is positive, per the cash-out convention, and
/// together they are exactly what was paid over the range.
///
/// Each period's interest is the rate on the balance that period stands on, a geometric series in
/// the period number, so the range sums in closed form instead of walking one period at a time.
/// The two payment timings stand on different balances: a payment due at the end of a period is
/// charged on the balance `FV` reports at step `k − 1`, while one due at the start falls due before
/// its period has run, so it is charged on the balance at step `k − 2` and period 1 — paid when the
/// loan is taken out, for no time at all — carries nothing. The type-1 sum therefore begins at
/// `max(start, 2)`, and `count` is one shorter than `spans` whenever the range starts at period 1;
/// the principal half still counts that first payment, which is why it uses `spans`. With
/// `G = q^a·(q^count − 1)/rate` over the `count` periods, where `q = 1 + rate` and `a` is the first
/// exponent the timing uses, interest is
/// `−rate · (pv·G + payment·q·(G − count)/rate + payment·count)` for type 1, and the same without
/// the `q` factor and the trailing term for type 0. `rate` is positive by the guard above, so it
/// never divides zero here, and `count` is never negative because `start ≤ end` holds after both
/// are truncated — Excel truncates `nper`, `start_period` and `end_period` to whole periods before
/// it validates or schedules anything, and refuses a range that runs past `nper`.
fn cumulative(name: &str, args: &[Value]) -> Result<(f64, f64), EvalError> {
    let (rate, nper, pv, start, end, typ) = (
        num_arg(name, args, 0)?,
        num_arg(name, args, 1)?,
        num_arg(name, args, 2)?,
        num_arg(name, args, 3)?,
        num_arg(name, args, 4)?,
        num_arg(name, args, 5)?,
    );
    // Excel's `#NUM!` for an argument that is not a real number. This has to come before the
    // comparisons below, every one of which reads false for NaN, or it slips through them and
    // leaks out as the result; infinity would reach `powf` and come back as NaN the same way.
    if !(rate.is_finite()
        && nper.is_finite()
        && pv.is_finite()
        && start.is_finite()
        && end.is_finite())
    {
        return Err(bad_arg(
            name,
            "rate, nper, pv, start_period and end_period must be real numbers",
        ));
    }
    // The three arguments that count periods are whole numbers to Excel, so it truncates them
    // before it validates or schedules anything: a range of 1.5 to 1.5 is period 1 alone, and a
    // 12.9-period loan is a 12-period one for the bound on `end`. Truncating toward zero and
    // flooring agree here because everything negative is rejected just under this.
    let (nper, start, end) = (nper.trunc(), start.trunc(), end.trunc());
    // Excel's `#NUM!` cases: outside these the schedule has nothing to amortize or runs backwards.
    if rate <= 0.0 {
        return Err(bad_arg(name, "rate must be positive"));
    }
    if nper <= 0.0 {
        return Err(bad_arg(name, "nper must be positive"));
    }
    if pv <= 0.0 {
        return Err(bad_arg(name, "pv must be positive"));
    }
    if start < 1.0 || end < 1.0 {
        return Err(bad_arg(
            name,
            "start_period and end_period must be at least 1",
        ));
    }
    if start > end {
        return Err(bad_arg(name, "end_period must be at least start_period"));
    }
    // There are no payments past the schedule to accumulate interest against. The truncated `nper`
    // is the bound, so a thirteenth period does not exist on a 12.9-period loan either.
    if end > nper {
        return Err(bad_arg(name, "end_period must not exceed nper"));
    }
    if typ != 0.0 && typ != 1.0 {
        return Err(bad_arg(name, "type must be 0 or 1"));
    }

    let payment = pmt(rate, nper, pv, 0.0, typ);
    let spans = end - start + 1.0;
    // The first period the interest sum covers, and how far behind `FV`'s own step its balance is.
    let (first, lag) = if typ == 1.0 {
        (start.max(2.0), 2.0)
    } else {
        (start, 1.0)
    };
    let count = end - first + 1.0;
    let growth = (1.0 + rate).powf(first - lag);
    let g = growth * ((1.0 + rate).powf(count) - 1.0) / rate;
    let mut balances = pv * g + payment * (1.0 + rate * typ) * (g - count) / rate;
    if typ == 1.0 {
        balances += payment * count;
    }
    let interest = -(rate * balances);
    Ok((interest, payment * spans - interest))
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
    fn cumulative_interest_and_principal() {
        // Excel's documented example: 10 000 borrowed over 60 months at 5% a year, all of it.
        approx("CumIPmt(0.05/12, 60, 10000, 1, 60, 0)", -1322.74);
        // Running the whole term must amortize exactly what was borrowed, no more and no less.
        approx("CumPrinc(0.05/12, 60, 10000, 1, 60, 0)", -10000.0);
        // A 100 000 mortgage at 5% a year (536.82 a month, 416.67 of it interest in the first
        // month). These come from walking the balance period by period, not from the closed form,
        // so a shifted range or a sign flip shows up as a gap of a whole payment.
        approx("CumIPmt(0.05/12, 360, 100000, 1, 12, 0)", -4966.49);
        approx("CumPrinc(0.05/12, 360, 100000, 1, 12, 0)", -1475.37);
        approx("CumIPmt(0.05/12, 360, 100000, 13, 24, 0)", -4891.01);
    }

    #[test]
    fn cumulative_matches_published_values() {
        // Microsoft's own example (the type-0 rows below are its CUMIPMT worked example), and
        // LibreOffice Calc's regression suite for these functions, sc/qa/unit/data/functions/
        // financial/fods/{cumipmt,cumprinc}.fods — the numbers Calc writes into a .xlsx. Both
        // agree that a payment due at the start of period 1 falls due when the loan is taken out
        // and carries no interest, so every type-1 row here is smaller in magnitude than the
        // same call at type 0 by exactly the first month's interest on the outstanding balance.
        let published = [
            ("CumIPmt(0.055/12, 24, 5000, 4, 6, 0)", -57.8049722245903),
            ("CumIPmt(0.055/12, 24, 5000, 4, 6, 1)", -57.5412415342252),
            ("CumPrinc(0.055/12, 24, 5000, 4, 6, 0)", -603.629870147459),
            ("CumPrinc(0.055/12, 24, 5000, 4, 6, 1)", -600.875855808337),
            // The same second year of Microsoft's 125 000 mortgage at the two timings: Microsoft
            // publishes the type-0 figure on its CUMIPMT page and the type-1 one in its DAX
            // reference for the identical arguments.
            (
                "CumIPmt(0.09/12, 360, 125000, 13, 24, 0)",
                -11135.2321307508,
            ),
            (
                "CumIPmt(0.09/12, 360, 125000, 13, 24, 1)",
                -11052.3395838718,
            ),
            (
                "CumPrinc(0.09/12, 360, 125000, 13, 24, 0)",
                -934.107123420898,
            ),
            // A single period at the start of the schedule, where the two timings differ by a
            // whole month's interest: end of period charges the rate on all of pv, beginning of
            // period charges it on nothing.
            ("CumIPmt(0.09/12, 360, 125000, 1, 1, 0)", -937.5),
            ("CumPrinc(0.09/12, 360, 125000, 1, 1, 0)", -68.2782711809783),
        ];
        for (src, expected) in published {
            let got = num(src);
            assert!(
                (got - expected).abs() < 1e-9,
                "`{src}` → {got}, expected {expected}"
            );
        }

        // The first payment of a due-at-the-start schedule is due when the loan is taken out, so
        // it carries no interest and its whole amount is principal. Summing the range from period
        // 1 has to leave that period out of the interest half and still count it in the principal
        // half; charging it one accumulation step earlier instead turns the interest on a payment
        // that has not been outstanding for any time into the end-of-period answer.
        assert_eq!(num("CumIPmt(0.05/12, 12, 1000, 1, 1, 1)"), 0.0);
        assert!(
            (num("CumPrinc(0.05/12, 12, 1000, 1, 1, 1)") - num("Pmt(0.05/12, 12, 1000, 0, 1)"))
                .abs()
                < 1e-9,
            "the first due-at-start payment must be all principal"
        );
        // ... and the second period then charges on the balance left after that first payment.
        assert!((num("CumIPmt(0.05/12, 12, 1000, 1, 2, 1)") + 3.8114488999095406).abs() < 1e-9);
        assert!((num("CumIPmt(0.05/12, 12, 1000, 2, 2, 1)") + 3.8114488999095406).abs() < 1e-9);

        // Both halves still account for exactly what was paid over the range, and the principal
        // half for the whole term is exactly what was borrowed — under either timing.
        for typ in [0.0, 1.0] {
            let total = 24.0 * num(&format!("Pmt(0.055/12, 24, 5000, 0, {typ})"));
            let interest = num(&format!("CumIPmt(0.055/12, 24, 5000, 1, 24, {typ})"));
            let principal = num(&format!("CumPrinc(0.055/12, 24, 5000, 1, 24, {typ})"));
            assert!(
                (interest + principal - total).abs() < 1e-9,
                "type {typ}: the two halves must account for all 24 payments, got {total}"
            );
            assert!(
                (principal + 5000.0).abs() < 1e-6,
                "type {typ}: a full term must settle the loan, got {principal}"
            );
        }
    }

    #[test]
    fn cumulative_truncates_periods_and_rejects_out_of_range() {
        // Excel counts whole periods, so it truncates `start_period`, `end_period` and `nper`
        // before it validates or schedules anything: a range of 1.5 to 1.5 is period 1 alone, not
        // half a range. A fractional upper bound reaching the closed form instead feeds a
        // fractional term count into it and charges interest for part of a period that has not
        // run — `CumIPmt(0.05/12, 12, 1000, 1.5, 1.5, 1)` gave -1.95 where the period carries
        // nothing at all.
        assert_eq!(num("CumIPmt(0.05/12, 12, 1000, 1.5, 1.5, 1)"), 0.0);
        assert!(
            (num("CumPrinc(0.05/12, 12, 1000, 1.5, 1.5, 1)") - num("Pmt(0.05/12, 12, 1000, 0, 1)"))
                .abs()
                < 1e-9,
            "the truncated range is period 1 alone, so it is all principal"
        );

        for typ in [0.0, 1.0] {
            for (lo, hi, tlo, thi) in [(1.5, 2.5, 1.0, 2.0), (2.9, 4.7, 2.0, 4.0)] {
                for half in ["CumIPmt", "CumPrinc"] {
                    let cut = num(&format!("{half}(0.05/12, 12, 1000, {tlo}, {thi}, {typ})"));
                    let raw = num(&format!("{half}(0.05/12, 12, 1000, {lo}, {hi}, {typ})"));
                    assert!(
                        (raw - cut).abs() < 1e-9,
                        "type {typ}: `{half}(..., {lo}, {hi}, {typ})` → {raw}, must read as the whole periods {tlo}..{thi} ({cut})"
                    );
                }
            }
        }

        // Truncating `nper` has to happen before the payment is computed, not only in the guard:
        // asserting the value here is what proves it, since a payment solved over 12.9 periods is
        // a different number from one solved over 12.
        for half in ["CumIPmt", "CumPrinc"] {
            let short = num(&format!("{half}(0.05/12, 12.9, 1000, 1, 12, 0)"));
            let whole = num(&format!("{half}(0.05/12, 12, 1000, 1, 12, 0)"));
            assert!(
                (short - whole).abs() < 1e-9,
                "`{half}(0.05/12, 12.9, ...)` → {short}, must schedule as 12 periods ({whole})"
            );
        }

        // And a range that runs past the schedule is Excel's `#NUM!`, both halves: there are no
        // payments out there to accumulate interest against. The truncated `nper` sets the bound,
        // so a thirteenth period does not exist on a 12.9-period loan either.
        for src in [
            "CumIPmt(0.05/12, 12, 1000, 1, 13, 0)",
            "CumIPmt(0.05/12, 12, 1000, 1, 15, 0)",
            "CumPrinc(0.05/12, 12, 1000, 1, 13, 1)",
            "CumPrinc(0.05/12, 12, 1000, 4, 15, 0)",
            "CumIPmt(0.05/12, 12.9, 1000, 1, 13, 0)",
            "CumPrinc(0.05/12, 12.9, 1000, 1, 13, 1)",
        ] {
            assert!(
                matches!(run(src), Err(EvalError::BadArg(_))),
                "`{src}` runs past the schedule and should be a bad argument"
            );
        }

        // An argument that is not a real number is Excel's `#NUM!`. Every comparison above reads
        // false for NaN, so without this check it falls through the guards and leaks out as the
        // result; `(-1)^0.5` and `Exp(1000)` are how a formula reaches them. The type table gates
        // `type` itself, so a non-finite timing is already refused by the 0-or-1 check.
        assert!(num("(-1)^0.5").is_nan());
        assert!(num("Exp(1000)").is_infinite());
        for src in [
            "CumIPmt((-1)^0.5, 12, 1000, 1, 6, 0)",
            "CumIPmt(0.05/12, (-1)^0.5, 1000, 1, 6, 0)",
            "CumIPmt(0.05/12, 12, (-1)^0.5, 1, 6, 0)",
            "CumIPmt(0.05/12, 12, 1000, (-1)^0.5, 6, 0)",
            "CumIPmt(0.05/12, 12, 1000, 1, (-1)^0.5, 0)",
            "CumPrinc(0.05/12, 12, 1000, 1, (-1)^0.5, 0)",
            "CumIPmt(Exp(1000), 12, 1000, 1, 6, 0)",
            "CumPrinc(0.05/12, Exp(1000), 1000, 1, 6, 0)",
        ] {
            assert!(
                matches!(run(src), Err(EvalError::BadArg(_))),
                "`{src}` should be a bad argument, not NaN or infinity"
            );
        }
    }

    #[test]
    fn error_and_null_cases() {
        assert_eq!(run("SLN(1000, 100, 0)"), Err(EvalError::DivideByZero));
        // NPV/IRR need an array of cash flows, not a scalar.
        assert!(matches!(
            run("NPV(0.1, 5)"),
            Err(EvalError::TypeMismatch { .. })
        ));
        // CUMIPMT/CUMPRINC reject the schedules Excel does, including a zero rate, which the
        // other time-value functions solve instead of refusing.
        for src in [
            "CumIPmt(0, 12, 1000, 1, 6, 0)",
            "CumIPmt(-0.01, 12, 1000, 1, 6, 0)",
            "CumIPmt(0.05/12, 0, 1000, 1, 6, 0)",
            "CumPrinc(0.05/12, 12, -1000, 1, 6, 0)",
            "CumIPmt(0.05/12, 12, 1000, 0, 6, 0)",
            "CumIPmt(0.05/12, 12, 1000, 4, 2, 0)",
            "CumIPmt(0.05/12, 12, 1000, 1, 6, 2)",
        ] {
            assert!(
                matches!(run(src), Err(EvalError::BadArg(_))),
                "`{src}` should be a bad argument"
            );
        }
        // The tightened signature in the type table gates the count before the family module.
        assert!(matches!(
            run("CumIPmt(0.05/12, 12, 1000, 1, 6)"),
            Err(EvalError::Arity { .. })
        ));
    }
}
