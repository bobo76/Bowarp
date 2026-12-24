//! A tab shows before its program runs: starting one creates a pty and a process, and writes an
//! agent's plugin files, which takes long enough to be felt (far longer in a slow folder). The
//! workspace runs [`ProgramStart`] off the UI thread, then tells the view.

use std::io;
use std::time::Duration;

use futures::channel::mpsc;
use gpui_kit::{Context, IntoElement, ParentElement, Styled, Task, div};
use term_core::{LaunchSpec, SessionEvent};

use super::TerminalView;
use crate::hooks::PluginFiles;
use crate::terminal_element::to_hsla;

/// How long a start goes on before the tab says so: most are over sooner.
const START_NOTICE_AFTER: Duration = Duration::from_millis(300);
/// The notice is dimmer than the program's text.
const START_NOTICE_OPACITY: f32 = 0.6;

/// Starts the session's program from its launch.
pub(super) type StartProgram = Box<dyn FnOnce(&LaunchSpec) -> io::Result<()> + Send>;

/// What is left to do for a prepared session's program to run.
pub struct ProgramStart {
    spec: LaunchSpec,
    plugins: Option<PluginFiles>,
    start: StartProgram,
}

/// How a start went.
pub struct StartOutcome {
    pub result: io::Result<()>,
    /// The agent runs without its hooks, and why.
    pub hooks_warning: Option<String>,
}

impl ProgramStart {
    pub(super) fn new(spec: LaunchSpec, plugins: Option<PluginFiles>, start: StartProgram) -> Self {
        Self {
            spec,
            plugins,
            start,
        }
    }

    /// Slow: call it off the UI thread.
    pub fn run(mut self) -> StartOutcome {
        let hooks_warning = self
            .plugins
            .and_then(|plugins| plugins.write(&mut self.spec));
        StartOutcome {
            result: (self.start)(&self.spec),
            hooks_warning,
        }
    }
}

/// A view whose program was not started yet.
pub(super) struct Starting {
    /// The session's events, held back until the workspace knows how the start went.
    events: mpsc::UnboundedReceiver<SessionEvent>,
    /// It takes long enough to say so.
    slow: bool,
    _slow_timer: Task<()>,
}

impl Starting {
    pub(super) fn new(
        events: mpsc::UnboundedReceiver<SessionEvent>,
        cx: &mut Context<TerminalView>,
    ) -> Self {
        let slow_timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(START_NOTICE_AFTER).await;
            let _ = this.update(cx, |view: &mut TerminalView, cx| {
                if let Some(starting) = &mut view.starting {
                    starting.slow = true;
                    cx.notify();
                }
            });
        });
        Self {
            events,
            slow: false,
            _slow_timer: slow_timer,
        }
    }
}

impl TerminalView {
    /// The program runs: follow it from now on.
    pub fn program_started(&mut self, cx: &mut Context<Self>) {
        let Some(starting) = self.starting.take() else {
            return;
        };
        self._session_events = Self::listen(starting.events, cx);
        // Without a launch folder, the child tells where it is.
        self.refresh_location(cx);
        cx.notify();
    }

    /// The program could not start: the tab, if it stays, is as one whose program exited, so it
    /// can be restarted.
    pub fn program_not_started(&mut self, cx: &mut Context<Self>) {
        self.starting = None;
        self.end_process(None, cx);
        cx.notify();
    }

    pub(crate) fn is_starting(&self) -> bool {
        self.starting.is_some()
    }

    /// "Starting…" over the empty grid while a slow start goes on.
    pub(super) fn start_notice(&self) -> Option<impl IntoElement> {
        if !self.starting.as_ref()?.slow {
            return None;
        }
        let color = to_hsla(self.session.palette().foreground).opacity(START_NOTICE_OPACITY);
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color)
                .child(format!("Starting {}…", self.name)),
        )
    }
}
