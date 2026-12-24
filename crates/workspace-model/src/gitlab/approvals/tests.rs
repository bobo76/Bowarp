use super::*;
use crate::gitlab::connection::Headers;

const URL: &str = "https://gitlab.example.com";
const ADA: u64 = 1;

fn answer(status: u16, body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

fn approver(id: u64, name: &str) -> Approver {
    Approver {
        id,
        name: name.to_owned(),
        ..Approver::default()
    }
}

fn text(approvers: &[Approver]) -> Option<(String, String)> {
    approval_text(approvers, ADA).map(|approval| (approval.text, approval.tooltip))
}

const APPROVALS: &str = r#"{"id":900,"iid":7,"approved":true,"approvals_required":0,
  "approved_by":[{"user":{"id":2,"name":"Bob Stone","username":"bob"}},
                 {"user":{"id":3,"name":"","username":"carol"}}]}"#;

#[test]
fn approvers_read_with_their_names_or_usernames() {
    let read = approvals_answer(answer(200, APPROVALS), URL).unwrap();
    assert_eq!(
        read.approvers,
        vec![
            Approver {
                username: "bob".to_owned(),
                ..approver(2, "Bob Stone")
            },
            Approver {
                username: "carol".to_owned(),
                ..approver(3, "carol")
            },
        ]
    );
    let nobody = approvals_answer(answer(200, r#"{"approved_by":[]}"#), URL).unwrap();
    assert!(nobody.approvers.is_empty());
}

#[test]
fn how_many_approvals_are_missing_reads_only_when_gitlab_says_it() {
    let left = |sent: &str| {
        let body = format!(r#"{{"approved":false{sent}}}"#);
        approvals_answer(answer(200, &body), URL).unwrap().left
    };
    assert_eq!(left(r#","approvals_left":2"#), Some(2));
    for none in ["", r#","approvals_left":null"#, r#","approvals_left":"x""#] {
        assert_eq!(left(none), None, "{none}");
    }
}

#[test]
fn an_approvals_time_reads_when_gitlab_sends_one() {
    let times = |approved_at: &str| {
        let body = format!(r#"{{"approved_by":[{{"user":{{"id":2}}{approved_at}}}]}}"#);
        let read = approvals_answer(answer(200, &body), URL).unwrap();
        read.approvers[0].approved_at
    };
    let sent = "2026-12-01T10:00:00.120Z";
    assert_eq!(
        times(&format!(r#","approved_at":"{sent}""#)),
        Some(merge_requests::seconds(sent))
    );
    assert_eq!(times(""), None, "an older version");
    assert_eq!(times(r#","approved_at":null"#), None);
    assert_eq!(times(r#","approved_at":"soon""#), None);
}

#[test]
fn approval_notes_match_the_whole_text() {
    let read = |body| ApprovalNote::read(body, ADA, "ada", 30).map(|note| note.approved);
    assert_eq!(read("approved this merge request"), Some(true));
    assert_eq!(read("unapproved this merge request"), Some(false));
    assert_eq!(read("I approved this merge request"), None);
    assert_eq!(
        read("reset approvals from Ada by pushing to the branch"),
        None
    );
}

#[test]
fn a_row_leaves_out_who_approved_only_when_its_state_says_it() {
    let (you, bob) = (approver(ADA, "Ada"), approver(2, "Bob"));
    let alone = std::slice::from_ref(&you);
    assert!(!shown_in(ReviewState::ApprovedByYou, alone, ADA));
    assert!(shown_in(ReviewState::ToRecheck, alone, ADA));
    let both = [you, bob];
    assert!(shown_in(ReviewState::ApprovedByYou, &both, ADA));
}

#[test]
fn no_approvals_on_the_instance_reads_as_nobody_and_other_failures_say_why() {
    for status in [403, 404] {
        let nobody = Ok(Approvals::default());
        assert_eq!(approvals_answer(answer(status, ""), URL), nobody);
    }
    assert!(matches!(
        approvals_answer(answer(429, ""), URL),
        Err(Failure::RateLimited(_))
    ));
    assert!(matches!(
        approvals_answer(answer(200, "<html>"), URL),
        Err(Failure::Failed(_))
    ));
    assert!(matches!(
        approvals_answer(answer(401, ""), URL),
        Err(Failure::Rejected(_))
    ));
}

#[test]
fn the_path_asks_for_one_merge_requests_approvals() {
    assert_eq!(
        approvals_path((3, 7)),
        "/api/v4/projects/3/merge_requests/7/approvals"
    );
}

#[test]
fn nobody_approving_says_nothing() {
    assert_eq!(text(&[]), None);
}

#[test]
fn the_user_alone_is_you() {
    let words = text(&[approver(ADA, "Ada")]);
    let you = "Approved by you".to_owned();
    assert_eq!(words, Some((you.clone(), you)));
}

#[test]
fn others_are_counted_and_named_on_hover() {
    let words = text(&[approver(2, "Bob"), approver(3, "Carol")]);
    let expected = ("Approved by 2", "Approved by Bob and Carol");
    assert_eq!(words, Some((expected.0.to_owned(), expected.1.to_owned())));
    let one = text(&[approver(2, "Bob")]);
    let expected = ("Approved by 1", "Approved by Bob");
    assert_eq!(one, Some((expected.0.to_owned(), expected.1.to_owned())));
}

#[test]
fn the_user_and_others_name_the_user_first() {
    let words = text(&[
        approver(2, "Bob"),
        approver(ADA, "Ada"),
        approver(3, "Carol"),
    ]);
    let expected = ("Approved by you and 2", "Approved by you, Bob and Carol");
    assert_eq!(words, Some((expected.0.to_owned(), expected.1.to_owned())));
}

#[test]
fn an_author_approving_their_own_merge_request_reads_like_anyone() {
    // GitLab can let authors approve: in Mine that is the user, in To review one of the others.
    let author = 2;
    let words = text(&[approver(author, "Bob")]);
    assert_eq!(
        words.map(|(text, _)| text),
        Some("Approved by 1".to_owned())
    );
}
