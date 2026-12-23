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
    assert_eq!(pipeline_path((3, 7)), "/api/v4/projects/3/merge_requests/7");
}

#[test]
fn only_the_failed_status_reads_as_failed() {
    let failed = pipeline_answer(with_status("failed"), URL);
    let pipeline = |failed| Ok(Some(Pipeline { id: 31, failed }));
    assert_eq!(failed, pipeline(true));
    for status in ["success", "running", "pending", "canceled", "skipped"] {
        let read = pipeline_answer(with_status(status), URL);
        assert_eq!(read, pipeline(false), "{status}");
    }
}

#[test]
fn a_null_or_missing_pipeline_reads_as_none() {
    for body in [r#"{"iid":7,"head_pipeline":null}"#, r#"{"iid":7}"#] {
        assert_eq!(pipeline_answer(answer(200, body), URL), Ok(None), "{body}");
    }
}

#[test]
fn what_could_not_be_read_is_a_failure() {
    let limited = pipeline_answer(answer(429, ""), URL);
    assert!(matches!(limited, Err(Failure::RateLimited(_))));
    for outcome in [answer(403, ""), answer(404, ""), answer(200, "<html>")] {
        let read = pipeline_answer(outcome, URL);
        assert!(matches!(read, Err(Failure::Failed(_))));
    }
}
