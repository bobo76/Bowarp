use super::*;

const ADA: u64 = 1;

fn reviewers(people: &[(u64, &str)]) -> Vec<Reviewer> {
    people
        .iter()
        .map(|&(id, name)| Reviewer {
            id,
            name: name.to_owned(),
        })
        .collect()
}

/// The words for Ada, checking that the bold part is "you" when there is one.
fn words(people: &[(u64, &str)]) -> (String, bool, String) {
    let words = reviewer_words(&reviewers(people), ADA).unwrap();
    if let Some(you) = &words.you {
        assert_eq!(&words.text[you.clone()], "you");
    }
    (words.text, words.you.is_some(), words.tooltip)
}

fn expected(text: &str, you: bool, tooltip: &str) -> (String, bool, String) {
    (text.to_owned(), you, tooltip.to_owned())
}

#[test]
fn nobody_assigned_says_nothing() {
    assert_eq!(reviewer_words(&[], ADA), None);
}

#[test]
fn one_reviewer_is_named() {
    let you = "Reviewer: you";
    assert_eq!(words(&[(ADA, "Ada")]), expected(you, true, you));
    let bob = "Reviewer: Bob";
    assert_eq!(words(&[(2, "Bob")]), expected(bob, false, bob));
}

#[test]
fn two_reviewers_are_named_the_user_first() {
    assert_eq!(
        words(&[(2, "Bob"), (ADA, "Ada")]),
        expected("Reviewers: you, Bob", true, "Reviewers: you and Bob")
    );
    assert_eq!(
        words(&[(3, "Carol"), (2, "Bob")]),
        expected("Reviewers: Carol, Bob", false, "Reviewers: Carol and Bob"),
        "GitLab's order"
    );
}

#[test]
fn more_reviewers_are_counted_and_named_on_hover() {
    assert_eq!(
        words(&[(2, "Bob"), (ADA, "Ada"), (3, "Carol")]),
        expected(
            "Reviewers: you and 2",
            true,
            "Reviewers: you, Bob and Carol"
        )
    );
    assert_eq!(
        words(&[(2, "Bob"), (3, "Carol"), (4, "Dan")]),
        expected("Reviewers: 3", false, "Reviewers: Bob, Carol and Dan")
    );
}

#[test]
fn the_user_is_matched_by_id_not_by_name() {
    let namesakes = [(2, "Ada"), (3, "you")];
    let text = "Reviewers: Ada, you";
    assert_eq!(
        words(&namesakes),
        expected(text, false, "Reviewers: Ada and you")
    );
}
