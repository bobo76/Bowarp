//! What the merge request alerts already told (docs/ux-decisions.md "Merge Requests page",
//! "Seen state" and "Alerts"): `merge_requests.json` in the config folder, per instance URL,
//! per subscribed project, per open merge request: whether it was a Draft, the newest note
//! alerted and the time up to which the user read it (GitLab's times in seconds since 1970,
//! never the local clock). [`SeenState::check`] turns a good poll into alerts and moves the
//! marks. [`SeenFile`] reads the file again before each change and writes it back
//! (read-modify-write: a write racing another instance may lose an entry, accepted).
//! [`SeenState::is_new`] says which merge requests have something new ("Count", the rows' dot).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::{fs, io};

use serde::{Deserialize, Serialize};

use super::merge_requests::{MergeRequest, Polled};
use super::review_state::{Activity, Key, Note, NoteTimes};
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

/// One instance's subscribed projects, by id: each one's open merge requests by !iid.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Instance {
    #[serde(default)]
    projects: BTreeMap<u64, Requests>,
}

type Requests = BTreeMap<u64, Seen>;

/// What is known of one open merge request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    #[serde(default)]
    pub draft: bool,
    /// The newest note alerted.
    #[serde(default)]
    pub alerted: i64,
    /// Everything up to this time was read by the user.
    #[serde(default)]
    pub read: i64,
    /// Someone else's merge request that appeared after its project's baseline and that the
    /// user hasn't opened yet.
    #[serde(default)]
    pub unopened: bool,
}

/// One merge request's news, as one toast says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub key: Key,
    pub title: String,
    pub project_path: String,
    pub kind: AlertKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlertKind {
    /// Someone else's merge request appeared, not a Draft.
    Opened { author: String },
    /// Someone else's merge request seen as a Draft no longer is one.
    ReadyForReview,
    /// One note by someone else on the user's merge request since the user read it.
    Commented { name: String },
    /// That many notes by others on the user's merge request since the user read it.
    Comments(usize),
}

impl Alert {
    /// The toast's text: the project and !iid, then what happened.
    pub fn text(&self) -> String {
        let news = match &self.kind {
            AlertKind::Opened { author } => format!("Opened by {author}"),
            AlertKind::ReadyForReview => "Ready for review, out of Draft".to_owned(),
            AlertKind::Commented { name } => format!("{name} commented"),
            AlertKind::Comments(count) => format!("{count} new comments"),
        };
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

/// The one toast standing for more than [`MAX_TOASTS`] merge requests' alerts.
pub fn summary_text(count: usize) -> String {
    format!("{count} merge requests have news")
}

impl SeenState {
    /// Take a good poll of instance `url` whose subscribed projects are `subscribed`: the
    /// alerts it raises. A project with no entry yet is recorded silently; unsubscribed
    /// projects and merge requests no longer open go; a project whose list failed stays.
    pub fn check(&mut self, url: &str, polled: &Polled, subscribed: &[u64]) -> Vec<Alert> {
        let instance = self.instances.entry(url.to_owned()).or_default();
        instance.projects.retain(|id, _| subscribed.contains(id));
        let poll = PollCheck::new(polled);
        let mut alerts = Vec::new();
        for (project, list) in &polled.projects {
            if let Ok(list) = list {
                alerts.extend(instance.check_project(&poll, project.id, list));
            }
        }
        alerts
    }

    /// The user opened merge request `key` of instance `url`, last updated at `time`:
    /// it is opened and everything until then is read. Whether anything changed.
    pub fn mark_read(&mut self, url: &str, (project_id, iid): Key, time: i64) -> bool {
        let Some(seen) = self
            .instances
            .get_mut(url)
            .and_then(|instance| instance.projects.get_mut(&project_id))
            .and_then(|requests| requests.get_mut(&iid))
        else {
            return false;
        };
        let before = *seen;
        seen.read = seen.read.max(time);
        seen.unopened = false;
        *seen != before
    }

    /// Whether merge request `request` of instance `url` has something new, its newest
    /// notes being `notes` (none until its activity was read): someone else's that the user
    /// hasn't opened yet, or a note by someone else since the user read it (a note by the user
    /// reads everything before it and opens it). Nothing is new before its project's baseline.
    pub fn is_new(&self, url: &str, request: &MergeRequest, notes: Option<NoteTimes>) -> bool {
        let Some(seen) = self.seen(url, (request.project_id, request.iid)) else {
            return false;
        };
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

    /// What is known of merge request `key` of instance `url`.
    pub fn seen(&self, url: &str, (project_id, iid): Key) -> Option<Seen> {
        let requests = self.instances.get(url)?.projects.get(&project_id)?;
        requests.get(&iid).copied()
    }
}

impl Instance {
    /// Project `project_id`'s good `list`: its alerts; a project with no entry yet is
    /// recorded silently.
    fn check_project(
        &mut self,
        poll: &PollCheck,
        project_id: u64,
        list: &[MergeRequest],
    ) -> Vec<Alert> {
        let Some(requests) = self.projects.get_mut(&project_id) else {
            self.projects.insert(project_id, poll.baseline(list));
            return Vec::new();
        };
        poll.check(list, requests)
    }
}

/// A poll's user and the activities it read, by merge request.
struct PollCheck<'a> {
    user_id: u64,
    activities: BTreeMap<Key, &'a Activity>,
}

impl<'a> PollCheck<'a> {
    fn new(polled: &'a Polled) -> Self {
        let activities = polled
            .reviews
            .iter()
            .filter_map(|(key, read)| Some((*key, read.as_ref().ok()?)))
            .collect();
        Self {
            user_id: polled.user_id,
            activities,
        }
    }

    fn activity(&self, request: &MergeRequest) -> Option<&'a Activity> {
        self.activities
            .get(&(request.project_id, request.iid))
            .copied()
    }

    /// A new project's merge requests, all alerted and read as of now: no toast.
    fn baseline(&self, list: &[MergeRequest]) -> Requests {
        let seen = |request: &MergeRequest| {
            let newest = self.activity(request).and_then(newest_note).unwrap_or(0);
            let now = request.updated.max(newest);
            Seen {
                draft: request.draft,
                alerted: now,
                read: now,
                unopened: false,
            }
        };
        list.iter()
            .map(|request| (request.iid, seen(request)))
            .collect()
    }

    /// A known project's list against what was seen: its alerts; `requests` becomes the
    /// list's merge requests only.
    fn check(&self, list: &[MergeRequest], requests: &mut Requests) -> Vec<Alert> {
        let mut alerts = Vec::new();
        let mut next = Requests::new();
        for request in list {
            let (seen, kind) = self.check_request(request, requests.get(&request.iid).copied());
            next.insert(request.iid, seen);
            alerts.extend(kind.map(|kind| alert(request, kind)));
        }
        *requests = next;
        alerts
    }

    /// One merge request's new marks and alert; `known` is none for one not seen before.
    fn check_request(
        &self,
        request: &MergeRequest,
        known: Option<Seen>,
    ) -> (Seen, Option<AlertKind>) {
        let mut seen = known.unwrap_or(Seen {
            draft: request.draft,
            alerted: request.created,
            read: request.created,
            unopened: request.author_id != self.user_id,
        });
        let kind = if request.author_id == self.user_id {
            self.comments(request, &mut seen)
        } else {
            status_change(request, known)
        };
        seen.draft = request.draft;
        (seen, kind)
    }

    /// The user's merge request: a note by the user reads everything before it; notes by
    /// others newer than both marks alert, counting every one since the user read it.
    fn comments(&self, request: &MergeRequest, seen: &mut Seen) -> Option<AlertKind> {
        let activity = self.activity(request)?;
        self.read_up_to_own_notes(activity, seen);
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

    /// A note by the user reads everything before it.
    fn read_up_to_own_notes(&self, activity: &Activity, seen: &mut Seen) {
        let own = activity
            .notes()
            .filter(|note| note.author_id == self.user_id);
        seen.read = own.map(|note| note.created).fold(seen.read, i64::max);
    }
}

/// Someone else's merge request: opened not a Draft, or out of Draft since seen.
fn status_change(request: &MergeRequest, known: Option<Seen>) -> Option<AlertKind> {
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

fn newest_note(activity: &Activity) -> Option<i64> {
    activity.notes().map(|note| note.created).max()
}

fn alert(request: &MergeRequest, kind: AlertKind) -> Alert {
    Alert {
        key: (request.project_id, request.iid),
        title: request.title.clone(),
        project_path: request.project_path.clone(),
        kind,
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

    /// [`SeenState::check`] on the file; its result is the alerts.
    pub fn check(&self, url: &str, polled: &Polled, subscribed: &[u64]) -> Changed<Vec<Alert>> {
        self.change(|state| state.check(url, polled, subscribed))
    }

    /// [`SeenState::mark_read`] on the file.
    pub fn mark_read(&self, url: &str, key: Key, time: i64) -> Changed<bool> {
        self.change(|state| state.mark_read(url, key, time))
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
