//! Record-selection push-down.
//!
//! The native engine pushes the *translatable* part of a report's `RecordSelectionFormula` into the
//! SQL `WHERE` so the server returns fewer rows, then applies the rest per-record. This module does
//! the translatable half: it parses the Crystal formula and emits
//! SQL for the conjuncts it can prove equivalent, and reports whether the *whole* formula was
//! captured. Anything it cannot prove equivalent is left out; the pipeline still evaluates the full
//! formula client-side, so the result set is unchanged — this is a fetch-size optimization, never a
//! correctness lever, so when in doubt a construct is **not** pushed down.
//!
//! The translatable subset:
//! - field-vs-literal comparisons (`= <> < > <= >=`) combined with `And`/`Or`/`Not`,
//! - `In`-lists (`{f} in [a, b, c]` → `IN (…)` and bound multi-value/range `{f} in {?Param}`),
//! - `To`-ranges (`{f} in a to b` → `BETWEEN` / half-open bound pairs),
//! - `StartsWith` / `Like` (→ SQL `LIKE … ESCAPE '\'`, translating Crystal's `*`/`?` wildcards),
//! - `IsNull({f})` (→ `IS NULL`),
//! - date/time literals (`#2024-01-31#`) and constant `Date`/`DateSerial`/`CDate`/`DateTime`/`Time`
//!   constructors (→ dialect-typed SQL literals),
//! - sargable `Year({date_field}) <cmp> <year>` predicates (→ half-open year-start date bounds).
//!
//! Parameter binding: a `{?Name}` reference resolves to that parameter's current value
//! (supplied by the caller), emitted as its SQL literal — so a selection comparing a field to a
//! parameter pushes the concrete value into the `WHERE`.

use crate::{Dialect, QueryColumn};
use rpt_formula::ast::{Node, NodeKind};
use rpt_formula::eval::{Date, Time, Value};
use rpt_formula::token::op;
use rpt_formula::{parse, RefKind, Syntax};
use rpt_model::FieldValueType;
use std::collections::HashMap;

/// The result of pushing a selection formula down to SQL.
#[derive(Debug, Clone, PartialEq)]
pub struct PushDown {
    /// The `WHERE` body (without the `WHERE` keyword), or `None` if nothing was translatable.
    pub where_sql: Option<String>,
    /// Whether the *entire* formula was captured by `where_sql`. When `false`, the caller must still
    /// apply the formula per-row (it always may — this is purely an optimization hint).
    pub fully_pushed: bool,
    /// The source text of each conjunct that could not be translated, so a caller can say which parts
    /// of the selection the database is not doing rather than only that some part is missing.
    pub not_pushed: Vec<String>,
}

/// Translate the pushable subset of `formula` against the query's `columns`, binding no parameter
/// values (a `{?Name}` reference is left to the per-row pipeline). A convenience wrapper over
/// [`push_down_selection_with_params`] for callers with no parameters to bind.
#[cfg(test)]
fn push_down_selection(formula: &str, columns: &[QueryColumn]) -> PushDown {
    push_down_selection_with_params(formula, columns, &[])
}

/// Like `push_down_selection` but binds parameter current-values (`{?Name}` → its SQL literal),
/// so a selection comparing a field to a parameter pushes the concrete value into the `WHERE`.
/// `params` are `(name, value)` pairs (the name matched case-insensitively, with an
/// optional leading `?`). Emits PostgreSQL SQL; see [`push_down_selection_for`] for another dialect.
pub fn push_down_selection_with_params(
    formula: &str,
    columns: &[QueryColumn],
    params: &[(String, Value)],
) -> PushDown {
    push_down_selection_for(formula, columns, params, Dialect::Postgres)
}

/// [`push_down_selection_with_params`] for `dialect`: identifiers are quoted and literals written the way
/// that dialect wants them — on SQL Server `[alias].[field]`, `CAST('…' AS date)`, `1`/`0` for a
/// boolean and `N'…'` for a string that is not plain ASCII.
pub fn push_down_selection_for(
    formula: &str,
    columns: &[QueryColumn],
    params: &[(String, Value)],
    dialect: Dialect,
) -> PushDown {
    if formula.trim().is_empty() {
        return PushDown {
            where_sql: None,
            fully_pushed: true,
            not_pushed: Vec::new(),
        };
    }
    let lookup = FieldLookup::new(columns, dialect);
    let params = ParamLookup::new(params, dialect);
    let (root, _) = parse(formula, Syntax::Crystal);

    // Split the top-level `And` chain: each conjunct can be pushed or kept independently.
    let conjuncts = split_and(&root);
    let mut pushed: Vec<String> = Vec::new();
    let mut not_pushed: Vec<String> = Vec::new();
    let mut all = true;
    for c in &conjuncts {
        match translate(c, &lookup, &params) {
            Some(sql) => pushed.push(sql),
            None => {
                all = false;
                // The conjunct's own source text, so the report names the predicate rather than its
                // position. A span of 0..0 means the node has no source origin — skip rather than
                // quote the whole formula.
                let span = c.span;
                if span.end > span.start
                    && formula.is_char_boundary(span.start)
                    && formula.is_char_boundary(span.end)
                {
                    not_pushed.push(formula[span.start..span.end].trim().to_string());
                }
            }
        }
    }

    PushDown {
        where_sql: if pushed.is_empty() {
            None
        } else {
            Some(pushed.join(" AND "))
        },
        fully_pushed: all && !conjuncts.is_empty(),
        not_pushed,
    }
}

/// Flatten a top-level `And` chain (and unwrap a single-statement `Seq`) into its conjuncts.
fn split_and(node: &Node) -> Vec<&Node> {
    match &node.kind {
        NodeKind::Binary { op, left, right } if *op == op::AND => {
            let mut v = split_and(left);
            v.extend(split_and(right));
            v
        }
        NodeKind::Seq(stmts) if stmts.len() == 1 => split_and(&stmts[0]),
        _ => vec![node],
    }
}

/// Translate a boolean expression node to SQL, or `None` if any part is untranslatable.
fn translate(node: &Node, lookup: &FieldLookup, params: &ParamLookup) -> Option<String> {
    match &node.kind {
        NodeKind::Binary { op, left, right } => {
            let o = *op;
            if o == op::AND || o == op::OR {
                let l = translate(left, lookup, params)?;
                let r = translate(right, lookup, params)?;
                let kw = if o == op::AND { "AND" } else { "OR" };
                Some(format!("({l} {kw} {r})"))
            } else if let Some(cmp) = compare_op(o) {
                if let Some(year_sql) = translate_year_comparison(o, left, right, lookup, params) {
                    return Some(year_sql);
                }
                let l = operand(left, lookup, params)?;
                let r = operand(right, lookup, params)?;
                Some(format!("{l} {cmp} {r}"))
            } else if o == op::IN {
                translate_in(left, right, lookup, params)
            } else if o == op::LIKE || o == op::STARTS_WITH {
                translate_like(o, left, right, lookup, params)
            } else {
                None
            }
        }
        NodeKind::Unary { op, expr } if *op == op::NOT => {
            let x = translate(expr, lookup, params)?;
            Some(format!("(NOT {x})"))
        }
        // `IsNull({f})` — the only translatable call form.
        NodeKind::Call { name, args } if name.eq_ignore_ascii_case("isnull") && args.len() == 1 => {
            let f = field_sql(&args[0], lookup)?;
            Some(format!("{f} IS NULL"))
        }
        _ => None,
    }
}

/// Translate `{field} In <right>`: either an array literal (`IN (…)`) or a `To`-range (`BETWEEN` /
/// half-open bounds). The left side must be a field reference.
fn translate_in(
    left: &Node,
    right: &Node,
    lookup: &FieldLookup,
    params: &ParamLookup,
) -> Option<String> {
    let f = field_sql(left, lookup)?;
    match &right.kind {
        NodeKind::Array(items) => {
            if items.is_empty() {
                return None; // `IN ()` is not valid SQL — leave it to the pipeline.
            }
            let vals = items
                .iter()
                .map(|i| operand(i, lookup, params))
                .collect::<Option<Vec<_>>>()?;
            Some(format!("{f} IN ({})", vals.join(", ")))
        }
        // `{f} in lo to hi` — a range membership test.
        NodeKind::Binary {
            op: range_op,
            left: lo,
            right: hi,
        } if is_range_op(*range_op) => translate_range(&f, *range_op, lo, hi, lookup, params),
        // `{f} in {?Param}` — a bound multi-value, range, or single-value parameter.
        NodeKind::Reference {
            kind: RefKind::Parameter,
            name,
        } => translate_in_param(&f, params.resolve_value(name)?, lookup.dialect),
        _ => None,
    }
}

/// Translate `{field} In <bound-parameter-value>` to SQL (`IN (…)`, `BETWEEN`/bounds, or `= v`).
fn translate_in_param(f: &str, value: &Value, dialect: Dialect) -> Option<String> {
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                return None;
            }
            if items.iter().any(|item| matches!(item, Value::Range { .. })) {
                let parts = items
                    .iter()
                    .map(|item| translate_in_param(f, item, dialect))
                    .collect::<Option<Vec<_>>>()?;
                if parts.len() == 1 {
                    Some(parts.into_iter().next().unwrap_or_default())
                } else {
                    Some(format!("({})", parts.join(" OR ")))
                }
            } else {
                let vals = items
                    .iter()
                    .map(|item| value_to_sql(item, dialect))
                    .collect::<Option<Vec<_>>>()?;
                Some(format!("{f} IN ({})", vals.join(", ")))
            }
        }
        Value::Range {
            lo,
            hi,
            lo_incl,
            hi_incl,
        } => {
            let lo_sql = if lo.is_null() {
                None
            } else {
                Some(value_to_sql(lo, dialect)?)
            };
            let hi_sql = if hi.is_null() {
                None
            } else {
                Some(value_to_sql(hi, dialect)?)
            };
            let lo_op = if *lo_incl { ">=" } else { ">" };
            let hi_op = if *hi_incl { "<=" } else { "<" };
            match (lo_sql, hi_sql) {
                (Some(lo_s), Some(hi_s)) if *lo_incl && *hi_incl => {
                    Some(format!("{f} BETWEEN {lo_s} AND {hi_s}"))
                }
                (Some(lo_s), Some(hi_s)) => {
                    Some(format!("({f} {lo_op} {lo_s} AND {f} {hi_op} {hi_s})"))
                }
                (Some(lo_s), None) => Some(format!("{f} {lo_op} {lo_s}")),
                (None, Some(hi_s)) => Some(format!("{f} {hi_op} {hi_s}")),
                (None, None) => None,
            }
        }
        other => {
            let sql = value_to_sql(other, dialect)?;
            Some(format!("{f} = {sql}"))
        }
    }
}

/// Translate a sargable `Year({date_or_datetime_field}) <cmp> <year>` (or reversed `<year> <cmp>
/// Year({field})`) comparison into index-friendly half-open year-start date bounds.
fn translate_year_comparison(
    o: u8,
    left: &Node,
    right: &Node,
    lookup: &FieldLookup,
    params: &ParamLookup,
) -> Option<String> {
    let ((field_sql, vt), cmp_op, year) = if let (Some(ft), Some(y)) = (
        extract_year_field(left, lookup),
        extract_year_int(right, params),
    ) {
        (ft, o, y)
    } else if let (Some(y), Some(ft), Some(flipped)) = (
        extract_year_int(left, params),
        extract_year_field(right, lookup),
        flip_compare_op(o),
    ) {
        (ft, flipped, y)
    } else {
        return None;
    };
    let start = year_boundary_literal(year, vt, lookup.dialect);
    let next = year_boundary_literal(year + 1, vt, lookup.dialect);
    Some(match cmp_op {
        op::GE => format!("{field_sql} >= {start}"),
        op::GT => format!("{field_sql} >= {next}"),
        op::LT => format!("{field_sql} < {start}"),
        op::LE => format!("{field_sql} < {next}"),
        op::EQ => format!("({field_sql} >= {start} AND {field_sql} < {next})"),
        op::NE => format!("({field_sql} < {start} OR {field_sql} >= {next})"),
        _ => return None,
    })
}

/// Flip a comparison opcode when reversing operand order (`2022 <= Year({f})` → `Year({f}) >= 2022`).
fn flip_compare_op(o: u8) -> Option<u8> {
    Some(match o {
        op::EQ => op::EQ,
        op::NE => op::NE,
        op::LT => op::GT,
        op::GT => op::LT,
        op::LE => op::GE,
        op::GE => op::LE,
        _ => return None,
    })
}

/// Match `Year({f})` when `{f}` resolves to a column declared as `Date` or `DateTime`.
fn extract_year_field(node: &Node, lookup: &FieldLookup) -> Option<(String, FieldValueType)> {
    let NodeKind::Call { name, args } = &node.kind else {
        return None;
    };
    if !name.eq_ignore_ascii_case("year") || args.len() != 1 {
        return None;
    }
    let NodeKind::Reference {
        kind: RefKind::Field,
        name: field_name,
    } = &args[0].kind
    else {
        return None;
    };
    let (sql, vt) = lookup.resolve_with_type(field_name)?;
    matches!(vt, FieldValueType::Date | FieldValueType::DateTime).then_some((sql, vt))
}

/// Extract a constant 4-digit calendar year (`1..=9998`, so `year + 1` stays in ISO range) from an
/// integer literal or bound numeric parameter.
fn extract_year_int(node: &Node, params: &ParamLookup) -> Option<i32> {
    let year = match &node.kind {
        NodeKind::Number(_) => const_int(node)?,
        NodeKind::Reference {
            kind: RefKind::Parameter,
            name,
        } => {
            let raw = match params.resolve_value(name)? {
                Value::Array(items) if items.len() == 1 => &items[0],
                v => v,
            };
            let n = match raw {
                Value::Number(n) | Value::Currency(n) => *n,
                _ => return None,
            };
            if !n.is_finite() || n.fract() != 0.0 || !(1.0..=9998.0).contains(&n) {
                return None;
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "checked finite integer within 1..=9998"
            )]
            {
                n as i32
            }
        }
        _ => return None,
    };
    (1..=9998).contains(&year).then_some(year)
}

/// SQL literal for `year-01-01` matched to the column's declared temporal type and dialect.
/// SQLite keeps ISO date text `'YYYY-MM-DD'` for both `Date` and `DateTime` columns because
/// lexicographical comparison `'YYYY-MM-DD HH:MM:SS' >= 'YYYY-MM-DD'` holds for both date-only and
/// full-timestamp strings.
fn year_boundary_literal(year: i32, vt: FieldValueType, dialect: Dialect) -> String {
    let d = Date::new(year, 1, 1);
    if vt == FieldValueType::DateTime && dialect != Dialect::Sqlite {
        sql_timestamp_literal(&d, &Time::new(0, 0, 0), dialect)
    } else {
        sql_date_literal(&d, dialect)
    }
}

/// Whether `op` is one of the four `To`-range operators.
fn is_range_op(o: u8) -> bool {
    matches!(
        o,
        op::RANGE_TO | op::RANGE_LO_EXCL | op::RANGE_HI_EXCL | op::RANGE_BOTH_EXCL
    )
}

/// Translate `field <range-op> lo..hi` membership to SQL. The fully-closed `To` maps to `BETWEEN`;
/// the half-open forms map to an explicit `>`/`>=` … `AND` … `<`/`<=` pair.
fn translate_range(
    f: &str,
    range_op: u8,
    lo: &Node,
    hi: &Node,
    lookup: &FieldLookup,
    params: &ParamLookup,
) -> Option<String> {
    let lo = operand(lo, lookup, params)?;
    let hi = operand(hi, lookup, params)?;
    if range_op == op::RANGE_TO {
        return Some(format!("{f} BETWEEN {lo} AND {hi}"));
    }
    let lo_op = if range_op == op::RANGE_LO_EXCL || range_op == op::RANGE_BOTH_EXCL {
        ">"
    } else {
        ">="
    };
    let hi_op = if range_op == op::RANGE_HI_EXCL || range_op == op::RANGE_BOTH_EXCL {
        "<"
    } else {
        "<="
    };
    Some(format!("({f} {lo_op} {lo} AND {f} {hi_op} {hi})"))
}

/// Translate `{field} StartsWith "x"` / `{field} Like "pat"` to a SQL `LIKE … ESCAPE '\'`. The right
/// side must be a string literal (so the pattern is known at build time and can be escaped safely).
/// `StartsWith` is an anchored literal prefix; `Like` translates Crystal's `*`/`?` wildcards to SQL
/// `%`/`_` while escaping any literal `%`/`_`/`\` in the pattern.
fn translate_like(
    o: u8,
    left: &Node,
    right: &Node,
    lookup: &FieldLookup,
    _params: &ParamLookup,
) -> Option<String> {
    let f = field_sql(left, lookup)?;
    let NodeKind::Str(pat) = &right.kind else {
        return None; // only a literal pattern can be translated safely
    };
    let sql_pat = if o == op::STARTS_WITH {
        // Anchored literal prefix: escape LIKE metacharacters, then append `%`.
        format!("{}%", escape_like_literal(pat))
    } else {
        crystal_like_to_sql(pat)
    };
    Some(format!(
        "{f} LIKE {} ESCAPE '\\'",
        sql_string(&sql_pat, lookup.dialect)
    ))
}

/// Escape the SQL `LIKE` metacharacters (`\ % _`) in a literal so it matches verbatim (paired with
/// `ESCAPE '\'`).
fn escape_like_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Translate a Crystal `Like` pattern (DOS-style `*` = any run, `?` = one char) to a SQL `LIKE`
/// pattern, escaping any literal SQL metacharacter (`% _ \`) so only the Crystal wildcards act.
fn crystal_like_to_sql(pat: &str) -> String {
    let mut out = String::with_capacity(pat.len());
    for ch in pat.chars() {
        match ch {
            '*' => out.push('%'),
            '?' => out.push('_'),
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Translate a comparison operand (a field reference, literal, or bound parameter) to SQL.
fn operand(node: &Node, lookup: &FieldLookup, params: &ParamLookup) -> Option<String> {
    match &node.kind {
        NodeKind::Reference {
            kind: RefKind::Field,
            name,
        } => lookup.resolve(name),
        NodeKind::Reference {
            kind: RefKind::Parameter,
            name,
        } => params.resolve(name),
        NodeKind::Number(s) => {
            // Validate it is a real number literal before trusting it in SQL.
            s.trim().parse::<f64>().ok().map(|_| s.trim().to_string())
        }
        NodeKind::Str(s) => Some(sql_string(s, lookup.dialect)),
        NodeKind::Bool(b) => Some(bool_literal(*b, lookup.dialect)),
        NodeKind::DateLit(s) => date_literal_sql(s, lookup.dialect),
        NodeKind::Call { name, args } => temporal_call_sql(name, args, lookup.dialect),
        NodeKind::Unary { op: o, expr } if *o == op::UNARY_MINUS => {
            if let NodeKind::Number(s) = &expr.kind {
                s.trim()
                    .parse::<f64>()
                    .ok()
                    .map(|_| format!("-{}", s.trim()))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The SQL for a node that must be a plain field reference (used where a literal makes no sense —
/// `IN`, `Like`, `IsNull`).
fn field_sql(node: &Node, lookup: &FieldLookup) -> Option<String> {
    match &node.kind {
        NodeKind::Reference {
            kind: RefKind::Field,
            name,
        } => lookup.resolve(name),
        _ => None,
    }
}

/// Map a comparison opcode to its SQL operator.
fn compare_op(o: u8) -> Option<&'static str> {
    Some(match o {
        op::EQ => "=",
        op::NE => "<>",
        op::LT => "<",
        op::GT => ">",
        op::LE => "<=",
        op::GE => ">=",
        _ => return None,
    })
}

/// Translate a Crystal `#…#` date/time literal to a SQL typed literal, or `None` if it isn't a plain
/// date / datetime (a bare time, or an out-of-range component, is left to the per-row pipeline).
///
/// The literal syntax is parsed by [`rpt_formula::parse_date_literal`] — the one shared parser —
/// so every spelling it accepts (numeric `#m/d/yyyy#` / `#yyyy-m-d#`, textual `#Month d, yyyy#`, an
/// `AM`/`PM` time tail) can push down. The component-range guard keeps push-down conservative: a
/// nonsensical value the parser tolerates (e.g. month 13) falls back rather than emitting a literal
/// the database would reject.
fn date_literal_sql(raw: &str, dialect: Dialect) -> Option<String> {
    match rpt_formula::parse_date_literal(raw).ok()? {
        Value::Date(d) if date_ymd_in_range(&d) => Some(sql_date_literal(&d, dialect)),
        Value::DateTime(d, t) if date_ymd_in_range(&d) && time_hms_in_range(&t) => {
            Some(sql_timestamp_literal(&d, &t, dialect))
        }
        _ => None,
    }
}

/// Translate constant Crystal date/time constructor calls (`Date(y, m, d)`, `DateSerial(y, m, d)`,
/// `CDate(...)`, `DateTime(...)`, `CDateTime(...)`, `Time(h, m, s)`, `TimeSerial(...)`, `CTime(...)`)
/// to dialect-native SQL literals. Any non-constant argument or out-of-range calendar component
/// (e.g. `DateSerial(2023, 2, 30)`, which Crystal carries over while SQL rejects) returns `None` so
/// the per-row pipeline evaluates it.
fn temporal_call_sql(name: &str, args: &[Node], dialect: Dialect) -> Option<String> {
    match name.to_ascii_lowercase().as_str() {
        "date" | "dateserial" | "cdate" => match args {
            [y, m, d] => {
                let date = const_calendar_date(y, m, d)?;
                Some(sql_date_literal(&date, dialect))
            }
            [arg] if !name.eq_ignore_ascii_case("dateserial") => {
                let NodeKind::Str(raw) = &arg.kind else {
                    return None;
                };
                match rpt_formula::parse_date_literal(raw).ok()? {
                    Value::Date(d) if date_ymd_in_range(&d) => Some(sql_date_literal(&d, dialect)),
                    _ => None,
                }
            }
            _ => None,
        },
        "datetime" | "cdatetime" => match args {
            [y, m, d] => {
                let date = const_calendar_date(y, m, d)?;
                Some(sql_timestamp_literal(&date, &Time::new(0, 0, 0), dialect))
            }
            [y, m, d, hh, mm, ss] => {
                let date = const_calendar_date(y, m, d)?;
                let time = const_clock_time(hh, mm, ss)?;
                Some(sql_timestamp_literal(&date, &time, dialect))
            }
            [arg] => {
                let NodeKind::Str(raw) = &arg.kind else {
                    return None;
                };
                match rpt_formula::parse_date_literal(raw).ok()? {
                    Value::Date(d) if date_ymd_in_range(&d) => {
                        Some(sql_timestamp_literal(&d, &Time::new(0, 0, 0), dialect))
                    }
                    Value::DateTime(d, t) if date_ymd_in_range(&d) && time_hms_in_range(&t) => {
                        Some(sql_timestamp_literal(&d, &t, dialect))
                    }
                    _ => None,
                }
            }
            _ => None,
        },
        "time" | "timeserial" | "ctime" => match args {
            [hh, mm, ss] => {
                let time = const_clock_time(hh, mm, ss)?;
                Some(sql_time_literal(&time, dialect))
            }
            [arg] if !name.eq_ignore_ascii_case("timeserial") => {
                let NodeKind::Str(raw) = &arg.kind else {
                    return None;
                };
                match rpt_formula::parse_date_literal(raw).ok()? {
                    Value::Time(t) if time_hms_in_range(&t) => Some(sql_time_literal(&t, dialect)),
                    _ => None,
                }
            }
            _ => None,
        },
        _ => None,
    }
}

/// Extract an exact integer literal (accepting integral float spellings like `2023` or `2023.0`).
fn const_int(node: &Node) -> Option<i32> {
    let NodeKind::Number(s) = &node.kind else {
        return None;
    };
    let n: f64 = s.trim().parse().ok()?;
    if !n.is_finite() || n.fract() != 0.0 || n < f64::from(i32::MIN) || n > f64::from(i32::MAX) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "checked finite integer within i32::MIN..=i32::MAX"
    )]
    Some(n as i32)
}

/// Build a strictly valid Gregorian calendar [`Date`] from three integer literal AST nodes.
fn const_calendar_date(y: &Node, m: &Node, d: &Node) -> Option<Date> {
    let year = const_int(y)?;
    let month = u8::try_from(const_int(m)?).ok()?;
    let day = u8::try_from(const_int(d)?).ok()?;
    let date = Date::new(year, month, day);
    date_ymd_in_range(&date).then_some(date)
}

/// Build a valid clock [`Time`] from three integer literal AST nodes.
fn const_clock_time(hh: &Node, mm: &Node, ss: &Node) -> Option<Time> {
    let hour = u8::try_from(const_int(hh)?).ok()?;
    let minute = u8::try_from(const_int(mm)?).ok()?;
    let second = u8::try_from(const_int(ss)?).ok()?;
    let time = Time::new(hour, minute, second);
    time_hms_in_range(&time).then_some(time)
}

/// A SQL typed date literal: `DATE 'yyyy-mm-dd'`, or `CAST('yyyy-mm-dd' AS date)` on SQL Server (which has
/// no `DATE '…'` form).
fn sql_date_literal(d: &Date, dialect: Dialect) -> String {
    let text = format!("{:04}-{:02}-{:02}", d.year, d.month, d.day);
    match dialect {
        Dialect::MsSql => format!("CAST('{text}' AS date)"),
        Dialect::Sqlite => format!("'{text}'"),
        Dialect::Odbc => format!("{{d '{text}'}}"),
        _ => format!("DATE '{text}'"),
    }
}

/// A SQL typed timestamp literal: `TIMESTAMP 'yyyy-mm-dd hh:mm:ss'`, `CAST('…' AS datetime2(0))`
/// on SQL Server, an ISO-8601 string literal on SQLite, or `{ts 'yyyy-mm-dd hh:mm:ss'}` in ODBC.
fn sql_timestamp_literal(d: &Date, t: &Time, dialect: Dialect) -> String {
    let text = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        d.year, d.month, d.day, t.hour, t.minute, t.second
    );
    match dialect {
        Dialect::MsSql => format!("CAST('{text}' AS datetime2(0))"),
        Dialect::Sqlite => format!("'{text}'"),
        Dialect::Odbc => format!("{{ts '{text}'}}"),
        _ => format!("TIMESTAMP '{text}'"),
    }
}

/// A SQL typed time literal: `TIME 'hh:mm:ss'`, `CAST('hh:mm:ss' AS time(0))` on SQL Server, or
/// an ISO-8601 string literal on SQLite, or `{t 'hh:mm:ss'}` in ODBC escape syntax.
fn sql_time_literal(t: &Time, dialect: Dialect) -> String {
    let text = format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second);
    match dialect {
        Dialect::MsSql => format!("CAST('{text}' AS time(0))"),
        Dialect::Sqlite => format!("'{text}'"),
        Dialect::Odbc => format!("{{t '{text}'}}"),
        Dialect::Oracle => format!("TO_DATE('{text}', 'HH24:MI:SS')"),
        _ => format!("TIME '{text}'"),
    }
}

/// A boolean literal: `TRUE`/`FALSE`, or `1`/`0` on SQL Server, ODBC, DB2, and Oracle.
fn bool_literal(b: bool, dialect: Dialect) -> String {
    match (dialect, b) {
        (Dialect::MsSql | Dialect::Odbc | Dialect::Db2 | Dialect::Oracle, true) => "1".to_string(),
        (Dialect::MsSql | Dialect::Odbc | Dialect::Db2 | Dialect::Oracle, false) => "0".to_string(),
        (_, true) => "TRUE".to_string(),
        (_, false) => "FALSE".to_string(),
    }
}

/// Whether a date's year, month, and day form a real Gregorian calendar date (`0001-01-01` through
/// `9999-12-31`). The formula parser and `DateSerial` tolerate out-of-range components (e.g. month
/// 13 or February 30); a literal built from them would be rejected by the database, so a value
/// failing this guard is left to the per-row pipeline instead of pushed down.
fn date_ymd_in_range(d: &Date) -> bool {
    if !(1..=9999).contains(&d.year) {
        return false;
    }
    let max_day = match d.month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (d.year % 4 == 0 && d.year % 100 != 0) || d.year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    (1..=max_day).contains(&d.day)
}

/// Whether a time's hour/minute/second fall in range (0–23, 0–59, 0–59). Same conservative guard as
/// [`date_ymd_in_range`]: an out-of-range component falls back rather than emitting invalid SQL.
fn time_hms_in_range(t: &Time) -> bool {
    t.hour <= 23 && t.minute <= 59 && t.second <= 59
}

/// A SQL single-quoted string literal (doubling embedded quotes). On SQL Server a string with any
/// non-ASCII character is written `N'…'`, so it is not read through the database's code page; plain ASCII
/// stays a `varchar` literal so a comparison with a `varchar` column can still use its index.
fn sql_string(s: &str, dialect: Dialect) -> String {
    let quoted = format!("'{}'", s.replace('\'', "''"));
    if dialect == Dialect::MsSql && !s.is_ascii() {
        format!("N{quoted}")
    } else {
        quoted
    }
}

/// The SQL literal form of a bound parameter [`Value`], or `None` for the kinds that have no safe
/// literal (Null / Array / Range — the pipeline still filters those).
fn value_to_sql(v: &Value, dialect: Dialect) -> Option<String> {
    Some(match v {
        Value::Number(n) | Value::Currency(n) => number_literal(*n)?,
        Value::Str(s) => sql_string(s, dialect),
        Value::Bool(b) => bool_literal(*b, dialect),
        Value::Date(d) => sql_date_literal(d, dialect),
        Value::Time(t) => sql_time_literal(t, dialect),
        Value::DateTime(d, t) => sql_timestamp_literal(d, t, dialect),
        // A single-element array (a multi-value param collapsed to one) can still bind; anything
        // richer (multi-element arrays, ranges) is left to the pipeline.
        Value::Array(items) if items.len() == 1 => value_to_sql(&items[0], dialect)?,
        _ => return None,
    })
}

/// Format an `f64` parameter value as a SQL numeric literal (integers without a decimal point, so
/// `42.0` binds as `42`), rejecting non-finite values.
fn number_literal(n: f64) -> Option<String> {
    if !n.is_finite() {
        return None;
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        Some(format!("{n:.0}"))
    } else {
        Some(format!("{n}"))
    }
}

/// Resolves a `{table.field}` reference name to its qualified `"alias"."field"` SQL, by full
/// `alias.field` key or by an unambiguous bare field name. SQL Expression columns (no table alias)
/// are excluded — a `{%name}` reference is never a `{table.field}` reference, and including them
/// could spuriously make a real field name ambiguous.
struct FieldLookup {
    by_key: HashMap<String, (String, FieldValueType)>,
    by_field: HashMap<String, Option<(String, FieldValueType)>>, // None = ambiguous (appears in >1 table)
    /// The dialect the predicate is written for: it quotes the references and shapes the literals.
    dialect: Dialect,
}

impl FieldLookup {
    fn new(columns: &[QueryColumn], dialect: Dialect) -> FieldLookup {
        let mut by_key = HashMap::new();
        let mut by_field: HashMap<String, Option<(String, FieldValueType)>> = HashMap::new();
        for c in columns {
            if c.expr.is_some() {
                continue; // SQL Expression column — not a table field reference.
            }
            let entry = (dialect.qualify(&c.alias, &c.field), c.value_type);
            by_key.insert(c.key().to_lowercase(), entry.clone());
            by_field
                .entry(c.field.to_lowercase())
                .and_modify(|e| *e = None) // seen twice → ambiguous
                .or_insert(Some(entry));
        }
        FieldLookup {
            by_key,
            by_field,
            dialect,
        }
    }

    fn resolve(&self, name: &str) -> Option<String> {
        self.resolve_with_type(name).map(|(sql, _)| sql)
    }

    fn resolve_with_type(&self, name: &str) -> Option<(String, FieldValueType)> {
        let lname = name.to_lowercase();
        if let Some(entry) = self.by_key.get(&lname) {
            return Some(entry.clone());
        }
        // Bare field name (or `table.field` whose alias differs) — accept only if unambiguous.
        let short = lname.rsplit('.').next().unwrap_or(&lname);
        self.by_field.get(short).cloned().flatten()
    }
}

/// Resolves a `{?Name}` parameter reference to its bound current value or SQL literal.
struct ParamLookup {
    by_name: HashMap<String, Value>, // normalized name → bound value
    dialect: Dialect,
}

impl ParamLookup {
    fn new(params: &[(String, Value)], dialect: Dialect) -> ParamLookup {
        let mut by_name = HashMap::new();
        for (name, value) in params {
            by_name.insert(normalize(name), value.clone());
        }
        ParamLookup { by_name, dialect }
    }

    fn resolve(&self, name: &str) -> Option<String> {
        let value = self.by_name.get(&normalize(name))?;
        value_to_sql(value, self.dialect)
    }

    fn resolve_value(&self, name: &str) -> Option<&Value> {
        self.by_name.get(&normalize(name))
    }
}

// Normalize a parameter name for matching (drop surrounding `{}`, a leading `?`, lowercase). Reuses
// the canonical implementation from `rpt-data` — rpt-query already depends on that crate — so the two
// can never drift.
use rpt_data::normalize_param_name as normalize;

#[cfg(test)]
mod tests {
    use super::*;
    use rpt_formula::eval::{Date, Time};
    use rpt_model::FieldValueType;

    fn cols() -> Vec<QueryColumn> {
        vec![
            QueryColumn {
                alias: "orders".into(),
                field: "amount".into(),
                value_type: FieldValueType::Number,
                expr: None,
            },
            QueryColumn {
                alias: "orders".into(),
                field: "status".into(),
                value_type: FieldValueType::String,
                expr: None,
            },
        ]
    }

    fn mssql(formula: &str) -> PushDown {
        push_down_selection_for(formula, &cols(), &[], Dialect::MsSql)
    }

    /// SQL Server: `[alias].[field]` references and a conjunction as a plain `AND` chain.
    #[test]
    fn mssql_quotes_with_brackets() {
        let p = mssql("{orders.amount} >= 10 And {orders.status} <> \"void\"");
        assert_eq!(
            p.where_sql.as_deref(),
            Some("[orders].[amount] >= 10 AND [orders].[status] <> 'void'")
        );
        assert!(p.fully_pushed);
    }

    /// A plain ASCII string stays a `varchar` literal (an index on a `varchar` column stays usable); one
    /// with any other character is written `N'…'`.
    #[test]
    fn mssql_writes_unicode_strings_with_n_prefix() {
        let ascii = mssql("{orders.status} = \"o'brien\"");
        assert_eq!(
            ascii.where_sql.as_deref(),
            Some("[orders].[status] = 'o''brien'")
        );
        let unicode = mssql("{orders.status} = \"Ærlig\"");
        assert_eq!(
            unicode.where_sql.as_deref(),
            Some("[orders].[status] = N'Ærlig'")
        );
    }

    /// SQL Server has neither `DATE '…'` nor `TRUE`: dates are cast, booleans are `1`/`0`.
    #[test]
    fn mssql_writes_dates_and_booleans_without_postgres_keywords() {
        let d = mssql("{orders.amount} >= #2024-01-31#");
        assert_eq!(
            d.where_sql.as_deref(),
            Some("[orders].[amount] >= CAST('2024-01-31' AS date)")
        );
        let dt = mssql("{orders.amount} < #2024-01-31 08:30:00#");
        assert_eq!(
            dt.where_sql.as_deref(),
            Some("[orders].[amount] < CAST('2024-01-31 08:30:00' AS datetime2(0))")
        );
        let b = mssql("{orders.status} = true");
        assert_eq!(b.where_sql.as_deref(), Some("[orders].[status] = 1"));
        let f = mssql("{orders.status} = false");
        assert_eq!(f.where_sql.as_deref(), Some("[orders].[status] = 0"));
        for p in [&d, &dt, &b, &f] {
            let sql = p.where_sql.as_deref().unwrap();
            assert!(
                !sql.contains("DATE '") && !sql.contains("TIMESTAMP") && !sql.contains("TRUE"),
                "{sql}"
            );
        }
    }

    /// `IN`, ranges, `Like` and `IsNull` translate unchanged apart from the quoting.
    #[test]
    fn mssql_translates_in_between_like_and_isnull() {
        assert_eq!(
            mssql("{orders.amount} in [1, 2, 3]").where_sql.as_deref(),
            Some("[orders].[amount] IN (1, 2, 3)")
        );
        assert_eq!(
            mssql("{orders.amount} in 1 to 9").where_sql.as_deref(),
            Some("[orders].[amount] BETWEEN 1 AND 9")
        );
        assert_eq!(
            mssql("{orders.status} like \"a*\"").where_sql.as_deref(),
            Some(r"[orders].[status] LIKE 'a%' ESCAPE '\'")
        );
        assert_eq!(
            mssql("isnull({orders.status})").where_sql.as_deref(),
            Some("[orders].[status] IS NULL")
        );
    }

    /// A bound parameter is written as a literal for the dialect too.
    #[test]
    fn mssql_binds_parameters_as_t_sql_literals() {
        let params = vec![
            ("day".to_string(), Value::Date(Date::new(2024, 1, 31))),
            ("flag".to_string(), Value::Bool(true)),
            ("name".to_string(), Value::Str("Ærlig".into())),
        ];
        let p = push_down_selection_for(
            "{orders.amount} >= {?day} and {orders.status} = {?flag} and {orders.status} = {?name}",
            &cols(),
            &params,
            Dialect::MsSql,
        );
        assert_eq!(
            p.where_sql.as_deref(),
            Some("[orders].[amount] >= CAST('2024-01-31' AS date) AND [orders].[status] = 1 AND [orders].[status] = N'Ærlig'")
        );
    }

    #[test]
    fn sqlite_uses_iso_string_temporal_literals() {
        let params = vec![
            ("d".to_string(), Value::Date(Date::new(2024, 1, 31))),
            (
                "dt".to_string(),
                Value::DateTime(Date::new(2024, 1, 31), Time::new(8, 30, 0)),
            ),
            ("t".to_string(), Value::Time(Time::new(8, 30, 0))),
        ];
        let p = push_down_selection_for(
            "{orders.amount} >= {?d} and {orders.amount} < {?dt} and {orders.status} = {?t}",
            &cols(),
            &params,
            Dialect::Sqlite,
        );
        assert_eq!(
            p.where_sql.as_deref(),
            Some(
                r#""orders"."amount" >= '2024-01-31' AND "orders"."amount" < '2024-01-31 08:30:00' AND "orders"."status" = '08:30:00'"#
            )
        );
        assert!(p.not_pushed.is_empty());
    }

    #[test]
    fn simple_numeric_comparison_pushes() {
        let p = push_down_selection("{orders.amount} > 100", &cols());
        assert_eq!(p.where_sql.as_deref(), Some(r#""orders"."amount" > 100"#));
        assert!(p.fully_pushed);
    }

    #[test]
    fn string_equality_pushes_with_quoting() {
        let p = push_down_selection("{orders.status} = \"o'brien\"", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."status" = 'o''brien'"#)
        );
        assert!(p.fully_pushed);
    }

    #[test]
    fn and_of_two_conjuncts() {
        let p = push_down_selection(
            "{orders.amount} >= 10 And {orders.status} <> \"void\"",
            &cols(),
        );
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."amount" >= 10 AND "orders"."status" <> 'void'"#)
        );
        assert!(p.fully_pushed);
    }

    #[test]
    fn partial_push_keeps_translatable_conjunct_only() {
        // Second conjunct references a formula → untranslatable; first still pushes.
        let p = push_down_selection("{orders.amount} > 0 And {@custom} = 1", &cols());
        assert_eq!(p.where_sql.as_deref(), Some(r#""orders"."amount" > 0"#));
        assert!(
            !p.fully_pushed,
            "not fully captured — pipeline still filters"
        );
    }

    #[test]
    fn untranslatable_formula_pushes_nothing() {
        let p = push_down_selection("{@x} > 0", &cols());
        assert_eq!(p.where_sql, None);
        assert!(!p.fully_pushed);
    }

    #[test]
    fn empty_formula_is_noop() {
        let p = push_down_selection("", &cols());
        assert_eq!(p.where_sql, None);
        assert!(p.fully_pushed);
    }

    #[test]
    fn or_and_not_translate() {
        let p = push_down_selection(
            "Not ({orders.status} = \"x\") Or {orders.amount} = 5",
            &cols(),
        );
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#"((NOT "orders"."status" = 'x') OR "orders"."amount" = 5)"#)
        );
    }

    // --- richer predicates ---------------------------------------------------------------------

    #[test]
    fn in_list_pushes() {
        let p = push_down_selection("{orders.status} in [\"a\", \"b\", \"c\"]", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."status" IN ('a', 'b', 'c')"#)
        );
        assert!(p.fully_pushed);
    }

    #[test]
    fn numeric_in_list_pushes() {
        let p = push_down_selection("{orders.amount} in [1, 2, 3]", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."amount" IN (1, 2, 3)"#)
        );
    }

    #[test]
    fn to_range_becomes_between() {
        let p = push_down_selection("{orders.amount} in 10 to 20", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."amount" BETWEEN 10 AND 20"#)
        );
        assert!(p.fully_pushed);
    }

    #[test]
    fn half_open_range_expands_to_bounds() {
        let p = push_down_selection("{orders.amount} in 10 to_ 20", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#"("orders"."amount" >= 10 AND "orders"."amount" < 20)"#)
        );
    }

    #[test]
    fn startswith_pushes_as_like_prefix() {
        let p = push_down_selection("{orders.status} startswith \"po\"", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."status" LIKE 'po%' ESCAPE '\'"#)
        );
        assert!(p.fully_pushed);
    }

    #[test]
    fn startswith_escapes_like_metacharacters() {
        let p = push_down_selection("{orders.status} startswith \"50%_\"", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."status" LIKE '50\%\_%' ESCAPE '\'"#)
        );
    }

    #[test]
    fn like_translates_crystal_wildcards() {
        // Crystal `*` → SQL `%`, `?` → `_`; a literal `%` in the pattern is escaped.
        let p = push_down_selection("{orders.status} like \"A?C*\"", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."status" LIKE 'A_C%' ESCAPE '\'"#)
        );
    }

    #[test]
    fn isnull_pushes_is_null() {
        let p = push_down_selection("IsNull({orders.status})", &cols());
        assert_eq!(p.where_sql.as_deref(), Some(r#""orders"."status" IS NULL"#));
        assert!(p.fully_pushed);
    }

    #[test]
    fn not_isnull_pushes() {
        let p = push_down_selection("Not IsNull({orders.status})", &cols());
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#"(NOT "orders"."status" IS NULL)"#)
        );
    }

    #[test]
    fn date_literal_pushes_as_typed_literal() {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::Date,
            expr: None,
        });
        let p = push_down_selection("{orders.ship_date} >= #2024-01-31#", &c);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."ship_date" >= DATE '2024-01-31'"#)
        );
    }

    #[test]
    fn datetime_literal_pushes_as_timestamp() {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::DateTime,
            expr: None,
        });
        let p = push_down_selection("{orders.ship_date} < #2024-01-31 08:30:00#", &c);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."ship_date" < TIMESTAMP '2024-01-31 08:30:00'"#)
        );
    }

    #[test]
    fn unparseable_date_literal_is_not_pushed() {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::Date,
            expr: None,
        });
        // A garbage spelling the shared parser rejects → left to the pipeline.
        let p = push_down_selection("{orders.ship_date} >= #not a date#", &c);
        assert_eq!(p.where_sql, None);
        assert!(!p.fully_pushed);
    }

    #[test]
    fn us_numeric_date_literal_pushes_as_date() {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::Date,
            expr: None,
        });
        // US `m/d/yyyy` spelling, accepted by the shared parser → normalized to ISO in the SQL.
        let p = push_down_selection("{orders.ship_date} >= #1/31/2024#", &c);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."ship_date" >= DATE '2024-01-31'"#)
        );
    }

    #[test]
    fn textual_month_date_literal_pushes_as_date() {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::Date,
            expr: None,
        });
        // The textual `Month d, yyyy` form pushes down via the shared parser.
        let p = push_down_selection("{orders.ship_date} >= #January 5, 2024#", &c);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."ship_date" >= DATE '2024-01-05'"#)
        );
    }

    #[test]
    fn am_pm_datetime_literal_pushes_as_timestamp() {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::DateTime,
            expr: None,
        });
        // A `PM` time tail is folded to 24-hour before formatting the SQL literal.
        let p = push_down_selection("{orders.ship_date} < #2024-01-31 8:30:00 PM#", &c);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."ship_date" < TIMESTAMP '2024-01-31 20:30:00'"#)
        );
    }

    #[test]
    fn out_of_range_date_literal_is_not_pushed() {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::Date,
            expr: None,
        });
        // Month 13 parses but is nonsensical → left to the pipeline, never emitted as SQL.
        let p = push_down_selection("{orders.ship_date} >= #2024-13-01#", &c);
        assert_eq!(p.where_sql, None);
        assert!(!p.fully_pushed);
    }

    #[test]
    fn empty_in_list_not_pushed() {
        let p = push_down_selection("{orders.status} in []", &cols());
        assert_eq!(p.where_sql, None);
    }

    // --- parameter binding -----------------------------------------------------------------------

    #[test]
    fn parameter_value_binds_into_where() {
        let params = vec![("Threshold".to_string(), Value::Number(42.0))];
        let p = push_down_selection_with_params("{orders.amount} > {?Threshold}", &cols(), &params);
        assert_eq!(p.where_sql.as_deref(), Some(r#""orders"."amount" > 42"#));
        assert!(p.fully_pushed);
    }

    #[test]
    fn string_parameter_binds_quoted() {
        let params = vec![("Stat".to_string(), Value::Str("o'brien".into()))];
        let p = push_down_selection_with_params("{orders.status} = {?Stat}", &cols(), &params);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."status" = 'o''brien'"#)
        );
    }

    #[test]
    fn date_parameter_binds_as_date_literal() {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::Date,
            expr: None,
        });
        let params = vec![("D".to_string(), Value::Date(Date::new(2024, 3, 5)))];
        let p = push_down_selection_with_params("{orders.ship_date} >= {?D}", &c, &params);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."ship_date" >= DATE '2024-03-05'"#)
        );
    }

    #[test]
    fn time_parameter_binds() {
        // Just exercise value_to_sql for Time (via a param) to confirm the literal shape.
        let params = vec![("T".to_string(), Value::Time(Time::new(0, 0, 0)))];
        let pl = ParamLookup::new(&params, Dialect::Postgres);
        assert_eq!(pl.resolve("T").as_deref(), Some("TIME '00:00:00'"));
    }

    #[test]
    fn datetime_parameter_binds_as_timestamp() {
        // Exercise value_to_sql for DateTime (via a param) — the shared timestamp-literal shape.
        let params = vec![(
            "DT".to_string(),
            Value::DateTime(Date::new(2024, 3, 5), Time::new(8, 30, 0)),
        )];
        let pl = ParamLookup::new(&params, Dialect::Postgres);
        assert_eq!(
            pl.resolve("DT").as_deref(),
            Some("TIMESTAMP '2024-03-05 08:30:00'")
        );
    }

    #[test]
    fn missing_parameter_is_not_pushed() {
        // No bound value → the conjunct can't be translated; the pipeline still filters.
        let p = push_down_selection_with_params("{orders.amount} > {?Unset}", &cols(), &[]);
        assert_eq!(p.where_sql, None);
        assert!(!p.fully_pushed);
    }

    #[test]
    fn null_parameter_is_not_pushed() {
        let params = vec![("N".to_string(), Value::Null)];
        let p = push_down_selection_with_params("{orders.amount} = {?N}", &cols(), &params);
        assert_eq!(p.where_sql, None);
    }

    #[test]
    fn expression_columns_excluded_from_field_lookup() {
        // An expr column named `amount` must not shadow the real `orders.amount` field.
        let mut c = cols();
        c.push(QueryColumn {
            alias: String::new(),
            field: "amount".into(),
            value_type: FieldValueType::String,
            expr: Some("1 + 1".into()),
        });
        let p = push_down_selection("{orders.amount} > 100", &c);
        assert_eq!(p.where_sql.as_deref(), Some(r#""orders"."amount" > 100"#));
    }

    // --- Date/DateTime/Time constructors, multi-value/range IN params, Year() bounds -------------

    fn date_cols() -> Vec<QueryColumn> {
        let mut c = cols();
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "ship_date".into(),
            value_type: FieldValueType::Date,
            expr: None,
        });
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "created_at".into(),
            value_type: FieldValueType::DateTime,
            expr: None,
        });
        c.push(QueryColumn {
            alias: "orders".into(),
            field: "cutoff_time".into(),
            value_type: FieldValueType::Time,
            expr: None,
        });
        c
    }

    #[test]
    fn date_datetime_and_time_constructors_push_down_across_dialects() {
        let c = date_cols();
        // Postgres: Date(), DateSerial() on leap day, DateTime(), Time()
        let pg = push_down_selection(
            "{orders.ship_date} >= Date(2023, 10, 1) and {orders.ship_date} <= DateSerial(2024, 2, 29) and {orders.created_at} < DateTime(2024, 3, 1, 8, 30, 0) and {orders.cutoff_time} = Time(9, 15, 0)",
            &c,
        );
        assert_eq!(
            pg.where_sql.as_deref(),
            Some(
                r#""orders"."ship_date" >= DATE '2023-10-01' AND "orders"."ship_date" <= DATE '2024-02-29' AND "orders"."created_at" < TIMESTAMP '2024-03-01 08:30:00' AND "orders"."cutoff_time" = TIME '09:15:00'"#
            )
        );
        assert!(pg.fully_pushed);

        // SQLite: ISO string literals
        let sq = push_down_selection_for(
            "{orders.ship_date} >= Date(2023, 10, 1) and {orders.created_at} < CDateTime(2024, 1, 1)",
            &c,
            &[],
            Dialect::Sqlite,
        );
        assert_eq!(
            sq.where_sql.as_deref(),
            Some(
                r#""orders"."ship_date" >= '2023-10-01' AND "orders"."created_at" < '2024-01-01 00:00:00'"#
            )
        );
        assert!(sq.fully_pushed);

        // MSSQL: CAST(...) literals + string-arg CDate
        let ms = push_down_selection_for(
            "{orders.ship_date} >= CDate(\"2023-10-01\")",
            &c,
            &[],
            Dialect::MsSql,
        );
        assert_eq!(
            ms.where_sql.as_deref(),
            Some("[orders].[ship_date] >= CAST('2023-10-01' AS date)")
        );
        assert!(ms.fully_pushed);

        // Invalid calendar dates (non-leap Feb 29, Feb 30, non-constant arg) stay local.
        for bad in [
            "{orders.ship_date} >= Date(2023, 2, 29)",
            "{orders.ship_date} >= DateSerial(2023, 2, 30)",
            "{orders.ship_date} >= Date({orders.amount}, 1, 1)",
            "{orders.cutoff_time} = Time(24, 0, 0)",
        ] {
            let p = push_down_selection(bad, &c);
            assert_eq!(p.where_sql, None, "should not push: {bad}");
            assert!(!p.fully_pushed, "should not be fully pushed: {bad}");
        }
    }

    #[test]
    fn in_multi_value_and_range_parameters_push_down() {
        let c = date_cols();
        // Multi-value discrete parameter
        let multi = vec![(
            "Customer".to_string(),
            Value::Array(vec![
                Value::Number(1.0),
                Value::Number(2.0),
                Value::Number(3.0),
            ]),
        )];
        let p = push_down_selection_with_params("{orders.amount} in {?Customer}", &c, &multi);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."amount" IN (1, 2, 3)"#)
        );
        assert!(p.fully_pushed);

        // Closed range parameter
        let closed = vec![(
            "Span".to_string(),
            Value::Range {
                lo: Box::new(Value::Date(Date::new(2023, 1, 1))),
                hi: Box::new(Value::Date(Date::new(2023, 12, 31))),
                lo_incl: true,
                hi_incl: true,
            },
        )];
        let p = push_down_selection_with_params("{orders.ship_date} in {?Span}", &c, &closed);
        assert_eq!(
            p.where_sql.as_deref(),
            Some(r#""orders"."ship_date" BETWEEN DATE '2023-01-01' AND DATE '2023-12-31'"#)
        );
        assert!(p.fully_pushed);

        // Half-open and single-bounded range parameters
        let half = vec![(
            "Half".to_string(),
            Value::Range {
                lo: Box::new(Value::Number(10.0)),
                hi: Box::new(Value::Number(20.0)),
                lo_incl: true,
                hi_incl: false,
            },
        )];
        assert_eq!(
            push_down_selection_with_params("{orders.amount} in {?Half}", &c, &half)
                .where_sql
                .as_deref(),
            Some(r#"("orders"."amount" >= 10 AND "orders"."amount" < 20)"#)
        );
        let lo_only = vec![(
            "Min".to_string(),
            Value::Range {
                lo: Box::new(Value::Number(50.0)),
                hi: Box::new(Value::Null),
                lo_incl: false,
                hi_incl: false,
            },
        )];
        assert_eq!(
            push_down_selection_with_params("{orders.amount} in {?Min}", &c, &lo_only)
                .where_sql
                .as_deref(),
            Some(r#""orders"."amount" > 50"#)
        );

        // Scalar parameter with `in` + empty array left local
        let scalar = vec![("One".to_string(), Value::Number(7.0))];
        assert_eq!(
            push_down_selection_with_params("{orders.amount} in {?One}", &c, &scalar)
                .where_sql
                .as_deref(),
            Some(r#""orders"."amount" = 7"#)
        );
        let empty = vec![("Empty".to_string(), Value::Array(vec![]))];
        assert_eq!(
            push_down_selection_with_params("{orders.amount} in {?Empty}", &c, &empty).where_sql,
            None
        );
    }

    #[test]
    fn year_comparisons_push_sargable_date_bounds() {
        let c = date_cols();
        assert_eq!(
            push_down_selection("Year({orders.ship_date}) >= 2022", &c)
                .where_sql
                .as_deref(),
            Some(r#""orders"."ship_date" >= DATE '2022-01-01'"#)
        );
        assert_eq!(
            push_down_selection("Year({orders.ship_date}) > 2022", &c)
                .where_sql
                .as_deref(),
            Some(r#""orders"."ship_date" >= DATE '2023-01-01'"#)
        );
        assert_eq!(
            push_down_selection("Year({orders.ship_date}) < 2022", &c)
                .where_sql
                .as_deref(),
            Some(r#""orders"."ship_date" < DATE '2022-01-01'"#)
        );
        assert_eq!(
            push_down_selection("Year({orders.ship_date}) <= 2022", &c)
                .where_sql
                .as_deref(),
            Some(r#""orders"."ship_date" < DATE '2023-01-01'"#)
        );
        assert_eq!(
            push_down_selection("Year({orders.ship_date}) = 2022", &c)
                .where_sql
                .as_deref(),
            Some(
                r#"("orders"."ship_date" >= DATE '2022-01-01' AND "orders"."ship_date" < DATE '2023-01-01')"#
            )
        );
        assert_eq!(
            push_down_selection("Year({orders.ship_date}) <> 2022", &c)
                .where_sql
                .as_deref(),
            Some(
                r#"("orders"."ship_date" < DATE '2022-01-01' OR "orders"."ship_date" >= DATE '2023-01-01')"#
            )
        );
        // Reversed operand order
        assert_eq!(
            push_down_selection("2022 <= Year({orders.ship_date})", &c)
                .where_sql
                .as_deref(),
            Some(r#""orders"."ship_date" >= DATE '2022-01-01'"#)
        );
        // DateTime column: TIMESTAMP on Postgres, ISO date string on SQLite
        assert_eq!(
            push_down_selection("Year({orders.created_at}) >= 2022", &c)
                .where_sql
                .as_deref(),
            Some(r#""orders"."created_at" >= TIMESTAMP '2022-01-01 00:00:00'"#)
        );
        assert_eq!(
            push_down_selection_for(
                "Year({orders.created_at}) >= 2022",
                &c,
                &[],
                Dialect::Sqlite,
            )
            .where_sql
            .as_deref(),
            Some(r#""orders"."created_at" >= '2022-01-01'"#)
        );
        // Bound year parameter
        let yr = vec![("Yr".to_string(), Value::Number(2023.0))];
        assert_eq!(
            push_down_selection_with_params("Year({orders.ship_date}) = {?Yr}", &c, &yr)
                .where_sql
                .as_deref(),
            Some(
                r#"("orders"."ship_date" >= DATE '2023-01-01' AND "orders"."ship_date" < DATE '2024-01-01')"#
            )
        );
        // Non-temporal column stays local
        assert_eq!(
            push_down_selection("Year({orders.status}) >= 2022", &c).where_sql,
            None
        );
    }
}
