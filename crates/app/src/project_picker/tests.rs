use std::sync::Mutex;

use gpui_kit::component::Root;
use gpui_kit::{
    FocusHandle, Focusable, InteractiveElement, Render, TestAppContext, VisualTestContext,
};

use super::*;
use crate::gitlab_token::tests::MemoryStore;
use crate::gitlab_token::{CredentialStore, GitLabTokens};
use workspace_model::gitlab::connection::Headers;

const URL: &str = "https://gitlab.example.com";
const TOKEN: &str = "glpat-secret";
const PROJECTS: &str = r#"[{"id":1,"path_with_namespace":"group/app"},
                          {"id":2,"path_with_namespace":"group/lib"}]"#;

type Requests = Arc<Mutex<Vec<String>>>;

/// What has the keyboard before the picker opens.
struct Host {
    focus: FocusHandle,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().track_focus(&self.focus).size_full()
    }
}

struct Picker {
    cx: VisualTestContext,
    host: FocusHandle,
    requests: Requests,
}

/// A window whose host holds the keyboard, with a token stored for `URL` and GitLab answering
/// each request path through `answer`, recorded in `requests`.
fn setup(
    cx: &mut TestAppContext,
    answer: impl Fn(&str) -> HttpOutcome + Send + Sync + 'static,
) -> Picker {
    let requests = Requests::default();
    let seen = requests.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        settings_file::update(cx, |settings| settings.gitlab_url = URL.to_owned());
        let store = Arc::new(MemoryStore::default());
        store.write(URL, TOKEN).unwrap();
        cx.set_global(GitLabTokens::with_store(store));
        let fetch: Fetch = Arc::new(move |url, path, token| {
            assert_eq!((url, token), (URL, TOKEN));
            seen.lock().unwrap().push(path.to_owned());
            answer(path)
        });
        cx.set_global(gitlab_connection::GitLabFetch(fetch));
    });
    let host = std::cell::OnceCell::new();
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Host {
            focus: cx.focus_handle(),
        });
        host.set(view.read(cx).focus.clone()).ok();
        Root::new(view, window, cx)
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let host = host.into_inner().unwrap();
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&host, cx);
    });
    cx.run_until_parked();
    Picker { cx, host, requests }
}

fn ok(body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status: 200,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

fn listing(_: &str) -> HttpOutcome {
    ok(PROJECTS)
}

impl Picker {
    fn open(&mut self) -> Entity<ListState<ProjectDelegate>> {
        let list = self.cx.update(open_list).expect("the picker opens");
        self.cx.run_until_parked();
        list
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    /// Type `text` in the filter, then let the pause end.
    fn search(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
        self.cx.executor().advance_clock(DEBOUNCE);
        self.cx.run_until_parked();
    }

    fn found(&mut self, list: &Entity<ListState<ProjectDelegate>>) -> Found {
        self.cx
            .update(|_, cx| list.read(cx).delegate().found.clone())
    }

    fn subscribed(&mut self) -> Vec<Project> {
        self.cx.update(|_, cx| {
            let settings = settings_file::settings(cx);
            settings.gitlab_subscriptions.projects(URL).to_vec()
        })
    }

    fn dialog_open(&mut self) -> bool {
        self.cx.update(|window, cx| window.has_active_dialog(cx))
    }
}

fn project(id: u64, path: &str) -> Project {
    Project {
        id,
        path: path.to_owned(),
        folder: None,
    }
}

#[gpui::test]
fn opening_lists_the_users_projects_at_once_with_the_keyboard_in_the_filter(
    cx: &mut TestAppContext,
) {
    let mut picker = setup(cx, listing);
    let list = picker.open();
    assert_eq!(picker.requests(), [projects::search_path("")]);
    assert_eq!(
        picker.found(&list),
        Found::Projects(vec![project(1, "group/app"), project(2, "group/lib")])
    );
    picker.cx.update(|window, cx| {
        assert_eq!(list.read(cx).selected_index(), Some(IndexPath::new(0)));
        assert!(list.focus_handle(cx).is_focused(window));
    });
}

#[gpui::test]
fn typing_searches_once_after_the_pause(cx: &mut TestAppContext) {
    let mut picker = setup(cx, listing);
    picker.open();
    picker.cx.simulate_input("my a");
    picker.cx.run_until_parked();
    assert_eq!(picker.requests().len(), 1, "nothing sent while typing");
    picker.search("pp");
    assert_eq!(
        picker.requests(),
        [projects::search_path(""), projects::search_path("my app")]
    );
}

#[gpui::test]
fn enter_subscribes_then_unsubscribes_and_the_picker_stays_open(cx: &mut TestAppContext) {
    let mut picker = setup(cx, listing);
    picker.open();
    picker.cx.simulate_keystrokes("down enter");
    picker.cx.run_until_parked();
    assert_eq!(picker.subscribed(), [project(2, "group/lib")]);
    assert!(picker.dialog_open());
    picker.cx.simulate_keystrokes("enter");
    picker.cx.run_until_parked();
    assert_eq!(picker.subscribed(), []);
    assert!(picker.dialog_open());
}

#[gpui::test]
fn enter_before_the_search_ends_does_not_toggle_a_stale_row(cx: &mut TestAppContext) {
    let mut picker = setup(cx, |path| match path.starts_with("/api/v4/projects/") {
        true => ok(r#"{"id":9,"path_with_namespace":"other/team/tool"}"#),
        false => ok(PROJECTS),
    });
    picker.open();
    picker
        .cx
        .simulate_input("https://gitlab.example.com/other/team/tool");
    picker.cx.simulate_keystrokes("enter");
    picker.cx.run_until_parked();
    assert_eq!(
        picker.subscribed(),
        [],
        "the stale first row is not toggled"
    );
    picker.cx.executor().advance_clock(DEBOUNCE);
    picker.cx.run_until_parked();
    picker.cx.simulate_keystrokes("enter");
    picker.cx.run_until_parked();
    assert_eq!(picker.subscribed(), [project(9, "other/team/tool")]);
}

#[gpui::test]
fn a_pasted_project_url_is_looked_up_by_its_path(cx: &mut TestAppContext) {
    let mut picker = setup(cx, |path| match path.starts_with("/api/v4/projects/") {
        true => ok(r#"{"id":9,"path_with_namespace":"other/team/tool"}"#),
        false => ok("[]"),
    });
    let list = picker.open();
    picker.search("https://gitlab.example.com/other/team/tool/-/tree/main");
    assert_eq!(
        picker.requests().last().unwrap(),
        "/api/v4/projects/other%2Fteam%2Ftool"
    );
    assert_eq!(
        picker.found(&list),
        Found::Projects(vec![project(9, "other/team/tool")])
    );
    picker.cx.simulate_keystrokes("enter");
    picker.cx.run_until_parked();
    assert_eq!(picker.subscribed(), [project(9, "other/team/tool")]);
}

#[gpui::test]
fn a_path_gitlab_does_not_know_says_so(cx: &mut TestAppContext) {
    let mut picker = setup(cx, |path| match path.starts_with("/api/v4/projects/") {
        true => HttpOutcome::Answer {
            status: 404,
            body: "{}".to_owned(),
            headers: Headers::default(),
        },
        false => ok("[]"),
    });
    let list = picker.open();
    picker.search("group/missing");
    assert_eq!(
        picker.found(&list),
        Found::Missing("group/missing".to_owned())
    );
    let text = picker
        .cx
        .update(|_, cx| list.read(cx).delegate().empty_text());
    assert_eq!(text, "No project at group/missing, or you can't see it.");
}

#[gpui::test]
fn a_url_of_another_server_sends_nothing(cx: &mut TestAppContext) {
    let mut picker = setup(cx, listing);
    let list = picker.open();
    picker.search("https://gitlab.com/group/project");
    assert_eq!(picker.requests().len(), 1);
    assert_eq!(picker.found(&list), Found::OtherInstance);
}

#[gpui::test]
fn without_a_token_nothing_is_sent(cx: &mut TestAppContext) {
    let mut picker = setup(cx, listing);
    picker
        .cx
        .update(|_, cx| cx.set_global(GitLabTokens::with_store(Arc::new(MemoryStore::default()))));
    let list = picker.open();
    assert!(picker.requests().is_empty());
    assert_eq!(
        picker.found(&list),
        Found::Failed("No token stored".to_owned())
    );
}

#[gpui::test]
fn a_failed_search_shows_why(cx: &mut TestAppContext) {
    let mut picker = setup(cx, |_| HttpOutcome::Failed("connection refused".to_owned()));
    let list = picker.open();
    let text = picker
        .cx
        .update(|_, cx| list.read(cx).delegate().empty_text());
    assert_eq!(
        text,
        "Couldn't search GitLab: Unreachable: connection refused"
    );
}

#[gpui::test]
fn escape_closes_it_with_the_keyboard_back_and_stops_the_pending_search(cx: &mut TestAppContext) {
    let mut picker = setup(cx, listing);
    picker.open();
    picker.cx.simulate_input("lib");
    picker.cx.simulate_keystrokes("escape");
    picker.cx.run_until_parked();
    picker.cx.executor().advance_clock(DEBOUNCE * 2);
    picker.cx.run_until_parked();
    assert!(!picker.dialog_open());
    assert_eq!(picker.requests().len(), 1, "the typed search never ran");
    let host = picker.host.clone();
    picker
        .cx
        .update(|window, _| assert!(host.is_focused(window)));
}

#[gpui::test]
fn a_renamed_subscribed_project_takes_its_new_path(cx: &mut TestAppContext) {
    let mut picker = setup(cx, listing);
    picker.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings
                .gitlab_subscriptions
                .subscribe(URL, project(1, "old/app"))
        })
    });
    picker.open();
    assert_eq!(picker.subscribed(), [project(1, "group/app")]);
}

#[gpui::test]
fn no_url_opens_nothing(cx: &mut TestAppContext) {
    let mut picker = setup(cx, listing);
    picker
        .cx
        .update(|_, cx| settings_file::update(cx, |settings| settings.gitlab_url.clear()));
    assert!(picker.cx.update(open_list).is_none());
    assert!(!picker.dialog_open());
}
