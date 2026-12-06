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
    Nper,
    FvSchedule,
    Effect,
    Nominal,
    DollarDe,
    DollarFr,
    Ipmt,
    Ppmt,
    Ispmt,
    CumIpmt,
    CumPrinc,
    Db,
    Mirr,
    Xnpv,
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
        B::Nper => {
            // The fourth member of the `Pmt`/`Fv`/`Pv`/`Rate` quartet: solve the same time-value
            // identity for the number of periods instead of the rate. Reuses the shared Newton
            // solver, which only needs a scalar function of one variable (here `nper`). Crystal's
            // `NPer` has three overloads and stops at five arguments (rate, payment, present value,
            // future value, type) - unlike `Rate`, it exposes no starting guess, so the iteration
            // always begins from one period.
            let (rate, pmt_, pv_) = (
                num_arg(name, args, 0)?,
                num_arg(name, args, 1)?,
                num_arg(name, args, 2)?,
            );
            let fv_ = opt_num(args, 3).unwrap_or(0.0);
            let typ = opt_num(args, 4).unwrap_or(0.0);
            let f = |n: f64| tvm(rate, n, pmt_, pv_, fv_, typ);
            solve(name, f, 1.0).map(Value::Number)
        }
        B::FvSchedule => {
            // Excel's `FVSchedule(pv, schedule)`: compound the present value through a series of
            // per-period rates, one period each, so it accumulates `(1 + r_i)` over the schedule.
            let pv_ = num_arg(name, args, 0)?;
            let rates = num_array(name, args.get(1))?;
            let mut acc = pv_;
            for r in rates {
                acc *= 1.0 + r;
            }
            Ok(Value::Number(acc))
        }
        B::Effect => {
            let (rate, nper) = (num_arg(name, args, 0)?, num_arg(name, args, 1)?);
            // `nper` of at least 1 is an Excel requirement; a NaN has no ordering and is
            // rejected the same way.
            if nper.is_nan() || nper < 1.0 {
                return Err(bad_arg(name, "nper must be at least 1"));
            }
            Ok(Value::Number(effect(rate, nper)))
        }
        B::Nominal => {
            let (effect_rate, nper) = (num_arg(name, args, 0)?, num_arg(name, args, 1)?);
            if nper.is_nan() || nper < 1.0 {
                return Err(bad_arg(name, "nper must be at least 1"));
            }
            if effect_rate < -1.0 {
                return Err(bad_arg(name, "effect must be at least -1"));
            }
            Ok(Value::Number(nominal(effect_rate, nper)))
        }
        B::DollarDe => {
            let (number, fraction) = (num_arg(name, args, 0)?, num_arg(name, args, 1)?);
            let f = dollar_denominator(name, fraction)?;
            // Read the digits after the decimal point as a numerator over `fraction`,
            // then place it by the denominator's size: `1.02` in 16ths is 1 + 2/16.
            let whole = number.trunc();
            Ok(Value::Number(
                whole + (number - whole) / f * dollar_scale(f),
            ))
        }
        B::DollarFr => {
            let (number, fraction) = (num_arg(name, args, 0)?, num_arg(name, args, 1)?);
            let f = dollar_denominator(name, fraction)?;
            // The inverse: take the fractional part and write it as a numerator over
            // `fraction`, shifted back by the same amount.
            let whole = number.trunc();
            Ok(Value::Number(
                whole + (number - whole) * f / dollar_scale(f),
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
        B::CumIpmt => Ok(Value::Number(cumulative(name, args)?.0)),
        B::CumPrinc => Ok(Value::Number(cumulative(name, args)?.1)),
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

/// Annual effective rate from a nominal annual `rate` compounded `nper` times a year:
/// `(1 + rate/nper)^nper − 1`. `EFFECT`'s counterpart to `NOMINAL`.
fn effect(rate: f64, nper: f64) -> f64 {
    (1.0 + rate / nper).powf(nper) - 1.0
}

/// Nominal annual rate that compounds to the effective `effect_rate` in `nper` periods:
/// `nper · ((1 + effect)^(1/nper) − 1)` — the inverse of [`effect`].
fn nominal(effect_rate: f64, nper: f64) -> f64 {
    nper * ((1.0 + effect_rate).powf(1.0 / nper) - 1.0)
}

/// The shared `fraction` check for `DOLLARDE`/`DOLLARFR`: Excel truncates a non-integer
/// denominator, reports `#NUM!` for a negative one and `#DIV/0!` for zero.
fn dollar_denominator(name: &str, fraction: f64) -> Result<f64, EvalError> {
    let f = fraction.trunc();
    if f < 0.0 {
        return Err(bad_arg(name, "fraction must be non-negative"));
    }
    if f == 0.0 {
        return Err(EvalError::DivideByZero);
    }
    Ok(f)
}

/// How far the fractional digits are shifted by: `10^ceil(log10(fraction))`, so eighths
/// move one place, sixteenths two and one hundred twenty-eightths three. Counted as whole
/// tens rather than with `log10`/`ceil` because the boundary is exactly a power of ten —
/// a rounded logarithm puts `fraction = 100` one place too far.
fn dollar_scale(fraction: f64) -> f64 {
    let mut scale = 1.0;
    while scale < fraction {
        scale *= 10.0;
    }
    scale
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
    fn nper_and_fvschedule() {
        // NPER is the inverse of Pmt: a 10000 loan paid at -299.7085/month at 5%/yr takes 36 months.
        approx("NPER(0.05 / 12, -299.7085, 10000)", 36.0);
        // Zero-rate degenerate case reduces to simple division: pv + pmt·n = 0 → n = 1000/100.
        approx("NPER(0, -100, 1000)", 10.0);
        // The reference's own worked example: a 40000 loan at 9%/yr paid at -750/month takes
        // about 68.4 months (the book rounds it to 68.37).
        approx("NPER(.09/12, -750, 40000)", 68.37);
        // Crystal's `NPer` has three overloads and stops at five arguments: a sixth is a wrong call
        // shape, not an argument to be silently read as a solver guess (only `Rate` exposes one).
        assert!(matches!(
            run("NPER(0.05 / 12, -299.7085, 10000, 0, 0, 1)"),
            Err(EvalError::Arity { .. })
        ));
        // FVSchedule compounds a present value through each rate in the schedule.
        approx("FVSchedule(1000, [0.1, 0.1])", 1210.0);
        approx("FVSchedule(1000, [0.05])", 1050.0);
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

    #[test]
    fn effective_and_nominal_rates() {
        // Excel's worked example: 5.25% nominal, compounded quarterly, is a 5.3543%
        // effective annual rate.
        assert!((num("EFFECT(0.0525, 4)") - 0.053543).abs() < 1e-6);
        // Inverting the rounded effective value recovers the nominal rate to its printed
        // precision (the exact inverse of the line above is within 1e-9).
        assert!((num("NOMINAL(0.053543, 4)") - 0.0525).abs() < 1e-5);
        // A single compounding period is the identity on both sides.
        assert_abs_eq("EFFECT(0.0731, 1)", 0.0731);
        assert_abs_eq("NOMINAL(0.0731, 1)", 0.0731);
        // Round-tripping through the pair recovers the nominal rate.
        assert_abs_eq("NOMINAL(EFFECT(0.0625, 12), 12)", 0.0625);
    }

    #[test]
    fn dollar_price_conversions() {
        // Excel's documented examples, both directions.
        assert_abs_eq("DOLLARDE(1.02, 16)", 1.125);
        assert_abs_eq("DOLLARDE(1.1, 32)", 1.3125);
        assert_abs_eq("DOLLARFR(1.125, 16)", 1.02);
        assert_abs_eq("DOLLARFR(1.125, 32)", 1.04);
        // A non-integer denominator is truncated before use, so 16.75 behaves as 16.
        assert_abs_eq("DOLLARDE(1.02, 16.75)", 1.125);
        // The digits over the denominator are not capped at one: 12/16 is 0.75, and the
        // two functions undo each other when the numerator fits the denominator.
        assert_abs_eq("DOLLARFR(DOLLARDE(2.12, 16), 16)", 2.12);
    }

    #[test]
    fn dollar_scales_follow_the_denominator() {
        // The number of places the numerator is shifted by is set by the denominator's
        // magnitude — `10^ceil(log10(fraction))` — not fixed at two. LibreOffice Calc's
        // own regression suite (sc/qa/unit/data/functions/financial/fods/dollarde.fods)
        // and its Analysis add-in, which is the Excel-compatible path, both publish the
        // sub-ten denominator that makes this visible: 1.1 in eighths is 1 + 1/8, so one
        // place, not two. 16ths and 32ths happen to need two places, which is why a
        // fixed `× 100` reads right for the documented examples and wrong everywhere else.
        assert_abs_eq("DOLLARDE(1.1, 8)", 1.125);
        assert_abs_eq("DOLLARFR(1.1, 8)", 1.08);
        // The suite's other published rows: the denominator is truncated first, so 6.1
        // reads as six, and one place under the point still holds the whole numerator.
        assert_abs_eq("DOLLARDE(1.1, 6.1)", 1.1666666666666667);
        assert_abs_eq("DOLLARFR(1.1, 6.1)", 1.06);
        // A denominator of one changes nothing on either side.
        assert_abs_eq("DOLLARDE(1.1, 1)", 1.1);
        assert_abs_eq("DOLLARFR(1.1, 1)", 1.1);
        // Three places for the denominators above a hundred; T-bill quotes are still
        // written in 128ths, which is the real reason this branch exists.
        assert_abs_eq("DOLLARDE(1.1, 128)", 1.78125);
        assert_abs_eq("DOLLARFR(1.78125, 128)", 1.1);
    }

    #[test]
    fn dollar_conversions_undo_each_other_at_every_scale() {
        // Whatever the scale, one digit or three, DOLLARFR is the inverse of DOLLARDE.
        // The two published examples are only a slice of this identity; a numerator that
        // overflows the denominator (2.12 in 16ths) still round-trips because both
        // directions work on the fractional part alone.
        for fraction in [1.0, 4.0, 8.0, 16.0, 32.0, 100.0, 128.0] {
            assert_abs_eq(
                &format!("DOLLARFR(DOLLARDE(2.12, {fraction}), {fraction})"),
                2.12,
            );
            assert_abs_eq(
                &format!("DOLLARDE(DOLLARFR(2.12, {fraction}), {fraction})"),
                2.12,
            );
        }
    }

    #[test]
    fn dollar_conversions_are_signed_toward_zero() {
        // The whole part is truncated toward zero, so a negative quote keeps its sign on
        // both sides of the point rather than borrowing one.
        assert_abs_eq("DOLLARDE(-1.02, 16)", -1.125);
        assert_abs_eq("DOLLARFR(-1.02, 16)", -1.0032);
    }

    #[test]
    fn rate_and_dollar_error_cases() {
        // `nper` of at least 1 is an Excel requirement on both rate functions.
        assert!(matches!(run("EFFECT(0.05, 0)"), Err(EvalError::BadArg(_))));
        assert!(matches!(
            run("NOMINAL(0.05, 0.5)"),
            Err(EvalError::BadArg(_))
        ));
        // An effective rate below -1 has no real nominal counterpart.
        assert!(matches!(run("NOMINAL(-2, 4)"), Err(EvalError::BadArg(_))));
        // DOLLAR*/DOLLARFR: negative fraction → #NUM!, zero fraction → #DIV/0!.
        assert!(matches!(
            run("DOLLARDE(1.02, -1)"),
            Err(EvalError::BadArg(_))
        ));
        assert_eq!(run("DOLLARDE(1.02, 0)"), Err(EvalError::DivideByZero));
        assert!(matches!(
            run("DOLLARFR(1.125, -3)"),
            Err(EvalError::BadArg(_))
        ));
        assert_eq!(run("DOLLARFR(1.125, 0)"), Err(EvalError::DivideByZero));
        // A wrong argument count is rejected by the table-driven arity gate, not ignored.
        assert!(matches!(run("EFFECT(0.05)"), Err(EvalError::Arity { .. })));
        assert!(matches!(
            run("DOLLARDE(1.02, 16, 1)"),
            Err(EvalError::Arity { .. })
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
    fn null_propagates_through_new_financials() {
        // None of these opt into seeing Null, so a Null argument yields Null like the rest
        // of the financial family.
        let ctx = crate::eval::MapContext::default().with_field(
            crate::token::RefKind::Field,
            "t.n",
            Value::Null,
        );
        for src in [
            "EFFECT({t.n}, 4)",
            "NOMINAL(0.05, {t.n})",
            "DOLLARDE({t.n}, 16)",
            "DOLLARFR(1.125, {t.n})",
        ] {
            let (ast, diags) = parse(src, Syntax::Crystal);
            assert!(diags.is_empty(), "parse diagnostics for `{src}`: {diags:?}");
            assert_eq!(eval(&ast, &ctx), Ok(Value::Null));
        }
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

    fn assert_abs_eq(src: &str, expected: f64) {
        let got = num(src);
        assert!(
            (got - expected).abs() < 1e-9,
            "`{src}` → {got}, expected {expected}"
        );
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
