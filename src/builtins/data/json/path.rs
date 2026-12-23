use super::model::JsonValue;
use super::parse::{MAX_DEPTH, scan_string};
use indexmap::IndexMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Key(String),
    Index(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    pub offset: usize,
    pub message: String,
}

impl PathError {
    fn new(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset,
            message: message.into(),
        }
    }
}

pub fn parse_path(input: &str) -> Result<Vec<Segment>, PathError> {
    if input.is_empty() {
        return Ok(Vec::new());
    }

    let mut segments = Vec::new();
    let mut position = 0;
    let bytes = input.as_bytes();

    if bytes[0] == b'$' {
        position = 1;
        if position == input.len() {
            return Ok(segments);
        }
        match bytes[position] {
            b'.' => {
                position += 1;
                let segment_start = position;
                let (key, end) = parse_bare_key(input, position)?;
                push_segment(&mut segments, Segment::Key(key), segment_start)?;
                position = end;
            }
            b'[' => {}
            _ => {
                return Err(PathError::new(position, "expected '.' or '[' after '$'"));
            }
        }
    } else if bytes[0] != b'[' {
        let (key, end) = parse_bare_key(input, position)?;
        push_segment(&mut segments, Segment::Key(key), position)?;
        position = end;
    }

    while position < input.len() {
        match bytes[position] {
            b'.' => {
                position += 1;
                let segment_start = position;
                let (key, end) = parse_bare_key(input, position)?;
                push_segment(&mut segments, Segment::Key(key), segment_start)?;
                position = end;
            }
            b'[' => {
                let segment_start = position;
                let (segment, end) = parse_bracket(input, position)?;
                push_segment(&mut segments, segment, segment_start)?;
                position = end;
            }
            _ => {
                return Err(PathError::new(
                    position,
                    "expected '.' or '[' between path segments",
                ));
            }
        }
    }

    Ok(segments)
}

fn push_segment(
    segments: &mut Vec<Segment>,
    segment: Segment,
    offset: usize,
) -> Result<(), PathError> {
    if segments.len() >= MAX_DEPTH {
        return Err(PathError::new(
            offset,
            format!("path nesting exceeds {MAX_DEPTH} levels"),
        ));
    }
    segments.push(segment);
    Ok(())
}

fn parse_bare_key(input: &str, start: usize) -> Result<(String, usize), PathError> {
    let mut position = start;
    while position < input.len() {
        let character = input[position..].chars().next().expect("valid character");
        if character.is_alphanumeric() || matches!(character, '_' | '-') {
            position += character.len_utf8();
        } else {
            break;
        }
    }
    if position == start {
        return Err(PathError::new(start, "expected an object key"));
    }
    Ok((input[start..position].to_string(), position))
}

fn parse_bracket(input: &str, open: usize) -> Result<(Segment, usize), PathError> {
    let start = open + 1;
    let Some(&first) = input.as_bytes().get(start) else {
        return Err(PathError::new(start, "unterminated '[' in path"));
    };
    if first == b'"' {
        let (key, end) = scan_string(input, start)
            .map_err(|error| PathError::new(error.offset, error.message))?;
        if input.as_bytes().get(end) != Some(&b']') {
            return Err(PathError::new(end, "expected ']' after quoted key"));
        }
        return Ok((Segment::Key(key), end + 1));
    }
    if first.is_ascii_digit() {
        let mut end = start;
        while matches!(input.as_bytes().get(end), Some(b'0'..=b'9')) {
            end += 1;
        }
        if input.as_bytes().get(end) != Some(&b']') {
            return Err(PathError::new(end, "expected ']' after array index"));
        }
        let index = input[start..end]
            .parse::<u64>()
            .map_err(|_| PathError::new(start, "array index is too large"))?;
        return Ok((Segment::Index(index), end + 1));
    }
    Err(PathError::new(
        start,
        "expected an array index or quoted object key after '['",
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupError {
    Missing {
        segment: usize,
    },
    WrongType {
        segment: usize,
        expected: &'static str,
        actual: &'static str,
    },
}

impl LookupError {
    pub fn message(&self) -> String {
        match self {
            Self::Missing { segment } => {
                format!("path does not exist (segment {segment})")
            }
            Self::WrongType {
                segment,
                expected,
                actual,
            } => format!(
                "cannot continue path at segment {segment}: expected {expected}, found {actual}"
            ),
        }
    }
}

pub fn lookup<'a>(root: &'a JsonValue, path: &[Segment]) -> Result<&'a JsonValue, LookupError> {
    let mut current = root;
    for (position, segment) in path.iter().enumerate() {
        current = match (segment, current) {
            (Segment::Key(key), JsonValue::Object(members)) => members
                .get(key)
                .ok_or(LookupError::Missing { segment: position })?,
            (Segment::Key(_), other) => {
                return Err(LookupError::WrongType {
                    segment: position,
                    expected: "object",
                    actual: other.type_name(),
                });
            }
            (Segment::Index(index), JsonValue::Array(values)) => usize::try_from(*index)
                .ok()
                .and_then(|index| values.get(index))
                .ok_or(LookupError::Missing { segment: position })?,
            (Segment::Index(_), other) => {
                return Err(LookupError::WrongType {
                    segment: position,
                    expected: "array",
                    actual: other.type_name(),
                });
            }
        };
    }
    Ok(current)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MutationError {
    WrongType {
        segment: usize,
        expected: &'static str,
        actual: &'static str,
    },
    Gap {
        segment: usize,
        index: u64,
    },
    TooDeep {
        depth: usize,
    },
}

impl MutationError {
    pub fn message(&self) -> String {
        match self {
            Self::WrongType {
                segment,
                expected,
                actual,
            } => format!(
                "cannot update path at segment {segment}: expected {expected}, found {actual}"
            ),
            Self::Gap { segment, index } => format!(
                "cannot set array index {index} at segment {segment}: it is beyond the end of the array"
            ),
            Self::TooDeep { depth } => format!(
                "updating path would create nesting depth {depth}, exceeding the limit of {MAX_DEPTH} levels"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteError {
    Root,
    Missing {
        segment: usize,
    },
    WrongType {
        segment: usize,
        expected: &'static str,
        actual: &'static str,
    },
}

impl DeleteError {
    pub fn message(&self) -> String {
        match self {
            Self::Root => "cannot delete the document root".to_string(),
            Self::Missing { segment } => format!("path does not exist (segment {segment})"),
            Self::WrongType {
                segment,
                expected,
                actual,
            } => format!(
                "cannot delete path at segment {segment}: expected {expected}, found {actual}"
            ),
        }
    }
}

pub fn delete(root: &mut JsonValue, path: &[Segment]) -> Result<(), DeleteError> {
    let Some((last, parents)) = path.split_last() else {
        return Err(DeleteError::Root);
    };

    let mut current = root;
    for (position, segment) in parents.iter().enumerate() {
        current = match (segment, current) {
            (Segment::Key(key), JsonValue::Object(members)) => members
                .get_mut(key)
                .ok_or(DeleteError::Missing { segment: position })?,
            (Segment::Key(_), other) => {
                return Err(DeleteError::WrongType {
                    segment: position,
                    expected: "object",
                    actual: other.type_name(),
                });
            }
            (Segment::Index(index), JsonValue::Array(values)) => usize::try_from(*index)
                .ok()
                .and_then(|index| values.get_mut(index))
                .ok_or(DeleteError::Missing { segment: position })?,
            (Segment::Index(_), other) => {
                return Err(DeleteError::WrongType {
                    segment: position,
                    expected: "array",
                    actual: other.type_name(),
                });
            }
        };
    }

    let parent_position = path.len() - 1;
    match (last, current) {
        (Segment::Key(key), JsonValue::Object(members)) => {
            members.shift_remove(key).ok_or(DeleteError::Missing {
                segment: parent_position,
            })?;
            Ok(())
        }
        (Segment::Key(_), other) => Err(DeleteError::WrongType {
            segment: parent_position,
            expected: "object",
            actual: other.type_name(),
        }),
        (Segment::Index(index), JsonValue::Array(values)) => {
            let converted = usize::try_from(*index).map_err(|_| DeleteError::Missing {
                segment: parent_position,
            })?;
            if converted >= values.len() {
                return Err(DeleteError::Missing {
                    segment: parent_position,
                });
            }
            values.remove(converted);
            Ok(())
        }
        (Segment::Index(_), other) => Err(DeleteError::WrongType {
            segment: parent_position,
            expected: "array",
            actual: other.type_name(),
        }),
    }
}

fn empty_container(next: Option<&Segment>) -> JsonValue {
    match next {
        Some(Segment::Key(_)) => JsonValue::Object(IndexMap::new()),
        Some(Segment::Index(_)) | None => JsonValue::Array(Vec::new()),
    }
}

fn nesting_depth(value: &JsonValue) -> usize {
    match value {
        JsonValue::Array(values) => 1 + values.iter().map(nesting_depth).max().unwrap_or(0),
        JsonValue::Object(members) => 1 + members.values().map(nesting_depth).max().unwrap_or(0),
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_) => 0,
    }
}

pub fn set(root: &mut JsonValue, path: &[Segment], value: JsonValue) -> Result<(), MutationError> {
    let value_depth = nesting_depth(&value);
    let resulting_depth = if path.is_empty() {
        value_depth
    } else {
        path.len() + value_depth
    };
    if resulting_depth > MAX_DEPTH {
        return Err(MutationError::TooDeep {
            depth: resulting_depth,
        });
    }

    let Some((last, parents)) = path.split_last() else {
        *root = value;
        return Ok(());
    };

    let mut current = root;
    for (position, segment) in parents.iter().enumerate() {
        let next = path.get(position + 1);
        current = match segment {
            Segment::Key(key) => {
                let JsonValue::Object(members) = current else {
                    return Err(MutationError::WrongType {
                        segment: position,
                        expected: "object",
                        actual: current.type_name(),
                    });
                };
                members
                    .entry(key.clone())
                    .or_insert_with(|| empty_container(next))
            }
            Segment::Index(index) => {
                let JsonValue::Array(values) = current else {
                    return Err(MutationError::WrongType {
                        segment: position,
                        expected: "array",
                        actual: current.type_name(),
                    });
                };
                let Ok(converted) = usize::try_from(*index) else {
                    return Err(MutationError::Gap {
                        segment: position,
                        index: *index,
                    });
                };
                match converted.cmp(&values.len()) {
                    std::cmp::Ordering::Less => &mut values[converted],
                    std::cmp::Ordering::Equal => {
                        values.push(empty_container(next));
                        values.last_mut().expect("just pushed")
                    }
                    std::cmp::Ordering::Greater => {
                        return Err(MutationError::Gap {
                            segment: position,
                            index: *index,
                        });
                    }
                }
            }
        };
    }

    let parent_position = path.len() - 1;
    match (last, current) {
        (Segment::Key(key), JsonValue::Object(members)) => {
            members.insert(key.clone(), value);
            Ok(())
        }
        (Segment::Key(_), other) => Err(MutationError::WrongType {
            segment: parent_position,
            expected: "object",
            actual: other.type_name(),
        }),
        (Segment::Index(index), JsonValue::Array(values)) => {
            let Ok(converted) = usize::try_from(*index) else {
                return Err(MutationError::Gap {
                    segment: parent_position,
                    index: *index,
                });
            };
            match converted.cmp(&values.len()) {
                std::cmp::Ordering::Less => {
                    values[converted] = value;
                    Ok(())
                }
                std::cmp::Ordering::Equal => {
                    values.push(value);
                    Ok(())
                }
                std::cmp::Ordering::Greater => Err(MutationError::Gap {
                    segment: parent_position,
                    index: *index,
                }),
            }
        }
        (Segment::Index(_), other) => Err(MutationError::WrongType {
            segment: parent_position,
            expected: "array",
            actual: other.type_name(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(path: &str) -> Vec<Segment> {
        parse_path(path).expect("valid path")
    }

    fn object(entries: &[(&str, JsonValue)]) -> JsonValue {
        JsonValue::Object(
            entries
                .iter()
                .map(|(key, value)| ((*key).to_string(), value.clone()))
                .collect(),
        )
    }

    fn path(path: &str) -> Result<Vec<Segment>, PathError> {
        parse_path(path)
    }

    #[test]
    fn parses_bare_bracket_and_quoted_segments() {
        assert_eq!(
            keys("a.b[0].c"),
            [
                Segment::Key("a".to_string()),
                Segment::Key("b".to_string()),
                Segment::Index(0),
                Segment::Key("c".to_string()),
            ]
        );
        assert_eq!(
            keys(r#"$["a.b"]["line\nbreak"][12]"#),
            [
                Segment::Key("a.b".to_string()),
                Segment::Key("line\nbreak".to_string()),
                Segment::Index(12),
            ]
        );
        assert!(keys("").is_empty());
        assert!(keys("$").is_empty());
    }

    #[test]
    fn rejects_malformed_paths_with_offsets() {
        for (text, offset) in [
            ("a.", 2),
            ("a..b", 2),
            ("a[", 2),
            ("a[]", 2),
            ("a[-1]", 2),
            ("a[1x]", 3),
            ("a[18446744073709551616]", 2),
            ("a.b c", 3),
            ("$a", 1),
            (".a", 0),
            (r#"a["x"#, 4),
        ] {
            let error = path(text).expect_err("invalid path");
            assert_eq!(error.offset, offset, "path was {text:?}");
        }
    }

    #[test]
    fn rejects_paths_deeper_than_the_json_nesting_limit() {
        let allowed = vec!["a"; MAX_DEPTH].join(".");
        assert_eq!(keys(&allowed).len(), MAX_DEPTH);

        let too_deep = vec!["a"; MAX_DEPTH + 1].join(".");
        let error = path(&too_deep).expect_err("too deep");
        assert!(error.message.contains("nesting exceeds 256"));

        let too_deep_brackets = "[0]".repeat(MAX_DEPTH + 1);
        let error = path(&too_deep_brackets).expect_err("too deep");
        assert!(error.message.contains("nesting exceeds 256"));
    }

    #[test]
    fn set_keeps_the_result_within_the_json_nesting_limit() {
        let mut document = object(&[]);
        let deepest = vec!["a"; MAX_DEPTH].join(".");
        set(&mut document, &keys(&deepest), JsonValue::Bool(true)).expect("set at limit");

        let mut nested = JsonValue::Null;
        for _ in 0..MAX_DEPTH {
            nested = JsonValue::Array(vec![nested]);
        }
        let mut document = object(&[]);
        assert_eq!(
            set(&mut document, &keys("a"), nested),
            Err(MutationError::TooDeep {
                depth: MAX_DEPTH + 1,
            })
        );
    }

    #[test]
    fn lookup_distinguishes_absent_values_from_wrong_types() {
        let document = object(&[
            (
                "a",
                object(&[("b", JsonValue::Array(vec![JsonValue::Null]))]),
            ),
            ("scalar", JsonValue::Number("1".to_string())),
        ]);
        assert_eq!(
            lookup(&document, &keys("a.b[0]")).expect("found"),
            &JsonValue::Null
        );
        assert_eq!(
            lookup(&document, &keys("a.missing")),
            Err(LookupError::Missing { segment: 1 })
        );
        assert_eq!(
            lookup(&document, &keys("scalar.b")),
            Err(LookupError::WrongType {
                segment: 1,
                expected: "object",
                actual: "number",
            })
        );
        assert_eq!(
            lookup(&document, &keys("a.b[1]")),
            Err(LookupError::Missing { segment: 2 })
        );
        assert_eq!(
            lookup(&document, &keys("a.b.x")),
            Err(LookupError::WrongType {
                segment: 2,
                expected: "object",
                actual: "array",
            })
        );
    }

    #[test]
    fn set_creates_missing_parents_by_appending_only() {
        let mut document = object(&[]);
        set(&mut document, &keys("a[0].b"), JsonValue::Bool(true)).expect("set nested");
        assert_eq!(
            document,
            object(&[(
                "a",
                JsonValue::Array(vec![object(&[("b", JsonValue::Bool(true))])])
            )])
        );

        let error = set(&mut document, &keys("a[2].b"), JsonValue::Null).expect_err("gap");
        assert_eq!(
            error,
            MutationError::Gap {
                segment: 1,
                index: 2,
            }
        );
    }

    #[test]
    fn set_replaces_append_and_never_coerces_scalars() {
        let mut document = object(&[
            ("items", JsonValue::Array(vec![JsonValue::Null])),
            ("keep", JsonValue::Bool(false)),
            ("named", JsonValue::String("old".to_string())),
        ]);
        set(&mut document, &keys("items[0]"), JsonValue::Bool(true)).expect("replace");
        set(&mut document, &keys("items[1]"), JsonValue::Bool(false)).expect("append");
        set(
            &mut document,
            &keys("named"),
            JsonValue::String("new".to_string()),
        )
        .expect("replace key");

        let JsonValue::Object(members) = &document else {
            panic!("object");
        };
        assert_eq!(
            members.keys().map(String::as_str).collect::<Vec<_>>(),
            ["items", "keep", "named"]
        );
        assert_eq!(
            members["items"],
            JsonValue::Array(vec![JsonValue::Bool(true), JsonValue::Bool(false)])
        );

        assert!(matches!(
            set(&mut document, &keys("keep.x"), JsonValue::Null),
            Err(MutationError::WrongType { segment: 1, .. })
        ));
        assert!(set(&mut document, &keys(""), JsonValue::Null).is_ok());
        assert_eq!(document, JsonValue::Null);
    }

    #[test]
    fn delete_removes_members_in_place_and_compacts_arrays() {
        let mut document = object(&[
            (
                "items",
                JsonValue::Array(vec![
                    JsonValue::Number("0".to_string()),
                    JsonValue::Bool(true),
                    JsonValue::Number("2".to_string()),
                ]),
            ),
            ("first", JsonValue::Null),
            ("last", JsonValue::Bool(false)),
        ]);

        delete(&mut document, &keys("first")).expect("remove member");
        delete(&mut document, &keys("items[1]")).expect("remove element");
        assert_eq!(
            document,
            object(&[
                (
                    "items",
                    JsonValue::Array(vec![
                        JsonValue::Number("0".to_string()),
                        JsonValue::Number("2".to_string()),
                    ]),
                ),
                ("last", JsonValue::Bool(false)),
            ])
        );
    }

    #[test]
    fn delete_distinguishes_missing_segments_from_wrong_types() {
        let mut document = object(&[("a", JsonValue::Bool(true))]);
        assert_eq!(
            delete(&mut document, &keys("a.b")),
            Err(DeleteError::WrongType {
                segment: 1,
                expected: "object",
                actual: "boolean",
            })
        );
        assert_eq!(
            delete(&mut document, &keys("missing.x")),
            Err(DeleteError::Missing { segment: 0 })
        );
        assert_eq!(delete(&mut document, &keys("a")), Ok(()));
        assert_eq!(
            delete(&mut document, &keys("a")),
            Err(DeleteError::Missing { segment: 0 })
        );
        assert_eq!(delete(&mut document, &keys("")), Err(DeleteError::Root));
        assert_eq!(delete(&mut document, &keys("$")), Err(DeleteError::Root));
    }
}
