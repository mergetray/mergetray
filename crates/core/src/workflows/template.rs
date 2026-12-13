//! One placeholder grammar for validation and literal, single-pass rendering.
use std::ops::Range;

pub(crate) fn placeholders(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut found = Vec::new();
    let mut offset = 0;
    while let Some(opening) = text.get(offset..).and_then(|rest| rest.find("{{")) {
        let start = offset + opening;
        let inner_start = start + 2;
        let inner = text.get(inner_start..).unwrap_or_default();
        if let Some(closing) = inner.find("}}") {
            let name = inner.get(..closing).unwrap_or_default().trim();
            let mut chars = name.chars();
            if chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                offset = inner_start + closing + 2;
                found.push((start..offset, name));
                continue;
            }
        }
        offset = start + 1;
    }
    found
}
