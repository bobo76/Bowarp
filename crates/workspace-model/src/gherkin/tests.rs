use super::*;

fn text(line: &str) -> Block {
    Block::Text(line.to_owned())
}

fn step(keyword: &str, text: &str) -> Block {
    Block::Step {
        keyword: keyword.to_owned(),
        text: text.to_owned(),
    }
}

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|cell| (*cell).to_owned()).collect()
}

fn section(kind: SectionKind, keyword: &str, name: &str, body: Vec<Block>) -> Section {
    Section {
        kind,
        tags: Vec::new(),
        keyword: keyword.to_owned(),
        name: name.to_owned(),
        body,
    }
}

#[test]
fn a_feature_has_its_description_paragraphs() {
    let feature =
        parse("Feature: Login\n  As a user\n  I want to log in\n\n  So that I can work\n").unwrap();
    assert_eq!(feature.language, None);
    assert_eq!(
        feature.sections,
        vec![section(
            SectionKind::Feature,
            "Feature",
            "Login",
            vec![
                text("As a user\nI want to log in"),
                text("So that I can work")
            ]
        )]
    );
}

#[test]
fn sections_follow_in_file_order_with_their_tags_and_steps() {
    let feature = parse(
        "@web @slow # a comment\nFeature: Shop\n\nRule: Paying\n  Background:\n    \
         Given a cart\n\n  @happy\n  Scenario: Pay\n    When I pay\n    And I wait\n    \
         But not long\n    * done\n    Then it is paid\n",
    )
    .unwrap();
    let kinds: Vec<_> = feature
        .sections
        .iter()
        .map(|s| (s.kind, s.name.as_str()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (SectionKind::Feature, "Shop"),
            (SectionKind::Rule, "Paying"),
            (SectionKind::Background, ""),
            (SectionKind::Scenario, "Pay"),
        ]
    );
    assert_eq!(feature.sections[0].tags, vec!["@web", "@slow"]);
    assert_eq!(feature.sections[3].tags, vec!["@happy"]);
    assert_eq!(feature.sections[2].body, vec![step("Given ", "a cart")]);
    assert_eq!(
        feature.sections[3].body,
        vec![
            step("When ", "I pay"),
            step("And ", "I wait"),
            step("But ", "not long"),
            step("* ", "done"),
            step("Then ", "it is paid"),
        ]
    );
}

#[test]
fn an_outline_has_its_examples_with_their_tags_and_tables() {
    let feature = parse(
        "Feature: Eat\n  Scenario Outline: eating <n>\n    \
         Given there are <start> cucumbers\n\n    @fast\n    Examples: Few\n      \
         Just a few.\n      | start | eat |\n      | 12    | 5   |\n",
    )
    .unwrap();
    assert_eq!(feature.sections[1].kind, SectionKind::Outline);
    assert_eq!(feature.sections[1].keyword, "Scenario Outline");
    let examples = &feature.sections[2];
    assert_eq!(examples.kind, SectionKind::Examples);
    assert_eq!(examples.tags, vec!["@fast"]);
    assert_eq!(
        examples.body,
        vec![
            text("Just a few."),
            Block::Table(vec![row(&["start", "eat"]), row(&["12", "5"])]),
        ]
    );
}

#[test]
fn table_cells_read_escapes() {
    assert_eq!(
        table_cells(r"| a \| b | c \\ d | e\nf | g\x |"),
        row(&["a | b", r"c \ d", "e\nf", r"g\x"])
    );
    // Text after the last pipe is not a cell; an empty cell is one.
    assert_eq!(table_cells("| a || b | trailing"), row(&["a", "", "b"]));
    assert_eq!(table_cells("|"), Vec::<String>::new());
}

#[test]
fn a_step_table_follows_its_step() {
    let feature =
        parse("Feature: f\nScenario: s\n  Given users:\n    | name |\n    | Ann  |\n").unwrap();
    assert_eq!(
        feature.sections[1].body,
        vec![
            step("Given ", "users:"),
            Block::Table(vec![row(&["name"]), row(&["Ann"])]),
        ]
    );
}

#[test]
fn doc_strings_keep_their_text_and_content_type() {
    let feature = parse(
        "Feature: f\nScenario: s\n  Given a body\n    \"\"\"json\n    {\n      \
         \"a\": 1\n    }\n    # not a comment\n    \\\"\\\"\\\"\n    \"\"\"\n  \
         And a note\n    ```\n    one\n    ```\n",
    )
    .unwrap();
    assert_eq!(
        feature.sections[1].body,
        vec![
            step("Given ", "a body"),
            Block::DocString {
                content_type: "json".to_owned(),
                text: "{\n  \"a\": 1\n}\n# not a comment\n\"\"\"".to_owned(),
            },
            step("And ", "a note"),
            Block::DocString {
                content_type: String::new(),
                text: "one".to_owned(),
            },
        ]
    );
}

#[test]
fn a_doc_string_left_open_ends_with_the_file() {
    let feature = parse("Feature: f\nScenario: s\n  Given x\n    \"\"\"\n    open").unwrap();
    assert_eq!(
        feature.sections[1].body[1],
        Block::DocString {
            content_type: String::new(),
            text: "open".to_owned(),
        }
    );
}

#[test]
fn comments_are_left_out() {
    let feature =
        parse("# top\nFeature: f\n  # inside\n  Scenario: s\n    # here\n    Given x\n").unwrap();
    assert_eq!(feature.sections[0].body, vec![]);
    assert_eq!(feature.sections[1].body, vec![step("Given ", "x")]);
}

#[test]
fn a_language_header_picks_the_keywords() {
    let feature = parse(
        "# language: fr\nFonctionnalité: Panier\n  Scénario: Payer\n    Soit un panier\n    \
         Et qu'il est plein\n",
    )
    .unwrap();
    assert_eq!(feature.language.as_deref(), Some("Français"));
    assert_eq!(feature.sections[0].keyword, "Fonctionnalité");
    assert_eq!(
        feature.sections[1].body,
        vec![step("Soit ", "un panier"), step("Et qu'", "il est plein")]
    );
    // English keywords are text in French.
    let french = parse("#language:fr\nFonctionnalité: f\nScénario: s\n  Given x\n").unwrap();
    assert_eq!(french.sections[1].body, vec![text("Given x")]);
    assert_eq!(parse("# language: en\nFeature: f").unwrap().language, None);
}

#[test]
fn a_language_header_counts_only_before_the_first_line_of_content() {
    let feature = parse("Feature: f\n# language: fr\n").unwrap();
    assert_eq!(feature.language, None);
}

#[test]
fn an_unknown_language_or_no_feature_line_is_not_read() {
    assert_eq!(
        parse("# language: xx\nFeature: f"),
        Err(Unreadable::UnknownLanguage("xx".to_owned()))
    );
    assert_eq!(
        Unreadable::UnknownLanguage("xx".to_owned()).to_string(),
        "Unknown Gherkin language 'xx': shown as written"
    );
    assert_eq!(parse(""), Err(Unreadable::NoFeature));
    assert_eq!(parse("Scenario: s\n  Given x"), Err(Unreadable::NoFeature));
    assert_eq!(
        Unreadable::NoFeature.to_string(),
        "Not a Gherkin feature: no Feature line."
    );
}

#[test]
fn stray_lines_stay_as_text_where_they_fall() {
    let feature = parse(
        "Before it all\nFeature: f\n  Scenario: s\n    Given x\n    \
         oops not a step\n    @lost\n    Given y\n",
    )
    .unwrap();
    assert_eq!(feature.sections[0].body, vec![text("Before it all")]);
    assert_eq!(
        feature.sections[1].body,
        vec![
            step("Given ", "x"),
            text("oops not a step"),
            text("@lost"),
            step("Given ", "y"),
        ]
    );
    // Steps and tables count only in a Background, Scenario or Outline.
    let feature = parse("Feature: f\n  Given this is prose\n  | not a table |\n").unwrap();
    assert_eq!(
        feature.sections[0].body,
        vec![text("Given this is prose\n| not a table |")]
    );
}

#[test]
fn a_doc_string_delimiter_outside_a_step_is_text() {
    let feature = parse(
        "Feature: f\n  ```\n  not code\n  Scenario: s\n    \"\"\"\n    Given x\n    \
         @tag\n    ```\n    Given y\n",
    )
    .unwrap();
    assert_eq!(
        feature.sections[0].body,
        vec![text("```\nnot code")],
        "a fence in the Feature's description"
    );
    assert_eq!(
        feature.sections[1].body,
        vec![
            text("\"\"\""),
            step("Given ", "x"),
            text("@tag"),
            text("```"),
            step("Given ", "y"),
        ],
        "before the first step and after tags"
    );
}

#[test]
fn an_unclosed_doc_string_after_a_step_still_ends_with_the_file() {
    let feature = parse("Feature: f\n  Scenario: s\n    Given x\n    ```\n    Given y\n").unwrap();
    assert_eq!(
        feature.sections[1].body[1],
        Block::DocString {
            content_type: String::new(),
            text: "Given y".to_owned(),
        }
    );
}

#[test]
fn page_has_the_markdown_and_the_language() {
    let page = page("# language: de\nFunktionalität: f\n").unwrap();
    assert_eq!(page.language.as_deref(), Some("Deutsch"));
    assert_eq!(page.markdown, r"# Funktionalität: f");
}

#[test]
fn a_byte_order_mark_before_the_feature_is_ignored() {
    let text = "\u{feff}Feature: Login\n  Scenario: Ok\n    Given a user\n";
    assert_eq!(parse(text).unwrap(), parse(&text[3..]).unwrap());
}
