//! The keywords of each spoken language Gherkin is written in, from Cucumber's official list
//! (`data/gherkin-languages.json`, MIT, see `data/LICENSE-GHERKIN`). The list is read once,
//! on first use.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use super::SectionKind;

const LANGUAGES: &str = include_str!("../../data/gherkin-languages.json");

/// The language of a file without a `# language:` header.
pub(super) const DEFAULT_LANGUAGE: &str = "en";

/// One language's keywords. Step keywords keep their trailing space when the language writes
/// one (`"Given "`, `"* "`); block keywords are followed by a colon in the file.
#[derive(Debug, Deserialize)]
pub(super) struct Dialect {
    /// The language's own name for itself (`"français"`).
    pub native: String,
    feature: Vec<String>,
    rule: Vec<String>,
    background: Vec<String>,
    scenario: Vec<String>,
    #[serde(rename = "scenarioOutline")]
    scenario_outline: Vec<String>,
    examples: Vec<String>,
    given: Vec<String>,
    when: Vec<String>,
    then: Vec<String>,
    and: Vec<String>,
    but: Vec<String>,
}

/// The keywords of the language `code` (`"fr"`), if Gherkin knows it.
pub(super) fn dialect(code: &str) -> Option<&'static Dialect> {
    static DIALECTS: OnceLock<HashMap<String, Dialect>> = OnceLock::new();
    DIALECTS
        .get_or_init(|| serde_json::from_str(LANGUAGES).unwrap_or_default())
        .get(code)
}

impl Dialect {
    /// The section `line` starts (its kind, keyword and name), when it is a header such as
    /// `Scenario: name`.
    pub fn header<'a>(&self, line: &'a str) -> Option<(SectionKind, &'a str, &'a str)> {
        self.sections().find_map(|(kind, keywords)| {
            let keyword = keywords.iter().find(|keyword| {
                line.strip_prefix(keyword.as_str())
                    .is_some_and(|rest| rest.starts_with(':'))
            })?;
            let (written, name) = line.split_at(keyword.len());
            Some((kind, written, name[1..].trim()))
        })
    }

    fn sections(&self) -> impl Iterator<Item = (SectionKind, &Vec<String>)> {
        [
            (SectionKind::Feature, &self.feature),
            (SectionKind::Rule, &self.rule),
            (SectionKind::Background, &self.background),
            (SectionKind::Scenario, &self.scenario),
            (SectionKind::Outline, &self.scenario_outline),
            (SectionKind::Examples, &self.examples),
        ]
        .into_iter()
    }

    /// The step keyword `line` starts with, as written, and the step's text; the longest
    /// keyword wins (`Et que ` over `Et `).
    pub fn step<'a>(&self, line: &'a str) -> Option<(&'a str, &'a str)> {
        let keyword = [&self.given, &self.when, &self.then, &self.and, &self.but]
            .into_iter()
            .flatten()
            .filter(|keyword| line.starts_with(keyword.as_str()))
            .max_by_key(|keyword| keyword.len())?;
        let (written, text) = line.split_at(keyword.len());
        Some((written, text.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_list_has_every_language_with_its_keywords() {
        let english = dialect("en").expect("English");
        assert_eq!(english.native, "English");
        assert_eq!(
            english.header("Scenario Outline: eating"),
            Some((SectionKind::Outline, "Scenario Outline", "eating"))
        );
        assert_eq!(english.step("Given I have 3"), Some(("Given ", "I have 3")));
        assert_eq!(english.step("* a thing"), Some(("* ", "a thing")));
        assert_eq!(english.step("Givenx"), None);
        let french = dialect("fr").expect("French");
        assert_eq!(
            french.step("Et que tout va bien"),
            Some(("Et que ", "tout va bien"))
        );
        assert_eq!(
            french.header("Plan du scénario: manger"),
            Some((SectionKind::Outline, "Plan du scénario", "manger"))
        );
        // Without a space after the keyword.
        let chinese = dialect("zh-CN").expect("Chinese");
        assert_eq!(chinese.step("假如我有3个"), Some(("假如", "我有3个")));
        assert!(dialect("xx").is_none());
    }

    #[test]
    fn a_keyword_counts_only_with_its_colon() {
        let english = dialect(DEFAULT_LANGUAGE).unwrap();
        assert_eq!(english.header("Scenario without colon"), None);
        assert_eq!(
            english.header("Examples:"),
            Some((SectionKind::Examples, "Examples", ""))
        );
        assert_eq!(
            english.header("Example: one"),
            Some((SectionKind::Scenario, "Example", "one"))
        );
    }
}
