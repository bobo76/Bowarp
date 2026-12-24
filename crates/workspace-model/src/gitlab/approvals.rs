//! Who approved a merge request, as its row on the Merge Requests page says it: read from
//! `GET /projects/:id/merge_requests/:iid/approvals` (`approved_by`, one answer, not paged)
//! with its discussions and versions (`review_state`), so only when its `updated_at` changed:
//! an approval adds a system note, and a note touches the merge request. With them comes how many
//! approvals are still missing, for what blocks the merge (`merge_status`).

use serde::Deserialize;

use super::connection::HttpOutcome;
use super::merge_requests::{self, Failure};
use super::review_state::{Key, ReviewState};

#[cfg(test)]
mod tests;

const FORBIDDEN: u16 = 403;
const NOT_FOUND: u16 = 404;
/// How the user is named among the approvers and the reviewers.
pub(super) const YOU: &str = "you";

/// GitLab's system notes when someone approves a merge request, or withdraws their approval.
const APPROVED: &str = "approved this merge request";
const UNAPPROVED: &str = "unapproved this merge request";

/// What a merge request's approvals answer says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Approvals {
    pub approvers: Vec<Approver>,
    /// How many are still missing; none when GitLab doesn't say (Community Edition).
    pub left: Option<u64>,
}

/// Someone who approved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Approver {
    pub id: u64,
    /// Their name, or their username when it is empty.
    pub name: String,
    pub username: String,
    /// When (seconds since 1970); none when GitLab doesn't say (older versions).
    pub approved_at: Option<i64>,
}

/// A system note saying that `user_id` approved, or withdrew their approval.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApprovalNote {
    pub user_id: u64,
    pub username: String,
    pub created: i64,
    pub approved: bool,
}

impl ApprovalNote {
    /// The approval note in a system note's `body`; none when it says something else. The whole
    /// text must match: one phrase holds the other.
    pub(super) fn read(body: &str, user_id: u64, username: &str, created: i64) -> Option<Self> {
        let approved = match body.trim() {
            APPROVED => true,
            UNAPPROVED => false,
            _ => return None,
        };
        Some(Self {
            user_id,
            username: username.to_owned(),
            created,
            approved,
        })
    }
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
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    approvals_left: Option<u64>,
}

#[derive(Deserialize)]
struct ApprovedByJson {
    user: UserJson,
    #[serde(default)]
    approved_at: Option<String>,
}

#[derive(Deserialize)]
struct UserJson {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    username: String,
}

impl ApprovedByJson {
    /// The user's name, or their username when the name is empty; no time for one that
    /// can't be read.
    fn into_approver(self) -> Approver {
        let name = Some(self.user.name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.user.username.clone());
        let approved_at = self.approved_at.as_deref().map(merge_requests::seconds);
        Approver {
            id: self.user.id,
            name,
            username: self.user.username,
            approved_at: approved_at.filter(|&at| at > 0),
        }
    }
}

/// The request for merge request `key`'s approvals.
pub fn approvals_path((project_id, iid): Key) -> String {
    format!("/api/v4/projects/{project_id}/merge_requests/{iid}/approvals")
}

/// A merge request's approvals, or why they couldn't be read. A 403 or 404 reads as nobody (an
/// instance or project without approvals), so its review state is still read.
pub fn approvals_answer(outcome: HttpOutcome, url: &str) -> Result<Approvals, Failure> {
    if let HttpOutcome::Answer {
        status: FORBIDDEN | NOT_FOUND,
        ..
    } = outcome
    {
        return Ok(Approvals::default());
    }
    let (body, _) = merge_requests::ok_answer(outcome, url)?;
    let json: ApprovalsJson =
        serde_json::from_str(&body).map_err(|_| merge_requests::not_gitlab(url))?;
    let approvers = json.approved_by.into_iter();
    Ok(Approvals {
        approvers: approvers.map(ApprovedByJson::into_approver).collect(),
        left: json.approvals_left,
    })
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

/// Whether a row in `state` says who approved: not when that is the user alone and the state
/// says it already.
pub(super) fn shown_in(state: ReviewState, approvers: &[Approver], user_id: u64) -> bool {
    state != ReviewState::ApprovedByYou || approvers.iter().any(|approver| approver.id != user_id)
}

/// "a", "a and b", "a, b and c".
pub(super) fn name_list(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}
