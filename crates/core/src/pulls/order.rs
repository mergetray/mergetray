//! Which pull request observation is newest. Refreshes can overlap: one that
//! started fetching earlier can finish saving later. Each fetch takes a ticket
//! before it starts, and only a ticket at least as new as the last one saved
//! may write, so an older observation never replaces a newer one (or prunes
//! threads and replies the newer one brought in).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::CoreError;
use crate::ids::PullRequestId;

#[derive(Debug, Default)]
pub(crate) struct ObservationOrder {
    next: AtomicU64,
    saved: Mutex<HashMap<PullRequestId, u64>>,
}

impl ObservationOrder {
    /// A ticket for an observation about to be fetched.
    pub(crate) fn begin(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst).saturating_add(1)
    }

    /// Whether the observation holding `ticket` may be saved for `pull`, and
    /// if so, records it as the newest. Call it while holding the database
    /// lock that the save happens under.
    pub(crate) fn accept(&self, pull: PullRequestId, ticket: u64) -> Result<bool, CoreError> {
        let mut saved = self
            .saved
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        let newest = saved.entry(pull).or_insert(0);
        if *newest > ticket {
            return Ok(false);
        }
        *newest = ticket;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_fetch_saved_later_is_refused() {
        let tickets = ObservationOrder::default();
        let pull = PullRequestId::generate();
        let other = PullRequestId::generate();
        let older = tickets.begin();
        let newer = tickets.begin();
        assert!(tickets.accept(pull, newer).unwrap());
        assert!(!tickets.accept(pull, older).unwrap());
        // Each pull request keeps its own order; a ticket may save again.
        assert!(tickets.accept(other, older).unwrap());
        assert!(tickets.accept(pull, newer).unwrap());
        assert!(tickets.accept(pull, tickets.begin()).unwrap());
    }
}
