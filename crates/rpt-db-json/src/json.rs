//! JSON array and multi-table JSON dataset [`RowSource`] adapters.

use std::collections::BTreeMap;
use std::sync::Arc;

use rpt_data::{Column, Row, RowSchema, RowSource, ScopeData};
use rpt_formula::eval::{Date, Time, Value};
use rpt_model::{
    Database, DbFieldDef, FieldValueType, Report, Table, TableJoinKind, TableLink,
    TableLinkOperator,
};
use serde_json::Value as JsonValue;

use crate::SourceError;

/// A parsed multi-table JSON dataset (`{"TableA": [{...}], "TableB": [{...}]}`), or a single
/// top-level JSON array loaded via [`JsonDataSet::parse_any`].
#[derive(Debug, Clone)]
pub struct JsonDataSet {
    tables: BTreeMap<String, JsonRowSource>,
    raw_tables: BTreeMap<String, Vec<BTreeMap<String, JsonValue>>>,
}

impl JsonDataSet {
    /// Parse a JSON object whose top-level keys map to arrays of row objects.
    ///
    /// # Errors
    ///
    /// Returns [`SourceError::Json`] if `json` is invalid JSON or is not a JSON object.
    pub fn parse(json: &str) -> Result<Self, SourceError> {
        let root: JsonValue =
            serde_json::from_str(json).map_err(|e| SourceError::Json(e.to_string()))?;
        let obj = root
            .as_object()
            .ok_or_else(|| SourceError::Json("expected a top-level JSON object".into()))?;

        let mut tables = BTreeMap::new();
        let mut raw_tables = BTreeMap::new();
        for (table_name, val) in obj {
            if let Some(arr) = val.as_array() {
                let raw = parse_flat_rows(arr)?;
                tables.insert(
                    table_name.clone(),
                    JsonRowSource::from_flat_rows(table_name, &raw, &[]),
                );
                raw_tables.insert(table_name.clone(), raw);
            }
        }
        Ok(Self { tables, raw_tables })
    }

    /// Parse either a multi-table JSON object (`{"Orders": [...], ...}`) or a top-level JSON array
    /// of row objects (`[{...}, ...]`, stored under `default_table`).
    ///
    /// # Errors
    ///
    /// Returns [`SourceError::Json`] if `json` is invalid JSON or neither an object nor an array.
    pub fn parse_any(default_table: &str, json: &str) -> Result<Self, SourceError> {
        let root: JsonValue =
            serde_json::from_str(json).map_err(|e| SourceError::Json(e.to_string()))?;
        match root {
            JsonValue::Object(obj) => {
                let mut tables = BTreeMap::new();
                let mut raw_tables = BTreeMap::new();
                for (table_name, val) in &obj {
                    if let Some(arr) = val.as_array() {
                        let raw = parse_flat_rows(arr)?;
                        tables.insert(
                            table_name.clone(),
                            JsonRowSource::from_flat_rows(table_name, &raw, &[]),
                        );
                        raw_tables.insert(table_name.clone(), raw);
                    }
                }
                Ok(Self { tables, raw_tables })
            }
            JsonValue::Array(arr) => {
                let raw = parse_flat_rows(&arr)?;
                let mut tables = BTreeMap::new();
                let mut raw_tables = BTreeMap::new();
                tables.insert(
                    default_table.to_string(),
                    JsonRowSource::from_flat_rows(default_table, &raw, &[]),
                );
                raw_tables.insert(default_table.to_string(), raw);
                Ok(Self { tables, raw_tables })
            }
            _ => Err(SourceError::Json(
                "expected a top-level JSON object or array of row objects".into(),
            )),
        }
    }

    /// Look up a table by name (case-insensitive).
    pub fn table(&self, name: &str) -> Option<&JsonRowSource> {
        self.tables.get(name).or_else(|| {
            self.tables
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        })
    }

    /// Names of all tables present in this dataset.
    pub fn table_names(&self) -> Vec<&str> {
        self.tables.keys().map(String::as_str).collect()
    }

    /// Resolve, schema-coerce, and join tables according to a `QESession`-decoded [`Database`].
    ///
    /// Each table in `db.tables` is matched against the parsed JSON tables (by `table.name`, then
    /// `table.alias`, case-insensitively; when both the report and JSON dataset carry exactly one
    /// table, that single table binds directly under the report table's alias), materialized with
    /// declared [`DbFieldDef`] types, and joined according to `db.links`.
    ///
    /// # Errors
    ///
    /// Returns [`SourceError::EmptyDataSet`] when the JSON dataset has no tables, or
    /// [`SourceError::TableNotFound`] when a table declared in `db.tables` is absent.
    pub fn source_for_database(&self, db: &Database) -> Result<JsonRowSource, SourceError> {
        if db.tables.is_empty() {
            return self
                .tables
                .values()
                .next()
                .cloned()
                .ok_or(SourceError::EmptyDataSet);
        }
        if self.raw_tables.is_empty() {
            return Err(SourceError::EmptyDataSet);
        }

        let single_table_fallback = db.tables.len() == 1 && self.raw_tables.len() == 1;
        let mut remaining: Vec<(String, JsonRowSource)> = Vec::with_capacity(db.tables.len());
        for table in &db.tables {
            let raw_rows = self
                .find_raw_table(table)
                .or_else(|| {
                    single_table_fallback
                        .then(|| self.raw_tables.values().next().map(Vec::as_slice))
                        .flatten()
                })
                .ok_or_else(|| SourceError::TableNotFound(table.name.clone()))?;
            let alias = effective_alias(table);
            let src = JsonRowSource::from_flat_rows(alias, raw_rows, &table.data_fields);
            remaining.push((alias.to_string(), src));
        }

        let (first_alias, mut joined) = remaining.remove(0);
        let mut joined_aliases = vec![first_alias];
        while !remaining.is_empty() {
            let next_plan = find_next_join(&joined_aliases, &remaining, &db.links);
            let (idx, join_kind, predicates) = match next_plan {
                Some(plan) => plan,
                None => (0, TableJoinKind::Inner, Vec::new()),
            };
            let (next_alias, right) = remaining.remove(idx);
            joined = join_sources(&joined, &right, join_kind, &predicates);
            joined_aliases.push(next_alias);
        }
        Ok(joined)
    }

    /// Convenience wrapper around [`Self::source_for_database`] for a decoded [`Report`].
    ///
    /// # Errors
    ///
    /// Propagates any [`SourceError`] from [`Self::source_for_database`].
    pub fn source_for_report(&self, report: &Report) -> Result<JsonRowSource, SourceError> {
        self.source_for_database(&report.database)
    }

    fn find_raw_table(&self, table: &Table) -> Option<&[BTreeMap<String, JsonValue>]> {
        self.lookup_raw_table(&table.name).or_else(|| {
            (!table.alias.is_empty())
                .then(|| self.lookup_raw_table(&table.alias))
                .flatten()
        })
    }

    fn lookup_raw_table(&self, name: &str) -> Option<&[BTreeMap<String, JsonValue>]> {
        if let Some(v) = self.raw_tables.get(name) {
            return Some(v.as_slice());
        }
        self.raw_tables
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_slice())
    }
}

impl ScopeData for JsonDataSet {
    fn rows_for(&self, report: &Report) -> Option<Box<dyn RowSource>> {
        if report.database.tables.is_empty() {
            return None;
        }
        self.source_for_report(report)
            .ok()
            .map(|src| Box::new(src) as Box<dyn RowSource>)
    }
}

/// A single table's materialized rows loaded from JSON, implementing [`RowSource`].
#[derive(Debug, Clone)]
pub struct JsonRowSource {
    columns: Vec<Column>,
    rows: Vec<Row>,
}

impl JsonRowSource {
    /// Parse a JSON array of objects (`[{...}, ...]`) under `table_name`.
    ///
    /// # Errors
    ///
    /// Returns [`SourceError::Json`] if `json` is invalid or not an array of objects.
    pub fn from_json_str(table_name: &str, json: &str) -> Result<Self, SourceError> {
        let root: JsonValue =
            serde_json::from_str(json).map_err(|e| SourceError::Json(e.to_string()))?;
        let arr = root
            .as_array()
            .ok_or_else(|| SourceError::Json("expected a top-level JSON array".into()))?;
        Self::from_json_array(table_name, arr)
    }

    fn from_json_array(table_name: &str, arr: &[JsonValue]) -> Result<Self, SourceError> {
        let flat_rows = parse_flat_rows(arr)?;
        Ok(Self::from_flat_rows(table_name, &flat_rows, &[]))
    }

    fn from_flat_rows(
        table_alias: &str,
        flat_rows: &[BTreeMap<String, JsonValue>],
        declared_fields: &[DbFieldDef],
    ) -> Self {
        let mut col_names: Vec<String> = Vec::new();
        for f in declared_fields {
            if !col_names.iter().any(|c| c.eq_ignore_ascii_case(&f.name)) {
                col_names.push(f.name.clone());
            }
        }
        for flat in flat_rows {
            for k in flat.keys() {
                if !col_names.iter().any(|c| c.eq_ignore_ascii_case(k)) {
                    col_names.push(k.clone());
                }
            }
        }

        let mut columns = Vec::with_capacity(col_names.len());
        for col in &col_names {
            let vtype = declared_fields
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case(col))
                .map(|f| f.value_type)
                .unwrap_or_else(|| infer_json_column_type(flat_rows, col));
            columns.push(Column {
                name: format!("{table_alias}.{col}"),
                value_type: vtype,
            });
        }

        let schema = Arc::new(RowSchema::from_columns(&columns));
        let mut rows = Vec::with_capacity(flat_rows.len());
        for flat in flat_rows {
            let mut vals = Vec::with_capacity(columns.len());
            for (col_name, col_meta) in col_names.iter().zip(&columns) {
                let raw_val = flat.get(col_name).or_else(|| {
                    flat.iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(col_name))
                        .map(|(_, v)| v)
                });
                let val = raw_val.map_or(Value::Null, |v| json_to_value(v, col_meta.value_type));
                vals.push(val);
            }
            rows.push(Row::from_schema(Arc::clone(&schema), vals));
        }

        Self { columns, rows }
    }
}

fn parse_flat_rows(arr: &[JsonValue]) -> Result<Vec<BTreeMap<String, JsonValue>>, SourceError> {
    let mut flat_rows = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item.as_object().ok_or_else(|| {
            SourceError::Json("expected each array element to be an object".into())
        })?;
        let mut flat = BTreeMap::new();
        flatten_object("", obj, &mut flat);
        flat_rows.push(flat);
    }
    Ok(flat_rows)
}

fn effective_alias(table: &Table) -> &str {
    if table.alias.is_empty() {
        &table.name
    } else {
        &table.alias
    }
}

type JoinPredicate = (String, String, TableLinkOperator);

fn find_next_join(
    joined: &[String],
    remaining: &[(String, JsonRowSource)],
    links: &[TableLink],
) -> Option<(usize, TableJoinKind, Vec<JoinPredicate>)> {
    for (idx, (cand_alias, _)) in remaining.iter().enumerate() {
        let mut predicates = Vec::new();
        let mut join_kind = None;
        for link in links {
            let src_joined = joined
                .iter()
                .any(|j| j.eq_ignore_ascii_case(&link.source_table_alias));
            let dst_joined = joined
                .iter()
                .any(|j| j.eq_ignore_ascii_case(&link.target_table_alias));
            if src_joined && link.target_table_alias.eq_ignore_ascii_case(cand_alias) {
                if join_kind.is_none() {
                    join_kind = Some(link.join_kind);
                }
                for (sf, tf) in link.source_fields.iter().zip(&link.target_fields) {
                    predicates.push((
                        format!("{}.{}", link.source_table_alias, sf),
                        format!("{cand_alias}.{tf}"),
                        link.operator,
                    ));
                }
            } else if dst_joined && link.source_table_alias.eq_ignore_ascii_case(cand_alias) {
                if join_kind.is_none() {
                    join_kind = Some(match link.join_kind {
                        TableJoinKind::LeftOuter => TableJoinKind::RightOuter,
                        TableJoinKind::RightOuter => TableJoinKind::LeftOuter,
                        other => other,
                    });
                }
                for (sf, tf) in link.source_fields.iter().zip(&link.target_fields) {
                    predicates.push((
                        format!("{}.{}", link.target_table_alias, tf),
                        format!("{cand_alias}.{sf}"),
                        flip_operator(link.operator),
                    ));
                }
            }
        }
        if !predicates.is_empty() {
            return Some((idx, join_kind.unwrap_or(TableJoinKind::Inner), predicates));
        }
    }
    None
}

fn flip_operator(op: TableLinkOperator) -> TableLinkOperator {
    match op {
        TableLinkOperator::LessThan => TableLinkOperator::GreaterThan,
        TableLinkOperator::LessOrEqual => TableLinkOperator::GreaterOrEqual,
        TableLinkOperator::GreaterThan => TableLinkOperator::LessThan,
        TableLinkOperator::GreaterOrEqual => TableLinkOperator::LessOrEqual,
        other => other,
    }
}

fn join_sources(
    left: &JsonRowSource,
    right: &JsonRowSource,
    kind: TableJoinKind,
    predicates: &[JoinPredicate],
) -> JsonRowSource {
    let mut columns = left.columns.clone();
    columns.extend(right.columns.iter().cloned());

    let mut rows = Vec::new();
    let mut right_matched = vec![false; right.rows.len()];

    for lr in &left.rows {
        let mut matched_any = false;
        for (ri, rr) in right.rows.iter().enumerate() {
            let ok = predicates.iter().all(|(lk, rk, op)| {
                let lv = lr.get(lk).unwrap_or(&Value::Null);
                let rv = rr.get(rk).unwrap_or(&Value::Null);
                eval_join_op(lv, rv, *op)
            });
            if ok {
                matched_any = true;
                right_matched[ri] = true;
                rows.push(merge_rows(lr, &left.columns, Some(rr), &right.columns));
            }
        }
        if !matched_any && matches!(kind, TableJoinKind::LeftOuter | TableJoinKind::FullOuter) {
            rows.push(merge_rows(lr, &left.columns, None, &right.columns));
        }
    }

    if matches!(kind, TableJoinKind::RightOuter | TableJoinKind::FullOuter) {
        for (ri, rr) in right.rows.iter().enumerate() {
            if !right_matched[ri] {
                rows.push(merge_rows_right_only(&left.columns, rr, &right.columns));
            }
        }
    }

    JsonRowSource { columns, rows }
}

fn merge_rows(left: &Row, left_cols: &[Column], right: Option<&Row>, right_cols: &[Column]) -> Row {
    let mut out = Row::default();
    for c in left_cols {
        out.insert(&c.name, left.get(&c.name).cloned().unwrap_or(Value::Null));
    }
    for c in right_cols {
        let val = right
            .and_then(|r| r.get(&c.name))
            .cloned()
            .unwrap_or(Value::Null);
        out.insert(&c.name, val);
    }
    out
}

fn merge_rows_right_only(left_cols: &[Column], right: &Row, right_cols: &[Column]) -> Row {
    let mut out = Row::default();
    for c in left_cols {
        out.insert(&c.name, Value::Null);
    }
    for c in right_cols {
        out.insert(&c.name, right.get(&c.name).cloned().unwrap_or(Value::Null));
    }
    out
}

fn eval_join_op(lv: &Value, rv: &Value, op: TableLinkOperator) -> bool {
    if matches!(lv, Value::Null) || matches!(rv, Value::Null) {
        return false;
    }
    let ord = match (lv, rv) {
        (Value::Number(a) | Value::Currency(a), Value::Number(b) | Value::Currency(b)) => {
            a.partial_cmp(b)
        }
        (Value::Str(a), Value::Str(b)) => Some(a.cmp(b)),
        (Value::Bool(a), Value::Bool(b)) => Some(a.cmp(b)),
        (Value::Date(a), Value::Date(b)) => Some(a.cmp(b)),
        (Value::DateTime(da, ta), Value::DateTime(db, tb)) => Some((da, ta).cmp(&(db, tb))),
        _ => Some(lv.to_string().cmp(&rv.to_string())),
    };
    let Some(ord) = ord else {
        return false;
    };
    match op {
        TableLinkOperator::Equal => ord.is_eq(),
        TableLinkOperator::NotEqual => ord.is_ne(),
        TableLinkOperator::LessThan => ord.is_lt(),
        TableLinkOperator::LessOrEqual => ord.is_le(),
        TableLinkOperator::GreaterThan => ord.is_gt(),
        TableLinkOperator::GreaterOrEqual => ord.is_ge(),
        TableLinkOperator::Other(_) => ord.is_eq(),
    }
}

impl RowSource for JsonRowSource {
    fn columns(&self) -> &[Column] {
        &self.columns
    }

    fn rows(&self) -> Vec<Row> {
        self.rows.clone()
    }
}

fn flatten_object(
    prefix: &str,
    obj: &serde_json::Map<String, JsonValue>,
    out: &mut BTreeMap<String, JsonValue>,
) {
    for (k, v) in obj {
        let key = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}_{k}")
        };
        if let Some(nested) = v.as_object() {
            flatten_object(&key, nested, out);
        } else {
            out.insert(key, v.clone());
        }
    }
}

fn infer_json_column_type(rows: &[BTreeMap<String, JsonValue>], col: &str) -> FieldValueType {
    let non_null: Vec<&JsonValue> = rows
        .iter()
        .filter_map(|r| r.get(col))
        .filter(|v| !v.is_null())
        .collect();
    if non_null.is_empty() {
        return FieldValueType::String;
    }
    if non_null.iter().all(|v| v.is_boolean()) {
        return FieldValueType::Boolean;
    }
    if non_null.iter().all(|v| v.is_number()) {
        return FieldValueType::Number;
    }
    if non_null
        .iter()
        .all(|v| v.as_str().is_some_and(|s| parse_iso_datetime(s).is_some()))
    {
        return FieldValueType::DateTime;
    }
    if non_null
        .iter()
        .all(|v| v.as_str().is_some_and(|s| parse_iso_date(s).is_some()))
    {
        return FieldValueType::Date;
    }
    FieldValueType::String
}

fn json_to_value(v: &JsonValue, ty: FieldValueType) -> Value {
    match v {
        JsonValue::Null => Value::Null,
        JsonValue::Bool(b) => Value::Bool(*b),
        JsonValue::Number(n) => n.as_f64().filter(|x| x.is_finite()).map_or_else(
            || Value::Str(n.to_string()),
            |num| {
                if ty == FieldValueType::Currency {
                    Value::Currency(num)
                } else {
                    Value::Number(num)
                }
            },
        ),
        JsonValue::String(s) => match ty {
            FieldValueType::Date => {
                parse_iso_date(s).map_or_else(|| Value::Str(s.clone()), Value::Date)
            }
            FieldValueType::Time => {
                parse_iso_time(s).map_or_else(|| Value::Str(s.clone()), Value::Time)
            }
            FieldValueType::DateTime => parse_iso_datetime(s)
                .map_or_else(|| Value::Str(s.clone()), |(d, t)| Value::DateTime(d, t)),
            FieldValueType::Boolean => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => Value::Bool(true),
                "false" | "0" => Value::Bool(false),
                _ => Value::Str(s.clone()),
            },
            FieldValueType::Number
            | FieldValueType::Int8s
            | FieldValueType::Int16s
            | FieldValueType::Int32s
            | FieldValueType::Int32u => s
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .map_or_else(|| Value::Str(s.clone()), Value::Number),
            FieldValueType::Currency => s
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .map_or_else(|| Value::Str(s.clone()), Value::Currency),
            _ => Value::Str(s.clone()),
        },
        other => Value::Str(other.to_string()),
    }
}

pub(crate) fn parse_iso_date(s: &str) -> Option<Date> {
    let s = s.trim();
    if s.len() != 10 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i32 = s[0..4].parse().ok()?;
    let m: u8 = s[5..7].parse().ok()?;
    let d: u8 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(Date::new(y, m, d))
}

pub(crate) fn parse_iso_time(s: &str) -> Option<Time> {
    let time_clean = s
        .trim()
        .trim_end_matches('Z')
        .split(['+', '-'])
        .next()
        .unwrap_or(s);
    let mut parts = time_clean.split(':');
    let h: u8 = parts.next()?.parse().ok()?;
    let m: u8 = parts.next()?.parse().ok()?;
    let sec_str = parts.next().unwrap_or("0");
    let sec: u8 = sec_str.split('.').next().unwrap_or("0").parse().ok()?;
    if h >= 24 || m >= 60 || sec >= 60 {
        return None;
    }
    Some(Time::new(h, m, sec))
}

pub(crate) fn parse_iso_datetime(s: &str) -> Option<(Date, Time)> {
    let s = s.trim();
    let (date_part, time_part) = s.split_once('T').or_else(|| s.split_once(' '))?;
    let date = parse_iso_date(date_part)?;
    let time = parse_iso_time(time_part)?;
    Some((date, time))
}
