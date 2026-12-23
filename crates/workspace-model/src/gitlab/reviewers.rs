//! Who the assigned reviewers of a merge request are, as its row on the Merge Requests page
//! says it ("Show reviewers" on): read from `reviewers` in the open merge requests list.

use std::ops::Range;

use super::approvals::{YOU, name_list};

#[cfg(test)]
mod tests;

/// The most reviewers named in the row's words: more are counted.
const MOST_NAMED: usize = 2;

/// Someone asked to review: their id and name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewer {
    pub id: u64,
    pub name: String,
}

/// A row's reviewer words ("Reviewers: you and 2") and its tooltip naming everyone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewerWords {
    pub text: String,
    /// Where `text` names the user ("you"), drawn bold; none when they aren't a reviewer.
    pub you: Option<Range<usize>>,
    pub tooltip: String,
}

/// What a row says of `reviewers` for `user_id`, the user first as "you": one or two are named,
/// more are counted, with a tooltip naming them all; none when nobody is assigned.
pub fn reviewer_words(reviewers: &[Reviewer], user_id: u64) -> Option<ReviewerWords> {
    let label = match reviewers.len() {
        0 => return None,
        1 => "Reviewer: ",
        _ => "Reviewers: ",
    };
    let names = names_user_first(reviewers, user_id);
    let user_reviews = is_reviewer(reviewers, user_id);
    Some(ReviewerWords {
        text: format!("{label}{}", who(&names, user_reviews)),
        you: user_reviews.then(|| label.len()..label.len() + YOU.len()),
        tooltip: format!("{label}{}", name_list(&names)),
    })
}

/// Whether `user_id` is one of `reviewers`.
pub fn is_reviewer(reviewers: &[Reviewer], user_id: u64) -> bool {
    reviewers.iter().any(|reviewer| reviewer.id == user_id)
}

/// The reviewers' names, the user's as "you" and first, the others in GitLab's order.
fn names_user_first(reviewers: &[Reviewer], user_id: u64) -> Vec<&str> {
    let others = reviewers
        .iter()
        .filter(|reviewer| reviewer.id != user_id)
        .map(|reviewer| reviewer.name.as_str());
    is_reviewer(reviewers, user_id)
        .then_some(YOU)
        .into_iter()
        .chain(others)
        .collect()
}

/// "you, Bob", or past two "you and 2", or "3" without the user.
fn who(names: &[&str], user_reviews: bool) -> String {
    if names.len() <= MOST_NAMED {
        return names.join(", ");
    }
    if user_reviews {
        return format!("{YOU} and {}", names.len() - 1);
    }
    names.len().to_string()
}
