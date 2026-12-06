//! Statistical builtins over an array argument: sample (`StdDev`/`Variance`, n−1 divisor) and
//! population (`PopulationStdDev`/`PopulationVariance`, n divisor) dispersion.
//!
//! Crystal's `StdDev`/`Variance` also have record-set forms (`StdDev({field}, {group})`); those need
//! the data pipeline and report `Unsupported`, mirroring `Sum`/`Average` in [`super::math`]. Crystal
//! has no array-literal `Median`/`Mode` (they exist only as summary functions), so they are not
//! implemented here.

use crate::eval::{EvalError, Value};

/// The statistical-family builtins. Wrapped by [`super::Builtin::Statistical`] in the dispatch table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatisticalFn {
    StdDev,
    Variance,
    PopulationStdDev,
    PopulationVariance,
    Correlation,
    Covariance,
}

/// Handle a statistical builtin (routed here from [`super::call`]).
pub(super) fn call(b: StatisticalFn, name: &str, args: &[Value]) -> Result<Value, EvalError> {
    use StatisticalFn as B;
    match b {
        B::Correlation => pair_statistic(name, args, true),
        B::Covariance => pair_statistic(name, args, false),
        // The dispersion family: sample (StdDev/Variance) uses the n−1 divisor, population uses n.
        B::StdDev | B::Variance | B::PopulationStdDev | B::PopulationVariance => {
            let sample = matches!(b, B::StdDev | B::Variance);
            let rooted = matches!(b, B::StdDev | B::PopulationStdDev);
            match variance_of(name, args, sample)? {
                None => Ok(Value::Null),
                Some(v) => Ok(Value::Number(if rooted { v.sqrt() } else { v })),
            }
        }
    }
}

/// The variance of the array argument: sample (divisor n−1) or population (divisor n). `None` for an
/// empty (all-null) input, matching the aggregate builtins. A single value with the sample divisor
/// is undefined (n−1 = 0) and errors.
fn variance_of(name: &str, args: &[Value], sample: bool) -> Result<Option<f64>, EvalError> {
    let vals = super::numeric_non_null(name, super::array_arg(name, args)?)?;
    let n = vals.len();
    if n == 0 {
        return Ok(None);
    }
    if sample && n < 2 {
        return Err(EvalError::BadArg(format!(
            "{name}: needs at least two values"
        )));
    }
    let mean = vals.iter().sum::<f64>() / n as f64;
    let ss: f64 = vals.iter().map(|x| (x - mean) * (x - mean)).sum();
    let divisor = if sample { (n - 1) as f64 } else { n as f64 };
    Ok(Some(ss / divisor))
}

/// The paired numeric statistics over two array arguments: Pearson `r` for correlation, sample
/// covariance (divisor n−1) otherwise. Pairs where either element is null are skipped (the aggregate
/// null rule); a non-numeric element errors. An empty (all-null) input gives `None`, a single usable
/// pair is undefined (n−1 = 0 or a zero-variance denominator) and is reported, and correlation over a
/// constant series is undefined (zero variance) → `None`. A non-array argument reports the record-set
/// form needing a data context, like [`super::array_arg`].
fn pair_statistic(name: &str, args: &[Value], correlation: bool) -> Result<Value, EvalError> {
    let pairs = paired_numbers(name, args)?;
    let n = pairs.len();
    if n == 0 {
        return Ok(Value::Null);
    }
    if n < 2 {
        return Err(EvalError::BadArg(format!(
            "{name}: needs at least two pairs"
        )));
    }
    let mean_x = pairs.iter().map(|(x, ..)| x).sum::<f64>() / n as f64;
    let mean_y = pairs.iter().map(|(.., y)| y).sum::<f64>() / n as f64;
    let (mut sxx, mut syy, mut sxy) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (x, y) in &pairs {
        let dx = x - mean_x;
        let dy = y - mean_y;
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    if correlation {
        // A constant series has zero variance, so `r` is undefined — return null rather than NaN.
        if sxx == 0.0 || syy == 0.0 {
            return Ok(Value::Null);
        }
        Ok(Value::Number(sxy / (sxx * syy).sqrt()))
    } else {
        Ok(Value::Number(sxy / (n - 1) as f64))
    }
}

/// Zip the two array arguments into `(x, y)` pairs, stopping at the shorter and skipping any pair
/// with a null element. A non-numeric (non-null) element is a type mismatch.
fn paired_numbers(name: &str, args: &[Value]) -> Result<Vec<(f64, f64)>, EvalError> {
    let (a, b) = (array_at(name, args, 0)?, array_at(name, args, 1)?);
    let mut out = Vec::new();
    for (x, y) in a.iter().zip(b.iter()) {
        if x.is_null() || y.is_null() {
            continue;
        }
        let (xn, yn) = (
            x.as_number().ok_or_else(|| super::mismatch(name, x))?,
            y.as_number().ok_or_else(|| super::mismatch(name, y))?,
        );
        out.push((xn, yn));
    }
    Ok(out)
}

/// The `i`-th argument as an array slice, reporting the record-set form needing a data context when
/// it is not an array (mirroring [`super::array_arg`] for a single named position).
fn array_at<'a>(name: &str, args: &'a [Value], i: usize) -> Result<&'a [Value], EvalError> {
    match args.get(i) {
        Some(Value::Array(a)) => Ok(a),
        _ => Err(EvalError::Unsupported(format!(
            "{name} over records (needs data context)"
        ))),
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

    #[test]
    fn sample_vs_population_divisor() {
        // Fixture [1,10,15,20,25]: mean 14.2, Σ(dev²) = 342.8.
        assert!((num("Variance([1, 10, 15, 20, 25])") - 85.7).abs() < 1e-9); // 342.8 / 4
        assert!((num("PopulationVariance([1, 10, 15, 20, 25])") - 68.56).abs() < 1e-9); // 342.8 / 5
        assert!((num("StdDev([1, 10, 15, 20, 25])") - 85.7_f64.sqrt()).abs() < 1e-9);
        assert!((num("PopulationStdDev([1, 10, 15, 20, 25])") - 68.56_f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn nulls_are_skipped() {
        let ctx = crate::eval::MapContext::default().with_field(
            crate::token::RefKind::Field,
            "t.n",
            Value::Null,
        );
        let (ast, _) = parse("Variance([1, {t.n}, 10, 15, 20, 25])", Syntax::Crystal);
        assert!((matches!(eval(&ast, &ctx), Ok(Value::Number(n)) if (n - 85.7).abs() < 1e-9)));
    }

    #[test]
    fn correlation_and_covariance() {
        // Perfectly correlated and anti-correlated pairs give r = ±1; covariance is sample (n−1).
        assert!((num("Correlation([1, 2, 3], [2, 4, 6])") - 1.0).abs() < 1e-9);
        assert!((num("Correlation([1, 2, 3], [3, 2, 1])") + 1.0).abs() < 1e-9);
        // [1,2,3] × [2,4,6]: mean_x 2, mean_y 4, Σ(dx·dy)=4, /(n−1)=2.
        assert!((num("Covariance([1, 2, 3], [2, 4, 6])") - 2.0).abs() < 1e-9);
        // A constant series has zero variance, so r is undefined → null (no NaN).
        assert!(matches!(
            run("Correlation([1, 2, 3], [5, 5, 5])"),
            Ok(Value::Null)
        ));
        // A null in either series drops that pair from both sums.
        let ctx = crate::eval::MapContext::default().with_field(
            crate::token::RefKind::Field,
            "t.n",
            Value::Null,
        );
        let (ast, _) = parse("Covariance([1, 2, 3], [2, {t.n}, 6])", Syntax::Crystal);
        assert!(matches!(eval(&ast, &ctx), Ok(Value::Number(n)) if (n - 4.0).abs() < 1e-9));
        // A single usable pair is undefined (n−1 = 0): a clean BadArg, not a divide-by-zero.
        assert!(matches!(
            run("Correlation([1], [2])"),
            Err(EvalError::BadArg(_))
        ));
        // Every pair null → empty input → null (the aggregate null rule), not an error.
        let (ast, _) = parse(
            "Covariance([{t.n}, {t.n}], [{t.n}, {t.n}])",
            Syntax::Crystal,
        );
        assert!(matches!(eval(&ast, &ctx), Ok(Value::Null)));
        // A non-numeric element is a type mismatch, not a skipped pair or silent zero.
        let (ast, _) = parse(r#"Covariance([1, 2], [2, "x"])"#, Syntax::Crystal);
        assert!(matches!(
            eval(&ast, &EmptyContext),
            Err(EvalError::TypeMismatch { .. })
        ));
        // The record-set form (scalar field arguments) needs the data pipeline.
        let ctx = crate::eval::MapContext::default().with_field(
            crate::token::RefKind::Field,
            "t.x",
            Value::Number(5.0),
        );
        let (ast, _) = parse("Correlation({t.x}, {t.x})", Syntax::Crystal);
        assert!(matches!(eval(&ast, &ctx), Err(EvalError::Unsupported(_))));
    }

    #[test]
    fn edge_and_error_cases() {
        // Constant data has zero dispersion.
        assert_eq!(num("PopulationVariance([5, 5, 5])"), 0.0);
        // A single value has no sample variance (n−1 = 0).
        assert!(matches!(run("Variance([5])"), Err(EvalError::BadArg(_))));
        // Population variance of one value is defined (zero).
        assert_eq!(num("PopulationVariance([5])"), 0.0);
        // The record-set form (a scalar field argument) needs a data context.
        let ctx = crate::eval::MapContext::default().with_field(
            crate::token::RefKind::Field,
            "t.x",
            Value::Number(5.0),
        );
        let (ast, _) = parse("StdDev({t.x})", Syntax::Crystal);
        assert!(matches!(eval(&ast, &ctx), Err(EvalError::Unsupported(_))));
    }
}
