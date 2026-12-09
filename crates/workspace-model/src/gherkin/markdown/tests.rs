use super::*;
use crate::gherkin::parse;

fn markdown(text: &str) -> String {
    page_markdown(&parse(text).unwrap())
}

#[test]
fn the_feature_has_its_tags_title_and_description() {
    assert_eq!(
        markdown("@web @v1.2\nFeature: Log in\n  As a user\n  I log in.\n\n  Then I work.\n"),
        "`@web` `@v1.2`\n\n# Feature: Log in\n\nAs a user\\\nI log in\\.\n\nThen I work\\."
    );
}

#[test]
fn a_scenario_is_a_card_with_its_steps_one_per_line() {
    let page = markdown(
        "Feature: f\n  @smoke\n  Scenario: Pay\n    A short story.\n    Given a cart\n    And \
         an item\n    * a coupon\n    Then it is paid\n",
    );
    let expected = [
        "# Feature: f",
        "",
        "> [!gherkin-scenario]",
        ">",
        "> `@smoke`",
        ">",
        "> ### Scenario: Pay",
        ">",
        "> A short story\\.",
        ">",
        "> **Given** a cart\\",
        "> **And** an item\\",
        "> **\\*** a coupon\\",
        "> **Then** it is paid",
    ];
    assert_eq!(page, expected.join("\n"));
}

#[test]
fn a_background_has_its_own_card_and_a_rule_is_a_heading() {
    let page = markdown(
        "Feature: f\nRule: Paying\n  Only paid orders ship.\n  Background:\n    Given a cart\n  \
         Example: one\n    When I pay\n",
    );
    let expected = [
        "# Feature: f",
        "",
        "## Rule: Paying",
        "",
        "Only paid orders ship\\.",
        "",
        "> [!gherkin-background]",
        ">",
        "> ### Background",
        ">",
        "> **Given** a cart",
        "",
        "> [!gherkin-scenario]",
        ">",
        "> ### Example: one",
        ">",
        "> **When** I pay",
    ];
    assert_eq!(page, expected.join("\n"));
}

#[test]
fn an_outline_card_holds_its_examples_and_shows_placeholders_as_code() {
    let page = markdown(
        "Feature: f\nScenario Outline: eat <n>\n  Given <start> cucumbers and a <b\n  \
         Examples: Few\n    | start | n |\n    | 12 | <x> |\n  @more\n  Examples:\n    | start |\n",
    );
    let expected = [
        "# Feature: f",
        "",
        "> [!gherkin-scenario]",
        ">",
        "> ### Scenario Outline: eat `<n>`",
        ">",
        "> **Given** `<start>` cucumbers and a \\<b",
        ">",
        "> #### Examples: Few",
        ">",
        "> | start | n |",
        "> | --- | --- |",
        "> | 12 | \\<x\\> |",
        ">",
        "> `@more`",
        ">",
        "> #### Examples",
        ">",
        "> | start |",
        "> | --- |",
    ];
    assert_eq!(page, expected.join("\n"));
}

#[test]
fn a_line_of_many_angle_brackets_is_read_in_one_pass() {
    let line = format!("{}x>", "<".repeat(200_000));
    let page = markdown(&format!(
        "Feature: f\nScenario Outline: s\n  Given {line}\n"
    ));
    assert!(page.ends_with("`<x>`"), "the last bracket opens the name");
    assert_eq!(page.matches("\\<").count(), 199_999);
}

#[test]
fn tables_escape_pipes_and_pad_short_rows() {
    let page = markdown("Feature: f\nScenario: s\n  Given x\n    | a \\| b | c\\nd |\n    | 1 |\n");
    let expected = [
        "> **Given** x",
        ">",
        "> | a \\| b | c d |",
        "> | --- | --- |",
        "> | 1 |  |",
    ];
    assert!(page.ends_with(&expected.join("\n")), "{page}");
}

#[test]
fn doc_strings_are_code_blocks_colored_by_content_type() {
    let page = markdown(
        "Feature: f\nScenario: s\n  Given x\n    \"\"\"application/json\n    {}\n    \"\"\"\n  \
         And y\n    ```unknown\n    has ``` inside\n    ```\n",
    );
    let expected = [
        "> **Given** x",
        ">",
        "> ```json",
        "> {}",
        "> ```",
        ">",
        "> **And** y",
        ">",
        "> ````",
        "> has ``` inside",
        "> ````",
    ];
    assert!(page.ends_with(&expected.join("\n")), "{page}");
}

#[test]
fn doc_string_languages_come_from_known_content_types() {
    assert_eq!(doc_string_language("json"), Some("json"));
    assert_eq!(doc_string_language("application/ld+json"), Some("json"));
    assert_eq!(
        doc_string_language("text/x-python; charset=utf-8"),
        Some("python")
    );
    assert_eq!(doc_string_language("yml"), Some("yaml"));
    assert_eq!(doc_string_language("javascript"), Some("javascript"));
    assert_eq!(doc_string_language("text/plain"), None);
    assert_eq!(doc_string_language(""), None);
    assert_eq!(doc_string_language("evil ```"), None);
}

#[test]
fn text_from_the_file_shows_as_written() {
    assert_eq!(
        escape("*a* <b> [c](d) # e_f `g`"),
        r"\*a\* \<b\> \[c\]\(d\) \# e\_f \`g\`"
    );
    assert_eq!(code_span("a`b"), "``a`b``");
    assert_eq!(code_span("`a"), "`` `a ``");
    let page = markdown("Feature: <b>x</b>\n  [!gherkin-scenario]\n");
    let expected = [r"# Feature: \<b\>x\<\/b\>", "", r"\[\!gherkin\-scenario\]"];
    assert_eq!(page, expected.join("\n"));
}

#[test]
fn a_keyword_ending_in_punctuation_keeps_its_bold_before_a_letter() {
    let page = markdown("# language: fr\nFonctionnalité: f\nScénario: s\n  Soit x\n  Et qu'il y");
    assert!(
        page.ends_with("> **Soit** x\\\n> **Et qu**\\'il y"),
        "{page}"
    );
}

#[test]
fn chinese_steps_have_no_space_after_their_keyword() {
    let page = markdown("# language: zh-CN\n功能: f\n场景: s\n  假如我有3个\n");
    assert!(page.ends_with("> **假如**我有3个"), "{page}");
}
