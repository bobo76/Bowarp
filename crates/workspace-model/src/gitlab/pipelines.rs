//! What one of the user's own merge requests says of its pipeline and its merge, for the "Pipeline
//! failed" and "Ready to merge" alerts and its row (`merge_status`): read from
//! `GET /projects/:id/merge_requests/:iid` (`head_pipeline`, which the open merge requests list
//! doesn't give; the `read_api` scope is enough) at every poll, as a pipeline ending may not
//! change `updated_at`.

use serde::Deserialize;

use super::connection::HttpOutcome;
use super::merge_requests::{self, Failure};
use super::merge_status::{MergeChecks, MergeStatus};
use super::review_state::Key;

#[cfg(test)]
mod tests;

/// The newest pipeline of a merge request's last commit. One retried keeps its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pipeline {
    pub id: u64,
    pub stage: PipelineStage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipelineStage {
    Failed,
    /// Running, or about to.
    Running,
    Passed,
    /// Skipped, canceled, or waiting for a manual job or its schedule.
    Other,
}

impl PipelineStage {
    /// GitLab's pipeline `status`.
    fn read(status: &str) -> Self {
        match status {
            "failed" => Self::Failed,
            "success" => Self::Passed,
            "created"
            | "waiting_for_resource"
            | "preparing"
            | "waiting_for_callback"
            | "pending"
            | "running"
            | "canceling" => Self::Running,
            _ => Self::Other,
        }
    }
}

#[derive(Deserialize)]
struct MergeRequestJson {
    /// Null without a pipeline, absent when the user may not see the project's pipelines.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    head_pipeline: Option<PipelineJson>,
    /// Absent before GitLab 15.6.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    detailed_merge_status: Option<String>,
    /// False too while GitLab hasn't checked.
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    has_conflicts: bool,
}

#[derive(Deserialize)]
struct PipelineJson {
    id: u64,
    #[serde(default, deserialize_with = "crate::settings::lenient")]
    status: String,
}

impl PipelineJson {
    fn into_pipeline(self) -> Pipeline {
        Pipeline {
            id: self.id,
            stage: PipelineStage::read(&self.status),
        }
    }
}

/// The request for merge request `key` alone.
pub fn checks_path((project_id, iid): Key) -> String {
    format!("/api/v4/projects/{project_id}/merge_requests/{iid}")
}

/// A merge request's pipeline and merge status, or why they couldn't be read.
pub fn checks_answer(outcome: HttpOutcome, url: &str) -> Result<MergeChecks, Failure> {
    let (body, _) = merge_requests::ok_answer(outcome, url)?;
    let json: MergeRequestJson =
        serde_json::from_str(&body).map_err(|_| merge_requests::not_gitlab(url))?;
    let pipeline = json.head_pipeline.map(PipelineJson::into_pipeline);
    let status = MergeStatus::new(
        json.detailed_merge_status.as_deref(),
        json.has_conflicts,
        pipeline.map(|pipeline| pipeline.stage),
    );
    Ok(MergeChecks { pipeline, status })
}
