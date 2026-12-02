use super::*;
use crate::git::diff::{FileDiff, parse_diff};

const TAB_WIDTH: usize = 4;

/// A one-hunk diff of these lines (each with its `+`, `-` or space prefix).
fn diff_of(lines: &[&str]) -> TextDiff {
    let removed = lines.iter().filter(|line| !line.starts_with('+')).count();
    let added = lines.iter().filter(|line| !line.starts_with('-')).count();
    let text = format!(
        "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,{removed} +1,{added} @@\n{}\n",
        lines.join("\n")
    );
    match parse_diff(text.as_bytes()) {
        FileDiff::Text(diff) => diff,
        other => panic!("not a text diff: {other:?}"),
    }
}

fn line(line: usize) -> LineRef {
    LineRef { hunk: 0, line }
}

/// The highlighted parts of `diff`'s line `index`, as text.
fn changed(diff: &TextDiff, changes: &ChangedText, index: usize) -> Vec<String> {
    let text = diff.line(line(index)).unwrap().display_text(TAB_WIDTH);
    changes
        .ranges(line(index))
        .iter()
        .map(|range| text[range.clone()].to_owned())
        .collect()
}

#[test]
fn words_highlight_only_the_changed_words_of_a_pair() {
    let diff = diff_of(&[
        "-    let mut scrub = |tab: &mut SavedTab| {",
        "+    let mut scrub_one = |saved: &mut Option<String>| {",
    ]);
    let changes = ChangedText::of(&diff, DiffHighlight::Words, TAB_WIDTH);
    assert_eq!(changed(&diff, &changes, 0), ["scrub", "tab", "SavedTab"]);
    assert_eq!(
        changed(&diff, &changes, 1),
        ["scrub_one", "saved", "Option<String>"]
    );
}

#[test]
fn characters_highlight_only_the_changed_characters() {
    let diff = diff_of(&["-let scrub = 1;", "+let scrub_one = 2;"]);
    let changes = ChangedText::of(&diff, DiffHighlight::Characters, TAB_WIDTH);
    assert_eq!(changed(&diff, &changes, 0), ["1"]);
    assert_eq!(changed(&diff, &changes, 1), ["_one", "2"]);
}

#[test]
fn unlike_lines_get_no_highlight() {
    let diff = diff_of(&["-fn alpha(x: u32) -> bool {", "+    println!(\"done\");"]);
    for highlight in [DiffHighlight::Words, DiffHighlight::Characters] {
        let changes = ChangedText::of(&diff, highlight, TAB_WIDTH);
        assert!(changes.ranges(line(0)).is_empty(), "{highlight:?}");
        assert!(changes.ranges(line(1)).is_empty(), "{highlight:?}");
    }
}

#[test]
fn removed_and_added_lines_pair_in_order_and_extra_lines_get_none() {
    let diff = diff_of(&[
        " context",
        "-let a = 1;",
        "-let b = 2;",
        "-let c = 3;",
        "+let a = 10;",
        "+let b = 20;",
        " context",
        "+let d = 4;",
    ]);
    let changes = ChangedText::of(&diff, DiffHighlight::Words, TAB_WIDTH);
    assert_eq!(changed(&diff, &changes, 1), ["1"]);
    assert_eq!(changed(&diff, &changes, 2), ["2"]);
    assert!(
        changes.ranges(line(3)).is_empty(),
        "no added line left for it"
    );
    assert_eq!(changed(&diff, &changes, 4), ["10"]);
    assert_eq!(changed(&diff, &changes, 5), ["20"]);
    assert!(
        changes.ranges(line(7)).is_empty(),
        "no removed line before it"
    );
}

#[test]
fn neighbouring_changed_tokens_join_into_one_range() {
    let diff = diff_of(&["-call(a, b, c);", "+call(x + y, b, c);"]);
    let changes = ChangedText::of(&diff, DiffHighlight::Words, TAB_WIDTH);
    assert_eq!(changed(&diff, &changes, 0), ["a"]);
    assert_eq!(changed(&diff, &changes, 1), ["x + y"]);
}

#[test]
fn ranges_are_in_the_displayed_text_with_tabs_expanded() {
    let diff = diff_of(&["-\tlet value = 1;", "+\tlet value = 2;"]);
    let changes = ChangedText::of(&diff, DiffHighlight::Words, TAB_WIDTH);
    assert_eq!(changes.ranges(line(0)), [Range { start: 16, end: 17 }]);
    assert_eq!(changed(&diff, &changes, 1), ["2"]);
}

#[test]
fn an_indentation_change_highlights_the_indentation() {
    let diff = diff_of(&["-  return value;", "+    return value;"]);
    let changes = ChangedText::of(&diff, DiffHighlight::Words, TAB_WIDTH);
    assert_eq!(changed(&diff, &changes, 0), ["  "]);
    assert_eq!(changed(&diff, &changes, 1), ["    "]);
}

#[test]
fn ranges_fall_on_character_boundaries() {
    let diff = diff_of(&["-let naïve = \"café\";", "+let naïve = \"cafés\";"]);
    for highlight in [DiffHighlight::Words, DiffHighlight::Characters] {
        let changes = ChangedText::of(&diff, highlight, TAB_WIDTH);
        let expected: &[&str] = match highlight {
            DiffHighlight::Words => &["café"],
            DiffHighlight::Characters => &[],
        };
        assert_eq!(changed(&diff, &changes, 0), expected, "{highlight:?}");
        let expected: &[&str] = match highlight {
            DiffHighlight::Words => &["cafés"],
            DiffHighlight::Characters => &["s"],
        };
        assert_eq!(changed(&diff, &changes, 1), expected, "{highlight:?}");
    }
}

#[test]
fn a_middle_too_long_to_compare_counts_as_changed() {
    let old: String = (0..600).map(|i| format!("a{i} ")).collect();
    let new: String = (0..600).map(|i| format!("b{i} ")).collect();
    let (old, new) = (format!("-start {old}end"), format!("+start {new}end"));
    let diff = diff_of(&[&old, &new]);
    // Unlike anyway; the point is that it returns at once without comparing 1200² tokens.
    let changes = ChangedText::of(&diff, DiffHighlight::Words, TAB_WIDTH);
    assert!(changes.ranges(line(0)).is_empty());
}

#[test]
fn blank_lines_are_not_highlighted() {
    let diff = diff_of(&["-   ", "+"]);
    let changes = ChangedText::of(&diff, DiffHighlight::Words, TAB_WIDTH);
    assert!(changes.ranges(line(0)).is_empty());
    assert!(changes.ranges(line(1)).is_empty());
}

#[test]
fn highlight_names_round_trip() {
    for highlight in [DiffHighlight::Words, DiffHighlight::Characters] {
        assert_eq!(
            DiffHighlight::from_name(highlight.as_str()),
            Some(highlight)
        );
    }
    assert_eq!(DiffHighlight::from_name("lines"), None);
}
