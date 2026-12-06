//! Minimal, zero-unsafe, zero-dependency XSD schema parser for ADO.NET `WriteXmlSchema` & standalone `.xsd` files.

use std::collections::{BTreeMap, HashMap};

use rpt_model::FieldValueType;

use crate::parser::{parse_document, Element};
use crate::source::XmlError;

/// Parsed XSD table and column schema extracted from an embedded `<xs:schema>` or standalone `.xsd`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmlSchema {
    tables: BTreeMap<String, Vec<(String, FieldValueType)>>,
}

impl XmlSchema {
    /// Parse a standalone `.xsd` schema document.
    ///
    /// # Errors
    ///
    /// Returns [`XmlError::Parse`] if the input is malformed XML or does not have a `<schema>` root element.
    pub fn parse(xsd: &str) -> Result<Self, XmlError> {
        let root = parse_document(xsd)?;
        if !root.local_name().eq_ignore_ascii_case("schema") {
            return Err(XmlError::Parse(format!(
                "expected root <schema> element, found <{}>",
                root.name
            )));
        }
        Ok(Self::from_schema_element(&root))
    }

    /// Extract table/column schemas from an `<xs:schema>` element.
    pub(crate) fn from_schema_element(schema_el: &Element) -> Self {
        let mut named_complex: HashMap<String, &Element> = HashMap::new();
        let mut named_simple: HashMap<String, FieldValueType> = HashMap::new();

        for child in &schema_el.children {
            let local = child.local_name();
            if local.eq_ignore_ascii_case("complexType") {
                if let Some(name) = child.attr("name") {
                    named_complex.insert(name.to_ascii_lowercase(), child);
                }
            } else if local.eq_ignore_ascii_case("simpleType") {
                if let Some(name) = child.attr("name") {
                    if let Some(ty) = extract_simple_type(child, &named_simple) {
                        named_simple.insert(name.to_ascii_lowercase(), ty);
                    }
                }
            }
        }

        let mut tables: BTreeMap<String, Vec<(String, FieldValueType)>> = BTreeMap::new();
        for child in &schema_el.children {
            if child.local_name().eq_ignore_ascii_case("element") {
                collect_tables_from_element(child, &named_complex, &named_simple, &mut tables);
            }
        }
        Self { tables }
    }

    /// Merge another [`XmlSchema`] into `self`; tables in `other` override tables in `self` (case-insensitively).
    pub fn merge(&mut self, other: XmlSchema) {
        for (name, cols) in other.tables {
            if let Some(existing_key) = self
                .tables
                .keys()
                .find(|k| k.eq_ignore_ascii_case(&name))
                .cloned()
            {
                self.tables.remove(&existing_key);
            }
            self.tables.insert(name, cols);
        }
    }

    /// Look up declared `(column_name, FieldValueType)` pairs for `table` (case-insensitive).
    pub fn table_columns(&self, table: &str) -> Option<&[(String, FieldValueType)]> {
        self.tables
            .get(table)
            .or_else(|| {
                self.tables
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(table))
                    .map(|(_, v)| v)
            })
            .map(Vec::as_slice)
    }

    /// Names of all tables declared in this schema.
    pub fn table_names(&self) -> Vec<&str> {
        self.tables.keys().map(String::as_str).collect()
    }
}

fn collect_tables_from_element(
    el: &Element,
    named_complex: &HashMap<String, &Element>,
    named_simple: &HashMap<String, FieldValueType>,
    tables: &mut BTreeMap<String, Vec<(String, FieldValueType)>>,
) {
    let Some(name) = el.attr("name").filter(|s| !s.is_empty()) else {
        return;
    };

    let complex = resolve_complex_type(el, named_complex);
    let Some(ct) = complex else {
        return;
    };

    let is_dataset = el
        .attr("IsDataSet")
        .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");

    // ADO.NET DataSet schemas wrap table `<xs:element>`s inside `<xs:element name="NewDataSet"><xs:complexType><xs:choice>...</xs:choice></xs:complexType></xs:element>`.
    if is_dataset || looks_like_dataset_container(ct, named_complex) {
        for container in &ct.children {
            let local = container.local_name();
            if local.eq_ignore_ascii_case("choice")
                || local.eq_ignore_ascii_case("sequence")
                || local.eq_ignore_ascii_case("all")
            {
                for child in &container.children {
                    if child.local_name().eq_ignore_ascii_case("element") {
                        collect_tables_from_element(child, named_complex, named_simple, tables);
                    }
                }
            }
        }
        return;
    }

    let cols = extract_table_columns(ct, named_complex, named_simple);
    if !cols.is_empty() {
        tables.insert(name.to_string(), cols);
    }
}

fn resolve_complex_type<'a>(
    el: &'a Element,
    named_complex: &HashMap<String, &'a Element>,
) -> Option<&'a Element> {
    if let Some(inline) = el
        .children
        .iter()
        .find(|c| c.local_name().eq_ignore_ascii_case("complexType"))
    {
        return Some(inline);
    }
    let type_name = el.attr("type")?;
    let local_type = strip_prefix(type_name).to_ascii_lowercase();
    named_complex.get(&local_type).copied()
}

fn looks_like_dataset_container(ct: &Element, named_complex: &HashMap<String, &Element>) -> bool {
    ct.children.iter().any(|c| {
        c.local_name().eq_ignore_ascii_case("choice")
            && c.children.iter().any(|item| {
                item.local_name().eq_ignore_ascii_case("element")
                    && resolve_complex_type(item, named_complex).is_some()
            })
    })
}

fn extract_table_columns(
    ct: &Element,
    named_complex: &HashMap<String, &Element>,
    named_simple: &HashMap<String, FieldValueType>,
) -> Vec<(String, FieldValueType)> {
    let mut cols = Vec::new();
    collect_columns_from_complex(ct, named_complex, named_simple, &mut cols);
    cols
}

fn collect_columns_from_complex(
    ct: &Element,
    named_complex: &HashMap<String, &Element>,
    named_simple: &HashMap<String, FieldValueType>,
    cols: &mut Vec<(String, FieldValueType)>,
) {
    for child in &ct.children {
        let local = child.local_name();
        if local.eq_ignore_ascii_case("sequence")
            || local.eq_ignore_ascii_case("all")
            || local.eq_ignore_ascii_case("choice")
        {
            for item in &child.children {
                let item_local = item.local_name();
                if item_local.eq_ignore_ascii_case("element") {
                    if let Some(col_name) = item.attr("name").filter(|s| !s.is_empty()) {
                        let ty = extract_column_type(item, named_simple);
                        cols.push((col_name.to_string(), ty));
                    }
                } else if item_local.eq_ignore_ascii_case("sequence")
                    || item_local.eq_ignore_ascii_case("all")
                    || item_local.eq_ignore_ascii_case("choice")
                {
                    collect_columns_from_complex(item, named_complex, named_simple, cols);
                }
            }
        } else if local.eq_ignore_ascii_case("attribute") {
            if let Some(attr_name) = child.attr("name").filter(|s| !s.is_empty()) {
                let ty = extract_column_type(child, named_simple);
                cols.push((attr_name.to_string(), ty));
            }
        } else if local.eq_ignore_ascii_case("complexContent") {
            for ext in &child.children {
                if ext.local_name().eq_ignore_ascii_case("extension") {
                    if let Some(base) = ext.attr("base") {
                        let base_key = strip_prefix(base).to_ascii_lowercase();
                        if let Some(base_ct) = named_complex.get(&base_key) {
                            collect_columns_from_complex(
                                base_ct,
                                named_complex,
                                named_simple,
                                cols,
                            );
                        }
                    }
                    collect_columns_from_complex(ext, named_complex, named_simple, cols);
                }
            }
        }
    }
}

fn extract_column_type(
    el: &Element,
    named_simple: &HashMap<String, FieldValueType>,
) -> FieldValueType {
    if let Some(type_attr) = el.attr("type") {
        return map_xsd_type(type_attr, named_simple);
    }
    if let Some(st) = el
        .children
        .iter()
        .find(|c| c.local_name().eq_ignore_ascii_case("simpleType"))
    {
        if let Some(ty) = extract_simple_type(st, named_simple) {
            return ty;
        }
    }
    FieldValueType::String
}

fn extract_simple_type(
    st: &Element,
    named_simple: &HashMap<String, FieldValueType>,
) -> Option<FieldValueType> {
    let restriction = st
        .children
        .iter()
        .find(|c| c.local_name().eq_ignore_ascii_case("restriction"))?;
    let base = restriction.attr("base")?;
    Some(map_xsd_type(base, named_simple))
}

fn map_xsd_type(raw: &str, named_simple: &HashMap<String, FieldValueType>) -> FieldValueType {
    let local = strip_prefix(raw).to_ascii_lowercase();
    if let Some(&ty) = named_simple.get(&local) {
        return ty;
    }
    match local.as_str() {
        "boolean" => FieldValueType::Boolean,
        "byte" | "signedbyte" => FieldValueType::Int8s,
        "short" => FieldValueType::Int16s,
        "int" | "integer" => FieldValueType::Int32s,
        "unsignedint" | "unsignedshort" | "unsignedbyte" => FieldValueType::Int32u,
        "long" | "unsignedlong" | "float" | "double" | "decimal" => FieldValueType::Number,
        "date" => FieldValueType::Date,
        "time" => FieldValueType::Time,
        "datetime" => FieldValueType::DateTime,
        _ => FieldValueType::String,
    }
}

fn strip_prefix(qname: &str) -> &str {
    qname.rsplit(':').next().unwrap_or(qname)
}
