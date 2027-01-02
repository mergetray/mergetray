//! Writes what's drawn on a sketch into its drafts: plain JSX with Tailwind
//! classes, in the open stream's copy and in the sketch's home at once.
//!
//! MergeTray stamps every element it writes with `data-mt-node` (its id),
//! `data-mt-name` (its layer name) and `data-mt-kind`, so the canvas finds
//! the element on the page and the core finds it in the file. Each change
//! splices only the element it names; the rest stays byte for byte. One
//! gesture is one `EditDraft`, and one step of undo.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::actions::ActionOutcome;
use crate::error::CoreError;
use crate::ids::{ActionId, SketchId, StreamId};
use crate::jsx::{self, Attr, Child, Element, Value};
use crate::service::Core;
use crate::sketches::{
    BoardDraft, DraftKind, DraftNode, DraftOp, DraftProp, Sketch, SketchBoard, restore, snapshot,
};

const BOARD_FILE: &str = "board.json";
const DRAFT_SUFFIX: &str = ".draft.tsx";
/// How many gestures back undo goes, for each sketch.
const MOST_STEPS: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BoardFile {
    #[serde(default)]
    drafts: Vec<Placed>,
    #[serde(default = "first_id")]
    next: u32,
    /// The board's color behind the drafts. Board chrome: never in their JSX.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background: Option<String>,
}

const fn first_id() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Placed {
    id: String,
    x: i32,
    y: i32,
}

fn board_json(board: &BoardFile) -> Result<String, CoreError> {
    Ok(format!("{}\n", serde_json::to_string_pretty(board)?))
}

/// A new sketch's `board.json`.
pub(crate) fn empty_board() -> String {
    "{\n  \"drafts\": [],\n  \"next\": 1\n}\n".to_owned()
}

type Files = BTreeMap<String, Vec<u8>>;

/// One gesture: the sketch's folder before and after it.
#[derive(Debug, Default)]
pub(crate) struct Steps {
    undo: Vec<(Files, Files)>,
    redo: Vec<(Files, Files)>,
}

/// A sketch's drafts, in memory while a gesture changes them.
struct Folder {
    board: BoardFile,
    /// Each draft's source, by its file's name without `.draft.tsx`.
    sources: BTreeMap<String, String>,
}

fn missing(id: &str) -> CoreError {
    CoreError::invalid(format!(
        "The layer {id} isn't in the sketch anymore. Its draft may have changed."
    ))
}

impl Folder {
    fn load(dir: &Path) -> Result<Self, CoreError> {
        let text = std::fs::read_to_string(dir.join(BOARD_FILE)).map_err(|error| {
            CoreError::invalid(format!("This sketch's board.json can't be read: {error}"))
        })?;
        let mut board: BoardFile = serde_json::from_str(&text).map_err(|error| {
            CoreError::invalid(format!("This sketch's board.json can't be read: {error}"))
        })?;
        let mut sources = BTreeMap::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(key) = name.strip_suffix(DRAFT_SUFFIX)
                && entry.file_type()?.is_file()
            {
                let _previous =
                    sources.insert(key.to_owned(), std::fs::read_to_string(entry.path())?);
            }
        }
        // A draft whose file went is gone; one with no place yet gets one.
        board
            .drafts
            .retain(|placed| sources.contains_key(&placed.id));
        for key in sources.keys() {
            if !board.drafts.iter().any(|placed| &placed.id == key) {
                board.drafts.push(Placed {
                    id: key.clone(),
                    x: 0,
                    y: 0,
                });
            }
        }
        Ok(Self { board, sources })
    }

    /// The folder as it should be: its other files as they are.
    fn files(&self, dir: &Path) -> Result<Files, CoreError> {
        let mut files = snapshot(dir)?;
        files.retain(|path, _| !path.ends_with(DRAFT_SUFFIX) || path.contains('/'));
        for (key, source) in &self.sources {
            let _previous =
                files.insert(format!("{key}{DRAFT_SUFFIX}"), source.clone().into_bytes());
        }
        let _previous = files.insert(BOARD_FILE.to_owned(), board_json(&self.board)?.into_bytes());
        Ok(files)
    }

    fn roots(&self) -> impl Iterator<Item = (&String, &String, Element)> {
        self.sources
            .iter()
            .filter_map(|(key, source)| jsx::root(source).map(|root| (key, source, root)))
    }

    fn locate(&self, id: &str) -> Result<(String, Element), CoreError> {
        self.roots()
            .find_map(|(key, _, root)| root.find(id).map(|found| (key.clone(), found.clone())))
            .ok_or_else(|| missing(id))
    }

    /// The draft whose root is `id`.
    fn draft_of(&self, id: &str) -> Option<String> {
        self.roots()
            .find(|(_, _, root)| root.text_attr("data-mt-node") == Some(id))
            .map(|(key, _, _)| key.clone())
    }

    fn source(&self, key: &str) -> Result<&String, CoreError> {
        self.sources.get(key).ok_or_else(|| missing(key))
    }

    fn set_source(&mut self, key: &str, source: String) {
        let _previous = self.sources.insert(key.to_owned(), source);
    }

    fn highest_id(&self) -> u32 {
        fn walk(element: &Element, most: &mut u32) {
            if let Some(n) = element
                .text_attr("data-mt-node")
                .and_then(|id| id.strip_prefix('n'))
                .and_then(|n| n.parse::<u32>().ok())
            {
                *most = (*most).max(n);
            }
            for child in element.elements() {
                walk(child, most);
            }
        }
        let mut most = 0;
        for (_, _, root) in self.roots() {
            walk(&root, &mut most);
        }
        for placed in &self.board.drafts {
            if let Some(n) = placed
                .id
                .strip_prefix('n')
                .and_then(|n| n.parse::<u32>().ok())
            {
                most = most.max(n);
            }
        }
        most
    }

    fn new_id(&mut self) -> String {
        let n = self.board.next.max(self.highest_id().saturating_add(1));
        self.board.next = n.saturating_add(1);
        format!("n{n}")
    }

    /// Gives an id to each element someone added without one.
    fn stamp_ids(&mut self) -> bool {
        let mut changed = false;
        let keys: Vec<String> = self.sources.keys().cloned().collect();
        for key in keys {
            while let Some((mut source, element)) = self.sources.get(&key).and_then(|source| {
                let element = jsx::root(source)
                    .as_ref()
                    .and_then(first_unstamped)
                    .cloned()?;
                Some((source.clone(), element))
            }) {
                let id = self.new_id();
                put_id(&mut source, &element, &id);
                self.set_source(&key, source);
                changed = true;
            }
        }
        changed
    }

    fn placed_mut(&mut self, key: &str) -> Option<&mut Placed> {
        self.board.drafts.iter_mut().find(|placed| placed.id == key)
    }

    /// Moves a draft to `index` among the others on the board (the first
    /// paints at the bottom); past the end is the top.
    fn restack(&mut self, key: &str, index: u32) {
        let Some(from) = self.board.drafts.iter().position(|placed| placed.id == key) else {
            return;
        };
        let placed = self.board.drafts.remove(from);
        let at = usize::try_from(index)
            .unwrap_or(usize::MAX)
            .min(self.board.drafts.len());
        self.board.drafts.insert(at, placed);
    }

    fn remove_draft(&mut self, key: &str) {
        let _removed = self.sources.remove(key);
        self.board.drafts.retain(|placed| placed.id != key);
    }
}

/// An element without a written id: none, a bare `data-mt-node`, or one in braces.
fn first_unstamped(element: &Element) -> Option<&Element> {
    if !element.name.is_empty() && element.text_attr("data-mt-node").is_none() {
        return Some(element);
    }
    if is_drawn_shape(element) {
        return None;
    }
    element.elements().find_map(first_unstamped)
}

/// A line, polygon or star: the SVG inside draws it and isn't a layer.
fn is_drawn_shape(element: &Element) -> bool {
    element
        .text_attr("data-mt-kind")
        .and_then(DraftKind::parse)
        .is_some_and(DraftKind::is_shape)
}

/// Writes `id` as an element's `data-mt-node`, in place of the one it has.
fn put_id(text: &mut String, element: &Element, id: &str) {
    match element.attr("data-mt-node") {
        Some(Attr {
            value: Some(Value::Text { inner, .. }),
            ..
        }) => text.replace_range(inner.clone(), id),
        // Bare or in braces: the whole attribute is replaced, so it isn't found again.
        Some(attr) => text.replace_range(attr.range.clone(), &format!("data-mt-node=\"{id}\"")),
        None => text.insert_str(attrs_end(element), &format!(" data-mt-node=\"{id}\"")),
    }
}

/// Just past an element's last attribute (or its tag name).
fn attrs_end(element: &Element) -> usize {
    element
        .attrs
        .last()
        .map_or(element.name_end, |attr| attr.range.end)
}

fn kind_of(element: &Element) -> DraftKind {
    if let Some(kind) = element.text_attr("data-mt-kind").and_then(DraftKind::parse) {
        return kind;
    }
    if element
        .name
        .starts_with(|letter: char| letter.is_ascii_uppercase())
    {
        return DraftKind::Instance;
    }
    match element.name.as_str() {
        "p" | "span" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "label" | "a" | "strong"
        | "em" | "small" => DraftKind::Text,
        _ => DraftKind::Frame,
    }
}

fn plain_classes(element: &Element) -> Result<Vec<String>, CoreError> {
    match element.attr("className") {
        None => Ok(Vec::new()),
        Some(Attr {
            value: Some(Value::Text { text, .. }),
            ..
        }) => Ok(text.split_whitespace().map(str::to_owned).collect()),
        Some(_) => Err(CoreError::invalid(
            "This layer's classes aren't plain text, so the canvas can't change them. Edit the draft or ask an agent.",
        )),
    }
}

fn node_of(source: &str, element: &Element) -> DraftNode {
    let kind = kind_of(element);
    let component = (kind == DraftKind::Instance).then(|| element.name.clone());
    let has_elements = element.elements().next().is_some();
    let shape = kind.is_shape();
    DraftNode {
        id: element
            .text_attr("data-mt-node")
            .unwrap_or_default()
            .to_owned(),
        name: element.text_attr("data-mt-name").map_or_else(
            || component.clone().unwrap_or_else(|| kind.label().to_owned()),
            str::to_owned,
        ),
        kind,
        tag: element.name.clone(),
        classes: plain_classes(element).ok(),
        text: if has_elements || shape {
            None
        } else {
            element.text(source)
        },
        component,
        children: if shape {
            Vec::new()
        } else {
            element
                .elements()
                .map(|child| node_of(source, child))
                .collect()
        },
    }
}

fn check_classes(classes: &[String]) -> Result<(), CoreError> {
    for class in classes {
        if class.is_empty()
            || class.chars().any(|letter| {
                // Single quotes are fine in the double-quoted attribute, as in `font-['Inter']`.
                letter.is_whitespace() || matches!(letter, '"' | '{' | '}' | '`')
            })
        {
            return Err(CoreError::invalid(format!("“{class}” isn't a class name.")));
        }
    }
    Ok(())
}

/// A class's variants (`md:hover`) and the utility after them, split on the
/// last `:` outside brackets, so `text-[length:12px]` stays whole.
fn split_variants(class: &str) -> (&str, &str) {
    let mut depth = 0_usize;
    let mut split = None;
    for (at, letter) in class.char_indices() {
        match letter {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => split = Some(at),
            _ => {}
        }
    }
    split.map_or(("", class), |at| {
        (
            class.get(..at).unwrap_or_default(),
            class.get(at + 1..).unwrap_or_default(),
        )
    })
}

/// What a Tailwind class sets, so a new one replaces the old: `w-[1px]`
/// and `w-4` are both widths. Variants (`hover:`) are part of it.
#[expect(
    clippy::too_many_lines,
    reason = "One table of Tailwind's utilities reads best in one place."
)]
fn family(class: &str) -> String {
    let (variants, base) = split_variants(class);
    let base = base.strip_prefix('!').unwrap_or(base);
    // An arbitrary property, `[box-shadow:…]`, is the property it names.
    if let Some(property) = base
        .strip_prefix('[')
        .and_then(|inner| inner.split_once(':'))
        .map(|(property, _)| property)
        .filter(|property| {
            property
                .chars()
                .all(|letter| letter.is_ascii_lowercase() || letter == '-')
        })
    {
        return format!("{variants}:[{property}]");
    }
    let value = |prefix: &str| base.strip_prefix(prefix);
    let arbitrary_starts_with_digit = |rest: &str| {
        rest.strip_prefix('[').is_some_and(|inside| {
            inside.starts_with(|letter: char| letter.is_ascii_digit() || letter == '.')
        })
    };
    let named =
        match base {
            "absolute" | "relative" | "fixed" | "static" | "sticky" => "position".to_owned(),
            "flex" | "inline-flex" | "grid" | "inline-grid" | "block" | "inline-block"
            | "inline" | "hidden" | "contents" => "display".to_owned(),
            "flex-row" | "flex-col" | "flex-row-reverse" | "flex-col-reverse" => {
                "flex-direction".to_owned()
            }
            "flex-wrap" | "flex-nowrap" | "flex-wrap-reverse" => "flex-wrap".to_owned(),
            "border" => "border-width".to_owned(),
            "border-t" | "border-r" | "border-b" | "border-l" | "border-x" | "border-y"
            | "border-s" | "border-e" => format!("{base}-width"),
            "shadow" => "shadow-".to_owned(),
            "rounded" => "rounded".to_owned(),
            "text-left" | "text-center" | "text-right" | "text-justify" | "text-start"
            | "text-end" => "text-align".to_owned(),
            "border-solid" | "border-dashed" | "border-dotted" | "border-double"
            | "border-none" => "border-style".to_owned(),
            _ => {
                if let Some(rest) = value("text-") {
                    let size = matches!(
                        rest,
                        "xs" | "sm"
                            | "base"
                            | "lg"
                            | "xl"
                            | "2xl"
                            | "3xl"
                            | "4xl"
                            | "5xl"
                            | "6xl"
                            | "7xl"
                            | "8xl"
                            | "9xl"
                    ) || arbitrary_starts_with_digit(rest)
                        || rest.starts_with("[length:");
                    if size { "text-size" } else { "text-color" }.to_owned()
                } else if let Some(rest) = value("font-") {
                    let weight = matches!(
                        rest,
                        "thin"
                            | "extralight"
                            | "light"
                            | "normal"
                            | "medium"
                            | "semibold"
                            | "bold"
                            | "extrabold"
                            | "black"
                    ) || arbitrary_starts_with_digit(rest);
                    if weight { "font-weight" } else { "font-family" }.to_owned()
                } else if let Some(rest) = value("border-") {
                    let side = ["t-", "r-", "b-", "l-", "x-", "y-", "s-", "e-"]
                        .iter()
                        .find(|side| rest.starts_with(*side));
                    let width = |rest: &str| {
                        rest.chars().all(|letter| letter.is_ascii_digit())
                            || arbitrary_starts_with_digit(rest)
                    };
                    match side {
                        Some(side) => {
                            let rest = rest.get(side.len()..).unwrap_or_default();
                            let part = if width(rest) { "width" } else { "color" };
                            format!("border-{side}{part}")
                        }
                        None if rest.chars().all(|letter| letter.is_ascii_digit())
                            || arbitrary_starts_with_digit(rest) =>
                        {
                            "border-width".to_owned()
                        }
                        None => "border-color".to_owned(),
                    }
                } else if let Some(rest) = value("bg-") {
                    let other = rest.starts_with("[url")
                        || rest.starts_with("gradient")
                        || matches!(
                            rest,
                            "cover"
                                | "contain"
                                | "center"
                                | "no-repeat"
                                | "repeat"
                                | "fixed"
                                | "local"
                                | "scroll"
                        );
                    if other {
                        base.to_owned()
                    } else {
                        "bg-color".to_owned()
                    }
                } else if let Some(rest) = value("rounded-") {
                    let corner = [
                        "t-", "r-", "b-", "l-", "tl-", "tr-", "bl-", "br-", "s-", "e-",
                    ]
                    .iter()
                    .find(|corner| rest.starts_with(*corner));
                    corner.map_or_else(
                        || "rounded".to_owned(),
                        |corner| format!("rounded-{corner}"),
                    )
                } else {
                    // `gap-x-4`: `gap-x`; `min-w-0`: `min-w`; `w-[1px]`: `w`.
                    const PREFIXES: &[&str] = &[
                        "gap-x-",
                        "gap-y-",
                        "gap-",
                        "min-w-",
                        "max-w-",
                        "min-h-",
                        "max-h-",
                        "w-",
                        "h-",
                        "size-",
                        "left-",
                        "right-",
                        "top-",
                        "bottom-",
                        "inset-x-",
                        "inset-y-",
                        "inset-",
                        "px-",
                        "py-",
                        "pt-",
                        "pr-",
                        "pb-",
                        "pl-",
                        "ps-",
                        "pe-",
                        "p-",
                        "mx-",
                        "my-",
                        "mt-",
                        "mr-",
                        "mb-",
                        "ml-",
                        "m-",
                        "items-",
                        "justify-",
                        "self-",
                        "content-",
                        "leading-",
                        "tracking-",
                        "whitespace-",
                        // Each axis on its own, before the both-axes one.
                        "overflow-x-",
                        "overflow-y-",
                        "overflow-",
                        "opacity-",
                        "shadow-",
                        "z-",
                        "basis-",
                        "grow",
                        "shrink",
                    ];
                    let unsigned = base.strip_prefix('-').unwrap_or(base);
                    PREFIXES
                        .iter()
                        .find(|prefix| unsigned.starts_with(*prefix))
                        .map_or_else(|| base.to_owned(), |prefix| (*prefix).to_owned())
                }
            }
        };
    format!("{variants}:{named}")
}

/// `now` with `remove` gone and each of `add` in place of its own kind.
fn changed_classes(now: &[String], add: &[String], remove: &[String]) -> Vec<String> {
    let mut classes: Vec<String> = now
        .iter()
        .filter(|class| !remove.contains(class))
        .cloned()
        .collect();
    for class in add {
        let kind = family(class);
        match classes.iter().position(|kept| family(kept) == kind) {
            Some(at) => {
                if let Some(slot) = classes.get_mut(at) {
                    slot.clone_from(class);
                }
                let mut seen = false;
                classes.retain(|kept| {
                    if family(kept) != kind {
                        return true;
                    }
                    let first = !seen;
                    seen = true;
                    first
                });
            }
            None => classes.push(class.clone()),
        }
    }
    classes
}

/// Sets a string attribute, adding it after the others when it's not there.
/// The value is written so it reads back as itself, inside its quotes.
fn set_attr(source: &str, element: &Element, name: &str, value: &str) -> String {
    let mut next = source.to_owned();
    match element.attr(name) {
        Some(Attr {
            value: Some(Value::Text { inner, .. }),
            ..
        }) => {
            let quote = quote_of(source, inner);
            // An entity reads back the same in JSX, but Tailwind reads the file's own text,
            // so `font-['Inter']` in single quotes takes the attribute to double ones.
            let other = if quote == b'"' { b'\'' } else { b'"' };
            if value.contains(char::from(quote)) && !value.contains(char::from(other)) {
                next.replace_range(
                    inner.start.saturating_sub(1)..inner.end.saturating_add(1),
                    &format!(
                        "{q}{}{q}",
                        jsx::attr_value(value, other),
                        q = char::from(other)
                    ),
                );
            } else {
                next.replace_range(inner.clone(), &jsx::attr_value(value, quote));
            }
        }
        Some(attr) => next.replace_range(
            attr.range.clone(),
            &format!("{name}=\"{}\"", jsx::attr_value(value, b'"')),
        ),
        None => next.insert_str(
            attrs_end(element),
            &format!(" {name}=\"{}\"", jsx::attr_value(value, b'"')),
        ),
    }
    next
}

/// The quote a string attribute's text (`inner`) is written between.
fn quote_of(source: &str, inner: &std::ops::Range<usize>) -> u8 {
    inner
        .start
        .checked_sub(1)
        .and_then(|at| source.as_bytes().get(at))
        .copied()
        .filter(|quote| *quote == b'\'')
        .unwrap_or(b'"')
}

fn set_classes(source: &str, element: &Element, classes: &[String]) -> String {
    let joined = classes.join(" ");
    if element.attr("className").is_none() {
        let mut next = source.to_owned();
        if joined.is_empty() {
            return next;
        }
        next.insert_str(element.name_end, &format!(" className=\"{joined}\""));
        return next;
    }
    set_attr(source, element, "className", &joined)
}

fn is_auto_layout(classes: &[String]) -> bool {
    classes.iter().any(|class| {
        matches!(
            class.as_str(),
            "flex" | "inline-flex" | "grid" | "inline-grid"
        )
    })
}

/// A size class's pixels, like 240 for `w-[240px]`.
fn px_of(classes: &[String], prefix: &str) -> Option<i32> {
    classes.iter().find_map(|class| {
        class
            .strip_prefix(prefix)?
            .strip_prefix('[')?
            .strip_suffix("px]")?
            .split('.')
            .next()?
            .parse::<i32>()
            .ok()
    })
}

/// A frame's border on both sides of an axis (`w-`: left and right), from
/// its classes: `border`, `border-2`, `border-[4px]`, and per side.
fn border_px(classes: &[String], prefix: &str) -> i32 {
    let width = |rest: &str| -> Option<i32> {
        if rest.is_empty() {
            return Some(1);
        }
        let rest = rest.strip_prefix('-')?;
        rest.parse::<i32>().ok().or_else(|| {
            rest.strip_prefix('[')?
                .strip_suffix("px]")?
                .split('.')
                .next()?
                .parse::<i32>()
                .ok()
        })
    };
    // [left or top, right or bottom]
    let mut sides = [0, 0];
    let (first, second, both) = if prefix == "w-" {
        ("l", "r", "x")
    } else {
        ("t", "b", "y")
    };
    for class in classes {
        let Some(rest) = class.strip_prefix("border") else {
            continue;
        };
        if let Some(px) = width(rest) {
            sides = [px, px];
            continue;
        }
        for (side, at) in [(first, Some(0)), (second, Some(1)), (both, None)] {
            if let Some(px) = rest
                .strip_prefix('-')
                .and_then(|after| after.strip_prefix(side))
                .and_then(width)
            {
                match at {
                    Some(0) => sides[0] = px,
                    Some(_) => sides[1] = px,
                    None => sides = [px, px],
                }
            }
        }
    }
    sides[0].saturating_add(sides[1])
}

fn without_placement(classes: &[String]) -> (Vec<String>, Vec<String>) {
    classes.iter().cloned().partition(|class| {
        let kind = family(class);
        !(class == "absolute" || kind == ":left-" || kind == ":top-")
    })
}

/// An element's text with its placement for where it goes: absolute at an
/// offset in a free frame, nothing in an auto-layout frame or on the board.
/// In a frame of a known size, the offset is kept inside it, as far as the
/// layer fits: a nested layer never sits outside its frame.
fn placed_text(
    text: &str,
    free_at: Option<(i32, i32)>,
    frame: &[String],
) -> Result<String, CoreError> {
    let element = jsx::parse_element(text, 0).map_err(CoreError::invalid)?;
    let (mut classes, _placement) = without_placement(&plain_classes(&element)?);
    if let Some((x, y)) = free_at {
        let keep = |at: i32, prefix: &str| {
            // Offsets are from inside the frame's border.
            let room = px_of(frame, prefix).map_or(i32::MAX, |size| {
                size.saturating_sub(border_px(frame, prefix))
                    .saturating_sub(px_of(&classes, prefix).unwrap_or(0))
                    .max(0)
            });
            at.clamp(0, room)
        };
        let (x, y) = (keep(x, "w-"), keep(y, "h-"));
        classes.retain(|class| family(class) != ":position");
        let mut placed = vec![
            "absolute".to_owned(),
            format!("left-[{x}px]"),
            format!("top-[{y}px]"),
        ];
        placed.append(&mut classes);
        classes = placed;
    } else if kind_of(&element) == DraftKind::Frame
        && element.elements().next().is_some()
        && !is_auto_layout(&classes)
        && !classes.iter().any(|class| family(class) == ":position")
    {
        classes.insert(0, "relative".to_owned());
    }
    Ok(set_classes(text, &element, &classes))
}

fn element_text(
    kind: DraftKind,
    id: &str,
    name: &str,
    classes: &[String],
    text: Option<&str>,
) -> String {
    let tag = match kind {
        DraftKind::Text => "p",
        DraftKind::Line | DraftKind::Polygon | DraftKind::Star => "svg",
        DraftKind::Frame | DraftKind::Rect | DraftKind::Ellipse | DraftKind::Instance => "div",
    };
    let attrs = format!(
        "className=\"{}\" data-mt-node=\"{id}\" data-mt-name=\"{}\" data-mt-kind=\"{}\"",
        classes.join(" "),
        jsx::attr_text(name),
        kind.as_str()
    );
    // Shapes are SVG, stretched to their box; a stroke stays its width however it's stretched.
    // A line runs corner to corner in percentages, so it isn't stretched at all.
    let shape = match kind {
        DraftKind::Line => Some(("", r#"<line x1="0%" y1="0%" x2="100%" y2="100%" />"#)),
        DraftKind::Polygon => Some((
            r#" viewBox="0 0 100 100" preserveAspectRatio="none""#,
            r#"<polygon points="50,0 100,100 0,100" vectorEffect="non-scaling-stroke" />"#,
        )),
        DraftKind::Star => Some((
            r#" viewBox="0 0 100 100" preserveAspectRatio="none""#,
            r#"<polygon points="50,0 61.23,38.2 97.55,38.2 68.17,61.8 79.39,100 50,76.4 20.61,100 31.83,61.8 2.45,38.2 38.77,38.2" vectorEffect="non-scaling-stroke" />"#,
        )),
        DraftKind::Frame
        | DraftKind::Rect
        | DraftKind::Ellipse
        | DraftKind::Text
        | DraftKind::Instance => None,
    };
    if let Some((view, inside)) = shape {
        return format!(r#"<{tag} {attrs}{view} overflow="visible">{inside}</{tag}>"#);
    }
    if kind == DraftKind::Text {
        let words = text.filter(|words| !words.is_empty()).unwrap_or("Text");
        format!("<{tag} {attrs}>{}</{tag}>", jsx::text_children(words))
    } else {
        format!("<{tag} {attrs} />")
    }
}

fn draft_source(element: &str) -> String {
    format!("export default function Draft() {{\n  return (\n    {element}\n  );\n}}\n")
}

/// Puts `child` (written at `from` indentation) into `parent`, before its
/// `index`th element child or after the last.
fn insert_child(
    source: &str,
    parent: &Element,
    index: Option<u32>,
    child: &str,
    from: &str,
) -> String {
    let outer = jsx::indent_at(source, parent.start);
    let inner = format!("{outer}  ");
    let child = jsx::reindent(child, from, &inner);
    let mut next = source.to_owned();
    let elements: Vec<&Element> = parent.elements().collect();
    let before = index
        .and_then(|index| usize::try_from(index).ok())
        .and_then(|index| elements.get(index));
    if parent.self_closing {
        next.replace_range(
            attrs_end(parent)..parent.end,
            &format!(">\n{inner}{child}\n{outer}</{}>", parent.name),
        );
    } else if let Some(before) = before {
        next.insert_str(before.start, &format!("{child}\n{inner}"));
    } else if let Some(end) = last_content_end(source, parent) {
        // After whatever it holds last: an element, text or an expression.
        next.insert_str(end, &format!("\n{inner}{child}"));
    } else {
        next.replace_range(
            parent.open_end..parent.close_start,
            &format!("\n{inner}{child}\n{outer}"),
        );
    }
    next
}

/// Where the last thing an element holds ends, past any trailing space.
fn last_content_end(source: &str, parent: &Element) -> Option<usize> {
    parent.children.iter().rev().find_map(|child| match child {
        Child::Element(element) => Some(element.end),
        Child::Expression(range) => Some(range.end),
        Child::Text(range) => {
            let text = source.get(range.clone()).unwrap_or_default();
            let kept = text.trim_end().len();
            (!text.trim().is_empty()).then_some(range.start + kept)
        }
    })
}

/// The element holding `id`, and `id`'s own.
fn parent_of<'a>(element: &'a Element, id: &str) -> Option<&'a Element> {
    if element
        .elements()
        .any(|child| child.text_attr("data-mt-node") == Some(id))
    {
        return Some(element);
    }
    element.elements().find_map(|child| parent_of(child, id))
}

/// Takes an element out of its parent, which closes itself once empty.
fn cut_child(source: &str, element: &Element) -> Result<String, CoreError> {
    let id = element
        .text_attr("data-mt-node")
        .unwrap_or_default()
        .to_owned();
    let root = jsx::root(source).ok_or_else(|| missing(&id))?;
    let parent_id = parent_of(&root, &id)
        .and_then(|parent| parent.text_attr("data-mt-node"))
        .map(str::to_owned);
    let mut next = source.to_owned();
    next.replace_range(jsx::removal(source, element), "");
    if let Some(parent_id) = parent_id
        && let Some(parent) = jsx::root(&next).and_then(|root| root.find(&parent_id).cloned())
        && !parent.self_closing
        && next
            .get(parent.open_end..parent.close_start)
            .is_some_and(|inside| inside.trim().is_empty())
    {
        next.replace_range(attrs_end(&parent)..parent.end, " />");
    }
    Ok(next)
}

fn container(folder: &Folder, id: &str) -> Result<(String, Element), CoreError> {
    let (key, element) = folder.locate(id)?;
    if kind_of(&element) != DraftKind::Frame {
        return Err(CoreError::invalid("Only a frame can hold other layers."));
    }
    Ok((key, element))
}

/// Gives a free frame `relative`, so its absolute children sit inside it.
fn hold_free(folder: &mut Folder, id: &str) -> Result<(), CoreError> {
    let (key, element) = folder.locate(id)?;
    let classes = plain_classes(&element)?;
    if is_auto_layout(&classes) || classes.iter().any(|class| family(class) == ":position") {
        return Ok(());
    }
    let mut held = vec!["relative".to_owned()];
    held.extend(classes);
    let next = set_classes(folder.source(&key)?, &element, &held);
    folder.set_source(&key, next);
    Ok(())
}

fn resolve(node: &str, created: &[String]) -> Result<String, CoreError> {
    match node.strip_prefix('$') {
        Some(index) => index
            .parse::<usize>()
            .ok()
            .and_then(|index| created.get(index))
            .cloned()
            .ok_or_else(|| CoreError::invalid(format!("{node} wasn't made in this gesture."))),
        None => Ok(node.to_owned()),
    }
}

#[expect(clippy::too_many_lines, reason = "One arm per op, each short.")]
fn apply(folder: &mut Folder, op: &DraftOp, created: &mut Vec<String>) -> Result<(), CoreError> {
    match op {
        DraftOp::CreateDraft {
            kind,
            name,
            x,
            y,
            classes,
            text,
        } => {
            if *kind == DraftKind::Instance {
                return Err(CoreError::invalid("An instance comes from Convert."));
            }
            check_classes(classes)?;
            let id = folder.new_id();
            let element = element_text(*kind, &id, name, classes, text.as_deref());
            folder.set_source(&id, draft_source(&element));
            folder.board.drafts.push(Placed {
                id: id.clone(),
                x: *x,
                y: *y,
            });
            created.push(id);
        }
        DraftOp::Insert {
            parent,
            index,
            kind,
            name,
            classes,
            text,
            x,
            y,
        } => {
            if *kind == DraftKind::Instance {
                return Err(CoreError::invalid("An instance comes from Convert."));
            }
            check_classes(classes)?;
            let parent = resolve(parent, created)?;
            let (_, holder) = container(folder, &parent)?;
            let frame = plain_classes(&holder)?;
            let free = !is_auto_layout(&frame);
            let id = folder.new_id();
            let mut element = element_text(*kind, &id, name, classes, text.as_deref());
            if free {
                element = placed_text(&element, Some((x.unwrap_or(0), y.unwrap_or(0))), &frame)?;
                hold_free(folder, &parent)?;
            }
            let (key, holder) = folder.locate(&parent)?;
            let next = insert_child(folder.source(&key)?, &holder, *index, &element, "");
            folder.set_source(&key, next);
            created.push(id);
        }
        DraftOp::SetClasses { node, add, remove } => {
            check_classes(add)?;
            let node = resolve(node, created)?;
            let (key, element) = folder.locate(&node)?;
            let before = plain_classes(&element)?;
            let classes = changed_classes(&before, add, remove);
            let next = set_classes(folder.source(&key)?, &element, &classes);
            folder.set_source(&key, next);
            // A free frame turned auto layout takes its layers into its flow:
            // their free positions (absolute, left, top) mean nothing there.
            if kind_of(&element) == DraftKind::Frame
                && !is_auto_layout(&before)
                && is_auto_layout(&classes)
            {
                into_flow(folder, &node)?;
            }
        }
        DraftOp::SetText { node, text } => {
            let node = resolve(node, created)?;
            let (key, element) = folder.locate(&node)?;
            if element.elements().next().is_some() {
                return Err(CoreError::invalid("Only a text layer holds text."));
            }
            let mut next = folder.source(&key)?.clone();
            let words = jsx::text_children(text);
            if element.self_closing {
                next.replace_range(
                    attrs_end(&element)..element.end,
                    &format!(">{words}</{}>", element.name),
                );
            } else {
                next.replace_range(element.open_end..element.close_start, &words);
            }
            folder.set_source(&key, next);
        }
        DraftOp::Rename { node, name } => {
            let node = resolve(node, created)?;
            let (key, element) = folder.locate(&node)?;
            let next = set_attr(
                folder.source(&key)?,
                &element,
                "data-mt-name",
                &jsx::attr_text(name.trim()),
            );
            folder.set_source(&key, next);
        }
        DraftOp::SetBackground { color } => {
            let color = color
                .as_deref()
                .map(str::trim)
                .filter(|color| !color.is_empty());
            if let Some(color) = color {
                let fine = color.len() <= 64
                    && color.chars().all(|letter| {
                        letter.is_ascii_alphanumeric()
                            || matches!(letter, '#' | '(' | ')' | ',' | '.' | '%' | '/' | ' ' | '-')
                    });
                if !fine {
                    return Err(CoreError::invalid(format!("“{color}” isn't a color.")));
                }
            }
            folder.board.background = color.map(str::to_owned);
        }
        DraftOp::Place { node, x, y } => {
            let node = resolve(node, created)?;
            let key = folder.draft_of(&node).ok_or_else(|| {
                CoreError::invalid("Only a layer on the board itself has a place there.")
            })?;
            if let Some(placed) = folder.placed_mut(&key) {
                placed.x = *x;
                placed.y = *y;
            }
        }
        DraftOp::Paste {
            parent,
            index,
            x,
            y,
            source,
        } => {
            let parent = parent
                .as_deref()
                .map(|parent| resolve(parent, created))
                .transpose()?;
            if let Some(parent) = &parent {
                let _holder = container(folder, parent)?;
            }
            let (text, id, needs) = fresh_copy(folder, source)?;
            put_text(folder, &id, &text, "", parent.as_deref(), *index, (*x, *y))?;
            // Each component inside gets the import its sketch already uses.
            bring_imports(folder, &id, needs)?;
            created.push(id);
        }
        DraftOp::Delete { node } => {
            let node = resolve(node, created)?;
            if let Some(key) = folder.draft_of(&node) {
                folder.remove_draft(&key);
            } else {
                let (key, element) = folder.locate(&node)?;
                let next = cut_child(folder.source(&key)?, &element)?;
                folder.set_source(&key, next);
            }
        }
        DraftOp::Move {
            node,
            parent,
            index,
            x,
            y,
        } => {
            let node = resolve(node, created)?;
            let parent = parent
                .as_deref()
                .map(|parent| resolve(parent, created))
                .transpose()?;
            move_node(folder, &node, parent.as_deref(), *index, (*x, *y))?;
        }
    }
    Ok(())
}

/// Takes the free positions off a frame's layers, now in its flow.
fn into_flow(folder: &mut Folder, frame: &str) -> Result<(), CoreError> {
    let (_, holder) = folder.locate(frame)?;
    let children: Vec<String> = holder
        .elements()
        .filter_map(|child| child.text_attr("data-mt-node").map(str::to_owned))
        .collect();
    for child in children {
        let (key, element) = folder.locate(&child)?;
        let Ok(classes) = plain_classes(&element) else {
            continue;
        };
        let (kept, placement) = without_placement(&classes);
        if placement.is_empty() {
            continue;
        }
        let next = set_classes(folder.source(&key)?, &element, &kept);
        folder.set_source(&key, next);
    }
    Ok(())
}

fn move_node(
    folder: &mut Folder,
    node: &str,
    parent: Option<&str>,
    index: Option<u32>,
    (x, y): (i32, i32),
) -> Result<(), CoreError> {
    let (key, element) = folder.locate(node)?;
    let root_of = folder.draft_of(node);
    if let Some(parent) = parent {
        if element.find(parent).is_some() {
            return Err(CoreError::invalid("A frame can't go inside itself."));
        }
        let _holder = container(folder, parent)?;
    } else if let Some(root_key) = &root_of {
        // Already on the board: its place changes, and with an index, where it stacks.
        if let Some(placed) = folder.placed_mut(root_key) {
            placed.x = x;
            placed.y = y;
        }
        if let Some(index) = index {
            folder.restack(root_key, index);
        }
        return Ok(());
    }
    let source = folder.source(&key)?.clone();
    let from = jsx::indent_at(&source, element.start);
    let text = source
        .get(element.start..element.end)
        .unwrap_or_default()
        .to_owned();
    let needs = needs_of(&source, &element);
    if let Some(root_key) = &root_of {
        folder.remove_draft(root_key);
    } else {
        let next = cut_child(&source, &element)?;
        folder.set_source(&key, next);
    }
    put_text(folder, node, &text, &from, parent, index, (x, y))?;
    // Into another draft: the components inside come with their imports.
    bring_imports(folder, node, needs)
}

/// The imports, from `source`, of the components `element` uses.
fn needs_of(source: &str, element: &Element) -> Needs {
    let imports = imported_names(source);
    let mut used = Vec::new();
    components_in(element, &mut used);
    used.into_iter()
        .filter_map(|name| imports.get(&name).map(|line| (name, line.clone())))
        .collect()
}

/// Adds to the draft holding `node` each of `needs` it doesn't import yet.
fn bring_imports(folder: &mut Folder, node: &str, needs: Needs) -> Result<(), CoreError> {
    if needs.is_empty() {
        return Ok(());
    }
    let (key, _) = folder.locate(node)?;
    let mut next = folder.source(&key)?.clone();
    let has = imported_names(&next);
    for (name, line) in needs {
        match has.get(&name) {
            None => next = add_import(&next, &line),
            Some(there) if *there == line => {}
            // Its name is another component there: one of the two would draw as the other.
            Some(_) => {
                return Err(CoreError::invalid(format!(
                    "{name} here is another component than the one it's going to. Rename one of them first."
                )));
            }
        }
    }
    folder.set_source(&key, next);
    Ok(())
}

/// The imports of the components inside a frame becoming the component
/// `file`, rewritten for that file's folder.
fn imports_for(source: &str, element: &Element, key: &str, file: &str) -> Vec<String> {
    let draft_dir = format!("{}/{key}", crate::sketches::DRAFTS_DIR);
    let file_dir = file.rsplit_once('/').map_or("", |(dir, _)| dir);
    needs_of(source, element)
        .into_iter()
        .map(|(_, line)| rebased_import(&line, &draft_dir, file_dir))
        .collect()
}

/// An import line written in `from_dir` rewritten for a file in `to_dir`,
/// both relative to the project; a module that isn't relative stays.
fn rebased_import(line: &str, from_dir: &str, to_dir: &str) -> String {
    let Some(quote_at) = line.rfind(['"', '\'']) else {
        return line.to_owned();
    };
    let Some(open_at) = line
        .get(..quote_at)
        .and_then(|before| before.rfind(['"', '\'']))
    else {
        return line.to_owned();
    };
    let module = line.get(open_at + 1..quote_at).unwrap_or_default();
    if !module.starts_with("./") && !module.starts_with("../") {
        return line.to_owned();
    }
    let mut target: Vec<&str> = from_dir
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in module.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                let _up = target.pop();
            }
            part => target.push(part),
        }
    }
    let here: Vec<&str> = to_dir.split('/').filter(|part| !part.is_empty()).collect();
    let shared = here
        .iter()
        .zip(&target)
        .take_while(|(one, other)| one == other)
        .count();
    let ups = here.len().saturating_sub(shared);
    let rest = target.get(shared..).unwrap_or_default().join("/");
    let relative = if ups == 0 {
        format!("./{rest}")
    } else {
        format!("{}{rest}", "../".repeat(ups))
    };
    format!(
        "{}{relative}{}",
        line.get(..=open_at).unwrap_or_default(),
        line.get(quote_at..).unwrap_or_default()
    )
}

/// Puts an element's text (written at `from` indentation), whose id is
/// `node`, into a frame or onto the board as its own draft.
fn put_text(
    folder: &mut Folder,
    node: &str,
    text: &str,
    from: &str,
    parent: Option<&str>,
    index: Option<u32>,
    (x, y): (i32, i32),
) -> Result<(), CoreError> {
    if let Some(parent) = parent {
        let (_, holder) = folder.locate(parent)?;
        let frame = plain_classes(&holder)?;
        let free = !is_auto_layout(&frame);
        let text = placed_text(text, free.then_some((x, y)), &frame)?;
        if free {
            hold_free(folder, parent)?;
        }
        let (parent_key, holder) = folder.locate(parent)?;
        let next = insert_child(folder.source(&parent_key)?, &holder, index, &text, from);
        folder.set_source(&parent_key, next);
    } else {
        let text = placed_text(text, None, &[])?;
        if folder.sources.contains_key(node) {
            return Err(CoreError::invalid(format!(
                "A draft called {node} is already on the board."
            )));
        }
        folder.set_source(node, draft_source(&jsx::reindent(&text, from, "    ")));
        folder.board.drafts.push(Placed {
            id: node.to_owned(),
            x,
            y,
        });
        if let Some(index) = index {
            folder.restack(node, index);
        }
    }
    Ok(())
}

/// Each name a draft's `import` statements bring in, with an import of just
/// it. A statement can wrap over lines, and can be `Default, { … }`.
fn imported_names(source: &str) -> HashMap<String, String> {
    let is_name = |word: &str| {
        !word.is_empty()
            && word
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '$'))
    };
    let mut names = HashMap::new();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let trimmed = line.trim_start();
        let Some(after) = trimmed.strip_prefix("import") else {
            continue;
        };
        if !after.starts_with(|letter: char| letter.is_whitespace() || letter == '{') {
            continue;
        }
        // The statement runs to its module's closing quote, maybe lines on.
        let statement = source
            .get(start + line.len() - after.len()..)
            .unwrap_or_default();
        let Some((clause, tail)) = statement
            .find(['"', '\''])
            .and_then(|at| statement.split_at_checked(at))
        else {
            continue;
        };
        let mut letters = tail.chars();
        let Some(quote) = letters.next() else {
            continue;
        };
        let Some((module, _)) = letters.as_str().split_once(quote) else {
            continue;
        };
        // Written with double quotes, so one module reads as one whatever quotes it had.
        let from = serde_json::Value::String(module.to_owned()).to_string();
        let clause = clause.trim();
        // `import "./x.css"` brings nothing; `import type` nothing that draws.
        let Some(clause) = clause.strip_suffix("from") else {
            continue;
        };
        let clause = clause.trim();
        if clause.contains(';') || clause.starts_with("type ") || clause.starts_with("type{") {
            continue;
        }
        let (default, wanted) = match clause.split_once('{') {
            Some((before, inner)) => (
                before.trim().trim_end_matches(',').trim(),
                inner.split_once('}').map_or(inner, |(inner, _)| inner),
            ),
            None => (clause, ""),
        };
        if is_name(default) {
            let _previous = names.insert(
                default.to_owned(),
                format!("import {default} from {from};\n"),
            );
        }
        for one in wanted.split(',') {
            let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
            if one.is_empty() || one.starts_with("type ") {
                continue;
            }
            let local = one
                .rsplit_once(" as ")
                .map_or(one.as_str(), |(_, local)| local.trim());
            if is_name(local) {
                let _previous = names.insert(
                    local.to_owned(),
                    format!("import {{ {one} }} from {from};\n"),
                );
            }
        }
    }
    names
}

/// The components an element uses, here or inside.
fn components_in(element: &Element, into: &mut Vec<String>) {
    if element
        .name
        .starts_with(|letter: char| letter.is_ascii_uppercase())
        && !into.contains(&element.name)
    {
        into.push(element.name.clone());
    }
    for child in element.elements() {
        components_in(child, into);
    }
}

/// Each component a pasted layer uses, with the import line it needs.
type Needs = Vec<(String, String)>;

/// A pasted layer's text with every element given a new id, the root's,
/// and the import each component in it needs.
fn fresh_copy(folder: &mut Folder, source: &str) -> Result<(String, String, Needs), CoreError> {
    let refused =
        |why: String| CoreError::invalid(format!("This can't be pasted into a sketch: {why}."));
    // A component can come in if a draft of this sketch already imports it,
    // as Convert leaves an instance's import in its draft.
    let mut imports = HashMap::new();
    let mut ambiguous = Vec::new();
    for draft in folder.sources.values() {
        for (name, line) in imported_names(draft) {
            match imports.get(&name) {
                None => {
                    let _first = imports.insert(name, line);
                }
                Some(first) if *first != line && !ambiguous.contains(&name) => ambiguous.push(name),
                Some(_) => {}
            }
        }
    }
    let element = jsx::plain(source, &|name| imports.contains_key(name)).map_err(refused)?;
    let mut used = Vec::new();
    components_in(&element, &mut used);
    // Two drafts import different components by that name: which one was copied isn't known.
    if let Some(name) = used.iter().find(|name| ambiguous.contains(name)) {
        return Err(refused(format!(
            "{name} is two different components in this sketch"
        )));
    }
    let needs = used
        .into_iter()
        .filter_map(|name| imports.get(&name).map(|line| (name, line.clone())))
        .collect();
    let mut text = source
        .get(element.start..element.end)
        .unwrap_or_default()
        .to_owned();
    // Each element gets a new id where its old one was, the root first. Every
    // element is given one once, whatever id it had: an old one can be a new one's.
    let element = jsx::parse_element(&text, 0).map_err(refused)?;
    let mut elements = Vec::new();
    every_element(&element, &mut elements);
    let mut given = Vec::new();
    for each in elements {
        if let Some(Value::Expression(_)) = each
            .attr("data-mt-node")
            .and_then(|attr| attr.value.as_ref())
        {
            return Err(refused("an id is code".to_owned()));
        }
        given.push((each, folder.new_id()));
    }
    let id = given
        .first()
        .map(|(_, id)| id.clone())
        .ok_or_else(|| refused("it has no element".to_owned()))?;
    // From the end, so the places before each one still hold.
    for (each, new) in given.iter().rev() {
        put_id(&mut text, each, new);
    }
    let text = renamed(folder, &text).map_err(refused)?;
    // What's saved is what was checked: the final markup is plain too.
    let _checked = jsx::plain(&text, &|name| imports.contains_key(name)).map_err(refused)?;
    Ok((text, id, needs))
}

/// "Rectangle 2" as ("Rectangle", 2).
fn numbered(name: &str) -> Option<(&str, u32)> {
    let (base, number) = name.rsplit_once(' ')?;
    let number = number.parse::<u32>().ok()?;
    (!base.trim().is_empty()).then_some((base, number))
}

/// A pasted layer's names, each numbered one ("Rectangle 2") given the next
/// number its kind's name has free on the board, as design tools do.
fn renamed(folder: &Folder, text: &str) -> Result<String, String> {
    fn walk(element: &Element, highest: &mut HashMap<String, u32>) {
        if let Some((base, number)) = element.text_attr("data-mt-name").and_then(numbered) {
            let most = highest.entry(base.to_owned()).or_default();
            *most = (*most).max(number);
        }
        for child in element.elements() {
            walk(child, highest);
        }
    }
    let mut highest: HashMap<String, u32> = HashMap::new();
    for (_, _, root) in folder.roots() {
        walk(&root, &mut highest);
    }
    // Every numbered name once, outermost first, each taking the next number.
    let element = jsx::parse_element(text, 0)?;
    let mut found = Vec::new();
    numbered_names(&element, &mut found);
    let renames: Vec<_> = found
        .into_iter()
        .map(|(range, base)| {
            let most = highest.entry(base.clone()).or_default();
            *most = most.saturating_add(1);
            let quote = quote_of(text, &range);
            (range, jsx::attr_value(&format!("{base} {most}"), quote))
        })
        .collect();
    // From the end, so the ranges before each one still hold.
    let mut text = text.to_owned();
    for (range, name) in renames.into_iter().rev() {
        text.replace_range(range, &name);
    }
    Ok(text)
}

/// Each numbered name, here and inside in order: its text's range and its base.
fn numbered_names(element: &Element, into: &mut Vec<(std::ops::Range<usize>, String)>) {
    if let Some(Attr {
        value: Some(Value::Text { inner, text }),
        ..
    }) = element.attr("data-mt-name")
        && let Some((base, _)) = numbered(text)
    {
        into.push((inner.clone(), base.to_owned()));
    }
    for child in element.elements() {
        numbered_names(child, into);
    }
}

/// Every element, here and inside, in the order they're written.
fn every_element<'a>(element: &'a Element, into: &mut Vec<&'a Element>) {
    if !element.name.is_empty() {
        into.push(element);
    }
    for child in element.elements() {
        every_element(child, into);
    }
}

fn count_unstamped(element: &Element) -> u32 {
    let own = u32::from(!element.name.is_empty() && element.text_attr("data-mt-node").is_none());
    if is_drawn_shape(element) {
        return own;
    }
    element
        .elements()
        .map(count_unstamped)
        .fold(own, u32::saturating_add)
}

fn board_of(sketch: Sketch, renderable: bool, folder: &Folder) -> SketchBoard {
    let drafts = folder
        .board
        .drafts
        .iter()
        .filter_map(|placed| {
            let source = folder.sources.get(&placed.id)?;
            let root = jsx::root(source)?;
            Some(BoardDraft {
                id: placed.id.clone(),
                x: placed.x,
                y: placed.y,
                root: node_of(source, &root),
            })
        })
        .collect();
    let unstamped = folder
        .roots()
        .map(|(_, _, root)| count_unstamped(&root))
        .fold(0_u32, u32::saturating_add);
    SketchBoard {
        route: format!("/mergetray/drafts/{}", sketch.key),
        renderable,
        sketch,
        drafts,
        unstamped,
        background: folder.board.background.clone(),
    }
}

impl Core {
    /// An open sketch's board, for the canvas. Elements someone added
    /// without an id get one now.
    pub fn sketch_board(
        &self,
        stream_id: StreamId,
        sketch_id: SketchId,
    ) -> Result<SketchBoard, CoreError> {
        // A query: an element someone added without an id is counted in
        // `unstamped`, and `StampDraftIds` gives it one.
        // The turn first: an open elsewhere can't move the sketch out of
        // this stream between the check and what's done here.
        let _turn = self.sketch_turn()?;
        let (sketch, root, dir) = self.open_sketch_folder(stream_id, sketch_id)?;
        let folder = Folder::load(&dir)?;
        let renderable = crate::sketches::app_dir(&root).is_some();
        Ok(board_of(sketch, renderable, &folder))
    }

    pub(crate) fn stamp_draft_ids(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_id: SketchId,
    ) -> Result<ActionOutcome, CoreError> {
        self.write_draft(id, stream_id, sketch_id, &[], false)
    }

    /// The layers' JSX, to copy: each element with what's inside it, as
    /// `Paste` takes it back.
    pub fn draft_layers(
        &self,
        stream_id: StreamId,
        sketch_id: SketchId,
        nodes: &[String],
    ) -> Result<Vec<String>, CoreError> {
        // The turn first: an open elsewhere can't move the sketch out of
        // this stream between the check and what's done here.
        let _turn = self.sketch_turn()?;
        let (_sketch, _root, dir) = self.open_sketch_folder(stream_id, sketch_id)?;
        let folder = Folder::load(&dir)?;
        nodes
            .iter()
            .map(|node| {
                let (key, element) = folder.locate(node)?;
                let source = folder.source(&key)?;
                let from = jsx::indent_at(source, element.start);
                let text = source.get(element.start..element.end).unwrap_or_default();
                Ok(jsx::reindent(text, &from, ""))
            })
            .collect()
    }

    pub(crate) fn edit_draft(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_id: SketchId,
        ops: &[DraftOp],
    ) -> Result<ActionOutcome, CoreError> {
        self.write_draft(id, stream_id, sketch_id, ops, true)
    }

    /// Stamps ids where they're missing and applies the ops, as one step of
    /// undo when `step`.
    fn write_draft(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_id: SketchId,
        ops: &[DraftOp],
        step: bool,
    ) -> Result<ActionOutcome, CoreError> {
        // The turn first: an open elsewhere can't move the sketch out of
        // this stream between the check and what's done here.
        let _turn = self.sketch_turn()?;
        let (sketch, root, dir) = self.open_sketch_folder(stream_id, sketch_id)?;
        let before = snapshot(&dir)?;
        let mut folder = Folder::load(&dir)?;
        let _stamped = folder.stamp_ids();
        let mut created = Vec::new();
        for op in ops {
            apply(&mut folder, op, &mut created)?;
        }
        let after = folder.files(&dir)?;
        let renderable = self.put_sketch(&sketch, &root, &dir, &after, &before)?;
        if step && before != after {
            self.remember_step(sketch_id, before, after)?;
        }
        let board = board_of(sketch, renderable, &folder);
        self.commit(id, |_tx| {
            Ok(ActionOutcome::DraftEdited {
                stream_id,
                board: Box::new(board),
                created,
            })
        })
    }

    pub(crate) fn undo_draft(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_id: SketchId,
        redo: bool,
    ) -> Result<ActionOutcome, CoreError> {
        // The turn first: an open elsewhere can't move the sketch out of
        // this stream between the check and what's done here.
        let _turn = self.sketch_turn()?;
        let (sketch, root, dir) = self.open_sketch_folder(stream_id, sketch_id)?;
        let now = snapshot(&dir)?;
        let wanted = {
            let mut all = self
                .sketch_steps
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?;
            let steps = all.entry(sketch_id).or_default();
            let from = if redo { &steps.redo } else { &steps.undo };
            let Some((before, after)) = from.last() else {
                return Err(CoreError::invalid(if redo {
                    "Nothing to redo in this sketch."
                } else {
                    "Nothing to undo in this sketch."
                }));
            };
            let (expected, wanted) = if redo {
                (before, after)
            } else {
                (after, before)
            };
            if &now != expected {
                return Err(CoreError::invalid(
                    "The sketch changed since, so going back would lose those changes.",
                ));
            }
            wanted.clone()
        };
        let renderable = self.put_sketch(&sketch, &root, &dir, &wanted, &now)?;
        // Written: only now does the step move.
        {
            let mut all = self
                .sketch_steps
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?;
            let steps = all.entry(sketch_id).or_default();
            let (from, to) = if redo {
                (&mut steps.redo, &mut steps.undo)
            } else {
                (&mut steps.undo, &mut steps.redo)
            };
            if let Some(step) = from.pop() {
                to.push(step);
            }
        }
        let folder = Folder::load(&dir)?;
        let board = board_of(sketch, renderable, &folder);
        self.commit(id, |_tx| {
            Ok(ActionOutcome::DraftEdited {
                stream_id,
                board: Box::new(board),
                created: Vec::new(),
            })
        })
    }

    /// Writes a sketch's files to its worktree, its home and the route that
    /// shows them. If any of it fails, both go back to `before`.
    fn put_sketch(
        &self,
        sketch: &Sketch,
        root: &Path,
        dir: &Path,
        files: &Files,
        before: &Files,
    ) -> Result<bool, CoreError> {
        let written = restore(dir, files)
            .and_then(|()| self.save_sketch_home(sketch, dir))
            .and_then(|()| self.write_sketch_scaffold(root));
        written.map_err(|error| match self.put_back(sketch, root, dir, before) {
            Ok(()) => error,
            Err(again) => CoreError::invalid(format!(
                "{error}. Putting the sketch back failed too, so its files may be half written: {again}"
            )),
        })
    }

    fn put_back(
        &self,
        sketch: &Sketch,
        root: &Path,
        dir: &Path,
        before: &Files,
    ) -> Result<(), CoreError> {
        restore(dir, before)?;
        let home = self.sketch_home(sketch.repository_id, sketch.id);
        if home.is_dir() {
            restore(&home, before)?;
        }
        // The route only lists the drafts; the error already says why it failed.
        if let Err(error) = self.write_sketch_scaffold(root) {
            tracing::warn!(sketch = %sketch.id, %error, "couldn't rewrite the sketch's route after putting it back");
        }
        Ok(())
    }

    fn remember_step(
        &self,
        sketch_id: SketchId,
        before: Files,
        after: Files,
    ) -> Result<(), CoreError> {
        let mut all = self
            .sketch_steps
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        let steps = all.entry(sketch_id).or_default();
        steps.undo.push((before, after));
        if steps.undo.len() > MOST_STEPS {
            let _oldest = steps.undo.remove(0);
        }
        steps.redo.clear();
        Ok(())
    }

    /// Takes a sketch's undo and redo out, for [`Self::give_back_sketch_steps`].
    fn take_sketch_steps(&self, sketch_id: SketchId) -> Result<Steps, CoreError> {
        Ok(self
            .sketch_steps
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .remove(&sketch_id)
            .unwrap_or_default())
    }

    /// Puts back steps [`Self::take_sketch_steps`] took, unless newer ones were made since.
    fn give_back_sketch_steps(&self, sketch_id: SketchId, steps: Steps) -> Result<(), CoreError> {
        let mut all = self
            .sketch_steps
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        let now = all.entry(sketch_id).or_default();
        if now.undo.is_empty() && now.redo.is_empty() {
            *now = steps;
        }
        Ok(())
    }

    /// Forgets a sketch's undo, once its files have moved or gone.
    pub(crate) fn forget_sketch_steps(&self, sketch_id: SketchId) -> Result<(), CoreError> {
        let _steps = self
            .sketch_steps
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .remove(&sketch_id);
        Ok(())
    }

    /// Turns a drawn frame into a real component in the stream's worktree,
    /// puts an instance of it in its place, and starts an agent that writes
    /// its design file.
    #[expect(
        clippy::too_many_arguments,
        reason = "The action's own fields, passed through from dispatch."
    )]
    pub(crate) fn convert_draft(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_id: SketchId,
        node: &str,
        name: &str,
        folder_name: &str,
        props: &[DraftProp],
    ) -> Result<ActionOutcome, CoreError> {
        let (sketch, root, dir) = self.open_sketch_folder(stream_id, sketch_id)?;
        if !root.join(".mergetray/library.ts").is_file() {
            return Err(CoreError::invalid(
                "Create your design system first: Convert adds the component to it.",
            ));
        }
        let component = pascal(name)?;
        let display = jsx::attr_text(name.trim());
        let folder_name = clean_folder(folder_name)?;
        let components = if root.join("src").is_dir() {
            "src/components"
        } else {
            "components"
        };
        let file = format!("{components}/{folder_name}/{}.tsx", kebab(name));
        let (before, after, prop_names, history) = {
            let _turn = self.sketch_turn()?;
            // Checked again under the turn: an open elsewhere may have moved
            // the sketch out of this stream since.
            let _still_here = self.open_sketch_folder(stream_id, sketch_id)?;
            // Under the turn, so two conversions to one name can't both write it.
            if root.join(&file).exists() {
                return Err(CoreError::Conflict {
                    message: format!("{file} already exists. Choose another name."),
                    stream_id: Some(stream_id),
                    repository_id: Some(sketch.repository_id),
                });
            }
            let before = snapshot(&dir)?;
            let mut folder = Folder::load(&dir)?;
            let _stamped = folder.stamp_ids();
            let (key, element) = folder.locate(node)?;
            if kind_of(&element) != DraftKind::Frame {
                return Err(CoreError::invalid(
                    "Only a frame can become a component. Select a frame, or frame the selection first.",
                ));
            }
            let source = folder.source(&key)?.clone();
            let text = source
                .get(element.start..element.end)
                .unwrap_or_default()
                .to_owned();
            let from = jsx::indent_at(&source, element.start);
            let uses = imports_for(&source, &element, &sketch.key, &file);
            let (built, prop_names) =
                component_source(&root, &file, &component, &text, &from, props, &uses)?;
            // In the draft: an instance, keeping the frame's place.
            let (_, placement) = without_placement(&plain_classes(&element)?);
            let classes = if placement.is_empty() {
                String::new()
            } else {
                format!(" className=\"{}\"", placement.join(" "))
            };
            let instance = format!(
                "<{component}{classes} data-mt-node=\"{node}\" data-mt-name=\"{display}\" data-mt-kind=\"instance\" />"
            );
            let mut next = source;
            next.replace_range(element.start..element.end, &instance);
            let import = format!(
                "import {{ {component} }} from \"../../../{}\";\n",
                file.trim_end_matches(".tsx")
            );
            if !next.contains(&import) {
                next = add_import(&next, &import);
            }
            folder.set_source(&key, next);
            let written = root.join(&file);
            let (after, history) =
                self.write_conversion(&sketch, (&root, &dir), &written, &built, &folder, &before)?;
            (before, after, prop_names, history)
        };
        let started = self
            .stream_and_repository(stream_id, "Converting needs a repository.")
            .and_then(|(_stream, repository)| {
                let prompt = crate::design_system::convert_prompt(
                    &repository,
                    &component,
                    &file,
                    &prop_names,
                );
                self.start_design_work(
                    id,
                    stream_id,
                    None,
                    &prompt,
                    crate::design_progress::DesignWorkKind::Describe,
                )
            });
        if let Err(error) = &started {
            self.unconvert(&sketch, &root, &dir, &file, (&before, &after), error)?;
            // Back as it was: what could be undone before can be again.
            self.give_back_sketch_steps(sketch_id, history)?;
        }
        started
    }

    /// Writes a conversion's component and its sketch, the component's file
    /// being new (checked under the turn). From its first write on, a failure
    /// takes the component back out and gives the sketch its undo back. Undo
    /// can't take back the component or its agent, so Convert isn't a step:
    /// the sketch's history is kept aside, for a conversion taken back.
    fn write_conversion(
        &self,
        sketch: &Sketch,
        (root, dir): (&Path, &Path),
        written: &Path,
        built: &str,
        folder: &Folder,
        before: &Files,
    ) -> Result<(Files, Steps), CoreError> {
        crate::sketches::no_links(root, written)?;
        if let Some(parent) = written.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let history = self.take_sketch_steps(sketch.id)?;
        let converted = std::fs::write(written, built)
            .map_err(CoreError::from)
            .and_then(|()| folder.files(dir))
            .and_then(|after| {
                self.put_sketch(sketch, root, dir, &after, before)
                    .map(|_renderable| after)
            });
        match converted {
            Ok(after) => Ok((after, history)),
            Err(error) => {
                let _removed = std::fs::remove_file(written);
                self.give_back_sketch_steps(sketch.id, history)?;
                Err(error)
            }
        }
    }

    /// Takes back a conversion whose agent didn't start: the component goes
    /// and the frame comes back, unless the sketch changed meanwhile.
    fn unconvert(
        &self,
        sketch: &Sketch,
        root: &Path,
        dir: &Path,
        file: &str,
        (before, after): (&Files, &Files),
        error: &CoreError,
    ) -> Result<(), CoreError> {
        let _turn = self.sketch_turn()?;
        // Going back would lose those edits, and the draft uses the component.
        if &snapshot(dir)? != after {
            return Err(CoreError::invalid(format!(
                "The component was written to {file}, but its design agent couldn't start: {error}. The sketch changed meanwhile, so the component and its instance stay."
            )));
        }
        let _renderable = self.put_sketch(sketch, root, dir, before, after)?;
        let _removed = std::fs::remove_file(root.join(file));
        Ok(())
    }
}

/// A component's name in `PascalCase`, from what the person typed.
fn pascal(name: &str) -> Result<String, CoreError> {
    let words: Vec<String> = name
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + letters.as_str()
            })
        })
        .collect();
    let joined = words.concat();
    if !joined.starts_with(|letter: char| letter.is_ascii_alphabetic()) {
        return Err(CoreError::invalid(
            "A component's name starts with a letter.",
        ));
    }
    Ok(joined)
}

fn kebab(name: &str) -> String {
    name.split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

fn clean_folder(folder: &str) -> Result<String, CoreError> {
    let folder = folder.trim().trim_matches('/');
    if folder.is_empty() {
        return Ok("ui".to_owned());
    }
    let fine = folder.split('/').all(|part| {
        !part.is_empty()
            && part != ".."
            && part
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
    });
    if !fine {
        return Err(CoreError::invalid(format!(
            "“{folder}” isn't a folder name."
        )));
    }
    Ok(folder.to_owned())
}

fn add_import(source: &str, import: &str) -> String {
    let mut lines_end = 0;
    let mut offset = 0;
    while let Some(rest) = source.get(offset..).filter(|rest| !rest.is_empty()) {
        let line_len = rest.find('\n').map_or(rest.len(), |at| at + 1);
        let line = rest.get(..line_len).unwrap_or(rest);
        if line.starts_with("import ") || line.starts_with("import{") {
            // The statement runs to the end of the line its module's quote closes on.
            let statement_len = import_len(rest).unwrap_or(line_len);
            offset += statement_len;
            lines_end = offset;
        } else if line.trim().is_empty() {
            offset += line_len;
        } else {
            break;
        }
    }
    let mut next = source.to_owned();
    if lines_end == 0 {
        next.insert_str(0, &format!("{import}\n"));
    } else {
        next.insert_str(lines_end, import);
    }
    next
}

/// How long the import statement `rest` starts with is, through the end of
/// the line its module's closing quote is on.
fn import_len(rest: &str) -> Option<usize> {
    let open = rest.find(['"', '\''])?;
    let quote = rest.get(open..)?.chars().next()?;
    let close = open + 1 + rest.get(open + 1..)?.find(quote)?;
    let after = rest.get(close..)?;
    Some(close + after.find('\n').map_or(after.len(), |at| at + 1))
}

/// Words JavaScript keeps for itself, which can't name a destructured prop.
const RESERVED: &[&str] = &[
    "arguments",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "eval",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

fn is_identifier(name: &str) -> bool {
    name.starts_with(|letter: char| letter.is_ascii_alphabetic() || letter == '_')
        && name
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
        // `cn` is the class helper the component may import.
        && !matches!(name, "className" | "props" | "children" | "key" | "ref" | "cn")
        && !RESERVED.contains(&name)
}

/// The first element in `element` with a `data-mt-` attribute.
fn first_marked(element: &Element) -> Option<&Element> {
    if element
        .attrs
        .iter()
        .any(|attr| attr.name.starts_with("data-mt-"))
    {
        return Some(element);
    }
    element.elements().find_map(first_marked)
}

/// Where `cn` comes from, when the repository has one.
fn cn_import(root: &Path, file: &str) -> Option<String> {
    let found = ["src/lib/utils", "lib/utils"].into_iter().find(|path| {
        ["ts", "tsx", "js"].iter().any(|extension| {
            std::fs::read_to_string(root.join(format!("{path}.{extension}")))
                .is_ok_and(|text| text.contains("function cn") || text.contains("const cn"))
        })
    })?;
    let aliased = std::fs::read_to_string(root.join("tsconfig.json"))
        .is_ok_and(|text| text.contains("\"@/*\""));
    if aliased {
        return Some(format!("@/{}", found.trim_start_matches("src/")));
    }
    let depth = file.split('/').count().saturating_sub(1);
    Some(format!("{}{found}", "../".repeat(depth)))
}

/// The component's file, and its props' names.
#[expect(
    clippy::too_many_lines,
    reason = "The component file is built in one pass, top to bottom."
)]
fn component_source(
    root: &Path,
    file: &str,
    component: &str,
    text: &str,
    from: &str,
    props: &[DraftProp],
    uses: &[String],
) -> Result<(String, Vec<String>), CoreError> {
    let mut text = text.to_owned();
    let mut defaults = Vec::new();
    for prop in props {
        if !is_identifier(&prop.name) {
            return Err(CoreError::invalid(format!(
                "“{}” can't be a prop's name.",
                prop.name
            )));
        }
        if defaults
            .iter()
            .any(|(name, _): &(String, String)| name == &prop.name)
        {
            return Err(CoreError::invalid(format!(
                "Two props are called {}.",
                prop.name
            )));
        }
        let element = jsx::parse_element(&text, 0).map_err(CoreError::invalid)?;
        let layer = element
            .find(&prop.node)
            .ok_or_else(|| missing(&prop.node))?;
        if layer.elements().next().is_some() {
            return Err(CoreError::invalid(
                "Only a text layer can become a text prop.",
            ));
        }
        let value = layer.text(&text).unwrap_or_default();
        let replacement = format!("{{{}}}", prop.name);
        if layer.self_closing {
            let range = attrs_end(layer)..layer.end;
            let close = format!(">{replacement}</{}>", layer.name);
            text.replace_range(range, &close);
        } else {
            let range = layer.open_end..layer.close_start;
            text.replace_range(range, &replacement);
        }
        defaults.push((prop.name.clone(), value));
    }
    // The canvas's marks go.
    loop {
        let element = jsx::parse_element(&text, 0).map_err(CoreError::invalid)?;
        let Some(marked) = first_marked(&element) else {
            break;
        };
        let Some(attr) = marked
            .attrs
            .iter()
            .find(|attr| attr.name.starts_with("data-mt-"))
        else {
            break;
        };
        let start = text
            .get(..attr.range.start)
            .map_or(attr.range.start, |before| before.trim_end().len());
        text.replace_range(start..attr.range.end, "");
    }
    let element = jsx::parse_element(&text, 0).map_err(CoreError::invalid)?;
    let (mut classes, _placement) = without_placement(&plain_classes(&element)?);
    // Its placement goes to the instance, but its absolute layers still sit inside it.
    let holds_placed = element.elements().any(|child| {
        child
            .text_attr("className")
            .is_some_and(|classes| classes.split_whitespace().any(|class| class == "absolute"))
    });
    let contains = holds_placed && !classes.iter().any(|class| family(class) == ":position");
    let cn = cn_import(root, file);
    if contains && cn.is_some() {
        classes.insert(0, "relative".to_owned());
    }
    let joined = serde_json::Value::String(classes.join(" ")).to_string();
    let class_attr = if cn.is_some() {
        format!("className={{cn({joined}, className)}} {{...props}}")
    } else if contains {
        // Tailwind writes `.relative` after `.absolute`, so it's left out when the instance is placed.
        format!(
            "className={{[{joined}, /(^|\\s)(absolute|fixed|sticky)(\\s|$)/.test(className ?? \"\") ? \"\" : \"relative\", className].filter(Boolean).join(\" \")}} {{...props}}"
        )
    } else {
        format!("className={{[{joined}, className].filter(Boolean).join(\" \")}} {{...props}}")
    };
    match element.attr("className") {
        Some(attr) => text.replace_range(attr.range.clone(), &class_attr),
        None => text.insert_str(element.name_end, &format!(" {class_attr}")),
    }
    let body = jsx::reindent(&text, from, "    ");
    let tag = element.name;
    let mut imports = "import type { ComponentProps } from \"react\";\n".to_owned();
    if let Some(cn) = cn {
        let _written = writeln!(imports, "import {{ cn }} from \"{cn}\";");
    }
    for line in uses {
        imports.push_str(line);
    }
    let names: Vec<String> = defaults.iter().map(|(name, _)| name.clone()).collect();
    let props_type = if names.is_empty() {
        format!("export type {component}Props = ComponentProps<\"{tag}\">;\n")
    } else {
        let omitted = names
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(" | ");
        let fields = names.iter().fold(String::new(), |mut fields, name| {
            let _written = writeln!(fields, "  {name}?: string;");
            fields
        });
        format!(
            "export type {component}Props = Omit<ComponentProps<\"{tag}\">, {omitted}> & {{\n{fields}}};\n"
        )
    };
    let mut taken: Vec<String> = defaults
        .iter()
        .map(|(name, value)| format!("{name} = {}", serde_json::Value::String(value.clone())))
        .collect();
    taken.push("className".to_owned());
    taken.push("...props".to_owned());
    let source = format!(
        "{imports}\n{props_type}\nexport function {component}({{ {} }}: {component}Props) {{\n  return (\n    {body}\n  );\n}}\n",
        taken.join(", ")
    );
    Ok((source, names))
}

/// For tests and for the canvas's ids: the `HashMap` the core keeps steps in.
pub(crate) type SketchSteps = HashMap<SketchId, Steps>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_classes_replace_their_own_kind_in_place() {
        let now: Vec<String> = [
            "relative",
            "w-[240px]",
            "h-[160px]",
            "bg-white",
            "text-[16px]",
        ]
        .map(str::to_owned)
        .to_vec();
        let add: Vec<String> = [
            "w-[300px]",
            "bg-[#ff0000]",
            "text-[#111111]",
            "rounded-[8px]",
        ]
        .map(str::to_owned)
        .to_vec();
        assert_eq!(
            changed_classes(&now, &add, &["h-[160px]".to_owned()]),
            [
                "relative",
                "w-[300px]",
                "bg-[#ff0000]",
                "text-[16px]",
                "text-[#111111]",
                "rounded-[8px]"
            ]
        );
        assert_eq!(family("hover:bg-red-500"), "hover:bg-color");
        // The inspector sets each overflow axis on its own.
        let both = changed_classes(
            &["overflow-x-hidden".to_owned()],
            &["overflow-y-auto".to_owned()],
            &[],
        );
        assert_eq!(both, ["overflow-x-hidden", "overflow-y-auto"]);
        assert_eq!(
            changed_classes(
                &["overflow-x-hidden".to_owned()],
                &["overflow-x-auto".to_owned()],
                &[]
            ),
            ["overflow-x-auto"]
        );
        assert_eq!(family("font-[700]"), ":font-weight");
        assert_eq!(family("border-[2px]"), ":border-width");
        assert_eq!(family("border-[#333]"), ":border-color");
        assert_eq!(family("text-center"), ":text-align");
        assert_eq!(family("gap-x-2"), ":gap-x-");
        assert_eq!(family("-left-[4px]"), ":left-");
        assert_eq!(
            family("[box-shadow:0_1px_#000]"),
            family("[box-shadow:none]")
        );
        assert_ne!(family("[box-shadow:none]"), family("[opacity:0.5]"));
        assert!(
            check_classes(&[
                "font-['Helvetica_Neue',_sans-serif]".to_owned(),
                "w-\\_x".to_owned()
            ])
            .is_ok()
        );
        assert!(check_classes(&["a\"b".to_owned()]).is_err());
        assert_eq!(family("text-[length:12px]"), ":text-size");
        assert_eq!(family("text-[color:var(--x)]"), ":text-color");
        assert_eq!(family("bg-[color:var(--x)]"), ":bg-color");
        assert_eq!(family("[&:hover]:p-2"), "[&:hover]:p-");
        assert_eq!(family("shadow"), family("shadow-md"));
        assert_eq!(family("border-t"), family("border-t-2"));
        assert_ne!(family("border-t-2"), family("border-t-red-500"));
    }

    #[test]
    fn names_become_components() {
        assert_eq!(pascal("pricing card").unwrap(), "PricingCard");
        assert_eq!(kebab("Pricing  Card 2"), "pricing-card-2");
        assert!(pascal("2 cards").is_err());
        assert!(clean_folder("../x").is_err());
        assert_eq!(clean_folder("").unwrap(), "ui");
    }

    #[test]
    fn a_drafts_imports_are_read_one_name_each() {
        let names = imported_names(
            "import { A, B as C, type T } from \"./x\";\nimport D from './d';\nimport type { E } from \"e\";\nimport {\n  F,\n  G as H,\n} from \"./f\";\nimport I, { J } from \"./i\"\nimport * as K from \"./k\";\nimport \"./side.css\";\nexport default function Draft() {}\n",
        );
        let mut found: Vec<_> = names
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        found.sort_unstable();
        assert_eq!(
            found,
            [
                ("A", "import { A } from \"./x\";\n"),
                ("C", "import { B as C } from \"./x\";\n"),
                // Written with double quotes, so one module reads as one.
                ("D", "import D from \"./d\";\n"),
                ("F", "import { F } from \"./f\";\n"),
                ("H", "import { G as H } from \"./f\";\n"),
                ("I", "import I from \"./i\";\n"),
                ("J", "import { J } from \"./i\";\n"),
            ]
        );
    }

    #[test]
    fn imports_go_after_the_others() {
        assert_eq!(
            add_import(
                "import a from \"a\";\n\nexport x;\n",
                "import b from \"b\";\n"
            ),
            "import a from \"a\";\nimport b from \"b\";\n\nexport x;\n"
        );
        assert_eq!(
            add_import("export x;\n", "import b;\n"),
            "import b;\n\nexport x;\n"
        );
        // After the whole statement, however many lines it takes.
        assert_eq!(
            add_import(
                "import {\n  Card,\n} from \"./card\";\n\nexport x;\n",
                "import { Other } from \"./other\";\n"
            ),
            "import {\n  Card,\n} from \"./card\";\nimport { Other } from \"./other\";\n\nexport x;\n"
        );
    }

    #[test]
    fn a_class_with_quotes_is_written_so_tailwind_still_reads_it() {
        let source = "<div className='w-[100px]' />";
        let element = jsx::parse_element(source, 0).unwrap();
        let classes = ["w-[100px]".to_owned(), "font-['Inter']".to_owned()];
        // The attribute takes the other quote, rather than an entity Tailwind wouldn't read.
        let next = set_classes(source, &element, &classes);
        assert_eq!(next, r#"<div className="w-[100px] font-['Inter']" />"#);
        let element = jsx::parse_element(&next, 0).unwrap();
        assert_eq!(
            element.text_attr("className"),
            Some("w-[100px] font-['Inter']")
        );
        // Only when it has both is one of them written as an entity.
        let both = "<p title='a' />";
        let element = jsx::parse_element(both, 0).unwrap();
        let next = set_attr(both, &element, "title", "it's \"so\"");
        assert_eq!(
            jsx::parse_element(&next, 0).unwrap().text_attr("title"),
            Some("it's \"so\"")
        );
    }

    #[test]
    fn attribute_text_reads_back_as_written() {
        for text in ["a\"b", "a'b", "&quot;", "a & b", "&amp;lt;", "[&>*]:p-2"] {
            for quote in *b"\"'" {
                let written = jsx::attr_value(text, quote);
                assert!(!written.contains(char::from(quote)), "{written}");
                let source = format!("<p title={q}{written}{q} />", q = char::from(quote));
                let element = jsx::parse_element(&source, 0).unwrap();
                assert_eq!(element.text_attr("title"), Some(text), "{source}");
            }
        }
        // Classes Tailwind reads from the file stay as they are.
        assert_eq!(jsx::attr_value("[&>*]:p-2", b'"'), "[&>*]:p-2");
    }
}
