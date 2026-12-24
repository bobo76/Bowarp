//! Reminders about stuck merge requests (docs/ux-decisions.md "Merge Requests page", the
//! reminder entries), for the app's own user only: whether a merge request reminds the user,
//! why and since when ([`reminder_state`]), and whether a reminder is due
//! ([`ReminderDelays::due`]). Times are GitLab's, in seconds since 1970. Drafts never remind.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};

use super::merge_requests::{self, MergeRequest, Polled};
use super::review_state::{Activity, Key, ReviewState, Thread, review_state};

#[cfg(test)]
mod tests;

const SECONDS_PER_HOUR: i64 = 3600;

/// Why the user is reminded about a merge request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderReason {
    /// Someone else's, ready for review, and nobody reviewed it yet, or the user didn't and is an
    /// assigned reviewer.
    NoReviewYet,
    /// The user's own, with threads to address: open threads whose last note isn't the user's.
    YourTurn,
    /// Someone else's the user commented in: its author moved since the user's last review
    /// ([`Activity::moves_since_review`]), and threads the user wrote in are still unresolved.
    ThreadsOpen,
}

/// A reason and the GitLab time it started: a new reason or start is a new state (what
/// snoozing and stopping key on).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderState {
    pub reason: ReminderReason,
    pub since: i64,
}

/// Whether `request` reminds `user_id`, why and since when; none for a Draft.
pub fn reminder_state(
    request: &MergeRequest,
    activity: &Activity,
    user_id: u64,
) -> Option<ReminderState> {
    if request.draft {
        return None;
    }
    if request.author_id == user_id {
        return your_turn(request, activity, user_id);
    }
    no_review_yet(request, activity, user_id)
        .or_else(|| threads_open(activity, request.author_id, user_id))
}

/// It still waits for a first review ([`Activity::waits_for_review_by`]): since it was opened or
/// last marked ready, so others' reviews don't restart it for an assigned reviewer.
fn no_review_yet(
    request: &MergeRequest,
    activity: &Activity,
    user_id: u64,
) -> Option<ReminderState> {
    if !activity.waits_for_review_by(request, user_id) {
        return None;
    }
    let since = activity
        .marked_ready
        .map_or(request.created, |ready| ready.max(request.created));
    Some(state(ReminderReason::NoReviewYet, since))
}

/// The user wrote it and the page would show "threads to address" (see
/// [`review_state`]: an open thread whose last note isn't the user's): since the earliest
/// unanswered reviewer note of those threads, that is the first note after the user's last
/// one in the thread (the first note when the user never wrote in it). Answering a thread
/// moves its start out of the minimum, a new round in a thread the user answered starts later.
fn your_turn(request: &MergeRequest, activity: &Activity, user_id: u64) -> Option<ReminderState> {
    if !matches!(
        review_state(request, activity, user_id),
        ReviewState::ThreadsToAddress(_)
    ) {
        return None;
    }
    let since = activity
        .threads
        .iter()
        .filter(|thread| thread.open())
        .filter_map(|thread| unanswered_since(thread, user_id))
        .min()?;
    Some(state(ReminderReason::YourTurn, since))
}

/// When the notes after the user's last one in `thread` began; none when the user wrote last.
fn unanswered_since(thread: &Thread, user_id: u64) -> Option<i64> {
    thread
        .notes_after_last_by(user_id)
        .first()
        .map(|note| note.created)
}

/// The author moved after the user's last review ([`Activity::moves_since_review`]), and a thread
/// the user wrote in is open: since the first of those moves. Later ones keep the start, so
/// frequent pushes don't put the reminder off.
fn threads_open(activity: &Activity, author_id: u64, user_id: u64) -> Option<ReminderState> {
    let still_open = |thread: &Thread| thread.open() && thread.written_in_by(user_id);
    if !activity.threads.iter().any(still_open) {
        return None;
    }
    let moves = activity.moves_since_review(author_id, user_id);
    let first_move = moves.into_iter().min()?;
    Some(state(ReminderReason::ThreadsOpen, first_move))
}

fn state(reason: ReminderReason, since: i64) -> ReminderState {
    ReminderState { reason, since }
}

/// A reminder as its toast says it: the state, and who or what it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    pub state: ReminderState,
    pub detail: ReminderDetail,
}

/// What a reminder's text names beyond its reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReminderDetail {
    /// Nobody reviewed it.
    NoReviewYet,
    /// Others reviewed it, not the user, an assigned reviewer.
    NotReviewedByYou,
    /// Who wrote the earliest unanswered note.
    YourTurn { name: String },
    /// The author, whether their first move after the user's last review was a push (not a reply),
    /// and the open threads the user wrote in.
    ThreadsOpen {
        author: String,
        pushed: bool,
        open: usize,
    },
}

/// The reminders of merge requests by key, as the last polls read them.
pub type Reminders = BTreeMap<Key, Arc<Reminder>>;

/// [`reminder_state`] with what its text names.
pub fn reminder(request: &MergeRequest, activity: &Activity, user_id: u64) -> Option<Reminder> {
    let state = reminder_state(request, activity, user_id)?;
    let detail = match state.reason {
        ReminderReason::NoReviewYet => no_review_detail(request, activity),
        ReminderReason::YourTurn => ReminderDetail::YourTurn {
            name: note_author_at(activity, state.since),
        },
        ReminderReason::ThreadsOpen => threads_open_detail(request, activity, user_id, state),
    };
    Some(Reminder { state, detail })
}

fn no_review_detail(request: &MergeRequest, activity: &Activity) -> ReminderDetail {
    if activity.reviewed(request.author_id) {
        return ReminderDetail::NotReviewedByYou;
    }
    ReminderDetail::NoReviewYet
}

/// Who wrote the note made at `time` (the earliest unanswered one).
fn note_author_at(activity: &Activity, time: i64) -> String {
    activity
        .notes()
        .find(|note| note.created == time)
        .map(|note| note.author.clone())
        .unwrap_or_default()
}

fn threads_open_detail(
    request: &MergeRequest,
    activity: &Activity,
    user_id: u64,
    state: ReminderState,
) -> ReminderDetail {
    let open = activity
        .threads
        .iter()
        .filter(|thread| thread.open() && thread.written_in_by(user_id))
        .count();
    ReminderDetail::ThreadsOpen {
        author: request.author.clone(),
        pushed: activity.pushes.contains(&state.since),
        open,
    }
}

impl Reminder {
    /// The toast's words after the project and !iid, with a coarse age at `now`.
    pub fn text(&self, now: i64) -> String {
        let age = merge_requests::age(self.state.since, now);
        let reason = match &self.detail {
            ReminderDetail::NoReviewYet => format!("no review yet, ready for {age}"),
            ReminderDetail::NotReviewedByYou => {
                format!("not reviewed by you yet, ready for {age}")
            }
            ReminderDetail::YourTurn { name } => format!("your turn, {name} commented {age} ago"),
            ReminderDetail::ThreadsOpen {
                author,
                pushed,
                open,
            } => {
                let moved = if *pushed { "pushed" } else { "replied" };
                let threads = if *open == 1 { "thread" } else { "threads" };
                format!("{author} {moved} {age} ago, {open} {threads} still open")
            }
        };
        format!("Reminder: {reason}")
    }
}

/// The reminders of `polled`'s listed merge requests: from the activities it read, else as
/// `kept` (the last polls'); none for a Draft.
pub fn poll_reminders(polled: &Polled, kept: &Reminders) -> Reminders {
    let read: BTreeMap<Key, &Activity> = polled
        .reviews
        .iter()
        .filter_map(|(key, read)| Some((*key, read.as_ref().ok()?)))
        .collect();
    let listed = polled
        .projects
        .iter()
        .filter_map(|(_, list)| list.as_ref().ok());
    listed
        .flatten()
        .filter(|request| !request.draft)
        .filter_map(|request| {
            let key = (request.project_id, request.iid);
            let found = match read.get(&key) {
                Some(activity) => reminder(request, activity, polled.user_id).map(Arc::new),
                None => kept.get(&key).cloned(),
            };
            Some((key, found?))
        })
        .collect()
}

/// The "Remind after" and "Remind again every" settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReminderDelays {
    pub after: ReminderHours,
    pub again: ReminderHours,
}

impl ReminderDelays {
    /// Whether `state` is due at `now`: once it has lasted "Remind after", then every
    /// "Remind again every" after `last_reminded`, the last reminder for this `state` (none:
    /// no reminder yet for it; the caller tells which state a reminder was for).
    pub fn due(self, state: ReminderState, now: i64, last_reminded: Option<i64>) -> bool {
        if now < state.since + self.after.seconds() {
            return false;
        }
        last_reminded.is_none_or(|last| now >= last + self.again.seconds())
    }
}

/// A reminder delay in whole hours, 1 to a week, a day by default. A value outside is clamped
/// when read (rounded to a whole hour), one of the wrong type gives the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ReminderHours(u32);

impl ReminderHours {
    pub const MIN: u32 = 1;
    pub const MAX: u32 = 168;
    pub const DEFAULT: u32 = 24;

    /// `hours` rounded and clamped to the range; not a number gives the default.
    pub fn new(hours: f64) -> Self {
        if hours.is_nan() {
            return Self::default();
        }
        let clamped = hours
            .round()
            .clamp(f64::from(Self::MIN), f64::from(Self::MAX));
        // A whole number within 1..=168: the cast is exact.
        Self(clamped as u32)
    }

    pub fn hours(self) -> u32 {
        self.0
    }

    pub fn seconds(self) -> i64 {
        i64::from(self.0) * SECONDS_PER_HOUR
    }
}

impl Default for ReminderHours {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl<'de> Deserialize<'de> for ReminderHours {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f64::deserialize(deserializer).map(Self::new)
    }
}
