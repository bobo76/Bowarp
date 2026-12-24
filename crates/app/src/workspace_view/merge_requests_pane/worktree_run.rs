//! A merge request's run in a git worktree of its own (docs/ux-decisions.md "Merge Requests page",
//! "Run in a separate worktree"; `workspace_model::git::MergeRequestWorktree`): made beside the
//! project's folder, or brought up to date after a question when a tab in it is busy, off the UI
//! thread under a "Preparing the worktree" toast. The tab opens in it only once it is ready.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext, Context, ElementId, Window};
use workspace_model::git::{MergeRequestWorktree, Preparation, Readiness};
use workspace_model::gitlab::agent_prompt::AgentRun;
use workspace_model::gitlab::seen::WorktreeRecord;

use super::super::WorkspaceView;
use super::super::git_pane::branch_switch::{
    InUse, ask_before_switch, in_use_warning, in_working_tree,
};
use super::folder_run::Branch;
use crate::{merge_request_poller, settings_file};

/// Keys the "Preparing the worktree of !iid…" toast, by the worktree's folder.
struct PreparingWorktree;

/// A run waiting for its worktree: the run, its project's folder and the GitLab URL it is on.
struct PendingWorktree {
    run: AgentRun,
    folder: PathBuf,
    url: String,
    worktree: MergeRequestWorktree,
    /// Keeps other runs, and its removal, out of the worktree until this one's tab is open.
    claim: Arc<()>,
}

impl PendingWorktree {
    fn toast_key(&self) -> ElementId {
        let path = self.worktree.path().to_string_lossy().into_owned();
        ElementId::Name(path.into())
    }

    fn show_toast(&self, window: &mut Window, cx: &mut App) {
        let text = format!("Preparing the worktree of !{}…", self.run.iid);
        let toast = Notification::info(text).id1::<PreparingWorktree>(self.toast_key());
        window.push_notification(toast.autohide(false), cx);
    }

    fn close_toast(&self, window: &mut Window, cx: &mut App) {
        window.remove_notification1::<PreparingWorktree>(self.toast_key(), cx);
    }

    fn record(&self) -> WorktreeRecord {
        WorktreeRecord::new(
            (self.run.project_id, self.run.iid),
            self.worktree.main().to_path_buf(),
            self.worktree.path().to_path_buf(),
        )
    }
}

impl WorkspaceView {
    /// Get `run`'s merge request a worktree of the repository holding its project's `folder`, then
    /// run it there.
    pub(super) fn get_worktree_then_run(
        &mut self,
        run: &AgentRun,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = match run.worktree_source() {
            Ok(source) => source,
            Err(reason) => return window.push_notification(Notification::error(reason), cx),
        };
        let run = run.clone();
        cx.spawn_in(window, async move |workspace, cx| {
            let iid = run.iid;
            let (folder, located) = cx
                .background_spawn(async move {
                    let located = MergeRequestWorktree::locate(&folder, iid, source);
                    let located = located.map(|worktree| (worktree.opens_elsewhere(), worktree));
                    (folder, located)
                })
                .await;
            let _ = workspace.update_in(cx, |workspace, window, cx| match located {
                // Another merge request's, on the same branch, may be being removed.
                Ok((Some(tree), _)) if workspace.is_claimed(&tree) => {
                    window.push_notification(Notification::error(busy_text(iid)), cx);
                }
                Ok((_, worktree)) => workspace.prepare_worktree(run, folder, worktree, window, cx),
                Err(reason) => window.push_notification(Notification::error(reason), cx),
            });
        })
        // Not kept: each run opens its own tab, so a second run must not cancel the first.
        .detach();
    }

    /// Make `worktree`, or see whether it is up to date, off the UI thread under the toast.
    fn prepare_worktree(
        &mut self,
        run: AgentRun,
        folder: PathBuf,
        worktree: MergeRequestWorktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(claim) = self.claim_working_tree(worktree.path()) else {
            return window.push_notification(Notification::error(busy_text(run.iid)), cx);
        };
        let pending = PendingWorktree {
            run,
            folder,
            url: settings_file::settings(cx).gitlab_url.clone(),
            worktree,
            claim,
        };
        pending.show_toast(window, cx);
        cx.spawn_in(window, async move |workspace, cx| {
            let (pending, preparation) = cx
                .background_spawn(async move {
                    let preparation = pending.worktree.prepare();
                    (pending, preparation)
                })
                .await;
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                workspace.finish_preparation(pending, preparation, window, cx);
            });
        })
        // Not kept: making a worktree is never stopped halfway.
        .detach();
    }

    /// Record a worktree just made; then run in the one ready, bring the one behind up to date, or
    /// show the error.
    fn finish_preparation(
        &mut self,
        pending: PendingWorktree,
        preparation: Preparation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        pending.close_toast(window, cx);
        if preparation.made {
            merge_request_poller::record_worktree(&pending.url, pending.record(), cx);
        }
        match preparation.ended {
            Ok(Readiness::Open(ready)) => self.run_in_ready(pending, ready, window, cx),
            Ok(Readiness::Behind) => self.find_in_use(pending, window, cx),
            Err(reason) => window.push_notification(Notification::error(reason), cx),
        }
    }

    /// Find what of the busy tabs and unsaved files is in the worktree before its files change.
    fn find_in_use(
        &mut self,
        pending: PendingWorktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_use = self.in_use(cx);
        cx.spawn_in(window, async move |workspace, cx| {
            let (pending, in_use) = cx
                .background_spawn(async move {
                    let in_use = in_working_tree(in_use, pending.worktree.path());
                    (pending, in_use)
                })
                .await;
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                workspace.confirm_update(pending, in_use, window, cx);
            });
        })
        .detach();
    }

    /// Ask about `in_use` (what is in the worktree) before updating it, or update it now.
    fn confirm_update(
        &mut self,
        pending: PendingWorktree,
        in_use: Vec<InUse>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(warning) = in_use_warning(&pending.worktree.source_name(), in_use) else {
            return self.update_worktree(pending, window, cx);
        };
        let workspace = cx.weak_entity();
        let go = move |pending, window: &mut Window, cx: &mut App| {
            let _ = workspace.update(cx, |workspace, cx| {
                workspace.update_worktree(pending, window, cx);
            });
        };
        ask_before_switch(warning, pending, go, window, cx);
    }

    /// Bring the worktree to what was fetched, off the UI thread under the toast, then run; the
    /// tabs in it re-read their branch.
    fn update_worktree(
        &mut self,
        pending: PendingWorktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        pending.show_toast(window, cx);
        cx.spawn_in(window, async move |workspace, cx| {
            let (pending, updated) = cx
                .background_spawn(async move {
                    let updated = pending.worktree.update();
                    (pending, updated)
                })
                .await;
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                pending.close_toast(window, cx);
                workspace.refresh_tab_branches(cx);
                match updated {
                    Ok(ready) => workspace.run_in_ready(pending, ready, window, cx),
                    Err(reason) => window.push_notification(Notification::error(reason), cx),
                }
            });
        })
        // Not kept: a checkout is never stopped halfway.
        .detach();
    }

    /// Open the run's tab in the folder `ready`, placed as one in its project's folder.
    fn run_in_ready(
        &mut self,
        pending: PendingWorktree,
        ready: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let branch = Branch::ReadyIn {
            folder: ready,
            _claim: pending.claim,
        };
        self.run_agent_in(&pending.run, pending.folder, branch, window, cx);
    }
}

/// The refusal of a run while another one prepares the worktree it would open in, or asks about it,
/// or while that worktree is being removed.
fn busy_text(iid: u64) -> String {
    format!("The worktree of !{iid} is already being prepared. Run this again once that has ended.")
}

#[cfg(test)]
mod tests;
