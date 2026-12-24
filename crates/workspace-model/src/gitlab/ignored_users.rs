//! The users whose comments don't count ("Ignore comments from": bots such as SonarQube or CI).
//! Their notes go from each activity a poll reads before its states, alerts, dots and reminders
//! are found ([`Polled::without_ignored`]); what those still need of them stays in [`Ignored`].

use std::collections::{BTreeMap, BTreeSet};

use super::merge_requests::Polled;
use super::review_state::{Activity, Key, Thread};

#[cfg(test)]
mod tests;

/// The usernames ignored, lowercase.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IgnoredUsers(BTreeSet<String>);

impl IgnoredUsers {
    /// The usernames in `text` as typed in the settings: separated by commas, spaces and one "@"
    /// in front dropped, empty entries skipped.
    pub fn parse(text: &str) -> Self {
        let usernames = text
            .split(',')
            .map(str::trim)
            .map(|entry| entry.strip_prefix('@').unwrap_or(entry).trim_start())
            .filter(|username| !username.is_empty())
            .map(str::to_lowercase);
        Self(usernames.collect())
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What was left out of an [`Activity`], as far as alerts and approvals need it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ignored {
    /// The newest note left out: recorded as alerted, so that no longer ignoring its author
    /// brings no old toast.
    pub(super) newest_note: Option<i64>,
    /// The polling user's newest note, also one in a thread left out: it still reads everything
    /// before it.
    pub(super) own_note: Option<i64>,
    /// The ignored users whose approval stands: it shows and alerts, but isn't a review.
    pub(super) approvers: BTreeSet<u64>,
}

/// Whom to ignore for one user, never themselves.
struct Filter<'a> {
    ignored: &'a IgnoredUsers,
    user_id: u64,
}

impl Filter<'_> {
    fn ignores(&self, id: u64, username: &str) -> bool {
        id != self.user_id && self.ignored.0.contains(&username.to_lowercase())
    }

    /// Take the ignored users' notes out of `thread`, on a merge request by `author_id`; whether
    /// it still counts: not one they started where at most the author wrote besides.
    fn keeps(&self, thread: &mut Thread, author_id: u64) -> bool {
        let started_by_ignored = thread
            .notes
            .first()
            .is_some_and(|note| self.ignores(note.author_id, &note.username));
        thread
            .notes
            .retain(|note| !self.ignores(note.author_id, &note.username));
        let someone_else_wrote = thread.notes.iter().any(|note| note.author_id != author_id);
        !started_by_ignored || someone_else_wrote
    }
}

impl Activity {
    /// Leave out what `filter` ignores of this merge request by `author_id`.
    fn leave_out(&mut self, filter: &Filter, author_id: u64) {
        self.ignored = Ignored {
            newest_note: self
                .notes()
                .filter(|note| filter.ignores(note.author_id, &note.username))
                .map(|note| note.created)
                .max(),
            own_note: self.last_note_by(filter.user_id),
            approvers: self
                .approvers
                .iter()
                .filter(|approver| filter.ignores(approver.id, &approver.username))
                .map(|approver| approver.id)
                .collect(),
        };
        self.approval_notes
            .retain(|note| !filter.ignores(note.user_id, &note.username));
        self.threads
            .retain_mut(|thread| filter.keeps(thread, author_id));
    }
}

impl Polled {
    /// This poll without the comments of `ignored`, but the polling user's own.
    pub fn without_ignored(mut self, ignored: &IgnoredUsers) -> Self {
        if ignored.is_empty() {
            return self;
        }
        let filter = Filter {
            ignored,
            user_id: self.user_id,
        };
        let authors = self.authors();
        for (key, read) in &mut self.reviews {
            if let (Ok(activity), Some(&author_id)) = (read, authors.get(key)) {
                activity.leave_out(&filter, author_id);
            }
        }
        self
    }

    /// Who wrote each listed merge request.
    fn authors(&self) -> BTreeMap<Key, u64> {
        self.projects
            .iter()
            .filter_map(|(_, list)| list.as_ref().ok())
            .flatten()
            .map(|request| ((request.project_id, request.iid), request.author_id))
            .collect()
    }
}
