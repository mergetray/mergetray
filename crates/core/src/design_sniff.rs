//! A quick, local look at a checkout, before any agent: which stack it's
//! built with, and whether it already has UI components to bring into the
//! Design canvas. Table-driven per stack, so adding one is a row.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// What a checkout looks like for the Design canvas's design system.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignSniff {
    /// The stack, by name (such as `Next.js`, `Vue` or `SwiftUI`), when one is recognized.
    pub stack: Option<String>,
    /// How many components it has.
    pub count: u32,
    /// A few of their names, the likeliest building blocks first.
    pub names: Vec<String>,
    /// Every one, by its folder: what the Design canvas lists while an agent
    /// brings them in.
    pub components: Vec<SniffedComponent>,
    /// Storybook stories, a sign of a component library.
    pub stories: u32,
    /// It uses shadcn (a `components.json`).
    pub shadcn: bool,
    /// It already describes its design system in `.mergetray/`.
    pub described: bool,
    /// In a monorepo, the workspace packages with a recognized UI stack.
    /// Empty for single-package repositories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<SniffedPackage>,
}

/// A workspace package in a monorepo that has a recognized UI stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SniffedPackage {
    /// Path from the repository root, using `/` (such as `packages/components`).
    pub path: String,
    /// The package's recognized stack (`Next.js`, `React`, etc.).
    pub stack: String,
    /// How many components it has.
    pub count: u32,
    /// A few of their names, the likeliest building blocks first.
    pub names: Vec<String>,
    /// Every one in this package, by its folder, capped at `MOST_LISTED`.
    pub components: Vec<SniffedComponent>,
    /// Storybook stories in this package.
    pub stories: u32,
    /// This package has a `components.json`.
    pub shadcn: bool,
    /// This package already describes its design system in `.mergetray/`.
    pub described: bool,
    /// Whether this path looks like a shared components package (default scope).
    pub shared: bool,
}

/// A component found in the checkout, and the folder it's in (`ui`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SniffedComponent {
    pub name: String,
    pub folder: String,
}

/// How a stack's components look on disk.
#[derive(Clone, Copy)]
enum Kind {
    /// React-like: `.tsx`/`.jsx` files in a components folder, or ones named
    /// and exporting a component named in `PascalCase`.
    Jsx,
    /// Single-file components (`.vue`, `.svelte`), less route files.
    SingleFile(&'static str),
    /// Angular: `*.component.ts`.
    Angular,
    /// `SwiftUI`: structs that are a `View`.
    SwiftUi,
}

/// A stack: its name, what in a checkout says it's this one, and how its
/// components look. The first row that matches wins, so frameworks come
/// before the libraries they're built on.
struct Stack {
    name: &'static str,
    /// Any of these packages in `package.json`.
    packages: &'static [&'static str],
    /// Any of these at the root (a name, or `*.ext` for a name ending so).
    files: &'static [&'static str],
    kind: Kind,
}

const STACKS: &[Stack] = &[
    Stack {
        name: "Next.js",
        packages: &["next"],
        files: &[],
        kind: Kind::Jsx,
    },
    Stack {
        name: "Nuxt",
        packages: &["nuxt"],
        files: &[],
        kind: Kind::SingleFile("vue"),
    },
    Stack {
        name: "SvelteKit",
        packages: &["@sveltejs/kit"],
        files: &[],
        kind: Kind::SingleFile("svelte"),
    },
    Stack {
        name: "Angular",
        packages: &["@angular/core"],
        files: &[],
        kind: Kind::Angular,
    },
    Stack {
        name: "Vue",
        packages: &["vue"],
        files: &[],
        kind: Kind::SingleFile("vue"),
    },
    Stack {
        name: "Svelte",
        packages: &["svelte"],
        files: &[],
        kind: Kind::SingleFile("svelte"),
    },
    Stack {
        name: "Solid",
        packages: &["solid-js"],
        files: &[],
        kind: Kind::Jsx,
    },
    Stack {
        name: "React",
        packages: &["react"],
        files: &[],
        kind: Kind::Jsx,
    },
    Stack {
        name: "SwiftUI",
        packages: &[],
        files: &["Package.swift", "*.xcodeproj", "*.xcworkspace"],
        kind: Kind::SwiftUi,
    },
];

/// Folders that hold dependencies, builds or caches, never the app's own components.
const SKIPPED: &[&str] = &[
    "node_modules",
    "dist",
    "build",
    "out",
    "coverage",
    "vendor",
    "target",
    "Pods",
    "DerivedData",
];
/// Folders that say what's in them is a component.
const COMPONENT_FOLDERS: &[&str] = &["components", "ui", "primitives"];
/// Folders whose files are a stack's pages or layouts, not components, unless
/// they're in a components folder below it (`app/components/ui`).
const ROUTE_FOLDERS: &[&str] = &["pages", "routes", "layouts", "app"];
/// The files that are a route's module wherever they are below an `app` or
/// `pages` folder: Next's App Router special files, and Remix's root.
const ROUTE_FILES: &[&str] = &[
    "page",
    "layout",
    "route",
    "template",
    "loading",
    "error",
    "global-error",
    "not-found",
    "global-not-found",
    "forbidden",
    "unauthorized",
    "default",
    "head",
    "root",
];
pub(crate) const MOST_FILES: usize = 20_000;
const MOST_NAMES: usize = 6;
const MOST_LISTED: usize = 500;

pub(crate) fn sniff(root: &Path) -> DesignSniff {
    let workspaces = workspace_dirs(root);
    if !workspaces.is_empty()
        && let Some(found) = sniff_workspace(root, &workspaces)
    {
        return found;
    }
    let Some(stack) = stack_of(root) else {
        return DesignSniff::default();
    };
    let mut found = sniff_dir(root, stack);
    if !workspaces.is_empty() {
        found.shadcn |= workspaces
            .iter()
            .any(|(_, dir)| dir.join("components.json").is_file());
        found.described |= workspaces.iter().any(|(_, dir)| has_mergetray(dir));
    }
    found
}

/// Sniffs a single directory whose UI `stack` is already known.
fn sniff_dir(root: &Path, stack: &'static Stack) -> DesignSniff {
    let mut files = Vec::new();
    walk(root, 0, &mut files);
    let mut stories = 0_u32;
    // Each component's name, whether it's in a ui folder (shown first), and its folder.
    let mut found: Vec<(bool, String, String)> = Vec::new();
    for path in &files {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.contains(".stories.") {
            stories = stories.saturating_add(1);
            continue;
        }
        if [".test.", ".spec.", ".design.", ".d.ts"]
            .iter()
            .any(|part| name.contains(part))
        {
            continue;
        }
        let folders: Vec<&str> = path
            .parent()
            .and_then(|parent| parent.strip_prefix(root).ok())
            .map_or_default(|relative| relative.iter().filter_map(|part| part.to_str()).collect());
        let folder = folders.last().copied().unwrap_or_default();
        for each in components_in(stack.kind, path, name, &folders) {
            let in_ui = folders.contains(&"ui");
            if !found.iter().any(|(_, known, _)| *known == each) {
                found.push((in_ui, each, folder.to_owned()));
            }
        }
    }
    // A ui folder's first: the building blocks. Then the rest, each by name.
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    // Every one, as the canvas lists them: ui first, then each folder, by name.
    let mut components: Vec<SniffedComponent> = found
        .iter()
        .map(|(_, name, folder)| SniffedComponent {
            name: name.clone(),
            folder: folder.clone(),
        })
        .collect();
    components.sort_by(|a, b| {
        (b.folder == "ui")
            .cmp(&(a.folder == "ui"))
            .then_with(|| a.folder.cmp(&b.folder))
            .then_with(|| a.name.cmp(&b.name))
    });
    components.truncate(MOST_LISTED);
    DesignSniff {
        stack: Some(stack.name.to_owned()),
        count: u32::try_from(found.len()).unwrap_or(u32::MAX),
        names: found
            .into_iter()
            .take(MOST_NAMES)
            .map(|(_, name, _)| name)
            .collect(),
        components,
        stories,
        shadcn: root.join("components.json").is_file(),
        described: has_mergetray(root),
        packages: Vec::new(),
    }
}

/// Sniffs every workspace package with a recognized UI stack, returning `None`
/// when none of the workspace packages has one.
fn sniff_workspace(root: &Path, workspaces: &[(String, PathBuf)]) -> Option<DesignSniff> {
    let mut packages = Vec::new();
    let mut best_stack: Option<(usize, &'static str)> = None;
    for (rel_path, dir) in workspaces {
        let Some(stack) = stack_of(dir) else {
            continue;
        };
        let rank = stack_rank(stack.name);
        if best_stack.is_none_or(|(best, _)| rank < best) {
            best_stack = Some((rank, stack.name));
        }
        let found = sniff_dir(dir, stack);
        packages.push(SniffedPackage {
            shared: is_shared_components_package(rel_path),
            path: rel_path.clone(),
            stack: stack.name.to_owned(),
            count: found.count,
            names: found.names,
            components: found.components,
            stories: found.stories,
            shadcn: found.shadcn,
            described: found.described,
        });
    }
    let (_, stack) = best_stack?;
    // Shared component packages first, then by relative path.
    packages.sort_by(|a, b| b.shared.cmp(&a.shared).then_with(|| a.path.cmp(&b.path)));
    let mut count = 0_u32;
    let mut stories = 0_u32;
    let mut names = Vec::new();
    let mut components: Vec<SniffedComponent> = Vec::new();
    for pkg in &packages {
        count = count.saturating_add(pkg.count);
        stories = stories.saturating_add(pkg.stories);
        for name in &pkg.names {
            if names.len() < MOST_NAMES && !names.contains(name) {
                names.push(name.clone());
            }
        }
        for component in &pkg.components {
            if components.len() < MOST_LISTED && !components.contains(component) {
                components.push(component.clone());
            }
        }
    }
    let shadcn = root.join("components.json").is_file()
        || workspaces
            .iter()
            .any(|(_, dir)| dir.join("components.json").is_file());
    let described = has_mergetray(root) || workspaces.iter().any(|(_, dir)| has_mergetray(dir));
    Some(DesignSniff {
        stack: Some(stack.to_owned()),
        count,
        names,
        components,
        stories,
        shadcn,
        described,
        packages,
    })
}

fn has_mergetray(dir: &Path) -> bool {
    ["library.ts", "library.js"]
        .iter()
        .any(|file| dir.join(".mergetray").join(file).is_file())
}

fn stack_rank(name: &str) -> usize {
    STACKS
        .iter()
        .position(|stack| stack.name == name)
        .unwrap_or(usize::MAX)
}

/// Whether a workspace package path looks like a shared components package
/// (`packages/components`, `packages/ui`, `libs/design-system`) rather than an
/// app (`apps/next`).
fn is_shared_components_package(rel_path: &str) -> bool {
    let first = rel_path.split('/').next().unwrap_or_default();
    if matches!(
        first.to_ascii_lowercase().as_str(),
        "app" | "apps" | "examples" | "docs"
    ) {
        return false;
    }
    let last = rel_path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        last.as_str(),
        "components"
            | "ui"
            | "design-system"
            | "design_system"
            | "primitives"
            | "component-library"
            | "ui-kit"
            | "uikit"
    ) || last.ends_with("-ui")
        || last.ends_with("_ui")
        || last.ends_with("-components")
        || last.ends_with("_components")
        || last.ends_with("-design-system")
}

#[derive(Deserialize)]
struct PnpmWorkspace {
    #[serde(default)]
    packages: Vec<String>,
}

/// Workspace glob patterns from `pnpm-workspace.yaml` or root `package.json`.
fn workspace_patterns(root: &Path) -> Vec<String> {
    if let Ok(text) = std::fs::read_to_string(root.join("pnpm-workspace.yaml"))
        && let Ok(parsed) = serde_yaml_ng::from_str::<PnpmWorkspace>(&text)
        && !parsed.packages.is_empty()
    {
        return parsed.packages;
    }
    let Ok(text) = std::fs::read_to_string(root.join("package.json")) else {
        return Vec::new();
    };
    let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let list = match manifest.get("workspaces") {
        Some(serde_json::Value::Array(items)) => Some(items),
        Some(serde_json::Value::Object(map)) => {
            map.get("packages").and_then(serde_json::Value::as_array)
        }
        _ => None,
    };
    list.map_or_default(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect()
    })
}

/// Normalizes a workspace glob pattern relative to the repo root, returning
/// `None` if it is empty or tries to escape the repository.
fn clean_pattern(raw: &str) -> Option<&str> {
    let trimmed = raw.trim().trim_start_matches("./").trim_end_matches('/');
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split('/').any(|part| part == "..")
    {
        return None;
    }
    Some(trimmed)
}

/// Resolves workspace package directories declared in `pnpm-workspace.yaml` or
/// `package.json#workspaces`, returning `(posix_relative_path, path)` pairs.
fn workspace_dirs(root: &Path) -> Vec<(String, PathBuf)> {
    let raw = workspace_patterns(root);
    if raw.is_empty() {
        return Vec::new();
    }
    let Some(root_str) = root.to_str() else {
        return Vec::new();
    };
    let escaped_root = glob::Pattern::escape(root_str);
    let mut includes = Vec::new();
    let mut excludes = Vec::new();
    for entry in &raw {
        if let Some(negated) = entry.trim().strip_prefix('!') {
            if let Some(pattern) = clean_pattern(negated)
                && let Ok(compiled) = glob::Pattern::new(pattern)
            {
                excludes.push(compiled);
            }
        } else if let Some(pattern) = clean_pattern(entry) {
            includes.push(pattern);
        }
    }
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    for pattern in includes {
        let full = format!("{escaped_root}/{pattern}");
        let Ok(paths) = glob::glob(&full) else {
            continue;
        };
        for path in paths.flatten() {
            if !path.is_dir() || path == root {
                continue;
            }
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let parts: Option<Vec<&str>> = relative.iter().map(|part| part.to_str()).collect();
            let Some(parts) = parts else {
                continue;
            };
            if parts.is_empty()
                || parts
                    .iter()
                    .any(|part| part.starts_with('.') || SKIPPED.contains(part))
            {
                continue;
            }
            let rel_posix = parts.join("/");
            if excludes.iter().any(|rule| rule.matches(&rel_posix)) {
                continue;
            }
            let _prev = found.insert(rel_posix, path);
        }
    }
    found.into_iter().collect()
}

/// The checkout's stack by name (`Next.js`), when one is recognized.
pub(crate) fn stack_name(root: &Path) -> Option<&'static str> {
    if let Some(stack) = stack_of(root) {
        return Some(stack.name);
    }
    workspace_dirs(root)
        .iter()
        .filter_map(|(_, dir)| stack_of(dir))
        .min_by_key(|stack| stack_rank(stack.name))
        .map(|stack| stack.name)
}

/// The checkout's stack: the first row whose package or file it has.
fn stack_of(root: &Path) -> Option<&'static Stack> {
    let packages: Vec<String> = std::fs::read_to_string(root.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .map_or_default(|manifest| {
            ["dependencies", "devDependencies", "peerDependencies"]
                .iter()
                .filter_map(|key| manifest.get(key).and_then(serde_json::Value::as_object))
                .flat_map(|deps| deps.keys().cloned())
                .collect()
        });
    let entries: Vec<String> = std::fs::read_dir(root).map_or_default(|read| {
        read.flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect()
    });
    let has_file = |wanted: &str| match wanted.strip_prefix('*') {
        Some(ending) => entries.iter().any(|entry| entry.ends_with(ending)),
        None => entries.iter().any(|entry| entry == wanted),
    };
    STACKS.iter().find(|stack| {
        stack
            .packages
            .iter()
            .any(|package| packages.iter().any(|known| known == package))
            || stack.files.iter().any(|file| has_file(file))
    })
}

/// Every file under `dir`, skipping dependencies, builds and hidden folders.
pub(crate) fn walk(dir: &Path, depth: u32, files: &mut Vec<PathBuf>) {
    if depth > 12 || files.len() >= MOST_FILES {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if !name.starts_with('.') && !SKIPPED.contains(&name) {
                walk(&entry.path(), depth.saturating_add(1), files);
            }
        } else if kind.is_file() && files.len() < MOST_FILES {
            files.push(entry.path());
        }
    }
}

/// Whether the nearest folder that says what its files are is a components
/// folder (`true`), a route folder (`false`), or neither (`None`): in
/// `app/components/ui`, it's `ui`.
fn nearest_says_component(folders: &[&str]) -> Option<bool> {
    folders.iter().rev().find_map(|folder| {
        if COMPONENT_FOLDERS.contains(folder) {
            Some(true)
        } else if ROUTE_FOLDERS.contains(folder) {
            Some(false)
        } else {
            None
        }
    })
}

/// Whether a file, by its name, is a route's own module: `+page.svelte`, or
/// `page.tsx` and the other App Router special files below `app` or `pages`.
fn is_route_module(stem: &str, folders: &[&str]) -> bool {
    stem.starts_with('+')
        || (folders
            .iter()
            .any(|folder| ["app", "pages"].contains(folder))
            && ROUTE_FILES.contains(&stem))
}

/// The components a file defines, by name.
fn components_in(kind: Kind, path: &Path, name: &str, folders: &[&str]) -> Vec<String> {
    let nearest = nearest_says_component(folders);
    match kind {
        Kind::Jsx => {
            let Some(stem) = name
                .strip_suffix(".tsx")
                .or_else(|| name.strip_suffix(".jsx"))
            else {
                return Vec::new();
            };
            if stem == "index" || is_route_module(stem, folders) {
                return Vec::new();
            }
            let named = stem.chars().next().is_some_and(char::is_uppercase);
            let counts = nearest == Some(true)
                || (named
                    && std::fs::read_to_string(path).is_ok_and(|text| exports_component(&text)));
            if counts {
                vec![pascal(stem)]
            } else {
                Vec::new()
            }
        }
        Kind::SingleFile(extension) => {
            let Some(stem) = name.strip_suffix(&format!(".{extension}")) else {
                return Vec::new();
            };
            if is_route_module(stem, folders) || nearest == Some(false) {
                return Vec::new();
            }
            vec![pascal(stem)]
        }
        Kind::Angular => name
            .strip_suffix(".component.ts")
            .map_or_default(|stem| vec![pascal(stem)]),
        Kind::SwiftUi => {
            if path
                .extension()
                .is_none_or(|extension| extension != "swift")
            {
                return Vec::new();
            }
            std::fs::read_to_string(path).map_or_default(|text| views_in(&text))
        }
    }
}

/// Whether source exports something named in `PascalCase`: `export function
/// Button`, `export const Card =`, `export default class Panel`.
fn exports_component(text: &str) -> bool {
    let words: Vec<&str> = text
        .split(|letter: char| !(letter.is_alphanumeric() || letter == '_' || letter == '$'))
        .filter(|word| !word.is_empty())
        .collect();
    words.windows(4).any(|window| {
        let [first, second, third, fourth] = window else {
            return false;
        };
        if *first != "export" {
            return false;
        }
        let (keyword, named) = if ["default", "async"].contains(second) {
            (*third, *fourth)
        } else {
            (*second, *third)
        };
        ["function", "const", "class", "let"].contains(&keyword)
            && named.chars().next().is_some_and(char::is_uppercase)
    })
}

/// The `SwiftUI` views a file declares: `struct Badge: View`, in any position
/// among what it conforms to.
fn views_in(text: &str) -> Vec<String> {
    let mut views = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("struct ") {
        rest = rest.get(at + "struct ".len()..).unwrap_or_default();
        let name: String = rest
            .chars()
            .take_while(|letter| letter.is_alphanumeric() || *letter == '_')
            .collect();
        let after = rest.get(name.len()..).unwrap_or_default().trim_start();
        let Some(conforms) = after.strip_prefix(':') else {
            continue;
        };
        let list = conforms.split(['{', '\n']).next().unwrap_or_default();
        if !name.is_empty() && list.split(',').any(|each| each.trim() == "View") {
            views.push(name);
        }
    }
    views
}

/// `status-dot` as `StatusDot`; `BaseButton` as it is.
fn pascal(stem: &str) -> String {
    stem.split(['-', '_', '.', ' '])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut letters = part.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A throwaway checkout holding `files` (path, contents).
    fn checkout(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("mergetray-sniff-{}-{name}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&root);
        for (path, contents) in files {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, contents).unwrap();
        }
        root
    }

    const NEXT: &str = r#"{"dependencies":{"next":"16.5.3","react":"19.3.1"}}"#;

    #[test]
    fn a_next_app_with_shadcn_has_its_ui_folder_first() {
        let root = checkout(
            "next-shadcn",
            &[
                ("package.json", NEXT),
                ("components.json", "{}"),
                (
                    "src/components/ui/button.tsx",
                    "export function Button() {}",
                ),
                (
                    "src/components/ui/card.tsx",
                    "function Card() {}\nexport { Card }",
                ),
                (
                    "src/components/ui/status-dot.tsx",
                    "export const StatusDot = () => null",
                ),
                ("src/components/brand/logo.tsx", "export function Logo() {}"),
                ("src/components/brand/index.ts", "export * from './logo'"),
                ("src/components/ui/button.test.tsx", "test()"),
                ("src/components/ui/card.stories.tsx", "export default {}"),
                (
                    "src/components/ui/button.design.tsx",
                    "export const Default = () => null",
                ),
                ("src/app/page.tsx", "export default function Page() {}"),
                (
                    "src/app/layout.tsx",
                    "export default function RootLayout() {}",
                ),
                ("src/lib/utils.ts", "export function cn() {}"),
                (
                    "node_modules/react/Button.tsx",
                    "export function Hidden() {}",
                ),
            ],
        );
        let found = sniff(&root);
        assert_eq!(found.stack.as_deref(), Some("Next.js"));
        assert_eq!(found.count, 4);
        assert_eq!(found.names, ["Button", "Card", "StatusDot", "Logo"]);
        let every: Vec<(&str, &str)> = found
            .components
            .iter()
            .map(|each| (each.folder.as_str(), each.name.as_str()))
            .collect();
        assert_eq!(
            every,
            [
                ("ui", "Button"),
                ("ui", "Card"),
                ("ui", "StatusDot"),
                ("brand", "Logo")
            ]
        );
        assert_eq!(found.stories, 1);
        assert!(found.shadcn);
        assert!(!found.described);
        assert!(found.packages.is_empty());
    }

    #[test]
    fn components_outside_a_components_folder_count_when_they_export_one() {
        let root = checkout(
            "react-loose",
            &[
                (
                    "package.json",
                    r#"{"devDependencies":{"react":"19.0.0","vite":"6"}}"#,
                ),
                ("src/Header.tsx", "export default function Header() {}"),
                ("src/App.jsx", "export const App = () => null"),
                ("src/hooks/useThing.ts", "export function useThing() {}"),
                ("src/main.tsx", "createRoot()"),
                ("src/Lowercase.tsx", "const x = 1"),
            ],
        );
        let found = sniff(&root);
        assert_eq!(found.stack.as_deref(), Some("React"));
        assert_eq!(found.names, ["App", "Header"]);
    }

    #[test]
    fn a_next_app_without_components_has_none() {
        let root = checkout(
            "next-empty",
            &[
                ("package.json", NEXT),
                ("src/app/page.tsx", "export default function Home() {}"),
                (
                    "src/app/layout.tsx",
                    "export default function RootLayout() {}",
                ),
                (
                    "src/app/blog/[slug]/page.tsx",
                    "export default function Post() {}",
                ),
            ],
        );
        let found = sniff(&root);
        assert_eq!(found.stack.as_deref(), Some("Next.js"));
        assert_eq!(found.count, 0);
        assert!(found.names.is_empty());
    }

    #[test]
    fn components_under_a_route_folder_count_but_its_route_modules_do_not() {
        let root = checkout(
            "next-app-components",
            &[
                ("package.json", NEXT),
                (
                    "src/app/components/ui/button.tsx",
                    "export function Button() {}",
                ),
                (
                    "src/app/components/ui/status-dot.tsx",
                    "export const StatusDot = () => null",
                ),
                (
                    "src/app/components/ui/layout.tsx",
                    "export default function Layout() {}",
                ),
                ("src/app/page.tsx", "export default function Home() {}"),
                (
                    "src/app/dashboard/loading.tsx",
                    "export default function Loading() {}",
                ),
                (
                    "src/app/dashboard/not-found.tsx",
                    "export default function NotFound() {}",
                ),
            ],
        );
        let found = sniff(&root);
        assert_eq!(found.names, ["Button", "StatusDot"]);

        let nuxt = checkout(
            "nuxt-app-folder",
            &[
                ("package.json", r#"{"dependencies":{"nuxt":"4","vue":"3"}}"#),
                ("app/components/AppCard.vue", "<template/>"),
                ("app/pages/index.vue", "<template/>"),
                ("app/pages/components/Thing.vue", "<template/>"),
                ("app/layouts/default.vue", "<template/>"),
            ],
        );
        assert_eq!(sniff(&nuxt).names, ["AppCard", "Thing"]);

        let svelte = checkout(
            "sveltekit-components-under-routes",
            &[
                (
                    "package.json",
                    r#"{"devDependencies":{"@sveltejs/kit":"2","svelte":"5"}}"#,
                ),
                ("src/routes/components/Card.svelte", "<div/>"),
                ("src/routes/components/+page.svelte", "<h1/>"),
                ("src/routes/blog/Post.svelte", "<h1/>"),
            ],
        );
        assert_eq!(sniff(&svelte).names, ["Card"]);
    }

    #[test]
    fn vue_and_svelte_components_are_their_files_less_routes() {
        let vue = checkout(
            "nuxt",
            &[
                ("package.json", r#"{"dependencies":{"nuxt":"3","vue":"3"}}"#),
                ("components/BaseButton.vue", "<template/>"),
                ("components/app-card.vue", "<template/>"),
                ("pages/index.vue", "<template/>"),
                ("layouts/default.vue", "<template/>"),
            ],
        );
        let found = sniff(&vue);
        assert_eq!(found.stack.as_deref(), Some("Nuxt"));
        assert_eq!(found.names, ["AppCard", "BaseButton"]);

        let svelte = checkout(
            "sveltekit",
            &[
                (
                    "package.json",
                    r#"{"devDependencies":{"@sveltejs/kit":"2","svelte":"5"}}"#,
                ),
                ("src/lib/components/Button.svelte", "<button/>"),
                ("src/routes/+page.svelte", "<h1/>"),
                ("src/routes/+layout.svelte", "<slot/>"),
            ],
        );
        let found = sniff(&svelte);
        assert_eq!(found.stack.as_deref(), Some("SvelteKit"));
        assert_eq!(found.names, ["Button"]);
    }

    #[test]
    fn swiftui_views_are_its_structs_that_are_views() {
        let root = checkout(
            "swiftui",
            &[
                ("Package.swift", "// swift-tools-version:5.9"),
                (
                    "Sources/UI/Badge.swift",
                    "struct Badge: View {\n var body: some View { Text(\"x\") }\n}\nstruct Badge_Previews: PreviewProvider {}",
                ),
                (
                    "Sources/UI/Buttons.swift",
                    "public struct PrimaryButton : View {}\nstruct GhostButton: View, Equatable {}",
                ),
                (
                    "Sources/App/WeatherApp.swift",
                    "@main struct WeatherApp: App {}",
                ),
                (
                    "Sources/Model/Forecast.swift",
                    "struct Forecast: Codable {}",
                ),
            ],
        );
        let found = sniff(&root);
        assert_eq!(found.stack.as_deref(), Some("SwiftUI"));
        assert_eq!(found.names, ["Badge", "GhostButton", "PrimaryButton"]);
    }

    #[test]
    fn a_described_checkout_says_so_and_an_unknown_one_has_no_stack() {
        let described = checkout(
            "described",
            &[
                ("package.json", NEXT),
                (".mergetray/library.ts", "export const library = []"),
                (
                    "src/components/ui/button.tsx",
                    "export function Button() {}",
                ),
            ],
        );
        assert!(sniff(&described).described);
        let unknown = checkout("unknown", &[("README.md", "# Notes")]);
        assert_eq!(sniff(&unknown), DesignSniff::default());
    }

    #[test]
    fn a_pnpm_workspace_monorepo_groups_components_by_package_with_shared_first() {
        let root = checkout(
            "pnpm-monorepo",
            &[
                ("package.json", r#"{"name":"acme","private":true}"#),
                (
                    "pnpm-workspace.yaml",
                    "packages:\n  - \"apps/*\"\n  - \"packages/*\"\n  - \"!packages/ignored\"\n",
                ),
                (
                    "packages/components/package.json",
                    r#"{"name":"@acme/components","peerDependencies":{"react":"^19.0.0"}}"#,
                ),
                (
                    "packages/components/lib/components/Button.tsx",
                    "export function Button() {}",
                ),
                (
                    "packages/components/lib/components/Card.tsx",
                    "export function Card() {}",
                ),
                ("packages/components/lib/components/Card.test.tsx", "test()"),
                (
                    "apps/next/package.json",
                    r#"{"name":"next-app","dependencies":{"next":"16","react":"19"}}"#,
                ),
                ("apps/next/components.json", "{}"),
                (
                    "apps/next/.mergetray/library.ts",
                    "export const library = []",
                ),
                (
                    "apps/next/src/components/Hero.tsx",
                    "export function Hero() {}",
                ),
                (
                    "apps/next/src/components/Pricing.tsx",
                    "export function Pricing() {}",
                ),
                (
                    "apps/legacy/package.json",
                    r#"{"name":"legacy","dependencies":{"react":"19"}}"#,
                ),
                (
                    "apps/legacy/src/components/OldModal.tsx",
                    "export function OldModal() {}",
                ),
                (
                    "packages/utils/package.json",
                    r#"{"name":"@acme/utils","dependencies":{"zod":"3"}}"#,
                ),
                ("packages/utils/src/format.ts", "export const x = 1"),
                (
                    "packages/ignored/package.json",
                    r#"{"name":"@acme/ignored","dependencies":{"react":"19"}}"#,
                ),
                (
                    "packages/ignored/src/components/Skip.tsx",
                    "export function Skip() {}",
                ),
            ],
        );

        let found = sniff(&root);
        assert_eq!(found.stack.as_deref(), Some("Next.js"));
        assert_eq!(found.count, 5);
        assert!(found.described);
        assert!(found.shadcn);
        let paths: Vec<(&str, &str, u32, bool)> = found
            .packages
            .iter()
            .map(|pkg| (pkg.path.as_str(), pkg.stack.as_str(), pkg.count, pkg.shared))
            .collect();
        assert_eq!(
            paths,
            [
                ("packages/components", "React", 2, true),
                ("apps/legacy", "React", 1, false),
                ("apps/next", "Next.js", 2, false),
            ]
        );
        assert!(!found.packages[0].described);
        assert!(found.packages[2].described);
        assert!(found.packages[2].shadcn);
    }

    #[test]
    fn a_package_json_workspaces_monorepo_resolves_array_and_object_formats() {
        let array_repo = checkout(
            "npm-workspaces",
            &[
                (
                    "package.json",
                    r#"{"name":"acme","private":true,"workspaces":["apps/*","packages/*"]}"#,
                ),
                (
                    "packages/ui/package.json",
                    r#"{"name":"@acme/ui","dependencies":{"react":"19"}}"#,
                ),
                (
                    "packages/ui/src/components/Badge.tsx",
                    "export function Badge() {}",
                ),
                (
                    "apps/web/package.json",
                    r#"{"name":"web","dependencies":{"next":"16","react":"19"}}"#,
                ),
                (
                    "apps/web/src/components/Nav.tsx",
                    "export function Nav() {}",
                ),
            ],
        );
        let found = sniff(&array_repo);
        assert_eq!(found.stack.as_deref(), Some("Next.js"));
        assert_eq!(found.count, 2);
        assert_eq!(found.packages.len(), 2);
        assert_eq!(found.packages[0].path, "packages/ui");
        assert!(found.packages[0].shared);
        assert_eq!(found.packages[1].path, "apps/web");
        assert!(!found.packages[1].shared);

        let yarn_repo = checkout(
            "yarn-workspaces",
            &[
                (
                    "package.json",
                    r#"{"name":"acme","private":true,"workspaces":{"packages":["packages/*"]}}"#,
                ),
                (
                    "packages/design-system/package.json",
                    r#"{"name":"@acme/ds","dependencies":{"vue":"3"}}"#,
                ),
                (
                    "packages/design-system/src/components/Chip.vue",
                    "<template/>",
                ),
            ],
        );
        let found = sniff(&yarn_repo);
        assert_eq!(found.stack.as_deref(), Some("Vue"));
        assert_eq!(found.count, 1);
        assert_eq!(found.packages[0].path, "packages/design-system");
        assert!(found.packages[0].shared);
    }

    #[test]
    fn an_unrecognized_monorepo_has_no_stack_and_no_packages() {
        let root = checkout(
            "unknown-monorepo",
            &[
                ("package.json", r#"{"name":"backend","private":true}"#),
                ("pnpm-workspace.yaml", "packages:\n  - \"services/*\"\n"),
                (
                    "services/api/package.json",
                    r#"{"name":"api","dependencies":{"express":"5"}}"#,
                ),
                ("services/api/src/index.ts", "export const app = 1"),
            ],
        );
        let found = sniff(&root);
        assert_eq!(found, DesignSniff::default());
        assert_eq!(found.stack, None);
        assert!(found.packages.is_empty());
    }
}

#[cfg(test)]
mod every_component {
    use super::*;

    #[test]
    fn it_lists_every_component_not_just_a_few() {
        let root =
            std::env::temp_dir().join(format!("mergetray-sniff-{}-every", std::process::id()));
        let _gone = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/components/ui")).unwrap();
        std::fs::create_dir_all(root.join("src/components/brand")).unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{"dependencies":{"next":"16","react":"19"}}"#,
        )
        .unwrap();
        let ui = [
            "accordion",
            "badge",
            "button",
            "card",
            "input",
            "label",
            "separator",
            "table",
            "tabs",
        ];
        for name in ui {
            std::fs::write(
                root.join(format!("src/components/ui/{name}.tsx")),
                "export function X() {}",
            )
            .unwrap();
        }
        for name in ["logo", "heading", "status-dot"] {
            std::fs::write(
                root.join(format!("src/components/brand/{name}.tsx")),
                "export function X() {}",
            )
            .unwrap();
        }
        let found = sniff(&root);
        assert_eq!(found.count, 12);
        assert_eq!(found.names.len(), 6);
        let every: Vec<String> = found
            .components
            .iter()
            .map(|each| format!("{}/{}", each.folder, each.name))
            .collect();
        assert_eq!(
            every,
            [
                "ui/Accordion",
                "ui/Badge",
                "ui/Button",
                "ui/Card",
                "ui/Input",
                "ui/Label",
                "ui/Separator",
                "ui/Table",
                "ui/Tabs",
                "brand/Heading",
                "brand/Logo",
                "brand/StatusDot",
            ]
        );
        let _gone = std::fs::remove_dir_all(&root);
    }
}
