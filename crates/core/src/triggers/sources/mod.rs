//! Sources: the ways events reach a trigger.
//!
//! Each kind knows three things about its deliveries: how one proves it's
//! genuine, what identifies one so a repeat is recorded once, and what its
//! body looks like.
//!
//! - **GitHub** (`github.rs`): MergeTray polls through `gh`, already signed
//!   in, so it keeps no credentials. The sources pass (`runner.rs`) turns
//!   each new item into a delivery by `Actor::Source`; GitHub's own ids are
//!   the identity, and the body has the shape of GitHub's webhook payload,
//!   so the source provides known variables itself.
//! - **HTTP** (`http.rs`): a service posts to the loopback endpoint. The
//!   only kind with a signature header, a delivery ID setting, and a URL.
//! - **Link or command**: `mergetray://hook` links and `mergetray hook`
//!   (`crate::links`), checked against the source's own token. Nothing
//!   retries them, so each call is a new delivery.
//!
//! Secrets stay in the core, apart from the definition the interface
//! sees, and a polled source's cursor and last poll are observations kept
//! apart from it too (rule 7). Slack Socket Mode is the next kind.

pub(crate) mod github;
pub mod http;
pub mod runner;
pub(crate) mod store;

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::{Trigger, TriggerVariable, clean_field, source_changed, source_saved};
use crate::actions::ActionOutcome;
use crate::domain::text_enum;
use crate::error::CoreError;
use crate::events::SourceChange;
use crate::ids::{ActionId, RepositoryId, TriggerId, TriggerSourceId};
use crate::service::Core;
use crate::time::Timestamp;
pub use http::{DeliveryId, HttpAuth};

const MIN_SECRET_CHARS: usize = 16;
const MAX_SECRET_CHARS: usize = 500;
/// A polled source starting "from now" starts this much earlier, because
/// items carry the service's clock and the cursor this Mac's. What that
/// re-reads is deduplicated like any repeat.
pub const CLOCK_ALLOWANCE_MILLIS: i64 = 60 * 1000;

text_enum!(
    /// How a finished workflow run ended.
    WorkflowConclusion {
        Success => "success",
        Failure => "failure",
        Cancelled => "cancelled",
        TimedOut => "timed_out",
    }
);

/// What a GitHub source watches in its repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum GithubWatch {
    /// An issue opened with the label, or given it later. Pull requests are
    /// left out.
    IssueLabeled { label: String },
    /// A deployment to the environment gets a new status.
    DeploymentStatus { environment: String },
    /// A run of the workflow, by name or file name, finishes; with a
    /// conclusion, only runs that ended that way.
    WorkflowRun {
        workflow: String,
        conclusion: Option<WorkflowConclusion>,
    },
    /// A release is published.
    ReleasePublished,
}

/// One way events reach a trigger: its kind and what that kind needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SourceDefinition {
    /// MergeTray polls GitHub through `gh`, in a registered repository.
    Github {
        repository_id: RepositoryId,
        watch: GithubWatch,
    },
    /// A service posts to the loopback endpoint, proving itself with the
    /// source's secret.
    Http {
        auth: HttpAuth,
        delivery_id: DeliveryId,
    },
    /// A `mergetray://hook` link or `mergetray hook` command, with the
    /// source's token. At most one per trigger.
    Link,
}

impl SourceDefinition {
    /// Whether MergeTray polls this source, rather than waiting for it.
    pub const fn polled(&self) -> bool {
        matches!(self, Self::Github { .. })
    }

    /// Whether deliveries prove themselves with the source's secret.
    pub const fn has_secret(&self) -> bool {
        matches!(self, Self::Http { .. } | Self::Link)
    }

    /// The variables this kind fills in itself, because it knows its body.
    pub fn provided(&self) -> Vec<TriggerVariable> {
        match self {
            Self::Github { watch, .. } => github::variables(watch),
            Self::Http { .. } | Self::Link => Vec::new(),
        }
    }

    fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// What the core observed polling a source. Not editable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PollStatus {
    /// Items from this time on are new. `None` reads everything the service
    /// returns on its first page ("include existing").
    pub cursor: Option<Timestamp>,
    pub last_polled_at: Option<Timestamp>,
    /// Items delivered by the last successful poll.
    pub last_delivered: u32,
    /// Why the last poll failed, as the tool reported it.
    pub last_error: Option<String>,
    /// Failed polls in a row; each one waits longer before the next.
    pub failures: u32,
    pub next_poll_at: Timestamp,
}

impl PollStatus {
    fn starting(cursor: Option<Timestamp>, now: Timestamp) -> Self {
        Self {
            cursor,
            last_polled_at: None,
            last_delivered: 0,
            last_error: None,
            failures: 0,
            next_poll_at: now,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TriggerSource {
    pub id: TriggerSourceId,
    pub trigger_id: TriggerId,
    pub definition: SourceDefinition,
    /// A paused source delivers nothing: it isn't polled, and deliveries
    /// to it are rejected.
    pub enabled: bool,
    /// For a source MergeTray polls.
    pub poll: Option<PollStatus>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A source as a person adds or edits it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TriggerSourceInput {
    pub definition: SourceDefinition,
    /// The HTTP secret or link token. Blank keeps the current one; a new
    /// HTTP or link source needs one. Never sent back.
    pub secret: Option<String>,
    /// For a polled source: deliver what the service lists now, instead of
    /// starting from now.
    pub include_existing: bool,
}

impl std::fmt::Debug for TriggerSourceInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TriggerSourceInput")
            .field("definition", &self.definition)
            .field("secret", &self.secret.as_ref().map(|_| "[redacted]"))
            .field("include_existing", &self.include_existing)
            .finish()
    }
}

impl TriggerSourceInput {
    /// The secret given, if not blank, checked.
    fn secret(&self) -> Result<Option<String>, CoreError> {
        let Some(secret) = self
            .secret
            .as_deref()
            .map(str::trim)
            .filter(|secret| !secret.is_empty())
        else {
            return Ok(None);
        };
        if !self.definition.has_secret() {
            return Err(CoreError::invalid("GitHub sources take no secret."));
        }
        let count = secret.chars().count();
        if !(MIN_SECRET_CHARS..=MAX_SECRET_CHARS).contains(&count) {
            return Err(CoreError::invalid(format!(
                "The secret needs {MIN_SECRET_CHARS} to {MAX_SECRET_CHARS} characters."
            )));
        }
        Ok(Some(secret.to_owned()))
    }
}

/// A source in Settings, with what a person needs to use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SourceSummary {
    pub source: TriggerSource,
    /// What it is, in a line: "GitHub owner/repo: issues labeled bug".
    pub description: String,
    /// An HTTP source's address on this Mac, while the app runs.
    pub url: Option<String>,
    /// A link source's `mergetray://hook` link, with a placeholder secret.
    pub link: Option<String>,
    /// The same delivery with the `mergetray` command, when the app knows
    /// where its executable is.
    pub command: Option<String>,
    /// Variables this source fills in itself.
    pub variables: Vec<TriggerVariable>,
}

/// A definition as saved: trimmed, with every field checked.
pub(crate) fn validate(definition: &SourceDefinition) -> Result<SourceDefinition, CoreError> {
    Ok(match definition {
        SourceDefinition::Github {
            repository_id,
            watch,
        } => SourceDefinition::Github {
            repository_id: *repository_id,
            watch: match watch {
                GithubWatch::IssueLabeled { label } => GithubWatch::IssueLabeled {
                    label: clean_field(label, "The label")?,
                },
                GithubWatch::DeploymentStatus { environment } => GithubWatch::DeploymentStatus {
                    environment: clean_field(environment, "The environment")?,
                },
                GithubWatch::WorkflowRun {
                    workflow,
                    conclusion,
                } => GithubWatch::WorkflowRun {
                    workflow: clean_field(workflow, "The workflow")?,
                    conclusion: *conclusion,
                },
                GithubWatch::ReleasePublished => GithubWatch::ReleasePublished,
            },
        },
        SourceDefinition::Http { auth, delivery_id } => SourceDefinition::Http {
            auth: http::validate_auth(auth)?,
            delivery_id: http::validate_delivery_id(delivery_id)?,
        },
        SourceDefinition::Link => SourceDefinition::Link,
    })
}

/// What a source is, in a line.
pub(crate) fn describe(
    conn: &Connection,
    definition: &SourceDefinition,
) -> Result<String, CoreError> {
    Ok(match definition {
        SourceDefinition::Github {
            repository_id,
            watch,
        } => {
            let repository = crate::db::load_repository(conn, *repository_id)?.map_or_else(
                || "a removed repository".to_owned(),
                |repository| repository.to_string(),
            );
            format!("GitHub {repository}: {}", github::describe(watch))
        }
        SourceDefinition::Http { .. } => "Webhook".to_owned(),
        SourceDefinition::Link => "Link or command".to_owned(),
    })
}

pub(crate) fn summarize(
    conn: &Connection,
    trigger: &Trigger,
    source: TriggerSource,
    base_url: Option<&str>,
    hook: Option<&[String]>,
) -> Result<SourceSummary, CoreError> {
    let (url, link, command) = match source.definition {
        SourceDefinition::Http { .. } => (
            base_url.map(|base| format!("{base}{}", source.id)),
            None,
            None,
        ),
        SourceDefinition::Link => (
            None,
            Some(crate::links::hook_link(trigger)),
            hook.map(|hook| crate::links::hook_command(hook, trigger)),
        ),
        SourceDefinition::Github { .. } => (None, None, None),
    };
    Ok(SourceSummary {
        description: describe(conn, &source.definition)?,
        variables: source.definition.provided(),
        url,
        link,
        command,
        source,
    })
}

/// Why a delivery fails to prove itself, if it does. A polled item was
/// read by the core itself; anything else presents the source's secret.
pub(crate) fn authenticate(
    definition: &SourceDefinition,
    secret: Option<&str>,
    headers: &BTreeMap<String, String>,
    body: &str,
    polled_item: Option<&str>,
) -> Option<String> {
    if definition.polled() {
        return polled_item
            .is_none()
            .then(|| "MergeTray polls this source; nothing can deliver to it.".to_owned());
    }
    let Some(secret) = secret else {
        return Some("This source has no secret.".to_owned());
    };
    match definition {
        SourceDefinition::Http { auth, .. } => http::authenticate(auth, secret, headers, body),
        SourceDefinition::Github { .. } | SourceDefinition::Link => {
            http::authenticate(&HttpAuth::Bearer, secret, headers, body)
        }
    }
}

/// A delivery's identity, as its source names it. `None` for a polled
/// source without the item's identity, which the actor policy refuses.
pub(crate) fn identity(
    definition: &SourceDefinition,
    headers: &BTreeMap<String, String>,
    payload: &Value,
    body: &str,
    polled_item: Option<&str>,
) -> Option<String> {
    Some(match (definition, polled_item) {
        (_, Some(item)) => item.to_owned(),
        (SourceDefinition::Http { delivery_id, .. }, None) => {
            http::identity(delivery_id, headers, payload, body)
        }
        // Nothing retries a link or a command, so each call is its own
        // delivery: a Shortcut run twice runs twice.
        (SourceDefinition::Link, None) => format!("link:{}", uuid::Uuid::new_v4()),
        (SourceDefinition::Github { .. }, None) => return None,
    })
}

/// What every new or changed source must satisfy: a registered
/// repository, one link per trigger, and variables that don't collide
/// or go missing from a workflow. `replacing` is the source being
/// edited.
fn check_source(
    conn: &Connection,
    trigger: &Trigger,
    existing: &[TriggerSource],
    replacing: Option<TriggerSourceId>,
    definition: &SourceDefinition,
) -> Result<(), CoreError> {
    if let SourceDefinition::Github { repository_id, .. } = definition
        && crate::db::load_repository(conn, *repository_id)?
            .and_then(|repository| repository.repo)
            .is_none()
    {
        return Err(CoreError::invalid(
            "Choose a registered repository with a GitHub remote.",
        ));
    }
    let others: Vec<&SourceDefinition> = existing
        .iter()
        .filter(|source| Some(source.id) != replacing)
        .map(|source| &source.definition)
        .collect();
    if matches!(definition, SourceDefinition::Link)
        && others
            .iter()
            .any(|other| matches!(other, SourceDefinition::Link))
    {
        return Err(CoreError::invalid(
            "This trigger already has a link or command source.",
        ));
    }
    let mut after = others;
    after.push(definition);
    super::check_change(&trigger.definition, &after)
}

impl Core {
    /// Adds a source to a trigger, inside the caller's transaction. Shared
    /// by creating a trigger and adding a source to one.
    pub(crate) fn add_source(
        &self,
        tx: &Connection,
        id: ActionId,
        trigger_id: TriggerId,
        input: &TriggerSourceInput,
        now: Timestamp,
    ) -> Result<TriggerSource, CoreError> {
        let definition = validate(&input.definition)?;
        let secret = input.secret()?;
        if definition.has_secret() && secret.is_none() {
            return Err(CoreError::invalid(
                "A new source needs a secret. Generate one.",
            ));
        }
        let trigger = super::store::require(tx, trigger_id)?;
        let existing = store::for_trigger(tx, trigger_id)?;
        check_source(tx, &trigger, &existing, None, &definition)?;
        let start = (!input.include_existing).then_some(now.plus_millis(-CLOCK_ALLOWANCE_MILLIS));
        let source = TriggerSource {
            id: TriggerSourceId::generate(),
            trigger_id,
            poll: definition
                .polled()
                .then(|| PollStatus::starting(start, now)),
            definition,
            enabled: true,
            created_at: now,
            updated_at: now,
        };
        store::insert(tx, &source, secret.as_deref())?;
        super::check_workflows(tx, trigger_id)?;
        crate::db::insert_event(
            tx,
            &self.event(
                id,
                None,
                None,
                source_changed(tx, &source, SourceChange::Saved)?,
            ),
        )?;
        Ok(source)
    }

    /// Adds a source to a trigger (`source_id` is `None`), enabled, or
    /// changes one. A polled source starts from now unless
    /// `include_existing`; an edit restarts it only when what it watches
    /// changes. A source's kind can't change.
    pub(crate) fn save_trigger_source(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        trigger_id: TriggerId,
        source_id: Option<TriggerSourceId>,
        input: &TriggerSourceInput,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        // The person checks come after validation, so a person is only
        // asked about a change that can apply. A refusal rolls back.
        let Some(source_id) = source_id else {
            let source = self.add_source(tx, id, trigger_id, input, now)?;
            crate::workflows::person::require_for_trigger(tx, id, trigger_id)?;
            return Ok(source_saved(source));
        };
        let definition = validate(&input.definition)?;
        let secret = input.secret()?;
        let start = (!input.include_existing).then_some(now.plus_millis(-CLOCK_ALLOWANCE_MILLIS));
        let mut source = store::require(tx, source_id)?;
        if source.trigger_id != trigger_id {
            return Err(CoreError::invalid(
                "This source belongs to another trigger.",
            ));
        }
        if !source.definition.same_kind(&definition) {
            return Err(CoreError::invalid(
                "A source's kind can't change. Add a new source instead.",
            ));
        }
        let trigger = super::store::require(tx, trigger_id)?;
        let existing = store::for_trigger(tx, trigger_id)?;
        check_source(tx, &trigger, &existing, Some(source_id), &definition)?;
        if definition.polled() && (input.include_existing || source.definition != definition) {
            source.poll = Some(PollStatus {
                last_polled_at: source.poll.as_ref().and_then(|poll| poll.last_polled_at),
                ..PollStatus::starting(start, now)
            });
        }
        source.definition = definition;
        source.updated_at = now;
        store::update(tx, &source, secret.as_deref())?;
        super::check_workflows(tx, trigger_id)?;
        crate::workflows::person::require_for_trigger(tx, id, trigger_id)?;
        crate::db::insert_event(
            tx,
            &self.event(
                id,
                None,
                None,
                source_changed(tx, &source, SourceChange::Saved)?,
            ),
        )?;
        Ok(source_saved(source))
    }

    /// Resumes a paused source. A polled one starts from now; what happened
    /// while it was paused is skipped.
    pub(crate) fn enable_trigger_source(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        source_id: TriggerSourceId,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        let mut source = store::require(tx, source_id)?;
        if source.enabled {
            return Ok(source_saved(source));
        }
        crate::workflows::person::require_for_trigger(tx, id, source.trigger_id)?;
        source.enabled = true;
        if let Some(poll) = &source.poll {
            source.poll = Some(PollStatus {
                last_polled_at: poll.last_polled_at,
                ..PollStatus::starting(Some(now.plus_millis(-CLOCK_ALLOWANCE_MILLIS)), now)
            });
        }
        source.updated_at = now;
        store::update(tx, &source, None)?;
        crate::db::insert_event(
            tx,
            &self.event(
                id,
                None,
                None,
                source_changed(tx, &source, SourceChange::Enabled)?,
            ),
        )?;
        Ok(source_saved(source))
    }

    pub(crate) fn pause_trigger_source(
        &self,
        id: ActionId,
        source_id: TriggerSourceId,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let mut source = store::require(tx, source_id)?;
            if !source.enabled {
                return Ok(source_saved(source));
            }
            source.enabled = false;
            source.updated_at = now;
            store::update(tx, &source, None)?;
            crate::db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    None,
                    source_changed(tx, &source, SourceChange::Paused)?,
                ),
            )?;
            Ok(source_saved(source))
        })
    }

    /// Removes a source. Its deliveries stay recorded. Refused when an
    /// automation uses a variable only this source provides.
    pub(crate) fn delete_trigger_source(
        &self,
        id: ActionId,
        source_id: TriggerSourceId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let source = store::require(tx, source_id)?;
            let trigger = super::store::require(tx, source.trigger_id)?;
            let remaining = store::for_trigger(tx, source.trigger_id)?;
            let remaining: Vec<&SourceDefinition> = remaining
                .iter()
                .filter(|other| other.id != source_id)
                .map(|other| &other.definition)
                .collect();
            super::check_change(&trigger.definition, &remaining)?;
            store::delete(tx, source_id)?;
            super::check_workflows(tx, trigger.id)?;
            crate::db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    None,
                    source_changed(tx, &source, SourceChange::Deleted)?,
                ),
            )?;
            Ok(ActionOutcome::TriggerSourceDeleted {
                source: Box::new(source),
            })
        })
    }

    /// Whether `source_id` may deliver a polled item to `trigger_id` now: it
    /// is a source MergeTray polls, of that trigger, and enabled. The actor
    /// policy asks this.
    pub(crate) fn source_may_poll(
        &self,
        source_id: TriggerSourceId,
        trigger_id: TriggerId,
    ) -> Result<(), CoreError> {
        let source = store::require(&*self.lock()?, source_id)?;
        if source.trigger_id != trigger_id {
            return Err(CoreError::invalid(
                "This source belongs to another trigger.",
            ));
        }
        if !source.definition.polled() {
            return Err(CoreError::invalid("MergeTray doesn't poll this source."));
        }
        if !source.enabled {
            return Err(CoreError::invalid("This source is paused."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_link_sources_take_a_secret() {
        let input = |definition, secret: &str| TriggerSourceInput {
            definition,
            secret: Some(secret.to_owned()),
            include_existing: false,
        };
        let github = SourceDefinition::Github {
            repository_id: RepositoryId::generate(),
            watch: GithubWatch::ReleasePublished,
        };
        assert!(input(github.clone(), "  ").secret().unwrap().is_none());
        assert!(input(github, "a long enough secret").secret().is_err());
        assert!(input(SourceDefinition::Link, "short").secret().is_err());
        assert_eq!(
            input(SourceDefinition::Link, " a long enough secret ")
                .secret()
                .unwrap()
                .as_deref(),
            Some("a long enough secret")
        );
        let debug = format!(
            "{:?}",
            input(SourceDefinition::Link, "hunter2hunter2hunter2")
        );
        assert!(!debug.contains("hunter2"), "{debug}");
    }
}
