//! What a tool call was about, for a one-line transcript entry.

use serde_json::Value;

/// Longest detail kept; the full arguments stay with the provider.
const DETAIL_LIMIT: usize = 160;

/// Argument keys that say what a tool was pointed at, most telling first.
const DETAIL_KEYS: [&str; 12] = [
    "file_path",
    "notebook_path",
    "pattern",
    "query",
    "url",
    "command",
    "path",
    "description",
    "prompt",
    "name",
    "title",
    "skill",
];

/// A short, single-line summary of a tool's arguments: the first known key
/// with a string value, or nothing when the arguments say nothing readable.
pub(crate) fn detail(arguments: Option<&Value>, cwd: &str) -> Option<String> {
    let object = arguments?.as_object()?;
    let (key, value) = DETAIL_KEYS.iter().find_map(|key| {
        object
            .get(*key)
            .and_then(Value::as_str)
            .map(|value| (*key, value))
    })?;
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let value = if matches!(key, "file_path" | "notebook_path" | "path") {
        match relative(value, cwd) {
            inside if inside.is_empty() => ".".to_owned(),
            inside => inside,
        }
    } else {
        value.to_owned()
    };
    let first_line = value.lines().next().unwrap_or_default();
    let mut detail: String = first_line.chars().take(DETAIL_LIMIT).collect();
    if first_line.chars().count() > DETAIL_LIMIT || value.lines().count() > 1 {
        detail.push('…');
    }
    Some(detail)
}

/// `path` relative to `cwd` when inside it.
pub(crate) fn relative(path: &str, cwd: &str) -> String {
    std::path::Path::new(path).strip_prefix(cwd).map_or_else(
        |_outside| path.to_owned(),
        |inside| inside.display().to_string(),
    )
}
