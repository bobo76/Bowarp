use std::path::PathBuf;

use gpui_kit::TestAppContext;
use workspace_model::gitlab::connection::USER_PATH;
use workspace_model::gitlab::pipelines;
use workspace_model::gitlab::seen::SeenFile;

use super::super::tests::{
    FIVE_MINUTES, Server, URL, advance, limited, list, merge_request, ok, path, seen_dir, setup,
    start_polling, status, unsubscribe_from,
};
use super::super::use_seen_file;
use super::*;

const KEY: Key = (3, 1);

/// Project 3 polled once, listing merge request !1, which has a worktree recorded.
struct Recorded {
    server: Server,
    dir: PathBuf,
}

impl Recorded {
    fn new(name: &str, cx: &mut TestAppContext) -> Self {
        let server = setup(cx, &[3]);
        let dir = seen_dir(name);
        let file = SeenFile::new(dir.join("merge_requests.json"));
        file.record_worktree(URL, record());
        cx.update(|cx| use_seen_file(file, cx));
        let recorded = Self { server, dir };
        recorded.list(true);
        start_polling(cx);
        recorded
    }

    fn list(&self, listed: bool) {
        let requests = [merge_request(1, 2, false)];
        let requests = if listed { &requests[..] } else { &[] };
        self.server.reply(&path(3), list(requests));
    }

    /// GitLab's answer for the merge request alone.
    fn state(&self, state: &str) {
        let body = format!(r#"{{"project_id":3,"iid":1,"state":"{state}"}}"#);
        self.server.reply(&pipelines::checks_path(KEY), ok(&body));
    }

    /// How often the merge request alone was asked for since the last call.
    fn asked(&self) -> usize {
        let alone = pipelines::checks_path(KEY);
        let asked = self.server.take_all().into_iter();
        asked.filter(|path| *path == alone).count()
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn record() -> WorktreeRecord {
    WorktreeRecord::new(KEY, "/dev/app".into(), "/dev/app-worktrees/mr-1".into())
}

/// How many polls found worktrees to remove, and whether the last found the one recorded.
fn found(cx: &mut TestAppContext) -> (u64, bool) {
    let (polls, closed) = cx.update(|cx| closed_worktrees(cx));
    let keys = closed.records.iter().map(WorktreeRecord::key);
    (polls, &*closed.url == URL && keys.eq([KEY]))
}

#[gpui::test]
fn a_merged_merge_request_is_asked_for_once_and_its_worktree_found_at_each_check(
    cx: &mut TestAppContext,
) {
    let recorded = Recorded::new("ended", cx);
    recorded.state("merged");
    assert_eq!((recorded.asked(), found(cx)), (0, (0, false)), "listed");
    recorded.list(false);
    advance(cx, FIVE_MINUTES);
    assert_eq!((recorded.asked(), found(cx)), (1, (1, true)));
    advance(cx, FIVE_MINUTES);
    assert_eq!((recorded.asked(), found(cx)), (0, (2, true)), "remembered");

    recorded.list(true);
    recorded.state("opened");
    advance(cx, FIVE_MINUTES);
    assert_eq!(found(cx).0, 2, "reopened");
    recorded.list(false);
    recorded.server.take_all();
    advance(cx, FIVE_MINUTES);
    assert_eq!((recorded.asked(), found(cx).0), (1, 2), "asked again");
}

#[gpui::test]
fn without_a_yes_from_gitlab_the_worktree_stays_and_is_asked_about_an_hour_later(
    cx: &mut TestAppContext,
) {
    let answers = [
        status(401),
        status(403),
        status(404),
        status(500),
        ok("<html>"),
        ok(r#"{"project_id":3,"iid":1,"state":"opened"}"#),
    ];
    let recorded = Recorded::new("unanswered", cx);
    recorded.list(false);
    for answer in answers {
        recorded.server.reply(&pipelines::checks_path(KEY), answer);
        recorded.server.take_all();
        advance(cx, FIVE_MINUTES);
        assert_eq!(recorded.asked(), 1);
        for _ in 0..ASK_AGAIN.as_secs() / FIVE_MINUTES.as_secs() - 1 {
            advance(cx, FIVE_MINUTES);
        }
        assert_eq!(recorded.asked(), 0, "not at every check");
        assert_eq!(found(cx).0, 0);
    }
    recorded.state("closed");
    advance(cx, FIVE_MINUTES);
    assert_eq!(found(cx), (1, true));
}

#[gpui::test]
fn a_failed_list_a_429_or_an_unsubscribed_project_asks_nothing(cx: &mut TestAppContext) {
    let recorded = Recorded::new("unread", cx);
    recorded.state("merged");
    recorded.server.take_all();
    for failure in [status(404), status(500), limited()] {
        recorded.server.reply(&path(3), failure);
        advance(cx, FIVE_MINUTES);
    }
    cx.update(|cx| {
        crate::settings_file::update(cx, |settings| {
            let project = workspace_model::gitlab::projects::Project::new(4, "group/p4");
            settings.gitlab_subscriptions.subscribe(URL, project);
        });
    });
    recorded.server.reply(&path(4), list(&[]));
    unsubscribe_from(cx, 3);
    advance(cx, FIVE_MINUTES);
    assert_eq!((recorded.asked(), found(cx).0), (0, 0));
}

#[gpui::test]
fn without_a_worktree_nothing_more_is_asked(cx: &mut TestAppContext) {
    let recorded = Recorded::new("none", cx);
    let forgotten = cx.update(|cx| super::super::forget_worktree(URL.into(), record(), cx));
    cx.run_until_parked();
    drop(forgotten);
    recorded.list(false);
    recorded.server.take_all();
    advance(cx, FIVE_MINUTES);
    let asked = recorded.server.take_all();
    assert_eq!(asked, [USER_PATH.to_owned(), path(3)]);
    assert_eq!(found(cx).0, 0);
}
