//! The file a page comes from, for the Design canvas's Screen section: the
//! route the canvas shows, matched against the files that serve routes in
//! the stack's own layout. Next.js only for now (app router, then pages
//! router); anything else, or a route no file serves, has none.

use std::path::Path;

use serde::Serialize;

use crate::Core;
use crate::error::CoreError;
use crate::ids::StreamId;

impl Core {
    /// The file the stream's page at `route` comes from, and whether the
    /// stream changed it, for the Design canvas. `None` without a checkout,
    /// for a stack it doesn't know routes for, or a route no file serves.
    pub fn page_source(
        &self,
        stream_id: StreamId,
        route: &str,
    ) -> Result<Option<PageSource>, CoreError> {
        let Some(environment) = self.code_checkout(stream_id)? else {
            return Ok(None);
        };
        let root = Path::new(&environment.path);
        if crate::design_sniff::stack_name(root) != Some("Next.js") {
            return Ok(None);
        }
        let mut found = Vec::new();
        for folder in ["app", "src/app", "pages", "src/pages"] {
            crate::design_sniff::walk(&root.join(folder), 0, &mut found);
        }
        let files: Vec<String> = found
            .iter()
            .filter_map(|file| {
                let relative = file.strip_prefix(root).ok()?;
                let parts: Option<Vec<&str>> = relative.iter().map(|part| part.to_str()).collect();
                Some(parts?.join("/"))
            })
            .collect();
        let Some(file) = next_source(route, &files) else {
            return Ok(None);
        };
        let changed = self.changed_in_stream(&environment, &file)?;
        Ok(Some(PageSource { file, changed }))
    }
}

/// Where a page comes from in the stream's checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageSource {
    /// The file, from the repository's root.
    pub file: String,
    /// The stream has changes to it, so Code can show it.
    pub changed: bool,
}

/// The file among `files` (paths from the repository's root) that serves
/// `route` in a Next.js app, the way Next picks it; `None` if none does.
pub(crate) fn next_source(route: &str, files: &[String]) -> Option<String> {
    let parts = route_parts(route)?;
    files
        .iter()
        .filter_map(|file| app_route(file).or_else(|| pages_route(file)))
        .filter_map(|served| {
            let rank = rank(&served.segments, &parts)?;
            Some((rank, !served.app, served))
        })
        .min_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then_with(|| a.2.file.cmp(b.2.file))
        })
        .filter(|(_, _, served)| served.page)
        .map(|(_, _, served)| served.file.clone())
}

/// The extensions Next reads routes from.
const EXTENSIONS: &[&str] = &["tsx", "ts", "jsx", "js", "mdx"];

/// One folder (or file) of a route, by how Next matches it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Static(String),
    /// `[slug]`: any one part.
    Dynamic,
    /// `[...slug]`: one part or more.
    CatchAll,
    /// `[[...slug]]`: any parts, or none.
    Optional,
}

impl Segment {
    fn of(name: &str) -> Self {
        if name.starts_with("[[...") && name.ends_with("]]") {
            Self::Optional
        } else if name.starts_with("[...") && name.ends_with(']') {
            Self::CatchAll
        } else if name.starts_with('[') && name.ends_with(']') {
            Self::Dynamic
        } else {
            Self::Static(name.to_owned())
        }
    }

    /// Next prefers a static part, then a dynamic one, then catch-alls.
    const fn weight(&self) -> u8 {
        match self {
            Self::Static(_) => 0,
            Self::Dynamic => 1,
            Self::CatchAll => 2,
            Self::Optional => 3,
        }
    }
}

/// A file that serves routes.
#[derive(Debug)]
struct Served<'a> {
    file: &'a String,
    segments: Vec<Segment>,
    /// A page, rather than a route handler.
    page: bool,
    /// From the app router.
    app: bool,
}

/// The route's parts: `/blog/hello/` as `blog`, `hello`, each decoded from
/// the URL's percent-encoding (`caf%C3%A9` as `café`) after splitting, so an
/// encoded `/` stays within its part. `None` if one's encoding is broken.
fn route_parts(route: &str) -> Option<Vec<String>> {
    let path = route.split(['?', '#']).next()?;
    if !path.starts_with('/') {
        return None;
    }
    path.split('/')
        .filter(|part| !part.is_empty())
        .map(percent_decoded)
        .collect()
}

/// `part` with each `%XX` as its byte; `None` if one isn't two hex digits or
/// the bytes aren't UTF-8.
fn percent_decoded(part: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(part.len());
    let mut rest = part.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let high = char::from(rest.next()?).to_digit(16)?;
            let low = char::from(rest.next()?).to_digit(16)?;
            bytes.push(u8::try_from(high.checked_mul(16)?.checked_add(low)?).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

/// A file's name, split from an extension Next reads.
fn stem_of(name: &str) -> Option<&str> {
    let (stem, extension) = name.rsplit_once('.')?;
    EXTENSIONS.contains(&extension).then_some(stem)
}

/// What an app-router file serves: a folder's `page` or `route` file. Route
/// groups aren't part of the route; private folders, slots and intercepting
/// routes serve none of their own.
fn app_route(file: &String) -> Option<Served<'_>> {
    let rest = file
        .strip_prefix("src/app/")
        .or_else(|| file.strip_prefix("app/"))?;
    let mut folders: Vec<&str> = rest.split('/').collect();
    let page = match stem_of(folders.pop()?)? {
        "page" => true,
        "route" => false,
        _ => return None,
    };
    let mut segments = Vec::new();
    for folder in folders {
        if folder.starts_with('_') || folder.starts_with('@') || folder.starts_with("(.") {
            return None;
        }
        if folder.starts_with('(') && folder.ends_with(')') {
            continue;
        }
        segments.push(Segment::of(folder));
    }
    Some(Served {
        file,
        segments,
        page,
        app: true,
    })
}

/// What a pages-router file serves: itself, or its folder as `index`. The
/// app's own files (`_app`, `_document`) and API routes aren't pages.
fn pages_route(file: &String) -> Option<Served<'_>> {
    let rest = file
        .strip_prefix("src/pages/")
        .or_else(|| file.strip_prefix("pages/"))?;
    let mut parts: Vec<&str> = rest.split('/').collect();
    let stem = stem_of(parts.pop()?)?;
    if parts.first() == Some(&"api")
        || parts
            .iter()
            .chain([&stem])
            .any(|part| part.starts_with('_'))
    {
        return None;
    }
    if stem != "index" {
        parts.push(stem);
    }
    Some(Served {
        file,
        segments: parts.into_iter().map(Segment::of).collect(),
        page: true,
        app: false,
    })
}

/// How well `segments` match the route's `parts`, lower first, as Next
/// prefers them; `None` if they don't.
fn rank(segments: &[Segment], parts: &[String]) -> Option<Vec<u8>> {
    let mut weights = Vec::new();
    let mut parts = parts;
    for (at, segment) in segments.iter().enumerate() {
        let last = at.saturating_add(1) == segments.len();
        match segment {
            Segment::Static(name) => match parts.split_first() {
                Some((part, rest)) if part == name => parts = rest,
                Some(_) | None => return None,
            },
            Segment::Dynamic => parts = parts.split_first()?.1,
            // A catch-all takes the rest, so it's last.
            Segment::CatchAll if last && !parts.is_empty() => parts = &[],
            Segment::Optional if last => parts = &[],
            Segment::CatchAll | Segment::Optional => return None,
        }
        weights.push(segment.weight());
    }
    parts.is_empty().then_some(weights)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(route: &str, files: &[&str]) -> Option<String> {
        let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
        next_source(route, &files)
    }

    const APP: &[&str] = &[
        "src/app/layout.tsx",
        "src/app/page.tsx",
        "src/app/globals.css",
        "src/app/pricing/page.tsx",
        "src/app/(marketing)/about/page.tsx",
        "src/app/blog/[slug]/page.tsx",
        "src/app/blog/new/page.tsx",
        "src/app/docs/[...path]/page.tsx",
        "src/app/mergetray/[[...entry]]/page.tsx",
        "src/app/mergetray/library.json/route.ts",
        "src/app/_components/page.tsx",
        "src/app/@modal/login/page.tsx",
        "src/app/settings/page.test.tsx",
    ];

    #[test]
    fn the_app_router_serves_a_route_from_its_folders_page() {
        assert_eq!(source("/", APP).as_deref(), Some("src/app/page.tsx"));
        assert_eq!(
            source("/pricing", APP).as_deref(),
            Some("src/app/pricing/page.tsx")
        );
        // A route group's folder isn't part of the route.
        assert_eq!(
            source("/about", APP).as_deref(),
            Some("src/app/(marketing)/about/page.tsx")
        );
    }

    #[test]
    fn a_trailing_slash_query_or_hash_is_the_same_route() {
        assert_eq!(
            source("/pricing/?plan=team#faq", APP).as_deref(),
            Some("src/app/pricing/page.tsx")
        );
    }

    #[test]
    fn a_static_folder_wins_over_a_dynamic_one_as_in_next() {
        assert_eq!(
            source("/blog/hello-world", APP).as_deref(),
            Some("src/app/blog/[slug]/page.tsx")
        );
        assert_eq!(
            source("/blog/new", APP).as_deref(),
            Some("src/app/blog/new/page.tsx")
        );
    }

    #[test]
    fn catch_all_folders_take_the_rest_of_the_route() {
        assert_eq!(
            source("/docs/guides/setup", APP).as_deref(),
            Some("src/app/docs/[...path]/page.tsx")
        );
        // A catch-all needs at least one segment; an optional one doesn't.
        assert_eq!(source("/docs", APP), None);
        assert_eq!(
            source("/mergetray", APP).as_deref(),
            Some("src/app/mergetray/[[...entry]]/page.tsx")
        );
        assert_eq!(
            source("/mergetray/label/default", APP).as_deref(),
            Some("src/app/mergetray/[[...entry]]/page.tsx")
        );
    }

    #[test]
    fn private_folders_slots_route_handlers_and_tests_arent_pages() {
        assert_eq!(source("/_components", APP), None);
        assert_eq!(source("/login", APP), None);
        assert_eq!(source("/settings", APP), None);
        // A route handler wins over a catch-all page, as in Next, and isn't a page.
        assert_eq!(source("/mergetray/library.json", APP), None);
    }

    #[test]
    fn the_pages_router_serves_a_route_from_its_file_or_folder_index() {
        let pages = [
            "pages/_app.tsx",
            "pages/_document.tsx",
            "pages/index.tsx",
            "pages/about.tsx",
            "pages/team/index.js",
            "pages/posts/[id].tsx",
            "pages/api/hello.ts",
        ];
        assert_eq!(source("/", &pages).as_deref(), Some("pages/index.tsx"));
        assert_eq!(source("/about", &pages).as_deref(), Some("pages/about.tsx"));
        assert_eq!(
            source("/team", &pages).as_deref(),
            Some("pages/team/index.js")
        );
        assert_eq!(
            source("/posts/42", &pages).as_deref(),
            Some("pages/posts/[id].tsx")
        );
        assert_eq!(source("/_app", &pages), None);
        assert_eq!(source("/api/hello", &pages), None);
    }

    #[test]
    fn the_app_router_comes_first_when_both_serve_a_route() {
        assert_eq!(
            source("/about", &["app/about/page.jsx", "pages/about.tsx"]).as_deref(),
            Some("app/about/page.jsx")
        );
    }

    #[test]
    fn an_encoded_route_matches_its_folders_by_their_decoded_names() {
        let files = [
            "app/café/page.tsx",
            "app/a b/page.tsx",
            "app/docs/[slug]/page.tsx",
            "app/docs/a/b/page.tsx",
        ];
        // As `new URL(route).pathname` sends them.
        assert_eq!(
            source("/caf%C3%A9", &files).as_deref(),
            Some("app/café/page.tsx")
        );
        assert_eq!(
            source("/a%20b/", &files).as_deref(),
            Some("app/a b/page.tsx")
        );
        // An encoded slash is part of one segment, not a new one.
        assert_eq!(
            source("/docs/a%2Fb", &files).as_deref(),
            Some("app/docs/[slug]/page.tsx")
        );
        assert_eq!(
            source("/docs/a/b", &files).as_deref(),
            Some("app/docs/a/b/page.tsx")
        );
    }

    #[test]
    fn a_route_with_a_broken_encoding_has_no_source() {
        let files = ["app/[slug]/page.tsx", "app/%ZZ/page.tsx"];
        assert_eq!(source("/%ZZ", &files), None);
        assert_eq!(source("/%C3", &files), None);
        assert_eq!(source("/%FF%FE", &files), None);
        assert_eq!(source("/abc%", &files), None);
        assert_eq!(source("/abc%4", &files), None);
    }

    #[test]
    fn a_route_no_file_serves_has_no_source() {
        assert_eq!(source("/missing", APP), None);
        assert_eq!(source("/", &[]), None);
        assert_eq!(source("not a route", APP), None);
    }
}
