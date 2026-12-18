use super::*;

#[test]
fn an_empty_url_stays_empty() {
    assert_eq!(normalize_instance_url(""), "");
    assert_eq!(normalize_instance_url("   "), "");
}

#[test]
fn a_url_without_scheme_gets_https_and_loses_its_spaces() {
    assert_eq!(
        normalize_instance_url("  gitlab.com "),
        "https://gitlab.com"
    );
    assert_eq!(
        normalize_instance_url("gitlab.example.com:8443"),
        "https://gitlab.example.com:8443"
    );
}

#[test]
fn http_and_other_schemes_are_kept_lowercased_with_the_host() {
    assert_eq!(
        normalize_instance_url("http://GitLab.Example.com"),
        "http://gitlab.example.com"
    );
    assert_eq!(
        normalize_instance_url("HTTPS://gitlab.com"),
        "https://gitlab.com"
    );
}

#[test]
fn trailing_slashes_are_dropped() {
    assert_eq!(
        normalize_instance_url("https://gitlab.com///"),
        "https://gitlab.com"
    );
    assert_eq!(
        normalize_instance_url("https://example.com/gitlab/"),
        "https://example.com/gitlab"
    );
}

#[test]
fn page_and_api_paths_are_cut_but_a_subpath_stays() {
    for (input, expected) in [
        (
            "https://gitlab.com/-/profile/personal_access_tokens",
            "https://gitlab.com",
        ),
        ("https://gitlab.com/api/v4", "https://gitlab.com"),
        ("https://gitlab.com/api/v4/user", "https://gitlab.com"),
        (
            "https://example.com/gitlab/api/v4/",
            "https://example.com/gitlab",
        ),
        (
            "https://example.com/gitlab/-/merge_requests",
            "https://example.com/gitlab",
        ),
        (
            "https://gitlab.com/group/project",
            "https://gitlab.com/group/project",
        ),
        ("https://gitlab.com/api/v40", "https://gitlab.com/api/v40"),
        (
            "https://gitlab.com/Group/Project",
            "https://gitlab.com/Group/Project",
        ),
    ] {
        assert_eq!(normalize_instance_url(input), expected, "{input}");
    }
}

#[test]
fn normalizing_twice_changes_nothing() {
    for input in ["gitlab.com/", "http://A.b/c/-/d", "https://x.y/api/v4/"] {
        let once = normalize_instance_url(input);
        assert_eq!(normalize_instance_url(&once), once, "{input}");
    }
}

#[test]
fn the_token_field_needs_a_url_and_a_usable_store() {
    assert!(!TokenState::Missing.accepts_token(""));
    assert!(TokenState::Reading.accepts_token("https://gitlab.com"));
    assert!(TokenState::Stored.accepts_token("https://gitlab.com"));
    assert!(!TokenState::Unavailable("no D-Bus".into()).accepts_token("https://gitlab.com"));
}

#[test]
fn the_placeholder_says_whether_a_token_is_stored_never_which() {
    assert_eq!(
        TokenState::Stored.placeholder(),
        "Token stored: paste a new one to replace it"
    );
    assert_eq!(
        TokenState::Missing.placeholder(),
        "Paste a personal access token"
    );
    assert_eq!(
        TokenState::Unread.placeholder(),
        "Paste a personal access token"
    );
}

#[test]
fn the_description_names_the_state_and_the_last_failure() {
    let url = "https://gitlab.com";
    assert!(token_description("", &TokenState::Stored, None).starts_with("Set the GitLab URL"));
    assert!(token_description(url, &TokenState::Missing, None).ends_with("No token stored."));
    assert!(token_description(url, &TokenState::Stored, None).ends_with("A token is stored."));
    assert!(token_description(url, &TokenState::Reading, None).ends_with("credential store…"));
    let failed = token_description(url, &TokenState::Stored, Some("access denied"));
    assert!(failed.ends_with("A token is stored. Last change failed: access denied"));
}

#[test]
fn an_unavailable_store_is_named_with_its_error() {
    let text = token_description(
        "https://gitlab.com",
        &TokenState::Unavailable("no Secret Service".into()),
        None,
    );
    assert_eq!(
        text,
        "The system credential store is unavailable (no Secret Service). The token is never \
         written to a file."
    );
}
