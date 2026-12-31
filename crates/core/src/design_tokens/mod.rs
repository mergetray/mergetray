//! A checkout's design tokens, before any agent: what its own theme defines
//! (Tailwind v4 `@theme`, a v3 `tailwind.config` read statically, CSS custom
//! properties and shadcn variables, Tailwind's default scales), with light
//! and dark values, and where code bypasses them with hard-coded colours,
//! type, spacing, radii and shadows. Read straight from the checkout each
//! time; MergeTray keeps no copy of its own that could drift.
//!
//! The analysis (`analyse`) then groups near-duplicates, finds the scales,
//! and proposes a token set. Writing tokens is an agent's job, and only
//! starts when a person approves the proposal (`AddDesignTokens`).

mod add;
pub(crate) mod analyse;
pub(crate) mod colour;
mod config;
mod css;
mod tailwind;

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use analyse::{
    Analysis, CategoryReport, CategoryStatus, NearGroup, ProposedToken, ReservedName,
};
pub use colour::Oklch;

use crate::Core;
use crate::error::CoreError;
use crate::ids::StreamId;
use colour::{colours_in, number, parse_colour, parse_hsl_channels};
use css::{Declaration, collapse, declarations, style_blocks};
use tailwind::{ClassValue, default_token, read_class};

/// What a checkout has for design tokens.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignTokens {
    /// Where its tokens are defined, by styling system.
    pub sources: Vec<TokenSource>,
    /// Every token its theme defines, in the order they're written.
    pub tokens: Vec<Token>,
    /// Every value in use, tokenised or hard-coded, most-used first.
    pub usages: Vec<Usage>,
    /// Which colour modes its tokens have.
    pub modes: Modes,
    /// Theme values that can't be read without running the config.
    pub unread: Vec<Unread>,
    /// It uses Tailwind, so its default scales count as tokens.
    pub tailwind: bool,
    /// More files than are read; what's here is partial.
    pub truncated: bool,
    pub analysis: Analysis,
}

/// A category of design token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "TokenCategory.ts")]
pub enum TokenCategory {
    Colour,
    Typography,
    Spacing,
    Radius,
    Shadow,
}

impl TokenCategory {
    pub const ALL: [Self; 5] = [
        Self::Colour,
        Self::Typography,
        Self::Spacing,
        Self::Radius,
        Self::Shadow,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Colour => "colour",
            Self::Typography => "typography",
            Self::Spacing => "spacing",
            Self::Radius => "radius",
            Self::Shadow => "shadow",
        }
    }
}

/// Which part of typography a type token is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "TypeKind.ts")]
pub enum TypeKind {
    Family,
    Size,
    Weight,
    Leading,
    Tracking,
}

impl TypeKind {
    fn id(self) -> &'static str {
        match self {
            Self::Family => "family",
            Self::Size => "size",
            Self::Weight => "weight",
            Self::Leading => "leading",
            Self::Tracking => "tracking",
        }
    }
}

/// Which styling system defines a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenSourceKind {
    /// Tailwind v4's `@theme` in CSS.
    TailwindTheme,
    /// A Tailwind v3 `tailwind.config.*`.
    TailwindConfig,
    /// CSS custom properties, shadcn's variables among them.
    CssVariables,
    /// Tailwind's own default scales.
    TailwindDefaults,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenSource {
    pub kind: TokenSourceKind,
    /// From the repository's root; empty for Tailwind's defaults.
    pub file: String,
}

/// The colour modes a theme has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Modes {
    #[default]
    None,
    Light,
    Dark,
    Both,
}

/// A token the theme defines.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    /// As the theme names it: `--color-primary` for CSS, `brand-50` in a v3 config.
    pub name: String,
    pub category: TokenCategory,
    pub kind: Option<TypeKind>,
    /// Its value in light mode (or the only mode), with variables followed.
    pub light: Option<String>,
    /// Its dark value, when it differs.
    pub dark: Option<String>,
    pub file: String,
    pub line: u32,
    pub source: TokenSourceKind,
    /// How many times it's used.
    pub count: u32,
}

/// What a colour is used for, from the property it's on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Background,
    Text,
    Border,
    Fill,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleCount {
    pub role: Role,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub file: String,
    pub line: u32,
}

/// Whether a value in use is a token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum UsageStatus {
    /// It uses this token.
    Tokenised { token: String },
    /// A literal value.
    HardCoded,
    /// A literal value close to another value or token (by its id).
    NearDuplicate { of: String },
}

/// A value in use, wherever it's written.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// `token:<name>` for a token, or `<category>:[<kind>:]<value>` for a literal.
    pub id: String,
    pub category: TokenCategory,
    pub kind: Option<TypeKind>,
    /// Normalised: `#rrggbb` for a colour, px for lengths, the token's name.
    pub value: String,
    /// As it was first written.
    pub raw: String,
    /// Its number, in `unit`, where it has one.
    pub amount: Option<f64>,
    /// `px`, `em`, `%`, or empty for a plain number.
    pub unit: String,
    pub oklch: Option<Oklch>,
    /// A colour's value for the other mode, mirrored in OKLCH.
    pub mirrored: Option<String>,
    pub roles: Vec<RoleCount>,
    pub count: u32,
    /// Where it's used, the first `MOST_PLACES`.
    pub places: Vec<Place>,
    pub status: UsageStatus,
    /// Only ever used under a dark-mode variant.
    pub dark: bool,
}

/// A theme value that needs the config to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unread {
    pub file: String,
    pub line: u32,
    /// Its path in the config, such as `theme.extend.colors.accent`.
    pub key: String,
}

/// A token a person approved, to add to the project's own system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ApprovedToken.ts")]
pub struct ApprovedToken {
    pub name: String,
    pub category: TokenCategory,
    pub kind: Option<TypeKind>,
    pub light: String,
    pub dark: Option<String>,
}

/// How many places each usage lists.
pub(crate) const MOST_PLACES: usize = 50;
/// Larger files are minified or generated.
const MOST_BYTES: u64 = 512 * 1024;
const STYLESHEETS: &[&str] = &["css", "scss", "sass", "less", "pcss", "postcss"];
const COMPONENT_FILES: &[&str] = &["vue", "svelte", "astro", "html"];
const SCRIPTS: &[&str] = &["tsx", "jsx", "ts", "js", "mjs", "cjs", "mdx"];

/// A token name a proposal may use: lowercase letters, digits and dashes.
pub(crate) fn valid_token_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A length in px: `13px`, `1rem`, `0`.
pub(crate) fn length_px(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Some(px) = value.strip_suffix("px") {
        return px.parse().ok();
    }
    if let Some(rem) = value.strip_suffix("rem") {
        return rem.parse::<f64>().ok().map(|rem| rem * 16.0);
    }
    if value == "0" {
        return Some(0.0);
    }
    None
}

impl Core {
    /// The stream's checkout's design tokens and where code bypasses them,
    /// found locally with no agent, with the analysis and a proposed token
    /// set. Reads only; `None` without a checkout.
    pub fn design_tokens(&self, stream_id: StreamId) -> Result<Option<DesignTokens>, CoreError> {
        let Some(environment) = self.code_checkout(stream_id)? else {
            return Ok(None);
        };
        Ok(Some(detect(Path::new(&environment.path))))
    }
}

/// A variable's definitions: its light (or only) one, and its dark one.
#[derive(Default)]
struct Variable {
    light: Option<(String, String, u32)>,
    dark: Option<(String, String, u32)>,
}

/// A token as its theme writes it, before variables are followed.
struct Defined {
    name: String,
    category: TokenCategory,
    kind: Option<TypeKind>,
    value: String,
    file: String,
    line: u32,
    source: TokenSourceKind,
    /// In `@theme inline`, so it makes no variable a dark mode could set.
    inline: bool,
}

/// What a checkout's files say, gathered before anything is counted.
#[derive(Default)]
struct Found {
    defined: Vec<Defined>,
    variables: HashMap<String, Variable>,
    variable_order: Vec<String>,
    unread: Vec<Unread>,
    tailwind: bool,
}

pub(crate) fn detect(root: &Path) -> DesignTokens {
    let mut files = Vec::new();
    crate::design_sniff::walk(root, 0, &mut files);
    let truncated = files.len() >= crate::design_sniff::MOST_FILES;
    let (found, texts) = gather(root, &files);
    let (mut tokens, backing) = resolve_tokens(&found);
    let mut tally = Tally::default();
    {
        let reading = Reading {
            tokens: &tokens,
            backing: &backing,
            tailwind: found.tailwind,
        };
        for (file, extension, text) in &texts {
            if STYLESHEETS.contains(&extension.as_str()) {
                reading.stylesheet(&declarations(text), file, &mut tally);
            } else {
                if COMPONENT_FILES.contains(&extension.as_str()) {
                    reading.stylesheet(&declarations(&style_blocks(text)), file, &mut tally);
                }
                reading.markup(text, file, &mut tally);
            }
        }
    }
    for token in &mut tokens {
        token.count = tally.count_of(&format!("token:{}", token.name));
    }
    let mut sources: Vec<TokenSource> = tokens
        .iter()
        .map(|token| TokenSource {
            kind: token.source,
            file: token.file.clone(),
        })
        .collect();
    if found.tailwind {
        sources.push(TokenSource {
            kind: TokenSourceKind::TailwindDefaults,
            file: String::new(),
        });
    }
    sources.sort();
    sources.dedup();
    let modes = modes_of(&tokens);
    let mut usages = tally.usages;
    usages.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.id.cmp(&b.id)));
    let mut detected = DesignTokens {
        sources,
        tokens,
        usages,
        modes,
        unread: found.unread,
        tailwind: found.tailwind,
        truncated,
        analysis: Analysis::default(),
    };
    analyse::analyse(&mut detected, &found.variable_order);
    detected
}

/// Reads every file that can hold tokens or usages: definitions are
/// collected now, and the texts kept to count usages once every token is known.
fn gather(root: &Path, files: &[std::path::PathBuf]) -> (Found, Vec<(String, String, String)>) {
    let mut found = Found::default();
    let mut texts: Vec<(String, String, String)> = Vec::new();
    for path in files {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let relative = path.strip_prefix(root).map_or_default(|relative| {
            relative
                .iter()
                .filter_map(|part| part.to_str())
                .collect::<Vec<_>>()
                .join("/")
        });
        if name == "package.json" {
            found.tailwind |=
                std::fs::read_to_string(path).is_ok_and(|text| text.contains("\"tailwindcss\""));
            continue;
        }
        let config = name.starts_with("tailwind.config.");
        let wanted = STYLESHEETS.contains(&extension.as_str())
            || COMPONENT_FILES.contains(&extension.as_str())
            || SCRIPTS.contains(&extension.as_str());
        if !wanted || (skipped(&relative, name) && !config) {
            continue;
        }
        if std::fs::metadata(path).is_ok_and(|meta| meta.len() > MOST_BYTES) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        if config {
            found.tailwind = true;
            read_config(&text, &relative, &mut found);
            continue;
        }
        if STYLESHEETS.contains(&extension.as_str()) {
            if text.contains("@import \"tailwindcss\"")
                || text.contains("@import 'tailwindcss'")
                || text.contains("@tailwind ")
            {
                found.tailwind = true;
            }
            define(&declarations(&text), &relative, &mut found);
        } else if COMPONENT_FILES.contains(&extension.as_str()) {
            define(&declarations(&style_blocks(&text)), &relative, &mut found);
        }
        texts.push((relative, extension, text));
    }
    (found, texts)
}

/// Files whose values aren't the app's own: tests, stories, MergeTray's
/// examples, type declarations, minified builds, and tool configs.
fn skipped(relative: &str, name: &str) -> bool {
    [
        ".test.",
        ".spec.",
        ".stories.",
        ".design.",
        ".d.ts",
        ".min.",
        ".config.",
    ]
    .iter()
    .any(|part| name.contains(part))
        || relative.split('/').any(|folder| {
            matches!(
                folder,
                "__tests__" | "__mocks__" | "test" | "tests" | "e2e" | "fixtures"
            )
        })
}

fn modes_of(tokens: &[Token]) -> Modes {
    let colours = || {
        tokens
            .iter()
            .filter(|token| token.category == TokenCategory::Colour)
    };
    let light = colours().any(|token| token.light.is_some());
    let dark = colours().any(|token| token.dark.is_some());
    match (light, dark) {
        (true, true) => Modes::Both,
        (true, false) => Modes::Light,
        (false, true) => Modes::Dark,
        (false, false) => Modes::None,
    }
}

/// The category of a Tailwind v4 theme variable, by its namespace.
fn namespace(name: &str) -> Option<(TokenCategory, Option<TypeKind>)> {
    let rest = name.strip_prefix("--")?;
    // `--text-sm--line-height` and friends belong to the token before them.
    if rest.contains("--") || rest.ends_with("-*") || rest.contains('*') {
        return None;
    }
    let typography = |kind| Some((TokenCategory::Typography, Some(kind)));
    if rest.starts_with("color-") {
        Some((TokenCategory::Colour, None))
    } else if rest.starts_with("font-weight-") {
        typography(TypeKind::Weight)
    } else if rest.starts_with("font-") {
        typography(TypeKind::Family)
    } else if rest.starts_with("text-") {
        typography(TypeKind::Size)
    } else if rest.starts_with("leading-") {
        typography(TypeKind::Leading)
    } else if rest.starts_with("tracking-") {
        typography(TypeKind::Tracking)
    } else if rest == "spacing" || rest.starts_with("spacing-") {
        Some((TokenCategory::Spacing, None))
    } else if rest == "radius" || rest.starts_with("radius-") {
        Some((TokenCategory::Radius, None))
    } else if rest.starts_with("shadow-") {
        Some((TokenCategory::Shadow, None))
    } else {
        None
    }
}

/// The category of a plain CSS variable, by its value and then its name.
fn variable_category(name: &str, value: &str) -> Option<(TokenCategory, Option<TypeKind>)> {
    if let Some(found) = namespace(name) {
        return Some(found);
    }
    let lower = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    let typography = |kind| Some((TokenCategory::Typography, Some(kind)));
    if has(&["shadow", "elevation"]) {
        return Some((TokenCategory::Shadow, None));
    }
    if parse_colour(value).is_some() || parse_hsl_channels(value).is_some() {
        return Some((TokenCategory::Colour, None));
    }
    if has(&["radius", "rounded"]) {
        Some((TokenCategory::Radius, None))
    } else if has(&["weight"]) {
        typography(TypeKind::Weight)
    } else if has(&["line-height", "leading"]) {
        typography(TypeKind::Leading)
    } else if has(&["letter-spacing", "tracking"]) {
        typography(TypeKind::Tracking)
    } else if has(&["font-size", "text-size", "fs-", "type-size"]) {
        typography(TypeKind::Size)
    } else if has(&["font", "family", "typeface"]) {
        typography(TypeKind::Family)
    } else if has(&["space", "spacing", "gap", "gutter"]) && length_px(value).is_some() {
        Some((TokenCategory::Spacing, None))
    } else {
        None
    }
}

/// Collects the theme variables and the root variables a stylesheet defines.
fn define(declarations: &[Declaration], file: &str, found: &mut Found) {
    for declaration in declarations {
        let name = &declaration.property;
        if !name.starts_with("--") || declaration.value.is_empty() {
            continue;
        }
        if declaration.in_theme() {
            if declaration.value == "initial" {
                continue;
            }
            if let Some((category, kind)) = namespace(name) {
                found.defined.push(Defined {
                    name: name.clone(),
                    category,
                    kind,
                    value: declaration.value.clone(),
                    file: file.to_owned(),
                    line: declaration.line,
                    source: TokenSourceKind::TailwindTheme,
                    inline: declaration.in_inline_theme(),
                });
            }
            // `@theme inline` and `@theme` both make a variable too.
            if !declaration.in_inline_theme() {
                define_variable(found, name, declaration, file);
            }
            continue;
        }
        if declaration.in_root() {
            define_variable(found, name, declaration, file);
        }
    }
}

fn define_variable(found: &mut Found, name: &str, declaration: &Declaration, file: &str) {
    if !found.variables.contains_key(name) {
        found.variable_order.push(name.to_owned());
    }
    let variable = found.variables.entry(name.to_owned()).or_default();
    let slot = if declaration.in_dark() {
        &mut variable.dark
    } else {
        &mut variable.light
    };
    if slot.is_none() {
        *slot = Some((declaration.value.clone(), file.to_owned(), declaration.line));
    }
}

/// The config keys under `theme` that hold tokens, and their category.
const CONFIG_KEYS: &[(&str, TokenCategory, Option<TypeKind>)] = &[
    ("colors", TokenCategory::Colour, None),
    (
        "fontFamily",
        TokenCategory::Typography,
        Some(TypeKind::Family),
    ),
    ("fontSize", TokenCategory::Typography, Some(TypeKind::Size)),
    (
        "fontWeight",
        TokenCategory::Typography,
        Some(TypeKind::Weight),
    ),
    (
        "lineHeight",
        TokenCategory::Typography,
        Some(TypeKind::Leading),
    ),
    (
        "letterSpacing",
        TokenCategory::Typography,
        Some(TypeKind::Tracking),
    ),
    ("spacing", TokenCategory::Spacing, None),
    ("borderRadius", TokenCategory::Radius, None),
    ("boxShadow", TokenCategory::Shadow, None),
];

fn read_config(text: &str, file: &str, found: &mut Found) {
    let Some((theme, line)) = config::theme_of(text) else {
        return;
    };
    if !matches!(theme, config::Value::Object(_)) {
        found.unread.push(Unread {
            file: file.to_owned(),
            line,
            key: "theme".to_owned(),
        });
        return;
    }
    let mut scopes = vec![("theme".to_owned(), &theme)];
    if let Some(extend) = theme.get("extend") {
        if matches!(extend.value, config::Value::Object(_)) {
            scopes.push(("theme.extend".to_owned(), &extend.value));
        } else {
            found.unread.push(Unread {
                file: file.to_owned(),
                line: extend.line,
                key: "theme.extend".to_owned(),
            });
        }
    }
    for (scope, value) in scopes {
        for (key, category, kind) in CONFIG_KEYS {
            let Some(entry) = value.get(key) else {
                continue;
            };
            let path = format!("{scope}.{key}");
            config_tokens(
                &entry.value,
                entry.line,
                "",
                &path,
                *category,
                *kind,
                file,
                found,
            );
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one walk down a config object, by name and path"
)]
fn config_tokens(
    value: &config::Value,
    line: u32,
    name: &str,
    path: &str,
    category: TokenCategory,
    kind: Option<TypeKind>,
    file: &str,
    found: &mut Found,
) {
    let mut add = |value: String| {
        if !name.is_empty() {
            found.defined.push(Defined {
                name: name.to_owned(),
                category,
                kind,
                value,
                file: file.to_owned(),
                line,
                source: TokenSourceKind::TailwindConfig,
                // A config key isn't a variable a dark mode could set.
                inline: true,
            });
        }
    };
    match value {
        config::Value::Text(text) | config::Value::Number(text) => add(text.clone()),
        // `fontFamily: ["Inter", "sans-serif"]`, `fontSize: ["48px", { lineHeight }]`.
        config::Value::List(items) => {
            let texts: Vec<&str> = items
                .iter()
                .filter_map(|item| match item {
                    config::Value::Text(text) | config::Value::Number(text) => Some(text.as_str()),
                    config::Value::Object(_) | config::Value::List(_) | config::Value::Computed => {
                        None
                    }
                })
                .collect();
            if kind == Some(TypeKind::Family) {
                let first_list = items.iter().find_map(|item| match item {
                    config::Value::List(inner) => Some(inner),
                    config::Value::Text(_)
                    | config::Value::Number(_)
                    | config::Value::Object(_)
                    | config::Value::Computed => None,
                });
                if texts.is_empty() {
                    if let Some(inner) = first_list {
                        config_tokens(
                            &config::Value::List(inner.clone()),
                            line,
                            name,
                            path,
                            category,
                            kind,
                            file,
                            found,
                        );
                    }
                } else {
                    add(texts.join(", "));
                }
            } else if let Some(first) = texts.first() {
                add((*first).to_owned());
            }
        }
        config::Value::Object(entries) => {
            for entry in entries {
                let entry_path = format!("{path}.{}", entry.key);
                if entry.value == config::Value::Computed {
                    found.unread.push(Unread {
                        file: file.to_owned(),
                        line: entry.line,
                        key: entry_path,
                    });
                    continue;
                }
                let entry_name = match (name.is_empty(), entry.key.as_str()) {
                    (true, key) => key.to_owned(),
                    (false, "DEFAULT") => name.to_owned(),
                    (false, key) => format!("{name}-{key}"),
                };
                config_tokens(
                    &entry.value,
                    entry.line,
                    &entry_name,
                    &entry_path,
                    category,
                    kind,
                    file,
                    found,
                );
            }
        }
        config::Value::Computed => found.unread.push(Unread {
            file: file.to_owned(),
            line,
            key: path.to_owned(),
        }),
    }
}

/// A value with every `var(--x)` replaced by the variable's value in that
/// mode (dark falling back to light), and the variables it read.
fn follow(
    value: &str,
    dark: bool,
    variables: &HashMap<String, Variable>,
    read: &mut Vec<String>,
    depth: u32,
) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("var(") {
        out.push_str(rest.get(..start).unwrap_or_default());
        let call = rest.get(start..).unwrap_or_default();
        let Some(close) = colour::matching_paren(call.get(3..).unwrap_or_default()) else {
            out.push_str(call);
            return out;
        };
        let inner = call.get(4..close.saturating_add(3)).unwrap_or_default();
        let (name, fallback) = inner
            .split_once(',')
            .map_or((inner.trim(), None), |(name, fallback)| {
                (name.trim(), Some(fallback.trim()))
            });
        let defined = variables.get(name).and_then(|variable| {
            let chosen = if dark {
                variable.dark.as_ref().or(variable.light.as_ref())
            } else {
                variable.light.as_ref()
            };
            chosen.map(|(value, _, _)| value.clone())
        });
        match (defined, fallback) {
            (Some(found), _) if depth < 8 => {
                read.push(name.to_owned());
                out.push_str(&follow(
                    &found,
                    dark,
                    variables,
                    read,
                    depth.saturating_add(1),
                ));
            }
            (_, Some(fallback)) => out.push_str(fallback),
            _ => out.push_str(call.get(..close.saturating_add(4)).unwrap_or_default()),
        }
        rest = call.get(close.saturating_add(4)..).unwrap_or_default();
    }
    out.push_str(rest);
    // shadcn's older variables hold HSL channels on their own.
    if out != value
        && parse_colour(&out).is_none()
        && parse_hsl_channels(&out).is_some()
        && !out.contains('(')
    {
        return format!("hsl({out})");
    }
    out
}

/// The tokens with their values followed through variables, and which
/// variables back another token (and so aren't tokens of their own).
fn resolve_tokens(found: &Found) -> (Vec<Token>, HashMap<String, String>) {
    let mut tokens: Vec<Token> = Vec::new();
    let mut backing: HashMap<String, String> = HashMap::new();
    for defined in &found.defined {
        if tokens
            .iter()
            .any(|token| token.name == defined.name && token.category == defined.category)
        {
            continue;
        }
        let mut read = Vec::new();
        let light = follow(&defined.value, false, &found.variables, &mut read, 0);
        // A dark-mode rule can set the theme's own variable (`.dark {
        // --color-x: … }`); that's its dark value.
        let overridden = (!defined.inline)
            .then(|| found.variables.get(&defined.name))
            .flatten()
            .and_then(|variable| variable.dark.as_ref())
            .map(|(value, _, _)| value.as_str());
        let dark = follow(
            overridden.unwrap_or(&defined.value),
            true,
            &found.variables,
            &mut read,
            0,
        );
        for variable in read {
            if variable != defined.name {
                let _first = backing
                    .entry(variable)
                    .or_insert_with(|| defined.name.clone());
            }
        }
        tokens.push(Token {
            name: defined.name.clone(),
            category: defined.category,
            kind: defined.kind,
            dark: (dark != light).then_some(dark),
            light: Some(light),
            file: defined.file.clone(),
            line: defined.line,
            source: defined.source,
            count: 0,
        });
    }
    for name in &found.variable_order {
        if backing.contains_key(name) || tokens.iter().any(|token| &token.name == name) {
            continue;
        }
        let Some(variable) = found.variables.get(name) else {
            continue;
        };
        let Some((value, file, line)) = variable.light.as_ref().or(variable.dark.as_ref()) else {
            continue;
        };
        let mut read = Vec::new();
        let light = variable.light.as_ref().map(|(value, _, _)| {
            channels_as_hsl(&follow(value, false, &found.variables, &mut read, 0))
        });
        let dark = variable.dark.as_ref().map(|(value, _, _)| {
            channels_as_hsl(&follow(value, true, &found.variables, &mut read, 0))
        });
        let Some((category, kind)) =
            variable_category(name, &follow(value, false, &found.variables, &mut read, 0))
        else {
            continue;
        };
        tokens.push(Token {
            name: name.clone(),
            category,
            kind,
            dark: dark.filter(|dark| Some(dark) != light.as_ref()),
            light,
            file: file.clone(),
            line: *line,
            source: TokenSourceKind::CssVariables,
            count: 0,
        });
    }
    (tokens, backing)
}

/// shadcn's `210 40% 98%` as the colour it is.
fn channels_as_hsl(value: &str) -> String {
    if parse_colour(value).is_none() && parse_hsl_channels(value).is_some() {
        format!("hsl({value})")
    } else {
        value.to_owned()
    }
}

/// Usages as they're counted, in the order first seen.
#[derive(Default)]
struct Tally {
    usages: Vec<Usage>,
    index: HashMap<String, usize>,
}

/// One value used once.
struct Seen<'a> {
    id: String,
    category: TokenCategory,
    kind: Option<TypeKind>,
    value: String,
    raw: &'a str,
    amount: Option<f64>,
    unit: &'a str,
    status: UsageStatus,
    role: Role,
    file: &'a str,
    line: u32,
    dark: bool,
}

impl Tally {
    fn count_of(&self, id: &str) -> u32 {
        self.index
            .get(id)
            .and_then(|at| self.usages.get(*at))
            .map_or(0, |usage| usage.count)
    }

    fn add(&mut self, seen: Seen<'_>) {
        let place = Place {
            file: seen.file.to_owned(),
            line: seen.line,
        };
        if let Some(usage) = self
            .index
            .get(&seen.id)
            .and_then(|at| self.usages.get_mut(*at))
        {
            usage.count = usage.count.saturating_add(1);
            usage.dark &= seen.dark;
            if usage.places.len() < MOST_PLACES {
                usage.places.push(place);
            }
            match usage.roles.iter_mut().find(|each| each.role == seen.role) {
                Some(each) => each.count = each.count.saturating_add(1),
                None => usage.roles.push(RoleCount {
                    role: seen.role,
                    count: 1,
                }),
            }
            return;
        }
        let oklch =
            if seen.category == TokenCategory::Colour && seen.status == UsageStatus::HardCoded {
                parse_colour(&seen.value).map(|colour| colour.oklch())
            } else {
                None
            };
        let _previous = self.index.insert(seen.id.clone(), self.usages.len());
        self.usages.push(Usage {
            id: seen.id,
            category: seen.category,
            kind: seen.kind,
            value: seen.value,
            raw: seen.raw.to_owned(),
            amount: seen.amount,
            unit: seen.unit.to_owned(),
            oklch,
            mirrored: None,
            roles: vec![RoleCount {
                role: seen.role,
                count: 1,
            }],
            count: 1,
            places: vec![place],
            status: seen.status,
            dark: seen.dark,
        });
    }
}

/// What a CSS property sets, for tokens.
#[derive(Clone, Copy)]
enum Sets {
    Colour(Role),
    Type(TypeKind),
    Spacing,
    Radius,
    Shadow,
}

fn sets(property: &str) -> Option<Sets> {
    Some(match property {
        "color" | "text-decoration-color" | "caret-color" | "column-rule-color" => {
            Sets::Colour(Role::Text)
        }
        "background" | "background-color" => Sets::Colour(Role::Background),
        "fill" | "stroke" | "stop-color" => Sets::Colour(Role::Fill),
        "accent-color" => Sets::Colour(Role::Other),
        "font-family" => Sets::Type(TypeKind::Family),
        "font-size" => Sets::Type(TypeKind::Size),
        "font-weight" => Sets::Type(TypeKind::Weight),
        "line-height" => Sets::Type(TypeKind::Leading),
        "letter-spacing" => Sets::Type(TypeKind::Tracking),
        "box-shadow" => Sets::Shadow,
        "gap" | "row-gap" | "column-gap" | "grid-gap" => Sets::Spacing,
        _ if property.contains("radius") => Sets::Radius,
        _ if property.starts_with("margin") || property.starts_with("padding") => Sets::Spacing,
        _ if property.starts_with("border") || property.starts_with("outline") => {
            if property.ends_with("width")
                || property.ends_with("style")
                || property.contains("image")
                || property.contains("collapse")
                || property.ends_with("spacing")
                || property.ends_with("offset")
            {
                return None;
            }
            Sets::Colour(Role::Border)
        }
        _ => return None,
    })
}

/// A literal, normalised: its id, value, amount and unit.
struct Literal {
    id: String,
    value: String,
    amount: Option<f64>,
    unit: &'static str,
}

fn literal(
    category: TokenCategory,
    kind: Option<TypeKind>,
    value: String,
    amount: Option<f64>,
    unit: &'static str,
) -> Literal {
    let id = match kind {
        Some(kind) => format!("{}:{}:{value}", category.id(), kind.id()),
        None => format!("{}:{value}", category.id()),
    };
    Literal {
        id,
        value,
        amount,
        unit,
    }
}

fn px_literal(category: TokenCategory, kind: Option<TypeKind>, px: f64) -> Literal {
    literal(category, kind, format!("{}px", number(px)), Some(px), "px")
}

/// The literal values a property's value has: several for `padding: 8px 13px`.
fn literals(sets: Sets, value: &str) -> Vec<Literal> {
    let keyword = |value: &str| {
        matches!(
            value.to_ascii_lowercase().as_str(),
            "inherit"
                | "initial"
                | "unset"
                | "revert"
                | "none"
                | "normal"
                | "auto"
                | "0"
                | "currentcolor"
                | "transparent"
        )
    };
    match sets {
        Sets::Colour(_) => colours_in(value)
            .into_iter()
            .filter_map(|written| {
                let hex = parse_colour(&written)?.hex();
                Some(literal(TokenCategory::Colour, None, hex, None, ""))
            })
            .collect(),
        Sets::Spacing | Sets::Radius => {
            let category = if matches!(sets, Sets::Spacing) {
                TokenCategory::Spacing
            } else {
                TokenCategory::Radius
            };
            value
                .split_whitespace()
                .filter(|part| !keyword(part) && *part != "/")
                .filter_map(|part| {
                    if let Some(percent) = part
                        .strip_suffix('%')
                        .filter(|_| category == TokenCategory::Radius)
                    {
                        let amount: f64 = percent.parse().ok()?;
                        return Some(literal(
                            category,
                            None,
                            format!("{}%", number(amount)),
                            Some(amount),
                            "%",
                        ));
                    }
                    let px = length_px(part.trim_start_matches('-'))?;
                    (px > 0.0).then(|| px_literal(category, None, px))
                })
                .collect()
        }
        Sets::Shadow => {
            if keyword(value) || value.is_empty() {
                Vec::new()
            } else {
                vec![literal(
                    TokenCategory::Shadow,
                    None,
                    collapse(value),
                    None,
                    "",
                )]
            }
        }
        Sets::Type(kind) => type_literal(kind, value).into_iter().collect(),
    }
}

fn type_literal(kind: TypeKind, value: &str) -> Option<Literal> {
    let value = value.trim();
    let category = TokenCategory::Typography;
    if value.is_empty() || matches!(value, "inherit" | "initial" | "unset" | "revert") {
        return None;
    }
    match kind {
        TypeKind::Family => Some(literal(category, Some(kind), collapse(value), None, "")),
        TypeKind::Size => length_px(value)
            .filter(|px| *px > 0.0)
            .map(|px| px_literal(category, Some(kind), px)),
        TypeKind::Weight => {
            let weight = match value {
                "normal" => 400.0,
                "bold" => 700.0,
                _ => value.parse::<f64>().ok()?,
            };
            Some(literal(
                category,
                Some(kind),
                number(weight),
                Some(weight),
                "",
            ))
        }
        TypeKind::Leading => {
            if let Ok(plain) = value.parse::<f64>() {
                return Some(literal(
                    category,
                    Some(kind),
                    number(plain),
                    Some(plain),
                    "",
                ));
            }
            length_px(value)
                .filter(|px| *px > 0.0)
                .map(|px| px_literal(category, Some(kind), px))
        }
        TypeKind::Tracking => {
            if let Some(em) = value
                .strip_suffix("em")
                .and_then(|em| em.parse::<f64>().ok())
            {
                return (em.abs() > 0.0).then(|| {
                    literal(
                        category,
                        Some(kind),
                        format!("{}em", number(em)),
                        Some(em),
                        "em",
                    )
                });
            }
            length_px(value)
                .filter(|px| px.abs() > 0.0)
                .map(|px| px_literal(category, Some(kind), px))
        }
    }
}

/// What usages are read against: the tokens, and which variable backs which.
struct Reading<'a> {
    tokens: &'a [Token],
    backing: &'a HashMap<String, String>,
    tailwind: bool,
}

impl Reading<'_> {
    /// The project's own token a class names, in a category: `primary` for
    /// colour is `--color-primary` (v4) or `primary` (a v3 config).
    fn theme_token(
        &self,
        category: TokenCategory,
        kind: Option<TypeKind>,
        rest: &str,
    ) -> Option<&Token> {
        let v4 = match (category, kind) {
            (TokenCategory::Colour, _) => format!("--color-{rest}"),
            (TokenCategory::Spacing, _) => format!("--spacing-{rest}"),
            (TokenCategory::Radius, _) => format!("--radius-{rest}"),
            (TokenCategory::Shadow, _) => format!("--shadow-{rest}"),
            (TokenCategory::Typography, Some(TypeKind::Size)) => format!("--text-{rest}"),
            (TokenCategory::Typography, Some(TypeKind::Weight)) => format!("--font-weight-{rest}"),
            (TokenCategory::Typography, Some(TypeKind::Family)) => format!("--font-{rest}"),
            (TokenCategory::Typography, Some(TypeKind::Leading)) => format!("--leading-{rest}"),
            (TokenCategory::Typography, Some(TypeKind::Tracking)) => format!("--tracking-{rest}"),
            (TokenCategory::Typography, None) => return None,
        };
        let rest = if rest == "DEFAULT" { "" } else { rest };
        self.tokens.iter().find(|token| {
            token.category == category
                && (token.kind == kind || category != TokenCategory::Typography)
                && (token.name == v4
                    || (token.source == TokenSourceKind::TailwindConfig && token.name == rest)
                    || (rest.is_empty() && token.name == format!("--{}", category.id())))
        })
    }

    /// The token a `var(--x)` uses, if `--x` is one or backs one.
    fn variable_token(&self, name: &str) -> Option<&Token> {
        let name = self.backing.get(name).map_or(name, String::as_str);
        self.tokens.iter().find(|token| token.name == name)
    }

    fn stylesheet(&self, declarations: &[Declaration], file: &str, tally: &mut Tally) {
        for declaration in declarations {
            if declaration.property == "@apply" {
                if self.tailwind {
                    for word in declaration.value.split_whitespace() {
                        self.class(word, file, declaration.line, tally);
                    }
                }
                continue;
            }
            if declaration.property.starts_with("--") || declaration.property.starts_with('@') {
                continue;
            }
            self.declaration(
                &declaration.property,
                &declaration.value,
                file,
                declaration.line,
                declaration.in_dark(),
                tally,
            );
        }
    }

    fn declaration(
        &self,
        property: &str,
        value: &str,
        file: &str,
        line: u32,
        dark: bool,
        tally: &mut Tally,
    ) {
        let Some(sets) = sets(property) else {
            return;
        };
        let role = match sets {
            Sets::Colour(role) => role,
            Sets::Type(_) | Sets::Spacing | Sets::Radius | Sets::Shadow => Role::Other,
        };
        if value.contains("var(--") {
            let mut rest = value;
            while let Some(start) = rest.find("var(--") {
                let after = rest.get(start.saturating_add(4)..).unwrap_or_default();
                let end = after.find([')', ',', ' ']).unwrap_or(after.len());
                let name = after.get(..end).unwrap_or_default();
                if let Some(token) = self.variable_token(name) {
                    tally.add(Seen {
                        id: format!("token:{}", token.name),
                        category: token.category,
                        kind: token.kind,
                        value: token.name.clone(),
                        raw: value,
                        amount: None,
                        unit: "",
                        status: UsageStatus::Tokenised {
                            token: token.name.clone(),
                        },
                        role,
                        file,
                        line,
                        dark,
                    });
                }
                rest = after.get(end..).unwrap_or_default();
            }
            return;
        }
        let raws = match sets {
            Sets::Colour(_) => colours_in(value),
            Sets::Spacing | Sets::Radius => value.split_whitespace().map(str::to_owned).collect(),
            Sets::Type(_) | Sets::Shadow => vec![value.to_owned()],
        };
        let found = literals(sets, value);
        for (at, literal) in found.into_iter().enumerate() {
            let category = match sets {
                Sets::Colour(_) => TokenCategory::Colour,
                Sets::Type(_) => TokenCategory::Typography,
                Sets::Spacing => TokenCategory::Spacing,
                Sets::Radius => TokenCategory::Radius,
                Sets::Shadow => TokenCategory::Shadow,
            };
            let kind = match sets {
                Sets::Type(kind) => Some(kind),
                Sets::Colour(_) | Sets::Spacing | Sets::Radius | Sets::Shadow => None,
            };
            let raw = match sets {
                Sets::Colour(_) => raws.get(at).map_or(value, String::as_str),
                Sets::Type(_) | Sets::Spacing | Sets::Radius | Sets::Shadow => value,
            };
            tally.add(Seen {
                id: literal.id,
                category,
                kind,
                value: literal.value,
                raw,
                amount: literal.amount,
                unit: literal.unit,
                status: UsageStatus::HardCoded,
                role,
                file,
                line,
                dark,
            });
        }
    }

    fn class(&self, word: &str, file: &str, line: u32, tally: &mut Tally) {
        let theme = |category: TokenCategory, kind: Option<TypeKind>, rest: &str| {
            self.theme_token(category, kind, rest).is_some()
        };
        let Some(used) = read_class(word, &theme) else {
            return;
        };
        match used.value {
            ClassValue::Named(rest) => {
                let (name, amount) =
                    if let Some(token) = self.theme_token(used.category, used.kind, &rest) {
                        let amount = token.light.as_deref().and_then(length_px);
                        (token.name.clone(), amount)
                    } else if let Some(found) = default_token(used.category, used.kind, &rest) {
                        found
                    } else {
                        return;
                    };
                let unit = if amount.is_some() && matches!(used.kind, None | Some(TypeKind::Size)) {
                    "px"
                } else {
                    ""
                };
                tally.add(Seen {
                    id: format!("token:{name}"),
                    category: used.category,
                    kind: used.kind,
                    value: name.clone(),
                    raw: word,
                    amount,
                    unit,
                    status: UsageStatus::Tokenised { token: name },
                    role: used.role,
                    file,
                    line,
                    dark: used.dark,
                });
            }
            ClassValue::Arbitrary(value) => {
                let found = match (used.category, used.kind) {
                    (TokenCategory::Colour, _) => parse_colour(&value)
                        .map(|colour| literal(TokenCategory::Colour, None, colour.hex(), None, "")),
                    (TokenCategory::Spacing | TokenCategory::Radius, _) => length_px(&value)
                        .filter(|px| *px > 0.0)
                        .map(|px| px_literal(used.category, None, px)),
                    (TokenCategory::Shadow, _) => Some(literal(
                        TokenCategory::Shadow,
                        None,
                        collapse(&value),
                        None,
                        "",
                    )),
                    (TokenCategory::Typography, Some(kind)) => type_literal(kind, &value),
                    (TokenCategory::Typography, None) => None,
                };
                let Some(found) = found else {
                    return;
                };
                tally.add(Seen {
                    id: found.id,
                    category: used.category,
                    kind: used.kind,
                    value: found.value,
                    raw: &value,
                    amount: found.amount,
                    unit: found.unit,
                    status: UsageStatus::HardCoded,
                    role: used.role,
                    file,
                    line,
                    dark: used.dark,
                });
            }
        }
    }

    /// Class strings and inline styles in a component or page.
    fn markup(&self, text: &str, file: &str, tally: &mut Tally) {
        for literal in string_literals(text) {
            if literal.style {
                for part in literal.text.split(';') {
                    if let Some((property, value)) = part.split_once(':') {
                        self.declaration(
                            &property.trim().to_ascii_lowercase(),
                            value.trim(),
                            file,
                            literal.line,
                            false,
                            tally,
                        );
                    }
                }
            } else if self.tailwind {
                let mut line = literal.line;
                for piece in literal.text.split_inclusive('\n') {
                    for word in piece.split_whitespace() {
                        self.class(word, file, line, tally);
                    }
                    line = line.saturating_add(1);
                }
            }
        }
        for (property, value, line) in inline_styles(text) {
            self.declaration(&property, &value, file, line, false, tally);
        }
    }
}

/// A string literal in a script or template.
struct StringLiteral {
    text: String,
    line: u32,
    /// It's an HTML `style` attribute.
    style: bool,
}

fn string_literals(text: &str) -> Vec<StringLiteral> {
    let mut found = Vec::new();
    let mut chars = text.char_indices().peekable();
    let mut line = 1_u32;
    let mut previous = '\n';
    while let Some((at, c)) = chars.next() {
        if c == '\n' {
            line = line.saturating_add(1);
        }
        // Comments, outside strings.
        if c == '/' && chars.peek().is_some_and(|(_, next)| *next == '/') && previous != ':' {
            for (_, inner) in chars.by_ref() {
                if inner == '\n' {
                    line = line.saturating_add(1);
                    break;
                }
            }
            previous = '\n';
            continue;
        }
        if c == '/' && chars.peek().is_some_and(|(_, next)| *next == '*') {
            let mut last = ' ';
            for (_, inner) in chars.by_ref() {
                if inner == '\n' {
                    line = line.saturating_add(1);
                }
                if last == '*' && inner == '/' {
                    break;
                }
                last = inner;
            }
            previous = ' ';
            continue;
        }
        if !matches!(c, '"' | '\'' | '`') {
            previous = c;
            continue;
        }
        let start_line = line;
        let mut content = String::new();
        let mut closed = false;
        while let Some((_, inner)) = chars.next() {
            if inner == '\\' {
                if let Some((_, escaped)) = chars.next() {
                    content.push(escaped);
                }
                continue;
            }
            if inner == c {
                closed = true;
                break;
            }
            if inner == '\n' {
                line = line.saturating_add(1);
                if c != '`' {
                    break;
                }
            }
            content.push(inner);
        }
        previous = c;
        if !closed {
            continue;
        }
        let before = text.get(..at).unwrap_or_default().trim_end();
        let style = before.ends_with("style=");
        found.push(StringLiteral {
            text: content,
            line: start_line,
            style,
        });
    }
    found
}

/// The declarations in JSX `style={{ … }}` objects, as CSS properties and values.
fn inline_styles(text: &str) -> Vec<(String, String, u32)> {
    let mut found = Vec::new();
    let mut from = 0_usize;
    while let Some(start) = text.get(from..).and_then(|rest| rest.find("style={{")) {
        let open = from.saturating_add(start).saturating_add("style={{".len());
        let line = u32::try_from(text.get(..open).unwrap_or_default().matches('\n').count())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        let body = text.get(open..).unwrap_or_default();
        let mut depth = 0_u32;
        let mut quote: Option<char> = None;
        let mut end = body.len();
        let mut parts: Vec<(usize, usize)> = Vec::new();
        let mut part_start = 0_usize;
        for (at, c) in body.char_indices() {
            if let Some(open_quote) = quote {
                if c == open_quote {
                    quote = None;
                }
                continue;
            }
            match c {
                '"' | '\'' | '`' => quote = Some(c),
                '{' | '(' | '[' => depth = depth.saturating_add(1),
                '}' if depth == 0 => {
                    end = at;
                    break;
                }
                '}' | ')' | ']' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    parts.push((part_start, at));
                    part_start = at.saturating_add(1);
                }
                _ => {}
            }
        }
        parts.push((part_start, end));
        for (part_start, part_end) in parts {
            let part = body.get(part_start..part_end).unwrap_or_default();
            let part_line = line.saturating_add(
                u32::try_from(
                    body.get(..part_start)
                        .unwrap_or_default()
                        .matches('\n')
                        .count(),
                )
                .unwrap_or(0),
            );
            let Some((key, value)) = part.split_once(':') else {
                continue;
            };
            let key = key.trim().trim_matches(|c| c == '"' || c == '\'');
            let property = kebab(key);
            let value = value.trim();
            let css = if let Some(text) = value
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .or_else(|| {
                    value
                        .strip_prefix('\'')
                        .and_then(|rest| rest.strip_suffix('\''))
                }) {
                text.to_owned()
            } else if let Ok(plain) = value.parse::<f64>() {
                let unitless = matches!(
                    property.as_str(),
                    "font-weight" | "line-height" | "opacity" | "z-index" | "flex"
                );
                if unitless || plain == 0.0 {
                    number(plain)
                } else {
                    format!("{}px", number(plain))
                }
            } else {
                continue;
            };
            found.push((property, css, part_line));
        }
        from = open.saturating_add(end);
    }
    found
}

/// `fontSize` as `font-size`.
fn kebab(key: &str) -> String {
    let mut out = String::with_capacity(key.len().saturating_add(4));
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod analyse_tests;
#[cfg(test)]
mod tests;
