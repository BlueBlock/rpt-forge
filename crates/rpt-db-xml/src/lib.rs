//! # XML & ADO.NET DataSet `RowSource` for `rpt-data`
//!
//! Pure-Rust, zero-unsafe, `wasm32-unknown-unknown`-portable [`rpt_data::RowSource`] that parses
//! XML and ADO.NET `DataSet.WriteXml` documents into typed [`rpt_data::Row`]s for the `rpt-data`
//! pipeline.
//!
//! - Handles XML declarations, comments, `<![CDATA[...]]>`, XML entities (`&amp;`, `&lt;`, `&gt;`,
//!   `&quot;`, `&apos;`, `&#N;`, `&#xH;`), `xsi:nil="true"` nulls, and embedded `<xs:schema>` or
//!   external `.xsd` schema definitions (`XmlSchema`).
//! - Supports multi-table ADO.NET DataSets via [`XmlDataSet`] and single-table convenience loading
//!   via [`XmlRowSource::from_xml`] / [`XmlRowSource::from_xml_with_xsd`].
//! - Resolves `QESession`-decoded [`rpt_model::Database`] schemas (table names, aliases, column
//!   types, and `0x000a` joins) via [`XmlDataSet::source_for_database`] and implements
//!   [`rpt_data::ScopeData`] for subreport scopes.
//! - Infers column types (`Boolean`, `Number`, `Date`, `DateTime`, `String`) automatically, or
//!   coerces cells to an explicit XSD / `QESession` schema.

mod parser;
mod source;
mod xsd;

pub use source::{XmlDataSet, XmlError, XmlRowSource};
pub use xsd::XmlSchema;
