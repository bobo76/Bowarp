use super::*;
use crate::gitlab::connection::Headers;
use crate::gitlab::merge_requests::list_answer;
use crate::gitlab::projects::Project;

const URL: &str = "https://gitlab.example.com";

fn answer(status: u16, body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

fn state(state: &str) -> Result<bool, Failure> {
    let body = format!(r#"{{"project_id":3,"iid":7,"state":"{state}"}}"#);
    closed_answer(answer(200, &body), (3, 7), URL)
}

#[test]
fn only_merged_or_closed_ends_a_merge_request() {
    assert_eq!(state("merged"), Ok(true));
    assert_eq!(state("closed"), Ok(true));
    for open in ["opened", "locked", "new state"] {
        assert_eq!(state(open), Ok(false), "{open}");
    }
}

#[test]
fn a_failed_refused_or_unreadable_answer_is_no_answer() {
    for status in [401, 403, 404, 429, 500] {
        let body = r#"{"project_id":3,"iid":7,"state":"merged"}"#;
        let read = closed_answer(answer(status, body), (3, 7), URL);
        assert!(read.is_err(), "{status}");
    }
    let unreadable = [
        "",
        "<html>",
        r#"{"project_id":3,"iid":7}"#,
        r#"{"project_id":3,"iid":8,"state":"merged"}"#,
        r#"{"project_id":4,"iid":7,"state":"merged"}"#,
    ];
    for body in unreadable {
        let read = closed_answer(answer(200, body), (3, 7), URL);
        assert!(read.is_err(), "{body}");
    }
}

#[test]
fn a_merge_request_left_only_a_list_that_was_read_without_it() {
    let project = |id| Project::new(id, "group/app");
    let listed = r#"[{"iid":7,"title":"","web_url":"","author":{"id":1,"name":""},
        "created_at":"","updated_at":""}]"#;
    let list = list_answer(answer(200, listed), &project(3), URL);
    let polled = Polled {
        user_id: 1,
        projects: vec![
            (project(3), Ok(list.unwrap().merge_requests)),
            (project(4), Err(Failure::Failed("no access".to_owned()))),
        ],
        reviews: Vec::new(),
        checks: Vec::new(),
    };
    let record = |project_id, iid| {
        let path = format!("/dev/{project_id}-worktrees/mr-{iid}");
        WorktreeRecord::new((project_id, iid), "/dev/app".into(), path.into())
    };
    // Listed, gone, its project's list failed, and its project not polled.
    let records = [record(3, 7), record(3, 8), record(4, 8), record(5, 8)];
    assert_eq!(left_their_list(&records, &polled), [record(3, 8)]);
}
