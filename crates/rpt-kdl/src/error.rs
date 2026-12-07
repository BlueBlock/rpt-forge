//! Error types raised while parsing a KDL document back into [`rpt_model::Report`].

/// An error raised while parsing a KDL document into a [`rpt_model::Report`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The input text was not syntactically valid KDL.
    #[error("invalid KDL syntax")]
    Syntax(#[from] kdl::KdlError),

    /// A required top-level or child node was missing.
    #[error("missing required `{expected}` node in `{context}`")]
    MissingNode {
        /// The expected node name.
        expected: &'static str,
        /// The enclosing node or document context.
        context: String,
    },

    /// An unrecognized or misplaced node was encountered.
    #[error("unexpected node `{found}` in `{context}`")]
    UnexpectedNode {
        /// The node name that was found.
        found: String,
        /// The enclosing node or document context.
        context: String,
    },

    /// A required positional argument on a node was missing.
    #[error("node `{node}` is missing required argument #{index} ({expected})")]
    MissingArg {
        /// The node name.
        node: String,
        /// The 0-based positional argument index.
        index: usize,
        /// What the argument represents.
        expected: &'static str,
    },

    /// A required `key=value` property on a node was missing.
    #[error("node `{node}` is missing required property `{prop}`")]
    MissingProp {
        /// The node name.
        node: String,
        /// The missing property name.
        prop: &'static str,
    },

    /// An argument or property carried the wrong KDL value type or an unparseable value.
    #[error("node `{node}` property `{key}` expected {expected}, got `{found}`")]
    InvalidValue {
        /// The node name.
        node: String,
        /// The property name or positional label (e.g. `arg #0`).
        key: String,
        /// Human-readable expected type or format.
        expected: &'static str,
        /// String rendering of the actual KDL value.
        found: String,
    },

    /// An enum property carried an unrecognized string token.
    #[error("node `{node}` property `{key}` has unknown {enum_name} token `{value}`")]
    UnknownEnum {
        /// The node name.
        node: String,
        /// The property name or positional label.
        key: String,
        /// The target model enum name.
        enum_name: &'static str,
        /// The unrecognized token string.
        value: String,
    },

    /// A color value was neither a `#rrggbb` hex string nor a valid packed `0xAARRGGBB` integer.
    #[error("node `{node}` property `{key}` has invalid color `{value}`")]
    InvalidColor {
        /// The node name.
        node: String,
        /// The property name.
        key: String,
        /// The raw value that could not be parsed.
        value: String,
    },

    /// An `authored-by` version string could not be parsed as `major.minor[.letter]`.
    #[error("invalid authoring version `{value}`")]
    InvalidVersion {
        /// The raw `authored-by` string.
        value: String,
    },

    /// An integer value was outside the target Rust integer type's range.
    #[error("node `{node}` property `{key}` integer `{value}` is out of range for {target}")]
    IntegerOverflow {
        /// The node name.
        node: String,
        /// The property name or positional label.
        key: String,
        /// The out-of-range integer value.
        value: i128,
        /// The target Rust integer type name.
        target: &'static str,
    },
}
