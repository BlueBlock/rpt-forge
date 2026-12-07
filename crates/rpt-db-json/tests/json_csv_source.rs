//! Integration tests for `rpt-db-json`.

use rpt_data::{build_dataset, RowSource};
use rpt_db_json::{CsvRowSource, CsvSourceOptions, JsonDataSet, JsonRowSource};
use rpt_formula::eval::{Date, Time, Value};
use rpt_model::{DataDefinition, FieldValueType};

#[test]
fn json_dataset_parses_multitable_types_nested_objects_and_runs_pipeline() {
    let payload = r#"{
        "Orders": [
            {
                "id": 101,
                "amount": 1250.5,
                "paid": true,
                "order_date": "2026-12-01",
                "shipped_at": "2026-12-02T14:30:00Z",
                "customer": { "name": "Acme Corp" }
            },
            {
                "id": 102,
                "amount": 400,
                "paid": false,
                "order_date": "2026-12-03",
                "shipped_at": null,
                "customer": { "name": "Beta LLC" }
            }
        ],
        "Meta": [{ "version": 2 }]
    }"#;

    let ds = JsonDataSet::parse(payload).expect("valid JSON dataset");
    assert_eq!(ds.table_names(), vec!["Meta", "Orders"]);

    let orders = ds.table("orders").expect("case-insensitive lookup");
    let rows = orders.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get("amount"), Some(&Value::Number(1250.5)));
    assert_eq!(rows[0].get("paid"), Some(&Value::Bool(true)));
    assert_eq!(
        rows[0].get("order_date"),
        Some(&Value::Date(Date::new(2026, 12, 1)))
    );
    assert_eq!(
        rows[0].get("shipped_at"),
        Some(&Value::DateTime(
            Date::new(2026, 12, 2),
            Time::new(14, 30, 0)
        ))
    );
    assert_eq!(
        rows[0].get("customer_name"),
        Some(&Value::Str("Acme Corp".into()))
    );
    assert_eq!(rows[1].get("shipped_at"), Some(&Value::Null));

    let dataset = build_dataset(orders, &DataDefinition::default());
    assert_eq!(dataset.iter_detail_rows().len(), 2);
}

#[test]
fn json_row_source_parses_top_level_array() {
    let src = JsonRowSource::from_json_str("Items", r#"[{"sku":"A1","qty":3}]"#).expect("ok");
    assert_eq!(src.columns().len(), 2);
    assert_eq!(
        src.rows()[0].get("Items.sku"),
        Some(&Value::Str("A1".into()))
    );
    assert_eq!(src.rows()[0].get("qty"), Some(&Value::Number(3.0)));
}

#[test]
fn csv_row_source_parses_rfc4180_bom_quotes_nulls_and_types() {
    let csv = "\u{feff}id,customer,amount,active,created\r\n\
               1,\"Acme, \"\"North\"\"\",1250.50,true,2026-12-01\r\n\
               2,Beta,,false,2026-12-02\r\n";
    let src = CsvRowSource::from_csv_str("Orders", csv, &CsvSourceOptions::default()).expect("ok");
    assert_eq!(src.columns()[0].value_type, FieldValueType::Number);
    assert_eq!(src.columns()[1].value_type, FieldValueType::String);
    assert_eq!(src.columns()[2].value_type, FieldValueType::Number);
    assert_eq!(src.columns()[3].value_type, FieldValueType::Boolean);
    assert_eq!(src.columns()[4].value_type, FieldValueType::Date);

    let rows = src.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].get("customer"),
        Some(&Value::Str("Acme, \"North\"".into()))
    );
    assert_eq!(rows[0].get("amount"), Some(&Value::Number(1250.5)));
    assert_eq!(rows[1].get("amount"), Some(&Value::Null));

    let dataset = build_dataset(&src, &DataDefinition::default());
    assert_eq!(dataset.iter_detail_rows().len(), 2);
}

#[test]
fn json_dataset_joins_tables_and_implements_scope_data() {
    use rpt_data::ScopeData;
    use rpt_model::{
        Database, DbFieldDef, Report, Table, TableJoinKind, TableLink, TableLinkOperator,
    };

    let payload = r#"{
        "Orders": [
            { "id": 1, "cust_id": 10, "amount": 250.0 },
            { "id": 2, "cust_id": 99, "amount": 100.0 }
        ],
        "Customers": [
            { "id": 10, "name": "Acme" }
        ]
    }"#;
    let ds = JsonDataSet::parse_any("Orders", payload).expect("ok");

    let db = Database {
        tables: vec![
            Table {
                name: "Orders".into(),
                alias: "o".into(),
                data_fields: vec![
                    DbFieldDef {
                        name: "id".into(),
                        value_type: FieldValueType::Int32s,
                        ..Default::default()
                    },
                    DbFieldDef {
                        name: "cust_id".into(),
                        value_type: FieldValueType::Int32s,
                        ..Default::default()
                    },
                    DbFieldDef {
                        name: "amount".into(),
                        value_type: FieldValueType::Currency,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            Table {
                name: "Customers".into(),
                alias: "c".into(),
                data_fields: vec![
                    DbFieldDef {
                        name: "id".into(),
                        value_type: FieldValueType::Int32s,
                        ..Default::default()
                    },
                    DbFieldDef {
                        name: "name".into(),
                        value_type: FieldValueType::String,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ],
        links: vec![TableLink {
            join_kind: TableJoinKind::LeftOuter,
            operator: TableLinkOperator::Equal,
            source_table_alias: "o".into(),
            target_table_alias: "c".into(),
            source_fields: vec!["cust_id".into()],
            target_fields: vec!["id".into()],
        }],
    };
    let report = Report {
        database: db,
        ..Default::default()
    };

    let joined = ds.source_for_report(&report).expect("join ok");
    let rows = joined.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get("o.amount"), Some(&Value::Currency(250.0)));
    assert_eq!(rows[0].get("c.name"), Some(&Value::Str("Acme".into())));
    assert_eq!(rows[1].get("c.name"), Some(&Value::Null));

    // ScopeData resolves subreports against the same JsonDataSet.
    let sub_rows = ds.rows_for(&report).expect("scope data");
    assert_eq!(sub_rows.rows().len(), 2);

    // Top-level array binds directly under the report's single table alias.
    let arr_ds = JsonDataSet::parse_any("fallback", r#"[{"id": 1, "name": "Solo"}]"#).unwrap();
    let single_report = Report {
        database: Database {
            tables: vec![Table {
                name: "Command".into(),
                alias: "Command".into(),
                data_fields: vec![
                    DbFieldDef {
                        name: "id".into(),
                        value_type: FieldValueType::Int32s,
                        ..Default::default()
                    },
                    DbFieldDef {
                        name: "name".into(),
                        value_type: FieldValueType::String,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            links: vec![],
        },
        ..Default::default()
    };
    let bound = arr_ds
        .source_for_report(&single_report)
        .expect("single-table bind");
    assert_eq!(
        bound.rows()[0].get("Command.name"),
        Some(&Value::Str("Solo".into()))
    );
}
