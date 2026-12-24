//! The user's last review of a merge request: the newer of their newest note and their approval,
//! and what its author did since (docs/ux-decisions.md "Merge Requests page", "Approvals count as
//! reviews"). An approval's time is that of its system note, which still dates it once a push
//! removed it, or GitLab's `approved_at` while it stands, when sent and newer.

use super::merge_requests::MergeRequest;
use super::review_state::Activity;

#[cfg(test)]
mod tests;

/// The user's last review, and when they made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LastReview {
    Note(i64),
    Approval(i64),
    /// An approval that stands, but GitLab doesn't say since when: nothing is known to come
    /// after it.
    UndatedApproval,
}

impl Activity {
    /// The last review by `user_id`; none when they neither wrote a note nor approved, or
    /// withdrew their approval. An approval in the same second as a note is the newer.
    pub(super) fn last_review_by(&self, user_id: u64) -> Option<LastReview> {
        let approval = self.approval_time(user_id);
        if approval.is_none() && self.approved_by(user_id) {
            return Some(LastReview::UndatedApproval);
        }
        let note = self.last_note_by(user_id);
        if approval >= note {
            return approval.map(LastReview::Approval);
        }
        note.map(LastReview::Note)
    }

    /// When `user_id`, the polling user, last reviewed, as far as it is dated: what marks and
    /// alerts key on. Their note in a thread left out (`ignored_users`) counts.
    pub(super) fn last_review_time(&self, user_id: u64) -> Option<i64> {
        self.last_note_by(user_id)
            .max(self.ignored.own_note)
            .max(self.approval_time(user_id))
    }

    /// Whether `user_id`'s approval stands.
    pub(super) fn approved_by(&self, user_id: u64) -> bool {
        self.approvers.iter().any(|approver| approver.id == user_id)
    }

    /// Whether anyone but `author_id` reviewed it: wrote a note, or approved it. An approval a
    /// push removed still counts, one withdrawn or an ignored user's doesn't.
    pub(super) fn reviewed(&self, author_id: u64) -> bool {
        let approvers = self.approvers.iter().map(|approver| approver.id);
        let standing = approvers.filter(|id| !self.ignored.approvers.contains(id));
        let noted = self.approval_notes.iter().map(|note| note.user_id);
        self.notes()
            .map(|note| note.author_id)
            .chain(standing)
            .chain(noted.filter(|&user_id| self.approval_note_time(user_id).is_some()))
            .any(|user_id| user_id != author_id)
    }

    /// Whether `request`, someone else's, still waits for a first review: nobody reviewed it, or
    /// `user_id` is an assigned reviewer who didn't, whoever else did.
    pub(super) fn waits_for_review_by(&self, request: &MergeRequest, user_id: u64) -> bool {
        let asked = request.is_reviewer(user_id) && self.last_review_by(user_id).is_none();
        asked || !self.reviewed(request.author_id)
    }

    /// When `author_id` moved after `user_id`'s last review, in no order: their pushes, and
    /// their replies in threads the user wrote in unless that review is an approval (they are then
    /// usually finishing up).
    pub(super) fn moves_since_review(&self, author_id: u64, user_id: u64) -> Vec<i64> {
        let (reviewed, replies) = match self.last_review_by(user_id) {
            Some(LastReview::Note(at)) => (at, self.replies(author_id, user_id)),
            Some(LastReview::Approval(at)) => (at, Vec::new()),
            Some(LastReview::UndatedApproval) | None => return Vec::new(),
        };
        let pushes = self.pushes.iter().copied();
        replies
            .into_iter()
            .chain(pushes)
            .filter(|&moved| moved > reviewed)
            .collect()
    }

    /// When `author_id` wrote in the threads `user_id` wrote in.
    fn replies(&self, author_id: u64, user_id: u64) -> Vec<i64> {
        self.threads
            .iter()
            .filter(|thread| thread.written_in_by(user_id))
            .flat_map(|thread| &thread.notes)
            .filter(|note| note.author_id == author_id)
            .map(|note| note.created)
            .collect()
    }

    /// When `user_id` approved, unless they withdrew it or GitLab doesn't say. GitLab writes the
    /// note after `approved_at`: the newer of the two stays the same once the approval is removed,
    /// so nothing alerts twice for one review.
    fn approval_time(&self, user_id: u64) -> Option<i64> {
        let standing_since = self
            .approvers
            .iter()
            .find(|approver| approver.id == user_id)
            .and_then(|approver| approver.approved_at);
        standing_since.max(self.approval_note_time(user_id))
    }

    /// The time of `user_id`'s last approval note, unless a later one withdrew it.
    fn approval_note_time(&self, user_id: u64) -> Option<i64> {
        self.approval_notes
            .iter()
            .filter(|note| note.user_id == user_id)
            .max_by_key(|note| note.created)
            .filter(|note| note.approved)
            .map(|note| note.created)
    }
}
