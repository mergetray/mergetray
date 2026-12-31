//! A repository's design system for the Design canvas. Before any agent,
//! MergeTray looks at the checkout itself (`design_sniff`) to say whether it
//! has components. A person then starts an agent that either describes the
//! components it has (`DetectDesignSystem`) or writes a starter set for its
//! stack (`CreateDesignSystem`), in a committed `.mergetray/` folder with an
//! example beside each component. The repository's dev server serves them to
//! the canvas, and restarts when the agent is done (`restart_after_design_work`).

use crate::Core;
use crate::actions::ActionOutcome;
use crate::design_progress::{DesignProgress, DesignState, DesignWorkKind};
use crate::design_sniff::DesignSniff;
use crate::domain::Repository;
use crate::error::CoreError;
use crate::ids::{ActionId, StreamId};
use crate::sessions::{
    ApprovalLevel, ExecutionPolicy, LaunchPurpose, SessionLaunch, SessionProvider, SessionState,
};

impl Core {
    /// What the stream's checkout has for a design system: its stack and its
    /// components, found locally and quickly, with no agent. `None` without a
    /// checkout.
    pub fn design_sniff(&self, stream_id: StreamId) -> Result<Option<DesignSniff>, CoreError> {
        let Some(environment) = self.code_checkout(stream_id)? else {
            return Ok(None);
        };
        Ok(Some(crate::design_sniff::sniff(std::path::Path::new(
            &environment.path,
        ))))
    }

    /// Starts an agent session in the stream that writes the repository's
    /// `.mergetray/` from the components it already has, as a normal diff.
    pub(crate) fn detect_design_system(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: Option<SessionProvider>,
        packages: &[String],
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "Detecting a design system needs a repository.")?;
        let scoped = clean_packages(packages);
        self.start_design_work(
            id,
            stream_id,
            provider,
            &detect_prompt(&repository, &scoped),
            DesignWorkKind::Describe,
        )
    }

    /// Starts an agent session in the stream that writes a starter set of
    /// components for the repository's stack, and describes them the same way.
    pub(crate) fn create_design_system(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: Option<SessionProvider>,
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "Creating a design system needs a repository.")?;
        let stack = self.design_sniff(stream_id)?.and_then(|found| found.stack);
        self.start_design_work(
            id,
            stream_id,
            provider,
            &create_prompt(&repository, stack.as_deref()),
            DesignWorkKind::Create,
        )
    }

    /// Starts the agent for design-system work, without Full Access, and
    /// follows it for the canvas's progress.
    pub(crate) fn start_design_work(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: Option<SessionProvider>,
        prompt: &str,
        kind: DesignWorkKind,
    ) -> Result<ActionOutcome, CoreError> {
        let provider = match provider {
            Some(provider) => provider,
            None => crate::settings::default_agent(&*self.lock()?)?,
        };
        // The person didn't word this session, so it doesn't run with Full Access.
        let default_approval = crate::settings::default_approval_level(&*self.lock()?, provider)?;
        let approval_level = Some(match default_approval {
            Some(level) if !level.is_full_access() => level,
            _ => ApprovalLevel::default_for(provider),
        });
        let outcome = self.start_session(
            id,
            &SessionLaunch {
                approval_level,
                provider,
                stream_id,
                prompt,
                files: &[],
                model: None,
                effort: None,
                task: None,
                execution_policy: ExecutionPolicy::Ordinary,
                preview_setup: false,
                workflow_memory: false,
                purpose: LaunchPurpose::Chat,
                spoken: false,
            },
        )?;
        // When it's done, the stream's servers restart to serve what it wrote.
        if let ActionOutcome::SessionStarted { session, .. } = &outcome {
            self.register_design_work(session.id, stream_id, kind)?;
        }
        Ok(outcome)
    }

    /// How the stream's latest design-system session this run is getting on,
    /// for the Design canvas: what it's doing now, and the components whose
    /// `*.design.tsx` has landed in the checkout. `None` without one.
    pub fn design_progress(
        &self,
        stream_id: StreamId,
    ) -> Result<Option<DesignProgress>, CoreError> {
        let Some(work) = self.design_work(stream_id)? else {
            return Ok(None);
        };
        let (session, items) = {
            let conn = self.lock()?;
            let Some(session) = crate::sessions::store::load_session(&conn, work.session_id)?
            else {
                return Ok(None);
            };
            let items = crate::sessions::store::recent_items(&conn, work.session_id, RECENT_ITEMS)?;
            (session, items)
        };
        let state = crate::design_progress::state_of(
            session.state,
            session.ended_at.is_some(),
            work.restart_pending,
        );
        let line = match (state, session.state) {
            (DesignState::Waiting, SessionState::WaitingForApproval) => {
                Some("Waiting for your approval".to_owned())
            }
            (DesignState::Waiting, _) => Some("Waiting for your answer".to_owned()),
            (DesignState::Restarting, _) => Some("Restarting preview".to_owned()),
            _ => items.iter().find_map(crate::design_progress::status_line),
        };
        let error = (state == DesignState::Failed).then(|| {
            session
                .state_detail
                .clone()
                .filter(|detail| !detail.trim().is_empty())
                .unwrap_or_else(|| {
                    if session.state == SessionState::Interrupted {
                        "The session was stopped.".to_owned()
                    } else if session.ended_at.is_some() {
                        "The session was ended.".to_owned()
                    } else {
                        "The agent stopped without finishing.".to_owned()
                    }
                })
        });
        let landed = self
            .code_checkout(stream_id)?
            .map_or_default(|environment| {
                crate::design_progress::landed(std::path::Path::new(&environment.path))
            });
        Ok(Some(DesignProgress {
            session_id: session.id,
            kind: work.kind,
            state,
            line,
            error,
            landed,
        }))
    }
}

/// How far back the progress line looks for an item that says what the agent is doing.
const RECENT_ITEMS: u32 = 24;

fn clean_packages(packages: &[String]) -> Vec<String> {
    let mut cleaned = Vec::new();
    for raw in packages {
        let path = raw.trim().trim_start_matches("./").trim_end_matches('/');
        if path.is_empty() || path.starts_with('/') || path.split('/').any(|part| part == "..") {
            continue;
        }
        let owned = path.to_owned();
        if !cleaned.contains(&owned) {
            cleaned.push(owned);
        }
    }
    cleaned
}

/// What a describing agent is asked to do.
fn detect_prompt(repository: &Repository, packages: &[String]) -> String {
    let scope = if packages.is_empty() {
        String::new()
    } else {
        let listed = packages
            .iter()
            .map(|pkg| format!("`{pkg}`"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            " Focus on the components in {listed} (ignore other workspace packages unless they are needed to serve the preview routes)."
        )
    };
    format!(
        "Detect the design system in {repository}\n\n\
Find the UI components it already has (for example `src/components/ui/`, a shadcn setup, or a components package) and describe them for MergeTray's Design canvas.{scope} Don't create, restyle or change the components themselves, and don't commit or push: your changes are reviewed as a diff. Add only the files below.\n\n\
{LAYOUT}\n\n{CHECK}\n\nThen summarize which components you found in one line."
    )
}

/// What an agent writing a starter set is asked to do.
fn create_prompt(repository: &Repository, stack: Option<&str>) -> String {
    let on = stack.map_or_else(String::new, |stack| format!(" ({stack})"));
    format!(
        "Create a starter design system in {repository}{on}\n\n\
First, search the repository (including any workspace packages) for existing UI components. If the repository already has UI components, stop without adding starter components and report where you found them.\n\n\
Only if no UI components exist, add a small starter set that's idiomatic for its stack and uses the styling it already has (its CSS approach, tokens or utility classes; with Tailwind and React, shadcn-style components): Button (with a few variants and sizes), Input, Card and Badge, each in its own file in the usual place for the stack (for example `src/components/ui/`). Keep them plain and accessible, and don't change existing pages. Don't commit or push: your changes are reviewed as a diff.\n\n\
Then describe them for MergeTray's Design canvas:\n\n{LAYOUT}\n\n{CHECK}\n\nThen summarize what you added in one line."
    )
}

/// What the agent is asked after a sketch's frame became a component.
pub(crate) fn convert_prompt(
    repository: &Repository,
    component: &str,
    file: &str,
    props: &[String],
) -> String {
    let props = if props.is_empty() {
        String::new()
    } else {
        let listed = props
            .iter()
            .map(|prop| format!("`{prop}`"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            " Its text props are {listed}, each `{{ type: \"text\", default }}` with the default it has in the file."
        )
    };
    format!(
        "Add the new component `{component}` to the design system in {repository}\n\n\
MergeTray just wrote `{file}` from a frame drawn on a sketch in the Design canvas.{props} Keep its markup and classes as they are: the person drew them. Only fix what doesn't type-check, and don't commit or push: your changes are reviewed as a diff.\n\n\
Beside it, add `{}.design.tsx` with `meta` and one example (`Default`), the way the other components' `*.design.tsx` files do, and add it to `.mergetray/library.ts` with the others in its folder.\n\n{CHECK}\n\nThen say in one line what you added.",
        file.trim_end_matches(".tsx")
    )
}

/// The files the Design canvas reads. The layout and the JSON are what it
/// reads (`library_of` and `canvas.html` in the desktop app).
const LAYOUT: &str = "1. Beside each component, add `<name>.design.tsx`. It exports `meta` and one or more named examples. `meta` is `{ component, file, props }`: the component's name, its file from the repo's root, and its props, each `{ type: \"select\", options, default }`, `{ type: \"boolean\", default }` or `{ type: \"text\", default }`, taken from the component's own types and variants (for `cva`, its `variants` and `defaultVariants`). Each example is a function returning one element of that component with realistic content in the app's voice, for example `export const Default = () => <Button>Launch</Button>`.\n\
2. Add `.mergetray/types.ts` (the `Meta` and `Prop` types), `.mergetray/library.ts` (imports every `*.design.tsx` explicitly, grouped by folder such as `ui`, and builds the description below), `.mergetray/example.tsx` (renders one example on its own), and a short `.mergetray/README.md` saying what the folder is and how to remove it. On a case-insensitive file system `Library.tsx` and `library.ts` are the same file, so keep the names distinct.\n\
3. Serve it from the app, only under its dev server (404 in production). The example page shows the component alone: the app's CSS, theme and fonts, but none of its layout (no navbar, banners, footers or anything else the layout draws), without changing any of the app's existing files. In a Next.js app with an `app` folder, beside it (so under `src/` if that's where `app` is):\n\
   - `app/mergetray/library.json/route.ts`, answering `GET` with the description.\n\
   - `pages/mergetray/[[...entry]].tsx`, showing `/mergetray/<component>/<example>` (component and example names in kebab case). It's a Pages Router page because the App Router wraps every route in `app/layout.tsx`. Return `{ notFound: true }` from `getServerSideProps` outside development. Import the global CSS files the root layout imports directly in this page (Next allows that while the app has an `app` folder; don't add or change `pages/_app` or `pages/_document`), set up the same `next/font` fonts (import them if they have their own module, otherwise declare them again), and wrap the example only in the providers its components need to render, such as a theme. In an effect, add to `<html>` and `<body>` the attributes and classes the root layout gives them (such as `data-theme`, font variables and body classes), so anything the component opens in a portal matches too; leave out a `dark` or `light` class, which the canvas switches itself. The page renders a viewport-height (`min-h-screen`: the Pages Router renders it inside a `#__next` div with no height, so `h-full` collapses), centered `<main>` with the app's background as its shell, using classes the app's Tailwind `content` paths cover, and `<style>{\"nextjs-portal { display: none !important; }\"}</style>` to hide the Next dev badge. If an earlier import left `app/mergetray/[[...entry]]/page.tsx`, delete it: it conflicts with this page. Check that the example's address reaches this page rather than one of the app's own routes (a root dynamic App Router route such as `app/[locale]/…` or `app/[[...slug]]/page.tsx` can take it first, and a `pages/_app` that draws layout puts it back around this page), and that the page compiles with the app's own `dev` script (Turbopack, for example, may not allow global CSS outside `pages/_app`). If one of these gets in the way, or a component can't render in the Pages Router (an async server component, for example), say which in your summary rather than editing the app's layout, `pages/_app` or routes.\n\
   In a Next.js app with only a `pages` folder, add the same `pages/mergetray/[[...entry]].tsx` without the CSS imports (the global CSS comes from `pages/_app`), and have its `getServerSideProps` answer `/mergetray/library.json` itself by writing the description to the response as JSON. If `pages/_app` draws layout around every page, say so in your summary rather than changing it.\n\n\
   Clone the example's element with `data-mergetray-layers=\"\"` so the canvas's layers start at the component; most components pass extra props to their root element. The page also reads an optional `props` search parameter, a JSON object of prop values chosen on the canvas, and passes those named in the component's `meta.props` to that clone too, so the canvas can preview each configuration; ignore anything else, and a value that doesn't parse. Other frameworks need the same two addresses under their dev server, with the example page outside the app's own layout in the same way (for example its own entry that loads only the app's global CSS, theme and fonts), again without changing existing files.\n\n\
Work one component at a time, so the Design canvas can show each as it lands: first add `.mergetray/` and the two routes with an empty list, and call the `restart_preview` MergeTray tool once so the server serves them; then, for each component, write its `.design.tsx` and add it to `.mergetray/library.ts` before starting the next.\n\n\
The description at `/mergetray/library.json` is `{ \"components\": [{ \"name\", \"folder\", \"slug\", \"file\", \"examples\": [{ \"name\", \"slug\" }], \"props\" }] }`.";

/// How the agent checks its work: through the stream's own preview server,
/// which MergeTray runs and the canvas reads from.
const CHECK: &str = "Run the repo's type check and lint for the new files. Then call the `restart_preview` MergeTray tool: it restarts this stream's preview server, which may not pick up new routes on its own, and returns its address (if it says `pending`, call it again to keep waiting). Check that `/mergetray/library.json` there lists every component and that each example's page renders. Don't start a dev server of your own, copy the worktree, or link `node_modules` elsewhere: the Design canvas reads from the stream's preview server, and MergeTray restarts it again when you're done. If the stream has no preview server running, say so instead of checking.";
