//! The sources pass: polls each enabled polled source that's due and
//! delivers each new item to its trigger as `ReceiveExternalEvent` by
//! `Actor::Source`.
//! The app calls it on its pull request sync timer.
//!
//! Reading the service is an observation; the cursor and poll status are
//! written straight to the source (rule 7). Each delivery is an action, so
//! it's logged and deduplicated like any other. A failed poll is recorded on
//! the source with the tool's error and waits longer before the next try.

use std::collections::HashSet;

use super::{PollStatus, SourceDefinition, TriggerSource, github, store};
use crate::actions::{Action, ActionOutcome, Actor};
use crate::service::Core;
use crate::time::Timestamp;
use crate::tools::github::SourceError;
use crate::triggers::DeliveryStatus;

/// How often an enabled source is polled while it's healthy.
pub const POLL_INTERVAL_MILLIS: i64 = 60 * 1000;
/// The longest wait after failures in a row.
pub const MAX_BACKOFF_MILLIS: i64 = 30 * 60 * 1000;

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourcesPass {
    pub polled: u32,
    /// Items recorded on their trigger, matched or not.
    pub delivered: u32,
    pub failed: u32,
}

impl SourcesPass {
    pub const fn changed(self) -> bool {
        self.delivered > 0 || self.failed > 0
    }
}

/// The wait before the next poll after `failures` failed polls in a row.
const fn wait_after(failures: u32) -> i64 {
    if failures == 0 {
        return POLL_INTERVAL_MILLIS;
    }
    let doublings = if failures > 5 { 5 } else { failures };
    let wait = POLL_INTERVAL_MILLIS.saturating_mul(1_i64 << doublings);
    if wait > MAX_BACKOFF_MILLIS {
        MAX_BACKOFF_MILLIS
    } else {
        wait
    }
}

fn describe(error: &SourceError) -> String {
    match error.detail() {
        Some(detail) => format!("{error} {detail}"),
        None => error.to_string(),
    }
}

/// What polling one source came to.
struct Polled {
    delivered: u32,
    cursor: Option<Timestamp>,
    /// The poll failed; the next one waits longer.
    error: Option<String>,
    /// An item the trigger rejected. Shown on the source, but the poll
    /// worked and the item isn't sent again.
    rejected: Option<String>,
}

impl Core {
    /// One pass over the sources due now. Does nothing once shutdown has begun.
    pub fn poll_sources(&self) -> SourcesPass {
        let mut pass = SourcesPass::default();
        let mut status_changed = false;
        if self.is_stopping() {
            return pass;
        }
        let due = match self.lock().and_then(|conn| store::due(&conn, self.now())) {
            Ok(due) => due,
            Err(error) => {
                tracing::error!(%error, "could not read sources due a poll");
                return pass;
            }
        };
        for source in due {
            if self.is_stopping() {
                break;
            }
            let Some(poll) = source.poll.clone() else {
                continue;
            };
            pass.polled = pass.polled.saturating_add(1);
            let now = self.now();
            let polled = self.poll_source(&source, &poll);
            if self.is_stopping() {
                break;
            }
            pass.delivered = pass.delivered.saturating_add(polled.delivered);
            let failures = if polled.error.is_some() {
                pass.failed = pass.failed.saturating_add(1);
                tracing::warn!(source = %source.id, error = ?polled.error, "source poll failed");
                poll.failures.saturating_add(1)
            } else {
                0
            };
            let status = PollStatus {
                cursor: polled.cursor,
                last_polled_at: Some(now),
                last_delivered: polled.delivered,
                last_error: polled.error.or(polled.rejected),
                failures,
                next_poll_at: now.plus_millis(wait_after(failures)),
            };
            let recorded = self
                .lock()
                .and_then(|conn| store::record_poll(&conn, source.id, source.updated_at, &status));
            match recorded {
                Ok(()) => {
                    if poll.last_error != status.last_error || poll.failures != status.failures {
                        status_changed = true;
                    }
                }
                Err(error) => {
                    tracing::error!(source = %source.id, %error, "could not record a source poll");
                }
            }
        }
        if pass.changed() || status_changed {
            self.notify_change();
        }
        pass
    }

    /// New items from the service, oldest first, or why they couldn't be read.
    fn fetch_items(
        &self,
        source: &TriggerSource,
        poll: &PollStatus,
    ) -> Result<Vec<github::Item>, String> {
        match &source.definition {
            SourceDefinition::Github {
                repository_id,
                watch,
            } => {
                let repo = self
                    .lock()
                    .and_then(|conn| crate::db::load_repository(&conn, *repository_id))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "This source's repository is no longer registered.".to_owned())?
                    .repo
                    .ok_or_else(|| "This local repository has no GitHub remote.".to_owned())?;
                github::poll(self.deps.github.as_ref(), &repo, watch, poll.cursor)
                    .map_err(|error| describe(&error))
            }
            SourceDefinition::Http { .. } | SourceDefinition::Link => {
                Err("MergeTray doesn't poll this source.".to_owned())
            }
        }
    }

    fn poll_source(&self, source: &TriggerSource, poll: &PollStatus) -> Polled {
        let mut polled = Polled {
            delivered: 0,
            cursor: poll.cursor,
            error: None,
            rejected: None,
        };
        let trigger_id = source.trigger_id;
        let items = match self.fetch_items(source, poll) {
            Ok(items) => items,
            Err(error) => {
                polled.error = Some(error);
                return polled;
            }
        };
        let mut seen = HashSet::new();
        for item in items {
            if self.is_stopping() {
                break;
            }
            // A repeat within this poll, one already recorded, or one already
            // rejected moves the cursor without dispatching again.
            let recorded = if seen.insert(item.external_id.clone()) {
                self.lock().and_then(|conn| {
                    Ok(crate::triggers::store::delivery_event(
                        &conn,
                        trigger_id,
                        &item.external_id,
                    )?
                    .is_some()
                        || store::rejected_before(&conn, source.id, &item.external_id)?)
                })
            } else {
                Ok(true)
            };
            match recorded {
                Ok(true) => {}
                Ok(false) => {
                    let delivered = self.dispatch(
                        Actor::Source {
                            source_id: source.id,
                            trigger_id,
                        },
                        Action::ReceiveExternalEvent {
                            trigger_id,
                            source_id: source.id,
                            headers: std::collections::BTreeMap::new(),
                            body: item.body.to_string(),
                            external_id: Some(item.external_id.clone()),
                        },
                    );
                    match delivered {
                        Ok(ActionOutcome::ExternalEventReceived {
                            status: DeliveryStatus::Rejected,
                            detail,
                            ..
                        }) => {
                            polled.rejected = Some(format!(
                                "{} was not delivered: {}",
                                item.external_id,
                                detail.unwrap_or_default()
                            ));
                        }
                        Ok(ActionOutcome::ExternalEventReceived {
                            status: DeliveryStatus::Accepted | DeliveryStatus::Unmatched,
                            ..
                        }) => polled.delivered = polled.delivered.saturating_add(1),
                        Ok(_duplicate_or_other) => {}
                        Err(error) => {
                            polled.error = Some(error.to_string());
                            break;
                        }
                    }
                }
                Err(error) => {
                    polled.error = Some(error.to_string());
                    break;
                }
            }
            polled.cursor = Some(polled.cursor.map_or(item.at, |cursor| cursor.max(item.at)));
        }
        polled
    }
}
