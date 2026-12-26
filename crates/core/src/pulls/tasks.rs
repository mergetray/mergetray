//! Task boxes (`- [ ]`, `- [x]`) in Markdown, found line by line exactly as
//! the interface's `lib/markdownTasks.ts` finds them, so a box's index means
//! the same box on both sides.

use std::ops::Range;

/// One task box: where its mark (the space or `x` inside it) is, and the line it's on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskBox {
    /// Byte offset of the mark.
    pub mark: usize,
    /// The line, without its line break.
    pub line: Range<usize>,
}

impl TaskBox {
    pub(crate) fn checked(&self, text: &str) -> bool {
        text.get(self.mark..=self.mark)
            .is_some_and(|mark| mark != " ")
    }

    /// Its line with the mark left out, to tell whether it's the same task.
    pub(crate) fn task<'a>(&self, text: &'a str) -> (&'a str, &'a str) {
        (
            text.get(self.line.start..self.mark).unwrap_or_default(),
            text.get(self.mark + 1..self.line.end).unwrap_or_default(),
        )
    }
}

/// Every task box in `text`, in order. Boxes in fenced code don't count.
pub(crate) fn task_boxes(text: &str) -> Vec<TaskBox> {
    let mut boxes = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut start = 0;
    for line in text.split('\n') {
        let line_start = start;
        start += line.len() + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut rest = line;
        let mut offset = line_start;
        while let Some(after) = strip_quote(rest) {
            offset += rest.len() - after.len();
            rest = after;
        }
        if let Some((marker, length)) = fence {
            let trimmed = rest.trim();
            if trimmed.len() >= length && trimmed.chars().all(|c| c == marker) {
                fence = None;
            }
            continue;
        }
        if let Some(opened) = fence_open(rest) {
            fence = Some(opened);
            continue;
        }
        if let Some(prefix) = task_prefix(rest) {
            boxes.push(TaskBox {
                mark: offset + prefix,
                line: line_start..line_start + line.len(),
            });
        }
    }
    boxes
}

/// `text` with its `index`th box set to `checked`.
pub(crate) fn set_task(text: &str, found: &TaskBox, checked: bool) -> String {
    let mut out = String::with_capacity(text.len());
    out.push_str(text.get(..found.mark).unwrap_or_default());
    out.push(if checked { 'x' } else { ' ' });
    out.push_str(text.get(found.mark + 1..).unwrap_or_default());
    out
}

fn indent(text: &str) -> &str {
    text.trim_start_matches([' ', '\t'])
}

/// The line after one `>` quote marker (and the space after it), if it starts with one.
fn strip_quote(line: &str) -> Option<&str> {
    let after = indent(line).strip_prefix('>')?;
    Some(after.strip_prefix(' ').unwrap_or(after))
}

/// A fence's character and length, if the line opens one.
fn fence_open(line: &str) -> Option<(char, usize)> {
    let rest = indent(line);
    let marker = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = rest.len() - rest.trim_start_matches(marker).len();
    if length < 3 {
        return None;
    }
    // A backtick fence's info string can't hold another backtick.
    if marker == '`' && rest.get(length..).is_some_and(|info| info.contains('`')) {
        return None;
    }
    Some((marker, length))
}

/// The length of the line up to its box's mark, if it's a task item.
fn task_prefix(line: &str) -> Option<usize> {
    let rest = indent(line);
    let after_bullet = if let Some(after) = rest.strip_prefix(['-', '*', '+']) {
        after
    } else {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if !(1..=9).contains(&digits) {
            return None;
        }
        rest.get(digits..)?.strip_prefix(['.', ')'])?
    };
    let after_space = after_bullet.trim_start_matches(' ');
    if after_space.len() == after_bullet.len() {
        return None;
    }
    let after_open = after_space.strip_prefix('[')?;
    let after_mark = after_open.strip_prefix([' ', 'x', 'X'])?;
    let after_close = after_mark.strip_prefix(']')?;
    if !(after_close.is_empty() || after_close.starts_with(' ')) {
        return None;
    }
    Some(line.len() - after_open.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(text: &str) -> Vec<usize> {
        task_boxes(text)
            .into_iter()
            .map(|found| found.mark)
            .collect()
    }

    #[test]
    fn finds_boxes_like_the_interface_does() {
        assert_eq!(marks("- [ ] a\n- [x] b"), vec![3, 11]);
        assert_eq!(marks("1. [X] a\n10) [ ]"), vec![4, 14]);
        assert_eq!(marks("> - [ ] quoted\n>> * [ ] twice"), vec![5, 21]);
        assert_eq!(marks("  + [ ] indented\r\n- [ ]x"), vec![5]);
        // Not tasks: no space after the bullet, a link, too many digits.
        assert!(marks("-[ ] a\n- [link](x)\n1234567890. [ ] a").is_empty());
    }

    #[test]
    fn skips_fenced_code() {
        let text =
            "```md\n- [ ] in code\n```\n- [ ] after\n~~~~\n- [ ] tilde\n~~~\n~~~~\n- [ ] out";
        let found = task_boxes(text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].task(text), ("- [", "] after"));
        assert_eq!(found[1].task(text), ("- [", "] out"));
        // Backticks in the info string mean it isn't a fence.
        assert_eq!(marks("``` a ` b\n- [ ] task").len(), 1);
    }

    #[test]
    fn sets_one_mark() {
        let text = "- [ ] a\n- [x] b";
        let found = task_boxes(text);
        assert!(!found[0].checked(text));
        assert!(found[1].checked(text));
        assert_eq!(set_task(text, &found[0], true), "- [x] a\n- [x] b");
        assert_eq!(set_task(text, &found[1], false), "- [ ] a\n- [ ] b");
    }
}
