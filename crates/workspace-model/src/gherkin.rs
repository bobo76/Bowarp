//! Gherkin `.feature` files read for the file viewer's page: a line-based parser that keeps
//! what it understands (sections, tags, steps, tables, doc strings) and keeps other lines as
//! plain text where they stand, so a file with mistakes still shows. Keywords follow the file's
//! `# language:` header ([`dialect`]). [`page`] turns the result into the page's Markdown.

use std::fmt;

mod dialect;
mod markdown;

use crate::file_view::without_bom;
use dialect::{DEFAULT_LANGUAGE, Dialect};
pub use markdown::{BACKGROUND_CARD, SCENARIO_CARD, page_markdown};

/// What a section header starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Feature,
    Rule,
    Background,
    Scenario,
    /// A Scenario Outline.
    Outline,
    Examples,
}

/// A header line and what follows it up to the next header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub kind: SectionKind,
    pub tags: Vec<String>,
    /// As written in the file (`Scenario`, `Example`, `Scénario`).
    pub keyword: String,
    pub name: String,
    pub body: Vec<Block>,
}

/// A part of a section's body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// A paragraph of description, or a line the parser did not understand, trimmed; the lines
    /// of one paragraph are joined with `\n`.
    Text(String),
    /// A step: its keyword as written (with its trailing space, if any) and its text.
    Step { keyword: String, text: String },
    /// A table's rows of cells, escapes (`\|`, `\\`, `\n`) read.
    Table(Vec<Vec<String>>),
    /// A doc string: its content type (`""` when none) and its text.
    DocString { content_type: String, text: String },
}

/// A feature file as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feature {
    /// The spoken language's own name (`Français`), when not English.
    pub language: Option<String>,
    /// In file order: a Rule's, Background's or Scenario's own sections follow it.
    pub sections: Vec<Section>,
}

/// Why a file is not shown as a Gherkin page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// The `# language:` header names a language Gherkin does not know.
    UnknownLanguage(String),
    /// No `Feature:` line.
    NoFeature,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownLanguage(code) => {
                write!(f, "Unknown Gherkin language '{code}': shown as written")
            }
            Self::NoFeature => f.write_str("Not a Gherkin feature: no Feature line."),
        }
    }
}

/// The page of a feature file: its Markdown and the spoken language's name when not English.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub markdown: String,
    pub language: Option<String>,
}

/// The page showing the feature file `text`, or why it is shown as written.
pub fn page(text: &str) -> Result<Page, Unreadable> {
    let feature = parse(text)?;
    Ok(Page {
        markdown: page_markdown(&feature),
        language: feature.language,
    })
}

/// Read the feature file `text`.
pub fn parse(text: &str) -> Result<Feature, Unreadable> {
    let text = without_bom(text);
    let code = header_language(text).unwrap_or(DEFAULT_LANGUAGE);
    let dialect =
        dialect::dialect(code).ok_or_else(|| Unreadable::UnknownLanguage(code.to_owned()))?;
    let mut parser = Parser::new(dialect);
    text.lines().for_each(|line| parser.line(line));
    let sections = parser.finish();
    if !sections
        .iter()
        .any(|section| section.kind == SectionKind::Feature)
    {
        return Err(Unreadable::NoFeature);
    }
    Ok(Feature {
        language: (code != DEFAULT_LANGUAGE).then(|| capitalized(&dialect.native)),
        sections,
    })
}

/// The language code of a `# language: xx` comment among the comments and blank lines that
/// start the file.
fn header_language(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .take_while(|line| line.is_empty() || line.starts_with('#'))
        .find_map(language_comment)
}

fn language_comment(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix('#')?
        .trim_start()
        .strip_prefix("language")?;
    let code = rest.trim_start().strip_prefix(':')?.trim();
    let valid = !code.is_empty()
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    valid.then_some(code)
}

fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// A doc string being read.
struct OpenDocString {
    /// `"""` or `````` (three backticks).
    delimiter: &'static str,
    /// The opening delimiter's indentation, removed from each line.
    indent: usize,
    content_type: String,
    lines: Vec<String>,
}

const DOC_STRING_DELIMITERS: [&str; 2] = ["\"\"\"", "```"];

struct Parser {
    dialect: &'static Dialect,
    sections: Vec<Section>,
    /// Lines before the Feature line, shown in its description.
    before_feature: Vec<Block>,
    /// Tags waiting for the header they belong to.
    tags: Vec<String>,
    doc_string: Option<OpenDocString>,
    /// The last line was blank: the next text line starts a new paragraph.
    after_blank: bool,
}

impl Parser {
    fn new(dialect: &'static Dialect) -> Self {
        Self {
            dialect,
            sections: Vec::new(),
            before_feature: Vec::new(),
            tags: Vec::new(),
            doc_string: None,
            after_blank: false,
        }
    }

    fn line(&mut self, raw: &str) {
        if self.doc_string.is_some() {
            self.doc_string_line(raw);
            return;
        }
        let line = raw.trim();
        if line.is_empty() {
            self.after_blank = true;
            return;
        }
        if line.starts_with('#') {
            return;
        }
        self.content_line(raw, line);
        self.after_blank = false;
    }

    /// A line that is neither blank nor a comment.
    fn content_line(&mut self, raw: &str, line: &str) {
        // As in Cucumber, a doc string follows a step: elsewhere its delimiter is plain text.
        let delimiter = DOC_STRING_DELIMITERS
            .into_iter()
            .find(|delimiter| line.starts_with(delimiter));
        if let Some(delimiter) = delimiter
            && self.after_step()
        {
            self.open_doc_string(raw, line, delimiter);
        } else if line.starts_with('@') {
            self.tags.extend(tags(line));
        } else if let Some((kind, keyword, name)) = self.dialect.header(line) {
            self.start_section(kind, keyword, name);
        } else {
            self.body_line(line);
        }
    }

    /// The section being read ends in a step, with no tags waiting.
    fn after_step(&mut self) -> bool {
        self.tags.is_empty() && matches!(self.body().last(), Some(Block::Step { .. }))
    }

    /// A step, a table row, or text.
    fn body_line(&mut self, line: &str) {
        let kind = self.sections.last().map(|section| section.kind);
        let has_steps = matches!(
            kind,
            Some(SectionKind::Background | SectionKind::Scenario | SectionKind::Outline)
        );
        let has_tables = has_steps || kind == Some(SectionKind::Examples);
        if has_tables && line.starts_with('|') {
            self.table_row(table_cells(line));
        } else if let Some((keyword, text)) = self.dialect.step(line).filter(|_| has_steps) {
            let (keyword, text) = (keyword.to_owned(), text.to_owned());
            self.push(Block::Step { keyword, text });
        } else {
            self.text(line);
        }
    }

    fn start_section(&mut self, kind: SectionKind, keyword: &str, name: &str) {
        let body = if kind == SectionKind::Feature {
            std::mem::take(&mut self.before_feature)
        } else {
            Vec::new()
        };
        self.sections.push(Section {
            kind,
            tags: std::mem::take(&mut self.tags),
            keyword: keyword.to_owned(),
            name: name.to_owned(),
            body,
        });
    }

    /// Add `block` to the section being read. Tags not followed by a header stay as text.
    fn push(&mut self, block: Block) {
        self.flush_tags();
        self.body().push(block);
    }

    /// Tags not followed by a header stay as text in the section being read.
    fn flush_tags(&mut self) {
        if self.tags.is_empty() {
            return;
        }
        let tags = std::mem::take(&mut self.tags).join(" ");
        self.body().push(Block::Text(tags));
    }

    fn body(&mut self) -> &mut Vec<Block> {
        match self.sections.last_mut() {
            Some(section) => &mut section.body,
            None => &mut self.before_feature,
        }
    }

    /// A line of description: it goes on the paragraph above unless a blank line came first.
    fn text(&mut self, line: &str) {
        let after_blank = self.after_blank;
        if self.tags.is_empty()
            && !after_blank
            && let Some(Block::Text(paragraph)) = self.body().last_mut()
        {
            paragraph.push('\n');
            paragraph.push_str(line);
            return;
        }
        self.push(Block::Text(line.to_owned()));
    }

    fn table_row(&mut self, cells: Vec<String>) {
        if self.tags.is_empty()
            && let Some(Block::Table(rows)) = self.body().last_mut()
        {
            rows.push(cells);
            return;
        }
        self.push(Block::Table(vec![cells]));
    }

    fn open_doc_string(&mut self, raw: &str, line: &str, delimiter: &'static str) {
        self.doc_string = Some(OpenDocString {
            delimiter,
            indent: raw.chars().take_while(|c| c.is_whitespace()).count(),
            content_type: line[delimiter.len()..].trim().to_owned(),
            lines: Vec::new(),
        });
    }

    fn doc_string_line(&mut self, raw: &str) {
        let Some(open) = &mut self.doc_string else {
            return;
        };
        if raw.trim() == open.delimiter {
            self.close_doc_string();
            return;
        }
        let line = strip_indent(raw, open.indent);
        let escaped: String = open.delimiter.chars().flat_map(|c| ['\\', c]).collect();
        open.lines.push(line.replace(&escaped, open.delimiter));
    }

    fn close_doc_string(&mut self) {
        let Some(open) = self.doc_string.take() else {
            return;
        };
        self.push(Block::DocString {
            content_type: open.content_type,
            text: open.lines.join("\n"),
        });
    }

    /// The sections read; a doc string still open at the end of the file ends there.
    fn finish(mut self) -> Vec<Section> {
        self.close_doc_string();
        self.sections
    }
}

/// The tags of a tag line, up to a comment.
fn tags(line: &str) -> impl Iterator<Item = String> {
    line.split_whitespace()
        .take_while(|word| !word.starts_with('#'))
        .filter(|word| word.starts_with('@'))
        .map(str::to_owned)
}

/// `raw` without up to `indent` leading whitespace characters.
fn strip_indent(raw: &str, indent: usize) -> &str {
    let skipped: usize = raw
        .chars()
        .take(indent)
        .take_while(|c| c.is_whitespace())
        .map(char::len_utf8)
        .sum();
    &raw[skipped..]
}

/// The cells of a table row such as `| a | b \| c |`, trimmed, with escapes read.
fn table_cells(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut chars = line.trim().strip_prefix('|').unwrap_or(line).chars();
    while let Some(c) = chars.next() {
        match c {
            '|' => cells.push(std::mem::take(&mut cell).trim().to_owned()),
            '\\' => push_escaped(&mut cell, chars.next()),
            c => cell.push(c),
        }
    }
    // Text after the last `|` is not a cell.
    cells
}

/// Add to `cell` what a backslash followed by `next` stands for: `\n` a new line, `\|` and
/// `\\` their second character; any other backslash stays as written.
fn push_escaped(cell: &mut String, next: Option<char>) {
    match next {
        Some('n') => cell.push('\n'),
        Some(c @ ('|' | '\\')) => cell.push(c),
        Some(c) => cell.extend(['\\', c]),
        None => cell.push('\\'),
    }
}

#[cfg(test)]
mod tests;
