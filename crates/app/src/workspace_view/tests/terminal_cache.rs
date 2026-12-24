//! The selected terminal is a cached view: frames for the rest of the window reuse its last
//! drawing, and each input it shows draws it again.

use gpui_kit::VisualTestContext;
use gpui_kit::component::Root;
use std::cell::RefCell;
use term_core::SessionEvent;
use workspace_model::{FontSize, UiTheme, WindowOpacity};

use super::*;
use crate::terminal_view::SelectAll;
use crate::terminal_view::test_sessions::DetachedSessions;

/// A window with one shell tab whose session has no program, drawn once.
pub(in crate::workspace_view) struct CacheHarness {
    pub(in crate::workspace_view) cx: VisualTestContext,
    pub(in crate::workspace_view) workspace: Entity<WorkspaceView>,
    pub(in crate::workspace_view) terminal: Entity<TerminalView>,
}

impl CacheHarness {
    pub(in crate::workspace_view) fn new(cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(|cx| {
            gpui_kit::init(cx);
            settings_file::init_in_memory(cx);
            crate::terminal_element::init(cx);
            crate::terminal_view::init(cx);
            init(cx);
            cx.set_global(DetachedSessions);
        });
        let spec = LaunchSpec::new(SessionKind::Shell, Some("sh".into()), Vec::new(), None);
        let captured = Rc::new(RefCell::new(None));
        let capture = captured.clone();
        let window = cx.add_window(move |window, cx| {
            let (_, messages) = futures::channel::mpsc::unbounded();
            let workspace = cx.new(|cx| {
                WorkspaceView::new(
                    Rc::from([]),
                    None,
                    messages,
                    Rc::new(tabs_file::TabsWriter::new(false)),
                    window,
                    cx,
                )
            });
            workspace.update(cx, |workspace, cx| {
                workspace.open_tab_or_notify(spec, window, cx);
            });
            *capture.borrow_mut() = Some(workspace.clone());
            Root::new(workspace, window, cx)
        });
        let workspace = captured.borrow().clone().unwrap();
        let cx = VisualTestContext::from_window(window.into(), cx);
        let terminal = workspace.read_with(&cx, |workspace, _| workspace.tabs[0].view.clone());
        let mut harness = Self {
            cx,
            workspace,
            terminal,
        };
        harness.settle();
        harness
    }

    /// Runs what is pending and draws a frame.
    pub(super) fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// How many times the terminal rendered while `change` ran and the next frame drew.
    fn renders_after(&mut self, change: impl FnOnce(&mut Self)) -> usize {
        let before = self.renders();
        change(self);
        self.settle();
        self.renders() - before
    }

    fn renders(&mut self) -> usize {
        self.terminal.read_with(&self.cx, |view, _| view.renders())
    }

    pub(super) fn change_settings(&mut self, change: impl FnOnce(&mut workspace_model::Settings)) {
        self.cx.update(|_, cx| settings_file::update(cx, change));
    }
}

#[gpui::test]
fn workspace_frames_reuse_the_terminal_drawing(cx: &mut gpui_kit::TestAppContext) {
    let mut h = CacheHarness::new(cx);
    let workspace = h.workspace.clone();
    // A spinner tick or a hovered sidebar row notifies the workspace alone.
    let renders = h.renders_after(|h| {
        h.cx.update(|_, cx| workspace.update(cx, |_, cx| cx.notify()));
    });
    assert_eq!(
        renders, 0,
        "a workspace-only frame must not render the terminal"
    );
}

#[gpui::test]
fn the_terminal_draws_again_for_each_input_it_shows(cx: &mut gpui_kit::TestAppContext) {
    let mut h = CacheHarness::new(cx);
    let terminal = h.terminal.clone();
    let wakeup = h.renders_after(|h| {
        h.cx.update(|_, cx| {
            terminal.update(cx, |view, cx| {
                view.dispatch_test_event(SessionEvent::Wakeup, cx)
            });
        });
    });
    assert!(wakeup > 0, "output");
    let typed = h.renders_after(|h| h.cx.simulate_keystrokes("a"));
    assert!(typed > 0, "typing");
    let selected = h.renders_after(|h| h.cx.dispatch_action(SelectAll));
    assert!(selected > 0, "selection");
    let blurred = h.renders_after(|h| h.cx.update(|window, cx| window.blur(cx)));
    assert!(blurred > 0, "focus leaving the terminal (hollow cursor)");
    let focused = h.renders_after(|h| {
        h.cx.update(|window, cx| {
            let handle = terminal.read(cx).focus_handle.clone();
            window.focus(&handle, cx);
        });
    });
    assert!(focused > 0, "focus coming back");
    h.cx.update(|window, _| window.activate_window());
    h.settle();
    let deactivated = h.renders_after(|h| h.cx.deactivate_window());
    assert!(deactivated > 0, "window deactivation");
    let resized = h.renders_after(|h| h.cx.simulate_resize(gpui_kit::size(px(1100.), px(700.))));
    assert!(resized > 0, "window resize");
    let font = h.renders_after(|h| h.change_settings(|s| s.font_size = FontSize::new(20.)));
    assert!(font > 0, "font size setting");
    let opacity =
        h.renders_after(|h| h.change_settings(|s| s.window_opacity = WindowOpacity::new(60.)));
    assert!(opacity > 0, "opacity setting");
    let theme = h.renders_after(|h| h.change_settings(|s| s.ui_theme = UiTheme::Light));
    assert!(theme > 0, "theme setting");
}

#[gpui::test]
fn the_terminal_draws_again_when_its_bounds_change(cx: &mut gpui_kit::TestAppContext) {
    let mut h = CacheHarness::new(cx);
    let workspace = h.workspace.clone();
    let renders = h.renders_after(|h| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.toggle_sidebar(window, cx));
        });
    });
    assert!(renders > 0, "hiding the sidebar widens the terminal");
}

#[gpui::test]
fn the_terminal_draws_again_when_shown_after_a_page(cx: &mut gpui_kit::TestAppContext) {
    let mut h = CacheHarness::new(cx);
    let workspace = h.workspace.clone();
    let opened = h.renders_after(|h| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.open_settings(window, cx));
        });
    });
    assert_eq!(opened, 0, "the settings page hides the terminal");
    let closed = h.renders_after(|h| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.close_settings(window, cx));
        });
    });
    assert!(closed > 0, "closing the page shows it again");
}
