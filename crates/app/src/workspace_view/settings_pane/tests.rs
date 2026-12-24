use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures::channel::mpsc;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Focusable, TestAppContext, VisualTestContext};
use term_core::{LaunchSpec, SessionKind};
use workspace_model::TabMeta;

use super::*;
use crate::terminal_view::test_sessions::detached_session;
use crate::terminal_view::{TabChanged, TerminalView};

#[gpui::test]
fn settings_toggle_focuses_then_closes_and_restores_the_terminal(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
    });
    let spec = LaunchSpec::new(SessionKind::Shell, Some("sh".into()), Vec::new(), None);
    let session = detached_session(1, SessionKind::Shell, Arc::new(|_| {}));
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let (_, messages) = mpsc::unbounded();
        let workspace = cx.new(|cx| {
            WorkspaceView::new(
                Rc::from([]),
                None,
                messages,
                Rc::new(crate::tabs_file::TabsWriter::new(false)),
                window,
                cx,
            )
        });
        workspace.update(cx, |workspace, cx| {
            let view = cx.new(|cx| TerminalView::from_test_session(session, &spec, cx));
            let events = std::array::from_fn(|_| cx.subscribe(&view, |_, _, _: &TabChanged, _| {}));
            workspace.tabs.push(super::super::Tab {
                id: 1,
                view,
                spec,
                meta: TabMeta::default(),
                viewer: None,
                replacing: false,
                _view_events: events,
            });
            workspace.layout.add(1);
            workspace.activate(0, window, cx);
            workspace.toggle_settings(window, cx);
        });
        *capture.borrow_mut() = Some(workspace.clone());
        Root::new(workspace, window, cx)
    });
    let workspace = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        workspace.update(cx, |workspace, cx| {
            assert!(workspace.settings.shown);
            assert!(workspace.settings.open);
            assert!(workspace.settings.focus.contains_focused(window, cx));
            let terminal = workspace.tabs[0].view.focus_handle(cx);
            window.focus(&terminal, cx);
            workspace.toggle_settings(window, cx);
            assert!(workspace.settings.shown);
            assert!(workspace.settings.open);
            assert!(workspace.settings.focus.is_focused(window));
            workspace.toggle_settings(window, cx);
            assert!(!workspace.settings.shown);
            assert!(!workspace.settings.open);
            assert!(terminal.is_focused(window));
        });
    });
}
