//! Parsing user-supplied references to external sources.

use crate::domain::{IssueRef, RepoRef};
use crate::tools::github::SourceError;

/// Parses a pasted reference.
///
/// Accepts `https://github.com/o/r/issues/12`, `o/r#12`, and, when a
/// `default_repo` is known, `#12` or `12`. Recognized Linear issue references
/// are directed to the Linear handoff.
pub fn parse_reference(
    input: &str,
    default_repo: Option<&RepoRef>,
) -> Result<IssueRef, SourceError> {
    let input = input.trim();
    if let Some(rest) = input
        .strip_prefix("https://")
        .or_else(|| input.strip_prefix("http://"))
    {
        return parse_url(input, rest);
    }
    if let Some((repo_part, number_part)) = input.split_once('#') {
        let number = parse_number(number_part, input)?;
        let repo = if repo_part.is_empty() {
            default_repo.cloned().ok_or(SourceError::NeedsRepository)?
        } else {
            let (owner, name) = repo_part
                .split_once('/')
                .ok_or_else(|| unrecognized(input))?;
            RepoRef::new(owner, name).ok_or_else(|| unrecognized(input))?
        };
        return Ok(IssueRef { repo, number });
    }
    if input.chars().all(|c| c.is_ascii_digit()) {
        let number = parse_number(input, input)?;
        let repo = default_repo.cloned().ok_or(SourceError::NeedsRepository)?;
        return Ok(IssueRef { repo, number });
    }
    if is_linear_identifier(input) {
        return Err(SourceError::LinearHandoffOnly);
    }
    Err(unrecognized(input))
}

fn parse_url(input: &str, without_scheme: &str) -> Result<IssueRef, SourceError> {
    let without_extras = without_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or(without_scheme);
    let mut segments = without_extras
        .strip_suffix('/')
        .unwrap_or(without_extras)
        .split('/');
    let host = segments.next().unwrap_or_default().to_ascii_lowercase();
    match host.as_str() {
        "github.com" | "www.github.com" => {}
        "linear.app" | "www.linear.app" => {
            // linear.app/<workspace>/issue/<identifier>/<slug>
            let _workspace = segments.next();
            return if segments.next() == Some("issue")
                && segments.next().is_some_and(is_linear_identifier)
            {
                Err(SourceError::LinearHandoffOnly)
            } else {
                Err(unrecognized(input))
            };
        }
        _ => return Err(unrecognized(input)),
    }
    let owner = segments.next().ok_or_else(|| unrecognized(input))?;
    let name = segments.next().ok_or_else(|| unrecognized(input))?;
    let section = segments.next().ok_or_else(|| unrecognized(input))?;
    let number = segments.next().ok_or_else(|| unrecognized(input))?;
    if segments.next().is_some() {
        return Err(unrecognized(input));
    }
    let repo = RepoRef::new(owner, name).ok_or_else(|| unrecognized(input))?;
    let number = parse_number(number, input)?;
    match section {
        "issues" => Ok(IssueRef { repo, number }),
        "pull" => Err(SourceError::IsPullRequest {
            reference: format!("{repo}#{number}"),
        }),
        _ => Err(unrecognized(input)),
    }
}

fn is_linear_identifier(text: &str) -> bool {
    let Some((team, number)) = text.split_once('-') else {
        return false;
    };
    let team_ok = team.len() <= 10
        && team.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && team.chars().all(|c| c.is_ascii_alphanumeric());
    let number_ok =
        number.chars().all(|c| c.is_ascii_digit()) && number.parse::<u32>().is_ok_and(|n| n > 0);
    team_ok && number_ok
}

fn parse_number(text: &str, input: &str) -> Result<u32, SourceError> {
    text.parse::<u32>()
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| unrecognized(input))
}

fn unrecognized(input: &str) -> SourceError {
    SourceError::Unrecognized {
        input: input.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> RepoRef {
        RepoRef::new("acme", "widgets").unwrap()
    }

    #[test]
    fn rejects_garbage() {
        for input in [
            "",
            "hello",
            "acme#x",
            "#0",
            "https://example.com/a/b/issues/1",
            "https://github.com/acme/widgets/issues/42/extra",
            "https://github.com/acme//widgets/issues/42",
            "a/b/c#1",
            "https://linear.app/acme/project/ACM-12",
            "https://linear.app/acme/issue/",
            "ACM-0",
            "ACM-x",
            "1ACM-2",
            "ACM-+2",
            "ACM-1-2",
        ] {
            assert!(
                matches!(
                    parse_reference(input, Some(&repo())),
                    Err(SourceError::Unrecognized { .. })
                ),
                "{input}"
            );
        }
    }
}
