//! Who approved a merge request, as its row on the Merge Requests page says it: read from
//! `GET /projects/:id/merge_requests/:iid/approvals` (`approved_by`, one answer, not paged)
//! with its discussions and versions (`review_state`), so only when its `updated_at` changed:
//! an approval adds a system note, and a note touches the merge request.

use serde::Deserialize;

use super::connection::HttpOutcome;
use super::merge_requests::{self, Failure};
use super::review_state::Key;

#[cfg(test)]
mod tests;

const FORBIDDEN: u16 = 403;
const NOT_FOUND: u16 = 404;
/// How the user is named among the approvers and the reviewers.
pub(super) const YOU: &str = "you";

/// Someone who approved: their id and name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approver {
    pub id: u64,
    pub name: String,
}

/// A row's approval words ("Approved by you and 2") and its tooltip naming everyone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub text: String,
    pub tooltip: String,
}

#[derive(Deserialize)]
struct ApprovalsJson {
    #[serde(default)]
    approved_by: Vec<ApprovedByJson>,
}

#[derive(Deserialize)]
struct ApprovedByJson {
    user: UserJson,
}

#[derive(Deserialize)]
struct UserJson {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    username: String,
}

impl UserJson {
    /// The user's name, or their username when the name is empty.
    fn into_approver(self) -> Approver {
        let name = Some(self.name)
            .filter(|name| !name.is_empty())
            .unwrap_or(self.username);
        Approver { id: self.id, name }
    }
}

/// The request for merge request `key`'s approvals.
pub fn approvals_path((project_id, iid): Key) -> String {
    format!("/api/v4/projects/{project_id}/merge_requests/{iid}/approvals")
}

/// Who approved a merge request, or why it couldn't be read. A 403 or 404 reads as nobody (an
/// instance or project without approvals), so its review state is still read.
pub fn approvals_answer(outcome: HttpOutcome, url: &str) -> Result<Vec<Approver>, Failure> {
    if let HttpOutcome::Answer {
        status: FORBIDDEN | NOT_FOUND,
        ..
    } = outcome
    {
        return Ok(Vec::new());
    }
    let (body, _) = merge_requests::ok_answer(outcome, url)?;
    let json: ApprovalsJson =
        serde_json::from_str(&body).map_err(|_| merge_requests::not_gitlab(url))?;
    let approvers = json
        .approved_by
        .into_iter()
        .map(|by| by.user.into_approver());
    Ok(approvers.collect())
}

/// What a row says of `approvers` for `user_id`: "Approved by you", "Approved by 2" or
/// "Approved by you and 2", with a tooltip naming them (the user first, as "you"); none when
/// nobody approved.
pub fn approval_text(approvers: &[Approver], user_id: u64) -> Option<Approval> {
    let user_approved = approvers.iter().any(|approver| approver.id == user_id);
    let others: Vec<&str> = approvers
        .iter()
        .filter(|approver| approver.id != user_id)
        .map(|approver| approver.name.as_str())
        .collect();
    let who = match (user_approved, others.len()) {
        (false, 0) => return None,
        (true, 0) => YOU.to_owned(),
        (false, count) => count.to_string(),
        (true, count) => format!("{YOU} and {count}"),
    };
    let names: Vec<&str> = user_approved
        .then_some(YOU)
        .into_iter()
        .chain(others)
        .collect();
    Some(Approval {
        text: format!("Approved by {who}"),
        tooltip: format!("Approved by {}", name_list(&names)),
    })
}

/// "a", "a and b", "a, b and c".
pub(super) fn name_list(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}
