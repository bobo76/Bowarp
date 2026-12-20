use super::*;
use crate::gitlab::connection::Headers;

const URL: &str = "https://gitlab.example.com";

fn project(id: u64, path: &str) -> Project {
    Project {
        id,
        path: path.to_owned(),
        folder: None,
    }
}

fn lookup(path: &str) -> ProjectQuery {
    ProjectQuery::Lookup(path.to_owned())
}

#[test]
fn a_word_or_a_text_with_spaces_is_a_search() {
    assert_eq!(
        project_query("  bowarp ", URL),
        ProjectQuery::Search("bowarp".to_owned())
    );
    assert_eq!(
        project_query("my project / docs", URL),
        ProjectQuery::Search("my project / docs".to_owned())
    );
    assert_eq!(project_query("", URL), ProjectQuery::Search(String::new()));
}

#[test]
fn a_pasted_path_is_looked_up() {
    assert_eq!(project_query("group/project", URL), lookup("group/project"));
    assert_eq!(
        project_query(" /group/sub/project/ ", URL),
        lookup("group/sub/project")
    );
}

#[test]
fn a_project_url_of_this_instance_is_looked_up_by_its_path() {
    assert_eq!(
        project_query("https://gitlab.example.com/group/sub/project", URL),
        lookup("group/sub/project")
    );
    assert_eq!(
        project_query(
            "https://GitLab.Example.com/group/project/-/merge_requests/3?tab=diffs",
            URL
        ),
        lookup("group/project")
    );
    assert_eq!(
        project_query("https://gitlab.example.com/group/project.git", URL),
        lookup("group/project")
    );
    assert_eq!(
        project_query("gitlab.example.com/group/project#readme", URL),
        lookup("group/project")
    );
}

#[test]
fn an_ssh_remote_of_this_instance_is_looked_up() {
    assert_eq!(
        project_query("git@gitlab.example.com:group/project.git", URL),
        lookup("group/project")
    );
    assert_eq!(
        project_query("git@elsewhere.com:group/project.git", URL),
        ProjectQuery::OtherInstance
    );
}

#[test]
fn a_url_of_another_server_is_refused() {
    assert_eq!(
        project_query("https://gitlab.com/group/project", URL),
        ProjectQuery::OtherInstance
    );
    assert_eq!(
        project_query("https://gitlab.example.community/group/project", URL),
        ProjectQuery::OtherInstance
    );
}

#[test]
fn an_instance_under_a_subpath_keeps_it_out_of_the_project_path() {
    let url = "https://example.com/gitlab";
    assert_eq!(
        project_query("https://example.com/gitlab/group/project", url),
        lookup("group/project")
    );
    assert_eq!(
        project_query("https://example.com/other/group/project", url),
        ProjectQuery::OtherInstance
    );
}

#[test]
fn a_group_url_has_no_project_and_is_searched_as_typed() {
    let group = "https://gitlab.example.com/group";
    assert_eq!(
        project_query(group, URL),
        ProjectQuery::Search(group.to_owned())
    );
}

#[test]
fn requests_encode_the_text_and_the_path() {
    assert_eq!(encode("group/sub project"), "group%2Fsub%20project");
    assert_eq!(encode("a-b.c_d~é"), "a-b.c_d~%C3%A9");
    assert_eq!(
        search_path(""),
        "/api/v4/projects?membership=true&simple=true&order_by=last_activity_at\
         &search_namespaces=true&per_page=50"
    );
    assert!(search_path("my app").ends_with("&per_page=50&search=my%20app"));
    assert_eq!(
        lookup_path("group/project"),
        "/api/v4/projects/group%2Fproject"
    );
}

fn answer(status: u16, body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

#[test]
fn a_search_answer_lists_ids_and_paths() {
    let body = r#"[{"id":7,"name":"App","path_with_namespace":"group/app"},
                   {"id":9,"path_with_namespace":"group/sub/lib","extra":true}]"#;
    assert_eq!(
        search_answer(answer(200, body), URL),
        Ok(vec![project(7, "group/app"), project(9, "group/sub/lib")])
    );
    assert_eq!(search_answer(answer(200, "[]"), URL), Ok(Vec::new()));
}

#[test]
fn a_failed_search_says_why_as_the_connection_row_would() {
    assert_eq!(
        search_answer(answer(401, "{}"), URL),
        Err("Token rejected: wrong, expired or revoked".to_owned())
    );
    assert_eq!(
        search_answer(answer(200, "<html>"), URL),
        Err(
            "Not a GitLab server at https://gitlab.example.com: use the server's address, \
             not a project's"
                .to_owned()
        )
    );
    assert_eq!(
        search_answer(HttpOutcome::TimedOut, URL),
        Err("No answer from gitlab.example.com".to_owned())
    );
    assert_eq!(
        search_answer(HttpOutcome::Failed("refused".to_owned()), URL),
        Err("Unreachable: refused".to_owned())
    );
}

#[test]
fn a_lookup_finds_one_project_or_none() {
    let body = r#"{"id":3,"path_with_namespace":"Group/Project"}"#;
    assert_eq!(
        lookup_answer(answer(200, body), URL),
        Ok(Some(project(3, "Group/Project")))
    );
    assert_eq!(lookup_answer(answer(404, "{}"), URL), Ok(None));
    assert_eq!(
        lookup_answer(answer(500, ""), URL),
        Err("The server answered HTTP 500".to_owned())
    );
}

#[test]
fn subscribing_keeps_each_instance_sorted_and_once() {
    let mut subscriptions = Subscriptions::default();
    subscriptions.subscribe(URL, project(2, "group/zeta"));
    subscriptions.subscribe(URL, project(1, "Group/alpha"));
    subscriptions.subscribe(URL, project(1, "Group/alpha"));
    subscriptions.subscribe("https://other.example.com", project(2, "x/y"));
    assert_eq!(
        subscriptions.projects(URL),
        [project(1, "Group/alpha"), project(2, "group/zeta")]
    );
    assert!(subscriptions.is_subscribed("https://other.example.com", 2));
    subscriptions.remove(URL, 2);
    assert!(!subscriptions.is_subscribed(URL, 2));
    assert!(subscriptions.is_subscribed("https://other.example.com", 2));
}

#[test]
fn removing_the_last_project_of_an_instance_drops_it() {
    let mut subscriptions = Subscriptions::default();
    subscriptions.subscribe(URL, project(1, "a/b"));
    subscriptions.remove(URL, 1);
    assert_eq!(subscriptions, Subscriptions::default());
    subscriptions.remove(URL, 1);
}

#[test]
fn a_renamed_project_keeps_its_subscription_with_the_new_path() {
    let mut subscriptions = Subscriptions::default();
    subscriptions.subscribe(URL, project(1, "old/name"));
    let found = [project(1, "new/name"), project(5, "other/project")];
    assert!(subscriptions.has_new_paths(URL, &found));
    subscriptions.refresh_paths(URL, &found);
    assert_eq!(subscriptions.projects(URL), [project(1, "new/name")]);
    assert!(!subscriptions.has_new_paths(URL, &found));
}

#[test]
fn subscriptions_are_written_per_url_and_read_leniently() {
    let mut subscriptions = Subscriptions::default();
    subscriptions.subscribe(URL, project(1, "a/b"));
    let json = serde_json::to_string(&subscriptions).unwrap();
    assert_eq!(
        json,
        r#"{"https://gitlab.example.com":[{"id":1,"path":"a/b"}]}"#
    );
    let read: Subscriptions = serde_json::from_str(
        r#"{"https://gitlab.example.com":[{"id":1,"path":"a/b"},{"id":"x"},3],
            "https://broken.example.com":"nope"}"#,
    )
    .unwrap();
    assert_eq!(read, subscriptions);
}

#[test]
fn a_folder_is_kept_per_subscription_and_read_leniently() {
    let mut subscriptions = Subscriptions::default();
    subscriptions.subscribe(URL, project(1, "a/b"));
    subscriptions.set_folder(URL, 1, "  /src/b ");
    subscriptions.set_folder(URL, 2, "/src/none");
    assert_eq!(subscriptions.folder(URL, 1), Some("/src/b"));
    let json = serde_json::to_string(&subscriptions).unwrap();
    assert_eq!(
        json,
        r#"{"https://gitlab.example.com":[{"id":1,"path":"a/b","folder":"/src/b"}]}"#
    );
    let found = [project(1, "a/renamed")];
    subscriptions.refresh_paths(URL, &found);
    assert_eq!(
        subscriptions.folder(URL, 1),
        Some("/src/b"),
        "kept on a rename"
    );
    subscriptions.set_folder(URL, 1, " ");
    assert_eq!(subscriptions.folder(URL, 1), None);

    let read: Subscriptions = serde_json::from_str(
        r#"{"https://gitlab.example.com":[{"id":1,"path":"a/b","folder":7}]}"#,
    )
    .unwrap();
    assert_eq!(
        read.projects(URL),
        [project(1, "a/b")],
        "a bad folder is dropped"
    );
}

#[test]
fn hand_edited_subscriptions_are_sorted_by_path_on_read() {
    let read: Subscriptions = serde_json::from_str(
        r#"{"https://gitlab.example.com":[{"id":2,"path":"z/z"},{"id":1,"path":"a/a"}]}"#,
    )
    .unwrap();
    assert_eq!(read.projects(URL), [project(1, "a/a"), project(2, "z/z")]);
}

#[test]
fn an_ssh_url_with_a_port_or_a_url_with_a_user_names_this_instance() {
    assert_eq!(
        project_query("ssh://git@gitlab.example.com:2222/group/project.git", URL),
        lookup("group/project")
    );
    assert_eq!(
        project_query("https://me@gitlab.example.com/group/project", URL),
        lookup("group/project")
    );
    assert_eq!(
        project_query("ssh://git@gitlab.other.com:2222/group/project.git", URL),
        ProjectQuery::OtherInstance
    );
}

#[test]
fn an_instance_with_a_port_matches_its_https_and_ssh_urls() {
    let url = "https://gitlab.example.com:8443";
    assert_eq!(
        project_query("gitlab.example.com:8443/group/project", url),
        lookup("group/project")
    );
    assert_eq!(
        project_query("git@gitlab.example.com:group/project.git", url),
        lookup("group/project")
    );
    assert_eq!(
        project_query("https://gitlab.example.com:8443/group/project", url),
        lookup("group/project")
    );
}
