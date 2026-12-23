//! The pipeline of one of the user's own merge requests, for the "Pipeline failed" alert: read
//! from `GET /projects/:id/merge_requests/:iid` (`head_pipeline`, which the open merge requests
//! list doesn't give; the `read_api` scope is enough) at every poll, as a pipeline ending may not
//! change `updated_at`.

use serde::Deserialize;

use super::connection::HttpOutcome;
use super::merge_requests::{self, Failure};
use super::review_state::Key;

#[cfg(test)]
mod tests;

const FAILED: &str = "failed";

/// The newest pipeline of a merge request's last commit. One retried keeps its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pipeline {
    pub id: u64,
    /// It ended failed: not passed, running, waiting, skipped or canceled.
    pub failed: bool,
}

#[derive(Deserialize)]
struct MergeRequestJson {
    /// Null without a pipeline, absent when the user may not see the project's pipelines.
    #[serde(default)]
    head_pipeline: Option<PipelineJson>,
}

#[derive(Deserialize)]
struct PipelineJson {
    id: u64,
    status: String,
}

/// The request for merge request `key` alone.
pub fn pipeline_path((project_id, iid): Key) -> String {
    format!("/api/v4/projects/{project_id}/merge_requests/{iid}")
}

/// A merge request's pipeline (none: it has none), or why it couldn't be read.
pub fn pipeline_answer(outcome: HttpOutcome, url: &str) -> Result<Option<Pipeline>, Failure> {
    let (body, _) = merge_requests::ok_answer(outcome, url)?;
    let json: MergeRequestJson =
        serde_json::from_str(&body).map_err(|_| merge_requests::not_gitlab(url))?;
    Ok(json.head_pipeline.map(|pipeline| Pipeline {
        id: pipeline.id,
        failed: pipeline.status == FAILED,
    }))
}
