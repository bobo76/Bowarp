//! Whether GitLab would merge one of the user's own merge requests, or what blocks it, as its row
//! in Mine says it after its review state, and whether it is ready, for the "Ready to merge" alert.
//! Read at every poll with its pipeline (`pipelines`): `detailed_merge_status` (GitLab 15.6+, one
//! reason at a time), `has_conflicts` and the pipeline itself, which wins over "mergeable" (a
//! project may not require it).

use std::collections::BTreeSet;

use super::merge_requests::MergeRequest;
use super::pipelines::{Pipeline, PipelineStage};
use super::review_state::ReviewState;

#[cfg(test)]
mod tests;

/// What one of the user's own merge requests answered on its merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeChecks {
    /// None: it has none, or the user may not see it.
    pub pipeline: Option<Pipeline>,
    pub status: MergeStatus,
}

/// What blocks a merge, in the order the row says it: what to fix first comes first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Blocker {
    Conflicts,
    RebaseNeeded,
    PipelineFailed,
    PipelineRunning,
    /// The project requires a passed pipeline: there is none, or it was canceled, skipped or
    /// waits for a manual job.
    PipelineMustPass,
    ChangesRequested,
    ApprovalsMissing,
    ThreadsToResolve,
    OtherMergeRequest,
    /// Any other reason, as GitLab names it.
    Other(String),
}

impl Blocker {
    fn of_pipeline(stage: PipelineStage) -> Option<Self> {
        match stage {
            PipelineStage::Failed => Some(Self::PipelineFailed),
            PipelineStage::Running => Some(Self::PipelineRunning),
            PipelineStage::Passed | PipelineStage::Other => None,
        }
    }

    fn is_pipeline(&self) -> bool {
        matches!(
            self,
            Self::PipelineFailed | Self::PipelineRunning | Self::PipelineMustPass
        )
    }

    /// Whether the pipeline, neither failed nor running `now`, contradicts this, said when it stood
    /// at `before` (none: no pipeline, or the user may not see it).
    fn is_outdated(&self, before: Option<PipelineStage>, now: Option<PipelineStage>) -> bool {
        match self {
            Self::PipelineFailed | Self::PipelineRunning => before.or(now).is_some(),
            Self::PipelineMustPass => now == Some(PipelineStage::Passed),
            _ => false,
        }
    }

    /// Whether the user can act on it, rather than wait on others.
    fn waits_on_user(&self) -> bool {
        matches!(
            self,
            Self::Conflicts
                | Self::RebaseNeeded
                | Self::PipelineFailed
                | Self::PipelineMustPass
                | Self::ThreadsToResolve
        )
    }

    /// The job that removes it; none for what the user waits on, or that nothing is offered for.
    fn job(&self) -> Option<MergeJob> {
        match self {
            Self::Conflicts | Self::RebaseNeeded => Some(MergeJob::SolveConflicts),
            Self::PipelineFailed => Some(MergeJob::FixPipeline),
            _ => None,
        }
    }

    /// The row's words, `approvals_left` being how many approvals are missing, when known.
    fn text(&self, approvals_left: Option<u64>) -> String {
        let text = match self {
            Self::Conflicts => "Conflicts",
            Self::RebaseNeeded => "Rebase needed",
            Self::PipelineFailed => "Pipeline failed",
            Self::PipelineRunning => "Pipeline running",
            Self::PipelineMustPass => "Pipeline must pass",
            Self::ChangesRequested => "Changes requested",
            Self::ApprovalsMissing => return approvals_text(approvals_left),
            Self::ThreadsToResolve => "Threads to resolve",
            Self::OtherMergeRequest => "Blocked by another merge request",
            Self::Other(_) => "Merge blocked",
        };
        text.to_owned()
    }

    /// Its words in the tooltip's list of reasons; none for one GitLab gives no usable name.
    fn reason(&self, approvals_left: Option<u64>) -> Option<String> {
        match self {
            Self::Other(status) => readable(status),
            blocker => Some(blocker.text(approvals_left).to_lowercase()),
        }
    }
}

/// How many approvals are missing; without a count when GitLab gives none (or none left, its two
/// answers not being of the same time).
fn approvals_text(left: Option<u64>) -> String {
    match left {
        None | Some(0) => "Approval missing".to_owned(),
        Some(1) => "1 approval missing".to_owned(),
        Some(count) => format!("{count} approvals missing"),
    }
}

/// A status in words ("status checks must pass"); none when it isn't made of a-z and _ alone.
fn readable(status: &str) -> Option<String> {
    let named = status.contains(|c: char| c.is_ascii_lowercase());
    let plain = status.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    (named && plain).then(|| status.replace('_', " "))
}

/// What the user can do next on one of their own merge requests, for its merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MergeJob {
    /// It conflicts with its target branch or needs a rebase.
    SolveConflicts,
    /// Its last pipeline failed.
    FixPipeline,
    /// GitLab says it can be merged.
    Merge,
}

/// GitLab's `detailed_merge_status`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    /// GitLab before 15.6 doesn't send it.
    Absent,
    /// GitLab is still working it out, as after each merge into the target branch.
    NotComputed,
    /// Merged or closed: it leaves the list.
    NotOpen,
    /// The row's Draft label says it.
    Draft,
    Mergeable,
    Blocked(Blocker),
}

impl Answer {
    /// `status` as GitLab sends it, renamed values under both names.
    fn read(status: Option<&str>) -> Self {
        let Some(status) = status else {
            return Self::Absent;
        };
        Self::Blocked(match status {
            "checking" | "unchecked" | "preparing" | "approvals_syncing" => {
                return Self::NotComputed;
            }
            "not_open" => return Self::NotOpen,
            "draft_status" => return Self::Draft,
            "mergeable" => return Self::Mergeable,
            "conflict" | "broken_status" => Blocker::Conflicts,
            "need_rebase" => Blocker::RebaseNeeded,
            "ci_still_running" => Blocker::PipelineRunning,
            "ci_must_pass" => Blocker::PipelineMustPass,
            "requested_changes" => Blocker::ChangesRequested,
            "not_approved" => Blocker::ApprovalsMissing,
            "discussions_not_resolved" => Blocker::ThreadsToResolve,
            "merge_request_blocked" | "blocked_status" => Blocker::OtherMergeRequest,
            other => Blocker::Other(other.to_owned()),
        })
    }

    fn blocker(&self) -> Option<&Blocker> {
        match self {
            Self::Blocked(blocker) => Some(blocker),
            _ => None,
        }
    }
}

/// Where a merge request's merge stands, as one poll read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeStatus {
    answer: Answer,
    /// Every known one, in the row's order.
    blockers: BTreeSet<Blocker>,
    /// Where the pipeline stands (none without one).
    stage: Option<PipelineStage>,
}

impl MergeStatus {
    /// From `detailed_merge_status` (none before GitLab 15.6), `has_conflicts` (true only once
    /// computed) and where the pipeline stands (none without one).
    pub fn new(status: Option<&str>, has_conflicts: bool, stage: Option<PipelineStage>) -> Self {
        let answer = Answer::read(status);
        if answer == Answer::NotOpen {
            return Self {
                answer,
                blockers: BTreeSet::new(),
                stage,
            };
        }
        let conflicts = has_conflicts.then_some(Blocker::Conflicts);
        let pipeline = stage.and_then(Blocker::of_pipeline);
        // The pipeline itself says more than GitLab's reason about it.
        let named = answer
            .blocker()
            .filter(|blocker| pipeline.is_none() || !blocker.is_pipeline())
            .cloned();
        let blockers = [conflicts, pipeline, named].into_iter().flatten().collect();
        Self {
            answer,
            blockers,
            stage,
        }
    }

    /// Whether `request`, whose status this is, can be merged; none when GitLab didn't say. Being a
    /// Draft, known conflicts or a failed or running pipeline say no before GitLab computed it.
    pub(super) fn ready(&self, request: &MergeRequest) -> Option<bool> {
        match self.answer {
            Answer::Absent | Answer::NotOpen => None,
            Answer::NotComputed => (request.draft || !self.blockers.is_empty()).then_some(false),
            Answer::Mergeable => Some(self.blockers.is_empty() && !request.draft),
            Answer::Draft | Answer::Blocked(_) => Some(false),
        }
    }

    /// The status the row says once this one is read after `last`: while GitLab hasn't computed it
    /// and nothing else is known to block the merge, what stays of `last`; none when nothing does.
    pub(super) fn after(self, last: Option<Self>) -> Option<Self> {
        if self.keeps_last_words() {
            return last?.without_outdated_pipeline(self.stage);
        }
        Some(self)
    }

    fn keeps_last_words(&self) -> bool {
        self.answer == Answer::NotComputed && self.blockers.is_empty()
    }

    /// This status less what it says of the pipeline that the pipeline contradicts `now`; none when
    /// that was all that blocked the merge, as whether it is ready isn't known.
    fn without_outdated_pipeline(mut self, now: Option<PipelineStage>) -> Option<Self> {
        if self.blockers.is_empty() {
            return Some(self);
        }
        let before = self.stage;
        self.blockers
            .retain(|blocker| !blocker.is_outdated(before, now));
        (!self.blockers.is_empty()).then_some(self)
    }

    /// What `request`'s row says of its merge, its review state being set; none when there is
    /// nothing to say, or the state says it already.
    pub(super) fn words(
        &self,
        request: &MergeRequest,
        approvals_left: Option<u64>,
    ) -> Option<MergeWords> {
        let Some(first) = self.blockers.first() else {
            return self.ready_words(request);
        };
        if *first == Blocker::ThreadsToResolve && says_open_threads(request.review) {
            return None;
        }
        Some(MergeWords {
            text: first.text(approvals_left),
            tooltip: self.blocked_tooltip(first, approvals_left),
            accented: first.waits_on_user(),
            jobs: self.blockers.iter().filter_map(Blocker::job).collect(),
        })
    }

    fn ready_words(&self, request: &MergeRequest) -> Option<MergeWords> {
        self.ready(request)
            .filter(|&ready| ready)
            .map(|_| MergeWords {
                text: READY.to_owned(),
                tooltip: "GitLab says it can be merged".to_owned(),
                accented: true,
                jobs: BTreeSet::from([MergeJob::Merge]),
            })
    }

    /// Every known reason, `first` being the one the row says.
    fn blocked_tooltip(&self, first: &Blocker, approvals_left: Option<u64>) -> String {
        match (&self.answer, first) {
            (Answer::Mergeable, Blocker::PipelineFailed) => {
                return "The last pipeline failed. GitLab would still merge it".to_owned();
            }
            (Answer::Mergeable, Blocker::PipelineRunning) => {
                return "The pipeline is still running. GitLab would already merge it".to_owned();
            }
            (_, Blocker::Other(status)) => {
                return readable(status).map_or_else(
                    || "GitLab gives no known reason".to_owned(),
                    |reason| format!("GitLab's reason: {reason}"),
                );
            }
            _ => {}
        }
        let reasons: Vec<String> = self
            .blockers
            .iter()
            .filter_map(|blocker| blocker.reason(approvals_left))
            .collect();
        format!("Can't be merged yet: {}", reasons.join(", "))
    }
}

/// Whether the review state's own label already says that threads are open.
fn says_open_threads(state: ReviewState) -> bool {
    matches!(
        state,
        ReviewState::ThreadsToAddress(_) | ReviewState::WaitingOnReviewers
    )
}

/// The row's words, and the alert's, for a merge request that can be merged.
pub(super) const READY: &str = "Ready to merge";

/// What a row in Mine says of the merge, after the review state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeWords {
    pub text: String,
    pub tooltip: String,
    /// Whether it waits on the user: it draws accented and sorts right after the threads to
    /// address.
    pub accented: bool,
    /// Every job known, also those the text leaves out (a failed pipeline under conflicts).
    pub jobs: BTreeSet<MergeJob>,
}
