//! Triggers: when something happens somewhere else, run a workflow.
//!
//! A trigger is what a workflow points at. It has a name, an optional
//! match rule, bindings from the body to template variables, and the
//! deliveries it recorded. Events reach it through its sources
//! (`sources/`): GitHub, which MergeTray polls through `gh`; HTTP, the
//! loopback endpoint a service posts to; and a link or command, from
//! Shortcuts, scripts, and other Mac apps. Each source kind knows how its
//! deliveries prove themselves, what identifies one, and what its body
//! looks like.
//!
//! Every delivery is `Action::ReceiveExternalEvent`, by `Actor::External`
//! for a source that presents a secret (HTTP, link) or `Actor::Source` for
//! one MergeTray polls (GitHub). It is recorded as one
//! `ExternalEventReceived` event, matched or not, and workflows with a
//! trigger filter admit runs from matched events through the same event
//! cursor as recorded merges. There is one delivery path and no second
//! runner.

mod conditions;
pub(crate) mod path;
pub(crate) mod signature;
pub mod sources;
pub(crate) mod store;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::domain::text_enum;
use crate::error::CoreError;
use crate::events::{Event, EventPayload, SourceChange};
use crate::ids::{ActionId, EventId, TriggerId, TriggerSourceId};
use crate::service::Core;
use crate::time::Timestamp;
pub use conditions::{MatchCondition, MatchRule};
use sources::{SourceDefinition, SourceSummary, TriggerSource, TriggerSourceInput};

/// Larger deliveries are rejected, so the stored body stays bounded.
pub const MAX_BODY_BYTES: usize = 256 * 1024;
const MAX_BINDINGS: usize = 20;
pub(crate) const MAX_FIELD_CHARS: usize = 200;
const MAX_VARIABLE_CHARS: usize = 40;
/// Longer bound values are cut, so one can't fill the instructions.
const MAX_BOUND_CHARS: usize = 1000;
/// Longer delivery identities are stored as their hash.
const MAX_EXTERNAL_ID_CHARS: usize = 200;

/// The value at `path` becomes `{{variable}}` in workflow instructions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TriggerBinding {
    pub path: String,
    pub variable: String,
}

/// Everything a person edits about a trigger. How events arrive is its
/// sources' business.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TriggerDefinition {
    pub name: String,
    /// Only matched deliveries run workflows. `None` matches every one.
    pub match_rule: Option<MatchRule>,
    /// Variables bound from the body by path, for sources whose body is
    /// whatever the sender sends. GitHub sources provide their own.
    pub bindings: Vec<TriggerBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Trigger {
    pub id: TriggerId,
    pub definition: TriggerDefinition,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A `{{name}}` a workflow on a trigger can use, and where in the body
/// its value comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TriggerVariable {
    pub name: String,
    pub path: String,
}

text_enum!(
    /// What a delivery did.
    DeliveryStatus {
        /// Recorded, and matched the trigger's rule.
        Accepted => "accepted",
        /// Already recorded; nothing more was done.
        Duplicate => "duplicate",
        /// Recorded, but didn't match the trigger's rule.
        Unmatched => "unmatched",
        /// Failed authentication, came to a paused source, or was too
        /// large. Not recorded.
        Rejected => "rejected",
    }
);

/// A trigger in Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TriggerSummary {
    pub trigger: Trigger,
    /// How its events arrive, oldest first.
    pub sources: Vec<SourceSummary>,
    /// Every variable a workflow can use: the trigger's bindings, then
    /// what its sources provide.
    pub variables: Vec<TriggerVariable>,
    /// Workflows, not archived, that run on it.
    pub workflows: Vec<String>,
}

/// One attempt to deliver, newest first in a trigger's deliveries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TriggerDelivery {
    pub action_id: ActionId,
    pub received_at: Timestamp,
    /// `None` when the delivery failed with an error.
    pub status: Option<DeliveryStatus>,
    /// Why it was rejected, or the error.
    pub detail: Option<String>,
    pub external_id: Option<String>,
    /// The source it came through.
    pub source_id: Option<TriggerSourceId>,
    /// The recorded event, for accepted and unmatched deliveries.
    pub event: Option<Event>,
}

pub(crate) fn clean_field(value: &str, what: &str) -> Result<String, CoreError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(CoreError::invalid(format!("{what} is required.")));
    }
    if value.chars().count() > MAX_FIELD_CHARS {
        return Err(CoreError::invalid(format!(
            "{what} is limited to {MAX_FIELD_CHARS} characters."
        )));
    }
    Ok(value.to_owned())
}

pub(crate) fn clean_path(value: &str, what: &str) -> Result<String, CoreError> {
    let value = clean_field(value, what)?;
    if path::segments(&value).is_none() {
        return Err(CoreError::invalid(format!(
            "{what} needs a path, such as alerts.0.labels.alertname."
        )));
    }
    Ok(value)
}

fn check_variable(name: &str) -> Result<String, CoreError> {
    let name = name.trim();
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && name.chars().count() <= MAX_VARIABLE_CHARS;
    if !valid {
        return Err(CoreError::invalid(format!(
            "Variable names use lowercase letters, digits, and underscores, starting with a letter: {name}."
        )));
    }
    if crate::tasks::TaskParameter::parse(name).is_some() {
        return Err(CoreError::invalid(format!(
            "{name} is a task parameter. Choose another variable name."
        )));
    }
    Ok(name.to_owned())
}

/// A definition as saved: trimmed, with every field checked.
pub(crate) fn validate(definition: &TriggerDefinition) -> Result<TriggerDefinition, CoreError> {
    let name = clean_field(&definition.name, "A name")?;
    let match_rule = definition
        .match_rule
        .as_ref()
        .map(MatchRule::validate)
        .transpose()?;
    if definition.bindings.len() > MAX_BINDINGS {
        return Err(CoreError::invalid(format!(
            "A trigger can bind up to {MAX_BINDINGS} values."
        )));
    }
    let mut bindings: Vec<TriggerBinding> = Vec::new();
    for binding in &definition.bindings {
        let variable = check_variable(&binding.variable)?;
        if bindings.iter().any(|other| other.variable == variable) {
            return Err(CoreError::invalid(format!("Bind {variable} only once.")));
        }
        bindings.push(TriggerBinding {
            path: clean_path(&binding.path, "Each binding's path")?,
            variable,
        });
    }
    Ok(TriggerDefinition {
        name,
        match_rule,
        bindings,
    })
}

/// The trigger's own bindings, as variables.
fn bound_variables(definition: &TriggerDefinition) -> Vec<TriggerVariable> {
    definition
        .bindings
        .iter()
        .map(|binding| TriggerVariable {
            name: binding.variable.clone(),
            path: binding.path.clone(),
        })
        .collect()
}

/// Every variable a trigger offers: its bindings, then what every one of
/// its sources provides, since a delivery fills in only its own source's.
/// A binding can't reuse a name any source provides.
pub(crate) fn variables(
    definition: &TriggerDefinition,
    sources: &[&SourceDefinition],
) -> Result<Vec<TriggerVariable>, CoreError> {
    let mut variables = bound_variables(definition);
    for source in sources {
        for provided in source.provided() {
            if variables
                .iter()
                .any(|variable| variable.name == provided.name)
            {
                return Err(CoreError::invalid(format!(
                    "{{{{{}}}}} comes from the GitHub source already. Remove the binding, or name it differently.",
                    provided.name
                )));
            }
        }
    }
    let Some((first, rest)) = sources.split_first() else {
        return Ok(variables);
    };
    variables.extend(first.provided().into_iter().filter(|provided| {
        rest.iter().all(|other| {
            other
                .provided()
                .iter()
                .any(|variable| variable.name == provided.name)
        })
    }));
    Ok(variables)
}

/// What a stored trigger offers its workflows, with its current sources.
pub(crate) fn offered(
    conn: &rusqlite::Connection,
    trigger: &Trigger,
) -> Result<Vec<TriggerVariable>, CoreError> {
    let sources = sources::store::for_trigger(conn, trigger.id)?;
    variables(&trigger.definition, &kinds(&sources))
}

/// The definitions of `sources`, as `variables` takes them.
fn kinds(sources: &[TriggerSource]) -> Vec<&SourceDefinition> {
    sources.iter().map(|source| &source.definition).collect()
}

/// Validate the combined variables offered by the trigger and its sources.
pub(crate) fn check_change(
    definition: &TriggerDefinition,
    sources: &[&SourceDefinition],
) -> Result<(), CoreError> {
    let _variables = variables(definition, sources)?;
    Ok(())
}

/// Check the new trigger and sources inside their write transaction, so an
/// enabled workflow never loses the variables its instructions need.
fn check_workflows(conn: &rusqlite::Connection, trigger_id: TriggerId) -> Result<(), CoreError> {
    for workflow in crate::workflows::store::all(conn)?
        .into_iter()
        .filter(|workflow| {
            workflow.state == crate::workflows::WorkflowState::Enabled
                && workflow.definition.uses_trigger(trigger_id)
        })
    {
        crate::workflows::actions::runnable(conn, &workflow.definition)?;
    }
    Ok(())
}

fn bounded(value: String) -> String {
    if value.chars().count() <= MAX_BOUND_CHARS {
        return value;
    }
    let mut cut: String = value.chars().take(MAX_BOUND_CHARS).collect();
    cut.push('…');
    cut
}

pub(crate) fn body_hash(body: &str) -> String {
    format!(
        "sha256:{}",
        signature::hex(&signature::sha256(body.as_bytes()))
    )
}

fn received(
    trigger_id: TriggerId,
    status: DeliveryStatus,
    external_id: Option<String>,
    event_id: Option<EventId>,
    detail: Option<String>,
) -> ActionOutcome {
    ActionOutcome::ExternalEventReceived {
        trigger_id,
        status,
        external_id,
        event_id,
        detail,
    }
}

fn hmac_body_hash(definition: &SourceDefinition, body: &str) -> Option<String> {
    matches!(
        definition,
        SourceDefinition::Http {
            auth: sources::HttpAuth::Hmac { .. },
            ..
        }
    )
    .then(|| body_hash(body))
}

fn existing_delivery(
    tx: &rusqlite::Connection,
    trigger_id: TriggerId,
    definition: &SourceDefinition,
    external_id: &str,
    recorded_body_hash: Option<&str>,
) -> Result<Option<EventId>, CoreError> {
    if let Some(existing) = store::delivery_event(tx, trigger_id, external_id)? {
        return Ok(Some(existing));
    }
    if matches!(
        definition,
        SourceDefinition::Http { auth, delivery_id }
            if sources::http::uses_unsigned_delivery_id(auth, delivery_id)
    ) && let Some(hash) = recorded_body_hash
    {
        return store::delivery_event_by_body_hash(tx, trigger_id, hash);
    }
    Ok(None)
}

fn extract_bindings(
    trigger: &TriggerDefinition,
    source: &SourceDefinition,
    payload: &Value,
) -> BTreeMap<String, String> {
    let mut bindings = BTreeMap::new();
    for variable in bound_variables(trigger) {
        if let Some(value) = path::text(payload, &variable.path) {
            let _bound = bindings.insert(variable.name, bounded(value));
        }
    }
    // A field the source knows about but the service left empty
    // (an issue with no description) is empty, not missing.
    for variable in source.provided() {
        if path::lookup(payload, &variable.path).is_some() {
            let value = path::text(payload, &variable.path).unwrap_or_default();
            let _first = bindings
                .entry(variable.name)
                .or_insert_with(|| bounded(value));
        }
    }
    bindings
}

impl Core {
    /// Adds a trigger with its first source, in one step, so a trigger
    /// never exists half made.
    pub(crate) fn create_trigger(
        &self,
        id: ActionId,
        definition: &TriggerDefinition,
        source: &TriggerSourceInput,
    ) -> Result<ActionOutcome, CoreError> {
        let definition = validate(definition)?;
        let now = self.now();
        self.commit(id, |tx| {
            let _variables = variables(&definition, &[&source.definition])?;
            let trigger = Trigger {
                id: TriggerId::generate(),
                definition,
                created_at: now,
                updated_at: now,
            };
            store::insert(tx, &trigger)?;
            crate::db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    None,
                    EventPayload::TriggerSaved {
                        trigger_id: trigger.id,
                        name: trigger.definition.name.clone(),
                    },
                ),
            )?;
            let _source = self.add_source(tx, id, trigger.id, source, now)?;
            Ok(ActionOutcome::TriggerSaved {
                trigger: Box::new(trigger),
            })
        })
    }

    /// Changes a trigger's name, match rule, or bindings.
    pub(crate) fn edit_trigger(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        trigger_id: TriggerId,
        definition: &TriggerDefinition,
    ) -> Result<ActionOutcome, CoreError> {
        let definition = validate(definition)?;
        let now = self.now();
        let mut trigger = store::require(tx, trigger_id)?;
        let sources = sources::store::for_trigger(tx, trigger_id)?;
        check_change(&definition, &kinds(&sources))?;
        trigger.definition = definition;
        trigger.updated_at = now;
        store::update(tx, &trigger)?;
        check_workflows(tx, trigger_id)?;
        // After validation, so a person is only asked about a change that
        // can apply. A refusal rolls back the update.
        crate::workflows::person::require_for_trigger(tx, id, trigger_id)?;
        crate::db::insert_event(
            tx,
            &self.event(
                id,
                None,
                None,
                EventPayload::TriggerSaved {
                    trigger_id,
                    name: trigger.definition.name.clone(),
                },
            ),
        )?;
        Ok(ActionOutcome::TriggerSaved {
            trigger: Box::new(trigger),
        })
    }

    /// Removes a trigger no workflow uses, with its sources. Its
    /// deliveries stay recorded.
    pub(crate) fn delete_trigger(
        &self,
        id: ActionId,
        trigger_id: TriggerId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let trigger = store::require(tx, trigger_id)?;
            if let Some(name) = crate::workflows::store::using_trigger(tx, trigger_id)?.first() {
                return Err(CoreError::invalid(format!(
                    "The workflow {name} uses this trigger. Archive it or change its trigger first."
                )));
            }
            for source in sources::store::for_trigger(tx, trigger_id)? {
                sources::store::delete(tx, source.id)?;
            }
            store::delete(tx, trigger_id)?;
            crate::db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    None,
                    EventPayload::TriggerDeleted {
                        trigger_id,
                        name: trigger.definition.name.clone(),
                    },
                ),
            )?;
            Ok(ActionOutcome::TriggerDeleted {
                trigger: Box::new(trigger),
            })
        })
    }

    /// Verifies, deduplicates, and records one delivery. A duplicate or a
    /// rejection is an outcome, not an error. `polled_item` is the identity
    /// of an item MergeTray polled, which the actor policy has already
    /// admitted; it needs no secret.
    pub(crate) fn receive_external_event(
        &self,
        id: ActionId,
        trigger_id: TriggerId,
        source_id: TriggerSourceId,
        headers: &BTreeMap<String, String>,
        body: &str,
        polled_item: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let reject = |reason: String| {
            Ok(received(
                trigger_id,
                DeliveryStatus::Rejected,
                None,
                None,
                Some(reason),
            ))
        };
        self.commit(id, |tx| {
            let (source, secret) = sources::store::require_with_secret(tx, source_id)?;
            if source.trigger_id != trigger_id {
                return Err(CoreError::invalid(
                    "This source belongs to another trigger.",
                ));
            }
            let trigger = store::require(tx, trigger_id)?;
            if !source.enabled {
                return reject("This source is paused.".to_owned());
            }
            if body.len() > MAX_BODY_BYTES {
                return reject(format!(
                    "The body is larger than {} KB.",
                    MAX_BODY_BYTES / 1024
                ));
            }
            if let Some(reason) = sources::authenticate(
                &source.definition,
                secret.as_deref(),
                headers,
                body,
                polled_item,
            ) {
                return reject(reason);
            }
            let payload = serde_json::from_str::<Value>(body)
                .unwrap_or_else(|_not_json| Value::String(body.to_owned()));
            let identity =
                sources::identity(&source.definition, headers, &payload, body, polled_item)
                    .ok_or_else(|| CoreError::invalid("A polled item needs its identity."))?;
            let external_id = if identity.chars().count() <= MAX_EXTERNAL_ID_CHARS {
                identity
            } else {
                body_hash(&identity)
            };
            let recorded_body_hash = hmac_body_hash(&source.definition, body);
            if let Some(existing) = existing_delivery(
                tx,
                trigger_id,
                &source.definition,
                &external_id,
                recorded_body_hash.as_deref(),
            )? {
                return Ok(received(
                    trigger_id,
                    DeliveryStatus::Duplicate,
                    Some(external_id),
                    Some(existing),
                    None,
                ));
            }
            let definition = &trigger.definition;
            let matched = definition
                .match_rule
                .as_ref()
                .is_none_or(|rule| rule.matches(&payload));
            let bindings = extract_bindings(definition, &source.definition, &payload);
            let event = self.event(
                id,
                None,
                None,
                EventPayload::ExternalEventReceived {
                    trigger_id,
                    source_id,
                    external_id: external_id.clone(),
                    body_hash: recorded_body_hash,
                    matched,
                    bindings,
                    payload,
                },
            );
            crate::db::insert_event(tx, &event)?;
            Ok(received(
                trigger_id,
                if matched {
                    DeliveryStatus::Accepted
                } else {
                    DeliveryStatus::Unmatched
                },
                Some(external_id),
                Some(event.id),
                None,
            ))
        })
    }

    /// Dispatches one delivery through a source that presents a secret, as
    /// that source's external actor, and tells views to refresh. The
    /// loopback port, `mergetray://hook` links, and `mergetray hook` all
    /// deliver through here, each only to its own kind of source; another
    /// kind is reported as not found.
    pub(crate) fn deliver_external(
        &self,
        transport: Transport,
        source_id: TriggerSourceId,
        headers: BTreeMap<String, String>,
        body: String,
    ) -> Result<ActionOutcome, CoreError> {
        let (source, secret) = sources::store::require_with_secret(&*self.lock()?, source_id)?;
        let carries = match transport {
            Transport::Http => matches!(source.definition, SourceDefinition::Http { .. }),
            Transport::Link => matches!(source.definition, SourceDefinition::Link),
        };
        if !carries {
            return Err(CoreError::not_found("Source", &source_id));
        }
        let trigger_id = source.trigger_id;
        // Reject unauthenticated or badly signed HTTP requests before dispatching
        // an action so an attacker flooding a tunneled webhook endpoint cannot
        // write unbounded rows to the `actions` table.
        if transport == Transport::Http
            && let Some(reason) =
                sources::authenticate(&source.definition, secret.as_deref(), &headers, &body, None)
        {
            tracing::warn!(
                %trigger_id,
                %source_id,
                %reason,
                "rejected unauthenticated HTTP delivery"
            );
            return Ok(received(
                trigger_id,
                DeliveryStatus::Rejected,
                None,
                None,
                Some(reason),
            ));
        }
        let result = self.dispatch(
            crate::actions::Actor::External {
                trigger_id,
                source_id,
            },
            crate::actions::Action::ReceiveExternalEvent {
                trigger_id,
                source_id,
                headers,
                body,
                external_id: None,
            },
        );
        if let Some(notify) = &self.deps.on_change {
            (notify.0)();
        }
        result
    }

    /// Every trigger, oldest first, with its sources and variables.
    pub fn list_triggers(&self) -> Result<Vec<TriggerSummary>, CoreError> {
        let base = self.http_base_url()?;
        let hook = self
            .deps
            .signals
            .as_ref()
            .map(|signals| signals.hook.clone())
            .filter(|hook| !hook.is_empty());
        let conn = self.lock()?;
        store::all(&conn)?
            .into_iter()
            .map(|trigger| {
                let sources = sources::store::for_trigger(&conn, trigger.id)?;
                let variables = variables(&trigger.definition, &kinds(&sources))?;
                let summaries = sources
                    .into_iter()
                    .map(|source| {
                        sources::summarize(
                            &conn,
                            &trigger,
                            source,
                            base.as_deref(),
                            hook.as_deref(),
                        )
                    })
                    .collect::<Result<Vec<_>, CoreError>>()?;
                Ok(TriggerSummary {
                    workflows: crate::workflows::store::using_trigger(&conn, trigger.id)?,
                    sources: summaries,
                    variables,
                    trigger,
                })
            })
            .collect()
    }

    /// A trigger's newest `limit` deliveries and what each did.
    pub fn trigger_deliveries(
        &self,
        trigger_id: TriggerId,
        limit: u32,
    ) -> Result<Vec<TriggerDelivery>, CoreError> {
        let conn = self.lock()?;
        let _trigger = store::require(&conn, trigger_id)?;
        store::deliveries(&conn, trigger_id, limit.min(200))
    }

    /// Records where the loopback HTTP endpoint accepts deliveries.
    pub(crate) fn set_http_address(&self, address: Option<std::net::SocketAddr>) {
        if let Ok(mut current) = self.http_address.lock() {
            *current = address;
        }
    }

    fn http_base_url(&self) -> Result<Option<String>, CoreError> {
        Ok(self
            .http_address
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .map(|address| format!("http://{address}/hooks/")))
    }
}

/// How a delivery from outside arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transport {
    /// The loopback HTTP port.
    Http,
    /// A `mergetray://hook` link or `mergetray hook`.
    Link,
}

/// The source as an outcome, for actions that change one.
pub(crate) fn source_saved(source: TriggerSource) -> ActionOutcome {
    ActionOutcome::TriggerSourceSaved {
        source: Box::new(source),
    }
}

/// The event recording a person's change to a source.
pub(crate) fn source_changed(
    conn: &rusqlite::Connection,
    source: &TriggerSource,
    change: SourceChange,
) -> Result<EventPayload, CoreError> {
    Ok(EventPayload::TriggerSourceChanged {
        source_id: source.id,
        trigger_id: source.trigger_id,
        description: sources::describe(conn, &source.definition)?,
        change,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trigger_offers_only_what_every_source_provides() {
        let github = |watch| SourceDefinition::Github {
            repository_id: crate::ids::RepositoryId::generate(),
            watch,
        };
        let issues = github(sources::GithubWatch::IssueLabeled {
            label: "agent".to_owned(),
        });
        let releases = github(sources::GithubWatch::ReleasePublished);
        let definition = TriggerDefinition {
            name: "Mixed".to_owned(),
            match_rule: None,
            bindings: Vec::new(),
        };
        let names = |sources: &[&SourceDefinition]| -> Vec<String> {
            variables(&definition, sources)
                .unwrap()
                .into_iter()
                .map(|variable| variable.name)
                .collect()
        };
        assert_eq!(names(&[&issues, &releases]), ["repository"]);
        assert!(names(&[&issues, &SourceDefinition::Link]).is_empty());
        assert!(names(&[&issues]).contains(&"issue_title".to_owned()));
    }
}
