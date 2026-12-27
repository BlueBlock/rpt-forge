//! # `rpt-wasm` — WebAssembly / JavaScript Bindings for `rpt-forge`
//!
//! Provides offline, pure-Rust Crystal Reports (`.rpt` and `.rpt.kdl`) inspection, conversion,
//! and multi-format rendering (`pdf`, `svg`, `html`, `csv`, `tsv`, `json-rows`, `xlsx`) for
//! Node.js, Bun, Deno, Cloudflare Workers, and browsers with zero native dependencies and zero
//! server uploads.
//!
//! All core logic lives in [`api`] (100% safe Rust); this module exposes only the thin
//! `#[wasm_bindgen]` JavaScript boundary.

pub mod api;

use wasm_bindgen::prelude::*;

/// Rendered document output returned to JavaScript callers from [`render_rpt`] / [`render_kdl`].
#[wasm_bindgen]
#[derive(Debug, Clone)]
pub struct WasmRenderOutput {
    inner: api::WasmRenderResult,
}

#[wasm_bindgen]
impl WasmRenderOutput {
    /// Raw rendered bytes (`Uint8Array` in JavaScript).
    #[wasm_bindgen(getter)]
    pub fn bytes(&self) -> Vec<u8> {
        self.inner.bytes.clone()
    }

    /// Rendered output decoded as UTF-8 text (useful for `svg`, `html`, `csv`, `tsv`, `json-rows`).
    ///
    /// # Errors
    ///
    /// Returns a JavaScript error string if the output is binary (such as `pdf` or `xlsx`) and
    /// not valid UTF-8.
    pub fn text(&self) -> Result<String, JsValue> {
        String::from_utf8(self.inner.bytes.clone())
            .map_err(|e| JsValue::from_str(&format!("output is binary, not UTF-8 text: {e}")))
    }

    /// Canonical format name (`"pdf"`, `"svg"`, `"html"`, `"csv"`, `"tsv"`, `"json-rows"`, `"xlsx"`).
    #[wasm_bindgen(getter)]
    pub fn format(&self) -> String {
        self.inner.format.clone()
    }

    /// Number of rendered pages (after any `pages` range slice).
    #[wasm_bindgen(getter, js_name = pageCount)]
    pub fn page_count(&self) -> usize {
        self.inner.page_count
    }

    /// Number of selected data rows fed into layout.
    #[wasm_bindgen(getter, js_name = rowCount)]
    pub fn row_count(&self) -> usize {
        self.inner.row_count
    }

    /// JSON metadata string containing `format`, `pageCount`, `rowCount`, `diagnostics`, and
    /// `alerts`.
    ///
    /// # Errors
    ///
    /// Returns a JavaScript error string if JSON serialization fails.
    #[wasm_bindgen(js_name = metadataJson)]
    pub fn metadata_json(&self) -> Result<String, JsValue> {
        self.inner
            .metadata_json()
            .map_err(|e| JsValue::from_str(&e))
    }
}

/// Return the `rpt-forge` workspace version compiled into this WASM bundle.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Decode a binary `.rpt` buffer and return a JSON overview (version, summary info, geometry,
/// tables, extracted SQL, parameters, formulas, alerts, subreports, and decode coverage).
///
/// # Errors
///
/// Returns a JavaScript error string if `bytes` is not a valid `.rpt` file.
#[wasm_bindgen(js_name = inspectRpt)]
pub fn inspect_rpt(bytes: &[u8]) -> Result<String, JsValue> {
    api::inspect_rpt(bytes).map_err(|e| JsValue::from_str(&e))
}

/// Parse a `.rpt.kdl` document string and return the same JSON overview as [`inspect_rpt`].
///
/// # Errors
///
/// Returns a JavaScript error string if `kdl` fails to parse.
#[wasm_bindgen(js_name = inspectKdl)]
pub fn inspect_kdl(kdl: &str) -> Result<String, JsValue> {
    api::inspect_kdl(kdl).map_err(|e| JsValue::from_str(&e))
}

/// Convert a binary `.rpt` buffer to canonical `.rpt.kdl` source text.
///
/// # Errors
///
/// Returns a JavaScript error string if `bytes` cannot be decoded.
#[wasm_bindgen(js_name = rptToKdl)]
pub fn rpt_to_kdl(bytes: &[u8]) -> Result<String, JsValue> {
    api::rpt_to_kdl(bytes).map_err(|e| JsValue::from_str(&e))
}

/// Decode a binary `.rpt` buffer and return the full decoded `Report` model as JSON.
///
/// # Errors
///
/// Returns a JavaScript error string if `bytes` cannot be decoded or serialized.
#[wasm_bindgen(js_name = rptToJson)]
pub fn rpt_to_json(bytes: &[u8]) -> Result<String, JsValue> {
    api::rpt_to_json(bytes).map_err(|e| JsValue::from_str(&e))
}

/// Parse a `.rpt.kdl` string and return the decoded `Report` model as JSON.
///
/// # Errors
///
/// Returns a JavaScript error string if `kdl` fails to parse or serialize.
#[wasm_bindgen(js_name = kdlToJson)]
pub fn kdl_to_json(kdl: &str) -> Result<String, JsValue> {
    api::kdl_to_json(kdl).map_err(|e| JsValue::from_str(&e))
}

/// Decode and render a binary `.rpt` buffer into PDF, SVG, HTML, CSV, TSV, JSON rows, or XLSX.
///
/// Pass an optional camelCase JSON options string (see [`api::WasmRenderOptions`]):
/// `format`, `jsonData`, `jsonTable`, `csvData`, `csvDelimiter`, `xmlData`, `xsdData`, `xmlTable`,
/// `params`, `selection`, `locale`, `pages`, `page`, `fontMap`, `uflPack`, `dataOnly`, `asOfUnix`.
///
/// # Errors
///
/// Returns a JavaScript error string if decoding, option parsing, dataset parsing, or rendering
/// fails.
#[wasm_bindgen(js_name = renderRpt)]
pub fn render_rpt(bytes: &[u8], options_json: Option<String>) -> Result<WasmRenderOutput, JsValue> {
    let inner =
        api::render_rpt(bytes, options_json.as_deref()).map_err(|e| JsValue::from_str(&e))?;
    Ok(WasmRenderOutput { inner })
}

/// Parse and render a `.rpt.kdl` string into PDF, SVG, HTML, CSV, TSV, JSON rows, or XLSX.
///
/// # Errors
///
/// Returns a JavaScript error string if KDL parsing, option parsing, dataset parsing, or rendering
/// fails.
#[wasm_bindgen(js_name = renderKdl)]
pub fn render_kdl(kdl: &str, options_json: Option<String>) -> Result<WasmRenderOutput, JsValue> {
    let inner = api::render_kdl(kdl, options_json.as_deref()).map_err(|e| JsValue::from_str(&e))?;
    Ok(WasmRenderOutput { inner })
}
