use indexmap::IndexMap;

/// An order-preserving JSON value.
///
/// Numbers keep their source spelling because the data commands do not do
/// arithmetic; preserving the spelling avoids lossy float conversions.
#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(IndexMap<String, JsonValue>),
}
