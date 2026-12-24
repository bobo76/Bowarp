//! What the merge request alerts already told (docs/ux-decisions.md "Merge Requests page",
//! "Seen state" and "Alerts"): `merge_requests.json` in the config folder, per instance URL,
//! per subscribed project, per open merge request: whether it was a Draft and the user its
//! reviewer, the newest note alerted, where its review stood (approvers, open threads, To
//! re-check, the user's threads dealt with), its last failed pipeline alerted, whether it was ready
//! to merge and the time up to which the user read it (GitLab's times in seconds since 1970, never
//! the local clock).
//! [`SeenState::check`] turns a good poll into alerts and moves the marks. [`SeenFile`] reads the
//! file again before each change and writes it back (read-modify-write: a write racing another
//! instance may lose an entry, accepted). [`SeenState::is_new`] says which merge requests have
//! something new ("Count", the rows' dot). The same check gives the reminders due (the reminder
//! entries): when each merge request was last reminded (the local clock) and whether the user saw
//! it since ([`SeenState::reminder_unseen`], the rows' clock), and a snooze or stop of its
//! reminders ([`SeenState::choose_reminders`], `super::reminder_hold`). The file also keeps which
//! git worktrees the app made for merge requests ([`WorktreeRecord`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::{fs, io};

use serde::{Deserialize, Serialize};

use super::approvals::Approver;
use super::merge_requests::{MergeRequest, Polled};
use super::merge_status::{self, MergeChecks};
use super::pipelines::PipelineStage;
use super::reminder_hold::{ReminderChoice, ReminderHold, Snooze};
use super::reminders::{Reminder, ReminderDelays, ReminderState, Reminders};
use super::review_state::{Activity, Key, Note, NoteTimes, ReviewState, review_state};
use super::reviewers::NotifyScope;
use crate::window_state::write_atomic;

#[cfg(test)]
mod tests;

/// More merge requests with alerts in one poll than this make one summary toast.
pub const MAX_TOASTS: usize = 3;

/// Everything already seen, by instance URL.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenState {
    #[serde(default)]
    instances: BTreeMap<String, Instance>,
}

/// One instance's subscribed projects, by id: each one's open merge requests by !iid; and the
/// worktrees made for its merge requests, apart: a closed merge request, or one of a project
/// unsubscribed from, still has its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Instance {
    #[serde(default)]
    projects: BTreeMap<u64, Requests>,
    #[serde(default, deserialize_with = "readable_records")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    worktrees: Vec<WorktreeRecord>,
}

/// The worktree records that can be read: a malformed one doesn't lose the others.
fn readable_records<'de, D>(deserializer: D) -> Result<Vec<WorktreeRecord>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let records: Vec<serde_json::Value> = crate::settings::lenient(deserializer)?;
    let readable = |record| serde_json::from_value(record).ok();
    Ok(records.into_iter().filter_map(readable).collect())
}

/// A git worktree the app made to run an agent on a merge request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRecord {
    pub project_id: u64,
    pub iid: u64,
    /// The main working tree of its repository.
    pub main: PathBuf,
    pub path: PathBuf,
    /// GitLab said its merge request is merged or closed: not asked again, until the merge request
    /// is listed again.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    /// The user was told why it is kept: never said again.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub told_kept: bool,
}

impl WorktreeRecord {
    /// The worktree just made at `path` for merge request `key`.
    pub fn new((project_id, iid): Key, main: PathBuf, path: PathBuf) -> Self {
        Self {
            project_id,
            iid,
            main,
            path,
            closed: false,
            told_kept: false,
        }
    }

    /// Its merge request.
    pub fn key(&self) -> Key {
        (self.project_id, self.iid)
    }

    /// Whether `other` records the same worktree, whatever was learned of it since.
    fn is_same(&self, other: &Self) -> bool {
        self.key() == other.key() && self.main == other.main && self.path == other.path
    }
}

type Requests = BTreeMap<u64, Seen>;

/// What is known of one open merge request. Where its review stood, or whether the user was a
/// reviewer, is none until recorded (its activity not read yet, or a file from an older version):
/// the next read records it silently.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    #[serde(default)]
    pub draft: bool,
    /// The newest note alerted, or left out as an ignored user's.
    #[serde(default)]
    pub alerted: i64,
    /// Everything up to this time was read by the user.
    #[serde(default)]
    pub read: i64,
    /// Someone else's merge request that appeared, or left Draft, after its project's baseline
    /// and that the user hasn't opened since.
    #[serde(default)]
    pub unopened: bool,
    /// Someone else's: whether the user was an assigned reviewer at the last check, recorded
    /// whatever [`NotifyScope`] is on.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<bool>,
    /// The user's merge request: who else had approved it at the last check.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approvers: Option<BTreeSet<u64>>,
    /// The user's merge request: whether a thread was open at the last check.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_threads: Option<bool>,
    /// Someone else's: the user's review (the time of their newest note or approval) that "To
    /// re-check" was last alerted after (0: never), so it alerts once per review of the user.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rechecked: Option<i64>,
    /// Someone else's: the user's review (its time) that "All your threads are dealt with" was
    /// last alerted after (0: never), once per review of the user like `rechecked`.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dealt_with: Option<i64>,
    /// The user's merge request: the id of the last failed pipeline alerted (0: none failed so
    /// far), so it alerts once per pipeline. None until recorded, like the review's.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_pipeline: Option<u64>,
    /// The user's merge request: whether it was ready to merge when GitLab last said. None until
    /// recorded, also for one that just appeared: opened ready, it is no news.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready_to_merge: Option<bool>,
    /// News other than a note that the user hasn't seen, for the dot: the time of the user's last
    /// review when it came (0: none; or a time no older), as a newer one clears it.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unseen_news: Option<i64>,
    /// When a reminder was last given, by the local clock (0: never): for the repeat delay.
    #[serde(default)]
    pub reminded: i64,
    /// The `since` (GitLab's time) of the state that last reminder was for (0: none).
    #[serde(default)]
    pub reminded_since: i64,
    /// A reminder was given that the user hasn't seen yet (opened, or marked read).
    #[serde(default)]
    pub reminder_unseen: bool,
    /// The reminders of a state snoozed until a local time. A hold this version can't read (a
    /// later version's reason) reads as none, so the rest of the file survives.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snooze: Option<Snooze>,
    /// The reminders of a state stopped until it changes.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<ReminderState>,
}

impl Seen {
    /// A merge request that appeared in a known project: everything since its creation is news.
    fn appeared(request: &MergeRequest, user_id: u64) -> Self {
        let mine = request.author_id == user_id;
        Self {
            draft: request.draft,
            alerted: request.created,
            read: request.created,
            unopened: !mine,
            approvers: mine.then(BTreeSet::new),
            open_threads: mine.then_some(false),
            rechecked: (!mine).then_some(0),
            dealt_with: (!mine).then_some(0),
            failed_pipeline: mine.then_some(0),
            ..Self::default()
        }
    }

    /// Apply `choice`: a snooze or stop replaces the other and takes the reminder out of the
    /// clocks; resuming drops both.
    fn choose(&mut self, choice: ReminderChoice) {
        let (snooze, stop) = match choice {
            ReminderChoice::Snooze { state, until } => (Some(Snooze { state, until }), None),
            ReminderChoice::Stop(state) => (None, Some(state)),
            ReminderChoice::Resume => (None, None),
        };
        if snooze.is_some() || stop.is_some() {
            self.reminder_unseen = false;
        }
        (self.snooze, self.stop) = (snooze, stop);
    }

    /// Drop a snooze or stop given for another state than `state`.
    fn forget_other_holds(&mut self, state: ReminderState) {
        self.snooze = self.snooze.filter(|snooze| snooze.state == state);
        self.stop = self.stop.filter(|stop| *stop == state);
    }

    /// Where `state`'s reminders stand (a snooze or stop for another state doesn't count).
    fn hold(&self, state: ReminderState) -> ReminderHold {
        if self.stop == Some(state) {
            return ReminderHold::Stopped;
        }
        match self.snooze {
            Some(snooze) if snooze.state == state => ReminderHold::Snoozed {
                until: snooze.until,
            },
            _ => ReminderHold::Active,
        }
    }

    /// When `state` was last reminded, for the repeat delay (none: never, or a snooze of it
    /// ended, so a fresh reminder is due); `Err` while snoozed or stopped at `now`.
    fn last_reminded(&self, state: ReminderState, now: i64) -> Result<Option<i64>, ReminderHold> {
        match self.hold(state).at(now) {
            ReminderHold::Active if self.snooze.is_some() => Ok(None),
            ReminderHold::Active => {
                Ok((self.reminded != 0 && self.reminded_since == state.since)
                    .then_some(self.reminded))
            }
            held => Err(held),
        }
    }
}

/// What a check needs besides the poll: whose merge requests alert and remind, and to remind, the
/// delays (none while reminders are off), the local time and each listed merge request's reminder.
#[derive(Clone, Debug, Default)]
pub struct Reminding {
    pub scope: NotifyScope,
    pub delays: Option<ReminderDelays>,
    pub now: i64,
    pub reminders: Reminders,
}

/// One merge request's news, as one toast says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub key: Key,
    pub title: String,
    pub project_path: String,
    /// What happened, never empty: joined in one toast.
    pub news: Vec<AlertKind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlertKind {
    /// Someone else's merge request appeared, not a Draft.
    Opened { author: String },
    /// Someone else's merge request seen as a Draft no longer is one.
    ReadyForReview,
    /// The user became a reviewer of someone else's known merge request.
    AskedToReview,
    /// One note by someone else on the user's merge request since the user read it.
    Commented { name: String },
    /// That many notes by others on the user's merge request since the user read it.
    Comments(usize),
    /// One more person approved the user's merge request.
    Approved { name: String },
    /// That many more people approved the user's merge request.
    Approvals(usize),
    /// Someone else resolved the last open thread on the user's merge request.
    NoOpenThreads,
    /// Someone else's merge request moved on after the user's last review.
    ToRecheck,
    /// All the threads the user wrote in on someone else's merge request, that many, were dealt
    /// with after the user's last note.
    ThreadsDealtWith(usize),
    /// A pipeline of the user's merge request failed.
    PipelineFailed,
    /// The user's merge request became ready to merge.
    ReadyToMerge,
    /// A reminder fell due: its words ([`Reminder::text`]).
    Reminder(String),
}

impl AlertKind {
    fn text(&self) -> String {
        match self {
            Self::Opened { author } => format!("Opened by {author}"),
            Self::ReadyForReview => "Ready for review, out of Draft".to_owned(),
            Self::AskedToReview => "You were asked to review".to_owned(),
            Self::Commented { name } => format!("{name} commented"),
            Self::Comments(count) => format!("{count} new comments"),
            Self::Approved { name } => format!("Approved by {name}"),
            Self::Approvals(count) => format!("Approved by {count}"),
            Self::NoOpenThreads => ReviewState::NoOpenThreads.text(),
            Self::ToRecheck => ReviewState::ToRecheck.text(),
            Self::ThreadsDealtWith(1) => "Your thread is dealt with".to_owned(),
            Self::ThreadsDealtWith(_) => "All your threads are dealt with".to_owned(),
            Self::PipelineFailed => "Pipeline failed".to_owned(),
            Self::ReadyToMerge => merge_status::READY.to_owned(),
            Self::Reminder(text) => text.clone(),
        }
    }
}

impl Alert {
    /// The toast's text: the project and !iid, then what happened.
    pub fn text(&self) -> String {
        let news: Vec<String> = self.news.iter().map(AlertKind::text).collect();
        let news = news.join(" · ");
        format!("{} !{} · {news}", self.project_path, self.key.1)
    }
}

/// The count's tooltip words: how many merge requests have something new.
pub fn new_count_text(count: usize) -> String {
    match count {
        1 => "1 merge request with something new".to_owned(),
        _ => format!("{count} merge requests with something new"),
    }
}

/// The count's tooltip words when a counted merge request has only a reminder.
pub fn new_or_reminder_count_text(count: usize) -> String {
    match count {
        1 => "1 merge request with something new or a reminder".to_owned(),
        _ => format!("{count} merge requests with something new or a reminder"),
    }
}

/// The one toast standing for more than [`MAX_TOASTS`] merge requests' `alerts`.
pub fn summary_text(alerts: &[Alert]) -> String {
    let count = alerts.len();
    if alerts
        .iter()
        .flat_map(|alert| &alert.news)
        .any(|news| matches!(news, AlertKind::Reminder(_)))
    {
        return format!("{count} merge requests have news or reminders");
    }
    format!("{count} merge requests have news")
}

impl SeenState {
    /// Take a good poll of instance `url`: the alerts and reminders it raises. A project with no
    /// entry yet is recorded without alerts (its reminders due still come); merge requests no
    /// longer open go; a project whose list failed stays, and so does one not polled: another app
    /// instance may have subscribed to it since this one read the settings
    /// ([`Self::forget_projects`]).
    pub fn check(&mut self, url: &str, polled: &Polled, reminding: &Reminding) -> Vec<Alert> {
        let instance = self.instances.entry(url.to_owned()).or_default();
        let poll = PollCheck::new(polled, reminding);
        let mut alerts = Vec::new();
        for (project, list) in &polled.projects {
            if let Ok(list) = list {
                instance.keep_open_worktrees(project.id, list);
                alerts.extend(instance.check_project(&poll, project.id, list));
            }
        }
        alerts
    }

    /// The user unsubscribed from `projects` of instance `url`: subscribed again later, each is
    /// recorded without alerts, like a new one. Whether anything changed.
    pub fn forget_projects(&mut self, url: &str, projects: &[u64]) -> bool {
        let Some(instance) = self.instances.get_mut(url) else {
            return false;
        };
        let before = instance.projects.len();
        instance.projects.retain(|id, _| !projects.contains(id));
        instance.projects.len() != before
    }

    /// The app made the worktree in `record` for a merge request of instance `url`; one recorded at
    /// the same path before is gone. Whether anything changed.
    pub fn record_worktree(&mut self, url: &str, record: WorktreeRecord) -> bool {
        let instance = self.instances.entry(url.to_owned()).or_default();
        if instance.worktrees.contains(&record) {
            return false;
        }
        instance.worktrees.retain(|known| known.path != record.path);
        instance.worktrees.push(record);
        true
    }

    /// GitLab said that merge requests `keys` of instance `url` are merged or closed. Whether
    /// anything changed.
    pub fn mark_closed(&mut self, url: &str, keys: &BTreeSet<Key>) -> bool {
        let Some(instance) = self.instances.get_mut(url) else {
            return false;
        };
        let mut changed = false;
        for record in &mut instance.worktrees {
            if keys.contains(&record.key()) && !record.closed {
                record.closed = true;
                changed = true;
            }
        }
        changed
    }

    /// The user is about to be told why the worktree in `record` is kept; false when they were.
    pub fn tell_kept(&mut self, url: &str, record: &WorktreeRecord) -> bool {
        let instance = self.instances.get_mut(url);
        let known = instance.and_then(|instance| {
            let mut worktrees = instance.worktrees.iter_mut();
            worktrees.find(|known| known.is_same(record))
        });
        known.is_some_and(|known| !std::mem::replace(&mut known.told_kept, true))
    }

    /// The worktree in `record` is gone. Whether anything changed.
    pub fn forget_worktree(&mut self, url: &str, record: &WorktreeRecord) -> bool {
        let Some(instance) = self.instances.get_mut(url) else {
            return false;
        };
        let before = instance.worktrees.len();
        instance.worktrees.retain(|known| !known.is_same(record));
        instance.worktrees.len() != before
    }

    /// The worktrees made for merge requests of instance `url`.
    pub fn worktrees(&self, url: &str) -> &[WorktreeRecord] {
        let instance = self.instances.get(url);
        instance.map_or(&[], |instance| &instance.worktrees)
    }

    /// The user opened merge request `key` of instance `url`, last updated at `time`:
    /// it is opened and everything until then is read. Whether anything changed.
    pub fn mark_read(&mut self, url: &str, key: Key, time: i64) -> bool {
        let Some(seen) = self.seen_mut(url, key) else {
            return false;
        };
        let before = seen.clone();
        seen.read = seen.read.max(time);
        seen.unopened = false;
        seen.unseen_news = None;
        seen.reminder_unseen = false;
        *seen != before
    }

    /// Whether merge request `request` of instance `url` has something new, its newest
    /// notes being `notes` (none until its activity was read): someone else's that the user
    /// hasn't opened yet, other news not seen ([`Seen::unseen_news`]), or a note by someone else
    /// since the user read it (a note or a dated approval by the user reads everything before it
    /// and opens it).
    /// Nothing is new before its project's baseline.
    pub fn is_new(&self, url: &str, request: &MergeRequest, notes: Option<NoteTimes>) -> bool {
        let Some(seen) = self.seen(url, (request.project_id, request.iid)) else {
            return false;
        };
        if seen.unseen_news.is_some() {
            return true;
        }
        let Some(notes) = notes else {
            return seen.unopened;
        };
        let read = seen.read.max(notes.own);
        (seen.unopened && notes.own == 0) || notes.others > read
    }

    /// The keys of `requests` (the listed ones) that have something new ([`Self::is_new`]):
    /// the rows' dots, and their count; `notes` gives a merge request's newest notes.
    pub fn new_keys<'a>(
        &self,
        url: &str,
        requests: impl IntoIterator<Item = &'a MergeRequest>,
        notes: impl Fn(Key) -> Option<NoteTimes>,
    ) -> BTreeSet<Key> {
        requests
            .into_iter()
            .map(|request| (request, (request.project_id, request.iid)))
            .filter(|&(request, key)| self.is_new(url, request, notes(key)))
            .map(|(_, key)| key)
            .collect()
    }

    /// Whether merge request `request` of instance `url` has a reminder the user hasn't seen,
    /// `reminder` being its reminder now: given for this reminder's state (not an earlier
    /// one), and neither opened nor marked read since. A Draft has none.
    pub fn reminder_unseen(
        &self,
        url: &str,
        request: &MergeRequest,
        reminder: Option<&Reminder>,
    ) -> bool {
        let Some(seen) = self.seen(url, (request.project_id, request.iid)) else {
            return false;
        };
        let given = reminder.is_some_and(|reminder| reminder.state.since == seen.reminded_since);
        seen.reminder_unseen && given && !request.draft
    }

    /// The keys of `requests` (the listed ones) with a reminder the user hasn't seen
    /// ([`Self::reminder_unseen`]): the rows' clocks; `reminder` gives a merge request's.
    pub fn reminder_keys<'a, 'r>(
        &self,
        url: &str,
        requests: impl IntoIterator<Item = &'a MergeRequest>,
        reminder: impl Fn(Key) -> Option<&'r Reminder>,
    ) -> BTreeSet<Key> {
        requests
            .into_iter()
            .map(|request| (request, (request.project_id, request.iid)))
            .filter(|&(request, key)| self.reminder_unseen(url, request, reminder(key)))
            .map(|(_, key)| key)
            .collect()
    }

    /// The user snoozed, stopped or resumed the reminders of merge request `key` of instance
    /// `url` (`choice`). Whether anything changed.
    pub fn choose_reminders(&mut self, url: &str, key: Key, choice: ReminderChoice) -> bool {
        let Some(seen) = self.seen_mut(url, key) else {
            return false;
        };
        let before = seen.clone();
        seen.choose(choice);
        *seen != before
    }

    /// Where the reminders of merge request `request` of instance `url` stand, `reminder`
    /// being its reminder now: none unless that state was reminded at least once (what
    /// Snooze and Stop reminding are offered on). A Draft has none.
    pub fn reminder_hold(
        &self,
        url: &str,
        request: &MergeRequest,
        reminder: Option<&Reminder>,
    ) -> Option<ReminderHold> {
        let seen = self.seen(url, (request.project_id, request.iid))?;
        let state = reminder?.state;
        let reminded = seen.reminded != 0 && seen.reminded_since == state.since;
        (reminded && !request.draft).then(|| seen.hold(state))
    }

    /// [`Self::reminder_hold`] of each of `requests` (the listed ones) that has one.
    pub fn reminder_holds<'a, 'r>(
        &self,
        url: &str,
        requests: impl IntoIterator<Item = &'a MergeRequest>,
        reminder: impl Fn(Key) -> Option<&'r Reminder>,
    ) -> BTreeMap<Key, ReminderHold> {
        requests
            .into_iter()
            .filter_map(|request| {
                let key = (request.project_id, request.iid);
                Some((key, self.reminder_hold(url, request, reminder(key))?))
            })
            .collect()
    }

    fn seen_mut(&mut self, url: &str, (project_id, iid): Key) -> Option<&mut Seen> {
        let requests = self.instances.get_mut(url)?.projects.get_mut(&project_id)?;
        requests.get_mut(&iid)
    }

    /// What is known of merge request `key` of instance `url`.
    pub fn seen(&self, url: &str, (project_id, iid): Key) -> Option<&Seen> {
        let requests = self.instances.get(url)?.projects.get(&project_id)?;
        requests.get(&iid)
    }
}

impl Instance {
    /// Project `project_id`'s good `list`: its alerts; a project with no entry yet is
    /// recorded with its reminders only.
    fn check_project(
        &mut self,
        poll: &PollCheck,
        project_id: u64,
        list: &[MergeRequest],
    ) -> Vec<Alert> {
        let Some(requests) = self.projects.get_mut(&project_id) else {
            let (requests, reminders) = poll.baseline(list);
            self.projects.insert(project_id, requests);
            return reminders;
        };
        poll.check(list, requests)
    }

    /// The merge requests in project `project_id`'s good `list` are open (again).
    fn keep_open_worktrees(&mut self, project_id: u64, list: &[MergeRequest]) {
        for record in &mut self.worktrees {
            let listed = || list.iter().any(|request| request.iid == record.iid);
            if record.closed && record.project_id == project_id && listed() {
                record.closed = false;
            }
        }
    }
}

/// A poll's user, the activities and merge checks it read, by merge request, and what reminding
/// needs.
struct PollCheck<'a> {
    user_id: u64,
    activities: BTreeMap<Key, &'a Activity>,
    /// The user's own merge requests' only; one that couldn't be read isn't there.
    checks: BTreeMap<Key, &'a MergeChecks>,
    reminding: &'a Reminding,
}

impl<'a> PollCheck<'a> {
    fn new(polled: &'a Polled, reminding: &'a Reminding) -> Self {
        let activities = polled
            .reviews
            .iter()
            .filter_map(|(key, read)| Some((*key, read.as_ref().ok()?)))
            .collect();
        let checks = polled
            .checks
            .iter()
            .filter_map(|(key, read)| Some((*key, read.as_ref().ok()?)))
            .collect();
        Self {
            user_id: polled.user_id,
            activities,
            checks,
            reminding,
        }
    }

    /// Whether `request` may alert and remind the user.
    fn notifies(&self, request: &MergeRequest) -> bool {
        self.reminding.scope.notifies(request, self.user_id)
    }

    fn activity(&self, request: &MergeRequest) -> Option<&'a Activity> {
        self.activities
            .get(&(request.project_id, request.iid))
            .copied()
    }

    /// A new project's merge requests, all alerted and read as of now: no alert, but the
    /// reminders due.
    fn baseline(&self, list: &[MergeRequest]) -> (Requests, Vec<Alert>) {
        let (mut requests, mut reminders) = (Requests::new(), Vec::new());
        for request in list {
            let newest = self.activity(request).and_then(newest_note).unwrap_or(0);
            let now = request.updated.max(newest);
            let mut seen = Seen {
                draft: request.draft,
                alerted: now,
                read: now,
                ..Seen::default()
            };
            // Nothing recorded yet, so this only records.
            self.asked_to_review(request, &mut seen);
            self.review_news(request, &mut seen);
            self.pipeline_failed(request, &mut seen);
            self.became_ready(request, &mut seen);
            self.pass_ignored(request, &mut seen);
            let reminder = self.remind(request, &mut seen);
            reminders.extend(reminder.map(|kind| alert(request, vec![kind])));
            requests.insert(request.iid, seen);
        }
        (requests, reminders)
    }

    /// `request`'s reminder when one is due: it counts as given (also when an alert shows
    /// instead), and ends a snooze. A Draft drops the one not seen. Snoozed or stopped, none;
    /// a snooze or stop of another state is dropped. One that doesn't notify the user is left as
    /// it was.
    fn remind(&self, request: &MergeRequest, seen: &mut Seen) -> Option<AlertKind> {
        if request.draft {
            seen.reminder_unseen = false;
            return None;
        }
        if !self.notifies(request) {
            return None;
        }
        let (delays, now) = (self.reminding.delays?, self.reminding.now);
        let key = (request.project_id, request.iid);
        let reminder = self.reminding.reminders.get(&key)?;
        seen.forget_other_holds(reminder.state);
        // The last reminder counts only when it was for this state (GitLab's `since`, so no
        // comparing of clocks); `reminded` is the local time, for the repeat delay.
        let last = seen.last_reminded(reminder.state, now).ok()?;
        if !delays.due(reminder.state, now, last) {
            return None;
        }
        seen.snooze = None;
        seen.reminded = now;
        seen.reminded_since = reminder.state.since;
        seen.reminder_unseen = true;
        Some(AlertKind::Reminder(reminder.text(now)))
    }

    /// A known project's list against what was seen: its alerts; `requests` becomes the
    /// list's merge requests only.
    fn check(&self, list: &[MergeRequest], requests: &mut Requests) -> Vec<Alert> {
        let mut alerts = Vec::new();
        let mut next = Requests::new();
        for request in list {
            let (seen, news) = self.check_request(request, requests.remove(&request.iid));
            next.insert(request.iid, seen);
            if !news.is_empty() {
                alerts.push(alert(request, news));
            }
        }
        *requests = next;
        alerts
    }

    /// One merge request's new marks and news; `known` is none for one not seen before. Any
    /// news beats a reminder.
    fn check_request(&self, request: &MergeRequest, known: Option<Seen>) -> (Seen, Vec<AlertKind>) {
        let status = status_change(request, known.as_ref());
        let mut seen = known.unwrap_or_else(|| Seen::appeared(request, self.user_id));
        let mut news = if request.author_id == self.user_id {
            self.news_on_mine(request, &mut seen)
        } else {
            self.news_on_theirs(request, status, &mut seen)
        };
        seen.draft = request.draft;
        let reminder = self.remind(request, &mut seen);
        if news.is_empty() {
            news.extend(reminder);
        }
        (seen, news)
    }

    /// The user's merge request: the comments, how its review moved on, its pipeline, then its
    /// merge. A comment's toast covers the threads closed with it.
    fn news_on_mine(&self, request: &MergeRequest, seen: &mut Seen) -> Vec<AlertKind> {
        let comments = self.comments(request, seen);
        self.pass_ignored(request, seen);
        let mut review = self.review_news(request, seen);
        if comments.is_some() {
            review.retain(|news| *news != AlertKind::NoOpenThreads);
        }
        let pipeline = self.pipeline_failed(request, seen);
        let ready = self.became_ready(request, seen);
        let merge = pipeline.into_iter().chain(ready);
        comments.into_iter().chain(review).chain(merge).collect()
    }

    /// Someone else's merge request: its `status` change, the user asked to review it, then how
    /// its review moved on. All is recorded, also when it doesn't notify the user.
    fn news_on_theirs(
        &self,
        request: &MergeRequest,
        status: Option<AlertKind>,
        seen: &mut Seen,
    ) -> Vec<AlertKind> {
        let asked = self.asked_to_review(request, seen);
        let review = self.review_news(request, seen);
        if status == Some(AlertKind::ReadyForReview) {
            // The Draft was hidden: what the user opens or not starts now.
            seen.unopened = true;
        }
        if !self.notifies(request) {
            return Vec::new();
        }
        status.into_iter().chain(asked).chain(review).collect()
    }

    /// The user became a reviewer of someone else's merge request, told only while the reviewers
    /// alone are notified. While it was a Draft (hidden) it is only recorded: "Ready for review"
    /// says it.
    fn asked_to_review(&self, request: &MergeRequest, seen: &mut Seen) -> Option<AlertKind> {
        if request.author_id == self.user_id {
            return None;
        }
        let reviewer = request.is_reviewer(self.user_id);
        let was_reviewer = seen.reviewer.replace(reviewer)?;
        let was_hidden = request.draft || seen.draft;
        let told = self.reminding.scope == NotifyScope::MyReviews && !was_hidden;
        (told && reviewer && !was_reviewer).then_some(AlertKind::AskedToReview)
    }

    /// A pipeline of the user's merge request failed: once per pipeline, with the dot. One not
    /// read changes nothing. The highest id is kept: going back to an older commit, whose
    /// pipeline failed before, doesn't alert again.
    fn pipeline_failed(&self, request: &MergeRequest, seen: &mut Seen) -> Option<AlertKind> {
        let checks = self.checks.get(&(request.project_id, request.iid))?;
        let failed = checks
            .pipeline
            .filter(|pipeline| pipeline.stage == PipelineStage::Failed)
            .map_or(0, |pipeline| pipeline.id);
        let before = seen.failed_pipeline;
        seen.failed_pipeline = before.max(Some(failed));
        if before.is_none_or(|alerted| failed <= alerted) {
            return None;
        }
        seen.unseen_news = Some(self.own_review_until(request, seen));
        Some(AlertKind::PipelineFailed)
    }

    /// The user's merge request can be merged now and couldn't before, with the dot, whoever made
    /// it so. While GitLab hasn't computed it, or doesn't say, nothing changes.
    fn became_ready(&self, request: &MergeRequest, seen: &mut Seen) -> Option<AlertKind> {
        let checks = self.checks.get(&(request.project_id, request.iid))?;
        let ready = checks.status.ready(request)?;
        let was_ready = seen.ready_to_merge.replace(ready)?;
        if !ready || was_ready {
            return None;
        }
        seen.unseen_news = Some(self.own_review_until(request, seen));
        Some(AlertKind::ReadyToMerge)
    }

    /// A time no older than the user's last review of `request`, and older than their next one.
    /// Its activity not read: the update time, as a note or an approval moves it.
    fn own_review_until(&self, request: &MergeRequest, seen: &Seen) -> i64 {
        self.activity(request).map_or_else(
            || request.updated.max(seen.read),
            |activity| activity.last_review_time(self.user_id).unwrap_or(0),
        )
    }

    /// How `request`'s review moved on since `seen`, which takes where it stands now; what
    /// `seen` holds nothing of is only recorded. An activity not read changes nothing.
    fn review_news(&self, request: &MergeRequest, seen: &mut Seen) -> Vec<AlertKind> {
        let Some(activity) = self.activity(request) else {
            return Vec::new();
        };
        let own_review = activity.last_review_time(self.user_id).unwrap_or(0);
        seen.unseen_news = seen.unseen_news.filter(|&since| own_review <= since);
        let news = if request.author_id == self.user_id {
            [
                self.new_approvals(activity, seen),
                self.threads_closed(activity, seen),
            ]
        } else {
            [self.to_recheck(request, activity, seen), None]
        };
        news.into_iter().flatten().collect()
    }

    /// Those who approved since the last check, but the user. An approval withdrawn is forgotten.
    fn new_approvals(&self, activity: &Activity, seen: &mut Seen) -> Option<AlertKind> {
        let others = activity
            .approvers
            .iter()
            .filter(|approver| approver.id != self.user_id);
        let now = others.clone().map(|approver| approver.id).collect();
        let before = seen.approvers.replace(now)?;
        let new: Vec<&Approver> = others
            .filter(|approver| !before.contains(&approver.id))
            .collect();
        match new.as_slice() {
            [] => None,
            [approver] => Some(AlertKind::Approved {
                name: approver.name.clone(),
            }),
            _ => Some(AlertKind::Approvals(new.len())),
        }
    }

    /// The last open thread was resolved, by someone else.
    fn threads_closed(&self, activity: &Activity, seen: &mut Seen) -> Option<AlertKind> {
        let open = activity.has_open_threads();
        let was_open = seen.open_threads.replace(open)?;
        let closed = was_open && !open && activity.last_resolved_by_other(self.user_id);
        closed.then_some(AlertKind::NoOpenThreads)
    }

    /// Someone else's merge request waits for the user again: once per review of the user, and
    /// once more when all their threads are dealt with, with the dot. What happened while it was a
    /// Draft (hidden, its activity not read) is only recorded, once it leaves Draft: "Ready for
    /// review" says it.
    fn to_recheck(
        &self,
        request: &MergeRequest,
        activity: &Activity,
        seen: &mut Seen,
    ) -> Option<AlertKind> {
        let waits = review_state(request, activity, self.user_id) == ReviewState::ToRecheck;
        let own_review = activity
            .last_review_time(self.user_id)
            .filter(|_| waits)
            .unwrap_or(0);
        let news = self.recheck_news(request, activity, own_review, seen);
        if request.draft || seen.draft {
            return None;
        }
        seen.unseen_news = news.as_ref().map(|_| own_review).or(seen.unseen_news);
        news
    }

    /// What calls the user back after `own_review` (0: nothing does), recorded in `seen`: all their
    /// threads dealt with, which covers "To re-check", else that.
    fn recheck_news(
        &self,
        request: &MergeRequest,
        activity: &Activity,
        own_review: i64,
        seen: &mut Seen,
    ) -> Option<AlertKind> {
        let threads = activity.threads_dealt_with(request.author_id, self.user_id);
        // An older version's file: what the threads dealt with alone call back for isn't news.
        let old_news = seen.dealt_with.is_none()
            && activity
                .moves_since_review(request.author_id, self.user_id)
                .is_empty();
        let dealt_with = raise(&mut seen.dealt_with, threads.map_or(0, |_| own_review));
        let recheck = raise(&mut seen.rechecked, own_review) && !old_news;
        threads
            .filter(|_| dealt_with)
            .map(AlertKind::ThreadsDealtWith)
            .or(recheck.then_some(AlertKind::ToRecheck))
    }

    /// The user's merge request: a review by the user reads everything before it; notes by
    /// others newer than both marks alert, counting every one since the user read it.
    fn comments(&self, request: &MergeRequest, seen: &mut Seen) -> Option<AlertKind> {
        let activity = self.activity(request)?;
        self.read_up_to_own_review(activity, seen);
        let unread: Vec<&Note> = activity
            .notes()
            .filter(|note| note.author_id != self.user_id && note.created > seen.read)
            .collect();
        let newest = unread.iter().map(|note| note.created).max()?;
        if newest <= seen.alerted {
            return None;
        }
        seen.alerted = newest;
        Some(match unread.as_slice() {
            [note] => AlertKind::Commented {
                name: note.author.clone(),
            },
            _ => AlertKind::Comments(unread.len()),
        })
    }

    /// The comments left out count as alerted: no longer ignored, they bring no old toast.
    fn pass_ignored(&self, request: &MergeRequest, seen: &mut Seen) {
        let ignored = self
            .activity(request)
            .and_then(|activity| activity.ignored.newest_note);
        seen.alerted = ignored.map_or(seen.alerted, |time| time.max(seen.alerted));
    }

    /// A note or a dated approval by the user reads everything before it.
    fn read_up_to_own_review(&self, activity: &Activity, seen: &mut Seen) {
        let own_review = activity.last_review_time(self.user_id);
        seen.read = own_review.map_or(seen.read, |time| time.max(seen.read));
    }
}

/// Someone else's merge request: opened not a Draft, or out of Draft since seen.
fn status_change(request: &MergeRequest, known: Option<&Seen>) -> Option<AlertKind> {
    if request.draft {
        return None;
    }
    match known {
        None => Some(AlertKind::Opened {
            author: request.author.clone(),
        }),
        Some(seen) if seen.draft => Some(AlertKind::ReadyForReview),
        Some(_) => None,
    }
}

/// Raise `alerted`, the user's review last alerted after, to `own_review`: whether that is news,
/// not when nothing was recorded yet. It never goes down: the user deleting a note or withdrawing
/// an approval doesn't alert again after an older one.
fn raise(alerted: &mut Option<i64>, own_review: i64) -> bool {
    let before = alerted.replace(own_review.max(alerted.unwrap_or(0)));
    before.is_some_and(|before| own_review > before)
}

fn newest_note(activity: &Activity) -> Option<i64> {
    activity.notes().map(|note| note.created).max()
}

fn alert(request: &MergeRequest, news: Vec<AlertKind>) -> Alert {
    Alert {
        key: (request.project_id, request.iid),
        title: request.title.clone(),
        project_path: request.project_path.clone(),
        news,
    }
}

/// `merge_requests.json`, changed one change at a time in this instance: each change reads
/// the file again (missing or not JSON: nothing seen; any other read error skips the change)
/// and writes it only when it changed.
/// Blocking: call it off the UI thread.
pub struct SeenFile {
    path: PathBuf,
    /// One change at a time; how many changes started (the next [`Snapshot::version`]).
    lock: Mutex<u64>,
}

/// What the file held after one change, numbered in the order this instance's changes ran:
/// a higher version is newer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub version: u64,
    pub state: SeenState,
}

/// One change of the file: its result, the state it left (none when the file could not be
/// read) and a failed write's error.
#[derive(Debug)]
pub struct Changed<T> {
    pub result: T,
    pub snapshot: Option<Snapshot>,
    pub written: io::Result<()>,
}

impl SeenFile {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(0),
        }
    }

    /// [`SeenState::check`] on the file; its result is the alerts and reminders.
    pub fn check(&self, url: &str, polled: &Polled, reminding: &Reminding) -> Changed<Vec<Alert>> {
        self.change(|state| state.check(url, polled, reminding))
    }

    /// [`SeenState::forget_projects`] on the file.
    pub fn forget_projects(&self, url: &str, projects: &[u64]) -> Changed<bool> {
        self.change(|state| state.forget_projects(url, projects))
    }

    /// [`SeenState::record_worktree`] on the file.
    pub fn record_worktree(&self, url: &str, record: WorktreeRecord) -> Changed<bool> {
        self.change(|state| state.record_worktree(url, record))
    }

    /// [`SeenState::mark_closed`] on the file.
    pub fn mark_closed(&self, url: &str, keys: &BTreeSet<Key>) -> Changed<bool> {
        self.change(|state| state.mark_closed(url, keys))
    }

    /// [`SeenState::tell_kept`] on the file.
    pub fn tell_kept(&self, url: &str, record: &WorktreeRecord) -> Changed<bool> {
        self.change(|state| state.tell_kept(url, record))
    }

    /// [`SeenState::forget_worktree`] on the file.
    pub fn forget_worktree(&self, url: &str, record: &WorktreeRecord) -> Changed<bool> {
        self.change(|state| state.forget_worktree(url, record))
    }

    /// [`SeenState::mark_read`] on the file.
    pub fn mark_read(&self, url: &str, key: Key, time: i64) -> Changed<bool> {
        self.change(|state| state.mark_read(url, key, time))
    }

    /// [`SeenState::choose_reminders`] on the file.
    pub fn choose_reminders(&self, url: &str, key: Key, choice: ReminderChoice) -> Changed<bool> {
        self.change(|state| state.choose_reminders(url, key, choice))
    }

    /// What the file holds now: nothing seen when it is missing or not valid JSON, an error
    /// for any other read failure (permission, sharing), so a change never overwrites a file
    /// that could not be read.
    pub fn load(&self) -> io::Result<SeenState> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(SeenState::default());
            }
            Err(error) => return Err(error),
        };
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }

    /// Apply `change` to what the file holds and write it back when it changed. When the
    /// file cannot be read, `change` is skipped: the default result, no snapshot, the error.
    fn change<T: Default>(&self, change: impl FnOnce(&mut SeenState) -> T) -> Changed<T> {
        let mut changes = self
            .lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *changes += 1;
        let before = match self.load() {
            Ok(before) => before,
            Err(error) => return Changed::failed(error),
        };
        let mut state = before.clone();
        let result = change(&mut state);
        let written = self.save_changed(&before, &state);
        let snapshot = Snapshot {
            version: *changes,
            state,
        };
        Changed {
            result,
            snapshot: Some(snapshot),
            written,
        }
    }

    /// Write `state` back unless it is still `before`.
    fn save_changed(&self, before: &SeenState, state: &SeenState) -> io::Result<()> {
        if state == before {
            return Ok(());
        }
        self.save(state)
    }

    fn save(&self, state: &SeenState) -> io::Result<()> {
        let text = serde_json::to_string_pretty(state).map_err(io::Error::other)?;
        write_atomic(&self.path, &text)
    }
}

impl<T: Default> Changed<T> {
    fn failed(error: io::Error) -> Self {
        Self {
            result: T::default(),
            snapshot: None,
            written: Err(error),
        }
    }
}
