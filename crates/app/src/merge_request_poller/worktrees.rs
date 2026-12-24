//! Which worktrees the app made for merge requests can go: once a merge request left its project's
//! list, GitLab is asked for it alone, and only "merged" or "closed" counts
//! (`workspace_model::gitlab::closed_worktrees`). The answer is kept in `merge_requests.json`;
//! without one, it is asked again [`ASK_AGAIN`] later. Nothing is asked while no worktree is
//! recorded. The workspace removes them (`worktree_removal`).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, AsyncApp};
use workspace_model::gitlab::closed_worktrees;
use workspace_model::gitlab::merge_requests::{self, Failure, Polled};
use workspace_model::gitlab::review_state::Key;
use workspace_model::gitlab::seen::WorktreeRecord;

use super::{
    MergeRequestPoller, ReviewRequest, SeenCheck, Target, change_seen_on, poller_mut,
    read_requests, read_token,
};
use crate::gitlab_connection::Fetch;

#[cfg(test)]
mod tests;

/// How long after an answer other than merged or closed (an error too) a merge request is asked for
/// again: one deleted, or that the user lost access to, answers so for ever.
pub(super) const ASK_AGAIN: Duration = Duration::from_secs(60 * 60);

/// The worktrees recorded for the GitLab at `url` whose merge request is merged or closed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClosedWorktrees {
    pub url: Arc<str>,
    pub records: Vec<WorktreeRecord>,
}

/// The worktrees whose merge request ended by the last poll that found any, with how many polls
/// did.
pub fn closed_worktrees(cx: &App) -> (u64, Arc<ClosedWorktrees>) {
    cx.try_global::<MergeRequestPoller>()
        .map(|poller| (poller.closed_polls, poller.closed_worktrees.clone()))
        .unwrap_or_default()
}

/// Worktrees of ended merge requests as a poll would leave them (tests of their removal).
#[cfg(test)]
pub fn inject_closed_worktrees(url: &str, records: Vec<WorktreeRecord>, cx: &mut App) {
    poller_mut(cx).record_closed_worktrees(url.into(), records);
}

impl MergeRequestPoller {
    /// A poll's worktrees to remove, if any, for the workspace's observer.
    pub(super) fn record_closed_worktrees(&mut self, url: Arc<str>, records: Vec<WorktreeRecord>) {
        if records.is_empty() {
            return;
        }
        self.closed_worktrees = Arc::new(ClosedWorktrees { url, records });
        self.closed_polls += 1;
    }
}

/// Find the recorded worktrees whose merge request ended, by good poll `polled` of `target` and the
/// state `seen` it left.
pub(super) async fn find_closed(
    target: &Target,
    polled: &Polled,
    seen: &SeenCheck,
    fetch: &Fetch,
    cx: &AsyncApp,
) -> Vec<WorktreeRecord> {
    let Some(snapshot) = &seen.snapshot else {
        return Vec::new();
    };
    let recorded = snapshot.state.worktrees(&target.url);
    let mut left = closed_worktrees::left_their_list(recorded, polled);
    let unknown = left.iter().filter(|record| !record.closed);
    let unknown: BTreeSet<Key> = unknown.map(WorktreeRecord::key).collect();
    let ended = if any_rate_limited(polled) {
        BTreeSet::new()
    } else {
        ask_ended(target, unknown, fetch, cx).await
    };
    left.retain(|record| record.closed || ended.contains(&record.key()));
    if !ended.is_empty() {
        let url = target.url.clone();
        let marked =
            cx.update(|cx| change_seen_on(url, cx, move |seen, url| seen.mark_closed(url, &ended)));
        marked.await;
    }
    left
}

fn any_rate_limited(polled: &Polled) -> bool {
    merge_requests::rate_limited(&polled.projects)
        || merge_requests::rate_limited(&polled.reviews)
        || merge_requests::rate_limited(&polled.checks)
}

/// Those of merge requests `keys` that GitLab says are merged or closed, asked for when due.
async fn ask_ended(
    target: &Target,
    keys: BTreeSet<Key>,
    fetch: &Fetch,
    cx: &AsyncApp,
) -> BTreeSet<Key> {
    let due = cx.update(|cx| due(keys, cx));
    if due.is_empty() {
        return BTreeSet::new();
    }
    let Ok(token) = read_token(target.url.clone(), cx).await else {
        return BTreeSet::new();
    };
    let answers = read_requests(target, &token, due, fetch, ReviewRequest::read_ended, cx).await;
    cx.update(|cx| ask_later(&answers, cx));
    let ended = answers.into_iter().filter(|(_, ended)| *ended == Ok(true));
    ended.map(|(key, _)| key).collect()
}

/// Those of `keys` not asked for in the last [`ASK_AGAIN`].
fn due(keys: BTreeSet<Key>, cx: &App) -> Vec<Key> {
    let now = cx.background_executor().now();
    let waits = |key: &Key| {
        let poller = cx.try_global::<MergeRequestPoller>();
        let asked = poller.and_then(|poller| poller.ended_asked.get(key));
        asked.is_some_and(|asked| now.saturating_duration_since(*asked) < ASK_AGAIN)
    };
    keys.into_iter().filter(|key| !waits(key)).collect()
}

/// Remember when the merge requests of `answers` that aren't known to have ended were asked for.
fn ask_later(answers: &[(Key, Result<bool, Failure>)], cx: &mut App) {
    let now = cx.background_executor().now();
    let not_ended = answers.iter().filter(|(_, ended)| *ended != Ok(true));
    let asked: Vec<_> = not_ended.map(|&(key, _)| (key, now)).collect();
    if !asked.is_empty() {
        poller_mut(cx).ended_asked.extend(asked);
    }
}
