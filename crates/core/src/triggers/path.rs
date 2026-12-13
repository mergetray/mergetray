//! Dotted paths into a JSON body: `alerts.0.labels.alertname`, with an
//! optional leading `$.` and `[0]` for array items. No expressions.

use serde_json::Value;

pub(crate) fn segments(path: &str) -> Option<Vec<String>> {
    let path = path.trim();
    let path = path.strip_prefix("$.").unwrap_or_else(|| {
        path.strip_prefix('$')
            .filter(|path| path.starts_with('['))
            .unwrap_or(path)
    });
    let mut segments = Vec::new();
    for (position, component) in path.split('.').enumerate() {
        let mut parts = component.split('[');
        let field = parts.next()?.trim();
        if field.contains(']') {
            return None;
        }
        if field.is_empty() {
            if position != 0 || !component.starts_with('[') {
                return None;
            }
        } else {
            segments.push(field.to_owned());
        }
        for part in parts {
            let index = part.strip_suffix(']')?;
            if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            segments.push(index.to_owned());
        }
    }
    Some(segments)
}

pub(crate) fn lookup<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let segments = segments(path)?;
    segments
        .iter()
        .try_fold(value, |current, segment| match current {
            Value::Object(map) => map.get(segment),
            Value::Array(items) => segment
                .parse::<usize>()
                .ok()
                .and_then(|index| items.get(index)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => None,
        })
}

/// The value at `path` as text: strings as they are, other values as JSON.
/// `None` when it is missing or null.
pub(crate) fn text(value: &Value, path: &str) -> Option<String> {
    match lookup(value, path)? {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other @ (Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_)) => {
            Some(other.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_reach_objects_and_arrays() {
        let body = serde_json::json!({
            "status": "firing",
            "alerts": [{"labels": {"alertname": "Latency"}, "count": 3}],
            "nothing": null,
            "matrix": [["zero", "one"]],
        });
        assert_eq!(text(&body, "status").as_deref(), Some("firing"));
        assert_eq!(
            text(&body, "$.alerts[0].labels.alertname").as_deref(),
            Some("Latency")
        );
        assert_eq!(text(&body, "alerts.0.count").as_deref(), Some("3"));
        assert_eq!(text(&body, "alerts.1.count"), None);
        assert_eq!(text(&body, "nothing"), None);
        assert_eq!(text(&body, "status.deeper"), None);
        assert_eq!(text(&body, ""), None);
        assert_eq!(text(&body, "matrix[0][1]").as_deref(), Some("one"));
        assert_eq!(
            text(&serde_json::json!(["first"]), "$[0]").as_deref(),
            Some("first")
        );
        for path in [
            "alerts[0]labels.alertname",
            "alerts[0.labels.alertname",
            "alerts..0.count",
            "status.",
        ] {
            assert_eq!(text(&body, path), None, "{path}");
        }
    }
}
