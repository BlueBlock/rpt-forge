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
    Ipmt,
    Ppmt,
    Ispmt,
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
        B::Ipmt => {
            let (rate, per, nper, pv) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
                num_arg(name, args, 3)?,
            );
            let fv = opt_num(args, 4).unwrap_or(0.0);
            let typ = opt_num(args, 5).unwrap_or(0.0);
            let per = check_period(name, nper, per)?;
            Ok(Value::Number(interest_payment(
                rate, per, nper, pv, fv, typ,
            )))
        }
        B::Ppmt => {
            let (rate, per, nper, pv) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
                num_arg(name, args, 3)?,
            );
            let fv = opt_num(args, 4).unwrap_or(0.0);
            let typ = opt_num(args, 5).unwrap_or(0.0);
            let per = check_period(name, nper, per)?;
            // The principal part is whatever of the scheduled payment is not interest.
            Ok(Value::Number(
                pmt(rate, nper, pv, fv, typ) - interest_payment(rate, per, nper, pv, fv, typ),
            ))
        }
        B::Ispmt => {
            let (rate, per, nper, pv) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
                num_arg(name, args, 3)?,
            );
            if nper == 0.0 {
                return Err(EvalError::DivideByZero);
            }
            // Simple (non-compounding) interest: the fixed principal amortisation of a loan
            // leaves `1 − per/nper` of it still outstanding when period `per` is paid.
            Ok(Value::Number(-pv * rate * (1.0 - per / nper)))
        }
    }
}

/// The outstanding balance an annuity schedule stands on `periods` payments into it: the same
/// accumulation `FV` computes, read with the loan's own sign (positive for money still owed).
fn balance_before(rate: f64, periods: f64, payment: f64, pv: f64, typ: f64) -> f64 {
    -fv(rate, periods, payment, pv, typ)
}

/// Interest due in period `per` of the schedule that pays `pv` down to `fv`: the period rate on
/// the balance still outstanding when that period falls due, negated by the cash-out convention.
///
/// The two timings differ. A payment due at the end of a period (`typ` = 0) is charged on the
/// balance after `per - 1` payments have gone in. A payment due at the start (`typ` = 1) falls due
/// *before* its period has run, so the payment itself never earns interest in the period it is
/// made: the first one is due when the loan is taken out and carries no interest at all, and every
/// later one is charged on the balance left after the previous payment, which `FV` reports one
/// accumulation step earlier. Charging both cases the same step makes period 1 of a
/// due-at-the-start schedule repeat the end-of-period answer.
fn interest_payment(rate: f64, per: f64, nper: f64, pv: f64, fv: f64, typ: f64) -> f64 {
    let payment = pmt(rate, nper, pv, fv, typ);
    if typ == 1.0 {
        if per == 1.0 {
            return 0.0;
        }
        return -(balance_before(rate, per - 2.0, payment, pv, typ) + payment) * rate;
    }
    -balance_before(rate, per - 1.0, payment, pv, typ) * rate
}

/// Excel's period-number rule for `IPMT`/`PPMT`: the period must name a real payment of the
/// schedule, and a fractional period names the whole period below it. Both violations are `#NUM!`.
fn check_period(name: &str, nper: f64, per: f64) -> Result<f64, EvalError> {
    if nper.is_nan() || nper < 1.0 {
        return Err(bad_arg(name, "nper must be at least 1"));
    }
    let period = per.trunc();
    if period.is_nan() || period < 1.0 || period > nper {
        return Err(bad_arg(name, "per must be between 1 and nper"));
    }
    Ok(period)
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

    #[test]
    fn interest_and_principal_split() {
        // An amortization table worked out by hand for an 8000 loan at 10% over 3 years, paid
        // yearly (payment 3216.92): the balance carried into each period is what earns that
        // period's interest, and the rest of the payment is principal.
        let table = [
            (1.0, -800.0, -2416.92),
            (2.0, -558.31, -2658.61),
            (3.0, -292.45, -2924.47),
        ];
        for (per, interest, principal) in table {
            assert!(
                (num(&format!("IPMT(0.1, {per}, 3, 8000)")) - interest).abs() < 0.01,
                "interest for period {per} is {interest}"
            );
            assert!(
                (num(&format!("PPMT(0.1, {per}, 3, 8000)")) - principal).abs() < 0.01,
                "principal for period {per} is {principal}"
            );
        }
        // A loan with no interest at all splits the payment evenly, with no rounding drift.
        assert_eq!(num("IPMT(0, 3, 5, 1000)"), 0.0);
        assert!((num("PPMT(0, 3, 5, 1000)") + 200.0).abs() < 1e-12);
    }

    #[test]
    fn interest_and_principal_repay_the_loan() {
        // Summing the interest column and the principal column over the whole schedule must
        // return exactly the amount borrowed, plus the total interest that was paid.
        let mut ipmt_total = 0.0;
        let mut ppmt_total = 0.0;
        for k in 1..=12 {
            ipmt_total += num(&format!("IPMT(0.05/12, {k}, 12, 1000)"));
            ppmt_total += num(&format!("PPMT(0.05/12, {k}, 12, 1000)"));
        }
        assert!(
            (ppmt_total + 1000.0).abs() < 1e-6,
            "the principal column must repay the loan, got {ppmt_total}"
        );
        let total_paid = 12.0 * num("PMT(0.05/12, 12, 1000)");
        assert!(
            (ipmt_total - (total_paid + 1000.0)).abs() < 1e-6,
            "the interest column must account for the rest, got {ipmt_total}"
        );
    }

    #[test]
    fn beginning_of_period_interest() {
        // Payments due at the start of each period (type 1) on a 1000 loan at 0.05/12 over 12:
        // the first payment is due when the loan is taken out, before it has run for any time,
        // so the first period carries no interest and its whole payment is principal. The
        // balance that earns interest is the one left after each payment: 1000 − 85.25 = 914.75
        // in period 2, then 918.56 once that period's own interest has been added.
        assert_eq!(num("IPMT(0.05/12, 1, 12, 1000, 0, 1)"), 0.0);
        assert!(
            (num("PPMT(0.05/12, 1, 12, 1000, 0, 1)") - num("PMT(0.05/12, 12, 1000, 0, 1)")).abs()
                < 1e-9,
            "a first period with no interest must put the whole payment on principal"
        );
        assert!((num("IPMT(0.05/12, 2, 12, 1000, 0, 1)") + 3.8114).abs() < 1e-3);
        assert!((num("PPMT(0.05/12, 2, 12, 1000, 0, 1)") + 81.4408).abs() < 1e-3);
        assert!((num("IPMT(0.05/12, 3, 12, 1000, 0, 1)") + 3.4721).abs() < 1e-3);
        // The whole principal column still repays exactly the amount borrowed, and the interest
        // column accounts for the rest of the twelve payments.
        let mut principal = 0.0;
        let mut interest = 0.0;
        for k in 1..=12 {
            principal += num(&format!("PPMT(0.05/12, {k}, 12, 1000, 0, 1)"));
            interest += num(&format!("IPMT(0.05/12, {k}, 12, 1000, 0, 1)"));
        }
        assert!(
            (principal + 1000.0).abs() < 1e-6,
            "a type-1 schedule must still settle the loan, got {principal}"
        );
        let total_paid = 12.0 * num("PMT(0.05/12, 12, 1000, 0, 1)");
        assert!(
            (interest - (total_paid + 1000.0)).abs() < 1e-6,
            "the interest column must account for the rest, got {interest}"
        );
    }

    #[test]
    fn beginning_of_period_matches_published_values() {
        // LibreOffice Calc's own regression suite for these functions (sc/qa/unit/data/functions/
        // financial/fods/ppmt.fods), which is what Calc computes for a .xlsx. Every type-1 row
        // there puts the whole first payment on principal: a payment due at the start of period 1
        // falls due before the loan has run for any time. A schedule that charges interest one
        // accumulation step too early repeats the type-0 answer for period 1, and for a deposit
        // (negative pv) it turns the interest into a positive number on a payment that is owed.
        let published = [
            ("PPMT(0.0875/12, 1, 36, 5000, 8000, 1)", -350.992937038239),
            ("PPMT(0.0875/12, 1, 36, 5000, 0, 1)", -157.27077007238),
            ("PPMT(0.0875/12, 1, 36, 0, 8000, 1)", -193.72216696586),
            ("PPMT(0.0875/12, 1, 36, -5000, 8000, 1)", -36.4513968934796),
            ("PPMT(0, 1, 36, 5000, 8000, 1)", -361.111111111111),
            ("PPMT(-0.005, 1, 36, 5000, 8000, 1)", -370.537180629527),
        ];
        for (src, expected) in published {
            let got = num(src);
            assert!(
                (got - expected).abs() < 1e-9,
                "`{src}` → {got}, expected {expected}"
            );
        }
        // The same suite's type-0 row for that first call: timing is the only thing changing.
        assert!((num("PPMT(0.0875/12, 1, 36, 5000, 8000, 0)") + 317.093927204143).abs() < 1e-9);
        // The suite's mid-term type-1 row, from a weekly schedule: here the timing error is not
        // hidden by period 1, and the published interest is still charged on the balance left after
        // the payment at the start of period 29, one accumulation step before the one period 30
        // stands on.
        assert!((num("IPMT(0.06/52, 30, 208, 8000, 0, 1)") + 8.06341136318208).abs() < 1e-9);
        assert!((num("IPMT(0.06/52, 30, 208, 8000, 0)") + 8.07271529937037).abs() < 1e-9);
    }

    #[test]
    fn simple_interest_is_linear_in_periods() {
        // Microsoft's example: ISPMT(5%, 10, 20, 1000000) = -25000.
        assert!((num("ISPMT(0.05, 10, 20, 1000000)") + 25000.0).abs() < 1e-6);
        // LibreOffice's regression suite (fods/ispmt.fods) publishes the neighbouring points on
        // the same line, including the two ends of the schedule.
        let published = [
            ("ISPMT(0.05, 0, 7, 15000)", -750.0),
            ("ISPMT(0.075/12, 8, 24, 5000)", -20.8333333333333),
            ("ISPMT(0.0525, 4, 10, 6500)", -204.75),
            ("ISPMT(0.01, 18, 24, 120000)", -300.0),
            ("ISPMT(0.06/52, 30, 208, 8000)", -7.89940828402367),
            // The last period of a simple-interest loan carries no interest at all.
            ("ISPMT(0.05, 20, 20, 1000000)", 0.0),
            ("ISPMT(0.05, 7, 7, 15000)", 0.0),
        ];
        for (src, expected) in published {
            let got = num(src);
            assert!(
                (got - expected).abs() < 1e-9,
                "`{src}` → {got}, expected {expected}"
            );
        }
    }

    #[test]
    fn period_and_arity_errors() {
        // Excel's #NUM! conditions: `per` outside 1..nper, or a schedule with no periods.
        assert!(matches!(
            run("IPMT(0.05, 0, 12, 1000)"),
            Err(EvalError::BadArg(_))
        ));
        assert!(matches!(
            run("IPMT(0.05, 13, 12, 1000)"),
            Err(EvalError::BadArg(_))
        ));
        assert!(matches!(
            run("PPMT(0.05, 1, 0, 1000)"),
            Err(EvalError::BadArg(_))
        ));
        // A fractional period names the whole period below it.
        assert_eq!(
            num("IPMT(0.05/12, 2.6, 12, 1000)"),
            num("IPMT(0.05/12, 2, 12, 1000)")
        );
        // ISPMT divides by nper, so a zero-period schedule is #DIV/0! rather than an infinity.
        assert_eq!(run("ISPMT(0.05, 1, 0, 1000)"), Err(EvalError::DivideByZero));
        // Arity: IPMT/PPMT need at least rate, per, nper and pv; ISPMT needs exactly four.
        assert!(matches!(
            run("IPMT(0.05, 1, 12)"),
            Err(EvalError::Arity { .. })
        ));
        assert!(matches!(run("PPMT(0.05, 1)"), Err(EvalError::Arity { .. })));
        assert!(matches!(
            run("ISPMT(0.05, 1, 12)"),
            Err(EvalError::Arity { .. })
        ));
        assert!(matches!(
            run("ISPMT(0.05, 1, 12, 1000, 0)"),
            Err(EvalError::Arity { .. })
        ));
    }

    #[test]
    fn null_propagates_through_period_splits() {
        let ctx = crate::eval::MapContext::default().with_field(
            crate::token::RefKind::Field,
            "t.n",
            Value::Null,
        );
        for src in [
            "IPMT(0.05, {t.n}, 12, 1000)",
            "PPMT(0.05, 1, {t.n}, 1000)",
            "ISPMT(0.05, 1, 12, {t.n})",
        ] {
            let (ast, diags) = parse(src, Syntax::Crystal);
            assert!(diags.is_empty(), "parse diagnostics for `{src}`: {diags:?}");
            assert_eq!(eval(&ast, &ctx), Ok(Value::Null));
        }
    }
}
