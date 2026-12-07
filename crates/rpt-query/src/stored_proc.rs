//! Dialect-aware Stored Procedure call SQL generation.
//!
//! Crystal Reports backed by stored procedures (`QE_Table` SP sources) invoke the procedure with
//! bound parameter values rather than `SELECT ... FROM ...`. [`build_stored_proc_call`] emits the
//! appropriate call syntax for each [`Dialect`] with dialect-correct identifier quoting and typed
//! literal formatting.

use rpt_formula::eval::{Date, Time, Value};
use rpt_model::{ConnectionInfoKind, Table};

use crate::{push_down_selection_for, Dialect, QueryColumn, SqlQuery};

/// Whether `table` represents a database stored procedure rather than a plain table/view or raw
/// Crystal SQL Command (`command_text`).
///
/// Crystal marks stored-procedure data sources in `QESession` via:
/// - `ConnectionInfoKind::StoreProcedure`,
/// - `0x0007` bind parameters attached to a table with no `command_text`, or
/// - SQL Server's `;N` procedure version suffix (e.g. `dbo.sp_Sales;1`).
pub fn is_stored_proc_table(table: &Table) -> bool {
    if matches!(&table.command_text, Some(cmd) if !cmd.trim().is_empty()) {
        return false;
    }
    table.connection.kind == ConnectionInfoKind::StoreProcedure
        || !table.parameters.is_empty()
        || table.name.contains(';')
}

/// The clean stored-procedure identifier to invoke: `qualified_name` when present, else `name`,
/// with any SQL Server `;N` version suffix stripped (e.g. `dbo.sp_Sales;1` → `dbo.sp_Sales`).
pub fn stored_proc_name(table: &Table) -> &str {
    let raw = table
        .qualified_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(table.name.as_str());
    raw.split(';').next().unwrap_or(raw).trim()
}

/// Normalize a parameter name for case-insensitive matching against caller-supplied bindings
/// (strips leading Crystal `?` and T-SQL `@` prefixes).
fn norm_param(name: &str) -> String {
    name.trim()
        .trim_start_matches(['?', '@'])
        .to_ascii_lowercase()
}

/// Resolve the stored procedure's bound `(name, Value)` parameter list in declaration order.
fn resolve_proc_params(
    table: &Table,
    fallback_param_names: &[String],
    params: &[(String, Value)],
) -> Vec<(String, Value)> {
    let declared: Vec<&str> = if !table.parameters.is_empty() {
        table.parameters.iter().map(|p| p.name.as_str()).collect()
    } else {
        fallback_param_names.iter().map(String::as_str).collect()
    };
    declared
        .into_iter()
        .map(|name| {
            let want = norm_param(name);
            let value = params
                .iter()
                .find(|(k, _)| norm_param(k) == want)
                .map(|(_, v)| v.clone())
                .unwrap_or(Value::Null);
            (name.to_string(), value)
        })
        .collect()
}

/// Build an executable [`SqlQuery`] for a single stored-procedure table.
///
/// - On [`Dialect::Postgres`] with declared output columns, wraps the set-returning function call
///   as `SELECT <casted cols> FROM "schema"."proc"(args) AS "alias" [WHERE ...]` so `rpt-db-postgres`
///   reads every column with the same text/bytea representation as table queries and supports
///   selection push-down.
/// - On `MsSql` (`EXEC`), `Mysql` (`CALL`), `Odbc` (`{CALL ...}`), `Sqlite`, or when no output
///   columns are declared, emits [`build_stored_proc_call`] directly and leaves any `selection`
///   formula in `not_pushed` for local evaluation over the returned rows.
pub(crate) fn build_stored_proc_query(
    table: &Table,
    fallback_param_names: &[String],
    columns: Vec<QueryColumn>,
    selection: Option<&str>,
    params: &[(String, Value)],
    dialect: Dialect,
) -> SqlQuery {
    let proc_name = stored_proc_name(table);
    let bound = resolve_proc_params(table, fallback_param_names, params);

    if dialect == Dialect::Postgres && !columns.is_empty() {
        let alias = if table.alias.is_empty() {
            proc_name
        } else {
            table.alias.as_str()
        };
        let mut not_pushed = Vec::new();
        let where_sql = selection.and_then(|formula| {
            let pushed = push_down_selection_for(formula, &columns, params, dialect);
            not_pushed = pushed.not_pushed;
            pushed.where_sql
        });
        let select_list: Vec<String> = columns
            .iter()
            .map(|c| match &c.expr {
                Some(e) => format!("CAST(({e}) AS TEXT) AS {}", dialect.quote_ident(&c.field)),
                None if c.value_type.is_binary() => format!(
                    "{}.{}",
                    dialect.quote_ident(&c.alias),
                    dialect.quote_ident(&c.field)
                ),
                None => format!(
                    "CAST({}.{} AS TEXT)",
                    dialect.quote_ident(&c.alias),
                    dialect.quote_ident(&c.field)
                ),
            })
            .collect();
        let args: Vec<String> = bound
            .iter()
            .map(|(_, val)| sql_literal(val, dialect))
            .collect();
        let quoted_proc = quote_qualified(proc_name, dialect);
        let mut sql = format!(
            "SELECT {} FROM {}({}) AS {}",
            select_list.join(", "),
            quoted_proc,
            args.join(", "),
            dialect.quote_ident(alias),
        );
        if let Some(w) = where_sql {
            sql.push_str(" WHERE ");
            sql.push_str(&w);
        }
        return SqlQuery {
            sql,
            columns,
            not_pushed,
        };
    }

    let sql = build_stored_proc_call(proc_name, &bound, dialect);
    let not_pushed = selection
        .filter(|f| !f.trim().is_empty())
        .map(|f| vec![f.to_string()])
        .unwrap_or_default();
    SqlQuery {
        sql,
        columns,
        not_pushed,
    }
}

/// Build a dialect-appropriate stored-procedure invocation statement for `proc_name` with bound
/// `(name, value)` parameters.
///
/// - [`Dialect::Postgres`]: `SELECT * FROM "schema"."proc"(v1, v2)`
/// - [`Dialect::Mysql`]: ``CALL `schema`.`proc`(v1, v2)``
/// - [`Dialect::MsSql`]: `EXEC [schema].[proc] @p1 = v1, @p2 = v2`
/// - [`Dialect::Sqlite`]: `SELECT * FROM "proc"(v1, v2)`
/// - [`Dialect::Odbc`]: `{CALL "schema"."proc"(v1, v2)}`
/// - [`Dialect::Db2`]: `CALL "schema"."proc"(v1, v2)`
pub fn build_stored_proc_call(
    proc_name: &str,
    params: &[(String, Value)],
    dialect: Dialect,
) -> String {
    let quoted_proc = quote_qualified(proc_name, dialect);
    match dialect {
        Dialect::MsSql => {
            if params.is_empty() {
                format!("EXEC {quoted_proc}")
            } else {
                let args: Vec<String> = params
                    .iter()
                    .map(|(name, val)| {
                        let clean = name.trim_start_matches(['?', '@']);
                        format!("@{clean} = {}", sql_literal(val, dialect))
                    })
                    .collect();
                format!("EXEC {quoted_proc} {}", args.join(", "))
            }
        }
        Dialect::Mysql | Dialect::Db2 | Dialect::Oracle => {
            let args: Vec<String> = params
                .iter()
                .map(|(_, val)| sql_literal(val, dialect))
                .collect();
            format!("CALL {quoted_proc}({})", args.join(", "))
        }
        Dialect::Postgres | Dialect::Sqlite => {
            let args: Vec<String> = params
                .iter()
                .map(|(_, val)| sql_literal(val, dialect))
                .collect();
            format!("SELECT * FROM {quoted_proc}({})", args.join(", "))
        }
        Dialect::Odbc => {
            let args: Vec<String> = params
                .iter()
                .map(|(_, val)| sql_literal(val, dialect))
                .collect();
            format!("{{CALL {quoted_proc}({})}}", args.join(", "))
        }
    }
}

fn quote_qualified(name: &str, dialect: Dialect) -> String {
    name.split('.')
        .map(|part| dialect.quote_ident(part.trim()))
        .collect::<Vec<_>>()
        .join(".")
}

fn sql_literal(val: &Value, dialect: Dialect) -> String {
    match val {
        Value::Null => "NULL".to_string(),
        Value::Bool(b) => match dialect {
            Dialect::MsSql | Dialect::Db2 | Dialect::Oracle => {
                if *b { "1" } else { "0" }.to_string()
            }
            Dialect::Postgres | Dialect::Mysql | Dialect::Sqlite | Dialect::Odbc => {
                if *b { "TRUE" } else { "FALSE" }.to_string()
            }
        },
        Value::Number(n) | Value::Currency(n) => {
            if n.is_finite() {
                n.to_string()
            } else {
                "NULL".to_string()
            }
        }
        Value::Str(s) => {
            let escaped = s.replace('\'', "''");
            if matches!(dialect, Dialect::MsSql) && !s.is_ascii() {
                format!("N'{escaped}'")
            } else {
                format!("'{escaped}'")
            }
        }
        Value::Date(d) => format_date(*d, dialect),
        Value::Time(t) => format_time(*t, dialect),
        Value::DateTime(d, t) => format_datetime(*d, *t, dialect),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(|v| sql_literal(v, dialect)).collect();
            format!("({})", inner.join(", "))
        }
        Value::Range { .. } | Value::Bytes(_) => "NULL".to_string(),
    }
}

fn format_date(d: Date, dialect: Dialect) -> String {
    let iso = format!("{:04}-{:02}-{:02}", d.year, d.month, d.day);
    match dialect {
        Dialect::MsSql => format!("CAST('{iso}' AS date)"),
        Dialect::Sqlite => format!("'{iso}'"),
        Dialect::Postgres | Dialect::Mysql | Dialect::Odbc | Dialect::Db2 | Dialect::Oracle => {
            format!("DATE '{iso}'")
        }
    }
}

fn format_time(t: Time, dialect: Dialect) -> String {
    let iso = format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second);
    match dialect {
        Dialect::MsSql => format!("CAST('{iso}' AS time)"),
        Dialect::Sqlite => format!("'{iso}'"),
        Dialect::Oracle => format!("TO_DATE('{iso}', 'HH24:MI:SS')"),
        Dialect::Postgres | Dialect::Mysql | Dialect::Odbc | Dialect::Db2 => {
            format!("TIME '{iso}'")
        }
    }
}

fn format_datetime(d: Date, t: Time, dialect: Dialect) -> String {
    let iso = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        d.year, d.month, d.day, t.hour, t.minute, t.second
    );
    match dialect {
        Dialect::MsSql => format!("CAST('{iso}' AS datetime2)"),
        Dialect::Sqlite => format!("'{iso}'"),
        Dialect::Postgres | Dialect::Mysql | Dialect::Odbc | Dialect::Db2 | Dialect::Oracle => {
            format!("TIMESTAMP '{iso}'")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_dialect_specific_stored_proc_calls() {
        let params = vec![
            ("?Region".to_string(), Value::Str("East".into())),
            ("@Since".to_string(), Value::Date(Date::new(2026, 1, 15))),
            ("Active".to_string(), Value::Bool(true)),
        ];

        assert_eq!(
            build_stored_proc_call("dbo.sp_Sales", &params, Dialect::MsSql),
            "EXEC [dbo].[sp_Sales] @Region = 'East', @Since = CAST('2026-01-15' AS date), @Active = 1"
        );
        assert_eq!(
            build_stored_proc_call("sales.sp_monthly", &params, Dialect::Mysql),
            "CALL `sales`.`sp_monthly`('East', DATE '2026-01-15', TRUE)"
        );
        assert_eq!(
            build_stored_proc_call("public.fn_sales", &params, Dialect::Postgres),
            r#"SELECT * FROM "public"."fn_sales"('East', DATE '2026-01-15', TRUE)"#
        );
        assert_eq!(
            build_stored_proc_call("ERP.SP_SALES", &params, Dialect::Db2),
            r#"CALL "ERP"."SP_SALES"('East', DATE '2026-01-15', 1)"#
        );
        assert_eq!(
            build_stored_proc_call("HR.SP_SALES", &params, Dialect::Oracle),
            r#"CALL "HR"."SP_SALES"('East', DATE '2026-01-15', 1)"#
        );
    }

    #[test]
    fn routes_stored_proc_table_across_dialects_and_report_params() {
        use rpt_model::{
            Area, AreaSectionKind, CommandParameter, ConnectionInfo, ConnectionInfoKind, Database,
            DbFieldDef, FieldDef, FieldKindData, FieldObject, FieldValueType, ParameterField,
            ParameterType, Report, ReportObject, ReportObjectKind, Section, Table,
        };

        let table = Table {
            name: "sp_Sales;1".into(),
            alias: "sp_Sales".into(),
            qualified_name: Some("dbo.sp_Sales;1".into()),
            connection: ConnectionInfo {
                kind: ConnectionInfoKind::StoreProcedure,
                ..Default::default()
            },
            data_fields: vec![
                DbFieldDef {
                    name: "Region".into(),
                    value_type: FieldValueType::String,
                    ..Default::default()
                },
                DbFieldDef {
                    name: "Amount".into(),
                    value_type: FieldValueType::Currency,
                    ..Default::default()
                },
            ],
            parameters: vec![
                CommandParameter {
                    name: "@Region".into(),
                    value_type: FieldValueType::String,
                },
                CommandParameter {
                    name: "@MinAmt".into(),
                    value_type: FieldValueType::Number,
                },
            ],
            ..Default::default()
        };
        assert!(is_stored_proc_table(&table));
        assert_eq!(stored_proc_name(&table), "dbo.sp_Sales");

        let mut report = Report {
            database: Database {
                tables: vec![table],
                links: vec![],
            },
            ..Default::default()
        };
        // Only reference `Amount` in layout so we can verify Postgres prunes while EXEC preserves all.
        report.report_definition.areas.push(Area {
            kind: AreaSectionKind::Detail,
            name: "Details".into(),
            sections: vec![Section {
                kind: AreaSectionKind::Detail,
                name: "DetailSection1".into(),
                objects: vec![ReportObject {
                    name: "Amt".into(),
                    kind: ReportObjectKind::Field(Box::new(FieldObject {
                        data_source: "{sp_Sales.Amount}".into(),
                        ..Default::default()
                    })),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        });

        let bound = vec![("Region".to_string(), Value::Str("West".into()))];

        // 1. MSSQL: EXEC with bound @Region, NULL for unbound @MinAmt, all 2 columns preserved, selection local.
        let mssql = crate::build_query_for_report(
            &report,
            &[],
            Some("{sp_Sales.Amount} > 100"),
            &bound,
            Dialect::MsSql,
        )
        .expect("mssql sp query");
        assert_eq!(
            mssql.sql,
            "EXEC [dbo].[sp_Sales] @Region = 'West', @MinAmt = NULL"
        );
        assert_eq!(mssql.columns.len(), 2);
        assert_eq!(mssql.not_pushed, vec!["{sp_Sales.Amount} > 100"]);

        // 2. Postgres: SRF SELECT with CAST(... AS TEXT), pruned to referenced column, WHERE pushed.
        let pg = crate::build_query_for_report(
            &report,
            &[],
            Some("{sp_Sales.Amount} > 100"),
            &bound,
            Dialect::Postgres,
        )
        .expect("pg sp query");
        assert!(
            pg.sql
                .starts_with(r#"SELECT CAST("sp_Sales"."Amount" AS TEXT) FROM "dbo"."sp_Sales"('West', NULL) AS "sp_Sales" WHERE "#),
            "unexpected pg sql: {}",
            pg.sql
        );
        assert_eq!(pg.columns.len(), 1);
        assert!(pg.not_pushed.is_empty());

        // 3. MySQL & ODBC emit CALL / {CALL}.
        let mysql =
            crate::build_query_for_report(&report, &[], None, &bound, Dialect::Mysql).unwrap();
        assert_eq!(mysql.sql, "CALL `dbo`.`sp_Sales`('West', NULL)");

        let odbc =
            crate::build_query_for_report(&report, &[], None, &bound, Dialect::Odbc).unwrap();
        assert_eq!(odbc.sql, r#"{CALL "dbo"."sp_Sales"('West', NULL)}"#);

        // 4. Fallback to report-level StoreProcedureParameter when `table.parameters` is empty.
        report.database.tables[0].parameters.clear();
        report.data_definition.field_definitions.push(FieldDef {
            name: "@Region".into(),
            kind: FieldKindData::Parameter(Box::new(ParameterField {
                parameter_type: ParameterType::StoreProcedureParameter,
                ..Default::default()
            })),
            ..Default::default()
        });
        let mssql_fallback =
            crate::build_query_for_report(&report, &[], None, &bound, Dialect::MsSql).unwrap();
        assert_eq!(mssql_fallback.sql, "EXEC [dbo].[sp_Sales] @Region = 'West'");
    }
}
