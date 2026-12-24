//! Checking a merge request's branch out in its project's folder before its run
//! (docs/ux-decisions.md "Merge Requests page", the checkout entry), as the Git page's branch
//! picker switches: refused while the working tree has changes, after a question when a tab in
//! it is busy, the fetch and switch off the UI thread under a "Checking out" toast; the tab
//! opens only once the branch is checked out.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext, Context, ElementId, Window};
use workspace_model::git;
use workspace_model::gitlab::agent_prompt::AgentRun;

use super::super::WorkspaceView;
use super::super::git_pane::branch_switch::{
    InUse, ask_before_switch, in_use_warning, in_working_tree,
};
use super::folder_run::Branch;

const TREE_BUSY: &str = "Another merge request's branch is being checked out in this folder. \
    Run this one once that has ended.";

/// Keys the "Checking out <branch>…" toast, by the working tree's top folder and the branch.
struct CheckingOut;

/// A run waiting for its branch: the run, its project's folder and that folder's working tree.
struct PendingCheckout {
    run: AgentRun,
    folder: PathBuf,
    top: PathBuf,
    /// Keeps other runs out of the working tree until this one ended.
    _claim: Arc<()>,
}

impl PendingCheckout {
    fn toast_key(&self) -> ElementId {
        let key = format!("{}\n{}", self.top.to_string_lossy(), self.run.branch);
        ElementId::Name(key.into())
    }
}

/// What is known before a checkout starts.
enum BeforeCheckout {
    /// The working tree can't switch branches: why.
    Blocked(String),
    /// What of the busy tabs and unsaved files is in the working tree.
    InUse(Vec<InUse>),
}

impl WorkspaceView {
    /// Check `run`'s branch out in the working tree at `top` (holding `folder`), then run it
    /// in `folder`; a fork's merge request is refused before any `git`.
    pub(super) fn check_out_then_run(
        &mut self,
        run: &AgentRun,
        folder: PathBuf,
        top: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = run.checkout_refusal() {
            return window.push_notification(Notification::error(reason), cx);
        }
        let Some(claim) = self.claim_working_tree(&top) else {
            return window.push_notification(Notification::error(TREE_BUSY), cx);
        };
        let in_use = self.in_use(cx);
        let pending = PendingCheckout {
            run: run.clone(),
            folder,
            top,
            _claim: claim,
        };
        cx.spawn_in(window, async move |workspace, cx| {
            let (pending, before) = cx
                .background_spawn(async move {
                    let before = before_checkout(&pending.top, in_use);
                    (pending, before)
                })
                .await;
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                workspace.confirm_checkout(pending, before, window, cx);
            });
        })
        .detach();
    }

    /// Take the working tree at `top` (made or not) for one run, or its removal; `None` while
    /// another has it: two runs would both succeed, the first one's agent working on the second's
    /// branch.
    pub(super) fn claim_working_tree(&mut self, top: &Path) -> Option<Arc<()>> {
        let checkouts = &mut self.merge_requests.checkouts;
        checkouts.retain(|_, claim| claim.strong_count() > 0);
        if checkouts.contains_key(top) {
            return None;
        }
        let claim = Arc::new(());
        checkouts.insert(top.to_path_buf(), Arc::downgrade(&claim));
        Some(claim)
    }

    /// Whether a run, or its removal, has the working tree at `top`.
    pub(super) fn is_claimed(&self, top: &Path) -> bool {
        let claim = self.merge_requests.checkouts.get(top);
        claim.is_some_and(|claim| claim.strong_count() > 0)
    }

    /// Say why the working tree can't switch, or ask about what is in use in it, or check out.
    fn confirm_checkout(
        &mut self,
        pending: PendingCheckout,
        before: BeforeCheckout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_use = match before {
            BeforeCheckout::Blocked(reason) => {
                return window.push_notification(Notification::error(reason), cx);
            }
            BeforeCheckout::InUse(in_use) => in_use,
        };
        let Some(warning) = in_use_warning(&pending.run.branch, in_use) else {
            return self.start_checkout(pending, window, cx);
        };
        let workspace = cx.weak_entity();
        let go = move |pending, window: &mut Window, cx: &mut App| {
            let _ = workspace.update(cx, |workspace, cx| {
                workspace.start_checkout(pending, window, cx);
            });
        };
        ask_before_switch(warning, pending, go, window, cx);
    }

    /// Fetch and switch off the UI thread under a static "Checking out" toast, then run.
    fn start_checkout(
        &mut self,
        pending: PendingCheckout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = format!("Checking out {}…", pending.run.branch);
        let toast = Notification::info(text).id1::<CheckingOut>(pending.toast_key());
        window.push_notification(toast.autohide(false), cx);
        cx.spawn_in(window, async move |workspace, cx| {
            let (pending, checkout) = cx
                .background_spawn(async move {
                    let checkout = git::check_out_branch(&pending.top, &pending.run.branch);
                    (pending, checkout)
                })
                .await;
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                workspace.finish_checkout(pending, checkout, window, cx);
            });
        })
        // Not kept: a checkout is never stopped halfway, and each run opens its own tab.
        .detach();
    }

    /// The checkout ended: the tabs re-read their branch when git ran; the run's tab opens
    /// once the branch is checked out, else the error shows.
    fn finish_checkout(
        &mut self,
        pending: PendingCheckout,
        checkout: git::Checkout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.remove_notification1::<CheckingOut>(pending.toast_key(), cx);
        if checkout.ran {
            self.refresh_tab_branches(cx);
        }
        match checkout.error {
            Some(error) => window.push_notification(Notification::error(error), cx),
            None => self.run_agent_in(&pending.run, pending.folder, Branch::AsIs, window, cx),
        }
    }
}

/// Why the working tree at `top` can't switch, else what of `in_use` is in it. Runs `git`:
/// off the UI thread.
fn before_checkout(top: &Path, in_use: Vec<(PathBuf, InUse)>) -> BeforeCheckout {
    match git::tree_blocker(top) {
        Some(reason) => BeforeCheckout::Blocked(reason),
        None => BeforeCheckout::InUse(in_working_tree(in_use, top)),
    }
}
