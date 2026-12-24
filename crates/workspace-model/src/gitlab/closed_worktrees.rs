//! Which of the git worktrees the app made ([`WorktreeRecord`]) are of a merge request merged or
//! closed: one that left its project's list, once GitLab's answer for that merge request says so.
//! Leaving the list alone proves nothing (unsubscribed, no access, a list cut short).

use serde::Deserialize;

use super::connection::HttpOutcome;
use super::merge_requests::{self, Failure, Polled};
use super::review_state::Key;
use super::seen::WorktreeRecord;

#[cfg(test)]
mod tests;

/// GitLab's `state` of a merge request that ended.
const ENDED: [&str; 2] = ["merged", "closed"];

#[derive(Deserialize)]
struct StateJson {
    project_id: u64,
    iid: u64,
    state: String,
}

/// Those of `records` whose project's list was read by `polled` without error and doesn't hold
/// their merge request.
pub fn left_their_list(records: &[WorktreeRecord], polled: &Polled) -> Vec<WorktreeRecord> {
    let left = |record: &&WorktreeRecord| {
        polled.projects.iter().any(|(project, list)| {
            let list = list.as_ref().ok();
            project.id == record.project_id
                && list.is_some_and(|list| list.iter().all(|request| request.iid != record.iid))
        })
    };
    records.iter().filter(left).cloned().collect()
}

/// Whether merge request `key` is merged or closed, from the answer to its own request
/// ([`super::pipelines::checks_path`]); an answer about another one is an error.
pub fn closed_answer(outcome: HttpOutcome, key: Key, url: &str) -> Result<bool, Failure> {
    let (body, _) = merge_requests::ok_answer(outcome, url)?;
    let answer: Option<StateJson> = serde_json::from_str(&body).ok();
    let answer = answer
        .filter(|answer| (answer.project_id, answer.iid) == key)
        .ok_or_else(|| merge_requests::not_gitlab(url))?;
    Ok(ENDED.contains(&answer.state.as_str()))
}
