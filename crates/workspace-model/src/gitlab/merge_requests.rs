//! The Merge Requests page's lists: the open merge requests of the subscribed projects, read
//! per project (`GET /projects/:id/merge_requests?state=opened`, page by page) and split
//! against the current user (`GET /user`) into "Mine" (Drafts included) and "To review"
//! (others' open merge requests, their Drafts only counted). [`Board`] keeps the last good
//! list of each project across polls, so a failed poll or project leaves the lists shown.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};

use super::approvals::Approval;
use super::connection::{self, Headers, HttpOutcome, TestResult};
use super::merge_status::{MergeChecks, MergeStatus, MergeWords};
use super::projects::Project;
use super::reminders::{Reminder, Reminders};
use super::resolved_threads::ResolvedThreads;
use super::review_state::{Activity, Key, NoteTimes, ReviewState, ReviewStates};
use super::reviewers::{self, Reviewer, ReviewerWords};
use crate::time::{SECONDS_PER_HOUR, SECONDS_PER_MINUTE};

#[cfg(test)]
mod tests;

/// Merge requests per page asked for: GitLab's maximum.
pub const PER_PAGE: usize = 100;
/// The most pages read of one project: past them the list is cut.
pub const MAX_PAGES: u32 = 20;
/// Projects asked at once in one poll.
pub const CONCURRENT_PROJECTS: usize = 4;
/// The wait after a 429 without a usable `Retry-After`.
const RATE_LIMIT_WAIT: Duration = Duration::from_secs(60);
/// The longest `Retry-After` honored: the longest "Check every" interval.
const MAX_RETRY_AFTER: u64 = CheckInterval::MAX as u64 * SECONDS_PER_MINUTE;
const SECONDS_PER_DAY: u64 = 24 * SECONDS_PER_HOUR;
/// Rows PageUp and PageDown move by.
pub const PAGE_ROWS: usize = 10;
const TOO_MANY_REQUESTS: u16 = 429;
const FORBIDDEN: u16 = 403;
const NOT_FOUND: u16 = 404;

/// One open merge request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRequest {
    pub project_id: u64,
    /// The subscribed project's path (`group/project`).
    pub project_path: String,
    pub iid: u64,
    pub title: String,
    pub web_url: String,
    /// The branch it merges from (empty when GitLab didn't send it).
    pub source_branch: String,
    /// Its branch is in another project (a fork), not on the subscribed project's `origin`.
    pub from_fork: bool,
    pub author_id: u64,
    pub author: String,
    /// The assigned reviewers, in GitLab's order (none when GitLab didn't send them).
    pub reviewers: Vec<Reviewer>,
    pub draft: bool,
    /// When it was opened, in seconds since 1970 (0 when GitLab's text didn't read).
    pub created: i64,
    /// GitLab's `updated_at` as written: a note or a push changes it.
    pub updated_at: String,
    /// [`Self::updated_at`] in seconds since 1970 (0 when it didn't read).
    pub updated: i64,
    /// Its review state, set by [`Board::sections`] (unknown until read).
    pub review: ReviewState,
    /// Who approved it, as its row says it, set by [`Board::sections`] (none until read, when
    /// nobody approved, or when its state says it).
    pub approval: Option<Arc<Approval>>,
    /// How many of the user's threads are resolved, set by [`Board::sections`] (none when its
    /// row doesn't say it).
    pub resolved_threads: Option<ResolvedThreads>,
    /// Who its reviewers are, as its row says it, set by [`Board::sections`] (none when nobody
    /// is assigned).
    pub reviewer_words: Option<Arc<ReviewerWords>>,
    /// What its row says of its merge, set by [`Board::sections`] (none until read, when there is
    /// nothing to say, or when someone else wrote it).
    pub merge: Option<Arc<MergeWords>>,
}

impl MergeRequest {
    /// Whether `user_id` is one of its assigned reviewers.
    pub fn is_reviewer(&self, user_id: u64) -> bool {
        reviewers::is_reviewer(&self.reviewers, user_id)
    }
}

#[derive(Deserialize)]
struct MergeRequestJson {
    iid: u64,
    title: String,
    web_url: String,
    #[serde(default)]
    source_branch: String,
    /// Missing on old servers: taken as the project's own.
    #[serde(default)]
    source_project_id: Option<u64>,
    author: PersonJson,
    /// Missing or null on servers without reviewers.
    #[serde(default)]
    reviewers: Option<Vec<PersonJson>>,
    #[serde(default)]
    draft: bool,
    /// The Draft flag before GitLab 14.
    #[serde(default)]
    work_in_progress: bool,
    created_at: String,
    updated_at: String,
}

#[derive(Deserialize)]
struct PersonJson {
    id: u64,
    name: String,
}

impl PersonJson {
    fn into_reviewer(self) -> Reviewer {
        Reviewer {
            id: self.id,
            name: self.name,
        }
    }
}

impl MergeRequestJson {
    fn into_request(self, project: &Project) -> MergeRequest {
        let reviewers = self.reviewers.unwrap_or_default();
        MergeRequest {
            project_id: project.id,
            project_path: project.path.clone(),
            iid: self.iid,
            title: self.title,
            web_url: self.web_url,
            source_branch: self.source_branch,
            from_fork: self.source_project_id.is_some_and(|id| id != project.id),
            author_id: self.author.id,
            author: self.author.name,
            reviewers: reviewers
                .into_iter()
                .map(PersonJson::into_reviewer)
                .collect(),
            draft: self.draft || self.work_in_progress,
            created: seconds(&self.created_at),
            updated: seconds(&self.updated_at),
            updated_at: self.updated_at,
            review: ReviewState::Unknown,
            approval: None,
            resolved_threads: None,
            reviewer_words: None,
            merge: None,
        }
    }
}

/// Whether `url` is a web page's (http or https), as GitLab's `web_url` should be: anything
/// else (a file, a share, another scheme) is never opened, whatever the server sends.
pub fn is_web_link(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// An RFC 3339 time (GitLab's) in seconds since 1970; 0 when it doesn't read.
pub fn seconds(time: &str) -> i64 {
    time.parse::<jiff::Timestamp>()
        .map_or(0, |time| time.as_second())
}

/// The request for page `page` (from 1) of `project_id`'s open merge requests.
pub fn list_path(project_id: u64, page: u32) -> String {
    format!(
        "/api/v4/projects/{project_id}/merge_requests?state=opened&per_page={PER_PAGE}&page={page}"
    )
}

/// Why a request of a poll failed, and what polling does about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// 401, or a 403 on the user: polling stops until the URL or token changes or the user
    /// refreshes.
    Rejected(String),
    /// 429: the next poll waits this long.
    RateLimited(Duration),
    /// Anything else: retried at the next interval.
    Failed(String),
}

impl Failure {
    /// The error as the banner names it.
    pub fn text(&self) -> String {
        match self {
            Self::Rejected(text) | Self::Failed(text) => text.clone(),
            Self::RateLimited(wait) => {
                format!(
                    "GitLab asks to wait {} s (too many requests)",
                    wait.as_secs()
                )
            }
        }
    }
}

/// What an outcome other than a 200 answer means; `url` is the instance (normalized).
fn failure(outcome: HttpOutcome, url: &str) -> Failure {
    if let HttpOutcome::Answer {
        status: TOO_MANY_REQUESTS,
        headers,
        ..
    } = &outcome
    {
        return Failure::RateLimited(retry_after(headers.retry_after.as_deref()));
    }
    let problem = connection::problem(outcome);
    let text = connection::result_text(&problem, url);
    match problem {
        TestResult::Rejected => Failure::Rejected(text),
        _ => Failure::Failed(text),
    }
}

/// A `Retry-After` in seconds, at most [`MAX_RETRY_AFTER`]; [`RATE_LIMIT_WAIT`] when absent
/// or a date.
pub fn retry_after(value: Option<&str>) -> Duration {
    value
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or(RATE_LIMIT_WAIT, |seconds| {
            Duration::from_secs(seconds.clamp(1, MAX_RETRY_AFTER))
        })
}

#[derive(Deserialize)]
struct UserJson {
    id: u64,
}

/// The current user's id from the answer to [`connection::USER_PATH`]: a 403 rejects the
/// token too.
pub fn user_answer(outcome: HttpOutcome, url: &str) -> Result<u64, Failure> {
    match outcome {
        HttpOutcome::Answer {
            status: 200, body, ..
        } => serde_json::from_str::<UserJson>(&body)
            .map(|user| user.id)
            .map_err(|_| not_gitlab(url)),
        HttpOutcome::Answer {
            status: FORBIDDEN, ..
        } => Err(Failure::Rejected(connection::result_text(
            &TestResult::MissingScope,
            url,
        ))),
        other => Err(failure(other, url)),
    }
}

pub(super) fn not_gitlab(url: &str) -> Failure {
    Failure::Failed(connection::result_text(&TestResult::NotGitLab, url))
}

/// One page of a project's list, and the next page's number when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListPage {
    pub merge_requests: Vec<MergeRequest>,
    pub next_page: Option<u32>,
}

/// One page of `project`'s open merge requests, or why it couldn't be read: a 403 or 404
/// fails the project alone (deleted, or no access).
pub fn list_answer(
    outcome: HttpOutcome,
    project: &Project,
    url: &str,
) -> Result<ListPage, Failure> {
    let (body, headers) = ok_answer(outcome, url)?;
    parse_page(&body, project, url).map(|merge_requests| ListPage {
        merge_requests,
        next_page: next_page(headers.next_page.as_deref()),
    })
}

/// A 200 answer's body and headers, or why a project's request failed: a 403 or 404 fails
/// that project alone (deleted, or no access).
pub(super) fn ok_answer(outcome: HttpOutcome, url: &str) -> Result<(String, Headers), Failure> {
    match outcome {
        HttpOutcome::Answer {
            status: 200,
            body,
            headers,
        } => Ok((body, headers)),
        HttpOutcome::Answer {
            status: FORBIDDEN | NOT_FOUND,
            ..
        } => Err(Failure::Failed("not found, or no access".to_owned())),
        other => Err(failure(other, url)),
    }
}

fn parse_page(body: &str, project: &Project, url: &str) -> Result<Vec<MergeRequest>, Failure> {
    let list: Vec<MergeRequestJson> = serde_json::from_str(body).map_err(|_| not_gitlab(url))?;
    Ok(list
        .into_iter()
        .map(|json| json.into_request(project))
        .collect())
}

/// `X-Next-Page` as a page number; empty (the last page) or absent is none.
pub(super) fn next_page(value: Option<&str>) -> Option<u32> {
    value.and_then(|value| value.trim().parse().ok())
}

/// Whether to ask for `next` after `pages` pages were read: never past [`MAX_PAGES`].
pub fn wants_page(next: Option<u32>, pages: u32) -> Option<u32> {
    next.filter(|_| pages < MAX_PAGES)
}

/// What one poll gave: the user, each subscribed project's list, the activity read of the
/// merge requests that changed and the merge checks of the user's own, or a failure of the poll
/// as a whole (the token, the user, the network).
pub type PollOutcome = Result<Polled, Failure>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Polled {
    pub user_id: u64,
    pub projects: Vec<(Project, Result<Vec<MergeRequest>, Failure>)>,
    /// The discussions, versions and approvals read, by merge request ([`Board::stale_reviews`]).
    pub reviews: Vec<(Key, Result<Activity, Failure>)>,
    /// The pipeline and merge status of each of the user's own merge requests
    /// ([`own_requests`]).
    pub checks: Vec<(Key, Result<MergeChecks, Failure>)>,
}

/// Whether one of `answers` (lists or merge requests read) hit a 429: nothing more is asked.
pub fn rate_limited<K, T>(answers: &[(K, Result<T, Failure>)]) -> bool {
    answers
        .iter()
        .any(|(_, answer)| matches!(answer, Err(Failure::RateLimited(_))))
}

/// The merge requests of a poll's lists `projects` to read more of: none when a list hit a 429.
fn readable(
    projects: &[(Project, Result<Vec<MergeRequest>, Failure>)],
) -> impl Iterator<Item = &MergeRequest> {
    let limited = rate_limited(projects);
    projects
        .iter()
        .filter(move |_| !limited)
        .filter_map(|(_, list)| list.as_ref().ok())
        .flatten()
}

/// The merge requests of a poll's lists that `user_id` wrote, Drafts included: their checks are
/// read at every poll, as one ending may not change `updated_at`.
pub fn own_requests(
    user_id: u64,
    projects: &[(Project, Result<Vec<MergeRequest>, Failure>)],
) -> Vec<Key> {
    readable(projects)
        .filter(|request| request.author_id == user_id)
        .map(|request| (request.project_id, request.iid))
        .collect()
}

/// The lists as the last polls left them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    user_id: Option<u64>,
    /// The last good list of each project, by id.
    lists: BTreeMap<u64, Vec<MergeRequest>>,
    /// The projects whose last list failed: (path, error).
    project_errors: Vec<(String, String)>,
    /// The last poll's failure, as a whole or a 429 on a project or a merge request.
    failure: Option<Failure>,
    reviews: ReviewStates,
    /// The merge status that the row of each of the user's own merge requests says
    /// ([`MergeStatus::after`]).
    merge_statuses: BTreeMap<Key, MergeStatus>,
}

impl Board {
    /// Take a poll's outcome; whether it was good (the lists were read: "Updated" moves on).
    pub fn apply(&mut self, outcome: PollOutcome) -> bool {
        match outcome {
            Err(failure) => {
                self.failure = Some(failure);
                false
            }
            Ok(polled) => {
                self.apply_polled(polled);
                true
            }
        }
    }

    fn apply_polled(&mut self, polled: Polled) {
        if self.user_id != Some(polled.user_id) {
            self.merge_statuses.clear();
        }
        self.user_id = Some(polled.user_id);
        self.failure = None;
        self.project_errors.clear();
        for (project, result) in polled.projects {
            match result {
                Ok(list) => {
                    self.lists.insert(project.id, list);
                }
                Err(failure) => self.project_failed(project, failure),
            }
        }
        self.apply_reviews(polled.user_id, polled.reviews);
        self.apply_checks(polled.checks);
    }

    /// Take the merge statuses read: a failed read keeps the last one, as mostly does one GitLab
    /// hasn't computed ([`MergeStatus::after`]); a 429 delays the next poll; merge requests no
    /// longer listed lose theirs.
    fn apply_checks(&mut self, read: Vec<(Key, Result<MergeChecks, Failure>)>) {
        for (key, checks) in read {
            match checks {
                Ok(checks) => {
                    let last = self.merge_statuses.remove(&key);
                    let status = checks.status.after(last);
                    self.merge_statuses
                        .extend(status.map(|status| (key, status)));
                }
                Err(limited @ Failure::RateLimited(_)) => {
                    self.failure.get_or_insert(limited);
                }
                Err(_) => {}
            }
        }
        let lists = &self.lists;
        self.merge_statuses
            .retain(|&key, _| find(lists, key).is_some());
    }

    /// Take the activities read: a 429 delays the next poll; merge requests no longer listed
    /// lose their states.
    fn apply_reviews(&mut self, user_id: u64, read: Vec<(Key, Result<Activity, Failure>)>) {
        let lists = &self.lists;
        let limited = self.reviews.apply(user_id, read, |key| find(lists, key));
        if let Some(limited) = limited {
            self.failure.get_or_insert(limited);
        }
        self.reviews.retain(|key| find(lists, key).is_some());
    }

    /// The merge requests among `projects` (a poll's lists) whose activity to read for
    /// `user_id` ([`ReviewStates::needs_reading`]); none when a list hit a 429.
    pub fn stale_reviews(
        &self,
        user_id: u64,
        projects: &[(Project, Result<Vec<MergeRequest>, Failure>)],
    ) -> Vec<Key> {
        readable(projects)
            .filter(|request| self.reviews.needs_reading(request, user_id))
            .map(|request| (request.project_id, request.iid))
            .collect()
    }

    /// Read every merge request again at the next poll ([`ReviewStates::read_all_again`]).
    pub fn read_all_again(&mut self) {
        self.reviews.read_all_again();
    }

    /// A project's list failed: its last list stays, it is named; a 429 delays the next poll.
    fn project_failed(&mut self, project: Project, failure: Failure) {
        self.project_errors.push((project.path, failure.text()));
        if let Failure::RateLimited(_) = failure {
            self.failure = Some(failure);
        }
    }

    /// Drop the lists of projects no longer subscribed.
    pub fn retain_projects(&mut self, ids: &[u64]) {
        self.lists.retain(|id, _| ids.contains(id));
        self.reviews
            .retain(|(project_id, _)| ids.contains(&project_id));
        self.merge_statuses
            .retain(|(project_id, _), _| ids.contains(project_id));
    }

    /// The newest notes of merge request `key` as last read ([`ReviewStates::note_times`]).
    pub fn note_times(&self, key: Key) -> Option<NoteTimes> {
        self.reviews.note_times(key)
    }

    /// The reminders as last read for `user_id` ([`ReviewStates::reminders`]).
    pub fn reminders(&self, user_id: u64) -> Reminders {
        self.reviews.reminders(user_id)
    }

    /// Merge request `key`'s reminder as last read.
    pub fn reminder(&self, key: Key) -> Option<&Reminder> {
        self.reviews.reminder(key)
    }

    /// The user the lists were read for; none before a good poll.
    pub fn user_id(&self) -> Option<u64> {
        self.user_id
    }

    /// Whether any poll was good: the lists can show.
    pub fn listed(&self) -> bool {
        self.user_id.is_some()
    }

    pub fn failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }

    /// Whether polling stopped (the token was rejected) until a change or a refresh.
    pub fn stopped(&self) -> bool {
        matches!(self.failure, Some(Failure::Rejected(_)))
    }

    /// When to poll next, polling every `interval`: none once stopped.
    pub fn next_delay(&self, interval: Duration) -> Option<Duration> {
        match &self.failure {
            Some(Failure::Rejected(_)) => None,
            Some(Failure::RateLimited(wait)) => Some(*wait),
            _ => Some(interval),
        }
    }

    /// The banner's lines, if any; `updated` is the last good poll's local time (`HH:MM`).
    pub fn banner(&self, updated: Option<&str>) -> Vec<String> {
        let mut lines: Vec<String> = self
            .failure
            .iter()
            .map(|failure| failure_line(failure, updated))
            .collect();
        lines.extend(
            self.project_errors
                .iter()
                .map(|(path, error)| format!("Couldn't list {path}: {error}")),
        );
        lines
    }

    /// The lists split and sorted for the page, To review in `review_order`.
    pub fn sections(&self, review_order: ReviewOrder) -> Sections {
        let Some(user_id) = self.user_id else {
            return Sections::default();
        };
        let mut sections = Sections::default();
        for request in self.lists.values().flatten() {
            let mut request = request.clone();
            let key = (request.project_id, request.iid);
            request.review = self.reviews.state(key);
            request.approval = self.reviews.approval(key);
            request.resolved_threads = self.reviews.resolved_threads(key);
            request.reviewer_words =
                reviewers::reviewer_words(&request.reviewers, user_id).map(Arc::new);
            request.merge = self.merge_words(&request).map(Arc::new);
            sections.add(request, user_id);
        }
        group_by_project(&mut sections.mine, Urgency::by_state);
        group_by_project(&mut sections.to_review, |request| {
            review_order.urgency(request, user_id)
        });
        sections
    }

    /// What `request`'s row says of its merge, its review state being set.
    fn merge_words(&self, request: &MergeRequest) -> Option<MergeWords> {
        let key = (request.project_id, request.iid);
        let status = self.merge_statuses.get(&key)?;
        status.words(request, self.reviews.approvals_left(key))
    }
}

/// The merge request `key` in `lists`.
fn find(lists: &BTreeMap<u64, Vec<MergeRequest>>, (project_id, iid): Key) -> Option<&MergeRequest> {
    lists
        .get(&project_id)?
        .iter()
        .find(|request| request.iid == iid)
}

fn failure_line(failure: &Failure, updated: Option<&str>) -> String {
    let mut line = match failure {
        Failure::Rejected(text) => {
            format!("{text}. Checking stopped: change the token, or Retry.")
        }
        other => format!("Couldn't refresh: {}.", other.text()),
    };
    if let Some(time) = updated {
        line.push_str(&format!(" Last updated {time}."));
    }
    line
}

/// The order of To review ("List merge requests I review first").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReviewOrder {
    /// By state, then the longest waiting.
    #[default]
    ByState,
    /// Those the user is a reviewer of, and the projects holding one, before the others.
    MyReviewsFirst,
}

impl ReviewOrder {
    fn urgency(self, request: &MergeRequest, user_id: u64) -> Urgency {
        Urgency {
            after_my_reviews: self == Self::MyReviewsFirst && !request.is_reviewer(user_id),
            ..Urgency::by_state(request)
        }
    }
}

/// The sort key of a merge request, or of a project: the least comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Urgency {
    after_my_reviews: bool,
    /// [`state_rank`].
    state_rank: u8,
}

impl Urgency {
    fn by_state(request: &MergeRequest) -> Self {
        Self {
            after_my_reviews: false,
            state_rank: state_rank(request),
        }
    }

    /// The least of each part, which may come from two merge requests: a project holding one
    /// the user reviews still counts its most urgent one.
    fn most_urgent_parts(self, other: Self) -> Self {
        Self {
            after_my_reviews: self.after_my_reviews.min(other.after_my_reviews),
            state_rank: self.state_rank.min(other.state_rank),
        }
    }
}

/// The threads to address first, then a merge waiting on the user (Mine only), then the other
/// states in the order of [`ReviewState::rank`].
fn state_rank(request: &MergeRequest) -> u8 {
    const THREADS: u8 = 0;
    const MERGE: u8 = 1;
    if matches!(request.review, ReviewState::ThreadsToAddress(_)) {
        return THREADS;
    }
    if request.merge.as_ref().is_some_and(|merge| merge.accented) {
        return MERGE;
    }
    MERGE + request.review.rank()
}

/// Each project's merge requests together, by `urgency` then the longest waiting; the projects
/// by their own ([`project_urgency`]), then by path.
fn group_by_project(requests: &mut [MergeRequest], urgency: impl Fn(&MergeRequest) -> Urgency) {
    let projects = project_urgency(requests, &urgency);
    let project_rank = |request: &MergeRequest| projects[&request.project_id];
    requests.sort_by(|a, b| {
        project_rank(a)
            .cmp(&project_rank(b))
            .then_with(|| a.project_path.cmp(&b.project_path))
            .then_with(|| a.project_id.cmp(&b.project_id))
            .then_with(|| urgency(a).cmp(&urgency(b)))
            .then_with(|| longest_waiting_first(a, b))
    });
}

/// Each project's urgency among `requests`.
fn project_urgency(
    requests: &[MergeRequest],
    urgency: impl Fn(&MergeRequest) -> Urgency,
) -> BTreeMap<u64, Urgency> {
    let mut projects = BTreeMap::new();
    for request in requests {
        let own = urgency(request);
        projects
            .entry(request.project_id)
            .and_modify(|best: &mut Urgency| *best = best.most_urgent_parts(own))
            .or_insert(own);
    }
    projects
}

/// The project groups of a section's merge requests (grouped by [`Board::sections`]), in
/// list order: one slice per project.
pub fn project_groups(requests: &[MergeRequest]) -> impl Iterator<Item = &[MergeRequest]> {
    requests.chunk_by(|a, b| a.project_id == b.project_id)
}

/// How many project groups start at or before `index` in a section's merge requests: the
/// group headers drawn above its row.
pub fn groups_through(requests: &[MergeRequest], index: usize) -> usize {
    let starts = requests
        .windows(2)
        .take(index)
        .filter(|pair| pair[0].project_id != pair[1].project_id)
        .count();
    usize::from(!requests.is_empty()) + starts
}

/// The least recently updated first (waiting longest), then by project and !iid.
fn longest_waiting_first(a: &MergeRequest, b: &MergeRequest) -> Ordering {
    a.updated
        .cmp(&b.updated)
        .then_with(|| a.project_path.cmp(&b.project_path))
        .then_with(|| a.iid.cmp(&b.iid))
}

/// "Mine" and "To review", each grouped by project and sorted, and the count of others'
/// Drafts hidden.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sections {
    pub mine: Vec<MergeRequest>,
    pub to_review: Vec<MergeRequest>,
    pub hidden_drafts: usize,
}

impl Sections {
    fn add(&mut self, request: MergeRequest, user_id: u64) {
        if request.author_id == user_id {
            self.mine.push(request);
        } else if request.draft {
            self.hidden_drafts += 1;
        } else {
            self.to_review.push(request);
        }
    }

    /// The merge requests in list order: Mine, then To review.
    pub fn requests(&self) -> impl Iterator<Item = &MergeRequest> {
        self.mine.iter().chain(&self.to_review)
    }

    pub fn len(&self) -> usize {
        self.mine.len() + self.to_review.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The merge request at `index` in list order.
    pub fn get(&self, index: usize) -> Option<&MergeRequest> {
        self.requests().nth(index)
    }

    /// Where the merge request `(project_id, iid)` is in list order.
    pub fn position(&self, key: (u64, u64)) -> Option<usize> {
        self.requests()
            .position(|request| (request.project_id, request.iid) == key)
    }
}

/// A key moving the selection through the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

/// The selection after `step` from `current` in a list of `count` merge requests: the
/// first key with nothing selected selects the first (Up and End: the last).
pub fn step(current: Option<usize>, step: Move, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let next = match (current, step) {
        (_, Move::Home) => 0,
        (_, Move::End) | (None, Move::Up) => last,
        (None, _) => 0,
        (Some(at), Move::Up) => at.saturating_sub(1),
        (Some(at), Move::Down) => at + 1,
        (Some(at), Move::PageUp) => at.saturating_sub(PAGE_ROWS),
        (Some(at), Move::PageDown) => at + PAGE_ROWS,
    };
    Some(next.min(last))
}

/// The row's age: since the last update, as the rows are sorted ("updated 3 d").
pub fn updated_age(request: &MergeRequest, now: i64) -> String {
    format!("updated {}", age(request.updated, now))
}

/// The age's tooltip: when the merge request was created and last updated (UTC).
pub fn dates_tooltip(request: &MergeRequest) -> String {
    format!(
        "Created {} · Updated {}",
        utc_minute(request.created),
        utc_minute(request.updated)
    )
}

/// `seconds` since 1970 as "2026-12-01 10:00 UTC"; 0 (a time that didn't read) as "unknown".
fn utc_minute(seconds: i64) -> String {
    if seconds == 0 {
        return "unknown".to_string();
    }
    jiff::Timestamp::from_second(seconds).map_or_else(
        |_| "unknown".to_string(),
        |time| time.strftime("%Y-%m-%d %H:%M UTC").to_string(),
    )
}

/// A coarse age ("5 min", "3 h", "2 d") of a time `then` at `now` (seconds since 1970).
pub fn age(then: i64, now: i64) -> String {
    let elapsed = u64::try_from(now.saturating_sub(then)).unwrap_or(0);
    if elapsed < SECONDS_PER_HOUR {
        return format!("{} min", (elapsed / SECONDS_PER_MINUTE).max(1));
    }
    if elapsed < SECONDS_PER_DAY {
        return format!("{} h", elapsed / SECONDS_PER_HOUR);
    }
    format!("{} d", elapsed / SECONDS_PER_DAY)
}

/// The "Check every" setting: minutes between polls, 1 to 60, 5 by default. A value outside
/// is clamped when read (rounded to a whole minute), one of the wrong type gives the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct CheckInterval(u32);

impl CheckInterval {
    pub const MIN: u32 = 1;
    pub const MAX: u32 = 60;
    pub const DEFAULT: u32 = 5;

    /// `minutes` rounded and clamped to the range; not a number gives the default.
    pub fn new(minutes: f64) -> Self {
        if minutes.is_nan() {
            return Self::default();
        }
        let clamped = minutes
            .round()
            .clamp(f64::from(Self::MIN), f64::from(Self::MAX));
        // A whole number within 1..=60: the cast is exact.
        Self(clamped as u32)
    }

    pub fn minutes(self) -> u32 {
        self.0
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs(u64::from(self.0) * SECONDS_PER_MINUTE)
    }
}

impl Default for CheckInterval {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl<'de> Deserialize<'de> for CheckInterval {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f64::deserialize(deserializer).map(Self::new)
    }
}
