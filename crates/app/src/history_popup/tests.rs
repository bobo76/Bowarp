use super::*;

#[cfg(unix)]
#[gpui::test]
fn restored_command_is_one_shot_and_never_accepted_by_tab_or_enter(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext;
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};
    use term_core::{ExecutedCommand, LaunchSpec, Palette, Session, SessionEvent, TermDimensions};

    cx.update(history::init_in_memory);
    let mut spec = LaunchSpec::new(
        SessionKind::Shell,
        Some("sh".into()),
        vec![
            "-c".into(),
            r"printf '\033]133;A;aw=tok\007$ \033]133;B;aw=tok\007'; read line".into(),
        ],
        None,
    );
    spec.mark_token = Some("tok".into());
    let (sender, events) = mpsc::channel();
    let session = Session::spawn(
        1,
        &spec,
        TermDimensions::new(80, 24),
        Palette::default(),
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    )
    .unwrap();
    let view = cx.new(|cx| TerminalView::from_test_session(session, &spec, cx));
    view.update(cx, |view, cx| {
        view.restore_last_command(Some("cargo test".into()), cx);
        assert!(!view.handle_history_key(&Keystroke::parse("escape").unwrap(), cx));
        assert!(view.restored_suggestion(cx).is_none());
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.read_with(cx, |view, _| view.prompt_input().is_some()) {
        view.update(cx, |view, cx| {
            for event in events.try_iter() {
                view.dispatch_test_event(event, cx);
            }
        });
        assert!(Instant::now() < deadline, "first prompt did not arrive");
        std::thread::sleep(Duration::from_millis(10));
    }
    view.update(cx, |view, cx| {
        for command in ["cargo build", "cd project", " secret"] {
            view.dispatch_test_event(
                SessionEvent::CommandExecuted(ExecutedCommand {
                    command: command.into(),
                    folder: None,
                }),
                cx,
            );
            assert_eq!(view.last_command(), Some("cargo build"));
        }
    });
    for key in [
        "tab",
        "enter",
        "ctrl-c",
        "escape",
        "backspace",
        "up",
        "a->a",
    ] {
        view.update(cx, |view, cx| {
            view.close_history_popup(cx);
            view.restore_last_command(Some("git push".into()), cx);
            assert_eq!(view.history_suggestion(cx), Some("git push".into()));
            let consumed =
                view.handle_history_key(&crate::keymap::parse_keystroke(key).unwrap(), cx);
            assert_eq!(consumed, key == "up", "{key}");
            assert!(view.restored_suggestion(cx).is_none(), "{key}");
            assert!(!view.session.awaiting_echo(), "{key} sent the command");
            assert_eq!(view.last_command(), Some("git push"));
        });
    }
    view.update(cx, |view, cx| {
        view.close_history_popup(cx);
        view.restore_last_command(Some("git push".into()), cx);
    });
    cx.update(|cx| history::forget("git push", &HistoryScope::All, cx));
    cx.run_until_parked();
    view.read_with(cx, |view, _| assert_eq!(view.last_command(), None));
    view.update(cx, |view, cx| {
        view.restore_last_command(Some("git push".into()), cx);
        assert!(view.handle_history_key(&Keystroke::parse("right").unwrap(), cx));
        assert!(view.restored_suggestion(cx).is_none());
    });
    // The tty echoes typed bytes at once, so `awaiting_echo` may already be false here: wait
    // for the command to reach the screen instead.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.read_with(cx, |view, _| {
        view.session.visible_text()[0].contains("git push")
    }) {
        assert!(Instant::now() < deadline, "accepted command was not typed");
        std::thread::sleep(Duration::from_millis(10));
    }
    for (program, saves) in [("pwsh", true), ("powershell", true), ("cmd", false)] {
        let mut other = spec.clone();
        other.program = Some(program.into());
        let session = Session::spawn(
            2,
            &spec,
            TermDimensions::new(80, 24),
            Palette::default(),
            Arc::new(|_| {}),
        )
        .unwrap();
        let other = cx.new(|cx| TerminalView::from_test_session(session, &other, cx));
        other.update(cx, |view, cx| {
            view.restore_last_command(Some("git push".into()), cx);
            let expected = saves.then_some("git push");
            assert_eq!(view.last_command(), expected, "{program}");
            view.dispatch_test_event(
                SessionEvent::CommandExecuted(ExecutedCommand {
                    command: "cargo build".into(),
                    folder: None,
                }),
                cx,
            );
            let expected = saves.then_some("cargo build");
            assert_eq!(view.last_command(), expected, "{program} records");
        });
    }
}

#[cfg(unix)]
#[gpui::test]
fn history_switches_apply_live_pass_keys_through_and_keep_data(cx: &mut gpui_kit::TestAppContext) {
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use gpui_kit::AppContext;
    use term_core::{ExecutedCommand, LaunchSpec, Palette, Session, SessionEvent, TermDimensions};
    use workspace_model::FeatureSwitch;

    fn executed(command: &str) -> SessionEvent {
        SessionEvent::CommandExecuted(ExecutedCommand {
            command: command.into(),
            folder: None,
        })
    }
    let up = || Keystroke::parse("up").unwrap();
    let tab = || Keystroke::parse("tab").unwrap();

    cx.update(|cx| {
        crate::settings_file::init_in_memory(cx);
        history::init_in_memory(cx);
        history::record(
            ExecutedCommand {
                command: "cargo test".into(),
                folder: None,
            },
            "sh",
            cx,
        );
    });
    let mut spec = LaunchSpec::new(
        SessionKind::Shell,
        Some("sh".into()),
        vec![
            "-c".into(),
            r"printf '\033]133;A;aw=tok\007$ \033]133;B;aw=tok\007'; read line".into(),
        ],
        None,
    );
    spec.mark_token = Some("tok".into());
    let (sender, events) = mpsc::channel();
    let session = Session::spawn(
        1,
        &spec,
        TermDimensions::new(80, 24),
        Palette::default(),
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    )
    .unwrap();
    let view = cx.new(|cx| TerminalView::from_test_session(session, &spec, cx));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.read_with(cx, |view, _| view.prompt_input().is_some()) {
        view.update(cx, |view, cx| {
            for event in events.try_iter() {
                view.dispatch_test_event(event, cx);
            }
        });
        assert!(Instant::now() < deadline, "first prompt did not arrive");
        std::thread::sleep(Duration::from_millis(10));
    }
    let set = |cx: &mut gpui_kit::TestAppContext, master: bool, popup: bool, ghost: bool| {
        cx.update(|cx| {
            crate::settings_file::preview(cx, |settings| {
                settings.command_history = FeatureSwitch::new(master);
                settings.history_popup = FeatureSwitch::new(popup);
                settings.inline_suggestions = FeatureSwitch::new(ghost);
            });
        });
    };
    let history_len = |cx: &mut gpui_kit::TestAppContext| {
        cx.update(|cx| cx.global::<history::History>().commands().len())
    };

    // Popup off: Up goes to the shell, recording and suggestions go on.
    set(cx, true, false, true);
    view.update(cx, |view, cx| {
        assert!(!view.handle_history_key(&up(), cx));
        assert!(view.history_popup.is_none());
        view.restore_last_command(Some("git push".into()), cx);
        assert_eq!(view.history_suggestion(cx), Some("git push".into()));
        view.dispatch_test_event(executed("make"), cx);
    });
    assert_eq!(history_len(cx), 2);

    // Master off while the popup is open: it closes at once, nothing is used or collected,
    // stored data stays.
    set(cx, true, true, true);
    view.update(cx, |view, cx| {
        assert!(view.handle_history_key(&up(), cx));
        assert!(view.history_popup.is_some());
    });
    set(cx, false, true, true);
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        assert!(view.history_popup.is_none());
        view.restore_last_command(Some("git push".into()), cx);
        assert_eq!(view.history_suggestion(cx), None);
        assert_eq!(view.restored_suggestion(cx), None);
        assert!(!view.handle_history_key(&up(), cx));
        assert!(!view.handle_history_key(&tab(), cx));
        view.dispatch_test_event(executed("cargo build"), cx);
        assert_eq!(view.last_command(), Some("git push"));
    });
    assert_eq!(history_len(cx), 2);

    // Master on again: the children come back as they were.
    set(cx, true, true, true);
    view.update(cx, |view, cx| {
        view.restore_last_command(Some("git push".into()), cx);
        assert_eq!(view.history_suggestion(cx), Some("git push".into()));
        assert!(view.handle_history_key(&up(), cx));
        view.close_history_popup(cx);
    });

    // Suggestions off: ghost text gone and Tab goes to the shell; the popup still works.
    set(cx, true, true, false);
    view.update(cx, |view, cx| {
        view.restore_last_command(Some("git push".into()), cx);
        assert_eq!(view.history_suggestion(cx), None);
        assert!(!view.handle_history_key(&tab(), cx));
        assert!(view.handle_history_key(&up(), cx));
    });

    // Remember last shell command off (or no tab restoration): history still records, but the
    // saved last command is neither captured nor offered; it is kept and comes back.
    set(cx, true, true, true);
    let remember = |cx: &mut gpui_kit::TestAppContext, restore: bool, remember: bool| {
        cx.update(|cx| {
            crate::settings_file::preview(cx, |settings| {
                settings.restore_tabs = FeatureSwitch::new(restore);
                settings.remember_last_command = FeatureSwitch::new(remember);
            });
        });
    };
    let changes = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = changes.clone();
    cx.update(|cx| {
        cx.subscribe(
            &view,
            move |_, _: &crate::terminal_view::LastCommandChanged, _| {
                counted.set(counted.get() + 1);
            },
        )
        .detach();
    });
    for (restore, remember_on) in [(true, false), (false, true), (false, false)] {
        view.update(cx, |view, cx| {
            view.restore_last_command(Some("git push".into()), cx);
        });
        remember(cx, restore, remember_on);
        cx.run_until_parked();
        let before = history_len(cx);
        view.update(cx, |view, cx| {
            assert_eq!(
                view.restored_suggestion(cx),
                None,
                "{restore} {remember_on}"
            );
            view.dispatch_test_event(executed("brand new command"), cx);
            assert_eq!(view.last_command(), Some("git push"));
        });
        assert_eq!(history_len(cx), before + 1);
        assert_eq!(
            changes.get(),
            0,
            "{restore} {remember_on}: no LastCommandChanged"
        );
        cx.update(|cx| crate::history::forget("brand new command", &HistoryScope::All, cx));
        cx.run_until_parked();
    }
    remember(cx, true, true);
    view.update(cx, |view, cx| {
        view.dispatch_test_event(executed("brand new command"), cx);
        assert_eq!(view.last_command(), Some("brand new command"));
    });
    cx.update(|cx| crate::history::forget("brand new command", &HistoryScope::All, cx));
    cx.run_until_parked();
    set(cx, true, true, false);

    // The clear actions.
    set(cx, false, true, true);
    view.update(cx, |view, cx| {
        view.restore_last_command(Some("git push".into()), cx)
    });
    let cleared = cx.update(history::clear_saved_session_commands);
    assert_eq!(futures::executor::block_on(cleared), Ok(()));
    cx.run_until_parked();
    view.read_with(cx, |view, _| assert_eq!(view.last_command(), None));
    assert_eq!(history_len(cx), 2);
    assert_eq!(
        futures::executor::block_on(cx.update(history::clear)),
        Ok(())
    );
    assert_eq!(history_len(cx), 0);
}

fn key(source: &str) -> PopupKey {
    popup_key(&crate::keymap::parse_keystroke(source).unwrap())
}

#[test]
fn popup_keys_navigate_pick_or_go_to_the_shell() {
    assert_eq!(key("up"), PopupKey::Older(Rows::One));
    assert_eq!(key("pagedown"), PopupKey::Newer(Rows::Page));
    assert_eq!(key("enter"), PopupKey::Pick);
    assert_eq!(key("tab"), PopupKey::Pick);
    // Shift+Tab is not Tab: it goes to the shell.
    assert_eq!(key("shift-tab"), PopupKey::Other);
    assert_eq!(key("delete"), PopupKey::Forget);
    assert_eq!(key("shift-delete"), PopupKey::Other);
    assert_eq!(key("escape"), PopupKey::Dismiss);
    // Typing refilters: printable keys, with Shift too, and Backspace.
    assert_eq!(key("a->a"), PopupKey::Edit);
    assert_eq!(key("shift-a->A"), PopupKey::Edit);
    assert_eq!(key("space-> "), PopupKey::Edit);
    assert_eq!(key("backspace"), PopupKey::Edit);
    assert_eq!(key("ctrl-backspace"), PopupKey::Edit);
    // Shortcuts and cursor keys close it.
    assert_eq!(key("ctrl-c"), PopupKey::Other);
    assert_eq!(key("alt-b->b"), PopupKey::Other);
    assert_eq!(key("left"), PopupKey::Other);
    assert_eq!(key("shift-up"), PopupKey::Other);
}

#[test]
fn rendering_new_prompt_text_resets_only_the_presented_selection() {
    let popup = HistoryPopup {
        selection: HistorySelection {
            selected: 7,
            hidden_below: 4,
        },
        query: Some("old".into()),
        scope: HistoryScope::All,
        waiting: None,
    };
    assert_eq!(
        popup.visible_selection("new", 12, 3),
        HistorySelection::default()
    );
    assert_eq!(
        popup.selection,
        HistorySelection {
            selected: 7,
            hidden_below: 4
        }
    );
    assert_eq!(popup.query.as_deref(), Some("old"));
}

#[test]
fn resizing_keeps_the_selection_visible_without_mutating_navigation() {
    let popup = HistoryPopup {
        selection: HistorySelection {
            selected: 7,
            hidden_below: 4,
        },
        query: Some("same".into()),
        scope: HistoryScope::All,
        waiting: None,
    };
    assert_eq!(
        popup.visible_selection("same", 12, 1),
        HistorySelection {
            selected: 7,
            hidden_below: 7
        }
    );
    assert_eq!(popup.selection.hidden_below, 4);
}

#[cfg(unix)]
#[gpui::test]
fn prompt_events_and_history_changes_reconcile_the_open_popup(cx: &mut gpui_kit::TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext};
    use term_core::{ExecutedCommand, LaunchSpec, Palette, Session, SessionEvent, TermDimensions};

    fn draw(
        cx: &mut VisualTestContext,
        view: &gpui_kit::Entity<TerminalView>,
        events: &mpsc::Receiver<SessionEvent>,
    ) {
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                for event in events.try_iter() {
                    view.dispatch_test_event(event, cx);
                }
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn wait_for_input(
        cx: &mut VisualTestContext,
        view: &gpui_kit::Entity<TerminalView>,
        events: &mpsc::Receiver<SessionEvent>,
        text: &str,
    ) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            draw(cx, view, events);
            if view.read_with(cx, |view, _| {
                view.prompt_input().is_some_and(|input| input.text == text)
                    && view
                        .history_popup
                        .as_ref()
                        .is_none_or(|popup| popup.query.as_deref() == Some(text))
            }) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "prompt did not settle to {text:?}: {:?}",
                view.read_with(cx, |view, _| (
                    view.prompt_input().map(|input| input.text),
                    view.session.visible_text(),
                    view.history_popup.as_ref().map(|popup| popup.query.clone()),
                ))
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
        crate::terminal_view::init(cx);
        history::init_in_memory(cx);
        for command in ["git status", "git stash", "cargo test"] {
            history::record(
                ExecutedCommand {
                    command: command.into(),
                    folder: None,
                },
                "sh",
                cx,
            );
        }
    });
    let mut spec = LaunchSpec::new(
        SessionKind::Shell,
        Some("sh".into()),
        vec![
            "-c".into(),
            r"printf '\033]133;A;aw=tok\007$ \033]133;B;aw=tok\007git'; read line".into(),
        ],
        None,
    );
    spec.mark_token = Some("tok".into());
    let (sender, events) = mpsc::channel();
    let session = Session::spawn(
        1,
        &spec,
        TermDimensions::new(80, 24),
        Palette::default(),
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    )
    .unwrap();
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let view = cx.new(|cx| TerminalView::from_test_session(session, &spec, cx));
        view.update(cx, |view, cx| window.focus(&view.focus_handle, cx));
        *capture.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    wait_for_input(&mut cx, &view, &events, "git");
    assert_eq!(
        view.read_with(&cx, |view, cx| view.history_suggestion(cx)),
        Some(" stash".into()),
    );

    cx.simulate_keystrokes("up");
    draw(&mut cx, &view, &events);
    cx.simulate_keystrokes("up");
    draw(&mut cx, &view, &events);
    let navigation = view.read_with(&cx, |view, cx| {
        assert!(view.history_suggestion(cx).is_none());
        let popup = view.history_popup.as_ref().unwrap();
        assert_eq!(popup.selection.selected, 1);
        (popup.selection, popup.query.clone())
    });
    draw(&mut cx, &view, &events);
    draw(&mut cx, &view, &events);
    assert_eq!(
        view.read_with(&cx, |view, _| {
            let popup = view.history_popup.as_ref().unwrap();
            (popup.selection, popup.query.clone())
        }),
        navigation
    );

    cx.update(|window, cx| {
        for (key, text) in [("space", " "), ("s", "s")] {
            window.dispatch_keystroke(
                Keystroke {
                    modifiers: Default::default(),
                    key: key.into(),
                    key_char: Some(text.into()),
                },
                cx,
            );
        }
    });
    wait_for_input(&mut cx, &view, &events, "git s");
    assert_eq!(
        view.read_with(&cx, |view, _| {
            view.history_popup.as_ref().unwrap().selection.selected
        }),
        0
    );
    cx.simulate_keystrokes("up");
    cx.update(|_, cx| history::forget("git status", &HistoryScope::All, cx));
    draw(&mut cx, &view, &events);
    assert_eq!(
        view.read_with(&cx, |view, _| {
            view.history_popup.as_ref().unwrap().selection.selected
        }),
        0
    );
    cx.simulate_keystrokes("delete");
    draw(&mut cx, &view, &events);
    cx.update(|_, cx| {
        assert!(
            cx.global::<History>()
                .commands()
                .matching("git", &HistoryScope::All, None)
                .is_empty()
        )
    });
    cx.simulate_keystrokes("escape");
    draw(&mut cx, &view, &events);
    view.read_with(&cx, |view, cx| {
        assert!(view.history_popup.is_none());
        assert!(view.history_suggestion(cx).is_none());
    });
}

#[cfg(unix)]
#[gpui::test]
fn popup_lists_and_forgets_per_shell_and_alt_letter_switches_chips(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use gpui_kit::AppContext;
    use term_core::{ExecutedCommand, LaunchSpec, Palette, Session, TermDimensions};

    cx.update(|cx| {
        crate::settings_file::init_in_memory(cx);
        history::init_in_memory(cx);
        for (command, shell) in [
            ("git status", "sh"),
            ("git log", "zsh"),
            ("Get-Item", "pwsh"),
            ("git stash", "zsh"),
        ] {
            let command = ExecutedCommand {
                command: command.into(),
                folder: None,
            };
            history::record(command, shell, cx);
        }
    });
    let mut spec = LaunchSpec::new(
        SessionKind::Shell,
        Some("/bin/sh".into()),
        vec![
            "-c".into(),
            r"printf '\033]133;A;aw=tok\007$ \033]133;B;aw=tok\007git'; read line".into(),
        ],
        None,
    );
    spec.mark_token = Some("tok".into());
    let (sender, events) = mpsc::channel();
    let session = Session::spawn(
        1,
        &spec,
        TermDimensions::new(80, 24),
        Palette::default(),
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    )
    .unwrap();
    let view = cx.new(|cx| TerminalView::from_test_session(session, &spec, cx));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.read_with(cx, |view, _| {
        view.prompt_input().is_some_and(|input| input.text == "git")
    }) {
        view.update(cx, |view, cx| {
            for event in events.try_iter() {
                view.dispatch_test_event(event, cx);
            }
        });
        assert!(Instant::now() < deadline, "prompt did not arrive");
        std::thread::sleep(Duration::from_millis(10));
    }
    let press = |cx: &mut gpui_kit::TestAppContext, key: &str| {
        view.update(cx, |view, cx| {
            view.handle_history_key(&crate::keymap::parse_keystroke(key).unwrap(), cx)
        })
    };
    let listed = |cx: &mut gpui_kit::TestAppContext| {
        view.read_with(cx, |view, cx| {
            let chips = view.history_chips(cx);
            let scope = view.history_scope(&chips);
            let history = cx.global::<History>().commands();
            let commands: Vec<String> = history
                .matching("git", &scope, None)
                .entries
                .iter()
                .map(|entry| entry.command.clone())
                .collect();
            (scope, commands)
        })
    };
    let shell = |key: &str| HistoryScope::Shell(key.into());

    view.read_with(cx, |view, cx| {
        assert_eq!(view.shell_key, "sh");
        // The inline suggestion comes from this tab's shell only.
        assert_eq!(view.history_suggestion(cx), Some(" status".into()));
    });
    assert!(press(cx, "up"));
    view.read_with(cx, |view, cx| {
        let labels: Vec<String> = view
            .history_chips(cx)
            .into_iter()
            .map(|chip| chip.label)
            .collect();
        assert_eq!(labels, ["All", "PowerShell", "sh", "Zsh"]);
    });
    assert_eq!(listed(cx), (shell("sh"), vec!["git status".into()]));
    assert!(press(cx, "alt-z"));
    assert_eq!(
        listed(cx),
        (shell("zsh"), vec!["git log".into(), "git stash".into()])
    );
    // Shift is allowed; Ctrl+Alt (AltGr) and unused letters go to the shell.
    assert!(press(cx, "alt-shift-a"));
    assert_eq!(listed(cx).0, HistoryScope::All);
    assert!(!press(cx, "ctrl-alt-z"));
    assert!(view.read_with(cx, |view, _| view.history_popup.is_none()));
    assert!(press(cx, "up"));
    assert!(!press(cx, "alt-b"));
    assert!(view.read_with(cx, |view, _| view.history_popup.is_none()));

    // Delete under a shell forgets there only, and the saved last command follows suit.
    view.update(cx, |view, cx| {
        view.restore_last_command(Some("git stash".into()), cx)
    });
    assert!(press(cx, "up"));
    assert!(press(cx, "alt-z"));
    assert!(press(cx, "delete"));
    cx.run_until_parked();
    assert_eq!(listed(cx), (shell("zsh"), vec!["git log".into()]));
    view.read_with(cx, |view, _| {
        assert_eq!(view.last_command(), Some("git stash"))
    });
    view.update(cx, |view, cx| {
        view.restore_last_command(Some("git status".into()), cx)
    });
    cx.update(|cx| history::forget("git status", &shell("sh"), cx));
    cx.run_until_parked();
    view.read_with(cx, |view, _| assert_eq!(view.last_command(), None));
    // The own chip stays, empty; the rest shows under "All".
    view.read_with(cx, |view, cx| {
        let chips = view.history_chips(cx);
        assert_eq!(
            view.empty_history_text(&chips, &shell("sh"), cx),
            "No sh commands yet · Alt+A: all shells"
        );
    });
    assert!(press(cx, "alt-a"));
    assert!(press(cx, "delete"));
    assert_eq!(listed(cx), (HistoryScope::All, vec![]));
}

#[cfg(unix)]
#[gpui::test]
fn commands_run_in_the_tab_folder_rank_first_in_suggestion_and_popup(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use gpui_kit::AppContext;
    use term_core::{ExecutedCommand, LaunchSpec, Palette, Session, TermDimensions};
    use workspace_model::Location;

    let here = std::env::temp_dir();
    cx.update(|cx| {
        crate::settings_file::init_in_memory(cx);
        history::init_in_memory(cx);
        for (command, folder) in [
            ("git log", Some(here.clone())),
            ("git stash", Some(here.join("elsewhere"))),
            ("git status", None),
        ] {
            history::record(
                ExecutedCommand {
                    command: command.into(),
                    folder,
                },
                "sh",
                cx,
            );
        }
    });
    let mut spec = LaunchSpec::new(
        SessionKind::Shell,
        Some("/bin/sh".into()),
        vec![
            "-c".into(),
            r"printf '\033]133;A;aw=tok\007$ \033]133;B;aw=tok\007git'; read line".into(),
        ],
        Some(here.clone()),
    );
    spec.mark_token = Some("tok".into());
    let (sender, events) = mpsc::channel();
    let session = Session::spawn(
        1,
        &spec,
        TermDimensions::new(80, 24),
        Palette::default(),
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    )
    .unwrap();
    let view = cx.new(|cx| TerminalView::from_test_session(session, &spec, cx));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.read_with(cx, |view, _| {
        view.prompt_input().is_some_and(|input| input.text == "git")
    }) {
        view.update(cx, |view, cx| {
            for event in events.try_iter() {
                view.dispatch_test_event(event, cx);
            }
        });
        assert!(Instant::now() < deadline, "prompt did not arrive");
        std::thread::sleep(Duration::from_millis(10));
    }
    view.read_with(cx, |view, cx| {
        assert_eq!(view.history_folder(), Some(here.as_path()));
        // The newest command starting with "git" ran elsewhere: the one run here wins.
        assert_eq!(view.history_suggestion(cx), Some(" log".into()));
    });
    assert!(view.update(cx, |view, cx| {
        view.handle_history_key(&crate::keymap::parse_keystroke("up").unwrap(), cx)
    }));
    view.read_with(cx, |view, cx| {
        let history = cx.global::<History>().commands();
        let matches = history.matching("git", &view.history_scope(&[]), view.history_folder());
        let commands: Vec<&str> = matches.entries.iter().map(|e| e.command.as_str()).collect();
        assert_eq!(commands, ["git stash", "git status", "git log"]);
        assert_eq!(matches.boundary(), Some(2));
        // Opening selects the bottom row: the newest command run here.
        let popup = view.history_popup.as_ref().unwrap();
        assert_eq!(popup.selection.index(matches.len()), Some(2));
    });
    // The folder read lands while the popup is open: redraw, and select the bottom row again.
    assert!(view.update(cx, |view, cx| {
        view.handle_history_key(&crate::keymap::parse_keystroke("up").unwrap(), cx)
    }));
    let notifies = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = notifies.clone();
    cx.update(|cx| {
        cx.observe(&view, move |_, _| {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })
        .detach();
    });
    let other = here.join("elsewhere");
    view.update(cx, |view, cx| {
        let selected = view.history_popup.as_ref().unwrap().selection.index(3);
        assert_eq!(selected, Some(1));
        view.set_location_for_test(Location::without_branch(other.clone()), cx);
    });
    assert_eq!(notifies.load(std::sync::atomic::Ordering::SeqCst), 1);
    view.read_with(cx, |view, cx| {
        assert_eq!(view.history_folder(), Some(other.as_path()));
        let history = cx.global::<History>().commands();
        let matches = history.matching("git", &view.history_scope(&[]), view.history_folder());
        let popup = view.history_popup.as_ref().unwrap();
        assert_eq!(popup.selection.index(matches.len()), Some(2));
        assert_eq!(matches.get(2).unwrap().command, "git stash");
    });
    // A branch change alone doesn't redraw the terminal.
    view.update(cx, |view, cx| {
        let head = view.location().and_then(|location| location.head.clone());
        view.set_location_for_test(
            Location {
                folder: other.clone(),
                head,
            },
            cx,
        );
    });
    assert_eq!(notifies.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// A shell tab at its prompt with the popup open after "x" was typed, which doesn't show: the
/// shell runs `script` then.
#[cfg(unix)]
fn popup_over_unshown_text(
    script: &str,
    cx: &mut gpui_kit::TestAppContext,
) -> gpui_kit::Entity<TerminalView> {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_kit::AppContext;
    use term_core::{ExecutedCommand, LaunchSpec, Palette, Session, TermDimensions};

    cx.update(|cx| {
        crate::settings_file::init_in_memory(cx);
        history::init_in_memory(cx);
        let command = ExecutedCommand {
            command: "cargo test".into(),
            folder: None,
        };
        history::record(command, "sh", cx);
    });
    let prompt = r"stty -echo -icanon; printf '\033]133;A;aw=tok\007$ \033]133;B;aw=tok\007'; ";
    let mut spec = LaunchSpec::new(
        SessionKind::Shell,
        Some("sh".into()),
        vec!["-c".into(), format!("{prompt}{script}")],
        None,
    );
    spec.mark_token = Some("tok".into());
    let size = TermDimensions::new(80, 24);
    let session = Session::spawn(1, &spec, size, Palette::default(), Arc::new(|_| {})).unwrap();
    let view = cx.new(|cx| TerminalView::from_test_session(session, &spec, cx));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.read_with(cx, |view, _| view.prompt_input().is_some()) {
        assert!(Instant::now() < deadline, "the prompt did not arrive");
        std::thread::sleep(Duration::from_millis(10));
    }
    view.update(cx, |view, cx| {
        assert!(view.handle_history_key(&Keystroke::parse("up").unwrap(), cx));
        view.type_text("x".into(), cx);
        assert!(view.session.awaiting_echo());
    });
    view
}

#[cfg(unix)]
#[gpui::test]
fn a_pick_waits_until_what_was_typed_shows(cx: &mut gpui_kit::TestAppContext) {
    use std::time::{Duration, Instant};
    use term_core::SessionEvent;

    let view = popup_over_unshown_text("head -c1 >/dev/null; sleep 0.2; printf x; sleep 5", cx);
    view.update(cx, |view, cx| {
        assert!(
            view.handle_history_key(&Keystroke::parse("enter").unwrap(), cx),
            "not for the shell"
        );
        assert!(view.history_popup.is_some(), "nothing picked yet");
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while view.read_with(cx, |view, _| view.session.awaiting_echo()) {
        assert!(Instant::now() < deadline, "no echo");
        std::thread::sleep(Duration::from_millis(10));
    }
    view.update(cx, |view, cx| {
        view.dispatch_test_event(SessionEvent::Wakeup, cx);
        assert!(view.history_popup.is_none(), "picked");
        assert!(view.session.awaiting_echo(), "typed");
    });
}

#[cfg(unix)]
#[gpui::test]
fn a_pick_does_not_wait_forever_for_a_key_the_shell_ignores(cx: &mut gpui_kit::TestAppContext) {
    for click in [false, true] {
        let view = popup_over_unshown_text("sleep 5", cx);
        view.update(cx, |view, cx| {
            if click {
                view.pick_history_row(0, cx);
            } else {
                view.handle_history_key(&Keystroke::parse("enter").unwrap(), cx);
            }
            assert!(view.history_popup.is_some(), "nothing picked yet");
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, _| view.history_popup.is_none()));
    }
}

#[cfg(unix)]
#[gpui::test]
fn a_key_after_a_pick_that_waits_drops_it(cx: &mut gpui_kit::TestAppContext) {
    let view = popup_over_unshown_text("sleep 5", cx);
    view.update(cx, |view, cx| {
        view.handle_history_key(&Keystroke::parse("enter").unwrap(), cx);
        view.handle_history_key(&Keystroke::parse("up").unwrap(), cx);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.history_popup.is_some()));
}

#[cfg(unix)]
#[gpui::test]
fn another_chip_after_a_pick_that_waits_drops_it(cx: &mut gpui_kit::TestAppContext) {
    let view = popup_over_unshown_text("sleep 5", cx);
    view.update(cx, |view, cx| {
        view.handle_history_key(&Keystroke::parse("enter").unwrap(), cx);
        view.select_history_chip(HistoryScope::All, cx);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.history_popup.is_some()));
}
