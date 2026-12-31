//! Detection against throwaway checkouts, one per source row: Tailwind v4
//! with shadcn, a v3 config, plain CSS variables, none at all, and a monorepo.

use std::path::PathBuf;

use super::*;

/// A throwaway checkout holding `files` (path, contents).
fn checkout(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("mergetray-tokens-{}-{name}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&root);
    for (path, contents) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, contents).unwrap();
    }
    root
}

fn token<'a>(found: &'a DesignTokens, name: &str) -> &'a Token {
    found
        .tokens
        .iter()
        .find(|each| each.name == name)
        .unwrap_or_else(|| panic!("no token {name} in {:#?}", found.tokens))
}

fn usage<'a>(found: &'a DesignTokens, id: &str) -> &'a Usage {
    found
        .usages
        .iter()
        .find(|each| each.id == id)
        .unwrap_or_else(|| {
            let ids: Vec<&str> = found.usages.iter().map(|each| each.id.as_str()).collect();
            panic!("no usage {id} in {ids:?}")
        })
}

const V4_CSS: &str = r#"@import "tailwindcss";
@custom-variant dark (&:is(.dark *));

@theme inline {
  --color-background: var(--background);
  --color-foreground: var(--foreground);
  --color-primary: var(--primary);
  --radius-lg: var(--radius);
  --font-sans: var(--font-geist-sans);
}

@theme {
  --color-brand: #0ea5e9;
  --spacing: 0.25rem;
  --shadow-card: 0 1px 2px rgb(0 0 0 / 0.05);
  --text-hero: 3.5rem;
  --font-weight-heavy: 850;
}

:root {
  --radius: 0.625rem;
  --background: oklch(1 0 0);
  --foreground: oklch(0.145 0 0);
  --primary: oklch(0.205 0 0);
}

.dark {
  --background: oklch(0.145 0 0);
  --foreground: oklch(0.985 0 0);
  --primary: oklch(0.922 0 0);
}

/* A comment with #ffffff in it. */
body {
  color: #333333;
  padding: 13px;
}

.card {
  border-radius: 6px;
  box-shadow: 0 4px 12px rgba(0, 0, 0, 0.1);
  background: var(--background);
}
"#;

const V4_PAGE: &str = r##"export default function Page() {
  return (
    <main className="bg-background text-foreground p-4 dark:bg-[#0a0a0a]">
      <h1 className="text-[13px] font-semibold text-[#333] rounded-[6px] shadow-[0_1px_2px_#0000001a]">Hi</h1>
      <p
        className="bg-slate-500 p-[13px] mt-[16px] leading-[1.4] tracking-[-0.01em] text-hero"
        style={{ color: "#343434", padding: 12 }}
      >
        x
      </p>
    </main>
  );
}
"##;

fn v4_checkout(name: &str) -> PathBuf {
    checkout(
        name,
        &[
            (
                "package.json",
                r#"{"dependencies":{"next":"16","react":"19"},"devDependencies":{"tailwindcss":"4"}}"#,
            ),
            ("components.json", "{}"),
            ("src/app/globals.css", V4_CSS),
            ("src/app/page.tsx", V4_PAGE),
            (
                "src/app/page.test.tsx",
                r#"it("", () => render(<p className="text-[#ff0000]" />));"#,
            ),
            ("public/logo.svg", r##"<svg fill="#ff00ff"></svg>"##),
            ("node_modules/x/index.css", "a { color: #00ff00; }"),
        ],
    )
}

#[test]
fn a_tailwind_v4_app_with_shadcn_reads_its_theme_with_light_and_dark() {
    let found = detect(&v4_checkout("v4"));
    assert!(found.tailwind);
    assert!(!found.truncated);
    assert_eq!(found.modes, Modes::Both);
    assert!(
        found
            .sources
            .iter()
            .any(|source| source.kind == TokenSourceKind::TailwindTheme
                && source.file == "src/app/globals.css"),
        "{:?}",
        found.sources
    );

    let background = token(&found, "--color-background");
    assert_eq!(background.category, TokenCategory::Colour);
    assert_eq!(background.light.as_deref(), Some("oklch(1 0 0)"));
    assert_eq!(background.dark.as_deref(), Some("oklch(0.145 0 0)"));
    assert_eq!(background.file, "src/app/globals.css");
    assert_eq!(background.line, 5);

    let brand = token(&found, "--color-brand");
    assert_eq!(brand.light.as_deref(), Some("#0ea5e9"));
    assert_eq!(brand.dark, None);

    let radius = token(&found, "--radius-lg");
    assert_eq!(radius.category, TokenCategory::Radius);
    assert_eq!(radius.light.as_deref(), Some("0.625rem"));

    let hero = token(&found, "--text-hero");
    assert_eq!(hero.category, TokenCategory::Typography);
    assert_eq!(hero.kind, Some(TypeKind::Size));
    assert_eq!(
        token(&found, "--font-weight-heavy").kind,
        Some(TypeKind::Weight)
    );
    assert_eq!(token(&found, "--font-sans").kind, Some(TypeKind::Family));
    assert_eq!(
        token(&found, "--shadow-card").category,
        TokenCategory::Shadow
    );

    // The shadcn variables behind the theme aren't tokens of their own.
    assert!(found.tokens.iter().all(|each| each.name != "--background"));
    // `--spacing` is the base of the spacing scale.
    assert_eq!(token(&found, "--spacing").category, TokenCategory::Spacing);
}

#[test]
fn a_dark_override_of_a_theme_variable_is_its_dark_value() {
    let found = detect(&checkout(
        "v4-dark-override",
        &[
            ("package.json", r#"{"devDependencies":{"tailwindcss":"4"}}"#),
            (
                "src/app.css",
                "@import \"tailwindcss\";\n@theme {\n  --color-surface: #fff;\n  --color-ink: var(--ink);\n}\n:root { --ink: #111; }\n.dark {\n  --color-surface: #111;\n  --ink: #eee;\n}\n",
            ),
        ],
    ));
    let surface = token(&found, "--color-surface");
    assert_eq!(surface.light.as_deref(), Some("#fff"));
    assert_eq!(surface.dark.as_deref(), Some("#111"));
    // Still followed through variables, in dark.
    let ink = token(&found, "--color-ink");
    assert_eq!(ink.light.as_deref(), Some("#111"));
    assert_eq!(ink.dark.as_deref(), Some("#eee"));
    assert_eq!(found.modes, Modes::Both);
    assert_eq!(
        found
            .tokens
            .iter()
            .filter(|each| each.name == "--color-surface")
            .count(),
        1
    );
}

#[test]
fn a_tailwind_v4_app_has_its_hard_coded_values_found_and_its_tokens_used() {
    let found = detect(&v4_checkout("v4-usage"));

    // `#333333` in CSS and `text-[#333]` in a class are the same value.
    let grey = usage(&found, "colour:#333333");
    assert_eq!(grey.count, 2);
    assert_eq!(grey.status, UsageStatus::HardCoded);
    assert_eq!(grey.raw, "#333333");
    assert!(
        grey.roles
            .iter()
            .any(|role| role.role == Role::Text && role.count == 2)
    );
    assert!(
        grey.places
            .iter()
            .any(|place| place.file == "src/app/globals.css" && place.line == 35)
    );
    assert!(
        grey.places
            .iter()
            .any(|place| place.file == "src/app/page.tsx" && place.line == 4)
    );
    assert!(grey.oklch.is_some());

    // Inline styles count too.
    assert_eq!(usage(&found, "colour:#343434").count, 1);
    assert_eq!(usage(&found, "spacing:12px").count, 1);
    // `p-[13px]` and `padding: 13px`.
    let thirteen = usage(&found, "spacing:13px");
    assert_eq!(thirteen.count, 2);
    assert_eq!(thirteen.amount, Some(13.0));
    assert_eq!(usage(&found, "spacing:16px").count, 1);
    assert_eq!(usage(&found, "typography:size:13px").count, 1);
    assert_eq!(usage(&found, "typography:leading:1.4").count, 1);
    assert_eq!(usage(&found, "typography:tracking:-0.01em").count, 1);
    assert_eq!(usage(&found, "radius:6px").count, 2);
    assert_eq!(
        usage(&found, "shadow:0 4px 12px rgba(0, 0, 0, 0.1)").count,
        1
    );
    assert_eq!(usage(&found, "shadow:0 1px 2px #0000001a").count, 1);

    // Under `dark:` only.
    let night = usage(&found, "colour:#0a0a0a");
    assert!(night.dark);
    assert!(night.roles.iter().any(|role| role.role == Role::Background));
    assert!(!grey.dark);

    // Theme tokens, `var()` and Tailwind's own scales are tokenised.
    let background = usage(&found, "token:--color-background");
    assert_eq!(
        background.status,
        UsageStatus::Tokenised {
            token: "--color-background".to_owned()
        }
    );
    // `bg-background` and `var(--background)`.
    assert_eq!(background.count, 2);
    assert_eq!(token(&found, "--color-background").count, 2);
    assert_eq!(usage(&found, "token:--text-hero").count, 1);
    let four = usage(&found, "token:spacing-4");
    assert_eq!(four.category, TokenCategory::Spacing);
    assert_eq!(four.amount, Some(16.0));
    assert_eq!(
        usage(&found, "token:slate-500").category,
        TokenCategory::Colour
    );
    assert_eq!(
        usage(&found, "token:font-semibold").kind,
        Some(TypeKind::Weight)
    );

    // Tests, SVGs, dependencies and comments are skipped.
    for skipped in [
        "colour:#ff0000",
        "colour:#ff00ff",
        "colour:#00ff00",
        "colour:#ffffff",
    ] {
        assert!(
            found.usages.iter().all(|each| each.id != skipped),
            "{skipped}"
        );
    }
    // Theme declarations aren't hard-coded values.
    assert!(found.usages.iter().all(|each| each.id != "colour:#0ea5e9"));
}

#[test]
fn a_tailwind_v3_config_is_read_statically_and_dynamic_values_are_reported_unread() {
    let root = checkout(
        "v3",
        &[
            (
                "package.json",
                r#"{"dependencies":{"react":"18"},"devDependencies":{"tailwindcss":"3.4"}}"#,
            ),
            (
                "tailwind.config.js",
                r##"const plugin = require("tailwindcss/plugin");
const colors = require("tailwindcss/colors");

module.exports = {
  content: ["./src/**/*.{js,tsx}"],
  darkMode: "class",
  theme: {
    extend: {
      colors: {
        brand: { DEFAULT: "#1d4ed8", 50: "#eff6ff" },
        surface: "hsl(var(--surface))",
        accent: colors.amber,
      },
      spacing: { gutter: "18px" },
      borderRadius: { card: "10px" },
      fontFamily: { display: ["Inter", "sans-serif"] },
      fontSize: { hero: ["48px", { lineHeight: "1.1" }] },
      boxShadow: { soft: "0 2px 8px rgba(0,0,0,.08)" },
      // A comment: { colors: "#fff" }
    },
  },
  plugins: [plugin(() => {})],
};
"##,
            ),
            (
                "src/index.css",
                "@tailwind base;\n:root { --surface: 210 40% 98%; }\n.dark { --surface: 222 47% 11%; }\n",
            ),
            (
                "src/App.tsx",
                r#"export const App = () => <div className="bg-brand p-gutter rounded-card text-[#123456]" />;"#,
            ),
        ],
    );
    let found = detect(&root);
    assert!(found.tailwind);
    assert!(
        found
            .sources
            .iter()
            .any(|source| source.kind == TokenSourceKind::TailwindConfig
                && source.file == "tailwind.config.js")
    );
    let brand = token(&found, "brand");
    assert_eq!(brand.category, TokenCategory::Colour);
    assert_eq!(brand.light.as_deref(), Some("#1d4ed8"));
    assert_eq!(brand.source, TokenSourceKind::TailwindConfig);
    assert_eq!(brand.line, 10);
    assert_eq!(token(&found, "brand-50").light.as_deref(), Some("#eff6ff"));
    let surface = token(&found, "surface");
    assert_eq!(surface.light.as_deref(), Some("hsl(210 40% 98%)"));
    assert_eq!(surface.dark.as_deref(), Some("hsl(222 47% 11%)"));
    assert_eq!(token(&found, "gutter").category, TokenCategory::Spacing);
    assert_eq!(token(&found, "card").category, TokenCategory::Radius);
    let display = token(&found, "display");
    assert_eq!(display.kind, Some(TypeKind::Family));
    assert_eq!(display.light.as_deref(), Some("Inter, sans-serif"));
    assert_eq!(token(&found, "hero").light.as_deref(), Some("48px"));
    assert_eq!(token(&found, "soft").category, TokenCategory::Shadow);
    // `colors.amber` can't be read without running the config.
    assert!(
        found
            .unread
            .iter()
            .any(|unread| unread.key == "theme.extend.colors.accent"
                && unread.file == "tailwind.config.js"),
        "{:?}",
        found.unread
    );
    assert!(found.tokens.iter().all(|each| each.name != "accent"));
    // The variable behind `surface` isn't a token of its own.
    assert!(found.tokens.iter().all(|each| each.name != "--surface"));
    assert_eq!(found.modes, Modes::Both);

    assert_eq!(usage(&found, "token:brand").count, 1);
    assert_eq!(usage(&found, "token:gutter").count, 1);
    assert_eq!(usage(&found, "token:card").count, 1);
    assert_eq!(usage(&found, "colour:#123456").count, 1);
}

#[test]
fn plain_css_variables_are_tokens_by_their_value_and_name() {
    let root = checkout(
        "css-vars",
        &[
            ("package.json", r#"{"dependencies":{"react":"19"}}"#),
            (
                "src/styles.css",
                r#":root {
  --brand: #ff6600;
  --space-2: 8px;
  --radius-md: 6px;
  --font-body: "Inter", sans-serif;
  --shadow-1: 0 1px 3px rgba(0, 0, 0, 0.2);
}

@media (prefers-color-scheme: dark) {
  :root {
    --brand: #ff8833;
  }
}

.btn {
  color: var(--brand);
  padding: 8px 13px;
  margin: 0 auto;
  border-radius: 4px;
  font-size: 15px;
  font-weight: 550;
  font-family: Georgia, serif;
  border: 1px solid #DDD;
}
"#,
            ),
            (
                "src/App.jsx",
                r#"export const App = () => <div className="p-[3px]" style={{ fontSize: "14px", borderRadius: 8, margin: "0 auto" }} />;"#,
            ),
        ],
    );
    let found = detect(&root);
    assert!(!found.tailwind);
    assert_eq!(found.modes, Modes::Both);
    let brand = token(&found, "--brand");
    assert_eq!(brand.category, TokenCategory::Colour);
    assert_eq!(brand.light.as_deref(), Some("#ff6600"));
    assert_eq!(brand.dark.as_deref(), Some("#ff8833"));
    assert_eq!(brand.source, TokenSourceKind::CssVariables);
    assert_eq!(token(&found, "--space-2").category, TokenCategory::Spacing);
    assert_eq!(token(&found, "--radius-md").category, TokenCategory::Radius);
    assert_eq!(token(&found, "--font-body").kind, Some(TypeKind::Family));
    assert_eq!(token(&found, "--shadow-1").category, TokenCategory::Shadow);

    assert_eq!(usage(&found, "token:--brand").count, 1);
    assert_eq!(usage(&found, "spacing:8px").count, 1);
    assert_eq!(usage(&found, "spacing:13px").count, 1);
    assert!(found.usages.iter().all(|each| each.id != "spacing:0px"));
    assert_eq!(usage(&found, "radius:4px").count, 1);
    assert_eq!(usage(&found, "radius:8px").count, 1);
    assert_eq!(usage(&found, "typography:size:15px").count, 1);
    assert_eq!(usage(&found, "typography:size:14px").count, 1);
    assert_eq!(usage(&found, "typography:weight:550").count, 1);
    assert_eq!(usage(&found, "typography:family:Georgia, serif").count, 1);
    let border = usage(&found, "colour:#dddddd");
    assert!(border.roles.iter().any(|role| role.role == Role::Border));
    assert_eq!(border.raw, "#DDD");
    // Without Tailwind, a class is just a class.
    assert!(found.usages.iter().all(|each| each.id != "spacing:3px"));
}

#[test]
fn an_app_with_no_tokens_has_only_hard_coded_values() {
    let root = checkout(
        "none",
        &[
            ("package.json", r#"{"dependencies":{"react":"19"}}"#),
            (
                "src/app.css",
                ".a { background-color: rgb(255 255 255); color: hsl(0 0% 20%); }\n.b { background: #fff url(x.png); }\n",
            ),
        ],
    );
    let found = detect(&root);
    assert!(found.tokens.is_empty());
    assert_eq!(found.modes, Modes::None);
    let white = usage(&found, "colour:#ffffff");
    assert_eq!(white.count, 2);
    assert!(
        white
            .roles
            .iter()
            .any(|role| role.role == Role::Background && role.count == 2)
    );
    assert_eq!(usage(&found, "colour:#333333").count, 1);

    let empty = detect(&checkout("empty", &[]));
    assert!(empty.tokens.is_empty() && empty.usages.is_empty());
}

#[test]
fn a_monorepo_reads_tokens_and_usages_from_every_package() {
    let root = checkout(
        "monorepo",
        &[
            ("package.json", r#"{"private":true}"#),
            (
                "pnpm-workspace.yaml",
                "packages:\n  - apps/*\n  - packages/*\n",
            ),
            (
                "packages/ui/package.json",
                r#"{"dependencies":{"react":"19"},"devDependencies":{"tailwindcss":"4"}}"#,
            ),
            (
                "packages/ui/src/theme.css",
                "@theme {\n  --color-ink: #111827;\n}\n",
            ),
            ("apps/web/package.json", r#"{"dependencies":{"next":"16"}}"#),
            (
                "apps/web/src/page.tsx",
                r#"export default () => <p className="text-ink p-[10px]" />;"#,
            ),
        ],
    );
    let found = detect(&root);
    assert!(found.tailwind);
    assert_eq!(
        token(&found, "--color-ink").file,
        "packages/ui/src/theme.css"
    );
    let ink = usage(&found, "token:--color-ink");
    assert_eq!(ink.places[0].file, "apps/web/src/page.tsx");
    assert_eq!(usage(&found, "spacing:10px").count, 1);
}

#[test]
fn places_are_capped_but_counts_are_not() {
    let css: String = (0..80).map(|_| ".a { color: #abcdef; }\n").collect();
    let root = checkout("capped", &[("a.css", &css)]);
    let found = detect(&root);
    let used = usage(&found, "colour:#abcdef");
    assert_eq!(used.count, 80);
    assert_eq!(used.places.len(), MOST_PLACES);
}
