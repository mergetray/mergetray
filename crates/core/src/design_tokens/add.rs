//! Adding the tokens a person approved to the project's own system: an
//! agent writes them where the theme already lives (Tailwind v4 `@theme`
//! and shadcn's variables, a v3 config, or plain CSS variables), light and
//! dark, without changing any usage, as a diff to review.

use std::fmt::Write as _;

use super::analyse::is_reserved;
use super::{
    ApprovedToken, DesignTokens, TokenCategory, TokenSourceKind, TypeKind, valid_token_name,
};
use crate::Core;
use crate::actions::ActionOutcome;
use crate::design_progress::DesignWorkKind;
use crate::domain::Repository;
use crate::error::CoreError;
use crate::ids::{ActionId, StreamId};
use crate::sessions::SessionProvider;

/// More than this isn't a reviewable first change.
const MOST_TOKENS: usize = 500;
const LONGEST_VALUE: usize = 200;

impl Core {
    /// Starts an agent session in the stream that adds `tokens` to the
    /// project's own theme, after checking each can be written as one.
    pub(crate) fn add_design_tokens(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: Option<SessionProvider>,
        tokens: &[ApprovedToken],
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "Adding design tokens needs a repository.")?;
        check(tokens)?;
        // Read afresh, so a name taken since the page was drawn, or a
        // rename to one, can't redefine a token the project already uses.
        let found = self.design_tokens(stream_id)?;
        if let Some(found) = &found {
            check_free(tokens, found)?;
        }
        let source = found.as_ref().and_then(super::analyse::primary_source);
        let stack = self.design_sniff(stream_id)?.and_then(|sniff| sniff.stack);
        let tailwind = found.as_ref().is_some_and(|found| found.tailwind);
        let prompt = prompt(
            &repository,
            source.as_ref(),
            stack.as_deref(),
            tailwind,
            tokens,
        );
        self.start_design_work(id, stream_id, provider, &prompt, DesignWorkKind::Tokens)
    }
}

/// Refuses a proposal that can't be written as it stands.
fn check(tokens: &[ApprovedToken]) -> Result<(), CoreError> {
    if tokens.is_empty() {
        return Err(CoreError::invalid("No tokens to add."));
    }
    if tokens.len() > MOST_TOKENS {
        return Err(CoreError::invalid(format!(
            "That's {} tokens; add at most {MOST_TOKENS} at once.",
            tokens.len()
        )));
    }
    let mut seen: Vec<(TokenCategory, Option<TypeKind>, &str)> = Vec::new();
    for token in tokens {
        let name = token.name.trim();
        if name.is_empty() {
            return Err(CoreError::invalid("Every token needs a name."));
        }
        if !valid_token_name(&token.name) {
            return Err(CoreError::invalid(format!(
                "{}: use lowercase letters, digits and dashes.",
                token.name
            )));
        }
        match (token.category, token.kind) {
            (TokenCategory::Typography, None) => {
                return Err(CoreError::invalid(format!(
                    "{name}: a typography token needs a kind (family, size, weight, leading or tracking)."
                )));
            }
            (TokenCategory::Typography, Some(_)) | (_, None) => {}
            (_, Some(_)) => {
                return Err(CoreError::invalid(format!(
                    "{name}: only typography tokens have a kind."
                )));
            }
        }
        if token.light.trim().is_empty() {
            return Err(CoreError::invalid(format!("{name} has no value.")));
        }
        for value in std::iter::once(&token.light).chain(token.dark.as_ref()) {
            if !writable(value) {
                return Err(CoreError::invalid(format!(
                    "{name}: that value can't be written as a token."
                )));
            }
        }
        if seen.contains(&(token.category, token.kind, name)) {
            return Err(CoreError::invalid(format!("Two tokens are named {name}.")));
        }
        seen.push((token.category, token.kind, name));
    }
    Ok(())
}

/// Refuses a name the project or Tailwind already has: writing it would
/// change every usage of that token.
fn check_free(tokens: &[ApprovedToken], found: &DesignTokens) -> Result<(), CoreError> {
    match tokens
        .iter()
        .find(|token| is_reserved(found, token.category, token.kind, token.name.trim()))
    {
        Some(token) => Err(CoreError::invalid(format!(
            "{} is already a token; pick another name so it isn't redefined.",
            token.name.trim()
        ))),
        None => Ok(()),
    }
}

/// A value that stays one value wherever it's written: no rule or
/// declaration can end inside it.
fn writable(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= LONGEST_VALUE
        && !value.contains(['\n', '\r', ';', '{', '}', '<', '>', '`'])
        && value.matches('(').count() == value.matches(')').count()
}

/// The name a token is written under, as a CSS variable in Tailwind v4's
/// namespaces (`--color-primary`).
fn variable(token: &ApprovedToken) -> String {
    let namespace = match (token.category, token.kind) {
        (TokenCategory::Colour, _) => "color",
        (TokenCategory::Spacing, _) => "spacing",
        (TokenCategory::Radius, _) => "radius",
        (TokenCategory::Shadow, _) => "shadow",
        (TokenCategory::Typography, Some(TypeKind::Family)) => "font",
        (TokenCategory::Typography, Some(TypeKind::Size) | None) => "text",
        (TokenCategory::Typography, Some(TypeKind::Weight)) => "font-weight",
        (TokenCategory::Typography, Some(TypeKind::Leading)) => "leading",
        (TokenCategory::Typography, Some(TypeKind::Tracking)) => "tracking",
    };
    format!("--{namespace}-{}", token.name)
}

/// Its key in a v3 config's `theme.extend`.
fn config_key(token: &ApprovedToken) -> String {
    let key = match (token.category, token.kind) {
        (TokenCategory::Colour, _) => "colors",
        (TokenCategory::Spacing, _) => "spacing",
        (TokenCategory::Radius, _) => "borderRadius",
        (TokenCategory::Shadow, _) => "boxShadow",
        (TokenCategory::Typography, Some(TypeKind::Family)) => "fontFamily",
        (TokenCategory::Typography, Some(TypeKind::Size) | None) => "fontSize",
        (TokenCategory::Typography, Some(TypeKind::Weight)) => "fontWeight",
        (TokenCategory::Typography, Some(TypeKind::Leading)) => "lineHeight",
        (TokenCategory::Typography, Some(TypeKind::Tracking)) => "letterSpacing",
    };
    format!("theme.extend.{key}.{}", token.name)
}

fn category_title(category: TokenCategory) -> &'static str {
    match category {
        TokenCategory::Colour => "Colours",
        TokenCategory::Typography => "Typography",
        TokenCategory::Spacing => "Spacing",
        TokenCategory::Radius => "Radius",
        TokenCategory::Shadow => "Shadows",
    }
}

/// What the agent is asked to do.
fn prompt(
    repository: &Repository,
    source: Option<&(TokenSourceKind, String)>,
    stack: Option<&str>,
    tailwind: bool,
    tokens: &[ApprovedToken],
) -> String {
    let in_file = |file: &str| {
        if file.is_empty() {
            String::new()
        } else {
            format!(" in `{file}`")
        }
    };
    let (system, v3) = match source {
        Some((TokenSourceKind::TailwindTheme, file)) => (
            format!(
                "This is Tailwind v4: its theme is the `@theme` block{}. Add each token there under its namespace, as named below. Where the project keeps colours as shadcn-style variables (light values in `:root`, dark values in `.dark`, mapped in `@theme inline` as `--color-x: var(--x)`), add each colour the same way: its light value in `:root`, its dark value in `.dark`, and its mapping in `@theme inline`.",
                in_file(file)
            ),
            false,
        ),
        Some((TokenSourceKind::TailwindConfig, file)) => (
            format!(
                "This is Tailwind v3: its theme is the config{}. Add each token under `theme.extend`, as named below. For a colour with a dark value, define it as CSS variables in the main stylesheet (light in `:root`, dark in the project's dark-mode selector, such as `.dark`) and point the config at them, the way shadcn does (`hsl(var(--x))` or `var(--x)`).",
                in_file(file)
            ),
            true,
        ),
        Some((TokenSourceKind::CssVariables | TokenSourceKind::TailwindDefaults, file)) => (
            format!(
                "Its tokens are CSS custom properties{}. Add each as a variable there, named as below: light values in `:root`, and dark values wherever the project already sets dark ones (`.dark`, `[data-theme=dark]` or `@media (prefers-color-scheme: dark)`).",
                in_file(file)
            ),
            false,
        ),
        None if tailwind => (
            "It uses Tailwind but has no theme of its own yet. Add a Tailwind v4 `@theme` block to the main stylesheet (the one that imports `tailwindcss`) with each token, named as below. Put colours with a dark value in `:root` and `.dark` as variables, mapped in `@theme inline`.".to_owned(),
            false,
        ),
        None => (
            format!(
                "It has no design tokens yet{}. Add them as CSS custom properties in the app's main stylesheet, named as below: light values in `:root`, and dark values in `@media (prefers-color-scheme: dark)` (or the project's own dark-mode selector if it has one).",
                stack.map_or_else(String::new, |stack| format!(" ({stack})"))
            ),
            false,
        ),
    };
    let mut ordered: Vec<&ApprovedToken> = tokens.iter().collect();
    ordered.sort_by_key(|token| token.category);
    let mut list = String::new();
    let mut heading = None;
    for token in ordered {
        if heading != Some(token.category) {
            heading = Some(token.category);
            let _written = writeln!(list, "\n{}:", category_title(token.category));
        }
        let name = if v3 {
            config_key(token)
        } else {
            variable(token)
        };
        let _written = match &token.dark {
            Some(dark) => writeln!(list, "- `{name}`: light `{}`, dark `{dark}`", token.light),
            None => writeln!(list, "- `{name}`: `{}`", token.light),
        };
    }
    format!(
        "Add design tokens to {repository}\n\n\
The person approved the tokens below in MergeTray's Design canvas. Write them into the project's own design system. {system}\n\
{list}\n\
Write light and dark values for each colour that has both, so light and dark mode each get theirs. Keep the existing tokens as they are, and add only these. Don't change any usages: no component, page or style rule that uses a hard-coded value changes in this step (replacing those comes later, in its own changes). Run the repo's type check and lint. Don't commit or push: your changes are reviewed as a diff. Then summarize what you added in one line."
    )
}
