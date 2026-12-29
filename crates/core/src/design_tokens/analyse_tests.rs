//! The analysis over detected values: near-duplicates, scales, clusters, the
//! status of each category, and the proposed token set.

use super::analyse::{round_weight, spacing_base};
use super::colour::{Oklch, delta_e, parse_colour};
use super::*;

/// Detects a checkout holding `files`, with a package.json naming `deps`.
fn detected(name: &str, deps: &str, files: &[(&str, &str)]) -> DesignTokens {
    let root = std::env::temp_dir().join(format!(
        "mergetray-tokens-analyse-{}-{name}",
        std::process::id()
    ));
    let _gone = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("package.json"),
        format!(r#"{{"dependencies":{{{deps}}}}}"#),
    )
    .unwrap();
    for (path, contents) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, contents).unwrap();
    }
    detect(&root)
}

/// `count` CSS rules setting `property` to `value`.
fn rules(property: &str, value: &str, count: usize) -> String {
    format!(".x {{ {property}: {value}; }}\n").repeat(count)
}

fn report(found: &DesignTokens, category: TokenCategory) -> &CategoryReport {
    found
        .analysis
        .categories
        .iter()
        .find(|each| each.category == category)
        .unwrap()
}

fn proposed<'a>(found: &'a DesignTokens, category: TokenCategory, name: &str) -> &'a ProposedToken {
    found
        .analysis
        .proposal
        .iter()
        .find(|each| each.category == category && each.name == name)
        .unwrap_or_else(|| panic!("no {name} proposed in {:#?}", found.analysis.proposal))
}

fn status_of<'a>(found: &'a DesignTokens, id: &str) -> &'a UsageStatus {
    &found
        .usages
        .iter()
        .find(|each| each.id == id)
        .unwrap()
        .status
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

#[test]
fn colours_in_every_format_read_as_oklch() {
    let white = parse_colour("#fff").unwrap().oklch();
    assert!(
        close(white.l, 1.0, 0.001) && close(white.c, 0.0, 0.001),
        "{white:?}"
    );
    let black = parse_colour("rgb(0 0 0)").unwrap().oklch();
    assert!(close(black.l, 0.0, 0.001));
    let red = parse_colour("rgb(255, 0, 0)").unwrap().oklch();
    assert!(
        close(red.l, 0.628, 0.002) && close(red.c, 0.2577, 0.002) && close(red.h, 29.23, 0.2),
        "{red:?}"
    );
    assert_eq!(
        parse_colour("oklch(0.628 0.2577 29.23)").unwrap().hex(),
        "#ff0000"
    );
    assert_eq!(parse_colour("hsl(0 0% 20%)").unwrap().hex(), "#333333");
    assert_eq!(parse_colour("hsl(210, 40%, 98%)").unwrap().hex(), "#f8fafc");
    assert_eq!(parse_colour("rgba(0,0,0,.5)").unwrap().hex(), "#00000080");
    assert_eq!(parse_colour("#FFFFFF80").unwrap().hex(), "#ffffff80");
    assert_eq!(parse_colour("white").unwrap().hex(), "#ffffff");
    assert_eq!(parse_colour("oklch(1 0 0)").unwrap().hex(), "#ffffff");
    assert!(parse_colour("var(--x)").is_none());
    assert!(parse_colour("12px").is_none());
    assert!(parse_colour("#12").is_none());
    // Near-white greys are close, and red is far from them.
    let a = parse_colour("#333333").unwrap().oklch();
    let b = parse_colour("#343434").unwrap().oklch();
    assert!(delta_e(&a, &b) < 0.01);
    assert!(delta_e(&a, &red) > 0.2);
    // Mirroring lightness for the other mode.
    let mirrored = Oklch {
        l: 0.9,
        c: 0.01,
        h: 250.0,
        alpha: 1.0,
    }
    .mirrored();
    assert!(close(mirrored.l, 0.1, 0.0001));
}

#[test]
fn near_duplicate_colours_group_under_the_most_used() {
    let css = [
        rules("color", "#333333", 5),
        rules("color", "#343434", 1),
        rules("color", "#353535", 2),
        rules("color", "#ff0000", 3),
    ]
    .concat();
    let found = detected("near", r#""react":"19""#, &[("a.css", &css)]);
    let colour = report(&found, TokenCategory::Colour);
    assert_eq!(colour.status, CategoryStatus::None);
    assert_eq!(colour.groups.len(), 1, "{:?}", colour.groups);
    let group = &colour.groups[0];
    assert_eq!(group.keeper, "colour:#333333");
    assert_eq!(group.members, ["colour:#353535", "colour:#343434"]);
    assert_eq!(
        *status_of(&found, "colour:#343434"),
        UsageStatus::NearDuplicate {
            of: "colour:#333333".to_owned()
        }
    );
    assert_eq!(*status_of(&found, "colour:#333333"), UsageStatus::HardCoded);
    assert_eq!(*status_of(&found, "colour:#ff0000"), UsageStatus::HardCoded);
    // Proposed: one token for the greys, one for the red.
    let colours: Vec<&ProposedToken> = found
        .analysis
        .proposal
        .iter()
        .filter(|each| each.category == TokenCategory::Colour)
        .collect();
    assert_eq!(colours.len(), 2, "{colours:#?}");
    let greys = colours.iter().find(|each| each.light == "#333333").unwrap();
    assert_eq!(
        greys.folds,
        ["colour:#333333", "colour:#353535", "colour:#343434"]
    );
    assert_eq!(greys.name, "foreground");
    assert!(greys.dark.is_some());
    assert!(found.analysis.single_mode);
}

#[test]
fn a_hard_coded_colour_near_a_token_folds_into_it() {
    let css = format!(
        "@theme {{ --color-brand: #0ea5e9; }}\n{}{}",
        rules("color", "var(--color-brand)", 9),
        rules("background", "#0ea4e9", 1)
    );
    let found = detected(
        "fold",
        r#""react":"19","tailwindcss":"4""#,
        &[("a.css", &css)],
    );
    assert_eq!(
        *status_of(&found, "colour:#0ea4e9"),
        UsageStatus::NearDuplicate {
            of: "token:--color-brand".to_owned()
        }
    );
    let brand = found
        .analysis
        .proposal
        .iter()
        .find(|each| each.existing.as_deref() == Some("--color-brand"))
        .unwrap();
    assert_eq!(brand.folds, ["colour:#0ea4e9"]);
    // 9 of 10 uses are tokenised: good.
    assert_eq!(
        report(&found, TokenCategory::Colour).status,
        CategoryStatus::Good
    );
}

#[test]
fn heuristic_names_come_from_how_each_colour_is_used() {
    let css = [
        rules("background", "#ffffff", 6),
        rules("background-color", "#f4f4f5", 3),
        rules("color", "#18181b", 8),
        rules("color", "#71717a", 4),
        rules("border-color", "#e4e4e7", 5),
        rules("background", "#2563eb", 7),
        rules("color", "#dc2626", 2),
        rules("color", "#16a34a", 2),
    ]
    .concat();
    let found = detected("names", r#""react":"19""#, &[("a.css", &css)]);
    for (name, light) in [
        ("background", "#ffffff"),
        ("surface", "#f4f4f5"),
        ("foreground", "#18181b"),
        ("muted", "#71717a"),
        ("border", "#e4e4e7"),
        ("primary", "#2563eb"),
        ("danger", "#dc2626"),
        ("success", "#16a34a"),
    ] {
        let token = proposed(&found, TokenCategory::Colour, name);
        assert_eq!(token.light, light, "{name}");
        // The dark value mirrors lightness: a light background goes dark.
        let dark = parse_colour(token.dark.as_deref().unwrap())
            .unwrap()
            .oklch();
        let lit = parse_colour(light).unwrap().oklch();
        assert!(
            close(dark.l, 1.0 - lit.l, 0.02),
            "{name}: {dark:?} from {lit:?}"
        );
    }
}

#[test]
fn spacing_finds_its_base_and_the_values_off_it() {
    assert_eq!(
        spacing_base(&[(4.0, 1), (8.0, 1), (12.0, 1), (16.0, 1), (24.0, 1)]),
        Some(4.0)
    );
    assert_eq!(
        spacing_base(&[(8.0, 3), (16.0, 2), (24.0, 1), (32.0, 1), (18.0, 1)]),
        Some(8.0)
    );
    assert_eq!(spacing_base(&[(5.0, 1), (7.0, 1), (11.0, 1)]), None);
    assert_eq!(spacing_base(&[]), None);

    let css = [
        rules("padding", "8px", 4),
        rules("padding", "16px", 3),
        rules("margin", "24px", 2),
        rules("gap", "13px", 1),
    ]
    .concat();
    let found = detected("spacing", r#""react":"19""#, &[("a.css", &css)]);
    let spacing = report(&found, TokenCategory::Spacing);
    assert_eq!(spacing.base, Some(8.0));
    assert_eq!(spacing.off_scale, ["spacing:13px"]);
    assert_eq!(spacing.status, CategoryStatus::None);
    // A step per value on the scale; the off-scale value folds into the nearest.
    let two = proposed(&found, TokenCategory::Spacing, "2");
    assert_eq!(two.light, "16px");
    assert_eq!(two.folds, ["spacing:16px", "spacing:13px"]);
    assert_eq!(proposed(&found, TokenCategory::Spacing, "1").light, "8px");
    assert_eq!(proposed(&found, TokenCategory::Spacing, "3").light, "24px");
}

#[test]
fn with_tailwind_hard_coded_spacing_folds_into_its_scale() {
    let page = r#"export const A = () => <div className="p-[16px] m-[13px] p-4 p-2 gap-3" />;"#;
    let found = detected(
        "tw-spacing",
        r#""react":"19","tailwindcss":"4""#,
        &[("a.tsx", page)],
    );
    let spacing = report(&found, TokenCategory::Spacing);
    assert_eq!(spacing.base, Some(4.0));
    assert_eq!(spacing.status, CategoryStatus::NeedsWork);
    let four = found
        .analysis
        .proposal
        .iter()
        .find(|each| each.existing.as_deref() == Some("spacing-4"))
        .unwrap();
    assert_eq!(four.folds, ["spacing:16px"]);
    // 13px is between steps of the default scale: it snaps to 12px, `spacing-3`.
    let three = found
        .analysis
        .proposal
        .iter()
        .find(|each| each.existing.as_deref() == Some("spacing-3"))
        .unwrap();
    assert_eq!(three.folds, ["spacing:13px"]);
}

#[test]
fn type_sizes_snap_to_a_scale_and_weights_round() {
    assert!(close(round_weight(550.0), 600.0, 0.0));
    assert!(close(round_weight(420.0), 400.0, 0.0));
    assert!(close(round_weight(1000.0), 900.0, 0.0));

    // Without Tailwind: the ratio that fits best, from 16px.
    let css = [
        rules("font-size", "13px", 1),
        rules("font-size", "16px", 3),
        rules("font-size", "20px", 1),
        rules("font-size", "25px", 1),
        rules("font-size", "31px", 1),
        rules("font-weight", "550", 2),
        rules("font-weight", "bold", 1),
        rules("line-height", "1.5", 2),
        rules("line-height", "1.52", 1),
        rules("font-family", "'Inter', sans-serif", 3),
    ]
    .concat();
    let found = detected("type", r#""react":"19""#, &[("a.css", &css)]);
    let typography = report(&found, TokenCategory::Typography);
    assert_eq!(typography.scale.as_deref(), Some("1.25"));
    assert_eq!(
        proposed(&found, TokenCategory::Typography, "base").light,
        "16px"
    );
    assert_eq!(
        proposed(&found, TokenCategory::Typography, "lg").light,
        "20px"
    );
    assert_eq!(
        proposed(&found, TokenCategory::Typography, "xl").light,
        "25px"
    );
    assert_eq!(
        proposed(&found, TokenCategory::Typography, "sm").light,
        "13px"
    );
    assert_eq!(
        proposed(&found, TokenCategory::Typography, "2xl").light,
        "31px"
    );
    let semibold = proposed(&found, TokenCategory::Typography, "semibold");
    assert_eq!(semibold.light, "600");
    assert_eq!(semibold.kind, Some(TypeKind::Weight));
    assert_eq!(
        proposed(&found, TokenCategory::Typography, "bold").light,
        "700"
    );
    let normal = proposed(&found, TokenCategory::Typography, "normal");
    assert_eq!(normal.kind, Some(TypeKind::Leading));
    assert_eq!(
        normal.folds,
        ["typography:leading:1.5", "typography:leading:1.52"]
    );
    assert_eq!(
        proposed(&found, TokenCategory::Typography, "sans").light,
        "'Inter', sans-serif"
    );

    // With Tailwind: its own scale.
    let page = r#"export const A = () => <p className="text-[11px] text-[23px] text-sm" />;"#;
    let with_tailwind = detected(
        "tw-type",
        r#""react":"19","tailwindcss":"4""#,
        &[("a.tsx", page)],
    );
    assert_eq!(
        report(&with_tailwind, TokenCategory::Typography)
            .scale
            .as_deref(),
        Some("tailwind")
    );
    for (existing, fold) in [
        ("text-xs", "typography:size:11px"),
        ("text-2xl", "typography:size:23px"),
    ] {
        let token = with_tailwind
            .analysis
            .proposal
            .iter()
            .find(|each| each.existing.as_deref() == Some(existing))
            .unwrap_or_else(|| panic!("{existing}"));
        assert_eq!(token.folds, [fold]);
    }
}

#[test]
fn radii_and_shadows_cluster_into_a_few_levels() {
    let css = [
        rules("border-radius", "6px", 3),
        rules("border-radius", "7px", 1),
        rules("border-radius", "12px", 2),
        rules("border-radius", "9999px", 1),
        rules("box-shadow", "0 1px 2px rgba(0,0,0,.05)", 4),
        rules("box-shadow", "0 1px 3px rgba(0,0,0,.1)", 1),
        rules("box-shadow", "0 10px 30px rgba(0,0,0,.2)", 2),
    ]
    .concat();
    let found = detected("radius", r#""react":"19""#, &[("a.css", &css)]);
    let radius = report(&found, TokenCategory::Radius);
    assert_eq!(radius.groups.len(), 1);
    assert_eq!(radius.groups[0].keeper, "radius:6px");
    assert_eq!(radius.groups[0].members, ["radius:7px"]);
    assert_eq!(
        proposed(&found, TokenCategory::Radius, "md").folds,
        ["radius:6px", "radius:7px"]
    );
    assert_eq!(proposed(&found, TokenCategory::Radius, "xl").light, "12px");
    assert_eq!(
        proposed(&found, TokenCategory::Radius, "full").light,
        "9999px"
    );

    let shadow = report(&found, TokenCategory::Shadow);
    assert_eq!(shadow.groups.len(), 1);
    let small = proposed(&found, TokenCategory::Shadow, "sm");
    assert_eq!(small.light, "0 1px 2px rgba(0,0,0,.05)");
    assert_eq!(small.folds.len(), 2);
    assert_eq!(
        proposed(&found, TokenCategory::Shadow, "lg").light,
        "0 10px 30px rgba(0,0,0,.2)"
    );
}

#[test]
fn a_category_is_good_when_tokens_are_used_and_none_without_any() {
    let css = format!(
        ":root {{ --radius: 8px; }}\n{}{}",
        rules("border-radius", "var(--radius)", 20),
        rules("border-radius", "8px", 1)
    );
    let found = detected("good", r#""react":"19""#, &[("a.css", &css)]);
    assert_eq!(
        report(&found, TokenCategory::Radius).status,
        CategoryStatus::Good
    );
    // Nothing at all for shadows: none, and nothing to propose.
    assert_eq!(
        report(&found, TokenCategory::Shadow).status,
        CategoryStatus::None
    );
    assert!(
        found
            .analysis
            .proposal
            .iter()
            .all(|each| each.category != TokenCategory::Shadow)
    );
    // Every category is reported, in the page order.
    let order: Vec<TokenCategory> = found
        .analysis
        .categories
        .iter()
        .map(|each| each.category)
        .collect();
    assert_eq!(
        order,
        [
            TokenCategory::Colour,
            TokenCategory::Typography,
            TokenCategory::Spacing,
            TokenCategory::Radius,
            TokenCategory::Shadow
        ]
    );
}

#[test]
fn proposed_names_are_unique_within_a_category() {
    let css = [
        rules("background", "#ffffff", 3),
        rules("background", "#fafafa", 2),
        rules("background", "#e5e5e5", 2),
        rules("background", "#d4d4d4", 1),
    ]
    .concat();
    let found = detected("unique", r#""react":"19""#, &[("a.css", &css)]);
    let mut names: Vec<&str> = found
        .analysis
        .proposal
        .iter()
        .filter(|each| each.category == TokenCategory::Colour)
        .map(|each| each.name.as_str())
        .collect();
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), count, "{names:?}");
    assert!(names.iter().all(|name| valid_token_name(name)), "{names:?}");
}

fn is_reserved(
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
}

#[test]
fn proposed_names_never_take_one_the_project_or_tailwind_already_has() {
    let css = "@import \"tailwindcss\";\n@theme inline {\n  --color-primary: var(--primary);\n}\n:root {\n  --primary: #16a34a;\n  --radius-card: 9px;\n}\n.x { fill: #737373; }\n";
    let page = r#"export default () => <p className="bg-[#2563eb] text-[#2563eb] border-[#2563eb] leading-[1.3]">x</p>"#;
    let found = detected(
        "reserved",
        r#""react":"19","tailwindcss":"4""#,
        &[("src/app.css", css), ("src/page.tsx", page)],
    );
    // No new token takes a reserved name.
    for each in found
        .analysis
        .proposal
        .iter()
        .filter(|each| each.existing.is_none())
    {
        assert!(
            !is_reserved(&found, each.category, each.kind, &each.name),
            "{} is taken: {:#?}",
            each.name,
            found.analysis.proposal
        );
    }
    // The blue would be `primary`, but the project has one; the grey would
    // be `neutral-400`, and the line height `tight`, but Tailwind has those.
    let named = |light: &str| {
        found
            .analysis
            .proposal
            .iter()
            .find(|each| each.light == light)
            .unwrap_or_else(|| panic!("no {light} in {:#?}", found.analysis.proposal))
            .name
            .clone()
    };
    assert_eq!(named("#2563eb"), "primary-2");
    assert_eq!(named("#737373"), "neutral-400-2");
    let leading = proposed(&found, TokenCategory::Typography, "tight-2");
    assert_eq!(leading.kind, Some(TypeKind::Leading));
    // What's reserved: the project's own tokens and the variables behind
    // them, by bare name, and Tailwind's defaults.
    for (name, category, kind) in [
        ("primary", TokenCategory::Colour, None),
        ("card", TokenCategory::Radius, None),
        ("neutral-500", TokenCategory::Colour, None),
        ("white", TokenCategory::Colour, None),
        ("md", TokenCategory::Shadow, None),
        ("md", TokenCategory::Radius, None),
        ("sans", TokenCategory::Typography, Some(TypeKind::Family)),
        ("tight", TokenCategory::Typography, Some(TypeKind::Tracking)),
    ] {
        assert!(
            is_reserved(&found, category, kind, name),
            "{name} isn't reserved"
        );
    }
    // Spacing steps are any whole number (`--spacing-13` would change
    // `p-13`), and that rule is listed for the canvas; a name that only
    // parses as a float isn't one.
    assert!(found.analysis.whole_spacing_reserved);
    for (name, taken) in [
        ("13", true),
        ("0", true),
        ("inf", false),
        ("nan", false),
        ("gutter", false),
    ] {
        assert_eq!(
            analyse::is_reserved(&found, TokenCategory::Spacing, None, name),
            taken,
            "{name}"
        );
    }
}

#[test]
fn without_tailwind_only_the_projects_own_names_are_reserved() {
    let css = format!(
        ":root {{ --color-ink: #111111; }}\n{}",
        rules("box-shadow", "0 1px 2px #0000001a", 2)
    );
    let found = detected("reserved-plain", r#""react":"19""#, &[("a.css", &css)]);
    assert!(is_reserved(&found, TokenCategory::Colour, None, "ink"));
    assert!(!is_reserved(
        &found,
        TokenCategory::Colour,
        None,
        "neutral-500"
    ));
    assert!(!found.analysis.whole_spacing_reserved);
    // So a lone shadow is still `md`.
    assert_eq!(proposed(&found, TokenCategory::Shadow, "md").folds.len(), 1);
}

#[test]
fn a_colour_used_only_in_dark_mode_is_proposed_as_a_dark_value() {
    let css = "@import \"tailwindcss\";\n@theme inline {\n  --color-background: var(--background);\n}\n:root { --background: #ffffff; }\n.dark { --background: #0a0a0a; }\n";
    let page = r#"export default () => <p className="text-[#0b0b0b] dark:text-[#0c0c0c] dark:bg-[#0b0b0b] dark:border-[#1e3a8a]">x</p>"#;
    let found = detected(
        "dark-only",
        r#""react":"19","tailwindcss":"4""#,
        &[("src/app.css", css), ("src/page.tsx", page)],
    );
    // Used in both modes, so it's a light value.
    let both = found
        .usages
        .iter()
        .find(|each| each.id == "colour:#0b0b0b")
        .unwrap();
    assert!(!both.dark);
    // Near the background's dark value, so it folds into it, not into the
    // light-mode grey.
    assert_eq!(
        *status_of(&found, "colour:#0c0c0c"),
        UsageStatus::NearDuplicate {
            of: "token:--color-background".to_owned()
        }
    );
    // A new dark-only colour: its value is the dark one, mirrored for light.
    let navy = found
        .analysis
        .proposal
        .iter()
        .find(|each| each.dark.as_deref() == Some("#1e3a8a"))
        .unwrap_or_else(|| panic!("{:#?}", found.analysis.proposal));
    let light = parse_colour(&navy.light).unwrap().oklch();
    let dark = parse_colour("#1e3a8a").unwrap().oklch();
    assert!(close(light.l, 1.0 - dark.l, 0.01), "{light:?}");
    assert_eq!(navy.folds, ["colour:#1e3a8a"]);
    assert!(
        found
            .analysis
            .proposal
            .iter()
            .all(|each| each.light != "#1e3a8a" && each.light != "#0c0c0c"),
        "{:#?}",
        found.analysis.proposal
    );
}
