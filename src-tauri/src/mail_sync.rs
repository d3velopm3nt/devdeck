//! Who is syncing what: one sync per account at a time, one true "finished",
//! and progress that does not flood the interface.
//!
//! Kept apart from `mail.rs` because none of it knows what mail is.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One lock per account.
///
/// Two syncs of the same mailbox both read "the newest message I hold" before
/// either has stored anything, so both download the same mail. Taking turns
/// makes the second one the cheap check for anything new that it should be.
#[derive(Default)]
pub struct Gates(Mutex<HashMap<i64, Arc<Mutex<()>>>>);

impl Gates {
    pub fn for_account(&self, id: i64) -> Arc<Mutex<()>> {
        let mut gates = self.0.lock().unwrap_or_else(|p| p.into_inner());
        gates.entry(id).or_default().clone()
    }
}

/// How many syncs are running, so only the last one out says it is over.
#[derive(Default)]
pub struct Runs(Mutex<usize>);

/// One running sync. Dropping it ends it, so a sync that panics is not counted
/// as running for the rest of the session.
pub struct Run<'a> {
    runs: &'a Runs,
    ended: bool,
}

impl Runs {
    pub fn begin(&self) -> Run<'_> {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) += 1;
        Run {
            runs: self,
            ended: false,
        }
    }
}

impl Run<'_> {
    fn end(&mut self) -> bool {
        let mut left = self.runs.0.lock().unwrap_or_else(|p| p.into_inner());
        if !self.ended {
            self.ended = true;
            *left -= 1;
        }
        *left == 0
    }

    /// Ends this sync. True when no other is still going.
    pub fn finish(mut self) -> bool {
        self.end()
    }
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        self.end();
    }
}

/// Spaces out progress reports: a first sync stores hundreds of messages, and
/// an event for each is work spent on numbers nobody can read that fast.
pub struct Throttle {
    every: Duration,
    sent: Option<Instant>,
}

impl Throttle {
    pub fn new(every: Duration) -> Self {
        Self { every, sent: None }
    }

    /// Whether to report now. `always` is for a report that must not be lost,
    /// such as the start of a folder or its last message.
    pub fn due(&mut self, now: Instant, always: bool) -> bool {
        let due = always
            || !self
                .sent
                .is_some_and(|t| now.duration_since(t) < self.every);
        if due {
            self.sent = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_syncs_of_one_account_take_turns_and_other_accounts_do_not_wait() {
        let gates = Gates::default();
        let first = gates.for_account(1);
        let _held = first.lock().unwrap();
        assert!(gates.for_account(1).try_lock().is_err());
        assert!(gates.for_account(2).try_lock().is_ok());
    }

    #[test]
    fn only_the_last_sync_to_finish_is_the_end() {
        let runs = Runs::default();
        let (a, b) = (runs.begin(), runs.begin());
        assert!(!a.finish());
        assert!(b.finish());
    }

    #[test]
    fn a_sync_that_dies_does_not_leave_the_rest_running_forever() {
        let runs = Runs::default();
        drop(runs.begin());
        assert!(runs.begin().finish());
    }

    #[test]
    fn progress_is_spaced_out_but_the_first_and_last_always_go() {
        let start = Instant::now();
        let mut t = Throttle::new(Duration::from_millis(100));
        assert!(t.due(start, false));
        assert!(!t.due(start + Duration::from_millis(50), false));
        assert!(t.due(start + Duration::from_millis(60), true));
        assert!(!t.due(start + Duration::from_millis(110), false));
        assert!(t.due(start + Duration::from_millis(170), false));
    }
}
