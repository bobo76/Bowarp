//! "Run" on the toast of a merge request's alert or reminder: what A does on its row
//! (`merge_requests_page::agent_run`), without opening the page.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, InteractiveElement, WeakEntity, Window};
use workspace_model::gitlab::agent_prompt::Offer;
use workspace_model::gitlab::review_state::Key;

use super::{WorkspaceView, close_merge_request_toast};
use crate::merge_requests_page::agent_run;

/// `toast`, about merge request `key` (none: the summary), with "Run" when A would run something
/// on its row and the agent is installed. It hides on time either way.
pub(super) fn with_run_button(
    toast: Notification,
    key: Option<Key>,
    cx: &Context<WorkspaceView>,
) -> Notification {
    let offered = key.and_then(|key| Some((key, agent_run::first_offer(key, cx)?)));
    let Some((key, offer)) = offered.filter(|(_, offer)| !offer.agent_missing()) else {
        return toast;
    };
    let workspace = cx.entity().downgrade();
    let clicked = Rc::new(Cell::new(false));
    toast
        .action(move |_, _, _| run_button(key, &offer, &workspace, &clicked))
        // After the action, which turns it off.
        .autohide(true)
}

/// Runs `offer` once: the toast still takes clicks while it fades out (`clicked`: it was run).
fn run_button(
    key: Key,
    offer: &Offer,
    workspace: &WeakEntity<WorkspaceView>,
    clicked: &Rc<Cell<bool>>,
) -> Button {
    let (offer, workspace, clicked) = (offer.clone(), workspace.clone(), clicked.clone());
    Button::new("run-agent")
        .outline()
        .label("Run")
        .tooltip(offer.label.clone())
        // The toast never takes the keyboard: A on the row is the key.
        .tab_stop(false)
        .debug_selector(|| "merge-request-toast-run".into())
        .on_click(move |_, window, cx| {
            // Else the toast's own click shows the page too.
            cx.stop_propagation();
            if clicked.replace(true) {
                return;
            }
            let _ = workspace.update(cx, |workspace, cx| {
                workspace.run_from_toast(key, &offer, window, cx);
            });
        })
}

impl WorkspaceView {
    /// Close merge request `key`'s toast and run `offer`, the one its tooltip named, as A does;
    /// when A would now run something else, show its row instead. Only closes it with the page
    /// switched off since, like a click on the toast.
    fn run_from_toast(
        &mut self,
        key: Key,
        offer: &Offer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        close_merge_request_toast(key, window, cx);
        if !self.merge_requests.enabled {
            return;
        }
        if agent_run::first_offer(key, cx).as_ref() != Some(offer) {
            return self.show_merge_request(Some(key), window, cx);
        }
        if let Some(run) = agent_run::run_or_say_why(offer.run.clone(), window, cx) {
            self.run_agent(&run, window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
