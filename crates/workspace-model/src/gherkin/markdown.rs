//! The Markdown of a feature's page: the Feature's tags, title and description, each Rule as a
//! heading, and each Background, Scenario and Scenario Outline as a card (a block surface the
//! app registers: `> [!name]` then the card's lines quoted). Text from the file is escaped, so
//! it shows as written, each line on its own; an Outline's `<placeholders>` show as inline code.

use super::{Block, Feature, Section, SectionKind};
use crate::file_view::editor_language;

/// The block surface holding a Background's card.
pub const BACKGROUND_CARD: &str = "gherkin-background";
/// The block surface holding a Scenario's or a Scenario Outline's card.
pub const SCENARIO_CARD: &str = "gherkin-scenario";

/// The page's Markdown. Comments are left out.
pub fn page_markdown(feature: &Feature) -> String {
    let mut page = PageWriter::default();
    for section in &feature.sections {
        page.add(section);
    }
    page.close_card();
    page.lines.join("\n")
}

/// How an `<angle bracket name>` in a section's text is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Placeholders {
    /// As inline code: an Outline's placeholders.
    AsCode,
    /// As any other text.
    AsWritten,
}

impl Placeholders {
    fn of(section: &Section) -> Self {
        match section.kind {
            SectionKind::Outline => Self::AsCode,
            _ => Self::AsWritten,
        }
    }
}

#[derive(Default)]
struct PageWriter {
    lines: Vec<String>,
    /// The lines of the card being written, not quoted yet: its Examples join it.
    card: Option<Vec<String>>,
}

impl PageWriter {
    fn add(&mut self, section: &Section) {
        match section.kind {
            SectionKind::Examples if self.card.is_some() => {
                let card = self.card.get_or_insert_default();
                card.push(String::new());
                card.extend(section_lines(section, Placeholders::AsWritten));
            }
            SectionKind::Background | SectionKind::Scenario | SectionKind::Outline => {
                self.close_card();
                self.card = Some(card_lines(section));
            }
            _ => {
                self.close_card();
                self.chunk(section_lines(section, Placeholders::AsWritten));
            }
        }
    }

    fn close_card(&mut self) {
        if let Some(card) = self.card.take() {
            self.chunk(card.iter().map(|line| quoted(line)).collect());
        }
    }

    /// Add `lines` after a blank line.
    fn chunk(&mut self, lines: Vec<String>) {
        if !self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.lines.extend(lines);
    }
}

fn quoted(line: &str) -> String {
    if line.is_empty() {
        return ">".to_owned();
    }
    format!("> {line}")
}

/// A card's lines: its surface marker, then the section.
fn card_lines(section: &Section) -> Vec<String> {
    let surface = match section.kind {
        SectionKind::Background => BACKGROUND_CARD,
        _ => SCENARIO_CARD,
    };
    let mut lines = vec![format!("[!{surface}]"), String::new()];
    lines.extend(section_lines(section, Placeholders::of(section)));
    lines
}

/// A section's tags, heading and body, with Outline `placeholders` as inline code.
fn section_lines(section: &Section, placeholders: Placeholders) -> Vec<String> {
    let mut chunks = Vec::new();
    if !section.tags.is_empty() {
        let tags: Vec<String> = section.tags.iter().map(|tag| code_span(tag)).collect();
        chunks.push(vec![tags.join(" ")]);
    }
    chunks.push(vec![heading(section, placeholders)]);
    chunks.extend(body_chunks(&section.body, placeholders));
    join_chunks(chunks)
}

/// The chunks' lines, a blank line between two chunks.
fn join_chunks(chunks: Vec<Vec<String>>) -> Vec<String> {
    let mut lines = Vec::new();
    for chunk in chunks.into_iter().filter(|chunk| !chunk.is_empty()) {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(chunk);
    }
    lines
}

fn heading(section: &Section, placeholders: Placeholders) -> String {
    let level = match section.kind {
        SectionKind::Feature => "#",
        SectionKind::Rule => "##",
        SectionKind::Background | SectionKind::Scenario | SectionKind::Outline => "###",
        SectionKind::Examples => "####",
    };
    let keyword = escape(&section.keyword);
    if section.name.is_empty() {
        return format!("{level} {keyword}");
    }
    format!("{level} {keyword}: {}", inline(&section.name, placeholders))
}

/// The body's blocks, each a chunk; steps in a row share one, a line each.
fn body_chunks(blocks: &[Block], placeholders: Placeholders) -> Vec<Vec<String>> {
    let mut chunks: Vec<Vec<String>> = Vec::new();
    let mut after_step = false;
    for block in blocks {
        let is_step = matches!(block, Block::Step { .. });
        let lines = block_lines(block, placeholders);
        match chunks.last_mut() {
            // A backslash at the end of a line breaks it.
            Some(chunk) if after_step && is_step => {
                if let Some(last) = chunk.last_mut() {
                    last.push('\\');
                }
                chunk.extend(lines);
            }
            _ => chunks.push(lines),
        }
        after_step = is_step;
    }
    chunks
}

fn block_lines(block: &Block, placeholders: Placeholders) -> Vec<String> {
    match block {
        Block::Text(text) => with_line_breaks(
            text.lines()
                .map(|line| inline(line, placeholders))
                .collect(),
        ),
        Block::Step { keyword, text } => vec![step_line(keyword, text, placeholders)],
        Block::Table(rows) => table_lines(rows, placeholders),
        Block::DocString { content_type, text } => doc_string_lines(content_type, text),
    }
}

/// `lines` kept apart: a backslash at the end of a line breaks it.
fn with_line_breaks(mut lines: Vec<String>) -> Vec<String> {
    let last = lines.len().saturating_sub(1);
    for line in &mut lines[..last] {
        line.push('\\');
    }
    lines
}

/// The step with its keyword in bold, as written.
fn step_line(keyword: &str, text: &str, placeholders: Placeholders) -> String {
    let text = inline(text, placeholders);
    let written = keyword.trim_end();
    if written.len() < keyword.len() || text.is_empty() {
        return format!("**{}** {text}", escape(written))
            .trim_end()
            .to_owned();
    }
    format!("{}{text}", bold_keyword(written))
}

/// The keyword in bold. Bold that closes after punctuation and before a letter (`Et qu'` +
/// `il`) does not close: the punctuation goes after it.
fn bold_keyword(written: &str) -> String {
    let bold = written.trim_end_matches(|c: char| c.is_ascii_punctuation());
    if bold.is_empty() {
        return escape(written);
    }
    format!("**{}**{}", escape(bold), escape(&written[bold.len()..]))
}

/// A Markdown table of `rows`, the first one as its header.
fn table_lines(rows: &[Vec<String>], placeholders: Placeholders) -> Vec<String> {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return Vec::new();
    }
    let row_line = |row: &Vec<String>| {
        let cells = (0..width).map(|i| {
            let cell = row.get(i).map(String::as_str).unwrap_or_default();
            inline(&cell.replace('\n', " "), placeholders)
        });
        format!("| {} |", cells.collect::<Vec<_>>().join(" | "))
    };
    let mut lines = vec![row_line(&rows[0]), format!("|{}", " --- |".repeat(width))];
    lines.extend(rows[1..].iter().map(row_line));
    lines
}

/// A fenced code block of `text`, colored when the content type names a known language.
fn doc_string_lines(content_type: &str, text: &str) -> Vec<String> {
    let fence = "`".repeat(longest_run(text, '`').max(2) + 1);
    let language = doc_string_language(content_type).unwrap_or_default();
    let mut lines = vec![format!("{fence}{language}")];
    lines.extend(text.lines().map(str::to_owned));
    lines.push(fence);
    lines
}

/// The editor's name for a doc string's content type (`json`, `application/json`,
/// `application/ld+json`, `yml`), when it colors that language.
fn doc_string_language(content_type: &str) -> Option<&'static str> {
    let lowercase = content_type.trim().to_ascii_lowercase();
    let subtype = lowercase.split(';').next().unwrap_or_default();
    let subtype = subtype.rsplit(['/', '+']).next().unwrap_or_default().trim();
    let subtype = subtype.strip_prefix("x-").unwrap_or(subtype);
    if subtype.is_empty() {
        return None;
    }
    let by_name = editor_language(&format!("file.{subtype}"));
    if by_name != "text" {
        return Some(by_name);
    }
    KNOWN_LANGUAGES.into_iter().find(|known| *known == subtype)
}

/// Languages the editor colors, by the name a content type may use.
const KNOWN_LANGUAGES: [&str; 6] = [
    "javascript",
    "typescript",
    "markdown",
    "rust",
    "bash",
    "python",
];

/// `text` escaped, with each `<placeholder>` as inline code for `Placeholders::AsCode`.
fn inline(text: &str, placeholders: Placeholders) -> String {
    if placeholders == Placeholders::AsWritten {
        return escape(text);
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, placeholder, after)) = next_placeholder(rest) {
        out.push_str(&escape(before));
        out.push_str(&code_span(placeholder));
        rest = after;
    }
    out.push_str(&escape(rest));
    out
}

/// The text before the first `<name>` in `text`, that placeholder and the text after it.
fn next_placeholder(text: &str) -> Option<(&str, &str, &str)> {
    let mut from = 0;
    loop {
        let end = from + text[from..].find('>')?;
        // The "<" nearest the ">": a name holds no "<". One pass over the text.
        if let Some(open) = text[from..end].rfind('<')
            && end > from + open + 1
        {
            let start = from + open;
            return Some((&text[..start], &text[start..=end], &text[end + 1..]));
        }
        from = end + 1;
    }
}

/// Every ASCII punctuation character backslash-escaped: Markdown shows the text as written.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `text` as inline code, its fence longer than any backtick run in it.
fn code_span(text: &str) -> String {
    let fence = "`".repeat(longest_run(text, '`') + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

fn longest_run(text: &str, of: char) -> usize {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == of { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

#[cfg(test)]
mod tests;
