//! Tailwind's own scales (v4's defaults), and reading a utility class: which
//! token category it's in, and whether it uses a token or an arbitrary value.

use super::{Role, TokenCategory, TypeKind};

/// The default palette's colour families, and their shades.
pub(crate) const FAMILIES: &[&str] = &[
    "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber", "yellow", "lime",
    "green", "emerald", "teal", "cyan", "sky", "blue", "indigo", "violet", "purple", "fuchsia",
    "pink", "rose",
];
pub(crate) const SHADES: &[&str] = &[
    "50", "100", "200", "300", "400", "500", "600", "700", "800", "900", "950",
];
/// Font sizes, in px.
pub(crate) const SIZES: &[(&str, f64)] = &[
    ("xs", 12.0),
    ("sm", 14.0),
    ("base", 16.0),
    ("lg", 18.0),
    ("xl", 20.0),
    ("2xl", 24.0),
    ("3xl", 30.0),
    ("4xl", 36.0),
    ("5xl", 48.0),
    ("6xl", 60.0),
    ("7xl", 72.0),
    ("8xl", 96.0),
    ("9xl", 128.0),
];
pub(crate) const WEIGHTS: &[(&str, f64)] = &[
    ("thin", 100.0),
    ("extralight", 200.0),
    ("light", 300.0),
    ("normal", 400.0),
    ("medium", 500.0),
    ("semibold", 600.0),
    ("bold", 700.0),
    ("extrabold", 800.0),
    ("black", 900.0),
];
pub(crate) const FAMILY_NAMES: &[&str] = &["sans", "serif", "mono"];
/// Line heights, unitless.
pub(crate) const LEADING: &[(&str, f64)] = &[
    ("none", 1.0),
    ("tight", 1.25),
    ("snug", 1.375),
    ("normal", 1.5),
    ("relaxed", 1.625),
    ("loose", 2.0),
];
/// Letter spacing, in em.
pub(crate) const TRACKING: &[(&str, f64)] = &[
    ("tighter", -0.05),
    ("tight", -0.025),
    ("normal", 0.0),
    ("wide", 0.025),
    ("wider", 0.05),
    ("widest", 0.1),
];
/// Radii, in px.
pub(crate) const RADII: &[(&str, f64)] = &[
    ("xs", 2.0),
    ("sm", 4.0),
    ("md", 6.0),
    ("lg", 8.0),
    ("xl", 12.0),
    ("2xl", 16.0),
    ("3xl", 24.0),
    ("4xl", 32.0),
];
pub(crate) const SHADOWS: &[&str] = &["2xs", "xs", "sm", "md", "lg", "xl", "2xl", "inner"];
/// The spacing scale's step, in px (`--spacing: 0.25rem`).
pub(crate) const SPACING_STEP: f64 = 4.0;

const SPACING_PREFIXES: &[&str] = &[
    "space-x", "space-y", "gap-x", "gap-y", "gap", "px", "py", "pt", "pr", "pb", "pl", "ps", "pe",
    "p", "mx", "my", "mt", "mr", "mb", "ml", "ms", "me", "m",
];
const RADIUS_SIDES: &[&str] = &[
    "tl", "tr", "br", "bl", "ss", "se", "es", "ee", "t", "r", "b", "l", "s", "e",
];
/// Colour utilities, and the role of the colour each sets.
const COLOUR_PREFIXES: &[(&str, Role)] = &[
    ("bg", Role::Background),
    ("from", Role::Background),
    ("via", Role::Background),
    ("to", Role::Background),
    ("text", Role::Text),
    ("decoration", Role::Text),
    ("caret", Role::Text),
    ("placeholder", Role::Text),
    ("accent", Role::Other),
    ("border-x", Role::Border),
    ("border-y", Role::Border),
    ("border-t", Role::Border),
    ("border-r", Role::Border),
    ("border-b", Role::Border),
    ("border-l", Role::Border),
    ("border-s", Role::Border),
    ("border-e", Role::Border),
    ("border", Role::Border),
    ("divide", Role::Border),
    ("outline", Role::Border),
    ("ring-offset", Role::Border),
    ("ring", Role::Border),
    ("fill", Role::Fill),
    ("stroke", Role::Fill),
    ("shadow", Role::Other),
];

/// What a class uses.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ClassValue {
    /// An arbitrary value: `p-[13px]` is `13px`.
    Arbitrary(String),
    /// A named one: `p-4` is `4`, `bg-slate-500` is `slate-500`.
    Named(String),
}

/// A class that sets a token category's value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClassUse {
    pub category: TokenCategory,
    pub kind: Option<TypeKind>,
    pub role: Role,
    pub value: ClassValue,
    /// Only under the `dark:` variant.
    pub dark: bool,
}

/// Splits `dark:hover:p-4` into its variants and the utility.
fn split_variants(word: &str) -> (Vec<&str>, &str) {
    let mut parts = Vec::new();
    let mut depth = 0_u32;
    let mut start = 0_usize;
    for (at, c) in word.char_indices() {
        match c {
            '[' | '(' => depth = depth.saturating_add(1),
            ']' | ')' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => {
                parts.push(word.get(start..at).unwrap_or_default());
                start = at.saturating_add(1);
            }
            _ => {}
        }
    }
    (parts, word.get(start..).unwrap_or_default())
}

/// Whether `rest` names a colour: `named` says which names the project's
/// theme has.
fn is_default_colour(rest: &str) -> bool {
    if matches!(rest, "black" | "white") {
        return true;
    }
    rest.rsplit_once('-')
        .is_some_and(|(family, shade)| FAMILIES.contains(&family) && SHADES.contains(&shade))
}

/// A step of the spacing scale (`4`, `0.5`, `px`), in px.
pub(crate) fn spacing_step(rest: &str) -> Option<f64> {
    if rest == "px" {
        return Some(1.0);
    }
    let number: f64 = rest.parse().ok()?;
    (number >= 0.0 && (number * 4.0).fract().abs() < 1e-9).then_some(number * SPACING_STEP)
}

/// Reads one class. `theme` says whether a name is one of the project's own
/// tokens in a category (`primary` for colour); without Tailwind defaults, an
/// unknown name isn't a token use.
pub(crate) fn read_class(
    word: &str,
    theme: &dyn Fn(TokenCategory, Option<TypeKind>, &str) -> bool,
) -> Option<ClassUse> {
    let word = word.trim_matches(|c: char| c == ',' || c == ';' || c == '"' || c == '\'');
    let (variants, utility) = split_variants(word);
    let dark = variants.contains(&"dark");
    let utility = utility.trim_start_matches('!').trim_end_matches('!');
    let utility = utility.strip_prefix('-').unwrap_or(utility);
    if utility.is_empty() || utility.contains("://") {
        return None;
    }
    let found = if let Some(open) = utility.find("-[") {
        let prefix = utility.get(..open)?;
        let inner = utility.get(open.saturating_add(2)..)?.strip_suffix(']')?;
        arbitrary(prefix, &inner.replace('_', " "))
    } else {
        named(utility, theme)
    }?;
    Some(ClassUse { dark, ..found })
}

fn usage(
    category: TokenCategory,
    kind: Option<TypeKind>,
    role: Role,
    value: ClassValue,
) -> ClassUse {
    ClassUse {
        category,
        kind,
        role,
        value,
        dark: false,
    }
}

fn arbitrary(prefix: &str, inner: &str) -> Option<ClassUse> {
    // A type hint, as in `text-[color:var(--x)]` or `text-[length:13px]`.
    let (hint, value) = match inner.split_once(':') {
        Some((hint, value)) if !hint.contains(' ') && !hint.contains('(') => (Some(hint), value),
        _ => (None, inner),
    };
    let value = value.trim();
    if value.is_empty() || value.contains("var(") {
        return None;
    }
    let is_colour = hint == Some("color") || super::colour::parse_colour(value).is_some();
    let is_length = hint == Some("length") || super::length_px(value).is_some();
    let text = || ClassValue::Arbitrary(value.to_owned());
    if SPACING_PREFIXES.contains(&prefix) {
        return is_length.then(|| usage(TokenCategory::Spacing, None, Role::Other, text()));
    }
    if prefix == "rounded"
        || prefix
            .strip_prefix("rounded-")
            .is_some_and(|side| RADIUS_SIDES.contains(&side))
    {
        return Some(usage(TokenCategory::Radius, None, Role::Other, text()));
    }
    match prefix {
        "text" if is_colour => return Some(usage(TokenCategory::Colour, None, Role::Text, text())),
        "text" if is_length => {
            return Some(usage(
                TokenCategory::Typography,
                Some(TypeKind::Size),
                Role::Other,
                text(),
            ));
        }
        "shadow" if !is_colour => {
            return Some(usage(TokenCategory::Shadow, None, Role::Other, text()));
        }
        "font" => {
            let kind = if value.parse::<f64>().is_ok() {
                TypeKind::Weight
            } else {
                TypeKind::Family
            };
            return Some(usage(
                TokenCategory::Typography,
                Some(kind),
                Role::Other,
                text(),
            ));
        }
        "leading" => {
            return Some(usage(
                TokenCategory::Typography,
                Some(TypeKind::Leading),
                Role::Other,
                text(),
            ));
        }
        "tracking" => {
            return Some(usage(
                TokenCategory::Typography,
                Some(TypeKind::Tracking),
                Role::Other,
                text(),
            ));
        }
        _ => {}
    }
    let role = COLOUR_PREFIXES
        .iter()
        .find(|(known, _)| *known == prefix)
        .map(|(_, role)| *role)?;
    is_colour.then(|| usage(TokenCategory::Colour, None, role, text()))
}

fn named(
    utility: &str,
    theme: &dyn Fn(TokenCategory, Option<TypeKind>, &str) -> bool,
) -> Option<ClassUse> {
    let name = |rest: &str| ClassValue::Named(rest.to_owned());
    // Spacing: `p-4`, `gap-x-2`, `m-px`, or a theme step (`p-gutter`).
    for prefix in SPACING_PREFIXES {
        if let Some(rest) = utility
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('-'))
            && (spacing_step(rest).is_some() || theme(TokenCategory::Spacing, None, rest))
        {
            return Some(usage(TokenCategory::Spacing, None, Role::Other, name(rest)));
        }
    }
    // Radius: `rounded`, `rounded-lg`, `rounded-t-md`.
    if let Some(rest) = utility.strip_prefix("rounded") {
        let rest = rest.strip_prefix('-').unwrap_or(rest);
        let size = RADIUS_SIDES
            .iter()
            .find_map(|side| {
                rest.strip_prefix(side)
                    .filter(|after| after.is_empty() || after.starts_with('-'))
                    .map(|after| after.trim_start_matches('-'))
            })
            .unwrap_or(rest);
        if size.is_empty()
            || RADII.iter().any(|(known, _)| *known == size)
            || size == "full"
            || theme(TokenCategory::Radius, None, size)
        {
            let size = if size.is_empty() { "DEFAULT" } else { size };
            return (size != "none")
                .then(|| usage(TokenCategory::Radius, None, Role::Other, name(size)));
        }
        return None;
    }
    // Shadows: `shadow`, `shadow-md`, or a theme one.
    if utility == "shadow" {
        return Some(usage(
            TokenCategory::Shadow,
            None,
            Role::Other,
            name("DEFAULT"),
        ));
    }
    if let Some(rest) = utility.strip_prefix("shadow-")
        && (SHADOWS.contains(&rest) || theme(TokenCategory::Shadow, None, rest))
    {
        return Some(usage(TokenCategory::Shadow, None, Role::Other, name(rest)));
    }
    if let Some(found) = named_type(utility, theme) {
        return Some(found);
    }
    // Colours: `bg-slate-500/50`, `text-primary`, `border-border`.
    for (prefix, role) in COLOUR_PREFIXES {
        let Some(rest) = utility
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('-'))
        else {
            continue;
        };
        let rest = rest.split('/').next().unwrap_or(rest);
        if is_default_colour(rest) || theme(TokenCategory::Colour, None, rest) {
            return Some(usage(TokenCategory::Colour, None, *role, name(rest)));
        }
    }
    None
}

/// A type class: `text-sm`, `font-semibold`, `leading-tight`, or a theme one.
fn named_type(
    utility: &str,
    theme: &dyn Fn(TokenCategory, Option<TypeKind>, &str) -> bool,
) -> Option<ClassUse> {
    let name = |rest: &str| ClassValue::Named(rest.to_owned());
    if let Some(rest) = utility.strip_prefix("text-") {
        let rest = rest.split('/').next().unwrap_or(rest);
        if SIZES.iter().any(|(known, _)| *known == rest)
            || theme(TokenCategory::Typography, Some(TypeKind::Size), rest)
        {
            return Some(usage(
                TokenCategory::Typography,
                Some(TypeKind::Size),
                Role::Other,
                name(rest),
            ));
        }
    }
    if let Some(rest) = utility.strip_prefix("font-") {
        if WEIGHTS.iter().any(|(known, _)| *known == rest)
            || theme(TokenCategory::Typography, Some(TypeKind::Weight), rest)
        {
            return Some(usage(
                TokenCategory::Typography,
                Some(TypeKind::Weight),
                Role::Other,
                name(rest),
            ));
        }
        if FAMILY_NAMES.contains(&rest)
            || theme(TokenCategory::Typography, Some(TypeKind::Family), rest)
        {
            return Some(usage(
                TokenCategory::Typography,
                Some(TypeKind::Family),
                Role::Other,
                name(rest),
            ));
        }
        return None;
    }
    if let Some(rest) = utility.strip_prefix("leading-")
        && (LEADING.iter().any(|(known, _)| *known == rest)
            || spacing_step(rest).is_some()
            || theme(TokenCategory::Typography, Some(TypeKind::Leading), rest))
    {
        return Some(usage(
            TokenCategory::Typography,
            Some(TypeKind::Leading),
            Role::Other,
            name(rest),
        ));
    }
    if let Some(rest) = utility.strip_prefix("tracking-")
        && (TRACKING.iter().any(|(known, _)| *known == rest)
            || theme(TokenCategory::Typography, Some(TypeKind::Tracking), rest))
    {
        return Some(usage(
            TokenCategory::Typography,
            Some(TypeKind::Tracking),
            Role::Other,
            name(rest),
        ));
    }
    None
}

/// The token a named class uses, when it's one of Tailwind's own: its name
/// (`spacing-4`, `text-sm`, `slate-500`) and value in px, where it has one.
pub(crate) fn default_token(
    category: TokenCategory,
    kind: Option<TypeKind>,
    rest: &str,
) -> Option<(String, Option<f64>)> {
    match (category, kind) {
        (TokenCategory::Spacing, _) => {
            spacing_step(rest).map(|px| (format!("spacing-{rest}"), Some(px)))
        }
        (TokenCategory::Colour, _) => is_default_colour(rest).then(|| (rest.to_owned(), None)),
        (TokenCategory::Radius, _) => {
            if rest == "DEFAULT" {
                Some(("rounded".to_owned(), Some(4.0)))
            } else if rest == "full" {
                Some(("rounded-full".to_owned(), Some(9999.0)))
            } else {
                RADII
                    .iter()
                    .find(|(known, _)| *known == rest)
                    .map(|(known, px)| (format!("rounded-{known}"), Some(*px)))
            }
        }
        (TokenCategory::Shadow, _) => {
            if rest == "DEFAULT" {
                Some(("shadow".to_owned(), None))
            } else {
                SHADOWS
                    .contains(&rest)
                    .then(|| (format!("shadow-{rest}"), None))
            }
        }
        (TokenCategory::Typography, Some(TypeKind::Size)) => SIZES
            .iter()
            .find(|(known, _)| *known == rest)
            .map(|(known, px)| (format!("text-{known}"), Some(*px))),
        (TokenCategory::Typography, Some(TypeKind::Weight)) => WEIGHTS
            .iter()
            .find(|(known, _)| *known == rest)
            .map(|(known, weight)| (format!("font-{known}"), Some(*weight))),
        (TokenCategory::Typography, Some(TypeKind::Family)) => FAMILY_NAMES
            .contains(&rest)
            .then(|| (format!("font-{rest}"), None)),
        (TokenCategory::Typography, Some(TypeKind::Leading)) => LEADING
            .iter()
            .find(|(known, _)| *known == rest)
            .map(|(known, value)| (format!("leading-{known}"), Some(*value)))
            .or_else(|| spacing_step(rest).map(|px| (format!("leading-{rest}"), Some(px)))),
        (TokenCategory::Typography, Some(TypeKind::Tracking)) => TRACKING
            .iter()
            .find(|(known, _)| *known == rest)
            .map(|(known, value)| (format!("tracking-{known}"), Some(*value))),
        (TokenCategory::Typography, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(word: &str) -> Option<ClassUse> {
        read_class(word, &|category, _, rest| {
            category == TokenCategory::Colour && rest == "primary"
        })
    }

    #[test]
    fn classes_say_their_category_and_value() {
        let padding = read("md:p-[13px]").unwrap();
        assert_eq!(padding.category, TokenCategory::Spacing);
        assert_eq!(padding.value, ClassValue::Arbitrary("13px".to_owned()));
        let text = read("dark:hover:text-[#333]").unwrap();
        assert_eq!(
            (text.category, text.role, text.dark),
            (TokenCategory::Colour, Role::Text, true)
        );
        assert_eq!(read("text-[13px]").unwrap().kind, Some(TypeKind::Size));
        assert_eq!(
            read("shadow-[0_1px_2px_#000]").unwrap().value,
            ClassValue::Arbitrary("0 1px 2px #000".to_owned())
        );
        assert_eq!(
            read("bg-slate-500/50").unwrap().value,
            ClassValue::Named("slate-500".to_owned())
        );
        assert_eq!(
            read("text-primary").unwrap().category,
            TokenCategory::Colour
        );
        assert_eq!(read("text-sm").unwrap().kind, Some(TypeKind::Size));
        assert_eq!(
            read("-mt-4").unwrap().value,
            ClassValue::Named("4".to_owned())
        );
        assert_eq!(
            read("rounded-t-lg").unwrap().value,
            ClassValue::Named("lg".to_owned())
        );
        assert_eq!(
            read("rounded").unwrap().value,
            ClassValue::Named("DEFAULT".to_owned())
        );
        assert_eq!(read("font-[600]").unwrap().kind, Some(TypeKind::Weight));
        for not in [
            "text-center",
            "flex",
            "bg-[url(/a.png)]",
            "border-2",
            "p-[var(--x)]",
            "text-secondary",
            "https://x.com",
            "rounded-none",
        ] {
            assert_eq!(read(not), None, "{not}");
        }
    }
}
