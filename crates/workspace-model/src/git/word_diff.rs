//! Which parts of a changed line changed: in each block of removed lines followed by added
//! lines, the first removed line is compared with the first added one, the second with the
//! second, and so on. A pair is compared by words to tell whether the lines are alike; an alike
//! pair gets the ranges of its words (or characters) that differ, which the diff view
//! highlights. Lines with no partner, or too unlike their partner, get none: the whole line is
//! new.

use std::collections::BTreeMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::diff::{LineKind, TextDiff};
use super::patch::LineRef;

/// Of a pair's non-blank word tokens (words and other characters), at least this share must
/// be common to both lines for them to count as alike.
const MIN_SIMILARITY: f64 = 0.5;
/// The most comparison cells (tokens of one line times tokens of the other, past their common
/// start and end) spent on one pair: past it, all of the middle counts as changed.
const MAX_PAIR_CELLS: usize = 250_000;
/// The most comparison cells spent on one diff, so a huge diff of long lines stays quick.
const MAX_DIFF_CELLS: usize = 50_000_000;

/// How finely changed text is highlighted in the diff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffHighlight {
    /// Whole words (letters, digits and `_`), runs of spaces, and single other characters.
    #[default]
    Words,
    Characters,
}

impl DiffHighlight {
    /// The value as written in the settings file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Words => "words",
            Self::Characters => "characters",
        }
    }

    /// The value written by [`DiffHighlight::as_str`]; anything else is `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Words, Self::Characters]
            .into_iter()
            .find(|highlight| highlight.as_str() == name)
    }
}

/// The changed parts of a diff's lines: byte ranges of each line's
/// [`super::DiffLine::display_text`], in order, not overlapping.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangedText {
    ranges: BTreeMap<LineRef, Vec<Range<usize>>>,
}

impl ChangedText {
    /// The changed parts of `diff`'s lines, shown with tabs `tab_width` spaces wide.
    pub fn of(diff: &TextDiff, highlight: DiffHighlight, tab_width: usize) -> Self {
        let mut budget = MAX_DIFF_CELLS;
        let mut ranges = BTreeMap::new();
        for (removed, added) in line_pairs(diff) {
            let (Some(old), Some(new)) = (diff.line(removed), diff.line(added)) else {
                continue;
            };
            let (old, new) = (old.display_text(tab_width), new.display_text(tab_width));
            let Some((old_ranges, new_ranges)) = compare(&old, &new, highlight, &mut budget) else {
                continue;
            };
            if !old_ranges.is_empty() {
                ranges.insert(removed, old_ranges);
            }
            if !new_ranges.is_empty() {
                ranges.insert(added, new_ranges);
            }
        }
        Self { ranges }
    }

    /// The changed parts of `line` (none for a line not compared).
    pub fn ranges(&self, line: LineRef) -> &[Range<usize>] {
        self.ranges.get(&line).map_or(&[], Vec::as_slice)
    }
}

/// The removed and added lines compared: in each hunk, each run of removed lines directly
/// followed by added lines, paired in order.
fn line_pairs(diff: &TextDiff) -> Vec<(LineRef, LineRef)> {
    let mut pairs = Vec::new();
    for (hunk_index, hunk) in diff.hunks.iter().enumerate() {
        let line_ref = |line| LineRef {
            hunk: hunk_index,
            line,
        };
        let kinds: Vec<LineKind> = hunk.lines.iter().map(|line| line.kind).collect();
        let mut at = 0;
        while at < kinds.len() {
            let removed_end = run_end(&kinds, at, LineKind::Removed);
            if removed_end == at {
                at += 1;
                continue;
            }
            let added_end = run_end(&kinds, removed_end, LineKind::Added);
            pairs.extend(
                (at..removed_end)
                    .zip(removed_end..added_end)
                    .map(|(removed, added)| (line_ref(removed), line_ref(added))),
            );
            at = added_end;
        }
    }
    pairs
}

/// Where the run of `kind` lines starting at `start` ends.
fn run_end(kinds: &[LineKind], start: usize, kind: LineKind) -> usize {
    start
        + kinds[start..]
            .iter()
            .take_while(|&&line_kind| line_kind == kind)
            .count()
}

/// The changed ranges of a removed line and of the added line paired with it.
type PairRanges = (Vec<Range<usize>>, Vec<Range<usize>>);

/// The changed ranges of `old` and `new`, or `None` when the lines are too unlike.
fn compare(
    old: &str,
    new: &str,
    highlight: DiffHighlight,
    budget: &mut usize,
) -> Option<PairRanges> {
    let old_words = tokens(old, DiffHighlight::Words);
    let new_words = tokens(new, DiffHighlight::Words);
    let words = matches(old, &old_words, new, &new_words, budget);
    if !alike(old, &old_words, &words.0, new, &new_words, &words.1) {
        return None;
    }
    let (old_tokens, new_tokens, kept) = match highlight {
        DiffHighlight::Words => (old_words, new_words, words),
        DiffHighlight::Characters => {
            let old_chars = tokens(old, DiffHighlight::Characters);
            let new_chars = tokens(new, DiffHighlight::Characters);
            let kept = matches(old, &old_chars, new, &new_chars, budget);
            (old_chars, new_chars, kept)
        }
    };
    Some((
        changed_ranges(&old_tokens, &kept.0),
        changed_ranges(&new_tokens, &kept.1),
    ))
}

/// `text` cut into tokens, as byte ranges covering it all.
fn tokens(text: &str, highlight: DiffHighlight) -> Vec<Range<usize>> {
    let mut tokens: Vec<Range<usize>> = Vec::new();
    let mut last_class = None;
    for (start, c) in text.char_indices() {
        let class = match highlight {
            DiffHighlight::Characters => None,
            DiffHighlight::Words => char_class(c),
        };
        let end = start + c.len_utf8();
        match tokens.last_mut() {
            Some(token) if class.is_some() && class == last_class => token.end = end,
            _ => tokens.push(start..end),
        }
        last_class = class;
    }
    tokens
}

/// Characters of one class join into one word token; `None` stands alone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Space,
}

fn char_class(c: char) -> Option<CharClass> {
    if c.is_alphanumeric() || c == '_' {
        Some(CharClass::Word)
    } else if c.is_whitespace() {
        Some(CharClass::Space)
    } else {
        None
    }
}

/// Which tokens of each line are kept in the other (a longest common subsequence), past
/// their common start and end. A middle over [`MAX_PAIR_CELLS`] or the `budget` left counts
/// as changed.
fn matches(
    old: &str,
    old_tokens: &[Range<usize>],
    new: &str,
    new_tokens: &[Range<usize>],
    budget: &mut usize,
) -> (Vec<bool>, Vec<bool>) {
    let same = |o: usize, n: usize| old[old_tokens[o].clone()] == new[new_tokens[n].clone()];
    let mut old_kept = vec![false; old_tokens.len()];
    let mut new_kept = vec![false; new_tokens.len()];
    let prefix = (0..old_tokens.len().min(new_tokens.len()))
        .take_while(|&i| same(i, i))
        .count();
    let suffix = (0..old_tokens.len().min(new_tokens.len()) - prefix)
        .take_while(|&i| same(old_tokens.len() - 1 - i, new_tokens.len() - 1 - i))
        .count();
    old_kept[..prefix].fill(true);
    new_kept[..prefix].fill(true);
    let old_end = old_tokens.len() - suffix;
    let new_end = new_tokens.len() - suffix;
    old_kept[old_end..].fill(true);
    new_kept[new_end..].fill(true);

    let (rows, cols) = (old_end - prefix, new_end - prefix);
    let cells = rows * cols;
    if cells == 0 || cells > MAX_PAIR_CELLS || cells > *budget {
        return (old_kept, new_kept);
    }
    *budget -= cells;
    // lengths[i][j]: the longest common subsequence of the middles' tokens from i and j on.
    let width = cols + 1;
    let mut lengths = vec![0u32; (rows + 1) * width];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            lengths[i * width + j] = if same(prefix + i, prefix + j) {
                lengths[(i + 1) * width + j + 1] + 1
            } else {
                lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < rows && j < cols {
        if same(prefix + i, prefix + j) {
            old_kept[prefix + i] = true;
            new_kept[prefix + j] = true;
            i += 1;
            j += 1;
        } else if lengths[(i + 1) * width + j] >= lengths[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (old_kept, new_kept)
}

/// Whether at least [`MIN_SIMILARITY`] of the two lines' non-blank tokens are kept. Counted
/// in tokens, not bytes: a renamed identifier is one change however long. Lines with no
/// non-blank token are not alike: there is nothing to point at.
fn alike(
    old: &str,
    old_tokens: &[Range<usize>],
    old_kept: &[bool],
    new: &str,
    new_tokens: &[Range<usize>],
    new_kept: &[bool],
) -> bool {
    let counts = |text: &str, tokens: &[Range<usize>], kept: &[bool]| {
        tokens
            .iter()
            .zip(kept)
            .filter(|(token, _)| !text[(*token).clone()].trim().is_empty())
            .fold((0, 0), |(kept_count, all), (_, &is_kept)| {
                (kept_count + usize::from(is_kept), all + 1)
            })
    };
    let (old_kept_count, old_all) = counts(old, old_tokens, old_kept);
    let (new_kept_count, new_all) = counts(new, new_tokens, new_kept);
    let all = old_all + new_all;
    all > 0 && (old_kept_count + new_kept_count) as f64 >= MIN_SIMILARITY * all as f64
}

/// The tokens not kept, neighbours joined into one range.
fn changed_ranges(tokens: &[Range<usize>], kept: &[bool]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (token, _) in tokens.iter().zip(kept).filter(|(_, kept)| !**kept) {
        match ranges.last_mut() {
            Some(last) if last.end == token.start => last.end = token.end,
            _ => ranges.push(token.clone()),
        }
    }
    ranges
}

#[cfg(test)]
mod tests;
