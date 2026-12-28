//! [`XmlDataSet`] and [`XmlRowSource`] implementing [`rpt_data::RowSource`] and [`rpt_data::ScopeData`].

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use rpt_data::{compare_values, Column, Row, RowSchema, RowSource, ScopeData};
use rpt_formula::eval::{Date, Time, Value};
use rpt_model::{
    Database, DbFieldDef, FieldValueType, Report, Table, TableJoinKind, TableLink,
    TableLinkOperator,
};
use thiserror::Error;

use crate::parser::parse_document;
use crate::xsd::XmlSchema;

type RawRow = BTreeMap<String, Option<String>>;

/// Errors produced when parsing XML or selecting/joining tables from an [`XmlDataSet`].
#[derive(Debug, Error)]
pub enum XmlError {
    /// The input XML was malformed or truncated.
    #[error("XML parse error: {0}")]
    Parse(String),
    /// The requested table name was not found in the XML dataset.
    #[error("table '{0}' not found in XML dataset")]
    TableNotFound(String),
    /// The XML document contained no row elements.
    #[error("XML dataset contains no tables")]
    EmptyDataSet,
}

/// A parsed multi-table XML / ADO.NET DataSet.
#[derive(Debug, Clone)]
pub struct XmlDataSet {
    tables: BTreeMap<String, XmlRowSource>,
    raw_tables: BTreeMap<String, Vec<RawRow>>,
    schema: XmlSchema,
}

impl XmlDataSet {
    /// Parse an XML or ADO.NET `DataSet.WriteXml` string into named [`XmlRowSource`] tables,
    /// applying any embedded `<xs:schema>` column types.
    ///
    /// # Errors
    ///
    /// Returns [`XmlError::Parse`] if the XML is malformed.
    pub fn parse(xml: &str) -> Result<Self, XmlError> {
        Self::parse_internal(xml, None)
    }

    /// Parse an XML / ADO.NET DataSet together with a standalone `.xsd` schema document.
    ///
    /// Table/column types in `xsd` augment and override any embedded `<xs:schema>`.
    ///
    /// # Errors
    ///
    /// Returns [`XmlError::Parse`] if either the XML or XSD document is malformed.
    pub fn parse_with_xsd(xml: &str, xsd: &str) -> Result<Self, XmlError> {
        let schema = XmlSchema::parse(xsd)?;
        Self::parse_internal(xml, Some(&schema))
    }

    /// Parse an XML / ADO.NET DataSet together with a pre-parsed [`XmlSchema`].
    ///
    /// # Errors
    ///
    /// Returns [`XmlError::Parse`] if the XML is malformed.
    pub fn parse_with_schema(xml: &str, schema: &XmlSchema) -> Result<Self, XmlError> {
        Self::parse_internal(xml, Some(schema))
    }

    fn parse_internal(xml: &str, external_xsd: Option<&XmlSchema>) -> Result<Self, XmlError> {
        let root = parse_document(xml)?;
        let mut raw_tables: BTreeMap<String, Vec<RawRow>> = BTreeMap::new();
        let mut schema = XmlSchema::default();

        for child in &root.children {
            let local = child.local_name();
            // Extract embedded ADO.NET XSD schemas (`<xs:schema>` / `<schema>`).
            if local.eq_ignore_ascii_case("schema") {
                schema.merge(XmlSchema::from_schema_element(child));
                continue;
            }
            let mut fields: RawRow = BTreeMap::new();
            // Include non-namespace attributes on the row element as columns.
            for (k, v) in &child.attrs {
                if k == "xmlns"
                    || k.starts_with("xmlns:")
                    || k.starts_with("diffgr:")
                    || k.starts_with("msdata:")
                {
                    continue;
                }
                let col_name = k.rsplit(':').next().unwrap_or(k).to_string();
                fields.insert(col_name, Some(v.clone()));
            }
            for col_el in &child.children {
                let col_name = col_el.local_name().to_string();
                if col_el.is_nil() {
                    fields.insert(col_name, None);
                } else {
                    fields.insert(col_name, Some(col_el.text.clone()));
                }
            }
            raw_tables
                .entry(local.to_string())
                .or_default()
                .push(fields);
        }

        if let Some(ext) = external_xsd {
            schema.merge(ext.clone());
        }

        // Ensure tables declared in XSD with 0 rows still materialize with typed columns.
        for schema_table in schema.table_names() {
            if !raw_tables
                .keys()
                .any(|k| k.eq_ignore_ascii_case(schema_table))
            {
                raw_tables.insert(schema_table.to_string(), Vec::new());
            }
        }

        let mut tables = BTreeMap::new();
        for (table_name, raw_rows) in &raw_tables {
            let xsd_cols = schema.table_columns(table_name).unwrap_or(&[]);
            tables.insert(
                table_name.clone(),
                materialize_table(table_name, raw_rows, &[], xsd_cols),
            );
        }
        Ok(Self {
            tables,
            raw_tables,
            schema,
        })
    }

    /// The merged XSD schema (embedded `<xs:schema>` plus any external XSD) for this dataset.
    pub fn schema(&self) -> &XmlSchema {
        &self.schema
    }

    /// Look up a table by name (case-insensitive).
    pub fn table(&self, name: &str) -> Option<&XmlRowSource> {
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
    /// Each table in `db.tables` is matched against the parsed XML tables (first by `table.name`,
    /// then by `table.alias`, case-insensitively), materialized using its declared
    /// [`DbFieldDef`] types under `table.alias`, and joined according to `db.links`.
    ///
    /// # Errors
    ///
    /// Returns [`XmlError::EmptyDataSet`] when neither `db.tables` nor the XML document has any
    /// tables, or [`XmlError::TableNotFound`] when a table declared in `db.tables` is absent from
    /// the XML dataset.
    pub fn source_for_database(&self, db: &Database) -> Result<XmlRowSource, XmlError> {
        if db.tables.is_empty() {
            return self
                .tables
                .values()
                .next()
                .cloned()
                .ok_or(XmlError::EmptyDataSet);
        }

        let mut remaining: Vec<(String, XmlRowSource)> = Vec::with_capacity(db.tables.len());
        for table in &db.tables {
            let (raw_name, raw_rows) = self
                .find_raw_table(table)
                .ok_or_else(|| XmlError::TableNotFound(table.name.clone()))?;
            let alias = effective_alias(table);
            let xsd_cols = self
                .schema
                .table_columns(raw_name)
                .or_else(|| self.schema.table_columns(&table.name))
                .or_else(|| {
                    (!table.alias.is_empty())
                        .then(|| self.schema.table_columns(&table.alias))
                        .flatten()
                })
                .unwrap_or(&[]);
            let src = materialize_table(alias, raw_rows, &table.data_fields, xsd_cols);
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
    /// Propagates any [`XmlError`] from [`Self::source_for_database`].
    pub fn source_for_report(&self, report: &Report) -> Result<XmlRowSource, XmlError> {
        self.source_for_database(&report.database)
    }

    fn find_raw_table(&self, table: &Table) -> Option<(&str, &[RawRow])> {
        self.lookup_raw_table(&table.name).or_else(|| {
            (!table.alias.is_empty())
                .then(|| self.lookup_raw_table(&table.alias))
                .flatten()
        })
    }

    fn lookup_raw_table(&self, name: &str) -> Option<(&str, &[RawRow])> {
        if let Some((k, v)) = self.raw_tables.get_key_value(name) {
            return Some((k.as_str(), v.as_slice()));
        }
        self.raw_tables
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(k, v)| (k.as_str(), v.as_slice()))
    }
}

impl ScopeData for XmlDataSet {
    fn rows_for(&self, report: &Report) -> Option<Box<dyn RowSource>> {
        if report.database.tables.is_empty() {
            return None;
        }
        self.source_for_report(report)
            .ok()
            .map(|src| Box::new(src) as Box<dyn RowSource>)
    }
}

/// A single table's materialized rows implementing [`RowSource`].
#[derive(Debug, Clone)]
pub struct XmlRowSource {
    columns: Vec<Column>,
    rows: Vec<Row>,
}

impl XmlRowSource {
    /// Parse `xml` and return either the named `table` or the first table in the document.
    ///
    /// # Errors
    ///
    /// Returns [`XmlError::Parse`] on malformed XML, [`XmlError::TableNotFound`] when `table` is
    /// `Some` and missing, or [`XmlError::EmptyDataSet`] when the XML has no row elements.
    pub fn from_xml(xml: &str, table: Option<&str>) -> Result<Self, XmlError> {
        Self::select_from_dataset(XmlDataSet::parse(xml)?, table)
    }

    /// Parse `xml` with a standalone `xsd` schema and return either `table` or the first table.
    ///
    /// # Errors
    ///
    /// Returns [`XmlError::Parse`] on malformed XML/XSD, [`XmlError::TableNotFound`] when `table`
    /// is `Some` and missing, or [`XmlError::EmptyDataSet`] when the XML has no row elements.
    pub fn from_xml_with_xsd(xml: &str, xsd: &str, table: Option<&str>) -> Result<Self, XmlError> {
        Self::select_from_dataset(XmlDataSet::parse_with_xsd(xml, xsd)?, table)
    }

    fn select_from_dataset(ds: XmlDataSet, table: Option<&str>) -> Result<Self, XmlError> {
        if let Some(name) = table {
            ds.table(name)
                .cloned()
                .ok_or_else(|| XmlError::TableNotFound(name.to_string()))
        } else {
            ds.tables.into_values().next().ok_or(XmlError::EmptyDataSet)
        }
    }
}

impl RowSource for XmlRowSource {
    fn columns(&self) -> &[Column] {
        &self.columns
    }

    fn rows(&self) -> Vec<Row> {
        self.rows.clone()
    }
}

fn effective_alias(table: &Table) -> &str {
    if table.alias.is_empty() {
        &table.name
    } else {
        &table.alias
    }
}

fn materialize_table(
    alias: &str,
    raw_rows: &[RawRow],
    declared: &[DbFieldDef],
    xsd_cols: &[(String, FieldValueType)],
) -> XmlRowSource {
    let mut declared_types: HashMap<String, FieldValueType> = HashMap::new();
    let mut xsd_types: HashMap<String, FieldValueType> = HashMap::new();
    let mut col_names: Vec<String> = Vec::new();
    let mut seen_lower: HashSet<String> = HashSet::new();

    for field in declared {
        let lower = field.name.to_ascii_lowercase();
        declared_types.insert(lower.clone(), field.value_type);
        if seen_lower.insert(lower) {
            col_names.push(field.name.clone());
        }
    }

    for (name, ty) in xsd_cols {
        let lower = name.to_ascii_lowercase();
        xsd_types.insert(lower.clone(), *ty);
        if seen_lower.insert(lower) {
            col_names.push(name.clone());
        }
    }

    for r in raw_rows {
        for k in r.keys() {
            let lower = k.to_ascii_lowercase();
            if seen_lower.insert(lower) {
                col_names.push(k.clone());
            }
        }
    }

    let mut columns = Vec::with_capacity(col_names.len());
    for col in &col_names {
        let lower = col.to_ascii_lowercase();
        let vtype = match declared_types.get(&lower).copied() {
            Some(ty) if ty != FieldValueType::Unknown => ty,
            _ => match xsd_types.get(&lower).copied() {
                Some(ty) if ty != FieldValueType::Unknown => ty,
                _ => infer_column_type(raw_rows, col),
            },
        };
        columns.push(Column {
            name: format!("{alias}.{col}"),
            value_type: vtype,
        });
    }

    let schema = Arc::new(RowSchema::from_columns(&columns));
    let mut rows = Vec::with_capacity(raw_rows.len());
    for raw in raw_rows {
        let mut vals = Vec::with_capacity(columns.len());
        for (col_name, col_meta) in col_names.iter().zip(&columns) {
            let raw_val = lookup_raw_cell(raw, col_name);
            let val = match raw_val {
                None => Value::Null,
                Some(s) => coerce_value(s, col_meta.value_type),
            };
            vals.push(val);
        }
        rows.push(Row::from_schema(Arc::clone(&schema), vals));
    }

    XmlRowSource { columns, rows }
}

fn lookup_raw_cell<'a>(raw: &'a RawRow, col: &str) -> Option<&'a str> {
    if let Some(v) = raw.get(col) {
        return v.as_deref();
    }
    raw.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(col))
        .and_then(|(_, v)| v.as_deref())
}

type JoinPlan = (
    usize,
    TableJoinKind,
    Vec<(String, String, TableLinkOperator)>,
);

fn find_next_join(
    joined_aliases: &[String],
    remaining: &[(String, XmlRowSource)],
    links: &[TableLink],
) -> Option<JoinPlan> {
    for (idx, (next_alias, _)) in remaining.iter().enumerate() {
        let mut join_kind: Option<TableJoinKind> = None;
        let mut predicates = Vec::new();

        for link in links {
            for j_alias in joined_aliases {
                if link.source_table_alias.eq_ignore_ascii_case(j_alias)
                    && link.target_table_alias.eq_ignore_ascii_case(next_alias)
                {
                    join_kind.get_or_insert(link.join_kind);
                    for (sf, tf) in link.source_fields.iter().zip(&link.target_fields) {
                        predicates.push((
                            format!("{j_alias}.{sf}"),
                            format!("{next_alias}.{tf}"),
                            link.operator,
                        ));
                    }
                } else if link.target_table_alias.eq_ignore_ascii_case(j_alias)
                    && link.source_table_alias.eq_ignore_ascii_case(next_alias)
                {
                    join_kind.get_or_insert(flip_join_kind(link.join_kind));
                    for (sf, tf) in link.source_fields.iter().zip(&link.target_fields) {
                        predicates.push((
                            format!("{j_alias}.{tf}"),
                            format!("{next_alias}.{sf}"),
                            flip_operator(link.operator),
                        ));
                    }
                }
            }
        }

        if let Some(kind) = join_kind {
            return Some((idx, kind, predicates));
        }
    }
    None
}

fn flip_join_kind(kind: TableJoinKind) -> TableJoinKind {
    match kind {
        TableJoinKind::LeftOuter => TableJoinKind::RightOuter,
        TableJoinKind::RightOuter => TableJoinKind::LeftOuter,
        other => other,
    }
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
    left: &XmlRowSource,
    right: &XmlRowSource,
    kind: TableJoinKind,
    predicates: &[(String, String, TableLinkOperator)],
) -> XmlRowSource {
    let columns: Vec<Column> = left.columns.iter().chain(&right.columns).cloned().collect();
    let left_rows = &left.rows;
    let right_rows = &right.rows;

    let mut out_rows = Vec::new();
    let mut right_matched = vec![false; right_rows.len()];

    for l in left_rows {
        let mut l_matched = false;
        for (r_idx, r) in right_rows.iter().enumerate() {
            let matched = predicates.iter().all(|(lk, rk, op)| {
                let lhs = l.get(lk).unwrap_or(&Value::Null);
                let rhs = r.get(rk).unwrap_or(&Value::Null);
                eval_link_predicate(lhs, rhs, *op)
            });
            if matched {
                l_matched = true;
                right_matched[r_idx] = true;
                out_rows.push(merge_rows(&left.columns, Some(l), &right.columns, Some(r)));
            }
        }
        if !l_matched && matches!(kind, TableJoinKind::LeftOuter | TableJoinKind::FullOuter) {
            out_rows.push(merge_rows(&left.columns, Some(l), &right.columns, None));
        }
    }

    if matches!(kind, TableJoinKind::RightOuter | TableJoinKind::FullOuter) {
        for (r_idx, r) in right_rows.iter().enumerate() {
            if !right_matched[r_idx] {
                out_rows.push(merge_rows(&left.columns, None, &right.columns, Some(r)));
            }
        }
    }

    XmlRowSource {
        columns,
        rows: out_rows,
    }
}

fn eval_link_predicate(lhs: &Value, rhs: &Value, op: TableLinkOperator) -> bool {
    if matches!(lhs, Value::Null) || matches!(rhs, Value::Null) {
        return false;
    }
    let ord = compare_values(lhs, rhs);
    match op {
        TableLinkOperator::Equal | TableLinkOperator::Other(_) => ord == Ordering::Equal,
        TableLinkOperator::NotEqual => ord != Ordering::Equal,
        TableLinkOperator::LessThan => ord == Ordering::Less,
        TableLinkOperator::LessOrEqual => ord != Ordering::Greater,
        TableLinkOperator::GreaterThan => ord == Ordering::Greater,
        TableLinkOperator::GreaterOrEqual => ord != Ordering::Less,
    }
}

fn merge_rows(
    left_cols: &[Column],
    left: Option<&Row>,
    right_cols: &[Column],
    right: Option<&Row>,
) -> Row {
    let mut out = Row::default();
    for col in left_cols {
        let val = left
            .and_then(|r| r.get(&col.name))
            .cloned()
            .unwrap_or(Value::Null);
        out.insert(&col.name, val);
    }
    for col in right_cols {
        let val = right
            .and_then(|r| r.get(&col.name))
            .cloned()
            .unwrap_or(Value::Null);
        out.insert(&col.name, val);
    }
    out
}

fn infer_column_type(raw_rows: &[RawRow], col: &str) -> FieldValueType {
    let values: Vec<&str> = raw_rows
        .iter()
        .filter_map(|r| lookup_raw_cell(r, col))
        .filter(|s| !s.trim().is_empty())
        .collect();
    if values.is_empty() {
        return FieldValueType::String;
    }
    if values
        .iter()
        .all(|s| s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false"))
    {
        return FieldValueType::Boolean;
    }
    if values.iter().all(|s| parse_iso_datetime(s).is_some()) {
        return FieldValueType::DateTime;
    }
    if values.iter().all(|s| parse_iso_date(s).is_some()) {
        return FieldValueType::Date;
    }
    if values
        .iter()
        .all(|s| s.trim().parse::<f64>().is_ok_and(f64::is_finite))
    {
        return FieldValueType::Number;
    }
    FieldValueType::String
}

fn coerce_value(s: &str, ty: FieldValueType) -> Value {
    let trimmed = s.trim();
    if trimmed.is_empty() && !matches!(ty, FieldValueType::String | FieldValueType::Unknown) {
        return Value::Null;
    }
    match ty {
        FieldValueType::Boolean => {
            Value::Bool(trimmed.eq_ignore_ascii_case("true") || trimmed == "1")
        }
        FieldValueType::Currency => trimmed
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map_or_else(|| Value::Str(s.to_string()), Value::Currency),
        FieldValueType::Int8s
        | FieldValueType::Int16s
        | FieldValueType::Int32s
        | FieldValueType::Int32u
        | FieldValueType::Number => trimmed
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map_or_else(|| Value::Str(s.to_string()), Value::Number),
        FieldValueType::Date => {
            parse_iso_date(trimmed).map_or_else(|| Value::Str(s.to_string()), Value::Date)
        }
        FieldValueType::Time => {
            parse_iso_time(trimmed).map_or_else(|| Value::Str(s.to_string()), Value::Time)
        }
        FieldValueType::DateTime => parse_iso_datetime(trimmed)
            .map_or_else(|| Value::Str(s.to_string()), |(d, t)| Value::DateTime(d, t)),
        _ => Value::Str(s.to_string()),
    }
}

fn parse_iso_date(s: &str) -> Option<Date> {
    let s = s.trim();
    if s.len() != 10 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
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

fn parse_iso_time(s: &str) -> Option<Time> {
    let s = s.trim();
    let time_clean = s
        .trim_end_matches('Z')
        .split(['+', '-'])
        .next()
        .unwrap_or(s);
    let mut parts = time_clean.split(':');
    let h: u8 = parts.next()?.parse().ok()?;
    let m: u8 = parts.next()?.parse().ok()?;
    let sec_str = parts.next().unwrap_or("0");
    if parts.next().is_some() {
        return None;
    }
    let sec_whole = sec_str.split('.').next().unwrap_or("0");
    let sec: u8 = sec_whole.parse().ok()?;
    if h >= 24 || m >= 60 || sec >= 60 {
        return None;
    }
    Some(Time::new(h, m, sec))
}

fn parse_iso_datetime(s: &str) -> Option<(Date, Time)> {
    let s = s.trim();
    let (date_part, time_part) = s.split_once('T').or_else(|| s.split_once(' '))?;
    let date = parse_iso_date(date_part)?;
    let time = parse_iso_time(time_part)?;
    Some((date, time))
}
