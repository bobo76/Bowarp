//! The file explorer and the Merge Requests page are cached views, like the selected terminal
//! (`terminal_cache`): frames for the rest of the window reuse their last drawing, and each
//! input they show draws them again.

use workspace_model::{UiTheme, WindowOpacity};

use super::terminal_cache::CacheHarness;
use super::*;
use crate::merge_requests_page::MergeRequestsPage;

/// The explorer open beside the tab, on a new temp folder holding `a.txt` and `b.txt`.
struct ExplorerHarness {
    h: CacheHarness,
    explorer: Entity<FileExplorer>,
    folder: PathBuf,
}

impl ExplorerHarness {
    fn new(name: &str, cx: &mut gpui_kit::TestAppContext) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "agentws-panel-{name}-{}-{}",
            std::process::id(),
            agent_status::now_micros()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        for file in ["a.txt", "b.txt"] {
            std::fs::write(folder.join(file), "text").unwrap();
        }
        let mut h = CacheHarness::new(cx);
        let workspace = h.workspace.clone();
        let explorer = h.cx.update(|window, cx| {
            window.activate_window();
            workspace.update(cx, |workspace, cx| {
                workspace.toggle_explorer(cx);
                workspace.explorer.clone()
            })
        });
        h.settle();
        let mut harness = Self {
            h,
            explorer,
            folder,
        };
        harness.set_root(CdAvailability::Unavailable);
        harness
    }

    fn set_root(&mut self, cd: CdAvailability) {
        let root = Some(self.folder.clone());
        self.update(|explorer, _, cx| explorer.set_root(root, cd, cx));
        // The git answers, asked after a pause.
        self.h.cx.executor().advance_clock(Duration::from_secs(1));
        self.h.settle();
    }

    fn update<R>(
        &mut self,
        change: impl FnOnce(&mut FileExplorer, &mut Window, &mut Context<FileExplorer>) -> R,
    ) -> R {
        let explorer = self.explorer.clone();
        self.h
            .cx
            .update(|window, cx| explorer.update(cx, |explorer, cx| change(explorer, window, cx)))
    }

    /// How many times the explorer rendered while `change` ran and the next frame drew.
    fn renders_after(&mut self, change: impl FnOnce(&mut Self)) -> usize {
        let renders = |h: &Self| {
            h.explorer
                .read_with(&h.h.cx, |explorer, _| explorer.renders())
        };
        let before = renders(self);
        change(self);
        self.h.settle();
        renders(self) - before
    }
}

impl Drop for ExplorerHarness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[gpui::test]
fn workspace_and_terminal_frames_reuse_the_explorer_drawing(cx: &mut gpui_kit::TestAppContext) {
    let mut e = ExplorerHarness::new("frames", cx);
    let workspace = e.h.workspace.clone();
    let spinner = e.renders_after(|e| {
        e.h.cx
            .update(|_, cx| workspace.update(cx, |_, cx| cx.notify()));
    });
    assert_eq!(spinner, 0, "a spinner tick must not render the explorer");
    let terminal = e.h.terminal.clone();
    let output = e.renders_after(|e| {
        e.h.cx
            .update(|_, cx| terminal.update(cx, |_, cx| cx.notify()));
    });
    assert_eq!(output, 0, "a terminal frame must not render the explorer");
}

#[gpui::test]
fn the_explorer_draws_again_for_each_input_it_shows(cx: &mut gpui_kit::TestAppContext) {
    let mut e = ExplorerHarness::new("inputs", cx);
    assert!(
        e.renders_after(|e| e.set_root(CdAvailability::Available)) > 0,
        "cd availability"
    );
    let file = e.folder.join("a.txt");
    let editor = e.renders_after(|e| {
        let file = file.clone();
        e.update(|explorer, window, cx| explorer.rename_for_test(file, window, cx));
    });
    assert!(editor > 0, "the name editor opening");
    let typed = e.renders_after(|e| e.h.cx.simulate_input("c.txt"));
    assert!(typed > 0, "typing a name");
    let away = e.renders_after(|e| e.h.cx.deactivate_window());
    assert!(away > 0, "window deactivation");
    // The click that brings the window back moves the keyboard before a frame is drawn, and
    // the editor gets no Blur: only a frame of the explorer applies the name (`left_editor`).
    let back = e.renders_after(|e| {
        e.h.cx.update(|window, cx| {
            window.activate_window();
            window.blur(cx);
        });
    });
    assert!(back > 0, "window activation");
    e.h.settle();
    assert!(
        !e.explorer
            .read_with(&e.h.cx, |explorer, _| explorer.is_naming())
    );
    assert!(
        e.folder.join("c.txt").exists(),
        "the typed name was applied"
    );

    let written = e.renders_after(|e| {
        std::fs::write(e.folder.join("new.txt"), "text").unwrap();
        let folders = HashSet::from([e.folder.clone()]);
        e.update(|explorer, _, cx| explorer.reread(folders, &[], cx));
    });
    assert!(written > 0, "a new file");
    let opacity = e.renders_after(|e| {
        e.h.change_settings(|settings| settings.window_opacity = WindowOpacity::new(60.));
    });
    assert!(opacity > 0, "opacity setting");
    let theme = e.renders_after(|e| {
        e.h.change_settings(|settings| settings.ui_theme = UiTheme::Light);
    });
    assert!(theme > 0, "theme setting");
}

/// The rows' own clicks and menu; found by `debug_bounds`.
#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn the_explorer_draws_again_for_a_click_and_its_menu(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::Modifiers;

    let mut e = ExplorerHarness::new("menu", cx);
    let row = e.h.cx.debug_bounds("explorer-row-1").unwrap().center();
    let selected = e.renders_after(|e| {
        e.h.cx
            .simulate_mouse_down(row, MouseButton::Right, Modifiers::none());
        e.h.cx
            .simulate_mouse_up(row, MouseButton::Right, Modifiers::none());
    });
    assert!(selected > 0, "the entry menu opening");
    assert!(
        e.explorer
            .read_with(&e.h.cx, |explorer, _| explorer.holds_popups())
    );
    let closed = e.renders_after(|e| e.h.cx.simulate_keystrokes("escape"));
    assert!(closed > 0, "the entry menu closing");
    assert!(
        !e.explorer
            .read_with(&e.h.cx, |explorer, _| explorer.holds_popups())
    );
    let clicked = e.renders_after(|e| e.h.cx.simulate_click(row, Modifiers::none()));
    assert!(clicked > 0, "the selection");
}

fn page_renders(h: &CacheHarness, page: &Entity<MergeRequestsPage>) -> usize {
    page.read_with(&h.cx, |page, _| page.renders())
}

#[gpui::test]
fn workspace_frames_reuse_the_merge_requests_page_drawing(cx: &mut gpui_kit::TestAppContext) {
    let mut h = CacheHarness::new(cx);
    let workspace = h.workspace.clone();
    let page = h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_merge_requests(window, cx);
            workspace.merge_requests.shown_page().unwrap()
        })
    });
    h.settle();
    let before = page_renders(&h, &page);
    assert!(before > 0, "drawn");
    h.cx.update(|_, cx| workspace.update(cx, |_, cx| cx.notify()));
    h.settle();
    assert_eq!(
        page_renders(&h, &page),
        before,
        "a spinner tick or another tab's change must not render the page"
    );
    // The page's own inputs are tested in `merge_requests_page/tests.rs`, drawn cached there.
    h.cx.update(|_, cx| settings_file::update(cx, |s| s.gitlab_url = "https://git.example".into()));
    h.settle();
    assert!(page_renders(&h, &page) > before, "the URL it names");
}
