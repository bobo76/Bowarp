//! A merge request's review state on the Merge Requests page, from GitLab's timestamps only
//! (docs/ux-decisions.md "Merge Requests page"): its discussions
//! (`GET /projects/:id/merge_requests/:iid/discussions`, system notes ignored but for the last
//! "marked as ready" time, which reminders read, and approvals, see `last_review`) and its diff
//! versions (`/versions`, one per push: commit dates lie after a rebase). A reviewer note is a
//! note by anyone but the author and the ignored users (`ignored_users`). [`ReviewStates`] keeps
//! each merge request's state with the `updated_at` it was read at, so a poll reads again only
//! those whose `updated_at` changed, or where the user became or stopped being a reviewer or a
//! thread resolved would matter, as that may not change it ([`ReviewStates::needs_reading`]), with
//! who approved it (`approvals`), read along, and how many of the user's threads are resolved
//! (`resolved_threads`).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::approvals::{self, Approval, ApprovalNote, Approver};
use super::connection::HttpOutcome;
use super::ignored_users::Ignored;
use super::last_review::LastReview;
use super::merge_requests::{self, Failure, MergeRequest};
use super::reminders::{self, Reminder, Reminders};
use super::resolved_threads::ResolvedThreads;

#[cfg(test)]
mod tests;

/// Notes or versions per page asked for: GitLab's maximum.
const PER_PAGE: usize = 100;
/// Merge requests whose discussions, versions and approvals are read at once in one poll.
pub const CONCURRENT_REVIEWS: usize = 4;

/// A merge request by project id and !iid.
pub type Key = (u64, u64);

/// Where a merge request's review stands for the user, in sort order: what waits on the user
/// first. Mine uses the threads to address, Waiting for review, Waiting on reviewers and No
/// open threads; To review uses Waiting for review, To re-check, Waiting on author, Reviewed
/// by others and Approved by you.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReviewState {
    /// Mine: unresolved threads started by someone else whose last note isn't the user's.
    ThreadsToAddress(usize),
    /// No reviewer note nor approval yet; in To review also while the user, an assigned reviewer,
    /// didn't review ([`Activity::waits_for_review_by`]).
    WaitingForReview,
    /// To review: after the user's last review, the author pushed, replied in a thread the user
    /// wrote in, or all the user's threads were dealt with ([`Activity::threads_dealt_with`]).
    /// After an approval, only a push counts ([`Activity::moves_since_review`]).
    ToRecheck,
    /// Mine: reviewers commented and threads are open, the user replied last in each.
    WaitingOnReviewers,
    /// To review: the user reviewed, nothing from the author since, and no approval of theirs
    /// stands.
    WaitingOnAuthor,
    /// To review: others commented or approved, the user didn't and isn't an assigned reviewer.
    ReviewedByOthers,
    /// To review: the user's approval stands, and nothing calls them back since their last review.
    ApprovedByYou,
    /// Mine: reviewers commented or approved, no thread left open.
    NoOpenThreads,
    /// Not read yet, or its discussions or versions couldn't be read.
    #[default]
    Unknown,
}

/// The icon drawn before a state's text (the label is never color alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateIcon {
    Threads,
    Eye,
    Recheck,
    Clock,
    Check,
    Users,
    Unknown,
}

impl ReviewState {
    /// The label's text.
    pub fn text(self) -> String {
        match self {
            Self::ThreadsToAddress(1) => "1 thread to address".to_owned(),
            Self::ThreadsToAddress(count) => format!("{count} threads to address"),
            Self::WaitingForReview => "Waiting for review".to_owned(),
            Self::ToRecheck => "To re-check".to_owned(),
            Self::WaitingOnReviewers => "Waiting on reviewers".to_owned(),
            Self::WaitingOnAuthor => "Waiting on author".to_owned(),
            Self::ReviewedByOthers => "Reviewed by others".to_owned(),
            Self::ApprovedByYou => "Approved by you".to_owned(),
            Self::NoOpenThreads => "No open threads".to_owned(),
            Self::Unknown => "State unknown".to_owned(),
        }
    }

    pub fn icon(self) -> StateIcon {
        match self {
            Self::ThreadsToAddress(_) => StateIcon::Threads,
            Self::WaitingForReview => StateIcon::Eye,
            Self::ToRecheck => StateIcon::Recheck,
            Self::WaitingOnReviewers | Self::WaitingOnAuthor => StateIcon::Clock,
            Self::ReviewedByOthers => StateIcon::Users,
            Self::NoOpenThreads | Self::ApprovedByYou => StateIcon::Check,
            Self::Unknown => StateIcon::Unknown,
        }
    }

    /// Whether the label draws accented in Mine: its first state only, the others are passive.
    pub fn accented_in_mine(self) -> bool {
        matches!(self, Self::ThreadsToAddress(_))
    }

    /// Whether the label draws accented in To review: its first state and To re-check.
    pub fn accented_in_to_review(self) -> bool {
        matches!(self, Self::WaitingForReview | Self::ToRecheck)
    }

    /// Its place in the sort: what waits on the user first.
    pub fn rank(self) -> u8 {
        match self {
            Self::ThreadsToAddress(_) => 0,
            Self::WaitingForReview => 1,
            Self::ToRecheck => 2,
            Self::WaitingOnReviewers => 3,
            Self::WaitingOnAuthor => 4,
            Self::ReviewedByOthers => 5,
            Self::ApprovedByYou => 6,
            Self::NoOpenThreads => 7,
            Self::Unknown => 8,
        }
    }
}

/// A note other than a system one: who wrote it and when (seconds since 1970).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Note {
    pub author_id: u64,
    /// The author's name, as the comment alert says it.
    pub author: String,
    /// The author's username, by which their comments are ignored (`ignored_users`).
    pub username: String,
    pub created: i64,
}

/// A discussion with its system notes left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thread {
    /// Whether it can be resolved (a diff or a "start a thread" comment).
    pub resolvable: bool,
    pub resolved: bool,
    /// Who resolved it, and when; none while open, or when GitLab doesn't say.
    pub resolved_by: Option<u64>,
    pub resolved_at: Option<i64>,
    /// Oldest first.
    pub notes: Vec<Note>,
}

/// What dealt with a thread: when, and by whom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Dealt {
    at: i64,
    by: u64,
}

impl Thread {
    /// A resolvable thread not resolved yet.
    pub(super) fn open(&self) -> bool {
        self.resolvable && !self.resolved
    }

    fn last_by(&self, user_id: u64) -> bool {
        self.notes
            .last()
            .is_some_and(|note| note.author_id == user_id)
    }

    pub(super) fn written_in_by(&self, user_id: u64) -> bool {
        self.notes.iter().any(|note| note.author_id == user_id)
    }

    /// The notes after `user_id`'s last one: all of them when they never wrote in it.
    pub(super) fn notes_after_last_by(&self, user_id: u64) -> &[Note] {
        let start = self
            .notes
            .iter()
            .rposition(|note| note.author_id == user_id)
            .map_or(0, |last| last + 1);
        &self.notes[start..]
    }

    /// What dealt with it for `user_id`: resolving it, by anyone, else the author's first answer
    /// after the user's last note. None when nothing did, or GitLab doesn't say who resolved it
    /// or when.
    fn dealt_with(&self, author_id: u64, user_id: u64) -> Option<Dealt> {
        if self.resolved {
            return Some(Dealt {
                at: self.resolved_at?,
                by: self.resolved_by?,
            });
        }
        self.notes_after_last_by(user_id)
            .iter()
            .find(|note| note.author_id == author_id)
            .map(|answer| Dealt {
                at: answer.created,
                by: author_id,
            })
    }
}

/// The newest notes on a merge request for one user: theirs, or their approval when newer
/// ([`Activity::last_review_time`]), and anyone else's (0: none), what
/// [`crate::gitlab::seen::SeenState::is_new`] reads of its activity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoteTimes {
    pub own: i64,
    pub others: i64,
}

impl NoteTimes {
    /// The newest of `activity` by `user_id` and by anyone else.
    pub fn of(activity: &Activity, user_id: u64) -> Self {
        let others = activity.notes().filter(|note| note.author_id != user_id);
        Self {
            own: activity.last_review_time(user_id).unwrap_or(0),
            others: others.map(|note| note.created).max().unwrap_or(0),
        }
    }
}

/// What a merge request's state is read from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    pub threads: Vec<Thread>,
    /// When each diff version was made (each push, the first one included).
    pub pushes: Vec<i64>,
    /// When a system note last said it was marked ready (out of Draft); none when none did.
    pub marked_ready: Option<i64>,
    /// Who approved it, as it stands.
    pub approvers: Vec<Approver>,
    /// How many approvals are still missing; none when GitLab doesn't say.
    pub approvals_left: Option<u64>,
    /// The system notes about approvals given and withdrawn.
    pub approval_notes: Vec<ApprovalNote>,
    /// What was left out of it.
    pub ignored: Ignored,
}

impl Activity {
    /// The activity of the `discussions` and `pushes` read.
    pub fn new(discussions: Vec<Discussion>, pushes: Vec<i64>) -> Self {
        let marked_ready = discussions
            .iter()
            .filter_map(|discussion| discussion.marked_ready)
            .max();
        let approval_notes = discussions
            .iter()
            .flat_map(|discussion| &discussion.approval_notes)
            .cloned()
            .collect();
        let threads = discussions
            .into_iter()
            .filter_map(|discussion| discussion.thread)
            .collect();
        Self {
            threads,
            pushes,
            marked_ready,
            approvers: Vec::new(),
            approvals_left: None,
            approval_notes,
            ignored: Ignored::default(),
        }
    }

    /// Every note of every thread.
    pub fn notes(&self) -> impl Iterator<Item = &Note> {
        self.threads.iter().flat_map(|thread| &thread.notes)
    }

    pub(super) fn has_open_threads(&self) -> bool {
        self.threads.iter().any(Thread::open)
    }

    /// Whether someone other than `user_id` resolved the thread resolved last; no when GitLab
    /// doesn't say who. Without times, or with equal ones, all those threads must be theirs.
    pub(super) fn last_resolved_by_other(&self, user_id: u64) -> bool {
        let resolved = || self.threads.iter().filter(|thread| thread.resolved);
        let latest = resolved().filter_map(|thread| thread.resolved_at).max();
        let mut last = resolved()
            .filter(|thread| thread.resolved_at.is_none() || thread.resolved_at == latest)
            .peekable();
        let by_other = |thread: &Thread| thread.resolved_by.is_some_and(|by| by != user_id);
        last.peek().is_some() && last.all(by_other)
    }

    /// `user_id`'s newest note, whatever they approved ([`Self::last_review_time`] for both).
    pub(super) fn last_note_by(&self, user_id: u64) -> Option<i64> {
        self.notes()
            .filter(|note| note.author_id == user_id)
            .map(|note| note.created)
            .max()
    }

    /// The threads `user_id` wrote in that can be resolved.
    pub(super) fn resolvable_threads_of(&self, user_id: u64) -> impl Iterator<Item = &Thread> {
        self.threads
            .iter()
            .filter(move |thread| thread.resolvable && thread.written_in_by(user_id))
    }

    /// How many resolvable threads `user_id` wrote in, once `author_id` or others dealt with them
    /// all after the user's last note. None when there are none, one is left, the user made the
    /// last move by resolving one, or approved since that note.
    pub(super) fn threads_dealt_with(&self, author_id: u64, user_id: u64) -> Option<usize> {
        let Some(LastReview::Note(last_note)) = self.last_review_by(user_id) else {
            return None;
        };
        let dealt = self
            .resolvable_threads_of(user_id)
            .map(|thread| thread.dealt_with(author_id, user_id))
            .collect::<Option<Vec<Dealt>>>()?;
        let latest = dealt.iter().map(|dealt| dealt.at).max()?;
        let by_user = dealt
            .iter()
            .any(|dealt| dealt.at == latest && dealt.by == user_id);
        (latest > last_note && !by_user).then_some(dealt.len())
    }
}

/// `request`'s state for `user_id`: Mine's states when the user wrote it, else To review's.
pub fn review_state(request: &MergeRequest, activity: &Activity, user_id: u64) -> ReviewState {
    if request.author_id == user_id {
        mine_state(activity, user_id)
    } else {
        to_review_state(request, activity, user_id)
    }
}

fn mine_state(activity: &Activity, user_id: u64) -> ReviewState {
    let to_address = activity
        .threads
        .iter()
        .filter(|thread| thread.open() && !thread.last_by(user_id))
        .count();
    if to_address > 0 {
        return ReviewState::ThreadsToAddress(to_address);
    }
    if !activity.reviewed(user_id) {
        return ReviewState::WaitingForReview;
    }
    if activity.has_open_threads() {
        ReviewState::WaitingOnReviewers
    } else {
        ReviewState::NoOpenThreads
    }
}

fn to_review_state(request: &MergeRequest, activity: &Activity, user_id: u64) -> ReviewState {
    if activity.waits_for_review_by(request, user_id) {
        return ReviewState::WaitingForReview;
    }
    if activity.last_review_by(user_id).is_none() {
        return ReviewState::ReviewedByOthers;
    }
    let author_id = request.author_id;
    let dealt_with = activity.threads_dealt_with(author_id, user_id).is_some();
    if dealt_with || !activity.moves_since_review(author_id, user_id).is_empty() {
        return ReviewState::ToRecheck;
    }
    if activity.approved_by(user_id) {
        return ReviewState::ApprovedByYou;
    }
    ReviewState::WaitingOnAuthor
}

/// The request for page `page` (from 1) of a merge request's discussions.
pub fn discussions_path(key: Key, page: u32) -> String {
    list_path(key, "discussions", page)
}

/// The request for page `page` (from 1) of a merge request's diff versions.
pub fn versions_path(key: Key, page: u32) -> String {
    list_path(key, "versions", page)
}

fn list_path((project_id, iid): Key, list: &str, page: u32) -> String {
    format!(
        "/api/v4/projects/{project_id}/merge_requests/{iid}/{list}?per_page={PER_PAGE}&page={page}"
    )
}

/// One page of a list, and the next page's number when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_page: Option<u32>,
}

/// A discussion as read: its thread without system notes (none when only those were left),
/// when its last system note saying "marked as ready" was written, and its approval notes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussion {
    pub thread: Option<Thread>,
    pub marked_ready: Option<i64>,
    pub approval_notes: Vec<ApprovalNote>,
}

/// GitLab's system note when a merge request leaves Draft (GitLab 14+; the Draft one ends in
/// `**draft**`).
const MARKED_READY: &str = "marked this merge request as **ready**";

#[derive(Deserialize)]
struct DiscussionJson {
    #[serde(default)]
    notes: Vec<NoteJson>,
}

#[derive(Deserialize)]
struct NoteJson {
    author: AuthorJson,
    created_at: String,
    #[serde(default)]
    system: bool,
    #[serde(default)]
    body: String,
    #[serde(default)]
    resolvable: bool,
    #[serde(default)]
    resolved: bool,
    /// On a resolvable note only; null while open.
    #[serde(default)]
    resolved_by: Option<AuthorJson>,
    #[serde(default)]
    resolved_at: Option<String>,
}

impl NoteJson {
    /// The approval given or withdrawn that it tells of, when it is such a system note.
    fn approval(&self) -> Option<ApprovalNote> {
        let created = merge_requests::seconds(&self.created_at);
        ApprovalNote::read(&self.body, self.author.id, &self.author.username, created)
            .filter(|_| self.system)
    }

    /// When it was resolved, and by whom, as far as GitLab says.
    fn resolution(&self) -> (Option<i64>, Option<u64>) {
        let at = self.resolved_at.as_deref().map(merge_requests::seconds);
        (at, self.resolved_by.as_ref().map(|user| user.id))
    }
}

#[derive(Deserialize)]
struct AuthorJson {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    username: String,
}

#[derive(Deserialize)]
struct VersionJson {
    created_at: String,
}

impl DiscussionJson {
    fn into_discussion(self) -> Discussion {
        let marked_ready = self
            .notes
            .iter()
            .filter(|note| note.system && note.body.contains(MARKED_READY))
            .map(|note| merge_requests::seconds(&note.created_at))
            .max();
        let approval_notes = self.notes.iter().filter_map(NoteJson::approval).collect();
        Discussion {
            thread: self.into_thread(),
            marked_ready,
            approval_notes,
        }
    }

    /// The thread without its system notes; none when only system notes are left. GitLab
    /// marks resolvability on the notes: resolvable when one is, resolved when all those are, by
    /// whoever resolved the last of them.
    fn into_thread(self) -> Option<Thread> {
        let notes: Vec<NoteJson> = self.notes.into_iter().filter(|note| !note.system).collect();
        let resolvable = notes.iter().any(|note| note.resolvable);
        let resolved = resolvable
            && notes
                .iter()
                .filter(|note| note.resolvable)
                .all(|note| note.resolved);
        let (resolved_at, resolved_by) = notes
            .iter()
            .filter(|note| resolved && note.resolvable)
            .map(NoteJson::resolution)
            .max()
            .unwrap_or_default();
        let notes: Vec<Note> = notes
            .into_iter()
            .map(|note| Note {
                created: merge_requests::seconds(&note.created_at),
                author_id: note.author.id,
                author: note.author.name,
                username: note.author.username,
            })
            .collect();
        (!notes.is_empty()).then_some(Thread {
            resolvable,
            resolved,
            resolved_by,
            resolved_at,
            notes,
        })
    }
}

/// One page of a merge request's discussions, or why it couldn't be read.
pub fn discussions_answer(outcome: HttpOutcome, url: &str) -> Result<Page<Discussion>, Failure> {
    let page = page_answer::<DiscussionJson>(outcome, url)?;
    Ok(Page {
        items: page
            .items
            .into_iter()
            .map(DiscussionJson::into_discussion)
            .collect(),
        next_page: page.next_page,
    })
}

/// One page of a merge request's pushes (diff versions' times), or why it couldn't be read.
pub fn versions_answer(outcome: HttpOutcome, url: &str) -> Result<Page<i64>, Failure> {
    let page = page_answer::<VersionJson>(outcome, url)?;
    Ok(Page {
        items: page
            .items
            .iter()
            .map(|version| merge_requests::seconds(&version.created_at))
            .collect(),
        next_page: page.next_page,
    })
}

fn page_answer<T: DeserializeOwned>(outcome: HttpOutcome, url: &str) -> Result<Page<T>, Failure> {
    let (body, headers) = merge_requests::ok_answer(outcome, url)?;
    let items = serde_json::from_str(&body).map_err(|_| merge_requests::not_gitlab(url))?;
    Ok(Page {
        items,
        next_page: merge_requests::next_page(headers.next_page.as_deref()),
    })
}

/// A merge request's state, and the `updated_at` it was read at (none after a failed read:
/// read again at the next poll).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Entry {
    updated_at: Option<String>,
    /// Whether the user was an assigned reviewer when it was read.
    is_reviewer: bool,
    state: ReviewState,
    /// Its newest notes as last read (none until read).
    notes: Option<NoteTimes>,
    /// Its reminder as last read (none until read, or when it reminds of nothing).
    reminder: Option<Arc<Reminder>>,
    /// Its approval words as last read (none until read, when nobody approved, or when its state
    /// says it: [`approvals::shown_in`]).
    approval: Option<Arc<Approval>>,
    /// How many approvals were missing when last read (none until read, or when GitLab doesn't
    /// say).
    approvals_left: Option<u64>,
    /// How many of the user's threads were resolved when last read (none until read, or when
    /// they wrote in none).
    resolved_threads: Option<ResolvedThreads>,
}

/// The review states the last polls read, for one user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewStates {
    user_id: Option<u64>,
    entries: BTreeMap<Key, Entry>,
}

impl ReviewStates {
    /// Whether `request`'s activity is read this poll: it changed since it was last read, or
    /// the user did, or whether they are its reviewer (its state and reminder depend on it, and
    /// GitLab may not bump `updated_at`). Others' Drafts are hidden, so never read. The user's own
    /// merge requests, and others' where a thread the user wrote in is open, are read every poll
    /// (3+ requests each): resolving a thread may not bump `updated_at`.
    pub fn needs_reading(&self, request: &MergeRequest, user_id: u64) -> bool {
        if request.draft && request.author_id != user_id {
            return false;
        }
        if self.user_id != Some(user_id) || request.author_id == user_id {
            return true;
        }
        let Some(entry) = self.entries.get(&(request.project_id, request.iid)) else {
            return true;
        };
        entry
            .resolved_threads
            .is_some_and(ResolvedThreads::any_open)
            || entry.updated_at.as_ref() != Some(&request.updated_at)
            || entry.is_reviewer != request.is_reviewer(user_id)
    }

    /// Read every merge request again at the next poll; what was last read shows until then.
    pub fn read_all_again(&mut self) {
        for entry in self.entries.values_mut() {
            entry.updated_at = None;
        }
    }

    pub fn state(&self, key: Key) -> ReviewState {
        self.entries
            .get(&key)
            .map_or(ReviewState::Unknown, |entry| entry.state)
    }

    /// The newest notes of merge request `key` as last read; a failed read keeps them.
    pub fn note_times(&self, key: Key) -> Option<NoteTimes> {
        self.entries.get(&key).and_then(|entry| entry.notes)
    }

    /// The reminders as last read, when they were read for `user_id`.
    pub fn reminders(&self, user_id: u64) -> Reminders {
        if self.user_id != Some(user_id) {
            return Reminders::new();
        }
        let reminder = |(key, entry): (&Key, &Entry)| Some((*key, entry.reminder.clone()?));
        self.entries.iter().filter_map(reminder).collect()
    }

    /// Merge request `key`'s reminder as last read.
    pub fn reminder(&self, key: Key) -> Option<&Reminder> {
        self.entries.get(&key)?.reminder.as_deref()
    }

    /// Merge request `key`'s approval words as last read; a failed read keeps them.
    pub fn approval(&self, key: Key) -> Option<Arc<Approval>> {
        self.entries.get(&key)?.approval.clone()
    }

    /// How many approvals merge request `key` misses, as last read; a failed read keeps it.
    pub(super) fn approvals_left(&self, key: Key) -> Option<u64> {
        self.entries.get(&key)?.approvals_left
    }

    /// How many of the user's threads on merge request `key` are resolved, as last read, when
    /// its row says it; a failed read keeps it.
    pub fn resolved_threads(&self, key: Key) -> Option<ResolvedThreads> {
        let entry = self.entries.get(&key)?;
        entry
            .resolved_threads
            .filter(|threads| threads.shown_in(entry.state))
    }

    /// Take the activities a poll read for `user_id`; `request` finds a merge request by key.
    /// A failed read keeps the last state; a 429 is returned (that merge request is read
    /// again at the next poll).
    pub fn apply<'a>(
        &mut self,
        user_id: u64,
        read: Vec<(Key, Result<Activity, Failure>)>,
        request: impl Fn(Key) -> Option<&'a MergeRequest>,
    ) -> Option<Failure> {
        if self.user_id != Some(user_id) {
            self.entries.clear();
            self.user_id = Some(user_id);
        }
        let mut limited = None;
        for (key, result) in read {
            match (result, request(key)) {
                (Err(failure @ Failure::RateLimited(_)), _) => limited = Some(failure),
                (_, None) => {}
                (Ok(activity), Some(request)) => self.read(request, &activity, user_id),
                (Err(_), Some(_)) => self.failed(key),
            }
        }
        limited
    }

    fn read(&mut self, request: &MergeRequest, activity: &Activity, user_id: u64) {
        let state = review_state(request, activity, user_id);
        let approval = approvals::approval_text(&activity.approvers, user_id)
            .filter(|_| approvals::shown_in(state, &activity.approvers, user_id));
        let entry = Entry {
            updated_at: Some(request.updated_at.clone()),
            is_reviewer: request.is_reviewer(user_id),
            state,
            notes: Some(NoteTimes::of(activity, user_id)),
            reminder: reminders::reminder(request, activity, user_id).map(Arc::new),
            approval: approval.map(Arc::new),
            approvals_left: activity.approvals_left,
            resolved_threads: ResolvedThreads::of(activity, user_id),
        };
        self.entries
            .insert((request.project_id, request.iid), entry);
    }

    /// Keep what was last read of merge request `key`, to be read again at the next poll.
    fn failed(&mut self, key: Key) {
        self.entries.entry(key).or_default().updated_at = None;
    }

    /// Drop the states of merge requests no longer listed.
    pub fn retain(&mut self, listed: impl Fn(Key) -> bool) {
        self.entries.retain(|key, _| listed(*key));
    }
}
