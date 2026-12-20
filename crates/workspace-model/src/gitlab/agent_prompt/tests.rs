use super::*;
use crate::agents::{CLAUDE, COPILOT};

fn request() -> MergeRequest {
    MergeRequest {
        project_id: 3,
        project_path: "group/app".to_owned(),
        iid: 112,
        title: "Fix the login".to_owned(),
        web_url: "https://gitlab.example.com/group/app/-/merge_requests/112".to_owned(),
        source_branch: "fix-login".to_owned(),
        author_id: 2,
        author: "Bob".to_owned(),
        draft: false,
        created: 0,
        updated_at: String::new(),
        updated: 0,
        review: ReviewState::WaitingForReview,
        approval: None,
    }
}

#[test]
fn the_four_states_waiting_on_the_user_have_a_slot_by_section() {
    assert_eq!(
        PromptSlot::of(true, ReviewState::ThreadsToAddress(2)),
        Some(PromptSlot::MineThreads)
    );
    assert_eq!(
        PromptSlot::of(false, ReviewState::WaitingForReview),
        Some(PromptSlot::ReviewWaiting)
    );
    assert_eq!(
        PromptSlot::of(false, ReviewState::ToRecheck),
        Some(PromptSlot::ReviewRecheck)
    );
    assert_eq!(
        PromptSlot::of(false, ReviewState::ReviewedByOthers),
        Some(PromptSlot::ReviewOthers)
    );
    assert_eq!(
        PromptSlot::of(true, ReviewState::WaitingForReview),
        None,
        "Mine's own"
    );
    for passive in [
        ReviewState::WaitingOnReviewers,
        ReviewState::WaitingOnAuthor,
        ReviewState::NoOpenThreads,
        ReviewState::Unknown,
    ] {
        assert_eq!(PromptSlot::of(true, passive), None);
        assert_eq!(PromptSlot::of(false, passive), None);
    }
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
    };
    assert_eq!(ready.run, Ok(run));
    let missing = offer("/review !{iid}", &request(), COPILOT, None, false);
    assert_eq!(missing.label, "Run /review !112 (Copilot CLI not found)");
    assert_eq!(missing.run, Err(RunProblem::NotFound(COPILOT)));
    assert!(
        RunProblem::NotFound(COPILOT)
            .text()
            .starts_with("Copilot CLI not found")
    );
    let refused = offer("-x {iid}", &request(), CLAUDE, Some("/bin/claude"), false);
    assert_eq!(refused.label, "Run -x {iid}");
    assert_eq!(refused.run, Err(RunProblem::Refused(Refusal::Option)));
    let cmd = offer("a & b", &request(), COPILOT, Some(r"C:\copilot.cmd"), true);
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
