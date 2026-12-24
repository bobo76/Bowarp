//! How many of the threads the user wrote in are resolved, as a To review row says it after its
//! review state ("3 of 5 resolved"). Threads that can't be resolved don't count.

use super::review_state::{Activity, ReviewState};

#[cfg(test)]
mod tests;

/// The resolvable threads the user wrote in on a merge request, one at least.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedThreads {
    resolved: usize,
    total: usize,
}

impl ResolvedThreads {
    /// Those of `activity` for `user_id`; none when they wrote in no resolvable thread.
    pub(super) fn of(activity: &Activity, user_id: u64) -> Option<Self> {
        let total = activity.resolvable_threads_of(user_id).count();
        let resolved = activity
            .resolvable_threads_of(user_id)
            .filter(|thread| thread.resolved)
            .count();
        (total > 0).then_some(Self { resolved, total })
    }

    /// Whether one of them is still open.
    pub(super) fn any_open(self) -> bool {
        self.resolved < self.total
    }

    /// Whether a row in `state` says it: To review's states that follow the user's review,
    /// "Approved by you" only while one is open.
    pub(super) fn shown_in(self, state: ReviewState) -> bool {
        match state {
            ReviewState::ToRecheck | ReviewState::WaitingOnAuthor => true,
            ReviewState::ApprovedByYou => self.any_open(),
            _ => false,
        }
    }

    /// The row's words.
    pub fn text(self) -> String {
        format!("{} of {} resolved", self.resolved, self.total)
    }

    pub fn tooltip(self) -> String {
        format!("Threads you wrote in: {}", self.text())
    }
}
