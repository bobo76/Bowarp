use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Root;
use gpui_kit::{
    AppContext, Bounds, Entity, Hsla, Modifiers, MouseButton, Pixels, Rgba,
    StatefulInteractiveElement, StyleRefinement, TestAppContext, VisualTestContext, size,
};
use workspace_model::gitlab::approvals::approvals_path;
use workspace_model::gitlab::connection::{self, Headers, HttpOutcome};
use workspace_model::gitlab::merge_requests::{MergeRequest, Sections};
use workspace_model::gitlab::projects::Project;
use workspace_model::gitlab::reminder_hold::ReminderHold;
use workspace_model::gitlab::review_state::ReviewState;
use workspace_model::{UiTheme, contrast_ratio};

use super::*;
use crate::gitlab_connection::{Fetch, GitLabFetch};
use crate::gitlab_token::CredentialStore;
use crate::gitlab_token::tests::MemoryStore;
use crate::sidebar;
use workspace_model::gitlab::agent_prompt::{AgentRun, PromptSlot};

const URL: &str = "https://gitlab.example.com";
const TOKEN: &str = "glpat-secret";
const USER: &str = r#"{"id":1,"username":"ada","name":"Ada"}"#;

/// GitLab's answers by path (404 otherwise), and how many requests were made.
#[derive(Clone, Default)]
struct Server {
    replies: Arc<Mutex<HashMap<String, HttpOutcome>>>,
    asked: Arc<Mutex<usize>>,
}

impl Server {
    fn reply(&self, path: &str, outcome: HttpOutcome) {
        self.replies
            .lock()
            .unwrap()
            .insert(path.to_owned(), outcome);
    }

    fn asked(&self) -> usize {
        *self.asked.lock().unwrap()
    }

    fn fetch(&self) -> Fetch {
        let server = self.clone();
        Arc::new(move |_, path, _| {
            *server.asked.lock().unwrap() += 1;
            let replies = server.replies.lock().unwrap();
            replies
                .get(path)
                .cloned()
                .unwrap_or(HttpOutcome::Failed("refused".to_owned()))
        })
    }
}

fn ok(body: String) -> HttpOutcome {
    HttpOutcome::Answer {
        status: 200,
        body,
        headers: Headers::default(),
    }
}

fn merge_request(iid: u64, author: u64) -> String {
    format!(
        r#"{{"iid":{iid},"title":"MR {iid}","web_url":"{URL}/g/a/-/merge_requests/{iid}",
            "author":{{"id":{author},"name":"User {author}"}},"draft":false,
            "created_at":"2026-12-01T10:00:00Z","updated_at":"2026-12-0{iid}T10:00:00Z"}}"#
    )
}

fn lists(server: &Server, requests: &[String]) {
    server.reply(connection::USER_PATH, ok(USER.to_owned()));
    let list = format!("[{}]", requests.join(","));
    server.reply(&merge_requests::list_path(3, 1), ok(list));
}

struct Harness {
    cx: VisualTestContext,
    page: Entity<MergeRequestsPage>,
    server: Server,
    /// The clicks that nothing in the page stopped.
    bubbled_clicks: Rc<Cell<usize>>,
}

/// The page in an element that counts the clicks reaching it: a row's click does, a click its
/// button stops before the row doesn't.
struct ClickCounter {
    page: Entity<MergeRequestsPage>,
    clicks: Rc<Cell<usize>>,
}

impl Render for ClickCounter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        div()
            .id("click-counter")
            .size_full()
            .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
            // Cached as in the workspace, so a change that doesn't redraw it shows here.
            .child(
                self.page
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
    }
}

/// The page shown and focused, connected with project 3 subscribed, GitLab answering through
/// `server`.
fn open(cx: &mut TestAppContext, server: Server) -> Harness {
    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        settings_file::update(cx, |settings| {
            settings.gitlab_url = URL.to_owned();
            let project = Project {
                id: 3,
                path: "group/app".to_owned(),
                folder: None,
            };
            settings.gitlab_subscriptions.subscribe(URL, project);
        });
        let store = Arc::new(MemoryStore::default());
        store.write(URL, TOKEN).unwrap();
        cx.set_global(GitLabTokens::with_store(store));
        cx.set_global(GitLabFetch(server.fetch()));
    });
    let page = std::cell::OnceCell::new();
    let bubbled_clicks = Rc::new(Cell::new(0));
    let clicks = bubbled_clicks.clone();
    let window = cx.add_window(|window, cx| {
        let view = cx.new(MergeRequestsPage::new);
        page.set(view.clone()).ok();
        let counter = cx.new(|_| ClickCounter { page: view, clicks });
        Root::new(counter, window, cx)
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let page = page.into_inner().unwrap();
    cx.update(|window, cx| {
        window.activate_window();
        page.update(cx, |page, cx| page.show(cx));
        merge_request_poller::start(cx);
        let focus = page.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
    });
    cx.run_until_parked();
    Harness {
        cx,
        page,
        server,
        bubbled_clicks,
    }
}

impl Harness {
    fn press(&mut self, keys: &str) {
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn selected(&mut self) -> Option<(u64, u64)> {
        let page = self.page.clone();
        self.cx.update(|_, cx| page.read(cx).selected)
    }

    fn drawn(&mut self, selector: &'static str) -> bool {
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
        self.cx.debug_bounds(selector).is_some()
    }

    fn bounds(&mut self, selector: &'static str) -> Bounds<Pixels> {
        assert!(self.drawn(selector), "{selector}");
        self.cx.debug_bounds(selector).unwrap()
    }

    fn click(&mut self, selector: &'static str) {
        let at = self.bounds(selector).center();
        self.cx.simulate_click(at, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// The keyboard on nothing, as if it were outside the page.
    fn blur(&mut self) {
        self.cx.update(|window, cx| window.blur(cx));
        assert!(!page_focused(self));
    }
}

#[gpui::test]
fn the_lists_show_with_the_update_time(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[merge_request(1, 1), merge_request(2, 2)]);
    let mut h = open(cx, server);
    let view = h.cx.update(|_, cx| merge_request_poller::view(cx));
    assert!(view.listed);
    assert_eq!(
        (view.sections.mine.len(), view.sections.to_review.len()),
        (1, 1)
    );
    if cfg!(debug_assertions) {
        assert!(h.drawn("merge-request-0") && h.drawn("merge-request-1"));
        assert!(h.drawn("merge-requests-updated"));
        assert!(h.drawn("merge-request-age-0") && h.drawn("merge-request-age-1"));
        assert!(h.drawn("merge-request-state-0") && h.drawn("merge-request-state-1"));
        assert!(h.drawn("merge-request-group-0") && h.drawn("merge-request-group-1"));
        assert!(!h.drawn("merge-requests-banner"));
        assert!(!h.drawn("merge-requests-message"));
    }
}

#[gpui::test]
fn keys_move_through_both_sections_and_enter_opens(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(
        &server,
        &[
            merge_request(1, 1),
            merge_request(2, 2),
            merge_request(3, 2),
        ],
    );
    let mut h = open(cx, server);
    h.press("down");
    assert_eq!(h.selected(), Some((3, 1)));
    h.press("down");
    assert_eq!(h.selected(), Some((3, 2)), "from Mine into To review");
    h.press("end");
    assert_eq!(h.selected(), Some((3, 3)));
    h.press("pageup");
    assert_eq!(h.selected(), Some((3, 1)));
    h.press("enter");
    assert_eq!(
        h.cx.opened_url().as_deref(),
        Some(&*format!("{URL}/g/a/-/merge_requests/1"))
    );
}

fn row(project_id: u64, iid: u64) -> MergeRequest {
    MergeRequest {
        project_id,
        project_path: format!("g/p{project_id}"),
        iid,
        title: String::new(),
        web_url: String::new(),
        source_branch: String::new(),
        from_fork: false,
        author_id: 2,
        author: String::new(),
        reviewers: Vec::new(),
        draft: false,
        created: 0,
        updated_at: String::new(),
        updated: 0,
        review: ReviewState::Unknown,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
        merge: None,
    }
}

#[test]
fn child_index_counts_the_section_and_project_headers() {
    let sections = Sections {
        mine: vec![row(3, 1), row(4, 1)],
        to_review: vec![row(3, 2), row(3, 3), row(5, 1)],
        hidden_drafts: 0,
    };
    // Mine, p3, !1, p4, !1, To review, p3, !2, !3, p5, !1
    let children: Vec<usize> = (0..5).map(|i| list::child_index(i, &sections)).collect();
    assert_eq!(children, vec![2, 4, 7, 8, 10]);
    let no_mine = Sections {
        mine: Vec::new(),
        ..sections
    };
    // Mine, its empty line, To review, p3, !2, ...
    assert_eq!(list::child_index(0, &no_mine), 4);
}

#[gpui::test]
fn r_refreshes_at_once(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[]);
    let mut h = open(cx, server);
    let before = h.server.asked();
    h.press("r");
    assert_eq!(h.server.asked(), before + 2);
}

#[gpui::test]
fn a_click_selects_and_opens_and_a_right_click_selects(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[merge_request(1, 2), merge_request(2, 2)]);
    let mut h = open(cx, server);
    if !cfg!(debug_assertions) {
        return;
    }
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let second = h.cx.debug_bounds("merge-request-1").unwrap().center();
    h.cx.simulate_click(second, Modifiers::none());
    assert_eq!(h.selected(), Some((3, 2)));
    assert_eq!(
        h.cx.opened_url().as_deref(),
        Some(&*format!("{URL}/g/a/-/merge_requests/2"))
    );
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let first = h.cx.debug_bounds("merge-request-0").unwrap().center();
    h.cx.simulate_mouse_down(first, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.run_until_parked();
    assert_eq!(h.selected(), Some((3, 1)));
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_open_button_opens_once_and_marks_read_like_the_row(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_new(cx, "open-button");
    assert_eq!(new_count(&mut h), 1);
    h.blur();
    h.click("merge-request-open-1");
    let second = format!("{URL}/g/a/-/merge_requests/2");
    assert_eq!(h.cx.opened_url(), Some(second));
    assert_eq!(h.bubbled_clicks.get(), 0, "the row didn't get the click");
    assert_eq!((new_count(&mut h), h.selected()), (0, Some((3, 2))));
    assert!(page_focused(&mut h));
    h.press("up");
    assert_eq!(h.selected(), Some((3, 1)), "the arrows still work");

    h.click("merge-request-title-0");
    let first = format!("{URL}/g/a/-/merge_requests/1");
    assert_eq!(h.cx.opened_url(), Some(first));
    assert_eq!(h.bubbled_clicks.get(), 1, "one click on the row");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn a_right_click_on_the_open_button_opens_the_rows_menu(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[merge_request(1, 2), merge_request(2, 2)]);
    let mut h = open(cx, server);
    h.blur();
    let button = h.bounds("merge-request-open-1").center();
    h.cx.simulate_mouse_down(button, MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(button, MouseButton::Right, Modifiers::none());
    h.cx.run_until_parked();
    assert_eq!((h.selected(), h.cx.opened_url()), (Some((3, 2)), None));
    // Open in browser.
    h.press("down enter");
    let second = format!("{URL}/g/a/-/merge_requests/2");
    assert_eq!(h.cx.opened_url(), Some(second));
    assert!(
        page_focused(&mut h),
        "the menu gives the keyboard to the page"
    );
}

/// The opaque `color` as 0xRRGGBB.
fn hex_of(color: Hsla) -> u32 {
    u32::from(Rgba::from(color)) >> 8
}

#[gpui::test]
fn the_open_buttons_hover_and_press_show_on_every_row_in_every_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
    });
    for ui_theme in [UiTheme::Light, UiTheme::Sepia, UiTheme::Dark] {
        cx.update(|cx| settings_file::update(cx, |settings| settings.ui_theme = ui_theme));
        cx.update(|cx| {
            let (hover, pressed) = list::open_button_tints(cx);
            let theme = cx.theme();
            let rows = [
                ("plain", theme.background),
                ("hovered", sidebar::hover_background(cx)),
                ("selected", theme.sidebar_accent),
            ];
            for (name, row) in rows {
                let hovered = hex_of(row.blend(hover));
                let ratio = contrast_ratio(hex_of(row), hovered);
                assert!(ratio >= 1.1, "hover, {ui_theme:?} {name} row: {ratio}");
                let ratio = contrast_ratio(hovered, hex_of(row.blend(pressed)));
                assert!(ratio >= 1.05, "press, {ui_theme:?} {name} row: {ratio}");
            }
        });
    }
}

/// How many elements Tab stops on.
fn tab_stops(h: &mut Harness) -> usize {
    let mut stops = Vec::new();
    for _ in 0..12 {
        h.press("tab");
        let focused = h.cx.update(|window, cx| window.focused(cx)).unwrap();
        if !stops.contains(&focused) {
            stops.push(focused);
        }
    }
    stops.len()
}

#[gpui::test]
fn tab_does_not_stop_on_the_rows(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[]);
    let mut h = open(cx, server.clone());
    let without_rows = tab_stops(&mut h);
    assert!(without_rows > 1, "the header's buttons");
    lists(&server, &[merge_request(1, 1), merge_request(2, 2)]);
    h.cx.update(|_, cx| merge_request_poller::refresh(cx));
    h.cx.run_until_parked();
    end_busy(&mut h);
    let view = h.cx.update(|_, cx| merge_request_poller::view(cx));
    assert_eq!(view.sections.len(), 2);
    assert_eq!(tab_stops(&mut h), without_rows);
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_open_button_sits_between_the_mark_and_the_title(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "open-button-place");
    let long_title = format!("\"title\":\"{}\"", "long ".repeat(60));
    let new = merge_request(2, 2).replace("\"title\":\"MR 2\"", &long_title);
    let server = h.server.clone();
    lists(&server, &[merge_request(1, 2), new]);
    h.press("r");
    h.cx.simulate_resize(size(px(420.), px(600.)));

    let row = h.bounds("merge-request-1");
    let button = h.bounds("merge-request-open-1");
    let title = h.bounds("merge-request-title-1");
    let detail = h.bounds("merge-request-detail-1");
    assert_eq!(button.left(), row.left() + px(16.));
    assert_eq!(button.size, size(px(20.), px(20.)));
    assert_eq!(title.left(), button.right() + px(8.));
    assert_eq!(detail.left(), title.left());
    assert!(button.bottom() <= detail.top());
    assert!(
        title.size.height >= button.size.height,
        "the row isn't taller"
    );
    let state = h.bounds("merge-request-state-1");
    assert!(title.right() < state.left() && state.right() <= row.right());

    let dot = h.bounds("merge-request-new-1");
    assert_eq!(dot.center().x, row.left() + px(8.));
    assert_eq!(dot.center().y, title.center().y);
    let clock = h.bounds("merge-request-reminder-0");
    let first_title = h.bounds("merge-request-title-0");
    assert_eq!(clock.center().x, row.left() + px(8.));
    assert_eq!(clock.center().y, first_title.center().y);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_click_marks_the_merge_request_read_until_its_last_update(cx: &mut TestAppContext) {
    use workspace_model::gitlab::seen::SeenFile;

    let dir = std::env::temp_dir().join(format!("agentws-page-click-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("merge_requests.json");
    cx.update(|cx| merge_request_poller::use_seen_file(SeenFile::new(path.clone()), cx));
    let server = Server::default();
    lists(&server, &[merge_request(1, 2)]);
    let mut h = open(cx, server.clone());
    let updated = "2026-12-08T10:00:00Z";
    let moved_on =
        merge_request(1, 2).replace("2026-12-01T10:00:00Z\"}", &format!("{updated}\"}}"));
    lists(&server, &[moved_on]);
    h.press("r");
    if !cfg!(debug_assertions) {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let row = h.cx.debug_bounds("merge-request-0").unwrap().center();
    h.cx.simulate_click(row, Modifiers::none());
    h.cx.run_until_parked();
    let seen = SeenFile::new(path.clone())
        .load()
        .unwrap()
        .seen(URL, (3, 1))
        .cloned()
        .unwrap();
    assert_eq!(seen.read, merge_requests::seconds(updated));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The page with merge_requests.json in a temp dir: MR !1 seen at the first poll, then !2 by
/// someone else listed at a refresh, so !2 (To review's second row) has something new.
fn open_with_new(cx: &mut TestAppContext, name: &str) -> (Harness, std::path::PathBuf) {
    use workspace_model::gitlab::seen::SeenFile;

    let dir = std::env::temp_dir().join(format!("agentws-page-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("merge_requests.json");
    cx.update(|cx| merge_request_poller::use_seen_file(SeenFile::new(path), cx));
    let server = Server::default();
    lists(&server, &[merge_request(1, 2)]);
    let mut h = open(cx, server.clone());
    lists(&server, &[merge_request(1, 2), merge_request(2, 2)]);
    h.press("r");
    (h, dir)
}

fn new_count(h: &mut Harness) -> usize {
    h.cx.update(|_, cx| merge_request_poller::new_count(cx))
}

#[gpui::test]
fn a_new_merge_request_shows_a_dot_on_its_row_and_its_header(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_new(cx, "new-dot");
    let view = h.cx.update(|_, cx| merge_request_poller::view(cx));
    assert_eq!(view.new_keys.iter().copied().collect::<Vec<_>>(), [(3, 2)]);
    assert_eq!(new_count(&mut h), 1);
    if cfg!(debug_assertions) {
        // To review: p3's header above !1 (row 0), then !2 (row 1).
        assert!(h.drawn("merge-request-new-1") && !h.drawn("merge-request-new-0"));
        assert!(h.drawn("merge-request-group-new-0"));
    }
    h.press("down");
    h.press("enter");
    assert_eq!(new_count(&mut h), 1, "opening !1 leaves !2 new");
    h.press("down");
    h.press("enter");
    assert_eq!(new_count(&mut h), 0);
    if cfg!(debug_assertions) {
        assert!(!h.drawn("merge-request-new-1") && !h.drawn("merge-request-group-new-0"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn mark_as_read_clears_the_dot_and_the_count_without_opening(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_new(cx, "mark-read");
    assert_eq!(new_count(&mut h), 1);
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let row = h.cx.debug_bounds("merge-request-1").unwrap().center();
    h.cx.simulate_mouse_down(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.run_until_parked();
    // Open in browser, Copy link, Mark as read.
    h.cx.simulate_keystrokes("down down down enter");
    h.cx.run_until_parked();
    assert_eq!(h.cx.opened_url(), None);
    assert_eq!(new_count(&mut h), 0);
    let page = h.page.clone();
    let focused =
        h.cx.update(|window, cx| page.read(cx).focus_handle().is_focused(window));
    assert!(focused, "the keyboard goes back to the list");
    assert!(!h.drawn("merge-request-new-1") && !h.drawn("merge-request-group-new-0"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn m_marks_the_selected_new_merge_request_read_without_opening(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_new(cx, "m-key");
    h.press("m");
    assert_eq!(new_count(&mut h), 1, "nothing selected");
    h.press("down");
    h.press("m");
    assert_eq!(new_count(&mut h), 1, "!1 is not new");
    h.press("down");
    h.press("m");
    h.cx.run_until_parked();
    assert_eq!(h.cx.opened_url(), None);
    assert_eq!(new_count(&mut h), 0);
    assert_eq!(h.selected(), Some((3, 2)), "the selection stays");
    if cfg!(debug_assertions) {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(!h.drawn("merge-request-new-1") && !h.drawn("merge-request-group-new-0"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn a_row_without_something_new_has_no_mark_as_read(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_new(cx, "no-mark-read");
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let row = h.cx.debug_bounds("merge-request-0").unwrap().center();
    h.cx.simulate_mouse_down(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.run_until_parked();
    // Up from no selection picks the last item: Copy link, there being no Mark as read.
    h.cx.simulate_keystrokes("up enter");
    h.cx.run_until_parked();
    let copied =
        h.cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied, Some(format!("{URL}/g/a/-/merge_requests/1")));
    assert_eq!(new_count(&mut h), 1, "!2 stays new");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_failed_first_poll_says_so_with_retry(cx: &mut TestAppContext) {
    let mut h = open(cx, Server::default());
    let view = h.cx.update(|_, cx| merge_request_poller::view(cx));
    assert!(!view.listed);
    assert_eq!(view.banner, ["Couldn't refresh: Unreachable: refused."]);
    if cfg!(debug_assertions) {
        assert!(h.drawn("merge-requests-message") && h.drawn("merge-requests-button"));
    }
}

#[gpui::test]
fn a_failed_refresh_keeps_the_lists_under_the_banner(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[merge_request(1, 2)]);
    let mut h = open(cx, server.clone());
    server.reply(
        connection::USER_PATH,
        HttpOutcome::Failed("refused".to_owned()),
    );
    h.cx.executor().advance_clock(Duration::from_secs(300));
    h.cx.run_until_parked();
    if cfg!(debug_assertions) {
        assert!(h.drawn("merge-requests-banner") && h.drawn("merge-request-0"));
    }
}

/// The page with one merge request under the banner of a failed check.
fn open_with_banner(cx: &mut TestAppContext) -> Harness {
    let server = Server::default();
    lists(&server, &[merge_request(1, 2)]);
    let h = open(cx, server);
    refuse(&h.server);
    h.cx.executor().advance_clock(Duration::from_secs(300));
    h.cx.run_until_parked();
    h
}

fn refuse(server: &Server) {
    server.reply(
        connection::USER_PATH,
        HttpOutcome::Failed("refused".to_owned()),
    );
}

fn refreshing(h: &mut Harness) -> bool {
    h.cx.update(|_, cx| merge_request_poller::view(cx).refreshing)
}

fn end_busy(h: &mut Harness) {
    h.cx.executor().advance_clock(Duration::from_millis(500));
    h.cx.run_until_parked();
    assert!(!refreshing(h));
}

fn focus_retry(h: &mut Harness) {
    let page = h.page.clone();
    h.cx.update(|window, cx| {
        let retry = page.read(cx).retry_focus.clone();
        window.focus(&retry, cx);
    });
}

fn retry_focused(h: &mut Harness) -> bool {
    let page = h.page.clone();
    h.cx.update(|window, cx| page.read(cx).retry_focus.is_focused(window))
}

/// Enter pressed and released: a button clicks on the release.
fn press_enter(h: &mut Harness) {
    h.press("enter");
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    h.cx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    h.cx.run_until_parked();
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn a_clicked_retry_is_busy_and_takes_no_other_click(cx: &mut TestAppContext) {
    let first = open(cx, Server::default());
    click_retry_twice(first, "merge-requests-button");
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_banners_clicked_retry_is_busy_and_takes_no_other_click(cx: &mut TestAppContext) {
    let banner = open_with_banner(cx);
    click_retry_twice(banner, "merge-requests-retry");
}

fn click_retry_twice(mut h: Harness, retry: &'static str) {
    let before = h.server.asked();
    for _ in 0..2 {
        assert!(h.drawn(retry), "it stays with the error while busy");
        let at = h.cx.debug_bounds(retry).unwrap().center();
        h.cx.simulate_click(at, Modifiers::default());
        h.cx.run_until_parked();
        assert!(refreshing(&mut h));
        assert_eq!(h.server.asked(), before + 1);
    }
    assert!(page_focused(&mut h), "a click leaves the keyboard");
    end_busy(&mut h);
    let at = h.cx.debug_bounds(retry).unwrap().center();
    h.cx.simulate_click(at, Modifiers::default());
    h.cx.run_until_parked();
    assert_eq!(h.server.asked(), before + 2);
}

#[gpui::test]
fn r_does_nothing_while_a_refresh_is_busy(cx: &mut TestAppContext) {
    let mut h = open_with_banner(cx);
    let before = h.server.asked();
    h.press("r");
    h.press("r");
    assert_eq!(h.server.asked(), before + 1);
    end_busy(&mut h);
    h.press("r");
    assert_eq!(h.server.asked(), before + 2);
}

#[gpui::test]
fn a_focused_retry_keeps_the_keyboard_while_busy_and_the_page_its_keys(cx: &mut TestAppContext) {
    let mut h = open_with_banner(cx);
    focus_retry(&mut h);
    let before = h.server.asked();
    press_enter(&mut h);
    assert_eq!(h.server.asked(), before + 1, "Enter retries");
    press_enter(&mut h);
    assert_eq!(h.server.asked(), before + 1, "busy: Enter does nothing");
    assert!(retry_focused(&mut h));
    h.press("down");
    assert_eq!(h.selected(), Some((3, 1)));
    press_enter(&mut h);
    assert_eq!(h.cx.opened_url(), None, "Enter is Retry's, not the row's");
    end_busy(&mut h);
    h.press("r");
    assert_eq!(h.server.asked(), before + 2);
}

#[gpui::test]
fn a_good_retry_gives_the_keyboard_back_to_the_page(cx: &mut TestAppContext) {
    for first_poll in [true, false] {
        let mut cx = cx.clone();
        let mut h = if first_poll {
            open(&mut cx, Server::default())
        } else {
            open_with_banner(&mut cx)
        };
        focus_retry(&mut h);
        lists(&h.server, &[merge_request(1, 2)]);
        press_enter(&mut h);
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.run_until_parked();
        assert!(page_focused(&mut h), "Retry is gone");
        h.press("down");
        assert_eq!(h.selected(), Some((3, 1)));
    }
}

#[gpui::test]
fn reveal_selects_a_listed_merge_request_only(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[merge_request(1, 1), merge_request(2, 2)]);
    let mut h = open(cx, server);
    let page = h.page.clone();
    h.cx.update(|_, cx| page.update(cx, |page, cx| page.reveal((3, 2), cx)));
    assert_eq!(h.selected(), Some((3, 2)));
    h.cx.update(|_, cx| page.update(cx, |page, cx| page.reveal((3, 9), cx)));
    assert_eq!(
        h.selected(),
        Some((3, 2)),
        "a merge request no longer listed"
    );
}

#[gpui::test]
fn enter_marks_the_merge_request_read_until_its_last_update(cx: &mut TestAppContext) {
    use workspace_model::gitlab::seen::SeenFile;

    let dir = std::env::temp_dir().join(format!("agentws-page-read-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("merge_requests.json");
    cx.update(|cx| merge_request_poller::use_seen_file(SeenFile::new(path.clone()), cx));
    let server = Server::default();
    lists(&server, &[merge_request(1, 2)]);
    let mut h = open(cx, server.clone());
    let seen = || {
        SeenFile::new(path.clone())
            .load()
            .unwrap()
            .seen(URL, (3, 1))
            .cloned()
            .unwrap()
    };
    let first = merge_requests::seconds("2026-12-01T10:00:00Z");
    assert_eq!(seen().read, first, "recorded as read when first seen");
    // A note moved its update time on.
    lists(
        &server,
        &[merge_request(1, 2).replace("2026-12-01T10:00:00Z\"}", "2026-12-08T10:00:00Z\"}")],
    );
    h.press("r");
    h.press("down");
    h.press("enter");
    assert_eq!(seen().read, merge_requests::seconds("2026-12-08T10:00:00Z"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The page with merge_requests.json in a temp dir and !1 by someone else nobody reviewed: its
/// project's first sight reminds of it. Then !2 by someone else, unreviewed too, is listed at a
/// refresh: new (opened) and reminded at once.
fn open_with_reminder(cx: &mut TestAppContext, name: &str) -> (Harness, std::path::PathBuf) {
    use workspace_model::gitlab::review_state;
    use workspace_model::gitlab::seen::SeenFile;

    let dir = std::env::temp_dir().join(format!("agentws-page-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("merge_requests.json");
    cx.update(|cx| merge_request_poller::use_seen_file(SeenFile::new(path), cx));
    let server = Server::default();
    for iid in [1, 2] {
        server.reply(
            &review_state::discussions_path((3, iid), 1),
            ok("[]".into()),
        );
        server.reply(&review_state::versions_path((3, iid), 1), ok("[]".into()));
        server.reply(&approvals_path((3, iid)), ok("{}".into()));
    }
    lists(&server, &[merge_request(1, 2)]);
    let h = open(cx, server);
    (h, dir)
}

fn reminder_keys(h: &mut Harness) -> Vec<(u64, u64)> {
    let view = h.cx.update(|_, cx| merge_request_poller::view(cx));
    view.reminder_keys.iter().copied().collect()
}

#[gpui::test]
fn a_reminder_shows_a_clock_until_opened_and_the_dot_wins(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "reminder-clock");
    assert_eq!(reminder_keys(&mut h), [(3, 1)]);
    assert_eq!(new_count(&mut h), 1);
    if cfg!(debug_assertions) {
        assert!(h.drawn("merge-request-reminder-0") && !h.drawn("merge-request-new-0"));
        assert!(h.drawn("merge-request-group-reminder-0"));
    }
    let server = h.server.clone();
    lists(&server, &[merge_request(1, 2), merge_request(2, 2)]);
    h.press("r");
    assert_eq!(reminder_keys(&mut h), [(3, 1), (3, 2)]);
    assert_eq!(new_count(&mut h), 2, "!2 once, new and reminded");
    if cfg!(debug_assertions) {
        assert!(h.drawn("merge-request-new-1") && !h.drawn("merge-request-reminder-1"));
        assert!(h.drawn("merge-request-group-new-0") && !h.drawn("merge-request-group-reminder-0"));
    }
    h.press("down");
    h.press("down");
    h.press("enter");
    assert_eq!(
        new_count(&mut h),
        1,
        "opening !2 clears its dot and its clock"
    );
    if cfg!(debug_assertions) {
        assert!(!h.drawn("merge-request-new-1") && !h.drawn("merge-request-reminder-1"));
        assert!(
            h.drawn("merge-request-group-reminder-0"),
            "!1's clock on the header"
        );
    }
    h.press("up");
    h.press("m");
    assert_eq!(
        (new_count(&mut h), reminder_keys(&mut h)),
        (0, Vec::new()),
        "M"
    );
    assert_eq!(
        h.cx.opened_url(),
        Some(format!("{URL}/g/a/-/merge_requests/2"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn mark_as_read_clears_a_reminder_clock(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "reminder-mark-read");
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let row = h.cx.debug_bounds("merge-request-0").unwrap().center();
    h.cx.simulate_mouse_down(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.run_until_parked();
    // Open in browser, Copy link, Mark as read.
    h.cx.simulate_keystrokes("down down down enter");
    h.cx.run_until_parked();
    assert_eq!(h.cx.opened_url(), None);
    assert_eq!(new_count(&mut h), 0);
    assert!(!h.drawn("merge-request-reminder-0") && !h.drawn("merge-request-group-reminder-0"));
    let _ = std::fs::remove_dir_all(&dir);
}

fn holds(h: &mut Harness) -> Vec<((u64, u64), ReminderHold)> {
    let view = h.cx.update(|_, cx| merge_request_poller::view(cx));
    view.reminder_holds
        .iter()
        .map(|(key, hold)| (*key, *hold))
        .collect()
}

fn page_focused(h: &mut Harness) -> bool {
    let page = h.page.clone();
    h.cx.update(|window, cx| page.read(cx).focus_handle().is_focused(window))
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn stop_reminding_from_the_row_menu_says_so_on_the_row(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "stop-menu");
    assert_eq!(holds(&mut h), [((3, 1), ReminderHold::Active)]);
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let row = h.cx.debug_bounds("merge-request-0").unwrap().center();
    h.cx.simulate_mouse_down(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.run_until_parked();
    // Up from no selection picks the last item: Stop reminding.
    h.cx.simulate_keystrokes("up enter");
    h.cx.run_until_parked();
    assert_eq!(holds(&mut h), [((3, 1), ReminderHold::Stopped)]);
    assert_eq!(new_count(&mut h), 0, "the clock leaves the count at once");
    assert!(page_focused(&mut h), "the keyboard goes back to the list");
    assert!(h.drawn("merge-request-hold-0") && !h.drawn("merge-request-reminder-0"));
    // Stopped, the menu's last item is Resume reminders.
    h.cx.simulate_mouse_down(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(row, gpui_kit::MouseButton::Right, Modifiers::none());
    h.cx.run_until_parked();
    h.cx.simulate_keystrokes("up enter");
    h.cx.run_until_parked();
    assert_eq!(holds(&mut h), [((3, 1), ReminderHold::Active)]);
    assert!(!h.drawn("merge-request-hold-0"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn s_snoozes_the_selected_reminded_row_from_a_menu_at_it(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "s-key");
    h.press("s");
    assert!(page_focused(&mut h), "nothing selected: no menu");
    h.press("down");
    h.press("s");
    assert!(!page_focused(&mut h), "the menu has the keyboard");
    if cfg!(debug_assertions) {
        assert!(h.drawn("merge-requests-snooze-menu"));
    }
    // 1 hour.
    h.press("down enter");
    let [((3, 1), ReminderHold::Snoozed { until })] = holds(&mut h)[..] else {
        panic!("snoozed: {:?}", holds(&mut h));
    };
    let hour = until - jiff::Timestamp::now().as_second();
    assert!((3590..=3600).contains(&hour), "an hour from now: {hour}");
    assert_eq!(new_count(&mut h), 0);
    assert!(page_focused(&mut h), "the keyboard goes back to the list");
    assert_eq!(h.selected(), Some((3, 1)), "the selection stays");
    if cfg!(debug_assertions) {
        assert!(!h.drawn("merge-requests-snooze-menu"));
        assert!(h.drawn("merge-request-hold-0"));
    }
    // Snoozed, S's menu ends with Resume reminders; Esc closes it, giving the keyboard back.
    h.press("s");
    h.press("escape");
    assert!(page_focused(&mut h));
    h.press("s");
    h.press("up enter");
    assert_eq!(holds(&mut h), [((3, 1), ReminderHold::Active)]);
    assert_eq!(new_count(&mut h), 0, "resuming waits for the next check");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn s_menu_whose_row_left_the_list_is_dropped_and_the_keyboard_comes_back(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "s-menu-row-gone");
    h.press("down");
    h.press("s");
    assert!(!page_focused(&mut h), "the menu has the keyboard");
    // A poll that no longer lists the merge request.
    lists(&h.server, &[]);
    h.cx.update(|_, cx| merge_request_poller::refresh(cx));
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.run_until_parked();
    assert!(page_focused(&mut h), "the keyboard is back on the page");
    if cfg!(debug_assertions) {
        assert!(!h.drawn("merge-requests-snooze-menu"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn x_stops_the_selected_rows_reminders_and_resumes_them(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "x-key");
    h.press("x");
    assert_eq!(
        holds(&mut h),
        [((3, 1), ReminderHold::Active)],
        "nothing selected"
    );
    h.press("down");
    h.press("x");
    assert_eq!(holds(&mut h), [((3, 1), ReminderHold::Stopped)]);
    assert_eq!(new_count(&mut h), 0);
    h.press("x");
    assert_eq!(holds(&mut h), [((3, 1), ReminderHold::Active)]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn s_and_x_do_nothing_on_a_row_never_reminded(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_new(cx, "s-x-unreminded");
    h.press("down");
    h.press("s");
    assert!(page_focused(&mut h), "no menu");
    h.press("x");
    assert!(holds(&mut h).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn a_snooze_that_ended_drops_its_words(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[merge_request(1, 2), merge_request(2, 2)]);
    let mut h = open(cx, server);
    let later = jiff::Timestamp::now().as_second() + 3600;
    let zone = jiff::tz::TimeZone::UTC;
    h.cx.update(|_, cx| {
        let holds = [
            ((3, 1), ReminderHold::Snoozed { until: 1 }),
            ((3, 2), ReminderHold::Snoozed { until: later }),
        ];
        merge_request_poller::inject_reminder_holds(holds, zone, cx);
    });
    assert!(!h.drawn("merge-request-hold-0"), "ended");
    assert!(h.drawn("merge-request-hold-1"));
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn an_approved_row_says_who_approved_it_and_others_say_nothing(cx: &mut TestAppContext) {
    use workspace_model::gitlab::review_state;

    let server = Server::default();
    for iid in [1, 2, 3, 4] {
        let key = (3, iid);
        server.reply(&review_state::discussions_path(key, 1), ok("[]".into()));
        server.reply(&review_state::versions_path(key, 1), ok("[]".into()));
        server.reply(&approvals_path(key), ok(r#"{"approved_by":[]}"#.into()));
    }
    let bob = r#"{"approved_by":[{"user":{"id":2,"name":"Bob","username":"bob"}}]}"#;
    server.reply(&approvals_path((3, 1)), ok(bob.into()));
    let ada = r#"{"user":{"id":1,"name":"Ada"},"approved_at":"2026-12-05T12:00:00Z"}"#;
    let you = format!(r#"{{"approved_by":[{ada}]}}"#);
    server.reply(&approvals_path((3, 3)), ok(you));
    let you_and_carol = format!(r#"{{"approved_by":[{ada},{{"user":{{"id":3}}}}]}}"#);
    server.reply(&approvals_path((3, 4)), ok(you_and_carol));
    // Mine is row 0; To review: 2 waits for review, 3 and 4 are approved by the user.
    let requests = [(1, 1), (2, 2), (3, 2), (4, 2)].map(|(iid, by)| merge_request(iid, by));
    lists(&server, &requests);
    let mut h = open(cx, server);
    let view = h.cx.update(|_, cx| merge_request_poller::view(cx));
    let approval = view.sections.mine[0]
        .approval
        .as_deref()
        .map(|a| a.text.as_str());
    assert_eq!(approval, Some("Approved by 1"));
    assert!(h.drawn("merge-request-approval-0"), "Mine's row");
    let states: Vec<ReviewState> = view.sections.to_review.iter().map(|r| r.review).collect();
    let approved = ReviewState::ApprovedByYou;
    assert_eq!(states, [ReviewState::WaitingForReview, approved, approved]);
    assert!(!h.drawn("merge-request-approval-1"), "nobody approved");
    assert!(!h.drawn("merge-request-approval-2"), "the state says it");
    assert!(h.drawn("merge-request-approval-3"), "Carol approved too");
    assert!(h.drawn("merge-request-age-0"), "the age still follows");
}

/// Merge request `iid` answers GitLab's `status` on its merge.
fn reply_merge_status(server: &Server, iid: u64, status: &str) {
    use workspace_model::gitlab::pipelines::checks_path;

    let body = format!(r#"{{"detailed_merge_status":"{status}"}}"#);
    server.reply(&checks_path((3, iid)), ok(body));
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn what_blocks_the_merge_follows_the_state_in_mine_and_only_the_title_is_cut(
    cx: &mut TestAppContext,
) {
    let server = Server::default();
    // By rank then age: 2 ready and 3 blocked by conflicts are the user's turn, 1 waits on others,
    // 4 says nothing; 5 is someone else's, its status never asked.
    reply_merge_status(&server, 1, "merge_request_blocked");
    reply_merge_status(&server, 2, "mergeable");
    reply_merge_status(&server, 3, "conflict");
    reply_merge_status(&server, 5, "mergeable");
    let requests =
        [(1, 1), (2, 1), (3, 1), (4, 1), (5, 2)].map(|(iid, author)| merge_request(iid, author));
    lists(&server, &requests);
    let mut h = open(cx, server);
    let view = h.cx.update(|_, cx| merge_request_poller::view(cx));
    let order: Vec<u64> = view.sections.mine.iter().map(|r| r.iid).collect();
    assert_eq!(order, [2, 3, 1, 4]);
    for row in [
        "merge-request-merge-0",
        "merge-request-merge-1",
        "merge-request-merge-2",
    ] {
        assert!(h.drawn(row), "{row}");
    }
    assert!(!h.drawn("merge-request-merge-3"), "nothing to say");
    assert!(!h.drawn("merge-request-merge-4"), "To review");
    h.cx.simulate_resize(size(px(1200.), px(600.)));
    let state = h.bounds("merge-request-state-2");
    let merge = h.bounds("merge-request-merge-2");
    assert_eq!(state.right(), merge.left(), "right after the label");
    let title = h.bounds("merge-request-title-2").size.width;
    h.cx.simulate_resize(size(px(420.), px(600.)));
    assert!(h.bounds("merge-request-title-2").size.width < title);
    assert_eq!(
        h.bounds("merge-request-merge-2").size,
        merge.size,
        "never cut"
    );
}

/// Reply for merge request `iid` with one thread the user (Ada) wrote in at noon on December 5,
/// and a push at `pushed`.
fn reply_with_thread(server: &Server, iid: u64, pushed: &str) {
    use workspace_model::gitlab::review_state;

    let key = (3, iid);
    let thread = r#"[{"notes":[{"author":{"id":1,"name":"Ada"},"system":false,"resolvable":true,
        "created_at":"2026-12-05T12:00:00Z","resolved":false}]}]"#;
    let push = format!(r#"[{{"created_at":"{pushed}"}}]"#);
    server.reply(&review_state::discussions_path(key, 1), ok(thread.into()));
    server.reply(&review_state::versions_path(key, 1), ok(push));
    server.reply(&approvals_path(key), ok("{}".into()));
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_resolved_threads_follow_the_state_and_only_the_title_is_cut(cx: &mut TestAppContext) {
    let server = Server::default();
    // Mine is row 0, To re-check row 1, Waiting on author row 2, one never read row 3.
    reply_with_thread(&server, 1, "2026-12-01T10:00:00Z");
    reply_with_thread(&server, 2, "2026-12-06T10:00:00Z");
    reply_with_thread(&server, 3, "2026-12-01T10:00:00Z");
    let requests = [(1, 1), (2, 2), (3, 2), (4, 2)].map(|(iid, author)| merge_request(iid, author));
    lists(&server, &requests);
    let mut h = open(cx, server);
    assert!(!h.drawn("merge-request-resolved-0"), "Mine");
    assert!(!h.drawn("merge-request-resolved-3"), "state unknown");
    assert!(h.drawn("merge-request-resolved-2"), "Waiting on author");
    h.cx.simulate_resize(size(px(1200.), px(600.)));
    let label = h.bounds("merge-request-state-1");
    let count = h.bounds("merge-request-resolved-1");
    assert_eq!(label.right(), count.left(), "right after the label");
    let title = h.bounds("merge-request-title-1").size.width;
    h.cx.simulate_resize(size(px(320.), px(600.)));
    assert!(h.bounds("merge-request-title-1").size.width < title);
    assert_eq!(h.bounds("merge-request-state-1").size, label.size);
    let narrow = h.bounds("merge-request-resolved-1");
    assert_eq!(narrow.size, count.size);
    assert!(narrow.right() <= h.bounds("merge-request-1").right());
}

/// Merge request `iid` of `author` as GitLab lists it with `reviewers` (id, name).
fn reviewed_request(iid: u64, author: u64, reviewers: &[(u64, &str)]) -> String {
    let reviewers: Vec<String> = reviewers
        .iter()
        .map(|(id, name)| format!(r#"{{"id":{id},"name":"{name}"}}"#))
        .collect();
    let list = format!(r#""reviewers":[{}],"draft""#, reviewers.join(","));
    merge_request(iid, author).replace(r#""draft""#, &list)
}

fn show_reviewers(h: &mut Harness, on: bool) {
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| settings.gitlab_show_reviewers = on);
    });
    h.cx.run_until_parked();
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_rows_show_the_reviewers_only_with_the_switch_on(cx: &mut TestAppContext) {
    let server = Server::default();
    let requests = [
        reviewed_request(1, 1, &[(2, "Bob")]),
        reviewed_request(2, 2, &[(3, "Carol"), (1, "Ada")]),
        reviewed_request(3, 2, &[]),
    ];
    lists(&server, &requests);
    let mut h = open(cx, server);
    assert!(!h.drawn("merge-request-reviewers-0") && !h.drawn("merge-request-reviewers-1"));
    let asked = h.server.asked();
    show_reviewers(&mut h, true);
    assert!(h.drawn("merge-request-reviewers-0"), "Mine's row");
    assert!(!h.drawn("merge-request-reviewers-2"), "nobody assigned");
    let identity = h.bounds("merge-request-detail-1");
    let reviewers = h.bounds("merge-request-reviewers-1");
    let age = h.bounds("merge-request-age-1");
    assert!(identity.right() <= reviewers.left() && reviewers.right() <= age.left());
    show_reviewers(&mut h, false);
    assert!(!h.drawn("merge-request-reviewers-0") && !h.drawn("merge-request-reviewers-1"));
    assert_eq!(h.server.asked(), asked, "no extra request");
}

#[gpui::test]
fn my_reviews_first_keeps_the_selection_and_the_keys_follow_the_new_order(cx: &mut TestAppContext) {
    let server = Server::default();
    let requests = [
        merge_request(1, 2),
        merge_request(2, 2),
        reviewed_request(3, 2, &[(1, "Ada")]),
    ];
    lists(&server, &requests);
    let mut h = open(cx, server);
    h.press("down");
    assert_eq!(h.selected(), Some((3, 1)));
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| settings.gitlab_my_reviews_first = true);
    });
    h.cx.run_until_parked();
    assert_eq!(h.selected(), Some((3, 1)), "the same merge request");
    h.press("up");
    assert_eq!(h.selected(), Some((3, 3)), "the user's review is now above");
    h.press("down down");
    assert_eq!(h.selected(), Some((3, 2)));
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_reviewers_give_way_before_the_author_and_the_age(cx: &mut TestAppContext) {
    let server = Server::default();
    let long = "Bartholomew Featherstonehaugh-Cholmondeley of Wolfeschlegelsteinhausen";
    lists(&server, &[reviewed_request(1, 2, &[(1, "Ada"), (3, long)])]);
    let mut h = open(cx, server);
    show_reviewers(&mut h, true);
    let width = |h: &mut Harness, selector| h.bounds(selector).size.width;
    h.cx.simulate_resize(size(px(1200.), px(600.)));
    let identity = width(&mut h, "merge-request-detail-0");
    let reviewers = width(&mut h, "merge-request-reviewers-0");
    let age = width(&mut h, "merge-request-age-0");
    h.cx.simulate_resize(size(px(420.), px(600.)));
    assert_eq!(width(&mut h, "merge-request-detail-0"), identity);
    assert!(width(&mut h, "merge-request-reviewers-0") < reviewers);
    assert_eq!(width(&mut h, "merge-request-age-0"), age);
    let row = h.bounds("merge-request-0");
    assert!(h.bounds("merge-request-age-0").right() <= row.right());
    // Too narrow for the reviewers at all: the author is cut, the age still isn't.
    h.cx.simulate_resize(size(px(190.), px(600.)));
    assert!(width(&mut h, "merge-request-detail-0") < identity);
    assert_eq!(width(&mut h, "merge-request-age-0"), age);
}

fn claude_installed(h: &mut Harness) {
    use crate::launcher::{Launcher, Launchers};
    use workspace_model::LauncherIcon;
    use workspace_model::agents::CLAUDE;

    let claude = Launcher {
        id: "claude".to_owned(),
        label: "Claude Code".to_owned(),
        kind: term_core::SessionKind::Agent(CLAUDE),
        program: Some("/opt/claude".into()),
        args: Vec::new(),
        icon: LauncherIcon::Agent(CLAUDE),
    };
    h.cx.update(|_, cx| cx.set_global(Launchers(std::rc::Rc::from([claude]))));
}

fn set_prompt(h: &mut Harness, prompt: &str) {
    set_slot_prompt(h, PromptSlot::ReviewWaiting, prompt);
}

fn set_slot_prompt(h: &mut Harness, slot: PromptSlot, prompt: &str) {
    let prompt = prompt.to_owned();
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| settings.set_agent_prompt(slot, prompt))
    });
}

/// The runs the page asks the workspace for.
fn runs(h: &mut Harness) -> std::rc::Rc<std::cell::RefCell<Vec<AgentRun>>> {
    let runs = std::rc::Rc::<std::cell::RefCell<Vec<AgentRun>>>::default();
    let (page, sink) = (h.page.clone(), runs.clone());
    h.cx.update(|_, cx| {
        cx.subscribe(&page, move |_, event: &MergeRequestsPageEvent, _| {
            if let MergeRequestsPageEvent::RunAgent(run) = event {
                sink.borrow_mut().push(run.clone());
            }
        })
        .detach();
    });
    runs
}

fn toasts(h: &mut Harness) -> usize {
    use gpui_kit::component::WindowExt;

    h.cx.update(|window, cx| window.notifications(cx).len())
}

fn review(prompt: &str) -> AgentRun {
    AgentRun {
        agent: workspace_model::agents::CLAUDE,
        prompt: prompt.to_owned(),
        project_id: 3,
        iid: 1,
        mine: false,
        branch: String::new(),
        from_fork: false,
    }
}

#[gpui::test]
fn a_runs_the_selected_rows_prompt_only_when_its_state_has_one(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "run-a");
    claude_installed(&mut h);
    let runs = runs(&mut h);
    set_prompt(&mut h, "/gitlab-mr-review !{iid}");
    h.press("a");
    assert!(runs.borrow().is_empty(), "nothing selected");
    h.press("down");
    set_prompt(&mut h, " ");
    h.press("a");
    assert!(runs.borrow().is_empty(), "no prompt for Waiting for review");
    set_prompt(&mut h, "/gitlab-mr-review !{iid}");
    h.press("a");
    assert_eq!(*runs.borrow(), [review("/gitlab-mr-review !1")]);
    assert_eq!(toasts(&mut h), 0);
    assert!(
        page_focused(&mut h),
        "the workspace moves the keyboard, not the page"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_warns_of_an_agent_not_found_and_refuses_a_bad_prompt(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "run-refused");
    let runs = runs(&mut h);
    set_prompt(&mut h, "/gitlab-mr-review !{iid}");
    h.press("down");
    h.press("a");
    assert!(runs.borrow().is_empty());
    assert_eq!(toasts(&mut h), 1, "Claude Code not found");
    claude_installed(&mut h);
    set_prompt(&mut h, "-x !{iid}");
    h.press("a");
    assert!(runs.borrow().is_empty());
    assert_eq!(toasts(&mut h), 2, "refused: an option");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_row_menu_runs_the_prompt_after_copy_link_only_when_set(cx: &mut TestAppContext) {
    let (mut h, dir) = open_with_reminder(cx, "run-menu");
    claude_installed(&mut h);
    let runs = runs(&mut h);
    set_prompt(&mut h, "/gitlab-mr-review !{iid}");
    right_click_first_row(&mut h);
    // Open in browser, Copy link, Run.
    h.cx.simulate_keystrokes("down down down enter");
    h.cx.run_until_parked();
    assert_eq!(*runs.borrow(), [review("/gitlab-mr-review !1")]);
    assert_eq!(new_count(&mut h), 1, "not marked read");
    set_prompt(&mut h, "");
    right_click_first_row(&mut h);
    // Open in browser, Copy link, Mark as read.
    h.cx.simulate_keystrokes("down down down enter");
    h.cx.run_until_parked();
    assert_eq!(runs.borrow().len(), 1);
    assert_eq!(new_count(&mut h), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

fn right_click_first_row(h: &mut Harness) {
    let row = h.bounds("merge-request-0").center();
    h.cx.simulate_mouse_down(row, MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(row, MouseButton::Right, Modifiers::none());
    h.cx.run_until_parked();
}

/// The user's own merge request 1, in conflict and with a failed pipeline, prompts set for both.
fn open_with_two_prompts(cx: &mut TestAppContext) -> Harness {
    use workspace_model::gitlab::pipelines::checks_path;

    let server = Server::default();
    let pipeline = r#"{"id":7,"status":"failed"}"#;
    let body = format!(r#"{{"detailed_merge_status":"conflict","head_pipeline":{pipeline}}}"#);
    server.reply(&checks_path((3, 1)), ok(body));
    lists(&server, &[merge_request(1, 1)]);
    let mut h = open(cx, server);
    claude_installed(&mut h);
    set_slot_prompt(&mut h, PromptSlot::MineConflicts, "rebase !{iid}");
    set_slot_prompt(&mut h, PromptSlot::MinePipeline, "fix !{iid}");
    h
}

fn fix(prompt: &str) -> AgentRun {
    AgentRun {
        mine: true,
        ..review(prompt)
    }
}

#[gpui::test]
fn a_runs_the_first_prompt_set_of_those_that_apply(cx: &mut TestAppContext) {
    let mut h = open_with_two_prompts(cx);
    let runs = runs(&mut h);
    h.press("down a");
    assert_eq!(*runs.borrow(), [fix("rebase !1")]);
    set_slot_prompt(&mut h, PromptSlot::MineConflicts, "");
    h.press("a");
    assert_eq!(runs.borrow().last(), Some(&fix("fix !1")), "the next set");
    set_slot_prompt(&mut h, PromptSlot::MinePipeline, "");
    set_slot_prompt(&mut h, PromptSlot::MineReady, "merge !{iid}");
    h.press("a");
    assert_eq!(runs.borrow().len(), 2, "not ready to merge");
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_row_menu_offers_each_prompt_that_applies_in_order(cx: &mut TestAppContext) {
    let mut h = open_with_two_prompts(cx);
    let runs = runs(&mut h);
    // Open in browser, Copy link, then one Run per prompt.
    for keys in ["down down down enter", "down down down down enter"] {
        right_click_first_row(&mut h);
        h.cx.simulate_keystrokes(keys);
        h.cx.run_until_parked();
    }
    assert_eq!(*runs.borrow(), [fix("rebase !1"), fix("fix !1")]);
}

/// The ages and the snoozes' words follow the clock, which notifies nobody.
#[gpui::test]
fn the_ages_are_drawn_again_each_minute_while_the_page_shows(cx: &mut TestAppContext) {
    let server = Server::default();
    lists(&server, &[merge_request(1, 2)]);
    let mut h = open(cx, server);
    let renders_in_a_minute = |h: &mut Harness| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        let before = h.page.read_with(&h.cx, |page, _| page.renders());
        h.cx.executor().advance_clock(Duration::from_secs(60));
        h.cx.run_until_parked();
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.page.read_with(&h.cx, |page, _| page.renders()) - before
    };
    end_busy(&mut h);
    assert_eq!(renders_in_a_minute(&mut h), 1);
    assert_eq!(renders_in_a_minute(&mut h), 1);
    let page = h.page.clone();
    h.cx.update(|_, cx| page.update(cx, |page, _| page.hide()));
    assert_eq!(renders_in_a_minute(&mut h), 0, "hidden");
}
