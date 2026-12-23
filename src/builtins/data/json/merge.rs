use super::model::{JsonValue, nesting_depth};
use super::parse::MAX_DEPTH;
use indexmap::IndexMap;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooDeep {
    pub depth: usize,
}

/// Apply an RFC 7396 JSON Merge Patch to `target`.
pub fn merge(target: &mut JsonValue, patch: JsonValue) -> Result<(), TooDeep> {
    let depth = nesting_depth(&patch);
    if depth > MAX_DEPTH {
        return Err(TooDeep { depth });
    }
    merge_value(target, patch);
    Ok(())
}

fn merge_value(target: &mut JsonValue, patch: JsonValue) {
    let JsonValue::Object(members) = patch else {
        *target = patch;
        return;
    };

    if !matches!(target, JsonValue::Object(_)) {
        *target = JsonValue::Object(IndexMap::new());
    }
    let JsonValue::Object(target_members) = target else {
        unreachable!("target was just made an object");
    };

    let mut removed = HashSet::new();
    for (key, value) in members {
        if matches!(value, JsonValue::Null) {
            removed.insert(key);
        } else if let Some(existing) = target_members.get_mut(&key) {
            merge_value(existing, value);
        } else {
            let mut inserted = JsonValue::Null;
            merge_value(&mut inserted, value);
            target_members.insert(key, inserted);
        }
    }
    if !removed.is_empty() {
        target_members.retain(|key, _| !removed.contains(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins::data::json::format::compact;
    use crate::builtins::data::json::parse::parse_document;

    fn json(text: &str) -> JsonValue {
        parse_document(text.as_bytes()).expect("valid JSON")
    }

    fn merged(base: &str, patch: &str) -> String {
        let mut target = json(base);
        merge(&mut target, json(patch)).expect("within nesting limit");
        compact(&target)
    }

    #[test]
    fn merges_objects_recursively_and_removes_null_members() {
        assert_eq!(
            merged(
                r#"{"a":"b","c":{"d":"e","f":"g"}}"#,
                r#"{"a":"z","c":{"f":null}}"#,
            ),
            r#"{"a":"z","c":{"d":"e"}}"#
        );
        assert_eq!(
            merged(
                r#"{"a":"foo","e":null,"n":1.0}"#,
                r#"{"a":null,"n":1e+02,"x":false}"#,
            ),
            r#"{"e":null,"n":1e+02,"x":false}"#
        );
        assert_eq!(
            merged(r#"{"a":{}}"#, r#"{"a":{"b":{"c":null}}}"#),
            r#"{"a":{"b":{}}}"#
        );
    }

    #[test]
    fn replaces_arrays_and_non_objects_including_the_root() {
        assert_eq!(
            merged(r#"{"a":[{"b":"c"}]}"#, r#"{"a":[1,null]}"#),
            r#"{"a":[1,null]}"#
        );
        assert_eq!(merged(r#"{"a":"foo"}"#, "null"), "null");
        assert_eq!(merged(r#"{"a":"foo"}"#, r#""bar""#), r#""bar""#);
        assert_eq!(merged(r#"[1,2]"#, r#"{"a":"b","c":null}"#), r#"{"a":"b"}"#);
    }

    #[test]
    fn preserves_existing_key_positions_and_appends_new_keys() {
        assert_eq!(
            merged(
                r#"{"z":0,"a":{"keep":1},"m":2}"#,
                r#"{"a":{"new":3},"b":4}"#,
            ),
            r#"{"z":0,"a":{"keep":1,"new":3},"m":2,"b":4}"#
        );
    }

    #[test]
    fn rejects_a_result_beyond_the_nesting_limit() {
        let deep = |depth: usize| {
            let mut value = JsonValue::Bool(true);
            for _ in 0..depth {
                let mut members = IndexMap::new();
                members.insert("a".to_string(), value);
                value = JsonValue::Object(members);
            }
            value
        };
        let mut target = JsonValue::Object(IndexMap::new());
        assert_eq!(
            merge(&mut target, deep(MAX_DEPTH + 1)),
            Err(TooDeep {
                depth: MAX_DEPTH + 1,
            })
        );
    }
}
