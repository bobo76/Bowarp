use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::Root;
use gpui_kit::{VisualTestContext, point, px};
use term_core::{LaunchSpec, SessionKind};

use super::*;
use crate::terminal_view::test_sessions::detached_session;

#[gpui::test]
fn releasing_ctrl_after_the_click_still_opens_the_file(cx: &mut gpui_kit::TestAppContext) {
    use term_core::alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
    });
    let file = std::env::temp_dir().join(format!("agentws-link-{}.txt", std::process::id()));
    std::fs::write(&file, "text").unwrap();
    let spec = LaunchSpec::new(SessionKind::Shell, Some("sh".into()), Vec::new(), None);
    let session = detached_session(1, SessionKind::Shell, Arc::new(|_| {}));
    let view = cx.new(|cx| TerminalView::from_test_session(session, &spec, cx));
    let root = view.clone();
    let window = cx.add_window(move |window, cx| Root::new(root, window, cx));
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    // Sized to the window first: the path then fits on one row.
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.read_with(&cx, |view, _| {
        let text = file.to_string_lossy().into_owned();
        Processor::<StdSyncHandler>::new().advance(&mut *view.session.lock_term(), text.as_bytes());
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let seen = opened.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, request: &OpenFileRequest, _| {
            seen.borrow_mut().push(request.path.clone());
        })
        .detach()
    });

    let position = point(px(20.), px(10.));
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            let click = MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::secondary_key(cx),
                click_count: 1,
                first_mouse: false,
            };
            assert!(view.open_clicked_link(&click, cx), "being looked up");
            // Before the lookup answers.
            view.update_link_hover(position, &Modifiers::default(), cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(*opened.borrow(), std::slice::from_ref(&file));

    // Released without a click, nothing opens and nothing stays underlined.
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.update_link_hover(position, &Modifiers::secondary_key(cx), cx);
            view.update_link_hover(position, &Modifiers::default(), cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(opened.borrow().len(), 1);
    assert!(view.read_with(&cx, |view, _| view.link_hover.link.is_none()));
    let _ = std::fs::remove_file(&file);
}
