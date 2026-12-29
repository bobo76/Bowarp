//! The merge request poller: lists the open merge requests of the subscribed projects every
//! "Check every" minutes, off the UI thread, independent of the Merge Requests page (which
//! reads it and redraws on its changes). It starts at launch ([`init`]), reads the URL's token
//! (off the UI thread) while the page's switch is on and a project is subscribed, and polls only
//! while the switch is on, a URL and a token are set and a project is subscribed (a token that
//! can't be read for now is tried again at each poll); a change of
//! those restarts it at once, dropping a poll under way. After each good poll the alerts are
//! checked against `merge_requests.json` off the UI thread (`workspace_model::gitlab::seen`)
//! and handed to the workspace's observer ([`alerts`]), which shows them; the state
//! the file was left in gives which listed merge requests have something new (the rows' dots,
//! [`PollView::new_keys`]) and how many ([`new_count`]), found again after each poll and each
//! merge request opened or marked read. The same check gives the reminders due (toasted like
//! alerts) and which listed merge requests have one the user hasn't seen (the rows' clocks,
//! [`PollView::reminder_keys`], also counted), from the reminders the board last read, and
//! where the reminded ones stand ([`PollView::reminder_holds`]: [`snooze`],
//! [`stop_reminders`], [`resume_reminders`], kept in the same file). "Only notify me of merge
//! requests I review" ([`NotifyScope`]) leaves the others' out of the alerts and reminders.
//! One poll asks for the user, then each project's list, a few at a time, then the
//! discussions, diff versions and approvals of the merge requests whose `updated_at` changed
//! since they were read, of those the user became or stopped being a reviewer of, of the user's
//! own and of those where a thread the user wrote in is open (their review states and approvers),
//! a few at a time, then the pipeline and merge status of each of the user's own; a failed read
//! keeps what was last read.
//! The comments of "Ignore comments from" are left out of what was read before anything uses it
//! (`workspace_model::gitlab::ignored_users`); a change of it reads every merge request again.
//! A rejected token stops polling until the URL or the token changes or the user refreshes;
//! a 429 waits for its `Retry-After`. Last, a good poll finds which worktrees the app made for
//! merge requests now merged or closed ([`closed_worktrees`]), for the workspace to remove them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::join_all;
use gpui_kit::{App, AppContext, AsyncApp, Global, SharedString, Subscription, Task};
use jiff::tz::TimeZone;
use workspace_model::gitlab::TokenState;
use workspace_model::gitlab::approvals::{self, Approvals};
use workspace_model::gitlab::closed_worktrees as ended;
use workspace_model::gitlab::connection::{self, HttpOutcome, TestResult};
use workspace_model::gitlab::ignored_users::IgnoredUsers;
use workspace_model::gitlab::merge_requests::{
    self, Board, CONCURRENT_PROJECTS, Failure, MergeRequest, PollOutcome, Polled, ReviewOrder,
    Sections,
};
use workspace_model::gitlab::merge_status::MergeChecks;
use workspace_model::gitlab::pipelines;
use workspace_model::gitlab::projects::{Project, Subscriptions};
use workspace_model::gitlab::reminder_hold::{ReminderChoice, ReminderHold};
use workspace_model::gitlab::reminders::{self, ReminderDelays, ReminderState, Reminders};
use workspace_model::gitlab::review_state::{self, Activity, CONCURRENT_REVIEWS, Key, Page};
use workspace_model::gitlab::reviewers::NotifyScope;
use workspace_model::gitlab::seen::{
    Alert, Changed, Reminding, SeenFile, SeenState, Snapshot, WorktreeRecord,
};

use crate::gitlab_connection::{self, Fetch};
use crate::gitlab_token::{self, GitLabTokens};
use crate::settings_file::{self, AppSettings};
use crate::window_bounds::config_file;

mod worktrees;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use self::worktrees::inject_closed_worktrees;
pub use self::worktrees::{ClosedWorktrees, closed_worktrees};

/// The local time of a good poll, as the header shows it.
const UPDATED_FORMAT: &str = "%H:%M";
/// A refresh the user asked for shows as busy at least this long, so an instant failure shows.
const BUSY_MINIMUM: Duration = Duration::from_millis(500);

/// What the poller polls: a change of anything but the interval polls again at once.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    url: Arc<str>,
    projects: Arc<[Project]>,
    /// [`gitlab_token::changes`]: a saved or removed token.
    token_changes: u64,
    /// "Ignore comments from": left out of what each poll reads.
    ignored_users: Arc<IgnoredUsers>,
}

/// The busy state of Refresh and the Retry buttons.
#[derive(Default)]
enum Busy {
    #[default]
    Idle,
    /// A poll the page waits for runs: a refresh, busy until `until` at least, or the first poll
    /// (no minimum).
    Polling { until: Option<Instant> },
    /// The refresh's result came before its minimum: the task ends the busy state.
    Lingering { _end: Task<()> },
}

#[derive(Default)]
pub struct MergeRequestPoller {
    /// What the running loop polls, and every how long; none while polling is off.
    polling: Option<(Target, Duration)>,
    /// The poll loop: dropping it stops polling and drops a poll under way.
    task: Option<Task<()>>,
    /// The URL the board's lists come from.
    board_url: Arc<str>,
    board: Board,
    /// "List merge requests I review first", as last followed: the order of [`Self::sections`].
    review_order: ReviewOrder,
    /// "Ignore comments from", as last followed.
    ignored_users: IgnoredUsers,
    sections: Arc<Sections>,
    /// The local time (`HH:MM`) of the last good poll.
    updated: Option<SharedString>,
    /// The system time zone as that poll read it (off the UI thread).
    time_zone: Option<TimeZone>,
    busy: Busy,
    /// Set by [`start`]: follows the settings and the token.
    _watches: Option<[Subscription; 2]>,
    /// `merge_requests.json`; none (no home folder, unit tests): no alerts.
    seen: Option<Arc<SeenFile>>,
    /// The last poll's alerts that raised any, and how many polls did.
    alerts: Arc<[Alert]>,
    alert_polls: u64,
    /// The newest state `merge_requests.json` was left in by this instance's changes.
    seen_state: Option<Snapshot>,
    /// The listed merge requests with something new, by [`Self::seen_state`].
    new_keys: Arc<BTreeSet<Key>>,
    /// The reminders switch and the page's, as last followed: off, no clock.
    reminders_on: bool,
    /// "Only notify me of merge requests I review", as last followed: whose have clocks.
    notify_scope: NotifyScope,
    /// The listed merge requests with a reminder not seen, by [`Self::seen_state`].
    reminder_keys: Arc<BTreeSet<Key>>,
    /// Where the reminders of the listed merge requests reminded for their state stand, by
    /// [`Self::seen_state`]; none while off.
    reminder_holds: Arc<BTreeMap<Key, ReminderHold>>,
    /// The worktrees to remove by the last poll that found any, and how many polls did.
    closed_worktrees: Arc<ClosedWorktrees>,
    closed_polls: u64,
    /// When merge requests with a worktree that left the lists were last asked for, those not known
    /// to be merged or closed.
    ended_asked: BTreeMap<Key, Instant>,
}

impl Global for MergeRequestPoller {}

/// What the page shows of the poller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PollView {
    pub sections: Arc<Sections>,
    /// Whether a poll was good: the lists show.
    pub listed: bool,
    pub banner: Vec<String>,
    pub updated: Option<SharedString>,
    /// A refresh the user asked for (or the first poll) runs, or ended less than
    /// [`BUSY_MINIMUM`] after it was asked for.
    pub refreshing: bool,
    /// The listed merge requests with something new: their rows show a dot.
    pub new_keys: Arc<BTreeSet<Key>>,
    /// The listed merge requests with a reminder the user hasn't seen: a clock (the dot wins).
    pub reminder_keys: Arc<BTreeSet<Key>>,
    /// The listed merge requests reminded for their current state, and whether that is
    /// snoozed or stopped: their menus offer Snooze and Stop reminding.
    pub reminder_holds: Arc<BTreeMap<Key, ReminderHold>>,
    /// The time zone a snooze's end shows in (none before a good poll).
    pub time_zone: Option<TimeZone>,
}

/// What the page shows of the poller now.
pub fn view(cx: &App) -> PollView {
    let Some(poller) = cx.try_global::<MergeRequestPoller>() else {
        return PollView::default();
    };
    let updated = poller.updated.clone();
    PollView {
        sections: poller.sections.clone(),
        listed: poller.board.listed(),
        banner: poller.board.banner(updated.as_deref()),
        updated,
        refreshing: poller.refreshing(),
        new_keys: poller.new_keys.clone(),
        reminder_keys: poller.reminder_keys.clone(),
        reminder_holds: poller.reminder_holds.clone(),
        time_zone: poller.time_zone.clone(),
    }
}

/// At launch: alerts are kept in the config folder's `merge_requests.json`; polling starts.
pub fn init(cx: &mut App) {
    if let Some(path) = config_file("merge_requests.json") {
        poller_mut(cx).seen = Some(Arc::new(SeenFile::new(path)));
    }
    start(cx);
}

/// Keep what alerts have seen in `file` (tests: a temp dir).
#[cfg(test)]
pub fn use_seen_file(file: SeenFile, cx: &mut App) {
    poller_mut(cx).seen = Some(Arc::new(file));
}

/// Alerts as a poll would raise them (tests of the toasts).
#[cfg(test)]
pub fn inject_alerts(alerts: Vec<Alert>, cx: &mut App) {
    poller_mut(cx).record_alerts(alerts);
}

/// Lists as a poll would leave them (tests of what is offered on a listed merge request).
#[cfg(test)]
pub fn inject_sections(sections: Sections, cx: &mut App) {
    poller_mut(cx).sections = Arc::new(sections);
}

/// A count of merge requests with something new as a poll would leave it (tests of the chips).
#[cfg(test)]
pub fn inject_new_count(count: usize, cx: &mut App) {
    let count = u64::try_from(count).expect("a test's count");
    poller_mut(cx).new_keys = Arc::new((0..count).map(|iid| (0, iid)).collect());
}

/// Reminder holds as a poll would leave them, with a time zone (tests of the rows' words).
#[cfg(test)]
pub fn inject_reminder_holds(
    holds: impl IntoIterator<Item = (Key, ReminderHold)>,
    zone: TimeZone,
    cx: &mut App,
) {
    let poller = poller_mut(cx);
    poller.reminder_holds = Arc::new(holds.into_iter().collect());
    poller.time_zone = Some(zone);
}

/// Reminders not seen as a poll would leave them (tests of the clocks).
#[cfg(test)]
pub fn inject_reminder_keys(keys: impl IntoIterator<Item = Key>, cx: &mut App) {
    poller_mut(cx).reminder_keys = Arc::new(keys.into_iter().collect());
}

/// The last poll's alerts that raised any, with how many polls did: a new count means new
/// alerts.
pub fn alerts(cx: &App) -> (u64, Arc<[Alert]>) {
    cx.try_global::<MergeRequestPoller>()
        .map(|poller| (poller.alert_polls, poller.alerts.clone()))
        .unwrap_or_default()
}

/// How many listed merge requests have something new or a reminder not seen, each once (the
/// sidebar row's and the title bar button's count).
pub fn new_count(cx: &App) -> usize {
    cx.try_global::<MergeRequestPoller>()
        .map_or(0, MergeRequestPoller::count)
}

/// Whether a merge request in [`new_count`] has only a reminder to show (the count's tooltip).
pub fn counts_a_reminder(cx: &App) -> bool {
    cx.try_global::<MergeRequestPoller>()
        .is_some_and(MergeRequestPoller::counts_a_reminder)
}

/// The user opened merge request `key` or marked it read, last updated at `updated` (GitLab's
/// time): it is read until then, in `merge_requests.json` (off the UI thread); the count follows.
pub fn mark_read(key: Key, updated: i64, cx: &mut App) {
    change_seen(cx, move |seen, url| seen.mark_read(url, key, updated));
}

/// Snooze merge request `key`'s reminders for `hours` from now (local), for its current
/// state: its clock leaves the count at once (`merge_requests.json`, off the UI thread).
pub fn snooze(key: Key, hours: u32, cx: &mut App) {
    choose_reminders(
        key,
        move |state| ReminderChoice::snooze(state, hours, now()),
        cx,
    );
}

/// No reminder for merge request `key` until its state changes; its clock leaves the count.
pub fn stop_reminders(key: Key, cx: &mut App) {
    choose_reminders(key, ReminderChoice::Stop, cx);
}

/// Merge request `key`'s reminders follow the usual timing again, at the next poll.
pub fn resume_reminders(key: Key, cx: &mut App) {
    change_seen(cx, move |seen, url| {
        seen.choose_reminders(url, key, ReminderChoice::Resume)
    });
}

/// Apply `choice`, given merge request `key`'s current reminder state (computed off the UI
/// thread); nothing when it has no reminder.
fn choose_reminders(
    key: Key,
    choice: impl FnOnce(ReminderState) -> ReminderChoice + Send + 'static,
    cx: &mut App,
) {
    let Some(state) = cx
        .try_global::<MergeRequestPoller>()
        .filter(|poller| poller.reminder_holds.contains_key(&key))
        .and_then(|poller| poller.board.reminder(key))
        .map(|reminder| reminder.state)
    else {
        return;
    };
    change_seen(cx, move |seen, url| {
        seen.choose_reminders(url, key, choice(state))
    });
}

/// The user subscribes to `project` of the GitLab at `url`.
pub fn subscribe(url: &str, project: Project, cx: &mut App) {
    let id = project.id;
    change_subscription(url, id, cx, |subscriptions| {
        subscriptions.subscribe(url, project)
    });
}

/// The user unsubscribes from project `id` of the GitLab at `url`.
pub fn unsubscribe(url: &str, id: u64, cx: &mut App) {
    change_subscription(url, id, cx, |subscriptions| subscriptions.remove(url, id));
}

/// Change the subscription to project `id` and forget what `merge_requests.json` holds of it:
/// unsubscribed, it goes (no check does it: another instance may have subscribed since this one
/// read the settings); subscribed, it starts anew (an instance that didn't know it went may have
/// put it back). Only for the user's own change: one read from the settings file was made in
/// another instance, whose marks and snoozes stay.
fn change_subscription(url: &str, id: u64, cx: &mut App, change: impl FnOnce(&mut Subscriptions)) {
    let mut changed = false;
    settings_file::update(cx, |settings| {
        let subscriptions = &mut settings.gitlab_subscriptions;
        let before = subscriptions.is_subscribed(url, id);
        change(subscriptions);
        changed = subscriptions.is_subscribed(url, id) != before;
    });
    if changed {
        change_seen_on(url.into(), cx, move |seen, url| {
            seen.forget_projects(url, &[id])
        })
        .detach();
    }
}

/// The local time in seconds since 1970.
fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Record in `merge_requests.json` the worktree the app made for a merge request of the GitLab at
/// `url`.
pub fn record_worktree(url: &str, record: WorktreeRecord, cx: &mut App) {
    change_seen_on(url.into(), cx, move |seen, url| {
        seen.record_worktree(url, record)
    })
    .detach();
}

/// The worktree in `record`, of the GitLab at `url`, is gone: once the task ended, so is its
/// record.
pub fn forget_worktree(url: Arc<str>, record: WorktreeRecord, cx: &mut App) -> Task<bool> {
    change_seen_on(url, cx, move |seen, url| seen.forget_worktree(url, &record))
}

/// Record that the user is told why the worktree in `record`, of the GitLab at `url`, is kept;
/// false when they were already, or when it can't be recorded (it would be said at every check).
pub fn tell_kept(url: Arc<str>, record: WorktreeRecord, cx: &mut App) -> Task<bool> {
    change_seen_on(url, cx, move |seen, url| seen.tell_kept(url, &record))
}

/// Change `merge_requests.json` off the UI thread for this instance's URL; the state it
/// leaves is kept (`take_marked`) and the count follows.
fn change_seen(
    cx: &mut App,
    change: impl FnOnce(&SeenFile, &str) -> Changed<bool> + Send + 'static,
) {
    let Some(url) = cx
        .try_global::<MergeRequestPoller>()
        .map(|poller| poller.board_url.clone())
    else {
        return;
    };
    change_seen_on(url, cx, change).detach();
}

/// [`change_seen`] for `url`; the task ends with whether the change was made and written.
fn change_seen_on(
    url: Arc<str>,
    cx: &mut App,
    change: impl FnOnce(&SeenFile, &str) -> Changed<bool> + Send + 'static,
) -> Task<bool> {
    let Some(seen) = cx
        .try_global::<MergeRequestPoller>()
        .and_then(|poller| poller.seen.clone())
    else {
        return Task::ready(false);
    };
    cx.spawn(async move |cx| {
        let changed = cx
            .background_spawn(async move { change(&seen, &url) })
            .await;
        if let Err(error) = &changed.written {
            log::warn!("failed to update merge_requests.json: {error}");
        }
        cx.update(|cx| take_marked(changed.snapshot, cx));
        changed.result && changed.written.is_ok()
    })
}

/// The state a change left: kept when newer than the state kept, even when the count stays, so
/// a poll finishing late cannot bring back a state without the mark.
fn take_marked(snapshot: Option<Snapshot>, cx: &mut App) {
    let Some(poller) = cx.try_global::<MergeRequestPoller>() else {
        return;
    };
    let Some(snapshot) = snapshot.filter(|snapshot| poller.is_newer(snapshot)) else {
        return;
    };
    poller_mut(cx).take_seen(Some(snapshot));
}

/// Start polling (once): at launch, and in tests.
pub fn start(cx: &mut App) {
    if cx
        .try_global::<MergeRequestPoller>()
        .is_some_and(|poller| poller._watches.is_some())
    {
        return;
    }
    let settings = cx.observe_global::<AppSettings>(sync);
    let tokens = cx.observe_global::<GitLabTokens>(sync);
    poller_mut(cx)._watches = Some([settings, tokens]);
    sync(cx);
}

/// Poll now (Refresh, R, Retry), resetting the timer, while polling is on; a stopped poller
/// starts again. Nothing while a refresh or the first poll shows as busy.
pub fn refresh(cx: &mut App) {
    let Some((target, _)) = cx
        .try_global::<MergeRequestPoller>()
        .filter(|poller| !poller.refreshing())
        .and_then(|poller| poller.polling.clone())
    else {
        return;
    };
    let fetch = gitlab_connection::fetcher(cx);
    let task = spawn_loop(target, fetch, cx);
    let until = cx.background_executor().now() + BUSY_MINIMUM;
    let poller = poller_mut(cx);
    poller.busy = Busy::Polling { until: Some(until) };
    poller.task = Some(task);
}

/// The poller, made on first use (`App::default_global` would notify its observers).
fn poller_mut(cx: &mut App) -> &mut MergeRequestPoller {
    if !cx.has_global::<MergeRequestPoller>() {
        cx.set_global(MergeRequestPoller::default());
    }
    cx.global_mut::<MergeRequestPoller>()
}

/// What to poll now, and every how long: none while the switch is off, no URL or token is
/// set, the token was not read yet, or nothing is subscribed.
fn wanted(cx: &App) -> Option<(Target, Duration)> {
    let settings = settings_file::settings(cx);
    let url = settings.gitlab_url.as_str();
    let projects = settings.gitlab_subscriptions.projects(url);
    let on = settings.merge_requests_page.is_on() && !projects.is_empty();
    // A token that can't be read now (a locked keyring) is read again by each poll, which says
    // so on the page meanwhile.
    let readable = matches!(
        gitlab_token::token_state(url, cx),
        TokenState::Stored | TokenState::Unavailable(_)
    );
    if !on || !readable {
        return None;
    }
    let target = Target {
        url: url.into(),
        projects: projects.into(),
        token_changes: gitlab_token::changes(cx),
        ignored_users: Arc::new(settings.ignored_users()),
    };
    Some((target, settings.gitlab_check_minutes.duration()))
}

/// The switch is on and a project subscribed: read the URL's token unless this run did (off
/// the UI thread; its end syncs again through the token's observer).
fn read_token_if_wanted(cx: &mut App) {
    let settings = settings_file::settings(cx);
    let url = settings.gitlab_url.clone();
    let subscribed = !settings.gitlab_subscriptions.projects(&url).is_empty();
    if settings.merge_requests_page.is_on() && subscribed {
        gitlab_token::read_once(&url, cx);
    }
}

/// Follow the settings and the token: stop, start again at once, or only take a new interval.
fn sync(cx: &mut App) {
    read_token_if_wanted(cx);
    follow_reminders_switch(cx);
    follow_notify_scope(cx);
    follow_review_order(cx);
    follow_ignored_users(cx);
    let wanted = wanted(cx);
    let current = cx
        .try_global::<MergeRequestPoller>()
        .and_then(|poller| poller.polling.clone());
    if wanted == current {
        return;
    }
    match (wanted, current) {
        (None, _) => stop(cx),
        (Some((target, interval)), Some((polled, _))) if target == polled => {
            retime(target, interval, cx);
        }
        (Some(wanted), _) => restart(wanted, cx),
    }
}

/// The reminders switch (or the page's) turned: the clocks follow at once.
fn follow_reminders_switch(cx: &mut App) {
    let on = settings_file::settings(cx).reminder_delays().is_some();
    let current = cx
        .try_global::<MergeRequestPoller>()
        .is_some_and(|poller| poller.reminders_on);
    if on != current {
        let poller = poller_mut(cx);
        poller.reminders_on = on;
        poller.find_new();
    }
}

/// "Only notify me of merge requests I review" turned: the clocks follow at once, without a poll.
fn follow_notify_scope(cx: &mut App) {
    let scope = settings_file::settings(cx).notify_scope();
    let current = cx
        .try_global::<MergeRequestPoller>()
        .map(|poller| poller.notify_scope)
        .unwrap_or_default();
    if scope != current {
        let poller = poller_mut(cx);
        poller.notify_scope = scope;
        poller.find_new();
    }
}

/// "List merge requests I review first" turned: the lists follow at once, without a poll.
fn follow_review_order(cx: &mut App) {
    let order = settings_file::settings(cx).review_order();
    let current = cx
        .try_global::<MergeRequestPoller>()
        .map(|poller| poller.review_order)
        .unwrap_or_default();
    if order != current {
        let poller = poller_mut(cx);
        poller.review_order = order;
        poller.list_sections();
    }
}

/// "Ignore comments from" changed: every merge request is read again at the next poll, at once
/// while polling is on ([`Target`]).
fn follow_ignored_users(cx: &mut App) {
    let ignored = settings_file::settings(cx).ignored_users();
    let current = cx
        .try_global::<MergeRequestPoller>()
        .map(|poller| poller.ignored_users.clone())
        .unwrap_or_default();
    if ignored != current {
        let poller = poller_mut(cx);
        poller.ignored_users = ignored;
        poller.board.read_all_again();
    }
}

/// Stop polling; the lists stay, but those of another URL than the one set, of projects no
/// longer subscribed, and all of them once the token is gone: no poll would clear their count.
fn stop(cx: &mut App) {
    let settings = settings_file::settings(cx);
    let url: Arc<str> = settings.gitlab_url.as_str().into();
    let subscribed = settings.gitlab_subscriptions.projects(&url);
    let ids: Vec<u64> = subscribed.iter().map(|project| project.id).collect();
    let token_gone = gitlab_token::token_state(&url, cx) == TokenState::Missing;
    let poller = poller_mut(cx);
    poller.polling = None;
    poller.task = None;
    poller.busy = Busy::Idle;
    poller.forget_other_url(url);
    if token_gone {
        poller.forget_lists();
    } else {
        poller.board.retain_projects(&ids);
        poller.list_sections();
    }
    poller.find_new();
}

impl MergeRequestPoller {
    /// Whether Refresh and the Retry buttons show as busy.
    fn refreshing(&self) -> bool {
        !matches!(self.busy, Busy::Idle)
    }

    /// Whether a poll the page waits for runs (its result has not come).
    fn awaits_poll(&self) -> bool {
        matches!(self.busy, Busy::Polling { .. })
    }

    /// Split and sort the board's lists again.
    fn list_sections(&mut self) {
        self.sections = Arc::new(self.board.sections(self.review_order));
    }

    /// A poll's alerts, if any, for the workspace's observer.
    fn record_alerts(&mut self, alerts: Vec<Alert>) {
        if alerts.is_empty() {
            return;
        }
        self.alerts = alerts.into();
        self.alert_polls += 1;
    }

    /// Whether `snapshot` is newer than the state kept.
    fn is_newer(&self, snapshot: &Snapshot) -> bool {
        self.seen_state
            .as_ref()
            .is_none_or(|kept| snapshot.version > kept.version)
    }

    /// Keep `snapshot` when it is newer, and find what is new again.
    fn take_seen(&mut self, snapshot: Option<Snapshot>) {
        if let Some(snapshot) = snapshot.filter(|snapshot| self.is_newer(snapshot)) {
            self.seen_state = Some(snapshot);
        }
        self.find_new();
    }

    /// The listed merge requests with something new or a reminder not seen, each once.
    fn count(&self) -> usize {
        self.new_keys.union(&self.reminder_keys).count()
    }

    /// Whether a counted merge request has a reminder and nothing new (a clock, not a dot).
    fn counts_a_reminder(&self) -> bool {
        !self.reminder_keys.is_subset(&self.new_keys)
    }

    /// Find the listed merge requests with something new, and those with a reminder not seen
    /// (the kept sets when unchanged).
    fn find_new(&mut self) {
        let (new, reminded, holds) = match &self.seen_state {
            Some(snapshot) => (
                self.new_in(&snapshot.state),
                self.reminded_in(&snapshot.state),
                self.holds_in(&snapshot.state),
            ),
            None => Default::default(),
        };
        if *self.reminder_holds != holds {
            self.reminder_holds = Arc::new(holds);
        }
        if *self.new_keys != new {
            self.new_keys = Arc::new(new);
        }
        if *self.reminder_keys != reminded {
            self.reminder_keys = Arc::new(reminded);
        }
    }

    /// The listed merge requests that may remind the user; none while reminders are off.
    fn reminding_requests(&self) -> impl Iterator<Item = &MergeRequest> {
        let user_id = self.board.user_id().filter(|_| self.reminders_on);
        self.sections.requests().filter(move |request| {
            user_id.is_some_and(|user_id| self.notify_scope.notifies(request, user_id))
        })
    }

    /// The listed merge requests with a reminder not seen by `state`.
    fn reminded_in(&self, state: &SeenState) -> BTreeSet<Key> {
        let reminder = |key| self.board.reminder(key);
        state.reminder_keys(&self.board_url, self.reminding_requests(), reminder)
    }

    /// Where the reminders of the listed merge requests reminded for their state stand by
    /// `state`.
    fn holds_in(&self, state: &SeenState) -> BTreeMap<Key, ReminderHold> {
        let reminder = |key| self.board.reminder(key);
        state.reminder_holds(&self.board_url, self.reminding_requests(), reminder)
    }

    /// The listed merge requests with something new by `state`.
    fn new_in(&self, state: &SeenState) -> BTreeSet<Key> {
        let notes = |key| self.board.note_times(key);
        state.new_keys(&self.board_url, self.sections.requests(), notes)
    }

    /// Another URL's lists go.
    fn forget_other_url(&mut self, url: Arc<str>) {
        if self.board_url != url {
            self.forget_lists();
            self.board_url = url;
        }
    }

    fn forget_lists(&mut self) {
        self.board = Board::default();
        self.sections = Arc::default();
        self.updated = None;
        self.ended_asked.clear();
    }
}

/// Only the interval changed: the next poll comes one new interval from now (none while
/// stopped), or at once when the poll dropped was one the page waits for (busy), even while
/// stopped (a Retry under way).
fn retime(target: Target, interval: Duration, cx: &mut App) {
    let poller = cx.global::<MergeRequestPoller>();
    let first = if poller.awaits_poll() {
        Duration::ZERO
    } else {
        interval
    };
    let task = (poller.awaits_poll() || !poller.board.stopped()).then(|| {
        let fetch = gitlab_connection::fetcher(cx);
        spawn_loop_after(first, target.clone(), fetch, cx)
    });
    let poller = poller_mut(cx);
    poller.polling = Some((target, interval));
    poller.task = task;
}

/// Poll the new target at once. Another URL's lists go; unsubscribed projects' lists go.
fn restart((target, interval): (Target, Duration), cx: &mut App) {
    let fetch = gitlab_connection::fetcher(cx);
    let task = spawn_loop(target.clone(), fetch, cx);
    let poller = poller_mut(cx);
    poller.forget_other_url(target.url.clone());
    let ids: Vec<u64> = target.projects.iter().map(|project| project.id).collect();
    poller.board.retain_projects(&ids);
    poller.list_sections();
    poller.find_new();
    poller.busy = if poller.board.listed() {
        Busy::Idle
    } else {
        Busy::Polling { until: None }
    };
    poller.polling = Some((target, interval));
    poller.task = Some(task);
}

/// Poll at once, then at each delay the poll's result gives.
fn spawn_loop(target: Target, fetch: Fetch, cx: &mut App) -> Task<()> {
    spawn_loop_after(Duration::ZERO, target, fetch, cx)
}

fn spawn_loop_after(first: Duration, target: Target, fetch: Fetch, cx: &mut App) -> Task<()> {
    cx.spawn(async move |cx| {
        let mut delay = first;
        loop {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let (outcome, seen, time) = poll(&target, &fetch, cx).await;
            match cx.update(|cx| finish_poll(outcome, seen, time, cx)) {
                Some(next) => delay = next,
                None => break,
            }
        }
    })
}

/// The busy state once the poll the page waits for ended: it lingers until its minimum.
fn busy_after_poll(until: Option<Instant>, cx: &mut App) -> Busy {
    let now = cx.background_executor().now();
    let Some(until) = until.filter(|until| *until > now) else {
        return Busy::Idle;
    };
    let end = cx.spawn(async move |cx| {
        cx.background_executor().timer(until - now).await;
        cx.update(|cx| poller_mut(cx).busy = Busy::Idle);
    });
    Busy::Lingering { _end: end }
}

/// Take a poll's outcome, alerts and seen state; the delay before the next poll, none once
/// stopped.
fn finish_poll(
    outcome: PollOutcome,
    seen: SeenCheck,
    (time, zone): (SharedString, TimeZone),
    cx: &mut App,
) -> Option<Duration> {
    if let Busy::Polling { until } = poller_mut(cx).busy {
        poller_mut(cx).busy = busy_after_poll(until, cx);
    }
    let poller = poller_mut(cx);
    poller.record_alerts(seen.alerts);
    poller.record_closed_worktrees(poller.board_url.clone(), seen.closed_worktrees);
    if poller.board.apply(outcome) {
        poller.updated = Some(time);
        poller.time_zone = Some(zone);
    }
    poller.list_sections();
    poller.take_seen(seen.snapshot);
    let (_, interval) = poller.polling.as_ref()?;
    poller.board.next_delay(*interval)
}

/// What a good poll's check of `merge_requests.json` gave: its alerts and the state it left
/// (none when the file could not be read).
#[derive(Default)]
struct SeenCheck {
    alerts: Vec<Alert>,
    snapshot: Option<Snapshot>,
    /// The worktrees whose merge request is merged or closed ([`worktrees::find_closed`]).
    closed_worktrees: Vec<WorktreeRecord>,
}

/// One poll: the token read again, the user, then each project's list, then its alerts; with
/// the local time it ended and the time zone (read off the UI thread: it may be read from
/// disk).
async fn poll(
    target: &Target,
    fetch: &Fetch,
    cx: &AsyncApp,
) -> (PollOutcome, SeenCheck, (SharedString, TimeZone)) {
    let outcome = poll_lists(target, fetch, cx).await;
    let (outcome, mut seen) = check_alerts(target, outcome, cx).await;
    if let Ok(polled) = &outcome {
        seen.closed_worktrees = worktrees::find_closed(target, polled, &seen, fetch, cx).await;
    }
    let (time, zone) = cx
        .background_spawn(async {
            let now = jiff::ZonedDateTime::now();
            (
                now.strftime(UPDATED_FORMAT).to_string(),
                now.time_zone().clone(),
            )
        })
        .await;
    (outcome, seen, (time.into(), zone))
}

/// A good poll checked against `merge_requests.json` off the UI thread (the poll moves there
/// and back).
async fn check_alerts(
    target: &Target,
    outcome: PollOutcome,
    cx: &AsyncApp,
) -> (PollOutcome, SeenCheck) {
    let Ok(user_id) = outcome.as_ref().map(|polled| polled.user_id) else {
        return (outcome, SeenCheck::default());
    };
    let Some(inputs) = cx.update(|cx| check_inputs(user_id, cx)) else {
        return (outcome, SeenCheck::default());
    };
    let url = target.url.clone();
    cx.background_spawn(async move {
        let checked = outcome.as_ref().map_or_else(
            |_| SeenCheck::default(),
            |polled| {
                let reminding = Reminding {
                    scope: inputs.scope,
                    delays: inputs.delays,
                    now: now(),
                    reminders: reminders::poll_reminders(polled, &inputs.kept),
                };
                check_seen(&inputs.seen, &url, polled, &reminding)
            },
        );
        (outcome, checked)
    })
    .await
}

/// What a check takes from the poller and the settings.
struct CheckInputs {
    seen: Arc<SeenFile>,
    /// The reminders the board last read (shared, not copied).
    kept: Reminders,
    /// None while reminders are off.
    delays: Option<ReminderDelays>,
    scope: NotifyScope,
}

/// The inputs of a check for `user_id`; none without `merge_requests.json`: no check.
fn check_inputs(user_id: u64, cx: &App) -> Option<CheckInputs> {
    let poller = cx.try_global::<MergeRequestPoller>()?;
    let settings = settings_file::settings(cx);
    Some(CheckInputs {
        seen: poller.seen.clone()?,
        kept: poller.board.reminders(user_id),
        delays: settings.reminder_delays(),
        scope: settings.notify_scope(),
    })
}

/// [`SeenFile::check`]; a failed read or write is only logged
/// (a file that cannot be read is left alone).
fn check_seen(seen: &SeenFile, url: &str, polled: &Polled, reminding: &Reminding) -> SeenCheck {
    let changed = seen.check(url, polled, reminding);
    if let Err(error) = changed.written {
        log::warn!("failed to update merge_requests.json: {error}");
    }
    SeenCheck {
        alerts: changed.result,
        snapshot: changed.snapshot,
        ..SeenCheck::default()
    }
}

async fn poll_lists(target: &Target, fetch: &Fetch, cx: &AsyncApp) -> PollOutcome {
    let token = read_token(target.url.clone(), cx).await?;
    let user = {
        let (url, token, fetch) = (target.url.clone(), token.clone(), fetch.clone());
        cx.background_spawn(async move { fetch(&url, connection::USER_PATH, &token) })
            .await
    };
    let user_id = merge_requests::user_answer(user, &target.url)?;
    let projects = list_projects(target, &token, fetch, cx).await;
    let stale = cx.update(|cx| stale_reviews(user_id, &projects, cx));
    let reviews = read_requests(target, &token, stale, fetch, ReviewRequest::read, cx).await;
    let own = if merge_requests::rate_limited(&reviews) {
        Vec::new()
    } else {
        merge_requests::own_requests(user_id, &projects)
    };
    let checks = read_requests(target, &token, own, fetch, ReviewRequest::read_checks, cx).await;
    let polled = Polled {
        user_id,
        projects,
        reviews,
        checks,
    };
    let ignored = target.ignored_users.clone();
    let filtered = cx.background_spawn(async move { polled.without_ignored(&ignored) });
    Ok(filtered.await)
}

/// The merge requests of the lists just read whose activity to read ([`Board::stale_reviews`]).
fn stale_reviews(
    user_id: u64,
    projects: &[(Project, Result<Vec<MergeRequest>, Failure>)],
    cx: &App,
) -> Vec<Key> {
    cx.try_global::<MergeRequestPoller>()
        .map(|poller| poller.board.stale_reviews(user_id, projects))
        .unwrap_or_default()
}

/// What `read` gives of each merge request of `keys` (its activity, or its merge checks),
/// [`CONCURRENT_REVIEWS`] at a time; none after a batch that hit a 429.
async fn read_requests<T: Send + 'static>(
    target: &Target,
    token: &Arc<str>,
    keys: Vec<Key>,
    fetch: &Fetch,
    read: fn(&ReviewRequest) -> Result<T, Failure>,
    cx: &AsyncApp,
) -> Vec<(Key, Result<T, Failure>)> {
    let mut answers = Vec::with_capacity(keys.len());
    for batch in keys.chunks(CONCURRENT_REVIEWS) {
        let batch = batch.iter().map(|&key| {
            let request = ReviewRequest {
                url: target.url.clone(),
                key,
                token: token.clone(),
                fetch: fetch.clone(),
            };
            cx.background_spawn(async move { (key, read(&request)) })
        });
        answers.extend(join_all(batch).await);
        if merge_requests::rate_limited(&answers) {
            // The rest keep what was last read and are read at the poll after the wait.
            break;
        }
    }
    answers
}

/// The stored token, read again (another instance may have changed it).
async fn read_token(url: Arc<str>, cx: &AsyncApp) -> Result<Arc<str>, Failure> {
    let read = cx
        .update(|cx| gitlab_token::read_fresh(url.clone(), cx))
        .await;
    let missing = |result| Failure::Failed(connection::result_line(&result, &url).text);
    match read {
        Ok(Some(token)) => Ok(token.into()),
        Ok(None) => Err(missing(TestResult::NoToken)),
        Err(error) => Err(missing(TestResult::StoreUnavailable(error))),
    }
}

/// Each project's list, [`CONCURRENT_PROJECTS`] at a time; none after a batch that hit a 429.
async fn list_projects(
    target: &Target,
    token: &Arc<str>,
    fetch: &Fetch,
    cx: &AsyncApp,
) -> Vec<(Project, Result<Vec<MergeRequest>, Failure>)> {
    let mut lists = Vec::with_capacity(target.projects.len());
    for start in (0..target.projects.len()).step_by(CONCURRENT_PROJECTS) {
        let end = (start + CONCURRENT_PROJECTS).min(target.projects.len());
        let batch = (start..end).map(|index| {
            let request = ProjectRequest {
                url: target.url.clone(),
                projects: target.projects.clone(),
                index,
                token: token.clone(),
                fetch: fetch.clone(),
            };
            cx.background_spawn(async move { request.run() })
        });
        lists.extend(join_all(batch).await);
        if merge_requests::rate_limited(&lists) {
            // The rest keep their last lists until the poll after the wait.
            break;
        }
    }
    lists
}

/// One project's list, read page by page off the UI thread.
struct ProjectRequest {
    url: Arc<str>,
    projects: Arc<[Project]>,
    index: usize,
    token: Arc<str>,
    fetch: Fetch,
}

/// Reads one merge request, off the UI thread: its discussions then diff versions, page by page,
/// then its approvals ([`Self::read`]), or its merge checks, or whether it ended.
struct ReviewRequest {
    url: Arc<str>,
    key: Key,
    token: Arc<str>,
    fetch: Fetch,
}

/// Reads one page of a merge request's list: `review_state::discussions_answer` or
/// `versions_answer`.
type PageAnswer<T> = fn(HttpOutcome, &str) -> Result<Page<T>, Failure>;

impl ReviewRequest {
    fn read(&self) -> Result<Activity, Failure> {
        let discussions = self.read_pages(
            review_state::discussions_path,
            review_state::discussions_answer,
        )?;
        let pushes = self.read_pages(review_state::versions_path, review_state::versions_answer)?;
        let approvals = self.read_approvals()?;
        Ok(Activity {
            approvers: approvals.approvers,
            approvals_left: approvals.left,
            ..Activity::new(discussions, pushes)
        })
    }

    fn read_approvals(&self) -> Result<Approvals, Failure> {
        let path = approvals::approvals_path(self.key);
        let outcome = (self.fetch)(&self.url, &path, &self.token);
        approvals::approvals_answer(outcome, &self.url)
    }

    fn read_checks(&self) -> Result<MergeChecks, Failure> {
        let path = pipelines::checks_path(self.key);
        let outcome = (self.fetch)(&self.url, &path, &self.token);
        pipelines::checks_answer(outcome, &self.url)
    }

    /// Whether it is merged or closed.
    fn read_ended(&self) -> Result<bool, Failure> {
        let path = pipelines::checks_path(self.key);
        let outcome = (self.fetch)(&self.url, &path, &self.token);
        ended::closed_answer(outcome, self.key, &self.url)
    }

    fn read_pages<T>(
        &self,
        path: fn(Key, u32) -> String,
        answer: PageAnswer<T>,
    ) -> Result<Vec<T>, Failure> {
        let (mut items, mut page, mut read) = (Vec::new(), Some(1), 0);
        while let Some(number) = page {
            let outcome = (self.fetch)(&self.url, &path(self.key, number), &self.token);
            let answer = answer(outcome, &self.url)?;
            items.extend(answer.items);
            read += 1;
            page = merge_requests::wants_page(answer.next_page, read);
        }
        Ok(items)
    }
}

impl ProjectRequest {
    fn run(self) -> (Project, Result<Vec<MergeRequest>, Failure>) {
        let list = self.read_pages();
        (self.projects[self.index].clone(), list)
    }

    fn read_pages(&self) -> Result<Vec<MergeRequest>, Failure> {
        let project = &self.projects[self.index];
        let (mut list, mut page, mut read) = (Vec::new(), Some(1), 0);
        while let Some(number) = page {
            let path = merge_requests::list_path(project.id, number);
            let outcome = (self.fetch)(&self.url, &path, &self.token);
            let answer = merge_requests::list_answer(outcome, project, &self.url)?;
            list.extend(answer.merge_requests);
            read += 1;
            page = merge_requests::wants_page(answer.next_page, read);
        }
        Ok(list)
    }
}
