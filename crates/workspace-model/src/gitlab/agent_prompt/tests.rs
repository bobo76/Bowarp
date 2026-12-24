use std::sync::Arc;

use super::*;
use crate::agents::{CLAUDE, COPILOT};
use crate::gitlab::merge_status::MergeWords;
use crate::settings::Settings;

fn request() -> MergeRequest {
    MergeRequest {
        project_id: 3,
        project_path: "group/app".to_owned(),
        iid: 112,
        title: "Fix the login".to_owned(),
        web_url: "https://gitlab.example.com/group/app/-/merge_requests/112".to_owned(),
        source_branch: "fix-login".to_owned(),
        from_fork: false,
        author_id: 2,
        author: "Bob".to_owned(),
        reviewers: Vec::new(),
        draft: false,
        created: 0,
        updated_at: String::new(),
        updated: 0,
        review: ReviewState::WaitingForReview,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
        merge: None,
    }
}

/// The slots of a merge request in `review`, listed in Mine (`mine`) or To review.
fn slots(mine: bool, review: ReviewState, jobs: &[MergeJob]) -> Vec<PromptSlot> {
    PromptSlot::of(mine, &request_with(review, jobs)).collect()
}

fn request_with(review: ReviewState, jobs: &[MergeJob]) -> MergeRequest {
    let merge = MergeWords {
        text: String::new(),
        tooltip: String::new(),
        accented: true,
        jobs: jobs.iter().copied().collect(),
    };
    MergeRequest {
        review,
        merge: Some(Arc::new(merge)),
        ..request()
    }
}

#[test]
fn each_review_state_waiting_on_the_user_has_a_slot_by_section() {
    for (mine, state, slot) in [
        (
            true,
            ReviewState::ThreadsToAddress(2),
            PromptSlot::MineThreads,
        ),
        (
            false,
            ReviewState::WaitingForReview,
            PromptSlot::ReviewWaiting,
        ),
        (false, ReviewState::ToRecheck, PromptSlot::ReviewRecheck),
        (
            false,
            ReviewState::ReviewedByOthers,
            PromptSlot::ReviewOthers,
        ),
    ] {
        assert_eq!(slots(mine, state, &[]), [slot]);
        assert_eq!(slots(!mine, state, &[]), [], "the other section");
    }
    for passive in [
        ReviewState::WaitingOnReviewers,
        ReviewState::WaitingOnAuthor,
        ReviewState::ApprovedByYou,
        ReviewState::NoOpenThreads,
        ReviewState::Unknown,
    ] {
        assert_eq!(slots(true, passive, &[]), []);
        assert_eq!(slots(false, passive, &[]), []);
    }
}

#[test]
fn every_slot_that_applies_in_mine_comes_in_the_settings_order() {
    let waiting = ReviewState::WaitingForReview;
    for (job, slot) in [
        (MergeJob::SolveConflicts, PromptSlot::MineConflicts),
        (MergeJob::FixPipeline, PromptSlot::MinePipeline),
        (MergeJob::Merge, PromptSlot::MineReady),
    ] {
        assert_eq!(slots(true, waiting, &[job]), [slot]);
    }
    let jobs = [MergeJob::FixPipeline, MergeJob::SolveConflicts];
    assert_eq!(
        slots(true, ReviewState::ThreadsToAddress(1), &jobs),
        [
            PromptSlot::MineThreads,
            PromptSlot::MineConflicts,
            PromptSlot::MinePipeline
        ]
    );
    assert_eq!(slots(false, waiting, &jobs), [PromptSlot::ReviewWaiting]);
    let unknown = slots(true, ReviewState::Unknown, &[MergeJob::FixPipeline]);
    assert_eq!(unknown, [PromptSlot::MinePipeline], "review not read");
}

#[test]
fn the_same_prompt_set_for_several_slots_that_apply_comes_once_at_its_first_place() {
    let mut settings = Settings::default();
    settings.set_agent_prompt(PromptSlot::MineThreads, "/fix !{iid}".to_owned());
    settings.set_agent_prompt(PromptSlot::MineConflicts, "/rebase !{iid}".to_owned());
    settings.set_agent_prompt(PromptSlot::MinePipeline, "  /fix !{iid} ".to_owned());
    let jobs = [MergeJob::SolveConflicts, MergeJob::FixPipeline];
    let threads = request_with(ReviewState::ThreadsToAddress(1), &jobs);
    assert_eq!(
        settings.agent_prompts(true, &threads),
        ["/fix !{iid}", "/rebase !{iid}"]
    );
    let no_threads = request_with(ReviewState::WaitingForReview, &jobs);
    assert_eq!(
        settings.agent_prompts(true, &no_threads),
        ["/rebase !{iid}", "/fix !{iid}"],
        "only the slots that apply count"
    );
}

#[test]
fn fill_puts_each_variable_in_once_and_keeps_unknown_ones() {
    let filled = fill(
        " /review !{iid} {project} {branch} {url} {other} {iid",
        &request(),
    );
    assert_eq!(
        filled.unwrap(),
        "/review !112 group/app fix-login \
         https://gitlab.example.com/group/app/-/merge_requests/112 {other} {iid"
    );
    let mut sneaky = request();
    sneaky.source_branch = "{url}".to_owned();
    assert_eq!(
        fill("{branch}", &sneaky).unwrap(),
        "{url}",
        "values aren't filled again"
    );
}

#[test]
fn fill_refuses_a_prompt_that_fills_to_nothing() {
    let mut request = request();
    request.source_branch = String::new();
    assert_eq!(fill("{branch}", &request), Err(Refusal::Empty));
    assert_eq!(fill(" {branch} ", &request), Err(Refusal::Empty));
    assert_eq!(fill("  ", &request), Err(Refusal::Empty));
    assert_eq!(fill("on {branch}", &request).unwrap(), "on");
    assert!(Refusal::Empty.text().contains("empty"));
}

#[test]
fn fill_refuses_control_characters_and_a_leading_dash() {
    let mut request = request();
    request.source_branch = "evil\n".to_owned();
    assert_eq!(
        fill("{iid}", &request),
        Err(Refusal::ControlCharacter("{branch}")),
        "any value, used or not"
    );
    request.source_branch = "fine".to_owned();
    assert_eq!(
        fill("a\tb", &request),
        Err(Refusal::ControlCharacter("the prompt"))
    );
    assert_eq!(fill("--yolo {iid}", &request), Err(Refusal::Option));
    let refusal = fill("\u{1b}[2J", &request).unwrap_err();
    assert!(refusal.text().contains("control character"));
}

#[test]
fn a_cmd_script_on_windows_refuses_cmd_characters_naming_them() {
    let prompt = "review 100% & \"more\" | x";
    let refusal = cmd_refusal(prompt, r"C:\npm\copilot.CMD", true).unwrap();
    assert_eq!(refusal, Refusal::CmdCharacters("\" % & |".to_owned()));
    assert!(refusal.text().contains("\" % & |"));
    assert_eq!(
        cmd_refusal(prompt, r"C:\tools\run.bat", true),
        Some(refusal)
    );
    assert_eq!(cmd_refusal(prompt, r"C:\npm\copilot.exe", true), None);
    assert_eq!(cmd_refusal(prompt, "/usr/bin/copilot.cmd", false), None);
    assert_eq!(
        cmd_refusal("/review !112", r"C:\npm\copilot.cmd", true),
        None
    );
}

#[test]
fn an_offer_names_the_filled_prompt_and_what_stops_it() {
    let ready = offer(
        "/review !{iid}",
        false,
        &request(),
        CLAUDE,
        Some("/bin/claude"),
        false,
    );
    assert_eq!(ready.label, "Run /review !112");
    let run = AgentRun {
        agent: CLAUDE,
        prompt: "/review !112".to_owned(),
        project_id: 3,
        iid: 112,
        mine: false,
        branch: "fix-login".to_owned(),
        from_fork: false,
    };
    assert!(!ready.agent_missing());
    assert_eq!(ready.run, Ok(run));
    let missing = offer("/review !{iid}", false, &request(), COPILOT, None, false);
    assert_eq!(missing.label, "Run /review !112 (Copilot CLI not found)");
    assert!(missing.agent_missing());
    assert_eq!(missing.run, Err(RunProblem::NotFound(COPILOT)));
    assert!(
        RunProblem::NotFound(COPILOT)
            .text()
            .starts_with("Copilot CLI not found")
    );
    let refused = offer(
        "-x {iid}",
        false,
        &request(),
        CLAUDE,
        Some("/bin/claude"),
        false,
    );
    assert_eq!(refused.label, "Run -x {iid}");
    assert!(!refused.agent_missing(), "it says why when run");
    assert_eq!(refused.run, Err(RunProblem::Refused(Refusal::Option)));
    let cmd = offer(
        "a & b",
        false,
        &request(),
        COPILOT,
        Some(r"C:\copilot.cmd"),
        true,
    );
    assert!(matches!(
        cmd.run,
        Err(RunProblem::Refused(Refusal::CmdCharacters(_)))
    ));
}

#[test]
fn a_long_prompt_is_cut_with_an_ellipsis_at_the_end() {
    let long = "é".repeat(100);
    let label = menu_label(&long, None);
    assert_eq!(label.chars().count(), "Run ".len() + MENU_PROMPT_CHARS);
    assert!(label.ends_with("é…"));
    assert_eq!(menu_label("short", None), "Run short");
}

#[test]
fn a_forks_run_or_one_without_a_branch_is_never_checked_out() {
    let run = |branch: &str, from_fork: bool| AgentRun {
        agent: CLAUDE,
        prompt: "/review".to_owned(),
        project_id: 3,
        iid: 112,
        mine: true,
        branch: branch.to_owned(),
        from_fork,
    };
    assert_eq!(run("fix-login", false).checkout_refusal(), None);
    let fork = run("fix-login", true).checkout_refusal().unwrap();
    assert!(
        fork.starts_with("This merge request comes from a fork"),
        "{fork}"
    );
    assert!(
        run("", false)
            .checkout_refusal()
            .unwrap()
            .contains("didn't send")
    );
    let bad = run("-f", false).checkout_refusal().unwrap();
    assert!(bad.contains("not a branch name git accepts"), "{bad}");
    let mut request = request();
    request.from_fork = true;
    let offered = offer(
        "/review",
        true,
        &request,
        CLAUDE,
        Some("/bin/claude"),
        false,
    );
    let offered = offered.run.unwrap();
    assert_eq!(
        (offered.branch.as_str(), offered.from_fork, offered.mine),
        ("fix-login", true, true)
    );
}

#[test]
fn a_worktree_gets_the_users_own_branch_and_the_head_of_any_other_merge_request() {
    let run = |mine: bool, branch: &str, from_fork: bool| AgentRun {
        agent: CLAUDE,
        prompt: "/review".to_owned(),
        project_id: 3,
        iid: 112,
        mine,
        branch: branch.to_owned(),
        from_fork,
    };
    let own = run(true, "fix-login", false).worktree_source();
    assert_eq!(own, Ok(WorktreeSource::Branch("fix-login".to_owned())));
    for other in [
        run(false, "fix-login", false),
        run(false, "", false),
        run(true, "fix-login", true),
        run(false, "-f", true),
    ] {
        assert_eq!(other.worktree_source(), Ok(WorktreeSource::Head));
    }
    let option = run(true, "-f", false).worktree_source().unwrap_err();
    assert!(option.contains("not a branch name git accepts"), "{option}");
    assert!(run(true, "", false).worktree_source().is_err());
}
