use super::*;
use crate::gitlab::connection::Headers;

const URL: &str = "https://gitlab.example.com";

fn answer(status: u16, body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

fn with_status(status: &str) -> HttpOutcome {
    let pipeline = format!(r#"{{"id":31,"iid":4,"status":"{status}","ref":"topic"}}"#);
    answer(200, &format!(r#"{{"iid":7,"head_pipeline":{pipeline}}}"#))
}

#[test]
fn the_path_is_the_single_merge_request() {
    assert_eq!(checks_path((3, 7)), "/api/v4/projects/3/merge_requests/7");
}

#[test]
fn a_pipeline_reads_as_failed_running_or_neither() {
    let read = |status| checks_answer(with_status(status), URL).unwrap().pipeline;
    let pipeline = |stage| Some(Pipeline { id: 31, stage });
    assert_eq!(read("failed"), pipeline(PipelineStage::Failed));
    let running = "created waiting_for_resource preparing waiting_for_callback pending running \
                   canceling";
    for status in running.split(' ') {
        assert_eq!(read(status), pipeline(PipelineStage::Running), "{status}");
    }
    assert_eq!(read("success"), pipeline(PipelineStage::Passed));
    for status in "canceled skipped manual scheduled new_one".split(' ') {
        assert_eq!(read(status), pipeline(PipelineStage::Other), "{status}");
    }
}

#[test]
fn the_merge_status_reads_with_the_pipeline() {
    let read = |body: &str| checks_answer(answer(200, body), URL).unwrap().status;
    let body = r#"{"detailed_merge_status":"need_rebase","has_conflicts":true,
        "head_pipeline":{"id":31,"status":"failed"}}"#;
    let expected = MergeStatus::new(Some("need_rebase"), true, Some(PipelineStage::Failed));
    assert_eq!(read(body), expected);
    let absent = MergeStatus::new(None, false, None);
    let null = r#"{"detailed_merge_status":null,"has_conflicts":null}"#;
    for body in [
        "{}",
        null,
        r#"{"detailed_merge_status":7,"has_conflicts":"x"}"#,
    ] {
        assert_eq!(read(body), absent, "{body}");
    }
}

#[test]
fn an_odd_pipeline_doesnt_hide_the_merge_status() {
    let conflict = MergeStatus::new(Some("conflict"), false, None);
    let without_status = MergeStatus::new(Some("conflict"), false, Some(PipelineStage::Other));
    for (pipeline, expected) in [
        (r#"{"id":31,"status":null}"#, &without_status),
        (r#"{"id":null,"status":"failed"}"#, &conflict),
        ("7", &conflict),
    ] {
        let body = format!(r#"{{"detailed_merge_status":"conflict","head_pipeline":{pipeline}}}"#);
        let read = checks_answer(answer(200, &body), URL).unwrap();
        assert_eq!(&read.status, expected, "{pipeline}");
    }
}

#[test]
fn a_null_or_missing_pipeline_reads_as_none() {
    for body in [r#"{"iid":7,"head_pipeline":null}"#, r#"{"iid":7}"#] {
        let read = checks_answer(answer(200, body), URL).unwrap();
        assert_eq!(read.pipeline, None, "{body}");
    }
}

#[test]
fn what_could_not_be_read_is_a_failure() {
    let limited = checks_answer(answer(429, ""), URL);
    assert!(matches!(limited, Err(Failure::RateLimited(_))));
    for outcome in [answer(403, ""), answer(404, ""), answer(200, "<html>")] {
        let read = checks_answer(outcome, URL);
        assert!(matches!(read, Err(Failure::Failed(_))));
    }
}
