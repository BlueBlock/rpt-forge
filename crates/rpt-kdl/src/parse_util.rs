//! Typed KDL node extraction helpers — the parsing counterpart to [`crate::build`].

use kdl::{KdlNode, KdlValue};
use rpt_model::{AuthoringVersion, Color, Twips};

use crate::error::Error;

/// Collect the positional (unnamed) entry values of `node` in order.
pub(crate) fn positional_args(node: &KdlNode) -> Vec<&KdlValue> {
    node.entries()
        .iter()
        .filter(|e| e.name().is_none())
        .map(|e| e.value())
        .collect()
}

/// Read an optional positional string argument at `index`.
pub(crate) fn opt_str_arg(node: &KdlNode, index: usize) -> Result<Option<&str>, Error> {
    let args = positional_args(node);
    let Some(val) = args.get(index) else {
        return Ok(None);
    };
    match val {
        KdlValue::String(s) => Ok(Some(s.as_str())),
        other => Err(Error::InvalidValue {
            node: node.name().value().to_string(),
            key: format!("arg #{index}"),
            expected: "string",
            found: other.to_string(),
        }),
    }
}

/// Read a required positional string argument at `index`.
pub(crate) fn req_str_arg<'a>(
    node: &'a KdlNode,
    index: usize,
    expected: &'static str,
) -> Result<&'a str, Error> {
    opt_str_arg(node, index)?.ok_or_else(|| Error::MissingArg {
        node: node.name().value().to_string(),
        index,
        expected,
    })
}

/// Read a raw positional [`KdlValue`] at `index`.
pub(crate) fn req_val_arg<'a>(
    node: &'a KdlNode,
    index: usize,
    expected: &'static str,
) -> Result<&'a KdlValue, Error> {
    let args = positional_args(node);
    args.get(index).copied().ok_or_else(|| Error::MissingArg {
        node: node.name().value().to_string(),
        index,
        expected,
    })
}

/// Look up a property value by `key` (returns the last matching entry if repeated, matching KDL semantics).
pub(crate) fn prop<'a>(node: &'a KdlNode, key: &str) -> Option<&'a KdlValue> {
    node.get(key)
}

/// Read an optional string property.
pub(crate) fn opt_str_prop<'a>(node: &'a KdlNode, key: &str) -> Result<Option<&'a str>, Error> {
    let Some(val) = prop(node, key) else {
        return Ok(None);
    };
    match val {
        KdlValue::String(s) => Ok(Some(s.as_str())),
        other => Err(Error::InvalidValue {
            node: node.name().value().to_string(),
            key: key.to_string(),
            expected: "string",
            found: other.to_string(),
        }),
    }
}

/// Read an optional string property, defaulting to an empty `String`.
pub(crate) fn str_prop_or_empty(node: &KdlNode, key: &str) -> Result<String, Error> {
    Ok(opt_str_prop(node, key)?.unwrap_or("").to_string())
}

/// Read a required string property.
pub(crate) fn req_str_prop<'a>(node: &'a KdlNode, key: &'static str) -> Result<&'a str, Error> {
    opt_str_prop(node, key)?.ok_or_else(|| Error::MissingProp {
        node: node.name().value().to_string(),
        prop: key,
    })
}

/// Read a boolean flag property, defaulting to `false` when omitted.
pub(crate) fn flag(node: &KdlNode, key: &str) -> Result<bool, Error> {
    let Some(val) = prop(node, key) else {
        return Ok(false);
    };
    match val {
        KdlValue::Bool(b) => Ok(*b),
        other => Err(Error::InvalidValue {
            node: node.name().value().to_string(),
            key: key.to_string(),
            expected: "boolean",
            found: other.to_string(),
        }),
    }
}

/// Convert a [`KdlValue`] integer into `T` with checked range conversion.
pub(crate) fn val_to_int<T>(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
    target: &'static str,
) -> Result<T, Error>
where
    T: TryFrom<i128>,
{
    let n = match val {
        KdlValue::Integer(n) => *n,
        other => {
            return Err(Error::InvalidValue {
                node: node.name().value().to_string(),
                key: key.to_string(),
                expected: "integer",
                found: other.to_string(),
            });
        }
    };
    T::try_from(n).map_err(|_| Error::IntegerOverflow {
        node: node.name().value().to_string(),
        key: key.to_string(),
        value: n,
        target,
    })
}

/// Read an optional integer property into `T`.
pub(crate) fn opt_int_prop<T>(
    node: &KdlNode,
    key: &str,
    target: &'static str,
) -> Result<Option<T>, Error>
where
    T: TryFrom<i128>,
{
    let Some(val) = prop(node, key) else {
        return Ok(None);
    };
    val_to_int(node, key, val, target).map(Some)
}

/// Read an optional `f32` property (accepting both KDL floats and integers).
pub(crate) fn opt_f32_prop(node: &KdlNode, key: &str) -> Result<Option<f32>, Error> {
    let Some(val) = prop(node, key) else {
        return Ok(None);
    };
    match val {
        KdlValue::Float(f) => Ok(Some(*f as f32)),
        KdlValue::Integer(i) => Ok(Some(*i as f32)),
        other => Err(Error::InvalidValue {
            node: node.name().value().to_string(),
            key: key.to_string(),
            expected: "number",
            found: other.to_string(),
        }),
    }
}

/// Read an optional `f64` property (accepting both KDL floats and integers).
pub(crate) fn opt_f64_prop(node: &KdlNode, key: &str) -> Result<Option<f64>, Error> {
    let Some(val) = prop(node, key) else {
        return Ok(None);
    };
    match val {
        KdlValue::Float(f) => Ok(Some(*f)),
        KdlValue::Integer(i) => Ok(Some(*i as f64)),
        other => Err(Error::InvalidValue {
            node: node.name().value().to_string(),
            key: key.to_string(),
            expected: "number",
            found: other.to_string(),
        }),
    }
}

/// Read an optional [`Twips`] property.
pub(crate) fn opt_twips_prop(node: &KdlNode, key: &str) -> Result<Option<Twips>, Error> {
    Ok(opt_int_prop::<i32>(node, key, "i32")?.map(Twips))
}

/// Read a [`Twips`] property, defaulting to `Twips(0)`.
pub(crate) fn twips_prop_or_zero(node: &KdlNode, key: &str) -> Result<Twips, Error> {
    Ok(opt_twips_prop(node, key)?.unwrap_or(Twips(0)))
}

/// Parse a [`Color`] from a KDL value (`#rrggbb` hex string or packed `0xAARRGGBB` integer).
pub(crate) fn parse_color_value(node: &KdlNode, key: &str, val: &KdlValue) -> Result<Color, Error> {
    match val {
        KdlValue::String(s) => {
            let hex = s.strip_prefix('#').unwrap_or(s.as_str());
            if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(Error::InvalidColor {
                    node: node.name().value().to_string(),
                    key: key.to_string(),
                    value: s.clone(),
                });
            }
            let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| Error::InvalidColor {
                node: node.name().value().to_string(),
                key: key.to_string(),
                value: s.clone(),
            })?;
            let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| Error::InvalidColor {
                node: node.name().value().to_string(),
                key: key.to_string(),
                value: s.clone(),
            })?;
            let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| Error::InvalidColor {
                node: node.name().value().to_string(),
                key: key.to_string(),
                value: s.clone(),
            })?;
            Ok(Color { r, g, b, a: 255 })
        }
        KdlValue::Integer(n) => {
            let argb = u32::try_from(*n).map_err(|_| Error::InvalidColor {
                node: node.name().value().to_string(),
                key: key.to_string(),
                value: n.to_string(),
            })?;
            Ok(Color {
                a: ((argb >> 24) & 0xff) as u8,
                r: ((argb >> 16) & 0xff) as u8,
                g: ((argb >> 8) & 0xff) as u8,
                b: (argb & 0xff) as u8,
            })
        }
        other => Err(Error::InvalidColor {
            node: node.name().value().to_string(),
            key: key.to_string(),
            value: other.to_string(),
        }),
    }
}

/// Read an optional [`Color`] property.
pub(crate) fn opt_color_prop(node: &KdlNode, key: &str) -> Result<Option<Color>, Error> {
    let Some(val) = prop(node, key) else {
        return Ok(None);
    };
    parse_color_value(node, key, val).map(Some)
}

/// Parse an [`AuthoringVersion`] string (`"major.minor"` or `"major.minor.letter"`).
pub(crate) fn parse_authoring_version(s: &str) -> Result<AuthoringVersion, Error> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return Err(Error::InvalidVersion {
            value: s.to_string(),
        });
    }
    let major = parts[0].parse::<u16>().map_err(|_| Error::InvalidVersion {
        value: s.to_string(),
    })?;
    let minor = parts[1].parse::<u16>().map_err(|_| Error::InvalidVersion {
        value: s.to_string(),
    })?;
    let letter = if parts.len() == 3 {
        let mut chars = parts[2].chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii() => c as u8,
            _ => {
                return Err(Error::InvalidVersion {
                    value: s.to_string(),
                });
            }
        }
    } else {
        0
    };
    Ok(AuthoringVersion {
        major,
        minor,
        letter,
    })
}

/// Iterate the direct child nodes of `node` (empty slice if the node has no children block).
pub(crate) fn children(node: &KdlNode) -> &[KdlNode] {
    node.children().map(|d| d.nodes()).unwrap_or(&[])
}
