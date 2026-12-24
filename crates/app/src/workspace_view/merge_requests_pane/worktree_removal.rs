//! Removing the worktrees the app made for merge requests now merged or closed
//! (docs/ux-decisions.md "Merge Requests page"; `workspace_model::git::remove_worktree`), one after
//! the other off the UI thread, after each check that finds some. Never one a tab or an open file
//! of this window is in, nor while a run prepares any worktree. The user is told once why one is
//! kept, when their work is why, and once of one git could remove only in part.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, AppContext, AsyncWindowContext, Context, WeakEntity, Window};
use workspace_model::git::{self, Kept, Removed};
use workspace_model::gitlab::alert_notice::AlertNotice;
use workspace_model::gitlab::seen::WorktreeRecord;

use super::super::WorkspaceView;
use crate::merge_request_poller;

/// A worktree whose merge request ended, on the GitLab at `url`.
struct EndedWorktree {
    workspace: WeakEntity<WorkspaceView>,
    url: Arc<str>,
    record: WorktreeRecord,
}

/// What holds while a worktree is looked at and removed.
struct Hold {
    /// Keeps runs out of the worktree until this ended.
    claim: Arc<()>,
    /// The folders in use when it was taken.
    folders: Vec<PathBuf>,
}

impl WorkspaceView {
    /// The poller changed: remove the worktrees its last check found to be of ended merge requests.
    pub(super) fn remove_closed_worktrees(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (polls, closed) = merge_request_poller::closed_worktrees(cx);
        if polls == self.merge_requests.closed_polls_seen {
            return;
        }
        self.merge_requests.closed_polls_seen = polls;
        cx.spawn_in(window, async move |workspace, cx| {
            for record in &closed.records {
                let ended = EndedWorktree {
                    workspace: workspace.clone(),
                    url: closed.url.clone(),
                    record: record.clone(),
                };
                ended.remove(cx).await;
            }
        })
        // Not kept: a removal is never stopped halfway.
        .detach();
    }

    /// Take the worktree at `path` from the runs; none while a run has any: its tab may open in
    /// another merge request's worktree, where its branch is checked out.
    fn hold_worktree(&mut self, path: &Path, cx: &App) -> Option<Hold> {
        let claim = self.claim_working_tree(path)?;
        self.has_only_claim().then(|| Hold {
            claim,
            folders: self.folders_in_use(cx),
        })
    }

    fn has_only_claim(&self) -> bool {
        let claims = self.merge_requests.checkouts.values();
        claims.filter(|claim| claim.strong_count() > 0).count() == 1
    }

    /// Whether no run started since `hold` was taken and the same folders are in use: those were
    /// looked at.
    fn still_holds(&self, hold: &Hold, cx: &App) -> bool {
        self.has_only_claim() && self.folders_in_use(cx) == hold.folders
    }

    /// The folders of the local tabs, now and at their start (a restart goes back there), and of
    /// the files open beside them.
    fn folders_in_use(&self, cx: &App) -> Vec<PathBuf> {
        let mut folders = Vec::new();
        for tab in self.tabs.iter().filter(|tab| tab.spec.host.is_none()) {
            folders.extend(tab.view.read(cx).current_folder());
            folders.extend(tab.spec.cwd.clone());
            let file = (tab.viewer.as_ref()).and_then(|viewer| viewer.view.read(cx).path());
            folders.extend(file.and_then(Path::parent).map(Path::to_path_buf));
        }
        folders
    }
}

impl EndedWorktree {
    /// Remove it when nobody is in it and it holds nothing to lose; else a later check tries again.
    async fn remove(&self, cx: &mut AsyncWindowContext) {
        let path = &self.record.path;
        let held = self
            .workspace
            .update(cx, |workspace, cx| workspace.hold_worktree(path, cx));
        let Ok(Some(hold)) = held else {
            return;
        };
        if self.is_free_to_go(&hold, cx).await {
            self.delete(cx).await;
        }
        // Held until the record went: a run makes the worktree again, and records it.
        drop(hold.claim);
    }

    /// Whether nobody is in it and it can be removed; tells the user why not when their work is.
    async fn is_free_to_go(&self, hold: &Hold, cx: &mut AsyncWindowContext) -> bool {
        if self.is_in_use(hold, cx).await {
            return false;
        }
        let record = self.record.clone();
        let checked = cx.background_spawn(async move {
            git::check_removable(&record.main, &record.path, record.iid)
        });
        if let Err(kept) = checked.await {
            self.tell_kept(kept, cx).await;
            return false;
        }
        // Last before the removal, which checks everything else again.
        let free = self
            .workspace
            .update(cx, |workspace, cx| workspace.still_holds(hold, cx));
        free.unwrap_or(false)
    }

    /// Remove it and its record; a part that is left is told, as nothing tries again.
    async fn delete(&self, cx: &mut AsyncWindowContext) {
        let record = self.record.clone();
        let removed = cx.background_spawn(async move {
            git::remove_worktree(&record.main, &record.path, record.iid)
        });
        match removed.await {
            Ok(Removed::Whole) => self.forget(cx).await,
            Ok(Removed::Partly) => {
                self.forget(cx).await;
                self.show(
                    git::partly_removed_text(self.record.iid, &self.record.path),
                    cx,
                );
            }
            Err(kept) => self.tell_kept(kept, cx).await,
        }
    }

    async fn is_in_use(&self, hold: &Hold, cx: &mut AsyncWindowContext) -> bool {
        let (folders, path) = (hold.folders.clone(), self.record.path.clone());
        let in_it = move |folder: &PathBuf| git::is_in_worktree(folder, &path);
        cx.background_spawn(async move { folders.iter().any(in_it) })
            .await
    }

    async fn forget(&self, cx: &mut AsyncWindowContext) {
        let (url, record) = (self.url.clone(), self.record.clone());
        let forgotten = cx.update(|_, cx| merge_request_poller::forget_worktree(url, record, cx));
        if let Ok(forgotten) = forgotten {
            forgotten.await;
        }
    }

    /// Tell the user, once, that their work keeps it, as an alert is told.
    async fn tell_kept(&self, kept: Kept, cx: &mut AsyncWindowContext) {
        let WorktreeRecord { iid, path, .. } = &self.record;
        let work = match kept {
            Kept::Work(work) => work,
            Kept::Unsure(reason) => {
                return log::info!("kept the worktree {}: {reason}", path.display());
            }
        };
        let (url, record) = (self.url.clone(), self.record.clone());
        let first = cx.update(|_, cx| merge_request_poller::tell_kept(url, record, cx));
        let Ok(first) = first else {
            return;
        };
        if first.await {
            self.show(work.text(*iid, path), cx);
        }
    }

    /// Show `text` as an alert is.
    fn show(&self, text: String, cx: &mut AsyncWindowContext) {
        let notice = AlertNotice {
            key: Some(self.record.key()),
            title: None,
            text,
        };
        let _ = self.workspace.update_in(cx, |workspace, window, cx| {
            workspace.show_alert_notice(&notice, window, cx);
        });
    }
}

#[cfg(test)]
mod tests;
