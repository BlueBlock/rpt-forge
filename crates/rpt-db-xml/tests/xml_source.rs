//! Integration tests for `rpt-db-xml`.

use rpt_data::{build_dataset, RowSource, ScopeData};
use rpt_db_xml::{XmlDataSet, XmlError, XmlRowSource};
use rpt_formula::eval::{Date, Time, Value};
use rpt_model::{
    DataDefinition, Database, DbFieldDef, FieldValueType, Report, Table, TableJoinKind, TableLink,
    TableLinkOperator,
};

const ADONET_DATASET: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<!-- Sample ADO.NET DataSet.WriteXml export -->
<NewDataSet xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <xs:schema id="NewDataSet" xmlns:xs="http://www.w3.org/2001/XMLSchema">
    <xs:element name="Orders"/>
  </xs:schema>
  <Orders>
    <OrderId>101</OrderId>
    <Customer>Acme &amp; Co</Customer>
    <Amount>1250.50</Amount>
    <Paid>true</Paid>
    <OrderDate>2026-12-01</OrderDate>
    <ShippedAt>2026-12-02T14:30:00Z</ShippedAt>
    <Notes><![CDATA[Urgent <priority>]]></Notes>
  </Orders>
  <Orders>
    <OrderId>102</OrderId>
    <Customer>Beta Corp</Customer>
    <Amount>400.00</Amount>
    <Paid>false</Paid>
    <OrderDate>2026-12-03</OrderDate>
    <ShippedAt xsi:nil="true"/>
    <Notes xsi:nil="true"/>
  </Orders>
  <Customers id="1">
    <Name>Acme &amp; Co</Name>
  </Customers>
</NewDataSet>"#;

#[test]
fn parses_adonet_dataset_with_types_nulls_cdata_and_runs_pipeline() {
    let ds = XmlDataSet::parse(ADONET_DATASET).expect("valid dataset");
    assert_eq!(ds.table_names(), vec!["Customers", "Orders"]);

    let orders = ds.table("orders").expect("case-insensitive lookup");
    assert_eq!(orders.columns().len(), 7);
    let col_type = |name: &str| {
        orders
            .columns()
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.value_type)
    };
    assert_eq!(col_type("Orders.OrderId"), Some(FieldValueType::Number));
    assert_eq!(col_type("Orders.Customer"), Some(FieldValueType::String));
    assert_eq!(col_type("Orders.Paid"), Some(FieldValueType::Boolean));
    assert_eq!(col_type("Orders.OrderDate"), Some(FieldValueType::Date));
    assert_eq!(col_type("Orders.ShippedAt"), Some(FieldValueType::DateTime));

    let rows = orders.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].get("Orders.Customer"),
        Some(&Value::Str("Acme & Co".into()))
    );
    assert_eq!(
        rows[0].get("customer"),
        Some(&Value::Str("Acme & Co".into()))
    );
    assert_eq!(rows[0].get("amount"), Some(&Value::Number(1250.5)));
    assert_eq!(rows[0].get("paid"), Some(&Value::Bool(true)));
    assert_eq!(
        rows[0].get("orderdate"),
        Some(&Value::Date(Date::new(2026, 12, 1)))
    );
    assert_eq!(
        rows[0].get("shippedat"),
        Some(&Value::DateTime(
            Date::new(2026, 12, 2),
            Time::new(14, 30, 0),
        ))
    );
    assert_eq!(
        rows[0].get("notes"),
        Some(&Value::Str("Urgent <priority>".into()))
    );
    assert_eq!(rows[1].get("shippedat"), Some(&Value::Null));
    assert_eq!(rows[1].get("notes"), Some(&Value::Null));

    // Feed directly into rpt-data pipeline.
    let dataset = build_dataset(orders, &DataDefinition::default());
    assert_eq!(dataset.iter_detail_rows().len(), 2);

    // Row attributes also become columns.
    let customers = ds.table("Customers").expect("Customers table");
    assert_eq!(customers.rows()[0].get("id"), Some(&Value::Number(1.0)));
}

#[test]
fn from_xml_errors_on_missing_table_or_empty_dataset() {
    let err = XmlRowSource::from_xml(ADONET_DATASET, Some("NoSuchTable")).unwrap_err();
    assert!(matches!(err, XmlError::TableNotFound(_)));

    let err = XmlRowSource::from_xml("<Root></Root>", None).unwrap_err();
    assert!(matches!(err, XmlError::EmptyDataSet));

    let err = XmlRowSource::from_xml("<Root><Unclosed></Root>", None).unwrap_err();
    assert!(matches!(err, XmlError::Parse(_)));
}

#[test]
fn source_for_database_coerces_declared_schema_and_preserves_string_codes() {
    let xml = r#"<NewDataSet>
      <Accounts>
        <ZipCode>00123</ZipCode>
        <Balance>199.95</Balance>
        <CutoffTime>08:45:15</CutoffTime>
        <OpenedOn>2026-01-15</OpenedOn>
        <Active>1</Active>
      </Accounts>
    </NewDataSet>"#;
    let ds = XmlDataSet::parse(xml).expect("valid xml");
    let db = Database {
        tables: vec![Table {
            name: "Accounts".into(),
            alias: "Acct".into(),
            data_fields: vec![
                DbFieldDef {
                    name: "ZipCode".into(),
                    value_type: FieldValueType::String,
                    ..Default::default()
                },
                DbFieldDef {
                    name: "Balance".into(),
                    value_type: FieldValueType::Currency,
                    ..Default::default()
                },
                DbFieldDef {
                    name: "CutoffTime".into(),
                    value_type: FieldValueType::Time,
                    ..Default::default()
                },
                DbFieldDef {
                    name: "OpenedOn".into(),
                    value_type: FieldValueType::Date,
                    ..Default::default()
                },
                DbFieldDef {
                    name: "Active".into(),
                    value_type: FieldValueType::Boolean,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        links: vec![],
    };

    let src = ds.source_for_database(&db).expect("schema resolution");
    let rows = src.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get("Acct.ZipCode"),
        Some(&Value::Str("00123".into()))
    );
    assert_eq!(rows[0].get("Acct.Balance"), Some(&Value::Currency(199.95)));
    assert_eq!(
        rows[0].get("Acct.CutoffTime"),
        Some(&Value::Time(Time::new(8, 45, 15)))
    );
    assert_eq!(
        rows[0].get("Acct.OpenedOn"),
        Some(&Value::Date(Date::new(2026, 1, 15)))
    );
    assert_eq!(rows[0].get("Acct.Active"), Some(&Value::Bool(true)));
}

#[test]
fn source_for_database_inner_left_right_full_outer_joins() {
    let xml = r#"<NewDataSet xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
      <Customers><Id>1</Id><Name>Acme</Name></Customers>
      <Customers><Id>2</Id><Name>Beta</Name></Customers>
      <Customers><Id xsi:nil="true"/><Name>NoIdCust</Name></Customers>
      <Orders><OrderId>10</OrderId><CustId>1</CustId></Orders>
      <Orders><OrderId>11</OrderId><CustId>99</CustId></Orders>
      <Orders><OrderId>12</OrderId><CustId xsi:nil="true"/></Orders>
    </NewDataSet>"#;
    let ds = XmlDataSet::parse(xml).expect("valid xml");

    let mk_db = |join_kind: TableJoinKind| Database {
        tables: vec![
            Table {
                name: "Customers".into(),
                alias: "Customers".into(),
                data_fields: vec![
                    DbFieldDef {
                        name: "Id".into(),
                        value_type: FieldValueType::Number,
                        ..Default::default()
                    },
                    DbFieldDef {
                        name: "Name".into(),
                        value_type: FieldValueType::String,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            Table {
                name: "Orders".into(),
                alias: "Orders".into(),
                data_fields: vec![
                    DbFieldDef {
                        name: "OrderId".into(),
                        value_type: FieldValueType::Number,
                        ..Default::default()
                    },
                    DbFieldDef {
                        name: "CustId".into(),
                        value_type: FieldValueType::Number,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ],
        links: vec![TableLink {
            join_kind,
            operator: TableLinkOperator::Equal,
            source_table_alias: "Customers".into(),
            target_table_alias: "Orders".into(),
            source_fields: vec!["Id".into()],
            target_fields: vec!["CustId".into()],
        }],
    };

    // Null never joins Null, so only Id=1 <-> CustId=1 matches.
    let inner = ds
        .source_for_database(&mk_db(TableJoinKind::Inner))
        .expect("inner join");
    assert_eq!(inner.rows().len(), 1);
    assert_eq!(
        inner.rows()[0].get("Orders.OrderId"),
        Some(&Value::Number(10.0))
    );

    let left = ds
        .source_for_database(&mk_db(TableJoinKind::LeftOuter))
        .expect("left join");
    assert_eq!(left.rows().len(), 3);
    assert_eq!(left.rows()[1].get("Orders.OrderId"), Some(&Value::Null));

    let right = ds
        .source_for_database(&mk_db(TableJoinKind::RightOuter))
        .expect("right join");
    assert_eq!(right.rows().len(), 3);
    assert_eq!(right.rows()[1].get("Customers.Name"), Some(&Value::Null));

    let full = ds
        .source_for_database(&mk_db(TableJoinKind::FullOuter))
        .expect("full join");
    assert_eq!(full.rows().len(), 5);
}

#[test]
fn source_for_database_self_join_with_aliases_and_non_eq_operator() {
    let xml = r#"<NewDataSet>
      <Employees><Id>1</Id><Salary>100</Salary></Employees>
      <Employees><Id>2</Id><Salary>200</Salary></Employees>
    </NewDataSet>"#;
    let ds = XmlDataSet::parse(xml).expect("valid xml");
    let db = Database {
        tables: vec![
            Table {
                name: "Employees".into(),
                alias: "Emp".into(),
                ..Default::default()
            },
            Table {
                name: "Employees".into(),
                alias: "Peer".into(),
                ..Default::default()
            },
        ],
        links: vec![TableLink {
            join_kind: TableJoinKind::Inner,
            operator: TableLinkOperator::LessThan,
            source_table_alias: "Emp".into(),
            target_table_alias: "Peer".into(),
            source_fields: vec!["Salary".into()],
            target_fields: vec!["Salary".into()],
        }],
    };

    let src = ds.source_for_database(&db).expect("self join");
    let rows = src.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("Emp.Id"), Some(&Value::Number(1.0)));
    assert_eq!(rows[0].get("Peer.Id"), Some(&Value::Number(2.0)));
}

#[test]
fn scope_data_resolves_subreport_and_falls_back_when_table_absent() {
    let ds = XmlDataSet::parse(ADONET_DATASET).expect("valid dataset");

    let matching = Report {
        database: Database {
            tables: vec![Table {
                name: "Orders".into(),
                alias: "Orders".into(),
                ..Default::default()
            }],
            links: vec![],
        },
        ..Default::default()
    };
    let sub_src = ds.rows_for(&matching).expect("Orders present in XML");
    assert_eq!(sub_src.rows().len(), 2);

    let missing = Report {
        database: Database {
            tables: vec![Table {
                name: "Invoices".into(),
                alias: "Invoices".into(),
                ..Default::default()
            }],
            links: vec![],
        },
        ..Default::default()
    };
    assert!(ds.rows_for(&missing).is_none());
}

#[test]
fn parses_embedded_adonet_xsd_schema_and_empty_tables() {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<NewDataSet>
  <xs:schema id="NewDataSet" xmlns="" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:msdata="urn:schemas-microsoft-com:xml-msdata">
    <xs:element name="NewDataSet" msdata:IsDataSet="true" msdata:UseCurrentLocale="true">
      <xs:complexType>
        <xs:choice minOccurs="0" maxOccurs="unbounded">
          <xs:element name="Invoices">
            <xs:complexType>
              <xs:sequence>
                <xs:element name="Code" minOccurs="0">
                  <xs:simpleType>
                    <xs:restriction base="xs:string">
                      <xs:maxLength value="16"/>
                    </xs:restriction>
                  </xs:simpleType>
                </xs:element>
                <xs:element name="Qty" type="xs:int" minOccurs="0"/>
                <xs:element name="Total" type="xs:decimal" minOccurs="0"/>
                <xs:element name="IssuedOn" type="xs:date" minOccurs="0"/>
                <xs:element name="IssuedAt" type="xs:time" minOccurs="0"/>
                <xs:element name="Paid" type="xs:boolean" minOccurs="0"/>
              </xs:sequence>
            </xs:complexType>
          </xs:element>
          <xs:element name="EmptyLog">
            <xs:complexType>
              <xs:sequence>
                <xs:element name="EventId" type="xs:int"/>
                <xs:element name="Message" type="xs:string"/>
              </xs:sequence>
            </xs:complexType>
          </xs:element>
        </xs:choice>
      </xs:complexType>
    </xs:element>
  </xs:schema>
  <Invoices>
    <Code>00123</Code>
    <Qty>4</Qty>
    <Total>89.50</Total>
    <IssuedOn>2026-12-05</IssuedOn>
    <IssuedAt>09:15:30</IssuedAt>
    <Paid>true</Paid>
  </Invoices>
</NewDataSet>"#;

    let ds = XmlDataSet::parse(xml).expect("embedded xsd parses");
    assert_eq!(ds.table_names(), vec!["EmptyLog", "Invoices"]);

    let invoices = ds.table("Invoices").expect("Invoices table");
    let rows = invoices.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("Code"), Some(&Value::Str("00123".into())));
    assert_eq!(rows[0].get("Qty"), Some(&Value::Number(4.0)));
    assert_eq!(rows[0].get("Total"), Some(&Value::Number(89.5)));
    assert_eq!(
        rows[0].get("IssuedOn"),
        Some(&Value::Date(Date::new(2026, 12, 5)))
    );
    assert_eq!(
        rows[0].get("IssuedAt"),
        Some(&Value::Time(Time::new(9, 15, 30)))
    );
    assert_eq!(rows[0].get("Paid"), Some(&Value::Bool(true)));

    let empty_log = ds
        .table("EmptyLog")
        .expect("0-row table in XSD still registers");
    assert!(empty_log.rows().is_empty());
    assert_eq!(empty_log.columns().len(), 2);
    assert_eq!(empty_log.columns()[0].value_type, FieldValueType::Int32s);
    assert_eq!(empty_log.columns()[1].value_type, FieldValueType::String);
}

#[test]
fn parse_with_xsd_applies_external_xsd_schema() {
    let xsd = r#"<?xml version="1.0" encoding="utf-8"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Accounts">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="ZipCode" type="xs:string"/>
        <xs:element name="OpenedAt" type="xs:dateTime"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#;
    let xml = r#"<NewDataSet>
  <Accounts>
    <ZipCode>00456</ZipCode>
    <OpenedAt>2026-11-01T12:30:00Z</OpenedAt>
  </Accounts>
</NewDataSet>"#;

    let src = XmlRowSource::from_xml_with_xsd(xml, xsd, Some("Accounts")).expect("external xsd");
    let rows = src.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("ZipCode"), Some(&Value::Str("00456".into())));
    assert_eq!(
        rows[0].get("OpenedAt"),
        Some(&Value::DateTime(
            Date::new(2026, 11, 1),
            Time::new(12, 30, 0),
        ))
    );
}
