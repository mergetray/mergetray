//! The analysis over what detection found, all pure and local: near-duplicate
//! colours by OKLCH distance, the spacing base and values off it, the type
//! scale, radius and elevation clusters, a status per category, and a
//! proposed token set with heuristic names and light and dark values. The
//! proposal is recomputed from the checkout every time; a person's edits to it
//! live in the canvas until they say yes.

use serde::Serialize;

use super::colour::{Oklch, delta_e, number, parse_colour};
use super::tailwind::{
    FAMILIES, FAMILY_NAMES, LEADING, RADII, SHADES, SHADOWS, SIZES, SPACING_STEP, TRACKING, WEIGHTS,
};
use super::{
    DesignTokens, Modes, Role, Token, TokenCategory, TokenSourceKind, TypeKind, Usage, UsageStatus,
    length_px,
};

/// Two colours closer than this (ΔE OK) are near-duplicates: about 2%.
const NEAR_COLOUR: f64 = 0.02;
/// …and their opacity within this.
const NEAR_ALPHA: f64 = 0.05;
/// Radii within this many px are one.
const NEAR_RADIUS: f64 = 1.0;
/// Shadows whose offset and blur are within this many px are one level.
const NEAR_SHADOW: f64 = 2.0;
/// Unitless line heights within this are one.
const NEAR_LEADING: f64 = 0.05;
/// Letter spacings within this many em are one.
const NEAR_TRACKING: f64 = 0.005;
/// A category is good when at most this share of its uses is hard-coded.
const MOST_HARD_CODED: f64 = 0.1;
/// Below this chroma, a colour is a neutral.
const NEUTRAL_CHROMA: f64 = 0.04;
/// Type scale ratios, from 16px.
const RATIOS: &[f64] = &[1.125, 1.2, 1.25, 1.333, 1.5];

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    /// One per category, in the order the token pages list them.
    pub categories: Vec<CategoryReport>,
    /// The proposed token set: new tokens, and existing ones that values fold into.
    pub proposal: Vec<ProposedToken>,
    /// The theme lacks a dark (or light) mode, so dark values are mirrored.
    pub single_mode: bool,
    /// Names a new token can't take: the project already has them, or
    /// Tailwind does, so writing one would change every usage of it.
    pub reserved: Vec<ReservedName>,
    /// Every whole-number spacing name is reserved too (Tailwind's scale:
    /// `--spacing-13` would change every `p-13`), too many to list.
    pub whole_spacing_reserved: bool,
}

/// A token name that's already taken, without its namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReservedName {
    pub category: TokenCategory,
    pub kind: Option<TypeKind>,
    pub name: String,
}

/// How a category's tokens are doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryStatus {
    /// Tokens exist and few values bypass them.
    Good,
    /// Tokens exist, but many values bypass them.
    NeedsWork,
    /// No tokens at all.
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryReport {
    pub category: TokenCategory,
    pub status: CategoryStatus,
    /// Tokens defined or used (Tailwind's defaults included).
    pub tokens: u32,
    /// Distinct hard-coded values.
    pub values: u32,
    /// Every use, tokenised or not.
    pub uses: u32,
    /// Uses of a token.
    pub tokenised: u32,
    /// Values that are near one another, under the one to keep.
    pub groups: Vec<NearGroup>,
    /// Spacing's base step, in px.
    pub base: Option<f64>,
    /// Spacing values off the scale.
    pub off_scale: Vec<String>,
    /// The type scale: `tailwind`, or the ratio that fits best.
    pub scale: Option<String>,
}

/// Values that fold into one: the keeper (a usage id or `token:<name>`) and
/// the others, by usage id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NearGroup {
    pub keeper: String,
    pub members: Vec<String>,
}

/// A token in the proposed system.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedToken {
    /// Stable across edits: its first value's usage id, or `token:<name>`.
    pub id: String,
    /// A heuristic name, without its namespace (`primary`, `md`, `2`).
    pub name: String,
    pub category: TokenCategory,
    pub kind: Option<TypeKind>,
    pub light: String,
    pub dark: Option<String>,
    /// The usages that fold into it.
    pub folds: Vec<String>,
    /// The existing token they fold into; such a token isn't written again.
    pub existing: Option<String>,
}

pub(crate) fn round_weight(weight: f64) -> f64 {
    ((weight / 100.0).round() * 100.0).clamp(100.0, 900.0)
}

fn is_multiple(value: f64, of: f64) -> bool {
    if of <= 0.0 {
        return false;
    }
    let rest = value.rem_euclid(of);
    rest < 0.01 || of - rest < 0.01
}

/// The spacing scale's base, 8 or 4px, from how many uses divide by it.
pub(crate) fn spacing_base(values: &[(f64, u32)]) -> Option<f64> {
    let total: u32 = values.iter().map(|(_, count)| *count).sum();
    if total == 0 {
        return None;
    }
    let share = |base: f64| {
        let dividing: u32 = values
            .iter()
            .filter(|(value, _)| is_multiple(*value, base))
            .map(|(_, count)| *count)
            .sum();
        f64::from(dividing) / f64::from(total)
    };
    if share(8.0) >= 0.75 {
        Some(8.0)
    } else if share(4.0) >= 0.5 {
        Some(4.0)
    } else {
        None
    }
}

/// What the categories collect while they're analysed.
#[derive(Default)]
struct Work {
    proposal: Vec<ProposedToken>,
    /// Usage id, and the id of what it's a near-duplicate of.
    near: Vec<(String, String)>,
    reserved: Vec<ReservedName>,
}

/// Every name a new token can't take: the project's tokens and the root
/// variables (shadcn writes a colour as `--x` too), and in a Tailwind project
/// its default theme's names.
fn reserved_names(found: &DesignTokens, variables: &[String]) -> Vec<ReservedName> {
    let mut reserved: Vec<ReservedName> = Vec::new();
    let mut reserve = |category: TokenCategory, kind: Option<TypeKind>, name: String| {
        let each = ReservedName {
            category,
            kind,
            name,
        };
        if !reserved.contains(&each) {
            reserved.push(each);
        }
    };
    for token in &found.tokens {
        reserve(token.category, token.kind, bare(&token.name));
    }
    for variable in variables {
        reserve(
            TokenCategory::Colour,
            None,
            variable.trim_start_matches("--").to_owned(),
        );
    }
    if found.tailwind {
        for family in FAMILIES {
            for shade in SHADES {
                reserve(TokenCategory::Colour, None, format!("{family}-{shade}"));
            }
        }
        for name in ["black", "white", "transparent", "current", "inherit"] {
            reserve(TokenCategory::Colour, None, name.to_owned());
        }
        let typography = TokenCategory::Typography;
        for (kind, table) in [
            (TypeKind::Size, SIZES),
            (TypeKind::Weight, WEIGHTS),
            (TypeKind::Leading, LEADING),
            (TypeKind::Tracking, TRACKING),
        ] {
            for (name, _) in table {
                reserve(typography, Some(kind), (*name).to_owned());
            }
        }
        for name in FAMILY_NAMES {
            reserve(typography, Some(TypeKind::Family), (*name).to_owned());
        }
        for (name, _) in RADII {
            reserve(TokenCategory::Radius, None, (*name).to_owned());
        }
        for name in SHADOWS.iter().chain(&["none"]) {
            reserve(TokenCategory::Shadow, None, (*name).to_owned());
        }
        for name in ["none", "full"] {
            reserve(TokenCategory::Radius, None, name.to_owned());
        }
        reserve(TokenCategory::Spacing, None, "px".to_owned());
    }
    reserved
}

/// Whether a new token can't be called `name`: it's reserved, or in a
/// Tailwind project it's a whole-number step of the spacing scale
/// (`--spacing-4` would change every `p-4`). The canvas checks the same.
pub(crate) fn is_reserved(
    found: &DesignTokens,
    category: TokenCategory,
    kind: Option<TypeKind>,
    name: &str,
) -> bool {
    found
        .analysis
        .reserved
        .iter()
        .any(|each| each.category == category && each.kind == kind && each.name == name)
        || (found.analysis.whole_spacing_reserved
            && category == TokenCategory::Spacing
            && !name.is_empty()
            && name.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The names reserved in a category and kind.
fn reserved_in(
    reserved: &[ReservedName],
    category: TokenCategory,
    kind: Option<TypeKind>,
) -> Vec<String> {
    reserved
        .iter()
        .filter(|each| each.category == category && each.kind == kind)
        .map(|each| each.name.clone())
        .collect()
}

pub(crate) fn analyse(found: &mut DesignTokens, variables: &[String]) {
    for usage in &mut found.usages {
        if usage.status == UsageStatus::HardCoded {
            usage.mirrored = usage.oklch.map(|oklch| oklch.mirrored().css());
        }
    }
    let reserved = reserved_names(found, variables);
    let mut work = Work {
        reserved: reserved.clone(),
        ..Work::default()
    };
    let mut categories = Vec::new();
    for category in TokenCategory::ALL {
        let mut report = CategoryReport {
            category,
            status: CategoryStatus::None,
            tokens: 0,
            values: 0,
            uses: 0,
            tokenised: 0,
            groups: Vec::new(),
            base: None,
            off_scale: Vec::new(),
            scale: None,
        };
        match category {
            TokenCategory::Colour => colours(found, &mut report, &mut work),
            TokenCategory::Typography => typography(found, &mut report, &mut work),
            TokenCategory::Spacing => spacing(found, &mut report, &mut work),
            TokenCategory::Radius => radii(found, &mut report, &mut work),
            TokenCategory::Shadow => shadows(found, &mut report, &mut work),
        }
        count(found, &mut report);
        categories.push(report);
    }
    for (id, of) in work.near {
        if let Some(usage) = found.usages.iter_mut().find(|usage| usage.id == id) {
            usage.status = UsageStatus::NearDuplicate { of };
        }
    }
    found.analysis = Analysis {
        categories,
        proposal: Vec::new(),
        single_mode: found.modes != Modes::Both,
        reserved,
        whole_spacing_reserved: found.tailwind,
    };
    unique_names(found, &mut work.proposal);
    found.analysis.proposal = work.proposal;
}

fn count(found: &DesignTokens, report: &mut CategoryReport) {
    let category = report.category;
    let mut tokens: Vec<&str> = found
        .tokens
        .iter()
        .filter(|token| token.category == category)
        .map(|token| token.name.as_str())
        .collect();
    let mut hard = 0_u32;
    for usage in found
        .usages
        .iter()
        .filter(|usage| usage.category == category)
    {
        report.uses = report.uses.saturating_add(usage.count);
        match &usage.status {
            UsageStatus::Tokenised { token } => {
                report.tokenised = report.tokenised.saturating_add(usage.count);
                if !tokens.contains(&token.as_str()) {
                    tokens.push(token);
                }
            }
            UsageStatus::HardCoded | UsageStatus::NearDuplicate { .. } => {
                report.values = report.values.saturating_add(1);
                hard = hard.saturating_add(usage.count);
            }
        }
    }
    report.tokens = u32::try_from(tokens.len()).unwrap_or(u32::MAX);
    report.status = if report.tokens == 0 {
        CategoryStatus::None
    } else if f64::from(hard) <= MOST_HARD_CODED * f64::from(report.uses) {
        CategoryStatus::Good
    } else {
        CategoryStatus::NeedsWork
    };
}

/// The hard-coded usages in a category (and type kind), most-used first.
fn hard(found: &DesignTokens, category: TokenCategory, kind: Option<TypeKind>) -> Vec<&Usage> {
    found
        .usages
        .iter()
        .filter(|usage| {
            usage.category == category
                && usage.kind == kind
                && usage.status == UsageStatus::HardCoded
        })
        .collect()
}

fn tokens_in(
    found: &DesignTokens,
    category: TokenCategory,
    kind: Option<TypeKind>,
) -> impl Iterator<Item = &Token> {
    found
        .tokens
        .iter()
        .filter(move |token| token.category == category && (kind.is_none() || token.kind == kind))
}

/// Values gathered under one, the most-used.
struct Cluster<'a> {
    keeper: &'a Usage,
    members: Vec<&'a Usage>,
}

impl Cluster<'_> {
    fn folds(&self) -> Vec<String> {
        std::iter::once(self.keeper)
            .chain(self.members.iter().copied())
            .map(|usage| usage.id.clone())
            .collect()
    }
}

/// Greedy clustering, most-used first: each joins the first keeper `near` it.
fn cluster<'a>(usages: &[&'a Usage], near: impl Fn(&Usage, &Usage) -> bool) -> Vec<Cluster<'a>> {
    let mut clusters: Vec<Cluster<'a>> = Vec::new();
    for usage in usages {
        match clusters.iter_mut().find(|each| near(each.keeper, usage)) {
            Some(each) => each.members.push(usage),
            None => clusters.push(Cluster {
                keeper: usage,
                members: Vec::new(),
            }),
        }
    }
    clusters
}

fn record_groups(clusters: &[Cluster<'_>], report: &mut CategoryReport, work: &mut Work) {
    for each in clusters.iter().filter(|each| !each.members.is_empty()) {
        report.groups.push(NearGroup {
            keeper: each.keeper.id.clone(),
            members: each.members.iter().map(|usage| usage.id.clone()).collect(),
        });
        for member in &each.members {
            work.near.push((member.id.clone(), each.keeper.id.clone()));
        }
    }
}

/// The name a theme token would have without its namespace.
fn bare(name: &str) -> String {
    let rest = name.trim_start_matches("--");
    for prefix in [
        "color-",
        "font-weight-",
        "font-",
        "text-",
        "leading-",
        "tracking-",
        "spacing-",
        "radius-",
        "shadow-",
    ] {
        if let Some(bare) = rest.strip_prefix(prefix) {
            return bare.to_owned();
        }
    }
    rest.to_owned()
}

fn existing_token(token: &Token, kind: Option<TypeKind>, folds: Vec<String>) -> ProposedToken {
    ProposedToken {
        id: format!("token:{}", token.name),
        name: bare(&token.name),
        category: token.category,
        kind,
        light: token.light.clone().unwrap_or_default(),
        dark: token.dark.clone(),
        folds,
        existing: Some(token.name.clone()),
    }
}

fn colours(found: &DesignTokens, report: &mut CategoryReport, work: &mut Work) {
    // Each token's colour in light mode, and in dark (its light one where
    // it has no dark one).
    let tokens: Vec<(&Token, Oklch, Oklch)> = tokens_in(found, TokenCategory::Colour, None)
        .filter_map(|token| {
            let light = parse_colour(token.light.as_deref()?)?.oklch();
            let dark = token
                .dark
                .as_deref()
                .and_then(parse_colour)
                .map_or(light, |colour| colour.oklch());
            Some((token, light, dark))
        })
        .collect();
    let near = |one: &Oklch, other: &Oklch| {
        delta_e(one, other) < NEAR_COLOUR && (one.alpha - other.alpha).abs() < NEAR_ALPHA
    };
    // Into a token first, by its value in the mode the usage is for;
    // otherwise with the other hard-coded values of that mode.
    let mut into_tokens: Vec<(&Token, Vec<&Usage>)> = Vec::new();
    let mut rest: Vec<&Usage> = Vec::new();
    let mut dark_rest: Vec<&Usage> = Vec::new();
    for usage in hard(found, TokenCategory::Colour, None) {
        let Some(oklch) = usage.oklch else {
            continue;
        };
        let closest = tokens
            .iter()
            .map(|(token, light, dark)| (token, if usage.dark { dark } else { light }))
            .filter(|(_, token)| near(token, &oklch))
            .min_by(|(_, a), (_, b)| delta_e(a, &oklch).total_cmp(&delta_e(b, &oklch)));
        if let Some((token, _)) = closest {
            match into_tokens
                .iter_mut()
                .find(|(known, _)| known.name == token.name)
            {
                Some((_, folded)) => folded.push(usage),
                None => into_tokens.push((token, vec![usage])),
            }
        } else if usage.dark {
            dark_rest.push(usage);
        } else {
            rest.push(usage);
        }
    }
    for (token, folded) in &into_tokens {
        let folds: Vec<String> = folded.iter().map(|usage| usage.id.clone()).collect();
        report.groups.push(NearGroup {
            keeper: format!("token:{}", token.name),
            members: folds.clone(),
        });
        for id in &folds {
            work.near
                .push((id.clone(), format!("token:{}", token.name)));
        }
        work.proposal.push(existing_token(token, None, folds));
    }
    let near_usage = |keeper: &Usage, usage: &Usage| match (keeper.oklch, usage.oklch) {
        (Some(one), Some(other)) => near(&one, &other),
        _ => false,
    };
    let clusters = cluster(&rest, near_usage);
    let dark_clusters = cluster(&dark_rest, near_usage);
    record_groups(&clusters, report, work);
    record_groups(&dark_clusters, report, work);
    // Named by how each looks in light mode: a dark-only colour by its mirror.
    let every: Vec<(&Cluster<'_>, Option<Oklch>, bool)> = clusters
        .iter()
        .map(|each| (each, each.keeper.oklch, false))
        .chain(
            dark_clusters
                .iter()
                .map(|each| (each, each.keeper.oklch.map(Oklch::mirrored), true)),
        )
        .collect();
    let names = colour_names(
        &every
            .iter()
            .map(|(each, oklch, _)| (*each, *oklch))
            .collect::<Vec<_>>(),
        reserved_in(&work.reserved, TokenCategory::Colour, None),
    );
    for ((each, _, dark), name) in every.iter().zip(names) {
        // A dark-only value is the dark one; its mirror is for light mode.
        let (light, other) = if *dark {
            (
                each.keeper
                    .mirrored
                    .clone()
                    .unwrap_or_else(|| each.keeper.value.clone()),
                Some(each.keeper.value.clone()),
            )
        } else {
            (each.keeper.value.clone(), each.keeper.mirrored.clone())
        };
        work.proposal.push(ProposedToken {
            id: each.keeper.id.clone(),
            name,
            category: TokenCategory::Colour,
            kind: None,
            light,
            dark: other,
            folds: each.folds(),
            existing: None,
        });
    }
}

/// The role a group of colours mostly plays, and how often it's used.
fn role_of(each: &Cluster<'_>) -> (Role, u32) {
    let mut totals: Vec<(Role, u32)> = Vec::new();
    for usage in std::iter::once(each.keeper).chain(each.members.iter().copied()) {
        for role in &usage.roles {
            match totals.iter_mut().find(|(known, _)| *known == role.role) {
                Some((_, count)) => *count = count.saturating_add(role.count),
                None => totals.push((role.role, role.count)),
            }
        }
    }
    let rank = |role: Role| match role {
        Role::Background => 0,
        Role::Text => 1,
        Role::Border => 2,
        Role::Fill => 3,
        Role::Other => 4,
    };
    let used = totals.iter().map(|(_, count)| *count).sum();
    let role = totals
        .iter()
        .max_by(|(a, one), (b, other)| one.cmp(other).then_with(|| rank(*b).cmp(&rank(*a))))
        .map_or(Role::Other, |(role, _)| *role);
    (role, used)
}

/// A hue's name, and its usual semantic role.
fn hue_name(hue: f64) -> &'static str {
    match hue {
        h if !(45.0..345.0).contains(&h) => "danger",
        h if h < 115.0 => "warning",
        h if h < 165.0 => "success",
        h if h < 200.0 => "teal",
        h if h < 235.0 => "cyan",
        h if h < 275.0 => "blue",
        h if h < 305.0 => "violet",
        _ => "pink",
    }
}

/// Heuristic names from how each colour is used: the most-used saturated
/// colour is `primary`; neutral backgrounds are `background` then `surface`,
/// text is `foreground` then `muted`, and borders `border`. Each comes with
/// its colour in light mode, and none takes a name in `taken`.
fn colour_names(clusters: &[(&Cluster<'_>, Option<Oklch>)], taken: Vec<String>) -> Vec<String> {
    let mut names = vec![String::new(); clusters.len()];
    let mut taken = taken;
    let take = |wanted: String, taken: &mut Vec<String>| {
        let mut name = wanted.clone();
        let mut n = 2_u32;
        while taken.contains(&name) {
            name = format!("{wanted}-{n}");
            n = n.saturating_add(1);
        }
        taken.push(name.clone());
        name
    };
    let facts: Vec<(usize, Oklch, Role, u32)> = clusters
        .iter()
        .enumerate()
        .filter_map(|(at, (each, oklch))| {
            let (role, used) = role_of(each);
            Some((at, (*oklch)?, role, used))
        })
        .collect();
    let mut saturated: Vec<&(usize, Oklch, Role, u32)> = facts
        .iter()
        .filter(|(_, oklch, _, _)| oklch.c >= NEUTRAL_CHROMA)
        .collect();
    saturated.sort_by_key(|each| std::cmp::Reverse(each.3));
    for (rank, (at, oklch, _, _)) in saturated.iter().enumerate() {
        let wanted = if rank == 0 {
            "primary"
        } else {
            hue_name(oklch.h)
        };
        if let Some(slot) = names.get_mut(*at) {
            *slot = take(wanted.to_owned(), &mut taken);
        }
    }
    let neutrals = |role: Role| {
        facts
            .iter()
            .filter(move |(_, oklch, each, _)| oklch.c < NEUTRAL_CHROMA && *each == role)
            .collect::<Vec<_>>()
    };
    let mut backgrounds = neutrals(Role::Background);
    backgrounds.sort_by(|a, b| b.1.l.total_cmp(&a.1.l));
    let mut texts = neutrals(Role::Text);
    texts.sort_by(|a, b| a.1.l.total_cmp(&b.1.l));
    let mut borders = neutrals(Role::Border);
    borders.sort_by_key(|each| std::cmp::Reverse(each.3));
    for (list, first, then) in [
        (&backgrounds, "background", "surface"),
        (&texts, "foreground", "muted"),
        (&borders, "border", "border"),
    ] {
        for (rank, (at, _, _, _)) in list.iter().enumerate() {
            let wanted = if rank == 0 { first } else { then };
            if let Some(slot) = names.get_mut(*at) {
                *slot = take(wanted.to_owned(), &mut taken);
            }
        }
    }
    for (at, oklch, _, _) in &facts {
        if names.get(*at).is_some_and(String::is_empty) {
            let shade = ((1.0 - oklch.l) * 10.0).round().clamp(1.0, 9.0) * 100.0;
            if let Some(slot) = names.get_mut(*at) {
                *slot = take(format!("neutral-{}", number(shade)), &mut taken);
            }
        }
    }
    for slot in &mut names {
        if slot.is_empty() {
            *slot = take("colour".to_owned(), &mut taken);
        }
    }
    names
}

fn step_name(step: f64) -> String {
    number(step).replace('.', "-")
}

fn spacing(found: &DesignTokens, report: &mut CategoryReport, work: &mut Work) {
    let usages: Vec<&Usage> = hard(found, TokenCategory::Spacing, None)
        .into_iter()
        .filter(|usage| usage.unit == "px" && usage.amount.is_some())
        .collect();
    let values: Vec<(f64, u32)> = usages
        .iter()
        .filter_map(|usage| Some((usage.amount?, usage.count)))
        .collect();
    let theme_base = tokens_in(found, TokenCategory::Spacing, None)
        .find(|token| token.name == "--spacing")
        .and_then(|token| token.light.as_deref().and_then(length_px));
    report.base = if found.tailwind {
        Some(theme_base.unwrap_or(SPACING_STEP))
    } else {
        spacing_base(&values)
    };
    let base = report.base.unwrap_or(SPACING_STEP);
    // Steps, smallest first, and the usages snapped to each.
    let mut steps: Vec<(f64, Vec<&Usage>)> = Vec::new();
    for usage in &usages {
        let Some(px) = usage.amount else {
            continue;
        };
        let on_scale = is_multiple(px * 2.0, base);
        if !on_scale {
            report.off_scale.push(usage.id.clone());
        }
        let snapped = if on_scale {
            px
        } else {
            (px / base).round().max(1.0) * base
        };
        match steps
            .iter_mut()
            .find(|(step, _)| (step - snapped).abs() < 0.01)
        {
            Some((_, folded)) => folded.push(usage),
            None => steps.push((snapped, vec![usage])),
        }
    }
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (px, folded) in steps {
        let folds: Vec<String> = folded.iter().map(|usage| usage.id.clone()).collect();
        let theme = tokens_in(found, TokenCategory::Spacing, None).find(|token| {
            token.name != "--spacing"
                && token
                    .light
                    .as_deref()
                    .and_then(length_px)
                    .is_some_and(|value| (value - px).abs() < 0.01)
        });
        if let Some(token) = theme {
            work.proposal.push(existing_token(token, None, folds));
            continue;
        }
        let step = px / base;
        work.proposal.push(ProposedToken {
            id: folds.first().cloned().unwrap_or_default(),
            name: step_name(step),
            category: TokenCategory::Spacing,
            kind: None,
            light: format!("{}px", number(px)),
            dark: None,
            existing: found.tailwind.then(|| format!("spacing-{}", number(step))),
            folds,
        });
    }
}

/// Puts a usage in the step named `name`, adding the step if it's new.
fn place<'a>(
    steps: &mut Vec<(String, f64, Vec<&'a Usage>)>,
    name: String,
    px: f64,
    usage: &'a Usage,
) {
    match steps.iter_mut().find(|(known, _, _)| *known == name) {
        Some((_, _, folded)) => folded.push(usage),
        None => steps.push((name, px, vec![usage])),
    }
}

/// The name of a step `k` from the base size, like Tailwind's.
fn size_name(step: i32) -> String {
    match step {
        0 => "base".to_owned(),
        -1 => "sm".to_owned(),
        -2 => "xs".to_owned(),
        1 => "lg".to_owned(),
        2 => "xl".to_owned(),
        k if k < 0 => format!("{}xs", k.unsigned_abs().saturating_sub(1)),
        k => format!("{}xl", k.saturating_sub(1)),
    }
}

/// `value` rounded to the nearest whole number, as an `i32`.
fn whole(value: f64) -> i32 {
    let rounded = value.round().clamp(-1000.0, 1000.0);
    format!("{rounded:.0}").parse().unwrap_or_default()
}

fn nearest<'a>(table: &'a [(&'a str, f64)], value: f64) -> Option<&'a (&'a str, f64)> {
    table
        .iter()
        .fold(None, |best: Option<&(&str, f64)>, each| match best {
            Some(known) if (known.1 - value).abs() <= (each.1 - value).abs() => Some(known),
            _ => Some(each),
        })
}

/// A token with the same value, in the category and kind.
fn same_value(
    found: &DesignTokens,
    category: TokenCategory,
    kind: Option<TypeKind>,
    value: f64,
    within: f64,
    read: impl Fn(&str) -> Option<f64>,
) -> Option<&Token> {
    tokens_in(found, category, kind)
        .filter(|token| kind.is_some() || token.kind.is_none())
        .find(|token| {
            token
                .light
                .as_deref()
                .and_then(&read)
                .is_some_and(|known| (known - value).abs() < within)
        })
}

fn typography(found: &DesignTokens, report: &mut CategoryReport, work: &mut Work) {
    type_sizes(found, report, work);
    type_weights(found, work);
    type_spacing(found, report, work);
    type_families(found, work);
}

/// Sizes, snapped to Tailwind's scale or the ratio that fits best.
fn type_sizes(found: &DesignTokens, report: &mut CategoryReport, work: &mut Work) {
    let category = TokenCategory::Typography;
    let sizes: Vec<&Usage> = hard(found, category, Some(TypeKind::Size))
        .into_iter()
        .filter(|usage| usage.amount.is_some())
        .collect();
    if !sizes.is_empty() {
        let mut steps: Vec<(String, f64, Vec<&Usage>)> = Vec::new();
        if found.tailwind {
            report.scale = Some("tailwind".to_owned());
            for usage in &sizes {
                let px = usage.amount.unwrap_or_default();
                if let Some((name, value)) = nearest(SIZES, px) {
                    place(&mut steps, (*name).to_owned(), *value, usage);
                }
            }
        } else {
            let error = |ratio: f64| -> f64 {
                sizes
                    .iter()
                    .map(|usage| {
                        let px = usage.amount.unwrap_or_default();
                        let step = whole((px / 16.0).ln() / ratio.ln());
                        f64::from(usage.count) * (px - 16.0 * ratio.powi(step)).abs()
                    })
                    .sum()
            };
            let ratio = RATIOS
                .iter()
                .copied()
                .fold(None, |best: Option<(f64, f64)>, ratio| {
                    let err = error(ratio);
                    match best {
                        Some((_, best_err)) if best_err < err - 1e-9 => best,
                        _ => Some((ratio, err)),
                    }
                })
                .map_or(1.25, |(ratio, _)| ratio);
            report.scale = Some(number(ratio));
            for usage in &sizes {
                let px = usage.amount.unwrap_or_default();
                let step = whole((px / 16.0).ln() / ratio.ln());
                place(&mut steps, size_name(step), px, usage);
            }
        }
        for (name, px, folded) in steps {
            let folds: Vec<String> = folded.iter().map(|usage| usage.id.clone()).collect();
            let keeper = folded.first().and_then(|usage| usage.amount).unwrap_or(px);
            let light = if found.tailwind { px } else { keeper };
            if let Some(token) = same_value(
                found,
                category,
                Some(TypeKind::Size),
                light,
                0.01,
                length_px,
            ) {
                work.proposal
                    .push(existing_token(token, Some(TypeKind::Size), folds));
                continue;
            }
            work.proposal.push(ProposedToken {
                id: folds.first().cloned().unwrap_or_default(),
                existing: found.tailwind.then(|| format!("text-{name}")),
                name,
                category,
                kind: Some(TypeKind::Size),
                light: format!("{}px", number(light)),
                dark: None,
                folds,
            });
        }
    }
}

/// Weights, to the nearest 100.
fn type_weights(found: &DesignTokens, work: &mut Work) {
    let category = TokenCategory::Typography;
    let mut weights: Vec<(f64, Vec<&Usage>)> = Vec::new();
    for usage in hard(found, category, Some(TypeKind::Weight)) {
        let Some(weight) = usage.amount else {
            continue;
        };
        let rounded = round_weight(weight);
        match weights
            .iter_mut()
            .find(|(known, _)| (known - rounded).abs() < 0.5)
        {
            Some((_, folded)) => folded.push(usage),
            None => weights.push((rounded, vec![usage])),
        }
    }
    weights.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (weight, folded) in weights {
        let folds: Vec<String> = folded.iter().map(|usage| usage.id.clone()).collect();
        if let Some(token) = same_value(
            found,
            category,
            Some(TypeKind::Weight),
            weight,
            0.5,
            |text| text.parse().ok(),
        ) {
            work.proposal
                .push(existing_token(token, Some(TypeKind::Weight), folds));
            continue;
        }
        let name =
            nearest(WEIGHTS, weight).map_or_else(|| number(weight), |(name, _)| (*name).to_owned());
        work.proposal.push(ProposedToken {
            id: folds.first().cloned().unwrap_or_default(),
            existing: found.tailwind.then(|| format!("font-{name}")),
            name,
            category,
            kind: Some(TypeKind::Weight),
            light: number(weight),
            dark: None,
            folds,
        });
    }
}

/// Line heights and letter spacing, clustered.
fn type_spacing(found: &DesignTokens, report: &mut CategoryReport, work: &mut Work) {
    let category = TokenCategory::Typography;
    for (kind, table, within, unit, prefix) in [
        (TypeKind::Leading, LEADING, NEAR_LEADING, "", "leading"),
        (
            TypeKind::Tracking,
            TRACKING,
            NEAR_TRACKING,
            "em",
            "tracking",
        ),
    ] {
        let usages: Vec<&Usage> = hard(found, category, Some(kind))
            .into_iter()
            .filter(|usage| usage.amount.is_some())
            .collect();
        let clusters = cluster(&usages, |keeper, usage| {
            keeper.unit == usage.unit
                && match (keeper.amount, usage.amount) {
                    (Some(one), Some(other)) => {
                        (one - other).abs() <= if keeper.unit == "px" { 1.0 } else { within }
                    }
                    _ => false,
                }
        });
        record_groups(&clusters, report, work);
        for each in &clusters {
            let value = each.keeper.amount.unwrap_or_default();
            let folds = each.folds();
            if let Some(token) = same_value(found, category, Some(kind), value, 0.001, |text| {
                text.trim_end_matches("em").parse().ok()
            }) {
                work.proposal.push(existing_token(token, Some(kind), folds));
                continue;
            }
            let (name, existing) = if each.keeper.unit == unit {
                let (name, known) =
                    nearest(table, value).map_or(("", f64::NAN), |(name, known)| (*name, *known));
                let existing = (found.tailwind && (known - value).abs() < 0.002)
                    .then(|| format!("{prefix}-{name}"));
                (name.to_owned(), existing)
            } else {
                (format!("{}px", number(value)).replace('.', "-"), None)
            };
            work.proposal.push(ProposedToken {
                id: each.keeper.id.clone(),
                name,
                category,
                kind: Some(kind),
                light: each.keeper.value.clone(),
                dark: None,
                folds,
                existing,
            });
        }
    }
}

/// Families, named by what they are.
fn type_families(found: &DesignTokens, work: &mut Work) {
    let category = TokenCategory::Typography;
    for usage in hard(found, category, Some(TypeKind::Family)) {
        let lower = usage.value.to_ascii_lowercase();
        let name = if lower.contains("mono") {
            "mono"
        } else if lower.contains("serif") && !lower.contains("sans-serif") {
            "serif"
        } else {
            "sans"
        };
        let folds = vec![usage.id.clone()];
        if let Some(token) = tokens_in(found, category, Some(TypeKind::Family))
            .find(|token| token.light.as_deref() == Some(usage.value.as_str()))
        {
            work.proposal
                .push(existing_token(token, Some(TypeKind::Family), folds));
            continue;
        }
        work.proposal.push(ProposedToken {
            id: usage.id.clone(),
            name: name.to_owned(),
            category,
            kind: Some(TypeKind::Family),
            light: usage.value.clone(),
            dark: None,
            folds,
            existing: None,
        });
    }
}

fn radii(found: &DesignTokens, report: &mut CategoryReport, work: &mut Work) {
    let usages = hard(found, TokenCategory::Radius, None);
    let full = |usage: &Usage| {
        usage.amount.is_some_and(|amount| {
            if usage.unit == "%" {
                amount >= 50.0
            } else {
                amount >= 999.0
            }
        })
    };
    let clusters = cluster(&usages, |keeper, usage| {
        if full(keeper) || full(usage) {
            return full(keeper) && full(usage);
        }
        keeper.unit == usage.unit
            && match (keeper.amount, usage.amount) {
                (Some(one), Some(other)) => (one - other).abs() <= NEAR_RADIUS,
                _ => false,
            }
    });
    record_groups(&clusters, report, work);
    let mut proposed: Vec<(f64, ProposedToken)> = Vec::new();
    for each in &clusters {
        let px = each.keeper.amount.unwrap_or_default();
        let folds = each.folds();
        let is_full = full(each.keeper);
        if !is_full
            && each.keeper.unit == "px"
            && let Some(token) = same_value(found, TokenCategory::Radius, None, px, 0.5, length_px)
        {
            work.proposal.push(existing_token(token, None, folds));
            continue;
        }
        let near_default = nearest(RADII, px).filter(|(_, known)| (known - px).abs() < 0.5);
        let (name, existing) = if is_full {
            (
                "full".to_owned(),
                found.tailwind.then(|| "rounded-full".to_owned()),
            )
        } else if found.tailwind {
            match near_default {
                Some((name, _)) => ((*name).to_owned(), Some(format!("rounded-{name}"))),
                None => (number(px).replace('.', "-"), None),
            }
        } else {
            (
                nearest(RADII, px).map_or_else(|| number(px), |(name, _)| (*name).to_owned()),
                None,
            )
        };
        proposed.push((
            if is_full { f64::MAX } else { px },
            ProposedToken {
                id: each.keeper.id.clone(),
                name,
                category: TokenCategory::Radius,
                kind: None,
                light: each.keeper.value.clone(),
                dark: None,
                folds,
                existing,
            },
        ));
    }
    proposed.sort_by(|a, b| a.0.total_cmp(&b.0));
    work.proposal
        .extend(proposed.into_iter().map(|(_, token)| token));
}

/// A shadow's first layer: its y offset and blur, in px.
fn shadow_shape(value: &str) -> (f64, f64) {
    let mut first = String::new();
    let mut depth = 0_u32;
    for c in value.chars() {
        match c {
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => break,
            _ if depth == 0 => first.push(c),
            _ => {}
        }
    }
    let lengths: Vec<f64> = first.split_whitespace().filter_map(length_px).collect();
    (
        lengths.get(1).copied().unwrap_or_default(),
        lengths.get(2).copied().unwrap_or_default(),
    )
}

fn shadows(found: &DesignTokens, report: &mut CategoryReport, work: &mut Work) {
    let usages = hard(found, TokenCategory::Shadow, None);
    let clusters = cluster(&usages, |keeper, usage| {
        let (ky, kb) = shadow_shape(&keeper.value);
        let (y, blur) = shadow_shape(&usage.value);
        (ky - y).abs() <= NEAR_SHADOW && (kb - blur).abs() <= NEAR_SHADOW
    });
    record_groups(&clusters, report, work);
    let mut levels: Vec<(f64, &Cluster<'_>)> = clusters
        .iter()
        .map(|each| {
            let (y, blur) = shadow_shape(&each.keeper.value);
            (y + blur, each)
        })
        .collect();
    levels.sort_by(|a, b| a.0.total_cmp(&b.0));
    let names: &[&str] = match levels.len() {
        1 => &["md"],
        2 => &["sm", "lg"],
        3 => &["sm", "md", "lg"],
        4 => &["sm", "md", "lg", "xl"],
        _ => &["xs", "sm", "md", "lg", "xl", "2xl"],
    };
    for (at, (_, each)) in levels.iter().enumerate() {
        let folds = each.folds();
        if let Some(token) = tokens_in(found, TokenCategory::Shadow, None).find(|token| {
            token.light.as_deref().map(super::css::collapse).as_deref()
                == Some(each.keeper.value.as_str())
        }) {
            work.proposal.push(existing_token(token, None, folds));
            continue;
        }
        let name = names.get(at).map_or_else(
            || format!("{}", at.saturating_add(1)),
            |name| (*name).to_owned(),
        );
        work.proposal.push(ProposedToken {
            id: each.keeper.id.clone(),
            name,
            category: TokenCategory::Shadow,
            kind: None,
            light: each.keeper.value.clone(),
            dark: None,
            folds,
            existing: None,
        });
    }
}

/// New tokens get unique names within their category and kind, and none
/// the project or Tailwind already has.
fn unique_names(found: &DesignTokens, proposal: &mut [ProposedToken]) {
    let mut taken: Vec<(TokenCategory, Option<TypeKind>, String)> = proposal
        .iter()
        .filter(|token| token.existing.is_some())
        .map(|token| (token.category, token.kind, token.name.clone()))
        .collect();
    for token in proposal.iter_mut() {
        if token.existing.is_some() {
            continue;
        }
        let key = |name: &str| (token.category, token.kind, name.to_owned());
        let mut name = token.name.clone();
        let mut n = 2_u32;
        while taken.contains(&key(&name)) || is_reserved(found, token.category, token.kind, &name) {
            name = format!("{}-{n}", token.name);
            n = n.saturating_add(1);
        }
        taken.push(key(&name));
        token.name = name;
    }
}

/// The styling system most of the project's tokens are in, and its file:
/// where new tokens go.
pub(crate) fn primary_source(found: &DesignTokens) -> Option<(TokenSourceKind, String)> {
    let mut counts: Vec<(TokenSourceKind, String, usize)> = Vec::new();
    for token in &found.tokens {
        match counts
            .iter_mut()
            .find(|(kind, file, _)| *kind == token.source && *file == token.file)
        {
            Some((_, _, count)) => *count = count.saturating_add(1),
            None => counts.push((token.source, token.file.clone(), 1)),
        }
    }
    counts.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.2.cmp(&a.2)));
    counts
        .into_iter()
        .next()
        .map(|(kind, file, _)| (kind, file))
}
