//! Diff arithmetic shared by the provider normalizers: line counts from a
//! unified diff, and small diffs built from what a tool was asked to do.

use std::fmt::Write;

use serde_json::Value;

/// Diff text kept per file in the transcript, from the start.
const DIFF_LIMIT: usize = 20_000;

/// Added and removed line counts from unified diff text. File headers
/// (`---`/`+++` before the first hunk) and hunk markers are not counted.
pub(crate) fn counts(diff: &str) -> (u32, u32) {
    let mut additions = 0_u32;
    let mut deletions = 0_u32;
    let has_hunks = diff.lines().any(|line| line.starts_with("@@"));
    let mut in_hunk = false;
    for line in diff.lines() {
        if line.starts_with("@@") {
            in_hunk = true;
            continue;
        }
        if has_hunks && !in_hunk && (line.starts_with("+++ ") || line.starts_with("--- ")) {
            continue;
        }
        if line.starts_with('+') {
            additions = additions.saturating_add(1);
        } else if line.starts_with('-') {
            deletions = deletions.saturating_add(1);
        }
    }
    (additions, deletions)
}

/// The diff kept in the transcript: empty becomes none, long is cut on a line.
pub(crate) fn keep(diff: &str) -> Option<String> {
    if diff.trim().is_empty() {
        return None;
    }
    if diff.len() <= DIFF_LIMIT {
        return Some(diff.to_owned());
    }
    let mut end = DIFF_LIMIT;
    while !diff.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let kept = diff.get(..end).unwrap_or_default();
    let kept = kept
        .rfind('\n')
        .map_or(kept, |at| kept.get(..at).unwrap_or(kept));
    Some(format!("{kept}\n…"))
}

/// A diff that replaces `old` with `new` (no hunk header: positions are unknown).
pub(crate) fn replacement(old: &str, new: &str) -> String {
    let mut diff = String::new();
    for line in old.lines() {
        diff.push('-');
        diff.push_str(line);
        diff.push('\n');
    }
    for line in new.lines() {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    diff
}

/// A diff from Claude Code's `structuredPatch`: hunks with `oldStart`,
/// `oldLines`, `newStart`, `newLines`, and prefixed `lines`.
pub(crate) fn from_hunks(patch: &Value) -> Option<String> {
    let hunks = patch.as_array()?;
    if hunks.is_empty() {
        return None;
    }
    let mut diff = String::new();
    for hunk in hunks {
        let number = |key: &str| hunk.get(key).and_then(Value::as_u64).unwrap_or(0);
        let _written = writeln!(
            diff,
            "@@ -{},{} +{},{} @@",
            number("oldStart"),
            number("oldLines"),
            number("newStart"),
            number("newLines")
        );
        for line in hunk
            .get("lines")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            diff.push_str(line);
            diff.push('\n');
        }
    }
    Some(diff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_skip_headers_and_hunk_markers() {
        let diff = "--- a/x\n+++ b/x\n@@ -1,2 +1,3 @@\n context\n-old\n+new\n+more\n";
        assert_eq!(counts(diff), (2, 1));
        assert_eq!(counts(""), (0, 0));
        // Inside a hunk, a removed SQL comment is a deletion, not a header.
        assert_eq!(counts("@@ -1 +1 @@\n--- note\n+++ yes\n"), (1, 1));
        assert_eq!(counts("--- note\n+++ yes\n"), (1, 1));
    }
}
