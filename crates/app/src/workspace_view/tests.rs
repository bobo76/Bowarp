use super::*;

use std::time::{Duration, Instant};

use workspace_model::RemoteHosts;

mod background_start;
mod keyboard;
mod panel_cache;
pub(super) mod terminal_cache;
pub(super) mod title_redraws;

/// Let the PTY reader finish before GPUI's deterministic executor polls the event receiver; a
/// later wake from that thread fails the test.
pub(super) fn wait_for_exit(session: &term_core::Session) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !session.has_exited() {
        assert!(Instant::now() < deadline, "test child did not exit");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn default_bindings_name_workspace_actions() {
    let bindings = default_bindings();
    assert_eq!(bindings.len(), 27);
    assert!(
        bindings
            .iter()
            .all(|shortcut| shortcut.action.starts_with("workspace::"))
    );
    for shortcut in &bindings {
        assert!(
            crate::keymap::parse_keystroke(&shortcut.keys).is_ok(),
            "{}",
            shortcut.keys
        );
    }
}

#[cfg(unix)]
#[gpui::test]
fn last_command_events_and_history_deletion_are_flushed_with_the_final_snapshot(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;
    use std::cell::RefCell;
    use std::sync::mpsc;
    use term_core::{ExecutedCommand, SessionEvent};

    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
        crate::terminal_view::init(cx);
        crate::history::init_in_memory(cx);
        init(cx);
    });
    let (saved, snapshots) = mpsc::channel();
    let writer = Rc::new(tabs_file::TabsWriter::for_test(move |state| {
        saved.send(state).unwrap();
    }));
    let closing_writer = writer.clone();
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let (_, messages) = futures::channel::mpsc::unbounded();
        let workspace =
            cx.new(|cx| WorkspaceView::new(Rc::from([]), None, messages, writer, window, cx));
        workspace.update(cx, |workspace, cx| {
            let mut spec = LaunchSpec::new(
                SessionKind::Shell,
                Some("/bin/sh".into()),
                vec!["-c".into(), "exit 0".into()],
                None,
            );
            spec.mark_token = Some("test".into());
            for _ in 0..2 {
                workspace.open_tab_or_notify(spec.clone(), window, cx);
                wait_for_exit(&workspace.tabs.last().unwrap().view.read(cx).session);
            }
        });
        *capture.borrow_mut() = Some(workspace.clone());
        Root::new(workspace, window, cx)
    });
    let workspace = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    // Opening a tab saves the layout at once: one snapshot per tab opened.
    let next = || snapshots.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(next().layout.tabs().len(), 1);
    assert_eq!(next().layout.tabs().len(), 2);
    cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            for tab in &workspace.tabs {
                tab.view.update(cx, |view, cx| {
                    view.dispatch_test_event(
                        SessionEvent::CommandExecuted(ExecutedCommand {
                            command: "cargo test".into(),
                            folder: None,
                        }),
                        cx,
                    );
                });
            }
        });
    });
    cx.run_until_parked();
    for _ in 0..2 {
        let state = snapshots.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(state.layout.tabs().len(), 2);
        assert!(
            state
                .layout
                .tabs()
                .iter()
                .all(|tab| { tab.last_command.as_deref() == Some("cargo test") })
        );
    }

    // "Restore previous tabs" off: no snapshot is queued; on again: saving resumes.
    let set_restore = |cx: &mut VisualTestContext, on: bool| {
        cx.update(|_, cx| {
            settings_file::preview(cx, |settings| {
                settings.restore_tabs = workspace_model::FeatureSwitch::new(on);
            });
        });
    };
    let save = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| workspace.update(cx, |workspace, cx| workspace.save_tabs(cx)));
        cx.run_until_parked();
    };
    set_restore(&mut cx, false);
    save(&mut cx);
    assert!(snapshots.recv_timeout(Duration::from_millis(300)).is_err());
    set_restore(&mut cx, true);
    save(&mut cx);
    assert!(snapshots.recv_timeout(Duration::from_secs(10)).is_ok());

    cx.update(|_, cx| {
        crate::history::forget("cargo test", &workspace_model::HistoryScope::All, cx)
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.tabs[0].meta.custom_name = Some("final name".into());
            workspace.save_tabs_and_flush(cx);
        });
    });
    assert!(!closing_writer.is_active());
    let states: Vec<_> = snapshots.try_iter().collect();
    assert!(states.len() >= 2, "deletion must queue saves before close");
    let final_state = states.last().unwrap();
    assert!(
        final_state
            .layout
            .tabs()
            .iter()
            .all(|tab| tab.last_command.is_none())
    );
    assert_eq!(
        final_state.layout.tabs()[0].meta.custom_name.as_deref(),
        Some("final name")
    );
    // A retained workspace must not keep writing after the lock can change owners.
    workspace.read_with(&cx, |workspace, cx| workspace.save_tabs(cx));
    assert!(snapshots.try_recv().is_err());
}

#[gpui::test]
fn a_guest_window_says_its_tabs_are_not_saved(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("guest-notice", cx);
    let workspace = h.workspace.clone();
    let set_restore = |h: &mut PanesHarness, on: bool| {
        h.cx.update(|_, cx| {
            settings_file::update(cx, |settings| {
                settings.restore_tabs = FeatureSwitch::new(on);
            })
        });
    };
    let note = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.note_guest_window(window, cx));
        });
        h.cx.run_until_parked();
        h.cx.update(|window, cx| window.notifications(cx).len())
    };
    // "Restore previous tabs" off: no window saves tabs, nothing to say.
    set_restore(&mut h, false);
    assert_eq!(note(&mut h), 0);
    set_restore(&mut h, true);
    assert_eq!(note(&mut h), 1);
}

/// Arranging tabs saves at once, not only at window close: a crash keeps the arrangement.
#[cfg(unix)]
#[gpui::test]
fn arranging_tabs_saves_them_at_once(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;
    use std::cell::RefCell;
    use std::sync::mpsc;

    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
        crate::terminal_view::init(cx);
        init(cx);
    });
    let (saved, snapshots) = mpsc::channel();
    let writer = Rc::new(tabs_file::TabsWriter::for_test(move |state| {
        saved.send(state).unwrap();
    }));
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let (_, messages) = futures::channel::mpsc::unbounded();
        let workspace =
            cx.new(|cx| WorkspaceView::new(Rc::from([]), None, messages, writer, window, cx));
        workspace.update(cx, |workspace, cx| {
            let spec = LaunchSpec::new(
                SessionKind::Shell,
                Some("/bin/sh".into()),
                vec!["-c".into(), "exit 0".into()],
                None,
            );
            for _ in 0..2 {
                workspace.open_tab_or_notify(spec.clone(), window, cx);
                wait_for_exit(&workspace.tabs.last().unwrap().view.read(cx).session);
            }
        });
        *capture.borrow_mut() = Some(workspace.clone());
        Root::new(workspace, window, cx)
    });
    let workspace = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let last = || {
        let mut state = snapshots.recv_timeout(Duration::from_secs(10)).unwrap();
        while let Ok(newer) = snapshots.recv_timeout(Duration::from_millis(100)) {
            state = newer;
        }
        state
    };
    assert_eq!(last().layout.tabs().len(), 2);
    let ids: Vec<u64> = workspace.read_with(&cx, |workspace, _| {
        workspace.tabs.iter().map(|tab| tab.id).collect()
    });
    let command = |cx: &mut VisualTestContext, id: u64, command: TabCommand| {
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.run_tab_command(id, command, window, cx)
            })
        });
        cx.run_until_parked();
    };

    command(&mut cx, ids[1], TabCommand::SetColor(Some(TabColor::Pink)));
    assert_eq!(last().layout.tabs()[1].meta.color, Some(TabColor::Pink));
    command(&mut cx, ids[1], TabCommand::TogglePin);
    assert_eq!(last().layout.pinned.len(), 1, "pinned");
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.start_rename(RenameTarget::Tab(ids[0]), RenameOrigin::Menu, window, cx);
            let input = workspace.renaming.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value("api", window, cx));
            workspace.commit_rename(window, cx);
        })
    });
    cx.run_until_parked();
    let state = last();
    assert!(
        state
            .layout
            .tabs()
            .iter()
            .any(|tab| tab.meta.custom_name.as_deref() == Some("api"))
    );
    command(&mut cx, ids[0], TabCommand::Close);
    assert_eq!(last().layout.tabs().len(), 1, "closed");
}

/// A window with one tab, an in-memory settings file and a text file to open.
pub(super) struct PanesHarness {
    pub(super) cx: gpui_kit::VisualTestContext,
    pub(super) workspace: Entity<WorkspaceView>,
    pub(super) folder: PathBuf,
    file: PathBuf,
}

impl PanesHarness {
    pub(super) fn new(name: &str, cx: &mut gpui_kit::TestAppContext) -> Self {
        Self::with_launchers(name, Rc::from([]), cx)
    }

    /// Like `new`, with these launchers for the `+` menu and the empty state.
    pub(super) fn with_launchers(
        name: &str,
        launchers: Rc<[Launcher]>,
        cx: &mut gpui_kit::TestAppContext,
    ) -> Self {
        use gpui_kit::VisualTestContext;
        use gpui_kit::component::Root;
        use std::cell::RefCell;

        cx.update(|cx| {
            gpui_kit::init(cx);
            settings_file::init_in_memory(cx);
            crate::terminal_element::init(cx);
            crate::terminal_view::init(cx);
            init(cx);
        });
        let folder = std::env::temp_dir().join(format!("agentws-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // As git prints it: the system's may be a short name (`RUNNER~1`) or go through a link.
        let real = std::fs::canonicalize(&folder).unwrap();
        let folder = workspace_model::file_tree::without_verbatim_prefix(&real, cfg!(windows));
        let file = folder.join("note.txt");
        std::fs::write(&file, "hello").unwrap();
        #[cfg(windows)]
        let (program, args) = ("cmd", vec!["/C", "exit 0"]);
        #[cfg(not(windows))]
        let (program, args) = ("/bin/sh", vec!["-c", "exit 0"]);
        let spec = LaunchSpec::new(
            SessionKind::Shell,
            Some(program.into()),
            args.into_iter().map(String::from).collect(),
            Some(folder.clone()),
        );
        let captured = Rc::new(RefCell::new(None));
        let capture = captured.clone();
        let window = cx.add_window(move |window, cx| {
            let (_, messages) = futures::channel::mpsc::unbounded();
            let workspace = cx.new(|cx| {
                WorkspaceView::new(
                    launchers,
                    None,
                    messages,
                    Rc::new(tabs_file::TabsWriter::new(false)),
                    window,
                    cx,
                )
            });
            workspace.update(cx, |workspace, cx| {
                workspace.open_tab_or_notify(spec, window, cx);
                wait_for_exit(&workspace.tabs[0].view.read(cx).session);
            });
            *capture.borrow_mut() = Some(workspace.clone());
            Root::new(workspace, window, cx)
        });
        let workspace = captured.borrow().clone().unwrap();
        let cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        Self {
            cx,
            workspace,
            folder,
            file,
        }
    }

    fn widths(&mut self) -> (ViewerFraction, ExplorerWidth) {
        self.cx.update(|_, cx| {
            let settings = settings_file::settings(cx);
            (settings.file_viewer_fraction, settings.file_explorer_width)
        })
    }

    /// Saves widths other than the defaults and returns them.
    fn save_widths(&mut self) -> (ViewerFraction, ExplorerWidth) {
        self.cx.update(|_, cx| {
            settings_file::preview(cx, |settings| {
                settings.file_viewer_fraction = ViewerFraction::new(0.4);
                settings.file_explorer_width = ExplorerWidth::new(321.);
            });
        });
        self.widths()
    }

    pub(super) fn set_panes(&mut self, on: bool) {
        self.cx.update(|_, cx| {
            settings_file::update(cx, |settings| {
                settings.file_panes = FeatureSwitch::new(on);
            });
        });
        self.cx.run_until_parked();
    }

    fn open_file(&mut self) {
        let file = self.file.clone();
        let workspace = self.workspace.clone();
        self.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                let id = workspace.tabs[0].id;
                workspace.open_file_in(id, file, FilePlace::default(), window, cx);
            });
        });
        self.cx.run_until_parked();
    }

    fn toggle_explorer(&mut self) {
        let workspace = self.workspace.clone();
        self.cx
            .update(|_, cx| workspace.update(cx, |workspace, cx| workspace.toggle_explorer(cx)));
    }

    /// (panes on, explorer shown, the first tab's viewer).
    fn state(&mut self) -> (bool, bool, Option<WeakEntity<FileViewer>>) {
        self.workspace.read_with(&self.cx, |workspace, _| {
            (
                workspace.file_panes_on,
                workspace.explorer_visible,
                workspace.tabs[0]
                    .viewer
                    .as_ref()
                    .map(|v| v.view.downgrade()),
            )
        })
    }

    fn mark_dirty(&mut self, viewer: &WeakEntity<FileViewer>, dirty: bool) {
        self.cx.update(|_, cx| {
            viewer
                .upgrade()
                .unwrap()
                .update(cx, |viewer, _| viewer.mark_dirty_for_test(dirty));
        });
    }

    fn switch_on(&mut self) -> bool {
        self.cx
            .update(|_, cx| settings_file::file_panes(cx).panes_enabled())
    }

    fn pending(&mut self) -> bool {
        self.workspace
            .read_with(&self.cx, |workspace, _| workspace.file_panes_off_pending)
    }

    /// Opens the file and the explorer, then makes the file's edits unsaved.
    pub(super) fn open_dirty_viewer(&mut self) -> WeakEntity<FileViewer> {
        self.toggle_explorer();
        self.open_file();
        let (on, explorer, viewer) = self.state();
        assert!(on && explorer);
        let viewer = viewer.expect("the viewer opens while the panes are on");
        self.mark_dirty(&viewer, true);
        viewer
    }
}

impl Drop for PanesHarness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[gpui::test]
fn reset_name_is_offered_for_a_custom_name_and_shows_the_program_title(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("reset-name", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            let offered = |workspace: &WorkspaceView, cx: &App| {
                workspace.tab_menu_state(id, cx).unwrap().has_custom_name
            };
            let title = workspace.tabs[0].view.read(cx).name().to_string();
            assert!(!offered(workspace, cx));
            workspace.tabs[0].meta.rename("build");
            assert!(offered(workspace, cx));
            assert_eq!(WorkspaceView::tab_name(&workspace.tabs[0], cx), "build");

            workspace.run_tab_command(id, TabCommand::ResetName, window, cx);
            assert_eq!(workspace.tabs[0].meta.custom_name, None);
            assert!(!offered(workspace, cx));
            assert_eq!(WorkspaceView::tab_name(&workspace.tabs[0], cx), title);

            // An open name editor is dropped, so it can't put the old name back later.
            workspace.tabs[0].meta.rename("build");
            workspace.start_rename(RenameTarget::Tab(id), RenameOrigin::Menu, window, cx);
            workspace.run_tab_command(id, TabCommand::ResetName, window, cx);
            assert!(workspace.renaming.is_none());
            workspace.commit_rename(window, cx);
            assert_eq!(workspace.tabs[0].meta.custom_name, None);
        })
    });
}

#[gpui::test]
fn in_app_notifications_switch_gates_agent_toasts_live(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::WindowExt;

    let mut h = PanesHarness::new("toasts-live", cx);
    let count = |h: &mut PanesHarness| h.cx.update(|window, cx| window.notifications(cx).len());
    let notify = |h: &mut PanesHarness, notice: AgentNotice| {
        let workspace = h.workspace.clone();
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                let id = workspace.tabs[0].id;
                workspace.notify_agent(id, notice, window, cx);
            })
        });
        h.cx.run_until_parked();
    };
    let switch_to = |h: &mut PanesHarness, on: bool| {
        h.cx.update(|_, cx| {
            settings_file::update(cx, |settings| {
                settings.in_app_notifications = FeatureSwitch::new(on);
            });
        });
        h.cx.run_until_parked();
    };
    let turn_off = |h: &mut PanesHarness| switch_to(h, false);
    let turn_on = |h: &mut PanesHarness| switch_to(h, true);

    notify(&mut h, AgentNotice::NeedsAttention(None));
    assert_eq!(count(&mut h), 1, "on by default");
    turn_off(&mut h);
    assert_eq!(count(&mut h), 1, "turning off keeps what is shown");
    notify(&mut h, AgentNotice::Finished);
    notify(&mut h, AgentNotice::Exited(Some(0)));
    assert_eq!(count(&mut h), 1, "off: no agent status toasts");
    // Toasts are keyed by tab, so clear them to tell a new one from a replaced one.
    h.cx.update(|window, cx| window.clear_notifications(cx));
    h.cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    h.cx.run_until_parked();
    assert_eq!(count(&mut h), 0);
    notify(&mut h, AgentNotice::Exited(Some(0)));
    assert_eq!(count(&mut h), 0, "off: a clean exit does not toast");
    notify(&mut h, AgentNotice::Exited(Some(1)));
    assert_eq!(count(&mut h), 1, "off: a failed exit still toasts");
    // A user-action toast is not an agent toast.
    h.cx.update(|window, cx| {
        window.push_notification(Notification::info("feedback"), cx);
    });
    assert_eq!(count(&mut h), 2);
    // Toasts are keyed by tab, so clear them to tell a new one from a replaced one.
    h.cx.update(|window, cx| window.clear_notifications(cx));
    h.cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    h.cx.run_until_parked();
    assert_eq!(count(&mut h), 0);
    turn_on(&mut h);
    notify(&mut h, AgentNotice::Exited(Some(0)));
    assert_eq!(count(&mut h), 1, "on again: toasts return");
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn panel_opacity_leaves_file_viewer_and_settings_opaque(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use workspace_model::{UiTheme, WindowOpacity};

    let mut h = PanesHarness::new("panel-opacity", cx);
    h.toggle_explorer();
    h.open_file();
    for theme in [UiTheme::Dark, UiTheme::Light, UiTheme::Sepia] {
        for percent in [50., 100.] {
            h.cx.update(|_, cx| {
                settings_file::preview(cx, |settings| {
                    settings.ui_theme = theme;
                    settings.window_opacity = WindowOpacity::new(percent);
                });
            });
            h.cx.run_until_parked();
            h.cx.update(|window, cx| window.draw(cx).clear(cx));
            let sidebar = h.cx.debug_bounds("sidebar-header").unwrap();
            let tab = h.cx.debug_bounds("sidebar-tab-0").unwrap();
            let explorer = h.cx.debug_bounds("explorer-header").unwrap();
            let viewer = h.cx.debug_bounds("file-viewer").unwrap();
            h.cx.update(|window, cx| {
                let expected = crate::window_background::panel_background(cx.theme().sidebar, cx);
                let accent =
                    crate::window_background::panel_background(cx.theme().sidebar_accent, cx);
                for (bounds, color, name) in [
                    (sidebar, expected, "sidebar"),
                    (explorer, expected, "explorer"),
                    (tab, accent, "selected tab"),
                    (viewer, cx.theme().background, "opaque viewer"),
                ] {
                    assert_background_at(window, bounds, color, name);
                }
            });
            let row = h.cx.debug_bounds("explorer-row-0").unwrap();
            h.cx.simulate_mouse_move(row.center(), None, Default::default());
            h.cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                assert_background_at(
                    window,
                    row,
                    sidebar::hover_background(cx),
                    "hovered explorer row",
                );
            });
            h.cx.simulate_mouse_move(viewer.center(), None, Default::default());
        }
    }
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_settings(window, cx);
        });
    });
    for theme in [UiTheme::Dark, UiTheme::Light, UiTheme::Sepia] {
        for percent in [50., 100.] {
            h.cx.update(|_, cx| {
                settings_file::preview(cx, |settings| {
                    settings.ui_theme = theme;
                    settings.window_opacity = WindowOpacity::new(percent);
                });
            });
            h.cx.run_until_parked();
            h.cx.update(|window, cx| window.draw(cx).clear(cx));
            let settings = h.cx.debug_bounds("settings-background").unwrap();
            let row = h.cx.debug_bounds("settings-row").unwrap();
            h.cx.update(|window, cx| {
                assert_background_at(window, settings, cx.theme().background, "opaque Settings");
                assert_background_at(
                    window,
                    row,
                    crate::window_background::panel_background(cx.theme().sidebar_accent, cx),
                    "selected Settings row",
                );
            });
        }
    }
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn tab_row_buttons_show_only_on_hover_or_while_the_tab_menu_is_open(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("tab-row-buttons", cx);
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let tab = h.cx.debug_bounds("sidebar-tab-0").unwrap();
    let text = h.cx.debug_bounds("sidebar-tab-text-0").unwrap();
    let buttons = h.cx.debug_bounds("sidebar-tab-buttons-0").unwrap();
    let away = h.cx.debug_bounds("sidebar-header").unwrap().center();
    assert_eq!(buttons.right(), tab.right());
    assert_eq!(
        text.right(),
        tab.right() - px(8.),
        "the name and detail lines reach under the buttons"
    );
    let shown = |h: &mut PanesHarness| buttons_painted(h, buttons);
    assert!(
        !shown(&mut h),
        "the selected row shows no buttons until hovered"
    );

    h.cx.simulate_mouse_move(tab.center(), None, Default::default());
    assert!(shown(&mut h), "hovered");

    // The menu button: left of the close button and the row's right padding.
    let menu_button = gpui_kit::point(buttons.right() - px(38.), buttons.center().y);
    h.cx.simulate_click(menu_button, Default::default());
    let menu_open = h.workspace.read_with(&h.cx, |workspace, _| {
        workspace.menu.is_open_for(workspace.tabs[0].id)
    });
    assert!(menu_open, "the click opened the tab menu");
    h.cx.simulate_mouse_move(away, None, Default::default());
    h.cx.run_until_parked();
    assert!(shown(&mut h), "kept while the tab menu is open");

    h.cx.simulate_keystrokes("escape");
    h.cx.run_until_parked();
    assert!(!shown(&mut h), "hidden once the menu closes");
}

fn buttons_painted(h: &mut PanesHarness, buttons: gpui_kit::Bounds<gpui_kit::Pixels>) -> bool {
    h.cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let overlay = buttons.scale(window.scale_factor());
        window
            .painted_quads()
            .iter()
            .any(|quad| overlay.intersect(&quad.bounds) == quad.bounds)
    })
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn tab_row_buttons_stay_hidden_while_the_tab_is_renamed(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("tab-row-buttons-rename", cx);
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let tab = h.cx.debug_bounds("sidebar-tab-0").unwrap();
    let buttons = h.cx.debug_bounds("sidebar-tab-buttons-0").unwrap();
    h.cx.simulate_mouse_move(tab.center(), None, Default::default());
    assert!(buttons_painted(&mut h, buttons), "hovered");

    let id = h
        .workspace
        .read_with(&h.cx, |workspace, _| workspace.tabs[0].id);
    h.cx.update(|window, cx| {
        h.workspace.update(cx, |workspace, cx| {
            workspace.start_rename(RenameTarget::Tab(id), RenameOrigin::Menu, window, cx);
        });
    });
    h.cx.run_until_parked();
    h.cx.simulate_mouse_move(tab.center(), None, Default::default());
    assert!(
        h.cx.debug_bounds("sidebar-tab-buttons-0").is_none(),
        "the buttons are not added while the name editor is open"
    );
}

fn assert_background_at(
    window: &Window,
    bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
    expected: gpui_kit::Hsla,
    name: &str,
) {
    let painted_bounds = bounds.scale(window.scale_factor());
    let backgrounds: Vec<_> = window
        .painted_quads()
        .iter()
        .filter(|quad| quad.bounds == painted_bounds)
        .filter_map(|quad| quad.background.as_solid())
        .filter(|color| color.a > 0.)
        .collect();
    assert!(!backgrounds.is_empty(), "{name} has no fill at {bounds:?}");
    assert!(
        backgrounds.iter().all(|color| *color == expected),
        "{name} at {bounds:?}: {backgrounds:?}, expected {expected:?}"
    );
    if expected.a < 1. {
        assert_eq!(
            backgrounds.len(),
            1,
            "{name} must not stack translucent fills"
        );
    }
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn explorer_opacity_fill_does_not_take_space_from_a_long_listing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("explorer-opacity-height", cx);
    for index in 0..80 {
        std::fs::write(h.folder.join(format!("file-{index}.txt")), "").unwrap();
    }
    h.toggle_explorer();
    let folder = h.folder.clone();
    let explorer = h
        .workspace
        .read_with(&h.cx, |workspace, _| workspace.explorer.clone());
    h.cx.update(|_, cx| {
        explorer.update(cx, |explorer, cx| {
            explorer.reread(std::collections::HashSet::from([folder]), &[], cx);
        });
    });
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let panel = h.cx.debug_bounds("file-explorer").unwrap();
    let rows = h.cx.debug_bounds("explorer-rows").unwrap();
    assert_eq!(
        rows.size.height,
        panel.size.height - px(crate::ui_dimensions::HEADER_HEIGHT),
        "a long folder must use all space below the header"
    );
}

#[gpui::test]
fn file_panes_switch_refuses_off_with_unsaved_edits(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("panes-refuse", cx);
    let viewer = h.open_dirty_viewer();

    h.set_panes(false);
    let (on, explorer, kept) = h.state();
    assert!(on && explorer && kept.is_some());
    assert!(h.switch_on());
    assert!(h.pending(), "the discard question waits for an answer");
    // A second "off" while the question is open starts no second chain.
    h.set_panes(false);
    assert!(h.switch_on() && h.pending());

    // Cancel ends the chain: nothing closes, and a later "off" asks again.
    h.cx.simulate_keystrokes("escape");
    h.cx.run_until_parked();
    assert!(!h.pending());
    assert!(h.state().0 && h.switch_on() && viewer.upgrade().is_some());
    h.set_panes(false);
    assert!(h.pending());
}

#[gpui::test]
fn saving_over_a_file_changed_on_disk_asks_first(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("viewer-conflict", cx);
    h.open_file();
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    let save = |h: &mut PanesHarness| {
        let viewer = viewer.clone();
        h.cx.update(|window, cx| viewer.update(cx, |viewer, cx| viewer.save_for_test(window, cx)));
        h.cx.run_until_parked();
    };
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| viewer.edit_for_test("mine", window, cx))
    });
    // An agent writes the file meanwhile.
    std::fs::write(&h.file, "agent").unwrap();
    h.cx.run_until_parked();

    save(&mut h);
    assert_eq!(std::fs::read_to_string(&h.file).unwrap(), "agent");
    // Cancel keeps both: the file on disk and the unsaved edits.
    h.cx.simulate_keystrokes("escape");
    h.cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&h.file).unwrap(), "agent");
    assert!(h.cx.update(|_, cx| viewer.read(cx).is_dirty()));

    save(&mut h);
    // Overwrite is the dialog's confirm button.
    h.cx.simulate_keystrokes("enter");
    h.cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&h.file).unwrap(), "mine");
    assert!(!h.cx.update(|_, cx| viewer.read(cx).is_dirty()));

    // Unchanged on disk since: saves at once.
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| viewer.edit_for_test("again", window, cx))
    });
    save(&mut h);
    assert_eq!(std::fs::read_to_string(&h.file).unwrap(), "again");
}

#[gpui::test]
fn a_file_is_read_in_the_background_and_shown_again_when_it_changes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("viewer-reload", cx);
    std::fs::write(&h.file, "first").unwrap();
    let (workspace, file) = (h.workspace.clone(), h.file.clone());
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            workspace.open_file_in(id, file, FilePlace::default(), window, cx);
        });
    });
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    let text = |h: &mut PanesHarness| h.cx.update(|_, cx| viewer.read(cx).text_for_test(cx));
    let reload = |h: &mut PanesHarness| {
        let viewer = viewer.clone();
        h.cx.update(|window, cx| {
            viewer.update(cx, |viewer, cx| viewer.reload_for_test(window, cx))
        });
        h.cx.run_until_parked();
    };
    // The panel is open at once; the text comes when the read ends.
    assert!(h.cx.update(|_, cx| viewer.read(cx).is_open()));
    assert_eq!(text(&mut h), None);
    h.cx.run_until_parked();
    assert_eq!(text(&mut h).as_deref(), Some("first"));

    std::fs::write(&h.file, "second").unwrap();
    reload(&mut h);
    assert_eq!(text(&mut h).as_deref(), Some("second"));
    assert!(!h.cx.update(|_, cx| viewer.read(cx).is_dirty()));

    // Unsaved edits are kept over a change on disk.
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| viewer.edit_for_test("mine", window, cx))
    });
    std::fs::write(&h.file, "third").unwrap();
    reload(&mut h);
    assert_eq!(text(&mut h).as_deref(), Some("mine"));

    // A file gone for a moment keeps showing what was read.
    h.mark_dirty(&viewer.downgrade(), false);
    std::fs::remove_file(&h.file).unwrap();
    reload(&mut h);
    assert_eq!(text(&mut h).as_deref(), Some("mine"));
}

#[gpui::test]
fn ctrl_f_searches_the_rendered_markdown_page(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("viewer-md-search", cx);
    let file = h.folder.join("notes.md");
    std::fs::write(
        &file,
        "# Title\n\nAlpha beta alpha.\n\nGamma ALPHA alphabet\n",
    )
    .unwrap();
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            workspace.open_file_in(id, file.clone(), FilePlace::default(), window, cx);
        });
    });
    h.cx.run_until_parked();
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    let count = |h: &mut PanesHarness| {
        h.cx.run_until_parked();
        h.cx.update(|_, cx| viewer.read(cx).search_count_for_test(cx))
    };
    let keys = |h: &mut PanesHarness, keys: &str| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(keys);
    };
    h.cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        viewer.update(cx, |viewer, cx| viewer.focus_page_for_test(window, cx));
    });

    // Ctrl+F in the page opens the bar, blank for an empty query.
    keys(&mut h, "ctrl-f");
    assert_eq!(count(&mut h).as_deref(), Some(""));
    h.cx.simulate_input("alpha");
    // Case is ignored and a match may sit inside a word.
    assert_eq!(count(&mut h).as_deref(), Some("1 of 4"));
    keys(&mut h, "enter");
    assert_eq!(count(&mut h).as_deref(), Some("2 of 4"));
    keys(&mut h, "shift-enter shift-enter");
    assert_eq!(count(&mut h).as_deref(), Some("4 of 4"), "wraps");
    keys(&mut h, "alt-w");
    assert_eq!(
        count(&mut h).as_deref(),
        Some("1 of 3"),
        "whole word, wrapped"
    );
    keys(&mut h, "alt-c");
    assert_eq!(count(&mut h).as_deref(), Some("1 of 1"), "and case");
    let (current, matches) =
        h.cx.update(|_, cx| viewer.read(cx).search_matches_for_test());
    assert_eq!(matches.len(), 1);
    assert_eq!(current, matches.first().cloned());

    // A reload searches the new text again.
    std::fs::write(&file, "alpha, alpha and alpha\n").unwrap();
    h.cx.update(|window, cx| viewer.update(cx, |viewer, cx| viewer.reload_for_test(window, cx)));
    // The current match was the second "alpha", at the offset of the new text's third.
    assert_eq!(
        count(&mut h).as_deref(),
        Some("3 of 3"),
        "the nearest match"
    );

    // Esc closes the bar and focuses the page; Ctrl+F brings the query back.
    keys(&mut h, "escape");
    assert_eq!(count(&mut h), None);
    let (current, matches) =
        h.cx.update(|_, cx| viewer.read(cx).search_matches_for_test());
    assert!(
        current.is_none() && matches.is_empty(),
        "highlights cleared"
    );
    assert!(h.cx.update(|window, cx| viewer.read(cx).page_focused_for_test(window, cx)));
    keys(&mut h, "ctrl-f");
    assert_eq!(count(&mut h).as_deref(), Some("1 of 3"));
    keys(&mut h, "x");
    assert_eq!(
        count(&mut h).as_deref(),
        Some("0 matches"),
        "the query was selected"
    );

    // Going to a line shows the raw view, which has no search yet: the bar closes and
    // Ctrl+F in the editor opens nothing.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            let place = FilePlace {
                line: Some(1),
                column: None,
            };
            workspace.open_file_in(id, file.clone(), place, window, cx);
        });
    });
    assert_eq!(count(&mut h), None);
    keys(&mut h, "ctrl-f");
    assert_eq!(count(&mut h), None);
}

#[gpui::test]
fn ctrl_f_searches_the_feature_page(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("viewer-gherkin-search", cx);
    let file = h.folder.join("pay.feature");
    let feature = "Feature: Shop\n  Scenario: Pay by card\n    Given a cart with\n      \
        | item | price |\n      | apple | 3 |\n    When I pay\n      \"\"\"\n      \
        card number\n      \"\"\"\n";
    std::fs::write(&file, feature).unwrap();
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            workspace.open_file_in(id, file.clone(), FilePlace::default(), window, cx);
        });
    });
    h.cx.run_until_parked();
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    let count = |h: &mut PanesHarness| {
        h.cx.run_until_parked();
        h.cx.update(|_, cx| viewer.read(cx).search_count_for_test(cx))
    };
    let keys = |h: &mut PanesHarness, keys: &str| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(keys);
    };
    // The text of each match, the current one first.
    let found = |h: &mut PanesHarness| {
        let page =
            h.cx.update(|_, cx| viewer.read(cx).rendered_gherkin_for_test(cx));
        let Some(Ok(page)) = page else {
            panic!("the feature page shows");
        };
        let (current, matches) =
            h.cx.update(|_, cx| viewer.read(cx).search_matches_for_test());
        let current = current.map(|range| page[range].to_owned());
        let matches: Vec<String> = matches
            .into_iter()
            .map(|range| page[range].to_owned())
            .collect();
        (current, matches)
    };
    h.cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        viewer.update(cx, |viewer, cx| viewer.focus_page_for_test(window, cx));
    });

    // A card title and a doc string.
    keys(&mut h, "ctrl-f");
    h.cx.simulate_input("card");
    assert_eq!(count(&mut h).as_deref(), Some("1 of 2"));
    assert_eq!(
        found(&mut h),
        (Some("card".to_owned()), vec!["card".to_owned(); 2])
    );
    // A step and a table cell.
    keys(&mut h, "ctrl-f");
    h.cx.simulate_input("a");
    keys(&mut h, "alt-w");
    assert_eq!(
        count(&mut h).as_deref(),
        Some("1 of 1"),
        "the step's lone a"
    );
    keys(&mut h, "ctrl-f");
    h.cx.simulate_input("apple");
    assert_eq!(count(&mut h).as_deref(), Some("1 of 1"));
    assert_eq!(found(&mut h).0.as_deref(), Some("apple"));

    // A reload searches the new text again.
    std::fs::write(
        &file,
        feature.replace("| 3 |", "| 3 |\n      | apple | 4 |"),
    )
    .unwrap();
    h.cx.update(|window, cx| viewer.update(cx, |viewer, cx| viewer.reload_for_test(window, cx)));
    assert_eq!(count(&mut h).as_deref(), Some("1 of 2"));

    // The file loses its Feature line: the source under the note has no search, so the bar
    // closes and the source takes the field's keyboard.
    h.cx.update(|window, _| window.activate_window());
    std::fs::write(&file, "Scenario: Pay\n  Given an apple\n").unwrap();
    h.cx.update(|window, cx| viewer.update(cx, |viewer, cx| viewer.reload_for_test(window, cx)));
    assert_eq!(count(&mut h), None);
    assert!(h.cx.update(|window, cx| viewer.read(cx).editor_focused_for_test(window, cx)));
    keys(&mut h, "ctrl-f");
    assert_eq!(count(&mut h), None, "no search under the note");
}

#[gpui::test]
fn edits_typed_while_a_save_writes_stay_unsaved(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("viewer-save-race", cx);
    h.open_file();
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    let edit = |h: &mut PanesHarness, text: &'static str| {
        let viewer = viewer.clone();
        h.cx.update(|window, cx| {
            viewer.update(cx, |viewer, cx| viewer.edit_for_test(text, window, cx))
        });
    };
    let save = |h: &mut PanesHarness| {
        let viewer = viewer.clone();
        h.cx.update(|window, cx| viewer.update(cx, |viewer, cx| viewer.save_for_test(window, cx)));
    };
    edit(&mut h, "saved");
    save(&mut h);
    edit(&mut h, "typed later");
    h.cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&h.file).unwrap(), "saved");
    assert!(h.cx.update(|_, cx| viewer.read(cx).is_dirty()));

    // Two saves in a row write one after the other: the last text wins, without a question.
    save(&mut h);
    edit(&mut h, "last");
    save(&mut h);
    h.cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&h.file).unwrap(), "last");
    assert!(!h.cx.update(|_, cx| viewer.read(cx).is_dirty()));
}

#[gpui::test]
fn saving_fixed_json_in_the_rendered_view_shows_it_pretty(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("viewer-json-save", cx);
    let file = h.folder.join("data.json");
    std::fs::write(&file, "{\"a\": 1,}").unwrap();
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            workspace.open_file_in(id, file.clone(), FilePlace::default(), window, cx);
        });
    });
    h.cx.run_until_parked();
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    let rendered = |h: &mut PanesHarness| {
        h.cx.update(|_, cx| viewer.read(cx).rendered_json_for_test(cx))
    };
    assert!(
        matches!(rendered(&mut h), Some(Err(_))),
        "opens on the invalid JSON view"
    );

    // A save that leaves the JSON invalid replaces the error shown.
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| {
            viewer.edit_for_test("{\"a\": 1,\n}", window, cx)
        })
    });
    h.cx.update(|window, cx| viewer.update(cx, |viewer, cx| viewer.save_for_test(window, cx)));
    h.cx.run_until_parked();
    let Some(Err(err)) = rendered(&mut h) else {
        panic!("still the invalid JSON view");
    };
    assert!(err.contains("2"), "the error of the saved text: {err}");

    // The invalid view shows the editor: fix the text there and save.
    h.cx.update(|window, _| window.activate_window());
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| viewer.focus_editor_for_test(window, cx))
    });
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| {
            viewer.edit_for_test("{\"a\": 1}", window, cx)
        })
    });
    h.cx.update(|window, cx| viewer.update(cx, |viewer, cx| viewer.save_for_test(window, cx)));
    h.cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"a\": 1}");
    assert_eq!(rendered(&mut h), Some(Ok("{\n  \"a\": 1\n}".to_owned())));
    assert!(
        h.cx.update(|window, cx| viewer.read(cx).pretty_json_focused_for_test(window, cx)),
        "the pretty view takes the keyboard from the raw editor"
    );
}

#[gpui::test]
fn saving_a_fixed_feature_file_in_the_rendered_view_shows_its_page(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("viewer-gherkin-save", cx);
    let file = h.folder.join("pay.feature");
    std::fs::write(&file, "Scenario: Pay\n  Given a cart\n").unwrap();
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            workspace.open_file_in(id, file.clone(), FilePlace::default(), window, cx);
        });
    });
    h.cx.run_until_parked();
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    let rendered = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.run_until_parked();
        h.cx.update(|_, cx| viewer.read(cx).rendered_gherkin_for_test(cx))
    };
    assert_eq!(
        rendered(&mut h),
        Some(Err("Not a Gherkin feature: no Feature line.".to_owned())),
        "opens on the source under the note"
    );

    // The note shows the editor: add the Feature line there and save.
    h.cx.update(|window, _| window.activate_window());
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| viewer.focus_editor_for_test(window, cx))
    });
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| {
            viewer.edit_for_test(
                "Feature: Shop\nScenario: Pay\n  Given a <cart>\n",
                window,
                cx,
            )
        })
    });
    h.cx.update(|window, cx| viewer.update(cx, |viewer, cx| viewer.save_for_test(window, cx)));
    let Some(Ok(page)) = rendered(&mut h) else {
        panic!("the feature page shows");
    };
    assert!(page.contains("Feature: Shop"), "{page}");
    assert!(page.contains("Scenario: Pay"), "{page}");
    assert!(page.contains("Given a <cart>"), "shown as written: {page}");
    assert!(!page.contains("[!"), "the card marker is not text: {page}");
    assert!(
        h.cx.update(|window, cx| viewer.read(cx).gherkin_page_focused_for_test(window, cx)),
        "the page takes the keyboard from the raw editor"
    );
}

#[gpui::test]
fn a_feature_page_with_the_keyboard_that_becomes_unreadable_hands_it_to_the_source(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("viewer-gherkin-reload", cx);
    let file = h.folder.join("pay.feature");
    std::fs::write(&file, "Feature: Shop\nScenario: Pay\n  Given a cart\n").unwrap();
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            workspace.open_file_in(id, file.clone(), FilePlace::default(), window, cx);
        });
    });
    h.cx.run_until_parked();
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    let rendered = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.run_until_parked();
        h.cx.update(|_, cx| viewer.read(cx).rendered_gherkin_for_test(cx))
    };
    let reload = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            viewer.update(cx, |viewer, cx| viewer.reload_for_test(window, cx))
        });
        h.cx.run_until_parked();
    };
    let Some(Ok(page)) = rendered(&mut h) else {
        panic!("opens on the page");
    };
    assert!(page.contains("Given a cart"), "{page}");

    // The page keeps its place when the file changes; the new text shows.
    std::fs::write(&file, "Feature: Shop\nScenario: Pay\n  Given a basket\n").unwrap();
    reload(&mut h);
    let Some(Ok(page)) = rendered(&mut h) else {
        panic!("still the page");
    };
    assert!(page.contains("Given a basket"), "{page}");

    // The page holds the keyboard when the file loses its Feature line.
    h.cx.update(|window, _| window.activate_window());
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| viewer.focus_rendered_for_test(window, cx))
    });
    assert!(h.cx.update(|window, cx| viewer.read(cx).gherkin_page_focused_for_test(window, cx)));
    std::fs::write(&file, "Scenario: Pay\n  Given a basket\n").unwrap();
    reload(&mut h);
    assert!(matches!(rendered(&mut h), Some(Err(_))), "the note shows");
    assert!(
        h.cx.update(|window, cx| viewer.read(cx).editor_focused_for_test(window, cx)),
        "the source under the note takes the keyboard"
    );

    // Fixed, the page is back.
    std::fs::write(&file, "Feature: Shop\nScenario: Pay\n  Given a cart\n").unwrap();
    reload(&mut h);
    assert!(matches!(rendered(&mut h), Some(Ok(_))));
}

#[gpui::test]
fn file_panes_switch_off_after_discarding_every_edit(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("panes-discard", cx);
    let viewer = h.open_dirty_viewer();
    let editor_point = h.cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        gpui_kit::point(
            window.viewport_size().width - px(100.),
            window.viewport_size().height - px(100.),
        )
    });
    h.cx.simulate_mouse_down(
        editor_point,
        MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    h.cx.simulate_mouse_up(
        editor_point,
        MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    let workspace = h.workspace.clone();
    let terminal_focused = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            workspace.read(cx).tabs[0]
                .view
                .focus_handle(cx)
                .is_focused(window)
        })
    };
    assert!(
        !terminal_focused(&mut h),
        "the viewer starts with the keyboard"
    );

    h.set_panes(false);
    assert!(h.pending());
    // Discard is the dialog's confirm button.
    h.cx.simulate_keystrokes("enter");
    h.cx.run_until_parked();
    let (on, explorer, none) = h.state();
    assert!(!on && !explorer && none.is_none());
    assert!(!h.switch_on() && !h.pending());
    assert!(viewer.upgrade().is_none(), "the viewer must be dropped");
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        terminal_focused(&mut h),
        "Discard must return the keyboard to the terminal"
    );
}

#[gpui::test]
fn file_panes_switch_hides_both_panes_and_keeps_widths(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("panes-widths", cx);
    let saved_widths = h.save_widths();

    // On: the explorer toggles and a file opens in the viewer.
    h.toggle_explorer();
    h.open_file();
    let (on, explorer, viewer) = h.state();
    assert!(on && explorer);
    let viewer = viewer.expect("the viewer opens while the panes are on");

    // Edits resolved: both panes go, the viewer entity (and its watcher) is dropped.
    h.mark_dirty(&viewer, false);
    h.set_panes(false);
    let (on, explorer, none) = h.state();
    assert!(!on && !explorer && none.is_none());
    assert!(viewer.upgrade().is_none(), "the viewer must be dropped");
    assert_eq!(h.widths(), saved_widths);

    // Off: the toggle does nothing, a file link opens no viewer.
    h.toggle_explorer();
    h.open_file();
    let (_, explorer, none) = h.state();
    assert!(!explorer && none.is_none());
    assert_eq!(h.widths(), saved_widths);

    // On again: the toggle works, the widths are what they were.
    h.set_panes(true);
    h.toggle_explorer();
    let (on, explorer, none) = h.state();
    assert!(on && explorer && none.is_none());
    assert_eq!(h.widths(), saved_widths);
    h.open_file();
    assert!(h.state().2.is_some());
}

#[gpui::test]
fn duplicate_shortcut_does_not_send_eof_to_the_original_terminal(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;
    use std::cell::RefCell;

    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
        crate::terminal_view::init(cx);
        init(cx);
        cx.set_global(crate::terminal_view::test_sessions::DetachedSessions);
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
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let original = workspace.read_with(&cx, |workspace, _| workspace.tabs[0].view.clone());
    cx.update(|window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("ctrl-shift-d").unwrap(), cx);
    });
    workspace.read_with(&cx, |workspace, cx| {
        assert_eq!(workspace.tabs.len(), 2);
        assert_eq!(workspace.active, 1);
        assert_eq!(workspace.tabs[0].view, original);
        assert_eq!(
            workspace.tabs[1].spec.program,
            workspace.tabs[0].spec.program
        );
        assert_eq!(workspace.tabs[1].spec.args, workspace.tabs[0].spec.args);
        assert!(
            !original.read(cx).session.awaiting_echo(),
            "the duplicate shortcut must not send Ctrl+D to the original terminal"
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_keystrokes("ctrl-1");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    for shortcut in [
        "ctrl-shift-b",
        "ctrl-shift-b",
        "ctrl-|",
        "ctrl-|",
        "ctrl-shift-a",
    ] {
        cx.simulate_keystrokes(shortcut);
        assert!(
            !original.read_with(&cx, |view, _| view.session.awaiting_echo()),
            "{shortcut} must not reach the terminal"
        );
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert_eq!(workspace.read_with(&cx, |workspace, _| workspace.active), 0);
    cx.simulate_keystrokes("ctrl-d");
    assert!(
        original.read_with(&cx, |view, _| view.session.awaiting_echo()),
        "plain Ctrl+D must still reach the terminal"
    );
}

#[gpui::test]
fn tab_actions_capture_shortcuts_while_search_has_focus(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;
    use std::cell::RefCell;

    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        init(cx);
    });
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
        workspace.update(cx, |workspace, cx| workspace.focus_search(window, cx));
        *capture.borrow_mut() = Some(workspace.clone());
        Root::new(workspace, window, cx)
    });
    let workspace = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_keystrokes("ctrl-alt-shift-b");
    assert!(workspace.read_with(&cx, |workspace, _| workspace.sidebar_visible));
    cx.simulate_keystrokes("ctrl-b");
    assert!(workspace.read_with(&cx, |workspace, _| workspace.sidebar_visible));
    cx.simulate_keystrokes("ctrl-shift-b");
    assert!(!workspace.read_with(&cx, |workspace, _| workspace.sidebar_visible));
    assert!(workspace.read_with(&cx, |workspace, cx| workspace.search.query(cx).is_empty()));
}

#[gpui::test]
fn startup_fallback_warning_is_deferred_until_the_root_exists(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;

    cx.update(gpui_kit::init);
    cx.update(settings_file::init_in_memory);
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
            workspace.warn_shell_fallback(
                "Could not start broken-shell: executable not found".into(),
                window,
                cx,
            );
        });
        Root::new(workspace, window, cx)
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    assert_eq!(cx.window_title().as_deref(), Some(about::APP_NAME));
    cx.update(|window, cx| assert_eq!(window.notifications(cx).len(), 1));
    assert!(cx.shown_system_notifications().is_empty());
}

#[gpui::test]
fn new_tabs_open_below_the_selected_tab(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("new-tab-below", cx);
    let workspace = h.workspace.clone();
    // Open a tab the way the `+` menu, Ctrl+Shift+T and the explorer do; returns its id.
    let open = |h: &mut PanesHarness, select: u64| -> u64 {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                let index = workspace.tab_index(select).unwrap();
                workspace.activate(index, window, cx);
                let spec = workspace.tabs[0].spec.clone();
                workspace.open_tab_or_notify(spec, window, cx);
                let tab = workspace.active_tab().unwrap();
                wait_for_exit(&tab.view.read(cx).session);
                tab.id
            })
        })
    };
    let order = |h: &mut PanesHarness| {
        workspace.read_with(&h.cx, |workspace, _| {
            let ids: Vec<u64> = workspace.tabs.iter().map(|tab| tab.id).collect();
            assert_eq!(ids, workspace.layout.tabs());
            ids
        })
    };
    let first = order(&mut h)[0];
    let second = open(&mut h, first);
    let third = open(&mut h, second);
    // Selected first of three: the new tab is second.
    let below_first = open(&mut h, first);
    assert_eq!(order(&mut h), vec![first, below_first, second, third]);
    // In a group: right below the selected tab, in the group.
    let group = h.cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            let group = workspace.layout.new_group_with(second, "G").unwrap();
            workspace.layout.move_to_group(third, group);
            workspace.sync_order(cx);
            group
        })
    });
    let in_group = open(&mut h, second);
    assert_eq!(
        order(&mut h),
        vec![first, below_first, second, in_group, third]
    );
    workspace.read_with(&h.cx, |workspace, _| {
        assert_eq!(
            workspace.layout.group(group).unwrap().tabs(),
            &[second, in_group, third]
        );
    });
    // Below a pinned tab: ungrouped, first after the pinned ones.
    h.cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.layout.toggle_pin(first);
            workspace.layout.toggle_pin(third);
            workspace.sync_order(cx);
        })
    });
    let below_pinned = open(&mut h, first);
    assert_eq!(
        order(&mut h),
        vec![first, third, below_pinned, below_first, second, in_group]
    );
    workspace.read_with(&h.cx, |workspace, _| {
        assert_eq!(workspace.layout.group_of(below_pinned), None);
        assert_eq!(workspace.active_tab().unwrap().id, below_pinned);
    });
    // From the settings page: below the tab under the page, and the page leaves.
    let under_page = h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let index = workspace.tab_index(second).unwrap();
            workspace.activate(index, window, cx);
            workspace.open_settings(window, cx);
            let spec = workspace.tabs[0].spec.clone();
            workspace.open_tab_or_notify(spec, window, cx);
            assert!(!workspace.settings.shows_page());
            let tab = workspace.active_tab().unwrap();
            wait_for_exit(&tab.view.read(cx).session);
            tab.id
        })
    });
    let expected = [
        first,
        third,
        below_pinned,
        below_first,
        second,
        under_page,
        in_group,
    ];
    assert_eq!(order(&mut h), expected);
}

#[gpui::test]
fn closed_tabs_release_their_terminal_view(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("closed-tab-released", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let spec = workspace.tabs[0].spec.clone();
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.tabs.last().unwrap().view.read(cx).session);
        })
    });
    h.cx.run_until_parked();
    let views: Vec<_> = workspace.read_with(&h.cx, |workspace, _| {
        workspace
            .tabs
            .iter()
            .map(|tab| tab.view.downgrade())
            .collect()
    });
    assert_eq!(views.len(), 2);
    // Each view has been drawn, so a frame's elements, listeners or cache had the chance to
    // hold it.
    for index in [1, 0] {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.activate(index, window, cx));
            window.draw(cx).clear(cx);
        });
    }

    // A closed tab that is not the last: another tab is drawn in its place.
    let close_first = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.close_tab(0, window, cx));
        });
        h.cx.run_until_parked();
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.run_until_parked();
    };
    close_first(&mut h);
    assert!(
        views[0].upgrade().is_none(),
        "a closed tab's terminal view (and its session) must be dropped"
    );
    assert!(views[1].upgrade().is_some());

    // The last tab: the empty state is drawn in its place.
    close_first(&mut h);
    assert!(workspace.read_with(&h.cx, |workspace, _| workspace.tabs.is_empty()));
    assert!(
        views[1].upgrade().is_none(),
        "the last closed tab's terminal view (and its session) must be dropped"
    );
}

#[gpui::test]
fn busy_tabs_are_asked_about_before_closing(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::WindowExt;
    use term_core::SessionEvent;

    let mut h = PanesHarness::new("busy-close", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            for _ in 0..3 {
                let spec = workspace.tabs[0].spec.clone();
                workspace.open_tab_or_notify(spec, window, cx);
                wait_for_exit(&workspace.tabs.last().unwrap().view.read(cx).session);
            }
        })
    });
    h.cx.run_until_parked();
    let ids: Vec<u64> = workspace.read_with(&h.cx, |workspace, _| {
        workspace.tabs.iter().map(|tab| tab.id).collect()
    });
    assert_eq!(ids.len(), 4);
    // The middle tab runs a command (`C` mark without `D`).
    h.cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.tabs[1].view.update(cx, |view, cx| {
                view.revive_for_test();
                view.dispatch_test_event(SessionEvent::CommandStarted(Some("sleep 9".into())), cx);
            });
        })
    });
    h.cx.run_until_parked();

    let dialog = |h: &mut PanesHarness| h.cx.update(|window, cx| window.has_active_dialog(cx));
    let tab_count = |h: &mut PanesHarness| {
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.tabs.len())
    };
    // Closes the open dialogs with Esc, top first, and returns how many there were.
    let dismiss_all = |h: &mut PanesHarness| {
        let mut count = 0;
        while h.cx.update(|window, cx| window.has_active_dialog(cx)) {
            assert!(count < 5, "dialogs did not close");
            h.cx.simulate_keystrokes("escape");
            h.cx.run_until_parked();
            count += 1;
        }
        count
    };
    let close_tab = |h: &mut PanesHarness, id: u64| {
        let workspace = h.workspace.clone();
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                let index = workspace.tab_index(id).unwrap();
                workspace.close_tab(index, window, cx);
            })
        });
        h.cx.run_until_parked();
    };
    let allow_close_or_ask = |h: &mut PanesHarness| {
        let workspace = h.workspace.clone();
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.allow_close_or_ask(window, cx))
        })
    };

    // A busy tab asks; Cancel (Esc) keeps it.
    close_tab(&mut h, ids[1]);
    assert!(dialog(&mut h));
    assert_eq!(tab_count(&mut h), 4);
    h.cx.simulate_keystrokes("escape");
    h.cx.run_until_parked();
    assert!(!dialog(&mut h));
    assert_eq!(tab_count(&mut h), 4);

    // The window manager's close asks once, however often it is repeated; Cancel clears that.
    assert!(!allow_close_or_ask(&mut h));
    assert!(!allow_close_or_ask(&mut h));
    assert_eq!(dismiss_all(&mut h), 1);
    assert!(!allow_close_or_ask(&mut h));
    assert_eq!(dismiss_all(&mut h), 1);

    // Another dialog is open: the window manager's close still asks, on top of it, once.
    let open_other_dialog = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            window.open_alert_dialog(cx, |alert, _, _| alert.title("Other").show_cancel(true))
        });
        h.cx.run_until_parked();
    };
    open_other_dialog(&mut h);
    assert!(!allow_close_or_ask(&mut h));
    assert!(!allow_close_or_ask(&mut h));
    assert_eq!(dismiss_all(&mut h), 2);
    // Cancelling the question leaves the other dialog, and a new close asks again.
    open_other_dialog(&mut h);
    assert!(!allow_close_or_ask(&mut h));
    h.cx.simulate_keystrokes("escape");
    h.cx.run_until_parked();
    assert!(dialog(&mut h));
    assert!(!allow_close_or_ask(&mut h));
    assert_eq!(dismiss_all(&mut h), 2);

    // An idle tab closes silently.
    close_tab(&mut h, ids[3]);
    assert!(!dialog(&mut h));
    assert_eq!(tab_count(&mut h), 3);

    // Several tabs, one busy and one idle: one question; Cancel closes nothing.
    let close_busy_and_idle = |h: &mut PanesHarness| {
        let workspace = h.workspace.clone();
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.close_tabs(vec![ids[1], ids[2]], window, cx)
            })
        });
        h.cx.run_until_parked();
    };
    close_busy_and_idle(&mut h);
    assert_eq!(dismiss_all(&mut h), 1);
    assert_eq!(tab_count(&mut h), 3);

    // Its Close button (Enter) closes both.
    close_busy_and_idle(&mut h);
    assert!(dialog(&mut h));
    h.cx.simulate_keystrokes("enter");
    h.cx.run_until_parked();
    assert!(!dialog(&mut h));
    assert_eq!(tab_count(&mut h), 1);

    // Nothing busy: the window may close without a question.
    assert!(allow_close_or_ask(&mut h));
    assert!(!dialog(&mut h));
}

#[gpui::test]
fn back_forward_and_last_tab_follow_the_selected_tabs(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("tab-history", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            for _ in 0..3 {
                let spec = workspace.tabs[0].spec.clone();
                workspace.open_tab_or_notify(spec, window, cx);
                wait_for_exit(&workspace.tabs.last().unwrap().view.read(cx).session);
            }
        })
    });
    h.cx.run_until_parked();
    let ids: Vec<u64> = workspace.read_with(&h.cx, |workspace, _| {
        workspace.tabs.iter().map(|tab| tab.id).collect()
    });
    let run = |h: &mut PanesHarness,
               f: fn(&mut WorkspaceView, &mut Window, &mut Context<WorkspaceView>)| {
        h.cx.update(|window, cx| workspace.update(cx, |workspace, cx| f(workspace, window, cx)));
        h.cx.run_until_parked();
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.active_tab().unwrap().id)
    };
    let select = |h: &mut PanesHarness, id: u64| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                let index = workspace.tab_index(id).unwrap();
                workspace.activate(index, window, cx);
            })
        });
    };
    select(&mut h, ids[0]);
    select(&mut h, ids[2]);
    select(&mut h, ids[3]);
    assert_eq!(run(&mut h, WorkspaceView::go_back), ids[2]);
    assert_eq!(run(&mut h, WorkspaceView::go_back), ids[0]);
    assert_eq!(run(&mut h, WorkspaceView::go_forward), ids[2]);
    // Last tab switches between two tabs.
    assert_eq!(run(&mut h, WorkspaceView::last_tab), ids[0]);
    assert_eq!(run(&mut h, WorkspaceView::last_tab), ids[2]);

    // A closed tab leaves the history: Back skips it.
    select(&mut h, ids[1]);
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let index = workspace.tab_index(ids[2]).unwrap();
            workspace.close_tab(index, window, cx);
        })
    });
    h.cx.run_until_parked();
    assert_eq!(run(&mut h, WorkspaceView::go_back), ids[0]);
}

#[gpui::test]
fn the_viewer_watches_the_folder_of_the_file_shown(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("viewer-watch", cx);
    h.toggle_explorer();
    h.open_file();
    let viewer = h
        .state()
        .2
        .expect("the viewer opens while the panes are on");
    let folder = h.file.parent().unwrap().to_path_buf();
    let watched = |h: &mut PanesHarness| {
        h.cx.update(|_, cx| viewer.upgrade().unwrap().read(cx).watched_for_test())
    };
    assert_eq!(watched(&mut h), [folder].into());
}

#[gpui::test]
fn closing_the_window_asks_about_unsaved_viewer_edits(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("close-unsaved", cx);
    let workspace = h.workspace.clone();
    let allow_close_or_ask = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.allow_close_or_ask(window, cx))
        })
    };
    let dialog = |h: &mut PanesHarness| h.cx.update(|window, cx| window.has_active_dialog(cx));
    assert!(allow_close_or_ask(&mut h), "nothing unsaved: no question");

    let viewer = h.open_dirty_viewer();
    assert!(!allow_close_or_ask(&mut h));
    h.cx.run_until_parked();
    assert!(dialog(&mut h));
    // Asked once, however often the window manager repeats its close.
    assert!(!allow_close_or_ask(&mut h));
    h.cx.run_until_parked();
    h.cx.simulate_keystrokes("escape");
    h.cx.run_until_parked();
    assert!(!dialog(&mut h), "one question only");
    assert!(h.cx.update(|_, cx| viewer.upgrade().unwrap().read(cx).is_dirty()));

    // Cancelled: a new close asks again.
    assert!(!allow_close_or_ask(&mut h));
    h.cx.run_until_parked();
    assert!(dialog(&mut h));
    h.cx.simulate_keystrokes("escape");
    h.cx.run_until_parked();

    // Cancelled with its own Cancel button, which bypasses the alert's close: asks again too.
    if cfg!(debug_assertions) {
        // The dialog slides in over real time: without this, the button the click aims at
        // may have moved on by the next frame, under a loaded test run.
        h.cx.update(|_, cx| cx.set_reduce_motion(true));
        assert!(!allow_close_or_ask(&mut h));
        h.cx.run_until_parked();
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        let cancel = h.cx.debug_bounds("close-unsaved-cancel").unwrap().center();
        h.cx.simulate_mouse_down(cancel, MouseButton::Left, Default::default());
        h.cx.simulate_mouse_up(cancel, MouseButton::Left, Default::default());
        h.cx.run_until_parked();
        assert!(!dialog(&mut h), "Cancel closes the question");
        assert!(!allow_close_or_ask(&mut h));
        h.cx.run_until_parked();
        assert!(dialog(&mut h), "the next close asks again");
        h.cx.simulate_keystrokes("escape");
        h.cx.run_until_parked();
    }
    h.mark_dirty(&viewer, false);
    assert!(allow_close_or_ask(&mut h));
}

#[gpui::test]
fn settings_page_hides_the_viewer_and_opening_a_file_shows_the_tab(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("settings-viewer", cx);
    let viewer = h.open_dirty_viewer();
    let workspace = h.workspace.clone();
    let shown = |h: &mut PanesHarness| {
        h.workspace.read_with(&h.cx, |workspace, cx| {
            (
                workspace.settings.shows_page(),
                workspace.active_viewer(cx).is_some(),
            )
        })
    };
    assert_eq!(shown(&mut h), (false, true));
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_settings(window, cx))
    });
    h.cx.run_until_parked();
    assert_eq!(shown(&mut h), (true, false), "the page hides the viewer");
    let (_, _, kept) = h.state();
    assert_eq!(kept, Some(viewer.clone()), "the tab keeps its viewer");
    h.cx.update(|_, cx| {
        let viewer = viewer.upgrade().unwrap();
        assert!(viewer.read(cx).is_open() && viewer.read(cx).is_dirty());
    });
    let page_focused =
        h.cx.update(|window, cx| workspace.read(cx).settings.focus().is_focused(window));
    assert!(page_focused, "the hidden viewer doesn't keep the keyboard");
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.close_settings(window, cx))
    });
    h.cx.run_until_parked();
    assert_eq!(
        shown(&mut h),
        (false, true),
        "the viewer comes back with the tab"
    );
    h.cx.update(|_, cx| assert!(viewer.upgrade().unwrap().read(cx).is_dirty()));
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_settings(window, cx))
    });
    h.cx.run_until_parked();
    // Opening a file in the selected tab gives the tab its place back.
    h.mark_dirty(&viewer, false);
    h.open_file();
    assert_eq!(shown(&mut h), (false, true), "the file opens in sight");
}

/// A reveal outside the explorer's folder is resolved off the UI thread; the workspace turns
/// the explorer's `RevealOutside` event into a toast, and a reveal inside shows none.
#[gpui::test]
fn revealing_outside_the_explorer_folder_toasts(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("reveal-toast", cx);
    let inside = h.folder.join("inside");
    let outside =
        std::env::temp_dir().join(format!("agentws-reveal-toast-out-{}", std::process::id()));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    h.toggle_explorer();
    h.cx.run_until_parked();
    let workspace = h.workspace.clone();
    let reveal = |h: &mut PanesHarness, folder: PathBuf| {
        h.cx.update(|_, cx| {
            let explorer = workspace.read(cx).explorer.clone();
            explorer.update(cx, |explorer, cx| explorer.reveal(folder, cx));
        });
        h.cx.run_until_parked();
        h.cx.update(|window, cx| window.notifications(cx).len())
    };
    assert_eq!(reveal(&mut h, inside), 0, "inside the root: no toast");
    assert_eq!(
        reveal(&mut h, outside.clone()),
        1,
        "outside the root: one toast"
    );
    let _ = std::fs::remove_dir_all(&outside);
}

#[gpui::test]
fn settings_page_hides_the_explorer_and_keeps_it_as_it_was(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("settings-explorer", cx);
    let sub = h.folder.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("inner.txt"), "x").unwrap();
    let width = h.save_widths().1.get();
    h.toggle_explorer();
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| {
        let explorer = workspace.read(cx).explorer.clone();
        explorer.update(cx, |explorer, cx| explorer.reveal(sub.clone(), cx));
    });
    // Folders are read off the UI thread.
    h.cx.run_until_parked();
    // (page shows, explorer remembered on, on screen, width taken)
    let panes = |h: &mut PanesHarness| {
        h.workspace.read_with(&h.cx, |workspace, cx| {
            (
                workspace.settings.shows_page(),
                workspace.explorer_visible,
                workspace.explorer_shown(),
                workspace.fixed_panes_width(cx) - workspace.sidebar_width(),
            )
        })
    };
    // (root, expanded folders)
    let tree = |h: &mut PanesHarness| {
        h.workspace.read_with(&h.cx, |workspace, cx| {
            workspace.explorer.read(cx).expanded_for_test()
        })
    };
    assert_eq!(panes(&mut h), (false, true, true, width));
    let tree_before = tree(&mut h);
    assert!(tree_before.1.contains(&sub), "the folder is expanded");
    let page = |h: &mut PanesHarness| {
        let workspace = h.workspace.clone();
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.open_settings(window, cx))
        });
        h.cx.run_until_parked();
    };
    page(&mut h);
    assert_eq!(
        panes(&mut h),
        (true, true, false, 0.),
        "the page hides the explorer and gives its width back"
    );
    assert_eq!(
        tree(&mut h),
        tree_before,
        "hiding keeps the folder and expanded folders"
    );
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.close_settings(window, cx))
    });
    h.cx.run_until_parked();
    assert_eq!(panes(&mut h), (false, true, true, width));
    assert_eq!(
        tree(&mut h),
        tree_before,
        "the explorer comes back as it was"
    );

    // The shortcut (and the button, same method) on the page goes back to the tab with the
    // explorer shown.
    for remembered in [true, false] {
        if !remembered {
            h.toggle_explorer();
        }
        page(&mut h);
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(&format!("ctrl-{EXPLORER_KEY}"));
        h.cx.run_until_parked();
        let (page_shows, _, explorer_shown, _) = panes(&mut h);
        assert_eq!(
            (page_shows, explorer_shown),
            (false, true),
            "remembered on: {remembered}"
        );
        let terminal_focused = h.cx.update(|window, cx| {
            workspace.read(cx).tabs[0]
                .view
                .focus_handle(cx)
                .is_focused(window)
        });
        assert!(terminal_focused, "the tab's terminal gets the keyboard");
    }
}

#[gpui::test]
fn explorer_dims_what_git_ignores_until_it_hides(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("explorer-ignored", cx);
    let initialized = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&h.folder)
        .status()
        .is_ok_and(|status| status.success());
    if !initialized {
        eprintln!("git not available, skipping");
        return;
    }
    std::fs::write(h.folder.join(".gitignore"), "target/\n*.log\n").unwrap();
    let debug = h.folder.join("target").join("debug");
    std::fs::create_dir_all(&debug).unwrap();
    std::fs::write(debug.join("app"), "").unwrap();
    std::fs::write(h.folder.join("a.log"), "").unwrap();
    // (dimmed row names, folders holding git state)
    let dimmed = |h: &mut PanesHarness| {
        h.cx.run_until_parked();
        h.workspace.read_with(&h.cx, |workspace, cx| {
            workspace.explorer.read(cx).ignored_for_test()
        })
    };
    h.toggle_explorer();
    assert_eq!(
        dimmed(&mut h),
        (vec![".git".into(), "target".into(), "a.log".into()], 1),
        "git's answer for the root dims its ignored entries, not the sources"
    );
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| {
        let explorer = workspace.read(cx).explorer.clone();
        explorer.update(cx, |explorer, cx| explorer.reveal(debug.clone(), cx));
    });
    assert_eq!(
        dimmed(&mut h),
        (
            vec![
                ".git".into(),
                "target".into(),
                "debug".into(),
                "app".into(),
                "a.log".into()
            ],
            3
        ),
        "what an ignored folder holds is dimmed"
    );
    // The watcher is unavailable in tests: report the in-place `.gitignore` edit by hand.
    std::fs::write(h.folder.join(".gitignore"), "target/\n").unwrap();
    let (root, gitignore) = (h.folder.clone(), h.folder.join(".gitignore"));
    h.cx.update(|_, cx| {
        let explorer = workspace.read(cx).explorer.clone();
        explorer.update(cx, |explorer, cx| {
            explorer.reread([root].into(), &[gitignore], cx)
        });
    });
    assert_eq!(
        dimmed(&mut h).0,
        vec![
            ".git".to_string(),
            "target".into(),
            "debug".into(),
            "app".into()
        ],
        "a changed `.gitignore` asks git again, so `a.log` is no longer dimmed"
    );
    h.toggle_explorer();
    assert_eq!(
        dimmed(&mut h),
        (Vec::new(), 0),
        "hiding the explorer drops git's answers"
    );
}

#[gpui::test]
fn git_status_switch_drops_branch_colors_and_dimming_live(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("git-status-switch", cx);
    let initialized = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&h.folder)
        .status()
        .is_ok_and(|status| status.success());
    if !initialized {
        eprintln!("git not available, skipping");
        return;
    }
    std::fs::write(h.folder.join(".gitignore"), "*.log\n").unwrap();
    std::fs::write(h.folder.join("a.log"), "").unwrap();
    // (dimmed row names, folders holding git state, colored paths, the tab shows a branch)
    let git_state = |h: &mut PanesHarness| {
        h.cx.executor().advance_clock(Duration::from_secs(1));
        h.cx.run_until_parked();
        h.workspace.read_with(&h.cx, |workspace, cx| {
            let explorer = workspace.explorer.read(cx);
            let (dimmed, held) = explorer.ignored_for_test();
            let location = workspace.tabs[0].view.read(cx).location().cloned();
            let branch = location.is_some_and(|location| location.head.is_some());
            (dimmed.len(), held, explorer.changes_for_test(), branch)
        })
    };
    let switch_to = |h: &mut PanesHarness, on: bool| {
        h.cx.update(|_, cx| {
            settings_file::update(cx, |settings| settings.git_status = FeatureSwitch::new(on));
        });
    };
    switch_to(&mut h, false);
    h.toggle_explorer();
    assert_eq!(
        git_state(&mut h),
        (0, 0, 0, false),
        "off: git is asked nothing"
    );
    switch_to(&mut h, true);
    let (dimmed, held, colored, branch) = git_state(&mut h);
    assert!(
        dimmed > 0 && held == 1 && colored > 0 && branch,
        "on again: git is asked"
    );
    switch_to(&mut h, false);
    assert_eq!(
        git_state(&mut h),
        (0, 0, 0, false),
        "off drops what git answered"
    );
}

#[gpui::test]
fn agent_status_off_warning_stays_once_beside_the_fallback_warning(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;

    cx.update(gpui_kit::init);
    cx.update(settings_file::init_in_memory);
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
            let warning = "Agent status is off: agentws-hook not found next to the app.";
            workspace.warn_agent_status_off(warning.into(), window, cx);
            workspace.warn_agent_status_off(warning.into(), window, cx);
            workspace.warn_shell_fallback("Could not start broken-shell".into(), window, cx);
        });
        Root::new(workspace, window, cx)
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, cx| assert_eq!(window.notifications(cx).len(), 2));
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert_eq!(window.notifications(cx).len(), 2, "both persist");
    });
    assert!(cx.shown_system_notifications().is_empty());
}

/// A launcher that starts `/bin/sh -c "exit 0"` (`None`: not installed). Shells started with
/// their own arguments get no integration script, so nothing is written to a config folder.
#[cfg(unix)]
fn test_launcher(id: &str, kind: SessionKind, installed: bool) -> Launcher {
    Launcher {
        id: id.into(),
        label: id.to_uppercase(),
        kind,
        program: installed.then(|| "/bin/sh".into()),
        args: vec!["-c".into(), "exit 0".into()],
        icon: workspace_model::LauncherIcon::Shell,
    }
}

#[cfg(unix)]
#[gpui::test]
fn closing_the_last_tab_keeps_the_window_its_groups_and_the_explorer_state(
    cx: &mut gpui_kit::TestAppContext,
) {
    use workspace_model::agents::CLAUDE;

    let launchers: Rc<[Launcher]> = Rc::from([
        test_launcher("one", SessionKind::Shell, true),
        test_launcher("two", SessionKind::Shell, true),
        test_launcher("agent", SessionKind::Agent(CLAUDE), false),
    ]);
    let mut h = PanesHarness::with_launchers("last-tab", launchers, cx);
    let workspace = h.workspace.clone();
    let first = workspace.read_with(&h.cx, |workspace, _| workspace.tabs[0].id);
    h.cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            let group = workspace.layout.new_group_with(first, "G").unwrap();
            workspace.layout.group_mut(group).unwrap().color = Some(TabColor::Green);
            workspace.sync_order(cx);
        })
    });
    h.toggle_explorer();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.simulate_keystrokes("ctrl-shift-w");
    h.cx.run_until_parked();
    // (tabs, groups, explorer remembered on, explorer shown)
    let state = |h: &mut PanesHarness| {
        h.workspace.read_with(&h.cx, |workspace, _| {
            (
                workspace.tabs.len(),
                workspace.layout.groups().count(),
                workspace.explorer_visible,
                workspace.explorer_shown(),
            )
        })
    };
    assert_eq!(
        state(&mut h),
        (0, 1, true, false),
        "the window and its group stay"
    );
    let saved = workspace.read_with(&h.cx, |workspace, _| {
        workspace.layout.save_selected(None, |_| Some(()))
    });
    assert!(matches!(
        &saved.0.items[..],
        [workspace_model::SavedItem::Group(group)]
            if group.name == "G" && group.color == Some(TabColor::Green) && group.tabs.is_empty()
    ));
    let focus = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            let empty = workspace.read(cx).empty_focus.clone();
            (empty.contains_focused(window, cx), window.focused(cx))
        })
    };
    // The default shell's button takes the keyboard once drawn; Tab skips the disabled agent.
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.run_until_parked();
    let (inside, default_button) = focus(&mut h);
    let default_button = default_button.unwrap();
    assert!(inside);
    assert!(workspace.read_with(&h.cx, |workspace, _| default_button
        != workspace.empty_focus));
    h.cx.simulate_keystrokes("tab");
    let (inside, second) = focus(&mut h);
    assert!(inside && second.as_ref() != Some(&default_button));
    h.cx.simulate_keystrokes("tab");
    assert_eq!(
        focus(&mut h),
        (true, Some(default_button.clone())),
        "Tab stays in the empty state"
    );

    // The tab keys do nothing without a tab.
    for keys in [
        "ctrl-shift-w",
        "ctrl-tab",
        "ctrl-shift-tab",
        "ctrl-1",
        "ctrl-shift-a",
    ] {
        h.cx.simulate_keystrokes(keys);
        h.cx.run_until_parked();
        assert_eq!(state(&mut h).0, 0, "{keys}");
    }
    h.cx.simulate_keystrokes("ctrl-shift-d");
    h.cx.run_until_parked();
    assert_eq!(state(&mut h).0, 0);

    // Enter opens the default shell in the last tab's folder, ungrouped at the end.
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(focus(&mut h), (true, Some(default_button)));
    // A button clicks on the key's release (`simulate_keystrokes` sends only presses).
    let enter = gpui_kit::Keystroke::parse("enter").unwrap();
    h.cx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    h.cx.simulate_event(gpui_kit::KeyUpEvent { keystroke: enter });
    h.cx.run_until_parked();
    let folder = h.folder.clone();
    h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        let tab = workspace.active_tab().expect("a tab opened");
        wait_for_exit(&tab.view.read(cx).session);
        assert_eq!(tab.spec.cwd, Some(folder));
        assert_eq!(workspace.layout.group_of(tab.id), None);
        assert!(matches!(
            workspace.layout.items(),
            [workspace_model::Item::Group(_), workspace_model::Item::Tab(id)] if *id == tab.id
        ));
        assert!(workspace.last_closed_folder.is_none());
        assert!(tab.view.focus_handle(cx).is_focused(window));
    });
    assert_eq!(state(&mut h), (1, 1, true, true), "the explorer comes back");
}

#[gpui::test]
fn settings_page_stays_after_the_last_tab_and_closing_it_shows_the_empty_state(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("last-tab-settings", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_settings(window, cx);
            workspace.close_tab(0, window, cx);
        })
    });
    h.cx.run_until_parked();
    h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        assert!(workspace.tabs.is_empty() && workspace.settings.shows_page());
        assert!(workspace.settings.focus().is_focused(window));
    });
    // Ctrl+Shift+W still closes the page.
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.simulate_keystrokes("ctrl-shift-w");
    h.cx.run_until_parked();
    // No launcher here, so no button: the keyboard stays on the empty state once drawn.
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.run_until_parked();
    h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        assert!(!workspace.settings.shows_page());
        assert!(workspace.empty_focus.is_focused(window));
    });
}

/// "Restart running commands" on: a shell tab's running command is saved as it starts and
/// cleared as it ends; off, none is saved.
#[cfg(unix)]
#[gpui::test]
fn running_commands_are_saved_only_while_restarting_them_is_on(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;
    use std::cell::RefCell;
    use std::sync::mpsc;
    use term_core::SessionEvent;

    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
        crate::terminal_view::init(cx);
        crate::history::init_in_memory(cx);
        init(cx);
    });
    let (saved, snapshots) = mpsc::channel();
    let writer = Rc::new(tabs_file::TabsWriter::for_test(move |state| {
        saved.send(state).unwrap();
    }));
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let (_, messages) = futures::channel::mpsc::unbounded();
        let workspace =
            cx.new(|cx| WorkspaceView::new(Rc::from([]), None, messages, writer, window, cx));
        workspace.update(cx, |workspace, cx| {
            let mut spec = LaunchSpec::new(
                SessionKind::Shell,
                Some("/bin/sh".into()),
                vec!["-c".into(), "exit 0".into()],
                None,
            );
            spec.mark_token = Some("test".into());
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.tabs[0].view.read(cx).session);
        });
        *capture.borrow_mut() = Some(workspace.clone());
        Root::new(workspace, window, cx)
    });
    let workspace = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let next = || snapshots.recv_timeout(Duration::from_secs(10)).unwrap();
    let running = |state: TabsState| state.layout.tabs()[0].running_command.clone();
    assert_eq!(running(next()), None, "the tab opened");
    let send = |cx: &mut VisualTestContext, event: SessionEvent| {
        cx.update(|_, cx| {
            let view = workspace.read(cx).tabs[0].view.clone();
            view.update(cx, |view, cx| view.dispatch_test_event(event, cx));
        });
        cx.run_until_parked();
    };

    cx.update(|_, cx| {
        settings_file::preview(cx, |settings| {
            settings.restart_running_commands = workspace_model::FeatureSwitch::new(true);
        });
    });
    send(
        &mut cx,
        SessionEvent::CommandStarted(Some("npm run dev".into())),
    );
    assert_eq!(running(next()).as_deref(), Some("npm run dev"));
    send(&mut cx, SessionEvent::CommandFinished(Some(0)));
    assert_eq!(running(next()), None);
    send(
        &mut cx,
        SessionEvent::CommandStarted(Some(" private".into())),
    );
    send(&mut cx, SessionEvent::CommandFinished(Some(0)));
    assert!(
        snapshots.try_recv().is_err(),
        "a command history wouldn't record isn't saved"
    );

    cx.update(|_, cx| {
        settings_file::preview(cx, |settings| {
            settings.restart_running_commands = workspace_model::FeatureSwitch::new(false);
        });
    });
    send(
        &mut cx,
        SessionEvent::CommandStarted(Some("npm run dev".into())),
    );
    assert!(snapshots.try_recv().is_err(), "no save for a command start");
    cx.update(|_, cx| workspace.read(cx).save_tabs(cx));
    assert_eq!(running(next()), None);
}

/// A restored Claude Code tab offers its conversation; Resume restarts the agent with the
/// resume flag, and a resume the agent fails at once (here `exit 1`, like a conversation it no
/// longer has) starts it again on a new one. `sh` stands in for the agent.
#[cfg(unix)]
#[gpui::test]
fn a_restored_agent_tab_offers_to_resume_its_conversation(cx: &mut gpui_kit::TestAppContext) {
    use workspace_model::agents::CLAUDE;
    use workspace_model::{SavedItem, SavedKind, SavedLayout, SavedTab};

    // The agents restarted below exit on their own: their PTY threads wake UI tasks at any
    // time, which the test scheduler otherwise reports as non-deterministic.
    cx.executor().allow_parking();
    let mut h = PanesHarness::new("resume", cx);
    let workspace = h.workspace.clone();
    let saved = SavedTab {
        kind: SavedKind::Agent(CLAUDE),
        program: Some("/bin/sh".into()),
        args: vec!["-c".into(), "exit 1".into()],
        folder: Some(h.folder.clone()),
        last_command: None,
        running_command: None,
        conversation: Some("1b04-cf".into()),
        meta: TabMeta::default(),
    };
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let layout = SavedLayout {
                pinned: Vec::new(),
                items: vec![SavedItem::Tab(saved)],
            };
            let state = TabsState {
                layout,
                selected: None,
            };
            assert!(workspace.restore(state, window, cx));
        })
    });
    let agent_view = |h: &mut PanesHarness| {
        h.workspace.read_with(&h.cx, |workspace, _| {
            let tab = workspace
                .tabs
                .iter()
                .find(|tab| tab.spec.kind == SessionKind::Agent(CLAUDE))
                .unwrap();
            (tab.view.clone(), tab.spec.args.clone())
        })
    };
    let wait = |h: &mut PanesHarness, view: &Entity<TerminalView>| {
        h.cx.update(|_, cx| wait_for_exit(&view.read(cx).session));
        h.cx.run_until_parked();
    };
    let (restored, _) = agent_view(&mut h);
    wait(&mut h, &restored);
    h.cx.update(|_, cx| {
        let view = restored.read(cx);
        assert_eq!(view.resume_offer_for_test(), Some("1b04-cf"));
        assert_eq!(
            view.conversation(),
            Some("1b04-cf"),
            "kept if left unanswered"
        );
    });

    // The restart happens as the answer is given; its exit is read only once parked.
    h.cx.update(|_, cx| restored.update(cx, |view, cx| view.answer_resume(true, cx)));
    let (resumed, args) = agent_view(&mut h);
    assert_ne!(resumed, restored, "the agent started again");
    assert_eq!(
        args,
        ["-c", "exit 1"],
        "the tab keeps its launch without the flag"
    );
    h.cx.update(|_, cx| {
        let view = resumed.read(cx);
        assert_eq!(view.resume_offer_for_test(), None);
        assert_eq!(view.conversation(), Some("1b04-cf"));
    });

    // It exits at once: a new conversation starts in its place.
    wait(&mut h, &resumed);
    let (fresh, _) = agent_view(&mut h);
    assert_ne!(fresh, resumed);
    wait(&mut h, &fresh);
    h.cx.update(|_, cx| assert_eq!(fresh.read(cx).conversation(), None));
    assert_eq!(
        agent_view(&mut h).0,
        fresh,
        "a plain failure isn't a failed resume"
    );
}

#[gpui::test]
fn restoring_no_tab_keeps_the_saved_groups(cx: &mut gpui_kit::TestAppContext) {
    use workspace_model::{SavedGroup, SavedItem, SavedLayout};

    let mut h = PanesHarness::new("restore-groups", cx);
    let workspace = h.workspace.clone();
    let opened = h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.close_tab(0, window, cx);
            let layout = SavedLayout {
                pinned: Vec::new(),
                items: vec![SavedItem::Group(SavedGroup {
                    name: "Kept".into(),
                    color: Some(TabColor::Blue),
                    collapsed: true,
                    tabs: Vec::new(),
                })],
            };
            workspace.restore(
                TabsState {
                    layout,
                    selected: None,
                },
                window,
                cx,
            )
        })
    });
    assert!(!opened, "no tab reopened: the first tab opens as usual");
    workspace.read_with(&h.cx, |workspace, _| {
        let groups: Vec<_> = workspace
            .layout
            .groups()
            .map(|group| (group.name.clone(), group.color, group.collapsed))
            .collect();
        assert_eq!(groups, vec![("Kept".into(), Some(TabColor::Blue), true)]);
    });
}

#[gpui::test]
fn performance_readout_follows_its_switch_and_action_live(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("perf-readout", cx);
    let workspace = h.workspace.clone();
    let shown = |h: &mut PanesHarness| {
        workspace.read_with(&h.cx, |workspace, _| workspace.perf_readout.is_some())
    };
    let switch_to = |h: &mut PanesHarness, on: bool| {
        h.cx.update(|_, cx| {
            settings_file::update(cx, |settings| {
                settings.performance_readout = FeatureSwitch::new(on);
            });
        });
        h.cx.run_until_parked();
    };
    assert!(!shown(&mut h), "off by default");
    switch_to(&mut h, true);
    assert!(shown(&mut h));
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let counted = workspace.read_with(&h.cx, |workspace, _| {
        workspace.perf_readout.as_ref().unwrap().frames_counted()
    });
    assert!(counted >= 1, "a drawn frame counts");
    switch_to(&mut h, false);
    assert!(!shown(&mut h), "off drops the readout");

    h.cx.dispatch_action(TogglePerformanceReadout);
    h.cx.run_until_parked();
    assert!(shown(&mut h), "the action turns it on");
    assert!(h.cx.update(|_, cx| settings_file::performance_readout(cx)));
    h.cx.dispatch_action(TogglePerformanceReadout);
    h.cx.run_until_parked();
    assert!(!shown(&mut h), "and off again");
}

#[gpui::test]
fn the_tab_list_takes_the_keyboard_from_the_search_field(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("tab-list-keys", cx);
    let workspace = h.workspace.clone();
    // Four tabs, named so a search can find some; the first stays selected.
    let ids = h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            for _ in 0..3 {
                let spec = workspace.tabs[0].spec.clone();
                workspace.open_tab_or_notify(spec, window, cx);
                wait_for_exit(&workspace.active_tab().unwrap().view.read(cx).session);
            }
            workspace.activate(0, window, cx);
            let ids: Vec<u64> = workspace.tabs.iter().map(|tab| tab.id).collect();
            for (tab, name) in workspace
                .tabs
                .iter_mut()
                .zip(["one", "two", "three", "four"])
            {
                tab.meta.custom_name = Some(name.into());
            }
            ids
        })
    });
    let selected = |h: &mut PanesHarness| {
        workspace.read_with(&h.cx, |workspace, _| workspace.active_tab().unwrap().id)
    };
    let list_focused = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| workspace.read(cx).tab_list.focus.is_focused(window))
    };
    let terminal_focused = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            let workspace = workspace.read(cx);
            let tab = workspace.active_tab().unwrap();
            tab.view.focus_handle(cx).is_focused(window)
        })
    };
    let press = |h: &mut PanesHarness, keys: &str| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(keys);
    };
    let search = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.focus_search(window, cx));
        });
    };

    // Down with nothing typed enters the list on the selected tab.
    search(&mut h);
    press(&mut h, "down");
    assert!(list_focused(&mut h));
    assert_eq!(selected(&mut h), ids[0]);
    // The list keys select tabs, keeping the keyboard in the list; Up/Down wrap.
    press(&mut h, "down");
    assert_eq!(selected(&mut h), ids[1]);
    press(&mut h, "end");
    assert_eq!(selected(&mut h), ids[3]);
    press(&mut h, "down");
    assert_eq!(selected(&mut h), ids[0]);
    press(&mut h, "up");
    assert_eq!(selected(&mut h), ids[3]);
    press(&mut h, "home");
    assert_eq!(selected(&mut h), ids[0]);
    assert!(list_focused(&mut h));
    // Escape gives the keyboard to the selected terminal.
    press(&mut h, "escape");
    assert!(!list_focused(&mut h));
    assert!(terminal_focused(&mut h));

    // A collapsed group's tabs are skipped.
    h.cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            let group = workspace.layout.new_group_with(ids[1], "G").unwrap();
            workspace.layout.move_to_group(ids[2], group);
            workspace.layout.group_mut(group).unwrap().collapsed = true;
            workspace.sync_order(cx);
        })
    });
    search(&mut h);
    press(&mut h, "tab");
    assert!(list_focused(&mut h), "Tab enters the list too");
    press(&mut h, "down");
    assert_eq!(selected(&mut h), ids[3]);
    press(&mut h, "up");
    assert_eq!(selected(&mut h), ids[0]);
    // Shift+Tab goes back to the field; Tab (one focus stop) or Enter in the list to the
    // terminal.
    press(&mut h, "shift-tab");
    assert!(!list_focused(&mut h));
    press(&mut h, "tab");
    press(&mut h, "tab");
    assert!(
        terminal_focused(&mut h),
        "Tab leaves the list for the terminal"
    );
    search(&mut h);
    press(&mut h, "tab");
    press(&mut h, "enter");
    assert!(terminal_focused(&mut h));

    // While searching: Up steps through the matches in the field, Down enters the list (ring
    // shown) on the selected tab when it matches, Tab on the first match when the selected tab
    // is hidden, and the list keeps to the matches, collapsed group included.
    search(&mut h);
    // ("o": not in the test folder's path, which the search also matches.)
    h.cx.simulate_input("o");
    press(&mut h, "up");
    assert!(
        !list_focused(&mut h),
        "Up steps through matches while a query is typed"
    );
    assert_eq!(
        selected(&mut h),
        ids[3],
        "Up wraps to the last match, \"four\""
    );
    press(&mut h, "down");
    assert!(
        list_focused(&mut h),
        "Down enters the list while a query is typed"
    );
    assert_eq!(selected(&mut h), ids[3]);
    press(&mut h, "down");
    assert_eq!(selected(&mut h), ids[0], "the list wraps over the matches");
    press(&mut h, "shift-tab");
    press(&mut h, "up");
    assert_eq!(
        selected(&mut h),
        ids[3],
        "Up steps on from the tab the list moved to"
    );
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let index = workspace.tab_index(ids[2]).unwrap();
            workspace.select_tab(index, window, cx);
            workspace.focus_search(window, cx);
        })
    });
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.simulate_input("wo");
    press(&mut h, "tab");
    assert!(list_focused(&mut h));
    assert_eq!(selected(&mut h), ids[1], "\"wo\" matches only \"two\"");
    press(&mut h, "down");
    assert_eq!(selected(&mut h), ids[1]);
    // Shift+Tab keeps the search; Escape in the list ends it, as in the field.
    let query_empty = |h: &mut PanesHarness| {
        workspace.read_with(&h.cx, |workspace, cx| workspace.search.query(cx).is_empty())
    };
    press(&mut h, "shift-tab");
    assert!(!query_empty(&mut h));
    press(&mut h, "tab");
    press(&mut h, "escape");
    assert!(terminal_focused(&mut h));
    assert!(query_empty(&mut h));

    // Hiding the sidebar while the list has the keyboard hands it to the terminal.
    search(&mut h);
    press(&mut h, "down");
    assert!(list_focused(&mut h));
    press(&mut h, "ctrl-shift-b");
    assert!(terminal_focused(&mut h));
}

#[gpui::test]
fn the_tab_list_keeps_the_settings_page_until_a_key_moves_off_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("tab-list-settings", cx);
    let workspace = h.workspace.clone();
    let ids = h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            for _ in 0..2 {
                let spec = workspace.tabs[0].spec.clone();
                workspace.open_tab_or_notify(spec, window, cx);
                wait_for_exit(&workspace.active_tab().unwrap().view.read(cx).session);
            }
            workspace.activate(1, window, cx);
            workspace.open_settings(window, cx);
            workspace.focus_search(window, cx);
            workspace
                .tabs
                .iter()
                .map(|tab| tab.id)
                .collect::<Vec<u64>>()
        })
    });
    let state = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            let workspace = workspace.read(cx);
            (
                workspace.tab_list.focus.is_focused(window),
                workspace.settings.shows_page(),
                workspace.active_tab().unwrap().id,
            )
        })
    };
    let press = |h: &mut PanesHarness, keys: &str| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(keys);
    };

    // Entering moves only the keyboard: the page stays and the selected tab is unchanged.
    press(&mut h, "down");
    assert_eq!(state(&mut h), (true, true, ids[1]));
    // The first Down selects the tab entering would have selected, not the one after it.
    press(&mut h, "down");
    assert_eq!(state(&mut h), (true, false, ids[1]));
    press(&mut h, "down");
    assert_eq!(state(&mut h).2, ids[2]);

    // Escape from the list gives the keyboard to the Settings page while it shows.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_settings(window, cx);
            workspace.focus_search(window, cx);
        })
    });
    press(&mut h, "down");
    press(&mut h, "escape");
    h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        assert!(workspace.settings.shows_page());
        assert!(workspace.settings.focus().is_focused(window));
    });

    // End selects the last tab and hides the page.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.focus_search(window, cx))
    });
    press(&mut h, "down");
    press(&mut h, "end");
    assert_eq!(state(&mut h), (true, false, ids[2]));
}

#[gpui::test]
fn f2_in_the_tab_list_renames_the_selected_tab_and_gives_the_list_the_keyboard_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("tab-list-rename", cx);
    let workspace = h.workspace.clone();
    // Focus-lost events (the editor's Blur) need an active window.
    h.cx.update(|window, _| window.activate_window());
    let ids = h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let spec = workspace.tabs[0].spec.clone();
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.active_tab().unwrap().view.read(cx).session);
            workspace.activate(0, window, cx);
            workspace
                .tabs
                .iter()
                .map(|tab| tab.id)
                .collect::<Vec<u64>>()
        })
    });
    let press = |h: &mut PanesHarness, keys: &str| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(keys);
    };
    let enter_list = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.focus_search(window, cx));
        });
        press(h, "down");
    };
    let list_focused = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| workspace.read(cx).tab_list.focus.is_focused(window))
    };
    let terminal_focused = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            let workspace = workspace.read(cx);
            let tab = workspace.active_tab().unwrap();
            tab.view.focus_handle(cx).is_focused(window)
        })
    };
    let renaming = |h: &mut PanesHarness| {
        workspace.read_with(&h.cx, |workspace, _| {
            workspace
                .renaming
                .as_ref()
                .map(|rename| (rename.target, rename.origin))
        })
    };
    let name = |h: &mut PanesHarness, index: usize| {
        workspace.read_with(&h.cx, |workspace, _| {
            workspace.tabs[index].meta.custom_name.clone()
        })
    };

    // F2 opens the selected tab's name editor; Enter keeps the name and the list gets the
    // keyboard back, so Down moves the selection.
    enter_list(&mut h);
    press(&mut h, "down");
    press(&mut h, "f2");
    assert_eq!(
        renaming(&mut h),
        Some((RenameTarget::Tab(ids[1]), RenameOrigin::TabList))
    );
    assert!(!list_focused(&mut h), "the editor has the keyboard");
    h.cx.simulate_input("build");
    press(&mut h, "f2");
    assert_eq!(renaming(&mut h).unwrap().0, RenameTarget::Tab(ids[1]));
    press(&mut h, "enter");
    assert_eq!(renaming(&mut h), None);
    assert_eq!(name(&mut h, 1).as_deref(), Some("build"));
    assert!(list_focused(&mut h));
    press(&mut h, "down");
    assert_eq!(
        workspace.read_with(&h.cx, |workspace, _| workspace.active),
        0
    );

    // Escape keeps the old name and also gives the keyboard back to the list.
    press(&mut h, "f2");
    h.cx.simulate_input("other");
    press(&mut h, "escape");
    assert_eq!(renaming(&mut h), None);
    assert_eq!(name(&mut h, 0), None);
    assert!(list_focused(&mut h));

    // A click elsewhere commits and leaves the keyboard where the click put it.
    press(&mut h, "f2");
    h.cx.simulate_input("clicked");
    h.cx.update(|window, cx| {
        let terminal = workspace.read(cx).tabs[0].view.focus_handle(cx);
        window.focus(&terminal, cx);
    });
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.run_until_parked();
    assert_eq!(renaming(&mut h), None);
    assert_eq!(name(&mut h, 0).as_deref(), Some("clicked"));
    assert!(terminal_focused(&mut h));

    // Hiding the sidebar while the editor has the keyboard: it commits and the terminal gets
    // the keyboard, the hidden list can't.
    enter_list(&mut h);
    press(&mut h, "f2");
    h.cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.sidebar_visible = false;
            cx.notify();
        })
    });
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.run_until_parked();
    assert_eq!(renaming(&mut h), None);
    assert!(terminal_focused(&mut h));
    h.cx.update(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.sidebar_visible = true;
            cx.notify();
        })
    });

    // F2 in the terminal is left to the program.
    press(&mut h, "f2");
    assert_eq!(renaming(&mut h), None);
    assert!(terminal_focused(&mut h));

    // The tab menu's Rename keeps giving the keyboard back to the terminal.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.run_tab_command(ids[0], TabCommand::Rename, window, cx);
        })
    });
    assert_eq!(
        renaming(&mut h),
        Some((RenameTarget::Tab(ids[0]), RenameOrigin::Menu))
    );
    h.cx.simulate_input("menu");
    press(&mut h, "enter");
    assert_eq!(renaming(&mut h), None);
    assert_eq!(name(&mut h, 0).as_deref(), Some("menu"));
    assert!(terminal_focused(&mut h));

    // With the ring on the Settings row, F2 renames nothing (the selected tab is hidden).
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_settings(window, cx))
    });
    enter_list(&mut h);
    assert!(list_focused(&mut h));
    press(&mut h, "f2");
    assert_eq!(renaming(&mut h), None);
    assert!(list_focused(&mut h));
}

#[gpui::test]
fn a_name_editor_keeps_the_search_and_a_rename_that_hides_the_tab_sends_the_keyboard_on(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("rename-with-search", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, _| window.activate_window());
    let ids = h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let spec = workspace.tabs[0].spec.clone();
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.active_tab().unwrap().view.read(cx).session);
            for tab in &mut workspace.tabs {
                tab.meta.rename("quux");
            }
            workspace.activate(1, window, cx);
            workspace
                .tabs
                .iter()
                .map(|tab| tab.id)
                .collect::<Vec<u64>>()
        })
    });
    let press = |h: &mut PanesHarness, keys: &str| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(keys);
    };
    let search = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.focus_search(window, cx));
        });
        h.cx.simulate_input("quux");
    };
    let query_kept = |h: &mut PanesHarness| {
        workspace.read_with(&h.cx, |workspace, cx| {
            !workspace.search.query(cx).is_empty()
        })
    };

    // Enter in a tab name editor only commits: the list's own Enter (end the search) doesn't run.
    search(&mut h);
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.run_tab_command(ids[0], TabCommand::Rename, window, cx);
        })
    });
    h.cx.simulate_input("quux-menu");
    press(&mut h, "enter");
    assert!(
        query_kept(&mut h),
        "Enter in the tab name editor keeps the search"
    );

    // The same in a group name editor.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let group = workspace
                .layout
                .new_group_with(ids[0], "quux-group")
                .unwrap();
            workspace.run_group_command(group, GroupCommand::Rename, window, cx);
        })
    });
    h.cx.simulate_input("quux-team");
    press(&mut h, "enter");
    assert!(
        query_kept(&mut h),
        "Enter in the group name editor keeps the search"
    );

    // A rename from the list that hides the selected tab: the terminal gets the keyboard, as no
    // row could show the list's focus ring.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.select_tab(1, window, cx);
        })
    });
    search(&mut h);
    press(&mut h, "tab");
    assert!(h.cx.update(|window, cx| workspace.read(cx).tab_list.focus.is_focused(window)));
    press(&mut h, "f2");
    h.cx.simulate_input("zzz");
    press(&mut h, "enter");
    h.cx.run_until_parked();
    assert!(workspace.read_with(&h.cx, |workspace, _| workspace.renaming.is_none()));
    assert!(h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        let tab = workspace.active_tab().unwrap();
        tab.view.focus_handle(cx).is_focused(window)
    }));
}

#[gpui::test]
fn the_tab_list_cannot_take_the_keyboard_without_a_tab(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("tab-list-empty", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.close_tab(0, window, cx);
            workspace.focus_search(window, cx);
        })
    });
    for key in ["down", "tab"] {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(key);
        h.cx.update(|window, cx| {
            let workspace = workspace.read(cx);
            assert!(!workspace.tab_list.focus.is_focused(window));
            assert!(
                !workspace.empty_focus.is_focused(window),
                "the field keeps it"
            );
        });
    }
}

#[gpui::test]
fn window_title_and_attention_follow_the_tabs(cx: &mut gpui_kit::TestAppContext) {
    use term_core::SessionEvent;

    let mut h = PanesHarness::new("window-title", cx);
    let workspace = h.workspace.clone();
    let title = |h: &mut PanesHarness| h.cx.window_title().unwrap_or_default();
    let requests = |h: &mut PanesHarness| {
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.attention_requests)
    };
    let name =
        h.cx.update(|_, cx| WorkspaceView::tab_name(&workspace.read(cx).tabs[0], cx));
    assert_eq!(
        title(&mut h),
        format!("{name} \u{2014} {}", about::APP_NAME)
    );

    // A rename shows at once; the Settings page names itself.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            workspace.start_rename(RenameTarget::Tab(id), RenameOrigin::Menu, window, cx);
            let input = workspace.renaming.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value("build", window, cx));
            workspace.commit_rename(window, cx);
        })
    });
    h.cx.run_until_parked();
    assert_eq!(title(&mut h), "build \u{2014} Agent Workspace");
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_settings(window, cx)));
    h.cx.run_until_parked();
    assert_eq!(title(&mut h), "Settings \u{2014} Agent Workspace");
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.activate(0, window, cx)));
    h.cx.run_until_parked();
    assert_eq!(title(&mut h), "build \u{2014} Agent Workspace");

    // A second tab, selected: a bell in the first one (hidden) makes it need attention.
    let ring_first = |h: &mut PanesHarness| {
        let workspace = h.workspace.clone();
        h.cx.update(|_, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.tabs[0].view.update(cx, |view, cx| {
                    view.revive_for_test();
                    view.dispatch_test_event(SessionEvent::Bell, cx);
                });
            })
        });
        h.cx.run_until_parked();
    };
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let spec = workspace.tabs[0].spec.clone();
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.tabs[1].view.read(cx).session);
            workspace.tabs[1].meta.rename("other");
        })
    });
    h.cx.run_until_parked();
    assert_eq!(title(&mut h), "other \u{2014} Agent Workspace");
    assert_eq!(
        requests(&mut h),
        0,
        "opening and selecting a tab asks nothing"
    );
    ring_first(&mut h);
    assert_eq!(title(&mut h), "(1) other \u{2014} Agent Workspace");
    assert_eq!(requests(&mut h), 1, "a test window is never active");
    // Seeing the tab clears it; the count includes the selected tab.
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.activate(0, window, cx)));
    h.cx.run_until_parked();
    assert_eq!(title(&mut h), "build \u{2014} Agent Workspace");

    // The "In-app notifications" switch gates the request, not the count.
    h.cx.update(|window, cx| {
        settings_file::update(cx, |settings| {
            settings.in_app_notifications = FeatureSwitch::new(false);
        });
        workspace.update(cx, |w, cx| w.activate(1, window, cx));
    });
    h.cx.run_until_parked();
    ring_first(&mut h);
    assert_eq!(title(&mut h), "(1) other \u{2014} Agent Workspace");
    assert_eq!(requests(&mut h), 1);
}

/// "Mark as ready for review": offered only on an idle agent tab, it shows Ready for review on
/// the selected tab too, joins the attention pass and clears when the tab is selected again;
/// marking asks the OS for no attention.
#[cfg(unix)]
#[gpui::test]
fn mark_as_ready_for_review_lasts_until_the_tab_is_selected_again(
    cx: &mut gpui_kit::TestAppContext,
) {
    use agent_status::AgentReport;
    use term_core::SessionEvent;
    use workspace_model::agents::CLAUDE;

    let mut h = PanesHarness::new("mark-ready", cx);
    let workspace = h.workspace.clone();
    // A second tab, selected, with Claude's hooks, running Claude in place.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let mut spec = workspace.tabs[0].spec.clone();
            let shell_env = CLAUDE.hook_artifact_plan().shell_env;
            spec.env.insert(shell_env.into(), "artifact".into());
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.tabs[1].view.read(cx).session);
        })
    });
    h.cx.run_until_parked();
    let ids: Vec<u64> = workspace.read_with(&h.cx, |w, _| w.tabs.iter().map(|t| t.id).collect());
    let agent = workspace.read_with(&h.cx, |w, _| w.tabs[1].view.clone());
    let report = |h: &mut PanesHarness, name: &str| {
        let report = AgentReport {
            event_name: name.into(),
            ..AgentReport::default()
        };
        h.cx.update(|_, cx| agent.update(cx, |view, cx| view.apply_report(&report, 1, cx)));
        h.cx.run_until_parked();
    };
    let offered = |h: &mut PanesHarness, id: u64| {
        h.workspace.read_with(&h.cx, |workspace, cx| {
            workspace.tab_menu_state(id, cx).unwrap().can_mark_ready
        })
    };
    let status = |h: &mut PanesHarness| h.cx.update(|_, cx| agent.read(cx).tab_status());
    h.cx.update(|_, cx| {
        agent.update(cx, |view, cx| {
            view.revive_for_test();
            view.dispatch_test_event(SessionEvent::CommandStarted(Some("claude".into())), cx);
            view.dispatch_test_event(SessionEvent::AgentStarted(CLAUDE), cx);
        })
    });
    report(&mut h, "UserPromptSubmit");
    assert_eq!(status(&mut h), TabStatus::Working);
    assert!(!offered(&mut h, ids[1]), "not while Working");
    assert!(!offered(&mut h, ids[0]), "not on a shell tab");
    report(&mut h, "Stop");
    assert_eq!(status(&mut h), TabStatus::Idle, "seen: the tab is selected");
    assert!(offered(&mut h, ids[1]));

    let requests = |h: &mut PanesHarness| {
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.attention_requests)
    };
    let before = requests(&mut h);
    h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| {
            w.run_tab_command(ids[1], TabCommand::MarkReady, window, cx)
        })
    });
    h.cx.run_until_parked();
    assert_eq!(
        status(&mut h),
        TabStatus::ReadyForReview,
        "kept on the selected tab"
    );
    assert!(
        !offered(&mut h, ids[1]),
        "not when already Ready for review"
    );
    assert_eq!(requests(&mut h), before, "marking asks for no attention");

    // Ctrl+Shift+A from the other tab finds it, and selecting it clears the mark.
    h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| {
            w.activate(0, window, cx);
            w.jump_to_attention(window, cx);
        })
    });
    h.cx.run_until_parked();
    assert_eq!(workspace.read_with(&h.cx, |w, _| w.active), 1);
    assert_eq!(status(&mut h), TabStatus::Idle, "cleared by the selection");
    assert!(offered(&mut h, ids[1]), "offered again");

    // A new turn ends the mark: the selected tab is seen, so it ends Idle.
    h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| {
            w.run_tab_command(ids[1], TabCommand::MarkReady, window, cx)
        })
    });
    h.cx.run_until_parked();
    assert_eq!(status(&mut h), TabStatus::ReadyForReview);
    report(&mut h, "UserPromptSubmit");
    assert_eq!(
        status(&mut h),
        TabStatus::Working,
        "the mark ends with the next turn"
    );
    report(&mut h, "Stop");
    assert_eq!(status(&mut h), TabStatus::Idle);
}

/// Claude Code runs no hook when Esc or Ctrl+C interrupts it: the key forwarded to it ends a
/// working or waiting turn at once, without asking for attention or showing Ready for review,
/// and the next hook sets the status again. An Esc the app keeps (closing the find bar) and
/// any other key leave the status alone.
#[cfg(unix)]
#[gpui::test]
fn an_interrupt_key_sent_to_claude_ends_its_turn_until_the_next_hook(
    cx: &mut gpui_kit::TestAppContext,
) {
    use agent_status::AgentReport;
    use term_core::SessionEvent;
    use workspace_model::agents::CLAUDE;

    let mut h = PanesHarness::new("interrupt-key", cx);
    let workspace = h.workspace.clone();
    // A second tab, selected, with Claude's hooks, running Claude in place.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let mut spec = workspace.tabs[0].spec.clone();
            let shell_env = CLAUDE.hook_artifact_plan().shell_env;
            spec.env.insert(shell_env.into(), "artifact".into());
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.tabs[1].view.read(cx).session);
        })
    });
    h.cx.run_until_parked();
    let agent = workspace.read_with(&h.cx, |w, _| w.tabs[1].view.clone());
    h.cx.update(|window, cx| {
        agent.update(cx, |view, cx| {
            view.revive_for_test();
            view.dispatch_test_event(SessionEvent::CommandStarted(Some("claude".into())), cx);
            view.dispatch_test_event(SessionEvent::AgentStarted(CLAUDE), cx);
        });
        window.focus(&agent.focus_handle(cx), cx);
    });
    let report = |h: &mut PanesHarness, name: &str| {
        let report = AgentReport {
            event_name: name.into(),
            ..AgentReport::default()
        };
        let at = agent_status::now_micros();
        h.cx.update(|_, cx| agent.update(cx, |view, cx| view.apply_report(&report, at, cx)));
        h.cx.run_until_parked();
    };
    let press = |h: &mut PanesHarness, keys: &str| {
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
        h.cx.simulate_keystrokes(keys);
        h.cx.run_until_parked();
    };
    let status = |h: &mut PanesHarness| h.cx.update(|_, cx| agent.read(cx).tab_status());
    let requests = |h: &mut PanesHarness| {
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.attention_requests)
    };

    report(&mut h, "UserPromptSubmit");
    assert_eq!(status(&mut h), TabStatus::Working);
    let before = requests(&mut h);
    press(&mut h, "x");
    assert_eq!(
        status(&mut h),
        TabStatus::Working,
        "other keys change nothing"
    );
    press(&mut h, "escape");
    assert_eq!(
        status(&mut h),
        TabStatus::Idle,
        "seen: not Ready for review"
    );
    assert_eq!(
        requests(&mut h),
        before,
        "the user's own key asks for no attention"
    );
    let working_for =
        h.cx.update(|_, cx| agent.read(cx).working_for(Instant::now()));
    assert_eq!(working_for, None, "the lap ends as on Stop");
    report(&mut h, "PreToolUse");
    assert_eq!(
        status(&mut h),
        TabStatus::Working,
        "the next hook sets it again"
    );

    press(&mut h, "ctrl-c");
    assert_eq!(status(&mut h), TabStatus::Idle);
    assert_eq!(requests(&mut h), before);
    report(&mut h, "PermissionRequest");
    assert_eq!(status(&mut h), TabStatus::NeedsAttention);
    // The hook asks (a test window is never active); the key that answers it does not.
    let before = requests(&mut h);
    press(&mut h, "escape");
    assert_eq!(
        status(&mut h),
        TabStatus::Idle,
        "Esc denies and stops the turn"
    );
    press(&mut h, "escape");
    assert_eq!(status(&mut h), TabStatus::Idle, "an idle agent stays idle");
    assert_eq!(requests(&mut h), before);

    report(&mut h, "UserPromptSubmit");
    press(&mut h, "ctrl-shift-f");
    press(&mut h, "escape");
    assert_eq!(
        status(&mut h),
        TabStatus::Working,
        "an Esc closing the find bar is not sent"
    );
}

/// The subagent count is a bare, still number: folding the list in leaves no spinner turning
/// (the shared clock stops), and the chip keeps its width whether the list is out or folded in
/// and from one digit to two.
#[cfg(unix)]
#[gpui::test]
fn the_subagent_count_is_still_and_keeps_its_width(cx: &mut gpui_kit::TestAppContext) {
    use agent_status::AgentReport;
    use term_core::SessionEvent;
    use workspace_model::agents::CLAUDE;

    let mut h = PanesHarness::new("subagent-count", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let mut spec = workspace.tabs[0].spec.clone();
            let shell_env = CLAUDE.hook_artifact_plan().shell_env;
            spec.env.insert(shell_env.into(), "artifact".into());
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.tabs[1].view.read(cx).session);
            // Animations on, as on a hardware-rendered, visible window.
            workspace.pulse_running = true;
            workspace.window_visible = true;
        })
    });
    h.cx.run_until_parked();
    let id = workspace.read_with(&h.cx, |w, _| w.tabs[1].id);
    let agent = workspace.read_with(&h.cx, |w, _| w.tabs[1].view.clone());
    h.cx.update(|_, cx| {
        agent.update(cx, |view, cx| {
            view.revive_for_test();
            view.dispatch_test_event(SessionEvent::CommandStarted(Some("claude".into())), cx);
            view.dispatch_test_event(SessionEvent::AgentStarted(CLAUDE), cx);
        })
    });
    let start = |h: &mut PanesHarness, from: usize, to: usize| {
        h.cx.update(|_, cx| {
            agent.update(cx, |view, cx| {
                for n in from..to {
                    let report = AgentReport {
                        event_name: "SubagentStart".into(),
                        subagent: Some(format!("a{n}")),
                        ..AgentReport::default()
                    };
                    view.apply_report(&report, n as u64 + 1, cx);
                }
            })
        });
        h.cx.run_until_parked();
    };
    let set_folded = |h: &mut PanesHarness, folded: bool| {
        h.workspace.update(&mut h.cx, |workspace, cx| {
            if folded {
                workspace.folded_subagents.insert(id);
            } else {
                workspace.folded_subagents.remove(&id);
            }
            cx.notify();
        });
        h.cx.run_until_parked();
        h.cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    let ticking = |h: &mut PanesHarness| {
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.spinner_clock.ticking())
    };
    let chip_width = |h: &mut PanesHarness| {
        h.cx.debug_bounds("sidebar-subagents-1")
            .expect("the chip is drawn")
            .size
            .width
    };

    start(&mut h, 0, 1);
    set_folded(&mut h, false);
    assert!(ticking(&mut h), "the list's spinners turn");
    let expanded = cfg!(debug_assertions).then(|| chip_width(&mut h));
    set_folded(&mut h, true);
    assert!(
        !ticking(&mut h),
        "folded in, nothing turns: the count stands still"
    );
    if let Some(expanded) = expanded {
        assert_eq!(chip_width(&mut h), expanded, "nothing moves on toggle");
    }
    start(&mut h, 1, 12);
    set_folded(&mut h, true);
    assert!(!ticking(&mut h));
    if let Some(expanded) = expanded {
        assert_eq!(chip_width(&mut h), expanded, "a second digit keeps the box");
    }
}

/// A first tab that would not start leaves the window open with the error in the empty state:
/// the launchers start in its folder, a failed Retry counts, and a new tab clears the error.
#[cfg(unix)]
#[gpui::test]
fn a_failed_start_shows_the_error_until_a_tab_opens(cx: &mut gpui_kit::TestAppContext) {
    use workspace_model::StartError;
    use workspace_model::agents::CLAUDE;

    let mut h = PanesHarness::new("start-failure", cx);
    let workspace = h.workspace.clone();
    let missing = LaunchSpec::new(
        SessionKind::Agent(CLAUDE),
        Some("/nonexistent/agentws-missing".into()),
        Vec::new(),
        Some(h.folder.clone()),
    );
    let details = |h: &mut PanesHarness| {
        h.workspace.read_with(&h.cx, |workspace, _| {
            workspace
                .start_failure
                .as_ref()
                .map(|failure| (failure.error.heading(), failure.error.details()))
        })
    };
    let next_session = |h: &mut PanesHarness| {
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.next_session_id)
    };
    let before = next_session(&mut h);
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.close_tab(0, window, cx);
            workspace.open_first_tab(missing.clone(), window, cx);
        })
    });
    h.cx.run_until_parked();
    // Its plugin folder is removed on another thread: the next session must not reuse its id.
    assert_eq!(
        next_session(&mut h),
        before + 1,
        "a failed start uses up its id"
    );
    let (heading, lines) = details(&mut h).expect("the error shows");
    assert_eq!(heading, "Could not start /nonexistent/agentws-missing");
    assert_eq!(lines.len(), 1, "no attempt count yet: {lines:?}");
    h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        assert!(workspace.tabs.is_empty());
        assert_eq!(workspace.last_closed_folder.as_ref(), Some(&h.folder));
        assert!(workspace.empty_focus.is_focused(window));
    });

    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.retry_start(window, cx)));
    let (_, lines) = details(&mut h).expect("still shown after a failed Retry");
    assert_eq!(lines.last().map(String::as_str), Some("Tried 2 times."));

    let shell = LaunchSpec::new(
        SessionKind::Shell,
        Some("/bin/sh".into()),
        vec!["-c".into(), "exit 0".into()],
        None,
    );
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_tab_or_notify(shell, window, cx);
            wait_for_exit(&workspace.tabs[0].view.read(cx).session);
        })
    });
    assert_eq!(details(&mut h), None, "a new tab clears it for good");

    // Bad arguments: no Retry; the error replaces nothing else.
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let error = StartError::InvalidArguments {
                message: "unknown session kind \"bogus\"".into(),
                usage: "usage: agent-workspace".into(),
            };
            workspace.show_start_failure(error, None, window, cx);
            workspace.retry_start(window, cx);
            assert_eq!(workspace.tabs.len(), 1, "Retry starts nothing");
        })
    });
    let (heading, _) = details(&mut h).unwrap();
    assert_eq!(heading, "Invalid command line");
    h.cx.run_until_parked();
}

#[cfg(unix)]
#[gpui::test]
fn enter_on_an_exited_tab_restarts_its_launch_in_place(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;
    use std::cell::RefCell;

    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
        crate::terminal_view::init(cx);
        init(cx);
    });
    let folder = std::env::temp_dir();
    let spec = LaunchSpec::new(
        SessionKind::Shell,
        Some("/bin/sh".into()),
        vec!["-c".into(), "exit 3".into()],
        Some(folder.clone()),
    );
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let (_, messages) = futures::channel::mpsc::unbounded();
        let writer = Rc::new(tabs_file::TabsWriter::new(false));
        let workspace =
            cx.new(|cx| WorkspaceView::new(Rc::from([]), None, messages, writer, window, cx));
        workspace.update(cx, |workspace, cx| {
            workspace.open_tab_or_notify(spec, window, cx);
            workspace.tabs[0].meta.custom_name = Some("mine".into());
            workspace.tabs[0].meta.color = Some(TabColor::Pink);
            wait_for_exit(&workspace.tabs[0].view.read(cx).session);
        });
        *capture.borrow_mut() = Some(workspace.clone());
        Root::new(workspace, window, cx)
    });
    let workspace = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let (tab_id, original) = workspace.read_with(&cx, |workspace, cx| {
        let view = workspace.tabs[0].view.clone();
        assert_eq!(
            view.read(cx).tab_status(),
            sidebar::TabStatus::Exited(Some(3))
        );
        assert!(workspace.can_restart(workspace.tabs[0].id, cx));
        (workspace.tabs[0].id, view)
    });
    cx.update(|window, cx| {
        window.focus(&original.focus_handle(cx), cx);
        window.draw(cx).clear(cx);
        for modified in ["ctrl-enter", "shift-enter"] {
            window.dispatch_keystroke(gpui_kit::Keystroke::parse(modified).unwrap(), cx);
        }
    });
    workspace.read_with(&cx, |workspace, _| {
        assert_eq!(
            workspace.tabs[0].view, original,
            "a modified Enter does not restart"
        );
    });
    cx.update(|window, cx| {
        // Synchronously, so the new child's output drains before the executor polls it.
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("enter").unwrap(), cx);
    });
    workspace.read_with(&cx, |workspace, cx| {
        let tab = &workspace.tabs[0];
        assert_eq!(workspace.tabs.len(), 1);
        assert_eq!(tab.id, tab_id, "the same tab, in its place");
        assert_ne!(tab.view, original, "a new session");
        assert_eq!(tab.meta.custom_name.as_deref(), Some("mine"));
        assert_eq!(tab.meta.color, Some(TabColor::Pink));
        assert_eq!(tab.spec.args, ["-c", "exit 3"], "the saved arguments only");
        assert_eq!(tab.spec.cwd.as_deref(), Some(folder.as_path()));
        wait_for_exit(&tab.view.read(cx).session);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let view = workspace.read(cx).tabs[0].view.clone();
        assert!(
            view.focus_handle(cx).is_focused(window),
            "the keyboard follows"
        );
    });
}

#[cfg(unix)]
#[gpui::test]
fn a_failed_local_restart_keeps_the_exited_view_and_toasts_once(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::VisualTestContext;
    use gpui_kit::component::Root;
    use std::cell::RefCell;

    cx.update(|cx| {
        gpui_kit::init(cx);
        settings_file::init_in_memory(cx);
        crate::terminal_element::init(cx);
        crate::terminal_view::init(cx);
        init(cx);
    });
    let script =
        std::env::temp_dir().join(format!("agentws-restart-gone-{}.sh", std::process::id()));
    std::fs::write(&script, "#!/bin/sh\nexit 3\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let spec = LaunchSpec::new(
        SessionKind::Shell,
        Some(script.to_string_lossy().into_owned()),
        Vec::new(),
        Some(std::env::temp_dir()),
    );
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let (_, messages) = futures::channel::mpsc::unbounded();
        let writer = Rc::new(tabs_file::TabsWriter::new(false));
        let workspace =
            cx.new(|cx| WorkspaceView::new(Rc::from([]), None, messages, writer, window, cx));
        workspace.update(cx, |workspace, cx| {
            workspace.open_tab_or_notify(spec, window, cx);
            wait_for_exit(&workspace.tabs[0].view.read(cx).session);
        });
        *capture.borrow_mut() = Some(workspace.clone());
        Root::new(workspace, window, cx)
    });
    let workspace = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    std::fs::remove_file(&script).unwrap();
    let original = workspace.read_with(&cx, |workspace, _| workspace.tabs[0].view.clone());
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[0].id;
            workspace.restart_tab(id, window, cx);
        });
    });
    cx.run_until_parked();
    workspace.read_with(&cx, |workspace, cx| {
        assert_eq!(workspace.tabs[0].view, original, "the exited view stays");
        assert!(
            workspace.can_restart(workspace.tabs[0].id, cx),
            "and can try again"
        );
    });
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
}

fn remote_host(name: &str, destination: &str) -> RemoteHost {
    RemoteHost {
        name: name.into(),
        destination: destination.into(),
        ..RemoteHost::default()
    }
}

#[gpui::test]
fn the_new_tab_menu_names_the_selected_remote_tabs_host(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("remote-menu-host", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.remote_hosts = RemoteHosts::new(vec![remote_host("Build box", "me@build")]);
        });
        workspace.update(cx, |workspace, cx| {
            assert_eq!(workspace.remote_menu_host(cx), None, "a local tab");
            // A tab opened with `--remote <name>` names the host by its name.
            workspace.tabs[0].spec.host = Some("Build box".into());
            assert_eq!(workspace.remote_menu_host(cx).as_deref(), Some("Build box"));
            workspace.tabs[0].spec.host = Some("me@elsewhere".into());
            assert_eq!(
                workspace.remote_menu_host(cx).as_deref(),
                Some("me@elsewhere")
            );
        });
    });
}

#[gpui::test]
fn open_in_folder_offers_the_last_answer_and_cancels_without_opening(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt;
    use workspace_model::agents::CLAUDE;

    let mut h = PanesHarness::new("open-in-folder", cx);
    let workspace = h.workspace.clone();
    let dialog = |h: &mut PanesHarness| h.cx.update(|window, cx| window.has_active_dialog(cx));
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            let mut hosts = RemoteHosts::new(vec![remote_host("Build box", "me@build")]);
            hosts.remember_launch("me@build", "/srv/app", SessionKind::Agent(CLAUDE));
            settings.remote_hosts = hosts;
        });
    });
    let form = h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.ask_open_in_folder("me@build", window, cx)
        })
    });
    h.cx.run_until_parked();
    assert!(dialog(&mut h));
    let choice = h.cx.update(|_, cx| form.read(cx).choice(cx));
    assert_eq!(choice, ("/srv/app".into(), SessionKind::Agent(CLAUDE)));
    h.cx.update(|_, cx| form.update(cx, |form, cx| form.select(SessionKind::Shell, cx)));
    assert_eq!(
        h.cx.update(|_, cx| form.read(cx).choice(cx)).1,
        SessionKind::Shell
    );

    let tabs = h.cx.update(|_, cx| workspace.read(cx).tabs.len());
    h.cx.update(|window, cx| window.close_dialog(cx));
    h.cx.run_until_parked();
    assert!(!dialog(&mut h));
    h.cx.update(|_, cx| {
        assert_eq!(workspace.read(cx).tabs.len(), tabs);
        // Cancelling remembers nothing.
        let host = settings_file::settings(cx)
            .remote_hosts
            .find("me@build")
            .cloned();
        assert_eq!(host.unwrap().last_kind(), SessionKind::Agent(CLAUDE));
    });
}

#[gpui::test]
fn saving_a_file_with_windows_line_endings_keeps_them(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("viewer-crlf", cx);
    std::fs::write(&h.file, "one\r\ntwo\r\n").unwrap();
    h.open_file();
    let viewer = h.state().2.expect("viewer").upgrade().unwrap();
    // Enter puts a lone LF in the editor.
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| {
            viewer.edit_for_test("one\r\nnew\ntwo\r\n", window, cx);
            viewer.save_for_test(window, cx);
        })
    });
    h.cx.run_until_parked();
    let saved = std::fs::read_to_string(&h.file).unwrap();
    assert_eq!(saved, "one\r\nnew\r\ntwo\r\n");
    assert!(!h.cx.update(|_, cx| viewer.read(cx).is_dirty()));

    // Saved again: the file on disk is what was last saved.
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| {
            viewer.edit_for_test("one\n", window, cx);
            viewer.save_for_test(window, cx);
        })
    });
    h.cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&h.file).unwrap(), "one\r\n");
}
