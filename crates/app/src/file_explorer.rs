//! The file explorer panel: the selected tab's folder as a tree. Folders are read off the UI
//! thread when they are expanded and re-read when a watcher on the expanded folders reports a
//! change; after each read, git is asked off the UI thread which entries it ignores, and those
//! are dimmed (unless the "Git status in tabs and explorer" switch is off).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, EventEmitter, Focusable,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div, px,
    uniform_list,
};
use notify::event::ModifyKind;
use notify::{Event, EventKind};
use workspace_model::file_tree::{
    self, DirEntry, EntryKind, ExpandedFolders, FileKind, FirstReads, TreeRow, entry_folder,
    entry_name, parent_folder, relative_path, validate_name, without_verbatim_prefix,
};
use workspace_model::{FileChange, changed_files, ignored_names};

use crate::assets::{
    FILE_ARCHIVE_ICON, FILE_CODE_ICON, FILE_DATA_ICON, FILE_IMAGE_ICON, FILES_ICON, FOLDER_UP_ICON,
    MARKDOWN_ICON,
};
use crate::folder_watcher::{FolderWatcher, WatchedFolders, WatchesFolders};
use crate::launcher::Launcher;
use crate::open_menu::OpenMenu;
use crate::renames::RenamedEntry;
use crate::settings_file::{self, AppSettings};
use crate::sidebar;

const ROW_HEIGHT: f32 = 24.;
/// How long the explorer waits after a change before asking git what changed, gathering a
/// burst of writes into one `git status`.
const CHANGES_PAUSE: Duration = Duration::from_millis(300);
/// How many times a `git status` run's own length the explorer waits after it before the
/// next, so files written all the time in a large repository don't keep git running.
const CHANGES_REST: u32 = 4;
const MAX_CHANGES_REST: Duration = Duration::from_secs(10);
/// How long a folder's first read runs before a "Loading…" row stands in for its entries, so
/// a fast read shows no flash.
const LOADING_DELAY: Duration = Duration::from_millis(300);
const INDENT: f32 = 14.;
const ROW_LEFT_PADDING: f32 = 6.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CdAvailability {
    Available,
    Unavailable,
}

/// What the explorer asks of the workspace.
pub enum ExplorerEvent {
    /// The `×` was clicked.
    Close,
    /// Type `cd <folder>` in the selected tab.
    CdTo(PathBuf),
    /// Open a new tab in the folder: the agent, or the default shell when `None`.
    OpenTab(PathBuf, Option<Launcher>),
    /// A name editor closed: the keyboard goes back to the terminal.
    EditEnded,
    /// Show the file in the viewer.
    OpenFile(PathBuf),
    /// A folder asked to be revealed is not under the root shown.
    RevealOutside(PathBuf),
    /// The entry is gone: moved to the trash or deleted for good.
    Deleted(GoneEntry),
    /// The entry has another name.
    Renamed(Arc<RenamedEntry>),
}

/// An entry deleted or renamed from the explorer, at the path it had.
pub struct GoneEntry {
    /// As the tree names it.
    pub(crate) path: PathBuf,
    /// With the links on the way to it resolved, as git and compilers name it.
    pub(crate) real_path: Option<PathBuf>,
}

impl GoneEntry {
    /// Resolves links on disk: call it off the UI thread, before the entry goes.
    pub(crate) fn resolve(path: PathBuf) -> Self {
        let real_folder = path
            .parent()
            .and_then(|folder| fs::canonicalize(folder).ok());
        // The entry itself is not resolved: a deleted link leaves its target.
        let real_path = real_folder
            .zip(path.file_name())
            .map(|(folder, name)| without_verbatim_prefix(&folder, cfg!(windows)).join(name));
        Self { path, real_path }
    }

    #[cfg(test)]
    pub(crate) fn for_test(path: PathBuf) -> Self {
        Self::resolve(path)
    }

    /// Whether `file` was the entry or in it.
    pub fn held(&self, file: &Path) -> bool {
        file.starts_with(&self.path)
            || (self.real_path.as_ref()).is_some_and(|path| file.starts_with(path))
    }
}

/// What an entry's context menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryCommand {
    NewFile,
    CdTo,
    OpenInNewTab,
    /// Open the agent at this index of the explorer's agents.
    OpenInNewTabWith(usize),
    Reveal,
    Rename,
    Delete,
    CopyPath,
    CopyRelativePath,
}

/// A folder's entries, or why it could not be read.
type Listing = Result<Vec<DirEntry>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum EditTarget {
    /// A new file in the folder.
    NewFile(PathBuf),
    Rename(PathBuf),
}

/// The name being typed for a new or renamed entry.
struct NameEdit {
    target: EditTarget,
    input: Entity<InputState>,
    _events: Subscription,
}

/// One row of the list: an entry (dimmed when git ignores it), the new-file editor, a
/// folder's read error, or the stand-in for the entries of a folder whose first read is slow.
#[derive(PartialEq, Eq)]
enum ListRow {
    Entry { row: TreeRow, ignored: bool },
    NewFile { depth: usize },
    Error { depth: usize, message: String },
    Loading { depth: usize },
}

pub struct FileExplorer {
    root: Option<PathBuf>,
    /// Whether the selected tab runs a shell, which "cd to directory" needs.
    cd: CdAvailability,
    /// The agent CLIs "Open in new tab with" offers.
    agents: Rc<[Launcher]>,
    expanded: ExpandedFolders,
    listings: HashMap<PathBuf, Listing>,
    /// The folder reads running off the UI thread: replacing or dropping a task cancels it.
    reads: HashMap<PathBuf, Task<()>>,
    /// The folders of `reads` read for the first time, each with the timer showing its
    /// "Loading…" row; kept for the open folders only, like `reads`.
    first_reads: FirstReads<Task<()>>,
    /// The reveal waiting for the real paths of its folder and the root; a newer reveal or
    /// another root drops (cancels) it.
    reveal: Option<Task<()>>,
    /// Tests hold folder reads back this long, to see what shows while they run.
    #[cfg(test)]
    read_delay: Option<Duration>,
    /// Tests make each `git status` take this long, and count them.
    #[cfg(test)]
    status_delay: Duration,
    #[cfg(test)]
    status_runs: usize,
    /// The names git ignores in each open folder, as of git's last answer; a folder outside a
    /// repository (or whose check failed) has none.
    ignored: HashMap<PathBuf, HashSet<String>>,
    /// Folders read since git was last asked about them.
    unchecked: HashSet<PathBuf>,
    /// The `git check-ignore` running per folder: replacing or dropping a task cancels it.
    ignore_checks: HashMap<PathBuf, Task<()>>,
    /// Changed files of the root's repository and the folders holding them, colored in the
    /// tree, as of git's last answer.
    changes: HashMap<PathBuf, FileChange>,
    /// The `git status` run asking for `changes`; dropping it cancels it.
    changes_check: Option<Task<()>>,
    /// Something changed while `changes_check` ran: ask again once it has answered.
    changes_stale: bool,
    /// The next `git status` waits until then: the last one was slow.
    changes_rest_until: Option<Instant>,
    selected: Option<PathBuf>,
    editing: Option<NameEdit>,
    /// The entry menu that is open, if any.
    menu: OpenMenu,
    /// The expanded folders. Without a platform watcher, folders refresh only when expanded
    /// again or changed from the explorer.
    watches: WatchedFolders,
    rows: Rc<[ListRow]>,
    /// The "Git status in tabs and explorer" switch: off asks git nothing, so nothing is
    /// colored or dimmed.
    git_status: bool,
    _settings: Subscription,
    /// How many times the explorer was rendered, for the tests of its caching.
    #[cfg(test)]
    renders: usize,
}

impl EventEmitter<ExplorerEvent> for FileExplorer {}

impl WatchesFolders for FileExplorer {
    const OWNER: &'static str = "file explorer";

    /// Entries appearing, going or being renamed change a listing (reading a folder opens it,
    /// which would otherwise report a change and read it again); a file written may change
    /// what git reports as changed, and a `.gitignore` written what git ignores.
    fn ignores(event: &Event) -> bool {
        matches!(
            event.kind,
            EventKind::Access(_) | EventKind::Modify(ModifyKind::Metadata(_))
        )
    }

    /// Re-read the watched folders that changed, and ask git again what changed.
    fn on_folder_changes(&mut self, paths: Vec<PathBuf>, _: &mut Window, cx: &mut Context<Self>) {
        let folders = file_tree::folders_to_reread(&paths, self.watches.watched());
        if folders.is_empty() {
            self.check_changes(cx);
            return;
        }
        self.reread(folders, &paths, cx);
    }

    fn on_changes_lost(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.unchecked.extend(self.listings.keys().cloned());
        self.reread(self.listings.keys().cloned().collect(), &[], cx);
    }
}

impl FileExplorer {
    /// Read `folders` again after `changed` paths were reported in them.
    pub(crate) fn reread(
        &mut self,
        folders: HashSet<PathBuf>,
        changed: &[PathBuf],
        cx: &mut Context<Self>,
    ) {
        // The refresh below watches a removed or replaced folder again.
        self.watches.forget_reported(changed);
        if file_tree::touches_gitignore(changed) {
            // What git ignores may change in every folder under it: ask again for all.
            self.unchecked.extend(self.listings.keys().cloned());
        }
        for folder in folders {
            self.read_listing(folder, cx);
        }
        // Mostly files rewritten: nothing to draw until a read finds another listing.
        if self.sync_tree(cx) {
            cx.notify();
        }
    }

    pub fn new(agents: Vec<Launcher>, window: &Window, cx: &mut Context<Self>) -> Self {
        Self {
            root: None,
            cd: CdAvailability::Unavailable,
            agents: agents.into(),
            expanded: ExpandedFolders::default(),
            listings: HashMap::new(),
            reads: HashMap::new(),
            first_reads: FirstReads::default(),
            reveal: None,
            #[cfg(test)]
            read_delay: None,
            #[cfg(test)]
            status_delay: Duration::ZERO,
            #[cfg(test)]
            status_runs: 0,
            ignored: HashMap::new(),
            unchecked: HashSet::new(),
            ignore_checks: HashMap::new(),
            changes: HashMap::new(),
            changes_check: None,
            changes_stale: false,
            changes_rest_until: None,
            selected: None,
            editing: None,
            menu: OpenMenu::default(),
            watches: WatchedFolders::new(FolderWatcher::new(window, cx)),
            rows: Rc::new([]),
            git_status: settings_file::git_status(cx),
            // Shown cached: the opacity is read from the settings while drawing.
            _settings: cx.observe_global::<AppSettings>(|explorer, cx| {
                explorer.set_git_status(settings_file::git_status(cx), cx);
                cx.notify();
            }),
            #[cfg(test)]
            renders: 0,
        }
    }

    /// Follow the "Git status in tabs and explorer" switch: off drops git's answers and the
    /// checks going (their tasks are cancelled), on asks git again for every open folder.
    fn set_git_status(&mut self, git_status: bool, cx: &mut Context<Self>) {
        if git_status == self.git_status {
            return;
        }
        self.git_status = git_status;
        if git_status {
            self.unchecked.extend(self.listings.keys().cloned());
        } else {
            self.drop_git_answers();
        }
        self.refresh(cx);
    }

    fn drop_git_answers(&mut self) {
        self.ignored.clear();
        self.unchecked.clear();
        self.ignore_checks.clear();
        self.changes.clear();
        self.changes_check = None;
        self.changes_stale = false;
        self.changes_rest_until = None;
    }

    #[cfg(test)]
    pub(crate) fn renders(&self) -> usize {
        self.renders
    }

    /// The root and the expanded folders shown.
    #[cfg(test)]
    pub(crate) fn expanded_for_test(&self) -> (Option<PathBuf>, Vec<PathBuf>) {
        let expanded = self.rows.iter().filter_map(|row| match row {
            ListRow::Entry { row, .. } if row.expanded => Some(row.path.clone()),
            _ => None,
        });
        (self.root.clone(), expanded.collect())
    }

    /// The names of the dimmed rows, and the folders holding git's answers or checks.
    #[cfg(test)]
    pub(crate) fn ignored_for_test(&self) -> (Vec<String>, usize) {
        let dimmed = self.rows.iter().filter_map(|row| match row {
            ListRow::Entry { row, ignored: true } => Some(row.name.clone()),
            _ => None,
        });
        let held: HashSet<&PathBuf> = self
            .ignored
            .keys()
            .chain(self.ignore_checks.keys())
            .collect();
        (dimmed.collect(), held.len())
    }

    /// How many paths are colored as changed.
    #[cfg(test)]
    pub(crate) fn changes_for_test(&self) -> usize {
        self.changes.len()
    }

    /// Open `path`'s name editor, as the menu's Rename does.
    #[cfg(test)]
    pub(crate) fn rename_for_test(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_edit(EditTarget::Rename(path), window, cx);
    }

    /// Rename `path` to `name`, as typed in its name editor.
    #[cfg(test)]
    pub(crate) fn rename_to_for_test(
        &mut self,
        path: PathBuf,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_edit(EditTarget::Rename(path), window, cx);
        let input = self.editing.as_ref().unwrap().input.clone();
        input.update(cx, |input, cx| input.set_value(name.to_owned(), window, cx));
        self.commit_edit(window, cx);
    }

    /// The name being typed, while its editor is open and has the keyboard.
    #[cfg(test)]
    pub(crate) fn typed_name_for_test(&self, window: &Window, cx: &App) -> Option<String> {
        let input = self.editing.as_ref()?.input.read(cx);
        let focus = gpui_kit::Focusable::focus_handle(input, cx);
        focus.is_focused(window).then(|| input.value().to_string())
    }

    /// Ask to delete `path` for good, as when there is no trash.
    #[cfg(test)]
    pub(crate) fn confirm_delete_for_test(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reason = "No trash".to_owned();
        self.confirm_permanent_delete(path, EntryKind::File, reason, window, cx);
    }

    /// Move `path` to the trash. Only for a path that doesn't exist: the trash is the user's.
    #[cfg(test)]
    pub(crate) fn trash_missing_for_test(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        assert!(!path.exists());
        self.trash(path, EntryKind::File, window, cx);
    }

    /// Whether a name editor or an entry menu is open, which a popup must not cover.
    pub fn holds_popups(&self) -> bool {
        self.editing.is_some() || self.menu.is_open()
    }

    /// Whether an entry's name is being typed.
    pub fn is_naming(&self) -> bool {
        self.editing.is_some()
    }

    /// Show `root` (the selected tab's folder) with the tab's directory-change capability.
    pub fn set_root(&mut self, root: Option<PathBuf>, cd: CdAvailability, cx: &mut Context<Self>) {
        if cd != self.cd {
            self.cd = cd;
            cx.notify();
        }
        if root == self.root {
            return;
        }
        self.root = root;
        if self.editing.take().is_some() {
            cx.emit(ExplorerEvent::EditEnded);
        }
        // Folders left unwatched may have changed meanwhile.
        self.listings.clear();
        self.reads.clear();
        self.first_reads.clear();
        self.reveal = None;
        self.drop_git_answers();
        self.refresh(cx);
    }

    /// Show `folder` in the tree, expanded and selected, with the folders down to it
    /// expanded, once the real paths of both are known: they are read off the UI thread, as a
    /// link may hold `..` and the tab's folder be a symlink on a slow mount. Emits
    /// `RevealOutside` when it is not under the root shown.
    pub fn reveal(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            cx.emit(ExplorerEvent::RevealOutside(folder));
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            let (asked, asked_root) = (folder.clone(), root.clone());
            let relative = cx
                .background_spawn(async move { real_relative_path(&asked, &asked_root) })
                .await;
            let _ = this.update(cx, |explorer, cx| {
                explorer.apply_reveal(&root, folder, relative, cx)
            });
        });
        self.reveal = Some(task);
    }

    /// The real paths of a reveal are known: `relative` is the folder's path under `root`, or
    /// `None` when it is not under it. `set_root` drops the task when another root shows
    /// meanwhile; the root is checked again in case a caller replaces the tree some other way.
    fn apply_reveal(
        &mut self,
        root: &Path,
        folder: PathBuf,
        relative: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.reveal = None;
        if self.root.as_deref() != Some(root) {
            return;
        }
        let Some(relative) = relative else {
            cx.emit(ExplorerEvent::RevealOutside(folder));
            return;
        };
        self.selected = Some(self.expand_down_to(root, &relative));
        self.refresh(cx);
    }

    /// Expand the folders from `root` down to `relative` under it, which is returned whole.
    fn expand_down_to(&mut self, root: &Path, relative: &Path) -> PathBuf {
        let mut current = root.to_path_buf();
        for part in relative.components() {
            current.push(part);
            self.expanded.expand(root, &current);
        }
        current
    }

    /// [`Self::sync_tree`], and redraw: what the rows show besides themselves (the selection,
    /// the name editor) may have changed.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.sync_tree(cx);
        cx.notify();
    }

    /// Start reading the expanded folders not read yet (each read refreshes again, showing the
    /// folders expanded inside it), watch exactly the expanded ones, and rebuild the rows.
    /// Returns whether the rows changed.
    fn sync_tree(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(root) = self.root.clone() else {
            self.watches.sync(HashSet::new(), None, cx);
            return self.set_rows(Vec::new());
        };
        let rows = self.tree_rows(&root);
        let open: HashSet<PathBuf> = rows
            .iter()
            .filter(|row| row.expanded)
            .map(|row| row.path.clone())
            .collect();
        let unread: Vec<PathBuf> = open
            .iter()
            .filter(|folder| {
                !self.listings.contains_key(*folder) && !self.reads.contains_key(*folder)
            })
            .cloned()
            .collect();
        for folder in unread {
            self.read_listing(folder, cx);
        }
        // Unwatched folders may change: read them again when they are shown again.
        self.listings.retain(|folder, _| open.contains(folder));
        self.reads.retain(|folder, _| open.contains(folder));
        self.first_reads.retain(|folder| open.contains(folder));
        self.ignored.retain(|folder, _| open.contains(folder));
        self.ignore_checks.retain(|folder, _| open.contains(folder));
        let unchecked = std::mem::take(&mut self.unchecked);
        for folder in unchecked.into_iter().filter(|folder| open.contains(folder)) {
            self.check_ignored(folder, cx);
        }
        let changed = self.set_rows(self.list_rows(rows));
        self.watches.sync(open, Some(&root), cx);
        self.check_changes(cx);
        changed
    }

    /// Returns whether `rows` differ from the ones shown.
    fn set_rows(&mut self, rows: Vec<ListRow>) -> bool {
        if *self.rows == *rows {
            return false;
        }
        self.rows = rows.into();
        true
    }

    /// Ask git off the UI thread which files of the root's repository changed, after a short
    /// pause that gathers a burst of writes into one run; one run at a time, and a longer pause
    /// after a slow one.
    fn check_changes(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone().filter(|_| self.git_status) else {
            return;
        };
        if self.changes_check.is_some() {
            self.changes_stale = true;
            return;
        }
        let rest = self.changes_rest_until.map_or(Duration::ZERO, |until| {
            until.saturating_duration_since(cx.background_executor().now())
        });
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(rest.max(CHANGES_PAUSE))
                .await;
            let started = cx.background_executor().now();
            #[cfg(test)]
            if let Ok(delay) = this.update(cx, |explorer, _| {
                explorer.status_runs += 1;
                explorer.status_delay
            }) {
                cx.background_executor().timer(delay).await;
            }
            let marks = cx
                .background_spawn(async move { changed_marks(&root) })
                .await;
            let ended = cx.background_executor().now();
            let rest = ((ended - started) * CHANGES_REST).min(MAX_CHANGES_REST);
            let _ = this.update(cx, |explorer, cx| {
                explorer.changes_rest_until = Some(ended + rest);
                explorer.set_changes(marks, cx);
            });
        });
        self.changes_check = Some(task);
    }

    /// Git's answer: redraw when it changes the colors, and ask again if something changed
    /// meanwhile.
    fn set_changes(&mut self, marks: HashMap<PathBuf, FileChange>, cx: &mut Context<Self>) {
        self.changes_check = None;
        if marks != self.changes {
            self.changes = marks;
            cx.notify();
        }
        if std::mem::take(&mut self.changes_stale) {
            self.check_changes(cx);
        }
    }

    /// Time `folder`'s read for its "Loading…" row if nothing of it shows yet.
    fn start_first_read(&mut self, folder: &Path, cx: &mut Context<Self>) {
        if self.listings.contains_key(folder) || self.first_reads.is_pending(folder) {
            return;
        }
        let timer = self.loading_timer(folder.to_path_buf(), cx);
        self.first_reads.start(folder.to_path_buf(), timer);
    }

    /// Read `folder` (again) off the UI thread, where a network or WSL folder could freeze the
    /// window, replacing (cancelling) a read still running.
    fn read_listing(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.start_first_read(&folder, cx);
        let path = folder.clone();
        let resolve = self.watches.needs_real_path(&folder);
        #[cfg(test)]
        let delay = self.read_delay;
        let task = cx.spawn(async move |this, cx| {
            #[cfg(test)]
            if let Some(delay) = delay {
                cx.background_executor().timer(delay).await;
            }
            if resolve {
                // Watched before it is read, so a change made after the read is reported.
                let asked = path.clone();
                let real = cx
                    .background_spawn(async move { fs::canonicalize(&asked).ok() })
                    .await;
                let watching = this.update(cx, |explorer, cx| {
                    explorer.watches.set_real_path(&path, real, cx)
                });
                match watching {
                    Ok(watched) => watched.await,
                    Err(_) => return,
                }
            }
            let read = path.clone();
            let listing = cx.background_spawn(async move { read_folder(&read) }).await;
            let _ = this.update(cx, |explorer, cx| explorer.set_listing(path, listing, cx));
        });
        self.reads.insert(folder, task);
    }

    /// A folder's entries as read: show them, and ask git about them unless they are unchanged
    /// (a `.gitignore` change asks again for every folder).
    fn set_listing(&mut self, folder: PathBuf, listing: Listing, cx: &mut Context<Self>) {
        self.reads.remove(&folder);
        self.first_reads.finish(&folder);
        if self.listings.get(&folder) == Some(&listing) {
            return;
        }
        self.listings.insert(folder.clone(), listing);
        self.unchecked.insert(folder);
        self.refresh(cx);
    }

    /// Wait `LOADING_DELAY`, then show `folder`'s "Loading…" row if its first read still runs.
    /// Dropping the task (the read ended, the folder closed) cancels it.
    fn loading_timer(&self, folder: PathBuf, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_DELAY).await;
            let _ = this.update(cx, |explorer, cx| explorer.show_loading(&folder, cx));
        })
    }

    fn show_loading(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.first_reads.show_loading(folder) {
            self.rebuild_rows(&root);
            cx.notify();
        }
    }

    /// Ask git off the UI thread which entries of `folder`'s listing it ignores, replacing
    /// (cancelling) a check still running for an older listing.
    fn check_ignored(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(Ok(entries)) = self.listings.get(&folder).filter(|_| self.git_status) else {
            self.ignore_checks.remove(&folder);
            return;
        };
        let (path, entries) = (folder.clone(), entries.clone());
        let task = cx.spawn(async move |this, cx| {
            let asked = path.clone();
            let ignored = cx
                .background_spawn(async move { ignored_names(&asked, &entries) })
                .await;
            let _ = this.update(cx, |explorer, cx| {
                explorer.set_ignored(path, ignored.unwrap_or_default(), cx)
            });
        });
        self.ignore_checks.insert(folder, task);
    }

    /// Git's answer for an open folder: redraw only when it changes what is dimmed.
    fn set_ignored(&mut self, folder: PathBuf, ignored: HashSet<String>, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if !self.listings.contains_key(&folder) {
            return;
        }
        let known = self.ignored.get(&folder);
        if known.map_or(ignored.is_empty(), |known| *known == ignored) {
            return;
        }
        if ignored.is_empty() {
            self.ignored.remove(&folder);
        } else {
            self.ignored.insert(folder, ignored);
        }
        self.rebuild_rows(&root);
        cx.notify();
    }

    /// The rows again from the current state, without starting reads or asking git.
    fn rebuild_rows(&mut self, root: &Path) {
        let rows = self.tree_rows(root);
        self.rows = self.list_rows(rows).into();
    }

    fn tree_rows(&mut self, root: &Path) -> Vec<TreeRow> {
        let listings = &self.listings;
        file_tree::visible_rows(root, self.expanded.of(root), |folder| {
            listings
                .get(folder)
                .and_then(|listing| listing.as_ref().ok())
                .map(Vec::as_slice)
        })
    }

    /// The tree rows with the new-file editor, read errors and "Loading…" rows placed under
    /// their folder.
    fn list_rows(&self, rows: Vec<TreeRow>) -> Vec<ListRow> {
        let new_file_in = match &self.editing {
            Some(NameEdit {
                target: EditTarget::NewFile(folder),
                ..
            }) => Some(folder.clone()),
            _ => None,
        };
        let ignored = file_tree::ignored_rows(&rows, |folder| self.ignored.get(folder));
        let mut list = Vec::with_capacity(rows.len() + 1);
        for (row, ignored) in rows.into_iter().zip(ignored) {
            let depth = row.depth + 1;
            let error = row
                .expanded
                .then(|| self.listings.get(&row.path))
                .flatten()
                .and_then(|listing| listing.as_ref().err().cloned());
            let new_file = row.expanded && new_file_in.as_ref() == Some(&row.path);
            let loading = row.expanded && self.first_reads.is_loading(&row.path);
            list.push(ListRow::Entry { row, ignored });
            if new_file {
                list.push(ListRow::NewFile { depth });
            }
            if loading {
                list.push(ListRow::Loading { depth });
            }
            if let Some(message) = error {
                list.push(ListRow::Error { depth, message });
            }
        }
        list
    }

    fn click(&mut self, row: TreeRow, cx: &mut Context<Self>) {
        if row.kind == EntryKind::Folder
            && let Some(root) = self.root.clone()
        {
            self.expanded.toggle(&root, &row.path);
            self.selected = Some(row.path);
            self.refresh(cx);
            return;
        }
        self.selected = Some(row.path.clone());
        cx.emit(ExplorerEvent::OpenFile(row.path));
        cx.notify();
    }

    fn run_command(
        &mut self,
        command: EntryCommand,
        row: TreeRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = row.path.clone();
        self.selected = Some(path.clone());
        let folder = entry_folder(&path, row.kind).to_path_buf();
        match command {
            EntryCommand::NewFile => self.start_edit(EditTarget::NewFile(folder), window, cx),
            EntryCommand::CdTo => cx.emit(ExplorerEvent::CdTo(folder)),
            EntryCommand::OpenInNewTab => cx.emit(ExplorerEvent::OpenTab(folder, None)),
            EntryCommand::OpenInNewTabWith(agent) => {
                if let Some(agent) = self.agents.get(agent) {
                    cx.emit(ExplorerEvent::OpenTab(folder, Some(agent.clone())));
                }
            }
            EntryCommand::Reveal => cx.reveal_path(&path),
            EntryCommand::Rename => self.start_edit(EditTarget::Rename(path), window, cx),
            EntryCommand::Delete => self.confirm_delete(row, window, cx),
            EntryCommand::CopyPath => copy_text(path.display().to_string(), cx),
            EntryCommand::CopyRelativePath => {
                if let Some(root) = &self.root {
                    copy_text(relative_path(root, &path), cx);
                }
            }
        }
        cx.notify();
    }

    /// Edit a name in the tree: Enter or clicking elsewhere applies it, Escape cancels.
    fn start_edit(&mut self, target: EditTarget, window: &mut Window, cx: &mut Context<Self>) {
        let name = match &target {
            EditTarget::NewFile(folder) => {
                if let Some(root) = self.root.clone() {
                    self.expanded.expand(&root, folder);
                }
                String::new()
            }
            EditTarget::Rename(path) => entry_name(path),
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("File name")
                .default_value(name)
        });
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        let events = cx.subscribe_in(&input, window, |explorer, _, event, window, cx| {
            match event {
                InputEvent::PressEnter { .. } => explorer.commit_edit(window, cx),
                // Switching to another window is not clicking elsewhere: the editor stays (see
                // `left_editor` for coming back).
                InputEvent::Blur if window.is_window_active() => explorer.commit_edit(window, cx),
                _ => {}
            }
        });
        self.editing = Some(NameEdit {
            target,
            input,
            _events: events,
        });
        self.refresh(cx);
    }

    /// Create or rename the entry with the typed name, off the UI thread (the folder may be
    /// on a slow network mount). Never cancelled: a later edit runs beside it.
    fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.editing.take() else {
            return;
        };
        let typed = edit.input.read(cx).value();
        self.end_edit(cx);
        let name = match validate_name(&typed) {
            Ok(name) => name.to_owned(),
            // Leaving a new file's name empty cancels it.
            Err(file_tree::NameError::Empty) => return,
            Err(err) => {
                window.push_notification(Notification::error(err.to_string()), cx);
                return;
            }
        };
        let target = edit.target;
        cx.spawn_in(window, async move |this, cx| {
            let (renamed, result) = cx
                .background_spawn(async move {
                    match target {
                        EditTarget::NewFile(folder) => (None, create_file(&folder, &name)),
                        EditTarget::Rename(path) => {
                            let from = GoneEntry::resolve(path);
                            match RenamedEntry::rename(from, |path| rename_entry(path, &name)) {
                                Ok(Some(entry)) => {
                                    let to = entry.path().to_path_buf();
                                    (Some(entry), Ok(Some(to)))
                                }
                                Ok(None) => (None, Ok(None)),
                                Err(message) => (None, Err(message)),
                            }
                        }
                    }
                })
                .await;
            let _ = this.update_in(cx, |explorer, window, cx| match result {
                Ok(Some(path)) => {
                    if let Some(entry) = renamed {
                        explorer.expanded.rename(entry.old_path(), &path);
                        cx.emit(ExplorerEvent::Renamed(entry));
                    }
                    if let Some(folder) = path.parent() {
                        explorer.read_listing(folder.to_path_buf(), cx);
                    }
                    explorer.selected = Some(path);
                    explorer.refresh(cx);
                }
                Ok(None) => {}
                Err(message) => window.push_notification(Notification::error(message), cx),
            });
        })
        .detach();
    }

    /// Whether the name editor lost the keyboard in the active window. A click elsewhere that also
    /// brings the window back moves it before a frame is drawn, and the editor gets no Blur.
    fn left_editor(&self, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && self.editing.as_ref().is_some_and(|edit| {
                let focus = edit.input.read(cx).focus_handle(cx);
                !focus.is_focused(window)
            })
    }

    fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            self.end_edit(cx);
        }
    }

    fn end_edit(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
        cx.emit(ExplorerEvent::EditEnded);
    }

    fn confirm_delete(&mut self, row: TreeRow, window: &mut Window, cx: &mut Context<Self>) {
        let name = entry_name(&row.path);
        let path = row.path;
        let description = match row.kind {
            EntryKind::Folder => {
                "The folder and everything in it go to the trash, where they can be restored."
            }
            EntryKind::File => "The file goes to the trash, where it can be restored.",
        };
        let kind = row.kind;
        let explorer = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let explorer = explorer.clone();
            let path = path.clone();
            alert
                .title(format!("Move \"{name}\" to the trash?"))
                .description(description)
                .ok_text("Move to Trash")
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let path = path.clone();
                    close_confirmation(window, cx);
                    let _ =
                        explorer.update(cx, |explorer, cx| explorer.trash(path, kind, window, cx));
                    false
                })
        });
    }

    /// Move `path` to the system trash off the UI thread. Where that fails (no trash on a
    /// network mount or a WSL path) and the entry is still there, ask to delete it for good.
    fn trash(
        &mut self,
        path: PathBuf,
        kind: EntryKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let (entry, result) = cx
                .background_spawn(async move {
                    let entry = GoneEntry::resolve(path);
                    let result = move_to_trash(&entry.path);
                    (entry, result)
                })
                .await;
            let _ = this.update_in(cx, |explorer, window, cx| match result {
                Ok(()) => explorer.removed(entry, cx),
                Err(TrashFailure { reason, gone: true }) => {
                    window.push_notification(
                        Notification::error(format!("Couldn't move to the trash: {reason}")),
                        cx,
                    );
                    explorer.removed(entry, cx);
                }
                Err(TrashFailure { reason, .. }) => {
                    explorer.confirm_permanent_delete(entry.path, kind, reason, window, cx);
                }
            });
        })
        .detach();
    }

    /// Ask to delete `path` for good after moving it to the trash failed for `reason`.
    fn confirm_permanent_delete(
        &mut self,
        path: PathBuf,
        kind: EntryKind,
        reason: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = entry_name(&path);
        let lost = match kind {
            EntryKind::Folder => {
                "The folder and everything in it are deleted permanently, not moved to the trash."
            }
            EntryKind::File => "The file is deleted permanently, not moved to the trash.",
        };
        let description = format!("{reason}. Delete it instead? {lost}");
        let explorer = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let explorer = explorer.clone();
            let path = path.clone();
            alert
                .title(format!("Couldn't move \"{name}\" to the trash"))
                .description(description.clone())
                .ok_text("Delete permanently")
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let path = path.clone();
                    close_confirmation(window, cx);
                    let _ = explorer.update(cx, |explorer, cx| explorer.delete(path, window, cx));
                    false
                })
        });
    }

    /// Delete `path` for good off the UI thread (a large folder takes seconds), then show the
    /// folder that held it as it is.
    fn delete(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let (entry, result) = cx
                .background_spawn(async move {
                    let entry = GoneEntry::resolve(path);
                    let result = remove_entry(&entry.path);
                    (entry, result)
                })
                .await;
            let _ = this.update_in(cx, |explorer, window, cx| match result {
                Ok(()) => explorer.removed(entry, cx),
                Err(err) => {
                    window.push_notification(
                        Notification::error(format!("Couldn't delete: {}", describe(&err))),
                        cx,
                    );
                    // A folder may be partly deleted.
                    explorer.show_without(&entry.path, cx);
                }
            });
        })
        .detach();
    }

    /// `entry` is gone: update the tree and tell the workspace.
    fn removed(&mut self, entry: GoneEntry, cx: &mut Context<Self>) {
        self.show_without(&entry.path, cx);
        cx.emit(ExplorerEvent::Deleted(entry));
    }

    /// Show the folder that held `path` as it is now that `path` was removed (or failed to be).
    fn show_without(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(folder) = path.parent()
            && self.listings.contains_key(folder)
        {
            self.read_listing(folder.to_path_buf(), cx);
        }
        if self.selected.as_deref() == Some(path) {
            self.selected = None;
        }
        self.refresh(cx);
    }

    fn entry_menu(
        &self,
        row: TreeRow,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static + use<>
    {
        let explorer = cx.entity().downgrade();
        let agents = self.agents.clone();
        let cd = self.cd;
        move |menu, window, cx| {
            OpenMenu::track(&explorer, |explorer| &mut explorer.menu, cx);
            let item = |label: &'static str, command: EntryCommand, enabled: bool| {
                command_item(&explorer, &row, label.into(), command, enabled)
            };
            let (submenu_explorer, submenu_row) = (explorer.clone(), row.clone());
            let agents = agents.clone();
            menu.min_w(px(crate::ui_dimensions::MENU_WIDTH))
                .item(item("New file", EntryCommand::NewFile, true))
                .separator()
                .item(item(
                    "cd to directory",
                    EntryCommand::CdTo,
                    cd == CdAvailability::Available,
                ))
                .item(item("Open in new tab", EntryCommand::OpenInNewTab, true))
                .submenu("Open in new tab with", window, cx, move |menu, _, _| {
                    agents
                        .iter()
                        .enumerate()
                        .fold(menu, |menu, (index, agent)| {
                            let installed = agent.program.is_some();
                            let label = agent.display_label();
                            menu.item(
                                command_item(
                                    &submenu_explorer,
                                    &submenu_row,
                                    label.into(),
                                    EntryCommand::OpenInNewTabWith(index),
                                    installed,
                                )
                                .icon(sidebar::launcher_icon(agent.icon)),
                            )
                        })
                })
                .item(item("Reveal in file manager", EntryCommand::Reveal, true))
                .item(item("Rename", EntryCommand::Rename, row.depth != 0))
                .item(item("Delete", EntryCommand::Delete, row.depth != 0))
                .separator()
                .item(item("Copy path", EntryCommand::CopyPath, true))
                .item(item(
                    "Copy relative path",
                    EntryCommand::CopyRelativePath,
                    true,
                ))
        }
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        match &self.rows[index] {
            ListRow::Error { depth, message } => note_row(*depth, cx)
                .child(format!("Can't read: {message}"))
                .into_any_element(),
            ListRow::Loading { depth } => note_row(*depth, cx)
                .italic()
                .child("Loading…")
                .into_any_element(),
            ListRow::NewFile { depth } => self
                .row_shell(*depth, cx)
                .child(div().w(px(INDENT)).flex_none())
                .child(Icon::new(IconName::File).small().text_color(muted))
                .children(self.name_editor(cx))
                .into_any_element(),
            ListRow::Entry { row, ignored } => self.render_entry(index, row, *ignored, cx),
        }
    }

    fn render_entry(
        &self,
        index: usize,
        row: &TreeRow,
        ignored: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let clicked = row.clone();
        let selected = self.selected.as_ref() == Some(&row.path);
        let renaming = matches!(
            &self.editing,
            Some(NameEdit { target: EditTarget::Rename(target), .. }) if *target == row.path
        );
        let hovered = sidebar::hover_background(cx);
        let change_color = (!ignored)
            .then(|| self.changes.get(&row.path))
            .flatten()
            .map(|&change| sidebar::change_mark(change, cx).1);
        let menu = self.entry_menu(row.clone(), cx);
        let chevron = entry_chevron(row, cx);
        let theme = cx.theme();
        let selected_background =
            crate::window_background::panel_background(theme.sidebar_accent, cx);
        self.row_shell(row.depth, cx)
            .id(("explorer-row", index))
            .debug_selector(move || format!("explorer-row-{index}"))
            .when(selected, |row| row.bg(selected_background))
            .when(!selected, |row| row.hover(|style| style.bg(hovered)))
            // Git-ignored entries are dimmed like the icons; changed ones take the color of
            // their change, and folders holding one the color of a change.
            .when(ignored, |row| row.text_color(theme.muted_foreground))
            .when_some(change_color, |row, color| row.text_color(color))
            .on_click(cx.listener(move |explorer, _, _, cx| explorer.click(clicked.clone(), cx)))
            .child(chevron)
            .child(entry_icon(row, cx))
            .map(|line| {
                if renaming {
                    line.children(self.name_editor(cx))
                } else {
                    line.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(row.name.clone()),
                    )
                }
            })
            .context_menu(menu)
            .into_any_element()
    }

    fn row_shell(&self, depth: usize, cx: &App) -> gpui_kit::Div {
        div()
            .bg(crate::window_background::panel_background(
                cx.theme().sidebar,
                cx,
            ))
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex()
            .items_center()
            .gap_1p5()
            .pl(row_indent(depth))
            .pr_2()
            .text_sm()
            .text_color(cx.theme().sidebar_foreground)
    }

    fn name_editor(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let edit = self.editing.as_ref()?;
        let editor = div()
            .flex_1()
            .min_w_0()
            // Keep clicks inside the editor from reaching the row.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|explorer, _: &Escape, _, cx| explorer.cancel_edit(cx)))
            .child(Input::new(&edit.input).xsmall());
        Some(editor.into_any_element())
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .debug_selector(|| "explorer-header".into())
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(crate::ui_dimensions::HEADER_HEIGHT))
            .bg(crate::window_background::panel_background(
                theme.sidebar,
                cx,
            ))
            .pl_2()
            .pr_1()
            .child(
                div()
                    .id("explorer-files-view")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(26.))
                    .rounded_md()
                    .bg(theme.sidebar_accent)
                    .child(Icon::empty().path(FILES_ICON).small()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.parent_button(cx))
                    .child(
                        Button::new("close-explorer")
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .tooltip("Close explorer")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ExplorerEvent::Close))),
                    ),
            )
    }

    /// "Parent folder (cd ..)": types `cd` to the folder above the tree's in a shell tab, and
    /// the tree follows the shell there. Disabled at a filesystem or drive root, and in other
    /// tabs, whose tree always shows the session's folder.
    fn parent_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let parent = self
            .root
            .as_deref()
            .and_then(parent_folder)
            .map(Path::to_path_buf)
            .filter(|_| self.cd == CdAvailability::Available);
        Button::new("explorer-parent")
            .icon(Icon::empty().path(FOLDER_UP_ICON))
            .ghost()
            .xsmall()
            .disabled(parent.is_none())
            .tooltip("Parent folder (cd ..)")
            .on_click(cx.listener(move |_, _, _, cx| {
                if let Some(parent) = parent.clone() {
                    cx.emit(ExplorerEvent::CdTo(parent));
                }
            }))
    }
}

impl Render for FileExplorer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        if self.left_editor(window, cx) {
            cx.defer_in(window, |explorer, window, cx| {
                if explorer.left_editor(window, cx) {
                    explorer.commit_edit(window, cx);
                }
            });
        }
        let theme = cx.theme();
        let (background, border, muted) = (
            crate::window_background::panel_background(theme.sidebar, cx),
            theme.sidebar_border,
            theme.muted_foreground,
        );
        let body = if self.root.is_none() {
            div()
                .p_3()
                .bg(background)
                .flex_1()
                .text_sm()
                .text_color(muted)
                .child("No folder")
                .into_any_element()
        } else {
            uniform_list(
                "explorer-rows",
                self.rows.len(),
                cx.processor(|explorer, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|index| explorer.render_row(index, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .debug_selector(|| "explorer-rows".into())
            .h(px(self.rows.len() as f32 * ROW_HEIGHT))
            .flex_shrink_1()
            .into_any_element()
        };
        div()
            .id("file-explorer")
            .debug_selector(|| "file-explorer".into())
            .flex()
            .flex_col()
            .size_full()
            .border_r_1()
            .border_color(border)
            .child(self.render_header(cx))
            .child(body)
            // Paint vacant space separately so row opacity never stacks over a panel fill.
            .child(div().flex_1().bg(background))
    }
}

/// A context menu entry running `command` on the entry at `path`.
fn command_item(
    explorer: &WeakEntity<FileExplorer>,
    row: &TreeRow,
    label: SharedString,
    command: EntryCommand,
    enabled: bool,
) -> PopupMenuItem {
    let (explorer, row) = (explorer.clone(), row.clone());
    PopupMenuItem::new(label)
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            let _ = explorer.update(cx, |explorer, cx| {
                explorer.run_command(command, row.clone(), window, cx)
            });
        })
}

/// The icon for a row: an open or closed folder, or the file's kind.
fn entry_icon(row: &TreeRow, cx: &App) -> Icon {
    let muted = cx.theme().muted_foreground;
    let icon = if row.kind == EntryKind::Folder {
        Icon::new(if row.expanded {
            IconName::FolderOpen
        } else {
            IconName::Folder
        })
    } else {
        match file_tree::file_kind(&row.name) {
            FileKind::Markdown => Icon::empty().path(MARKDOWN_ICON),
            FileKind::Image => Icon::empty().path(FILE_IMAGE_ICON),
            FileKind::Code => Icon::empty().path(FILE_CODE_ICON),
            FileKind::Data => Icon::empty().path(FILE_DATA_ICON),
            FileKind::Archive => Icon::empty().path(FILE_ARCHIVE_ICON),
            FileKind::Text => Icon::new(IconName::FileText),
            FileKind::Other => Icon::new(IconName::File),
        }
    };
    icon.small().text_color(muted)
}

/// A folder's entries, sorted. Symlinks to folders count as folders; an entry whose type
/// can't be read counts as a file.
fn read_folder(folder: &Path) -> Listing {
    let entries = fs::read_dir(folder).map_err(|err| describe(&err))?;
    let mut listing: Vec<DirEntry> = entries
        .filter_map(Result::ok)
        .map(|entry| {
            let is_dir = match entry.file_type() {
                Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
                Ok(kind) => kind.is_dir(),
                Err(_) => false,
            };
            let kind = if is_dir {
                EntryKind::Folder
            } else {
                EntryKind::File
            };
            DirEntry::new(entry.file_name().to_string_lossy(), kind)
        })
        .collect();
    file_tree::sort_entries(&mut listing);
    Ok(listing)
}

fn describe(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        io::ErrorKind::NotFound => "not found".to_string(),
        _ => err.to_string(),
    }
}

/// Rename `path` to `name` in its folder, never replacing an existing entry (only itself, for
/// a change of case on a case-insensitive file system). Returns the new path, or `None` when
/// the name did not change.
fn rename_entry(path: &Path, name: &str) -> Result<Option<PathBuf>, String> {
    let target = path.with_file_name(name);
    if target == path {
        return Ok(None);
    }
    let renamed = if same_entry(path, &target) {
        fs::rename(path, &target)
    } else {
        rename_no_replace(path, &target)
    };
    renamed.map_err(|err| match err.kind() {
        io::ErrorKind::AlreadyExists => format!("\"{name}\" already exists"),
        _ => format!("Couldn't rename: {err}"),
    })?;
    Ok(Some(target))
}

/// Create an empty file `name` in `folder`, never replacing an existing one.
fn create_file(folder: &Path, name: &str) -> Result<Option<PathBuf>, String> {
    let path = folder.join(name);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|err| match err.kind() {
            io::ErrorKind::AlreadyExists => format!("\"{name}\" already exists"),
            _ => format!("Couldn't create \"{name}\": {err}"),
        })?;
    Ok(Some(path))
}

/// Rename `from` to `to`, failing with `AlreadyExists` instead of replacing an entry at `to`.
/// On Linux the kernel checks and renames in one step, so an entry created meanwhile is never
/// replaced; elsewhere (and on file systems without that rename) a check comes first.
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let c_path = |path: &Path| {
            CString::new(path.as_os_str().as_bytes())
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))
        };
        let (c_from, c_to) = (c_path(from)?, c_path(to)?);
        // SAFETY: both pointers are NUL-terminated strings that outlive the call.
        let result = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                c_from.as_ptr(),
                libc::AT_FDCWD,
                c_to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if result == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if !matches!(err.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) {
            return Err(err);
        }
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// Why moving an entry to the trash failed, and whether the entry is gone anyway.
struct TrashFailure {
    reason: String,
    gone: bool,
}

/// Move `path` to the system trash (Recycle Bin, freedesktop trash); a link goes, not its
/// target.
fn move_to_trash(path: &Path) -> Result<(), TrashFailure> {
    trash::delete(path).map_err(|err| TrashFailure {
        reason: trash_reason(&err),
        gone: matches!(
            fs::symlink_metadata(path),
            Err(err) if err.kind() == io::ErrorKind::NotFound
        ),
    })
}

/// `err` in words (the crate's own text is its debug output).
fn trash_reason(err: &trash::Error) -> String {
    match err {
        trash::Error::Unknown { description } | trash::Error::Os { description, .. } => {
            description.clone()
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        trash::Error::FileSystem { source, .. } => describe(source),
        trash::Error::TargetedRoot => "a root folder can't be moved to the trash".to_owned(),
        other => format!("{other:?}"),
    }
}

/// Close a confirmation from its own `on_ok` (which then returns false), giving the keyboard back
/// at once. Closed by the alert itself, it does so only after its exit animation, which would
/// take the keyboard back from the terminal once a quick deletion has closed the viewer.
fn close_confirmation(window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
}

/// Remove `path`: a folder with its contents, a symlink itself (not its target).
fn remove_entry(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        // Windows removes a link to a folder (a junction too) as a folder.
        #[cfg(windows)]
        Ok(meta) if std::os::windows::fs::FileTypeExt::is_symlink_dir(&meta.file_type()) => {
            fs::remove_dir(path)
        }
        Ok(_) => fs::remove_file(path),
        Err(err) => Err(err),
    }
}

/// Whether `a` and `b` name the same entry, as names differing only in case do on a
/// case-insensitive file system.
fn same_entry(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
    }
}

fn copy_text(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

/// A muted line of text in place of a folder's entries, at their indent.
fn note_row(depth: usize, cx: &App) -> gpui_kit::Div {
    let theme = cx.theme();
    div()
        .h(px(ROW_HEIGHT))
        .bg(crate::window_background::panel_background(
            theme.sidebar,
            cx,
        ))
        .flex()
        .items_center()
        .pl(row_indent(depth) + px(INDENT + 4.))
        .text_xs()
        .text_color(theme.muted_foreground)
}

/// `folder`'s path under `root`, both with links resolved; `None` when it isn't under it or
/// either can't be resolved.
fn real_relative_path(folder: &Path, root: &Path) -> Option<PathBuf> {
    let real_folder = fs::canonicalize(folder).ok()?;
    let real_root = fs::canonicalize(root).ok()?;
    real_folder
        .strip_prefix(&real_root)
        .ok()
        .map(Path::to_path_buf)
}

fn row_indent(depth: usize) -> gpui_kit::Pixels {
    px(ROW_LEFT_PADDING + depth as f32 * INDENT)
}

fn entry_chevron(row: &TreeRow, cx: &App) -> AnyElement {
    if row.kind == EntryKind::Folder {
        let icon = if row.expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        return Icon::new(icon)
            .small()
            .text_color(cx.theme().muted_foreground)
            .into_any_element();
    }
    div().w(px(INDENT)).flex_none().into_any_element()
}

/// The changed files under `root` and the folders holding them, by their path under `root`
/// as the tree names them (git names them under the repository's real path, links resolved).
/// Empty outside a repository or when git fails.
fn changed_marks(root: &Path) -> HashMap<PathBuf, FileChange> {
    let Some(changes) = changed_files(root) else {
        return HashMap::new();
    };
    // Git prints long names without Windows' verbatim prefix, which `canonicalize` adds:
    // a root named by its 8.3 short name (`RUNNER~1`) only matches once both are dropped.
    let real_root = fs::canonicalize(root)
        .map(|real| without_verbatim_prefix(&real, cfg!(windows)))
        .unwrap_or_else(|_| root.to_path_buf());
    changes
        .marks()
        .into_iter()
        .filter_map(|(path, change)| {
            let path = match path.strip_prefix(root) {
                Ok(_) => path,
                Err(_) => root.join(path.strip_prefix(&real_root).ok()?),
            };
            (path != root).then_some((path, change))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::DataChange;

    use gpui_kit::{Focusable, VisualTestContext};

    /// An explorer in a window of its own (no root yet).
    fn open_explorer(
        cx: &mut gpui_kit::TestAppContext,
    ) -> (Entity<FileExplorer>, VisualTestContext) {
        use gpui_kit::component::Root;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::settings_file::init_in_memory(cx);
        });
        let mut explorer = None;
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| FileExplorer::new(Vec::new(), window, cx));
            explorer = Some(view.clone());
            Root::new(view, window, cx)
        });
        (
            explorer.unwrap(),
            VisualTestContext::from_window(window.into(), cx),
        )
    }

    /// A new empty temp folder named after `name`.
    fn temp_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "agentws-explorer-{name}-{}-{}",
            std::process::id(),
            agent_status::now_micros()
        ));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// The rows as text: entry names, `Loading…`, `<new file>` or `<error>`.
    fn rows(explorer: &Entity<FileExplorer>, cx: &mut VisualTestContext) -> Vec<String> {
        explorer.read_with(cx, |explorer, _| {
            let text = |row: &ListRow| match row {
                ListRow::Entry { row, .. } => row.name.clone(),
                ListRow::NewFile { .. } => "<new file>".into(),
                ListRow::Error { .. } => "<error>".into(),
                ListRow::Loading { .. } => "Loading…".into(),
            };
            explorer.rows.iter().map(text).collect()
        })
    }

    const HELD_READ: Duration = Duration::from_secs(2);

    /// Show `root` with folder reads held back `HELD_READ`.
    fn show_held(explorer: &Entity<FileExplorer>, root: &Path, cx: &mut VisualTestContext) {
        explorer.update(cx, |explorer, cx| {
            explorer.read_delay = Some(HELD_READ);
            explorer.set_root(Some(root.to_path_buf()), CdAvailability::Unavailable, cx);
        });
    }

    fn advance(cx: &mut VisualTestContext, by: Duration) {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_slow_first_read_shows_loading_until_its_entries_come(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("loading");
        fs::write(folder.join("a.txt"), "a").unwrap();
        let name = entry_name(&folder);
        let (explorer, mut cx) = open_explorer(cx);
        show_held(&explorer, &folder, &mut cx);
        cx.run_until_parked();
        assert_eq!(
            rows(&explorer, &mut cx),
            std::slice::from_ref(&name),
            "no row before the delay"
        );
        advance(&mut cx, LOADING_DELAY);
        assert_eq!(rows(&explorer, &mut cx), [name.clone(), "Loading…".into()]);
        advance(&mut cx, HELD_READ);
        assert_eq!(rows(&explorer, &mut cx), [name.clone(), "a.txt".into()]);
        explorer.read_with(&cx, |explorer, _| {
            assert!(!explorer.first_reads.is_pending(&folder))
        });

        // A folder read again keeps showing what it held.
        explorer.update(&mut cx, |explorer, cx| {
            explorer.reread([folder.clone()].into(), &[], cx)
        });
        advance(&mut cx, LOADING_DELAY);
        assert_eq!(rows(&explorer, &mut cx), [name, "a.txt".into()]);
        let _ = fs::remove_dir_all(&folder);
    }

    #[gpui::test]
    fn changes_the_watcher_lost_are_read_again(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("lost");
        let (explorer, mut cx) = open_explorer(cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx)
        });
        cx.run_until_parked();
        fs::write(folder.join("new.txt"), "").unwrap();
        explorer.update_in(&mut cx, |explorer, window, cx| {
            explorer.on_changes_lost(window, cx)
        });
        cx.run_until_parked();
        assert_eq!(
            rows(&explorer, &mut cx),
            [entry_name(&folder), "new.txt".into()]
        );
        let _ = fs::remove_dir_all(&folder);
    }

    #[gpui::test]
    fn a_fast_first_read_never_shows_loading(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("fast");
        fs::write(folder.join("a.txt"), "a").unwrap();
        let (explorer, mut cx) = open_explorer(cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx)
        });
        cx.run_until_parked();
        let notified = Rc::new(std::cell::Cell::new(0));
        let counter = notified.clone();
        cx.update(|_, cx| {
            cx.observe(&explorer, move |_, _| counter.set(counter.get() + 1))
                .detach()
        });
        advance(&mut cx, LOADING_DELAY * 2);
        assert_eq!(
            rows(&explorer, &mut cx),
            [entry_name(&folder), "a.txt".into()]
        );
        assert_eq!(notified.get(), 0, "the dropped timer redraws nothing");
        let _ = fs::remove_dir_all(&folder);
    }

    #[gpui::test]
    fn collapsing_a_loading_folder_or_changing_root_drops_its_row(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let folder = temp_folder("collapse");
        let sub = folder.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let (explorer, mut cx) = open_explorer(cx);
        show_held(&explorer, &folder, &mut cx);
        advance(&mut cx, HELD_READ);
        let sub_row = TreeRow {
            path: sub.clone(),
            name: "sub".into(),
            depth: 1,
            kind: EntryKind::Folder,
            expanded: false,
        };
        let click = |cx: &mut VisualTestContext| {
            explorer.update(cx, |explorer, cx| explorer.click(sub_row.clone(), cx))
        };
        click(&mut cx);
        advance(&mut cx, LOADING_DELAY);
        let name = entry_name(&folder);
        assert_eq!(
            rows(&explorer, &mut cx),
            [name.clone(), "sub".into(), "Loading…".into()]
        );
        click(&mut cx);
        assert_eq!(rows(&explorer, &mut cx), [name.clone(), "sub".into()]);
        explorer.read_with(&cx, |explorer, _| {
            assert!(!explorer.first_reads.is_pending(&sub))
        });

        // Another root drops the pending first read of the one before.
        click(&mut cx);
        let other = temp_folder("collapse-other");
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(other.clone()), CdAvailability::Unavailable, cx)
        });
        explorer.read_with(&cx, |explorer, _| {
            assert!(!explorer.first_reads.is_pending(&sub))
        });
        advance(&mut cx, HELD_READ);
        assert_eq!(rows(&explorer, &mut cx), [entry_name(&other)]);
        let _ = fs::remove_dir_all(&folder);
        let _ = fs::remove_dir_all(&other);
    }

    #[gpui::test]
    fn the_name_editor_keeps_the_keyboard_while_its_folder_loads(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let folder = temp_folder("loading-focus");
        let sub = folder.join("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("a.txt"), "a").unwrap();
        let (explorer, mut cx) = open_explorer(cx);
        show_held(&explorer, &folder, &mut cx);
        advance(&mut cx, HELD_READ);
        cx.update(|window, cx| {
            explorer.update(cx, |explorer, cx| {
                explorer.start_edit(EditTarget::NewFile(sub.clone()), window, cx)
            })
        });
        let editor_focused = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                let input = explorer.read(cx).editing.as_ref().unwrap().input.clone();
                input.read(cx).focus_handle(cx).is_focused(window)
            })
        };
        assert!(editor_focused(&mut cx));
        advance(&mut cx, LOADING_DELAY);
        let name = entry_name(&folder);
        assert_eq!(
            rows(&explorer, &mut cx),
            [
                name.clone(),
                "sub".into(),
                "<new file>".into(),
                "Loading…".into()
            ]
        );
        assert!(
            editor_focused(&mut cx),
            "the Loading… row leaves the keyboard"
        );
        advance(&mut cx, HELD_READ);
        assert_eq!(
            rows(&explorer, &mut cx),
            [name, "sub".into(), "<new file>".into(), "a.txt".into()]
        );
        assert!(editor_focused(&mut cx), "the entries replacing it too");
        let _ = fs::remove_dir_all(&folder);
    }

    /// The folders `RevealOutside` reported.
    fn outside_reveals(
        explorer: &Entity<FileExplorer>,
        cx: &mut VisualTestContext,
    ) -> Rc<std::cell::RefCell<Vec<PathBuf>>> {
        let outside = Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = outside.clone();
        cx.update(|_, cx| {
            cx.subscribe(explorer, move |_, event: &ExplorerEvent, _| {
                if let ExplorerEvent::RevealOutside(folder) = event {
                    seen.borrow_mut().push(folder.clone());
                }
            })
            .detach()
        });
        outside
    }

    #[gpui::test]
    fn reveal_resolves_paths_off_the_ui_thread(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("reveal");
        let deep = folder.join("a").join("b");
        fs::create_dir_all(&deep).unwrap();
        let outside_folder = temp_folder("reveal-outside");
        let (explorer, mut cx) = open_explorer(cx);
        let outside = outside_reveals(&explorer, &mut cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx);
            // Through `..`, which only the real paths resolve.
            explorer.reveal(deep.join("..").join("b"), cx);
            assert_eq!(explorer.selected, None, "applied once the paths are known");
        });
        cx.run_until_parked();
        let (_, expanded) = explorer.read_with(&cx, |explorer, _| explorer.expanded_for_test());
        assert!(expanded.contains(&deep), "{expanded:?}");
        explorer.read_with(&cx, |explorer, _| {
            assert_eq!(explorer.selected.as_ref(), Some(&deep))
        });

        explorer.update(&mut cx, |explorer, cx| {
            explorer.reveal(outside_folder.clone(), cx)
        });
        cx.run_until_parked();
        assert_eq!(*outside.borrow(), std::slice::from_ref(&outside_folder));
        let _ = fs::remove_dir_all(&folder);
        let _ = fs::remove_dir_all(&outside_folder);
    }

    #[gpui::test]
    fn a_reveal_is_dropped_when_the_root_changes(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("reveal-stale");
        let sub = folder.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let other = temp_folder("reveal-stale-other");
        let (explorer, mut cx) = open_explorer(cx);
        let outside = outside_reveals(&explorer, &mut cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx);
            explorer.reveal(sub.clone(), cx);
            explorer.set_root(Some(other.clone()), CdAvailability::Unavailable, cx);
        });
        cx.run_until_parked();
        explorer.read_with(&cx, |explorer, _| {
            assert_eq!(explorer.selected, None);
            assert!(explorer.reveal.is_none());
        });
        assert!(
            outside.borrow().is_empty(),
            "no message for a dropped reveal"
        );
        // Back on the first root, the folder was never expanded.
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx)
        });
        cx.run_until_parked();
        let (_, expanded) = explorer.read_with(&cx, |explorer, _| explorer.expanded_for_test());
        assert!(!expanded.contains(&sub), "{expanded:?}");
        let _ = fs::remove_dir_all(&folder);
        let _ = fs::remove_dir_all(&other);
    }

    #[gpui::test]
    fn new_and_renamed_files_are_made_off_the_ui_thread(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("edit");
        fs::write(folder.join("a.txt"), "a").unwrap();
        let (explorer, mut cx) = open_explorer(cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx)
        });
        cx.run_until_parked();
        let edit = |cx: &mut gpui_kit::VisualTestContext, target: EditTarget, name: &str| {
            cx.update(|window, cx| {
                explorer.update(cx, |explorer, cx| {
                    explorer.start_edit(target, window, cx);
                    let input = explorer.editing.as_ref().unwrap().input.clone();
                    input.update(cx, |input, cx| input.set_value(name.to_owned(), window, cx));
                    explorer.commit_edit(window, cx);
                })
            });
            cx.run_until_parked();
        };
        let selected = |cx: &mut gpui_kit::VisualTestContext| {
            explorer.read_with(cx, |explorer, _| explorer.selected.clone())
        };

        edit(&mut cx, EditTarget::Rename(folder.join("a.txt")), "b.txt");
        assert!(!folder.join("a.txt").exists());
        assert_eq!(fs::read_to_string(folder.join("b.txt")).unwrap(), "a");
        assert_eq!(selected(&mut cx), Some(folder.join("b.txt")));

        edit(&mut cx, EditTarget::NewFile(folder.clone()), "c.txt");
        assert!(folder.join("c.txt").is_file());
        assert_eq!(selected(&mut cx), Some(folder.join("c.txt")));

        // An existing name is refused, and nothing is replaced.
        edit(&mut cx, EditTarget::Rename(folder.join("b.txt")), "c.txt");
        assert_eq!(fs::read_to_string(folder.join("b.txt")).unwrap(), "a");
        let _ = fs::remove_dir_all(&folder);
    }

    #[gpui::test]
    fn switching_windows_keeps_the_name_being_typed(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("edit-switch");
        fs::write(folder.join("a.txt"), "a").unwrap();
        let (explorer, mut cx) = open_explorer(cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx)
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        };
        cx.update(|window, cx| {
            window.activate_window();
            explorer.update(cx, |explorer, cx| {
                explorer.rename_for_test(folder.join("a.txt"), window, cx)
            })
        });
        draw(&mut cx);
        cx.simulate_input("half");
        draw(&mut cx);
        cx.deactivate_window();
        draw(&mut cx);
        assert!(folder.join("a.txt").exists(), "not renamed");
        cx.update(|window, _| window.activate_window());
        draw(&mut cx);
        let typed = cx.update(|window, cx| explorer.read(cx).typed_name_for_test(window, cx));
        assert_eq!(typed.as_deref(), Some("half"));

        // Clicking elsewhere in the window still applies it.
        cx.update(|window, cx| window.blur(cx));
        draw(&mut cx);
        assert!(folder.join("half").exists());
        let _ = fs::remove_dir_all(&folder);
    }

    #[gpui::test]
    fn coming_back_with_a_click_elsewhere_applies_the_name(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("edit-return");
        fs::write(folder.join("a.txt"), "a").unwrap();
        let (explorer, mut cx) = open_explorer(cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx)
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        };
        cx.update(|window, cx| {
            window.activate_window();
            explorer.update(cx, |explorer, cx| {
                explorer.rename_for_test(folder.join("a.txt"), window, cx)
            })
        });
        draw(&mut cx);
        cx.simulate_input("typed");
        draw(&mut cx);
        cx.deactivate_window();
        draw(&mut cx);
        // The click that activates the window moves the keyboard before a frame is drawn.
        cx.update(|window, cx| {
            window.activate_window();
            window.blur(cx);
        });
        draw(&mut cx);
        assert!(explorer.read_with(&cx, |explorer, _| explorer.editing.is_none()));
        assert!(folder.join("typed").exists());
        let _ = fs::remove_dir_all(&folder);
    }

    /// How many times the explorer was told to redraw while `change` ran, with what it started.
    fn redraws(
        explorer: &Entity<FileExplorer>,
        cx: &mut VisualTestContext,
        change: impl FnOnce(&mut FileExplorer, &mut Window, &mut Context<FileExplorer>),
    ) -> usize {
        use std::cell::Cell;

        let count = Rc::new(Cell::new(0));
        let counted = count.clone();
        let _subscription =
            cx.update(|_, cx| cx.observe(explorer, move |_, _| counted.set(counted.get() + 1)));
        cx.update(|window, cx| {
            explorer.update(cx, |explorer, cx| change(explorer, window, cx));
        });
        cx.run_until_parked();
        // Past the pause before `git status`.
        advance(cx, CHANGES_PAUSE);
        count.get()
    }

    /// A build or an agent rewriting files in an open folder changes no row: git is asked
    /// again, but the window is not redrawn.
    #[gpui::test]
    fn a_rewritten_file_redraws_nothing(cx: &mut gpui_kit::TestAppContext) {
        let folder = temp_folder("rewrite");
        let file = folder.join("a.txt");
        fs::write(&file, "a").unwrap();
        fs::create_dir(folder.join("sub")).unwrap();
        let (explorer, mut cx) = open_explorer(cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx)
        });
        advance(&mut cx, CHANGES_PAUSE);
        let runs = |cx: &VisualTestContext| explorer.read_with(cx, |e, _| e.status_runs);
        let ran = runs(&cx);
        let reread = |explorer: &mut FileExplorer, cx: &mut Context<FileExplorer>| {
            explorer.reread(
                HashSet::from([folder.clone()]),
                std::slice::from_ref(&file),
                cx,
            );
        };

        fs::write(&file, "changed").unwrap();
        let rewritten = redraws(&explorer, &mut cx, |explorer, _, cx| reread(explorer, cx));
        assert_eq!(rewritten, 0, "the same entries");
        assert_eq!(runs(&cx), ran + 1, "git may report the file as changed");

        fs::write(folder.join("b.txt"), "b").unwrap();
        let added = redraws(&explorer, &mut cx, |explorer, _, cx| reread(explorer, cx));
        assert!(added > 0, "a new file");
        assert!(rows(&explorer, &mut cx).contains(&"b.txt".to_owned()));

        // What else is drawn changes without the rows: those callers still redraw.
        let name = folder.join("a.txt");
        let edited = redraws(&explorer, &mut cx, |explorer, window, cx| {
            explorer.start_edit(EditTarget::Rename(name), window, cx);
        });
        assert!(edited > 0, "the name editor");
        let cancelled = redraws(&explorer, &mut cx, |explorer, _, cx| {
            explorer.cancel_edit(cx)
        });
        assert!(cancelled > 0, "the name editor closing");
        let revealed = redraws(&explorer, &mut cx, |explorer, _, cx| {
            explorer.reveal(folder.clone(), cx);
        });
        assert!(revealed > 0, "the selection");
        let colored = redraws(&explorer, &mut cx, |explorer, _, cx| {
            let marks = HashMap::from([(file.clone(), FileChange::Modified)]);
            explorer.set_changes(marks, cx);
        });
        assert!(colored > 0, "git's colors");
        let _ = fs::remove_dir_all(&folder);
    }

    /// In a large repository `git status` is slow: writes going on must not keep it running.
    #[gpui::test]
    fn a_slow_git_status_rests_longer_before_the_next(cx: &mut gpui_kit::TestAppContext) {
        const SLOW: Duration = Duration::from_secs(1);
        let folder = temp_folder("slow-status");
        let (explorer, mut cx) = open_explorer(cx);
        explorer.update(&mut cx, |explorer, cx| {
            explorer.status_delay = SLOW;
            explorer.set_root(Some(folder.clone()), CdAvailability::Unavailable, cx)
        });
        let runs = |cx: &VisualTestContext| explorer.read_with(cx, |e, _| e.status_runs);
        let write = |cx: &mut VisualTestContext| {
            explorer.update(cx, |explorer, cx| explorer.check_changes(cx));
        };
        advance(&mut cx, CHANGES_PAUSE);
        assert_eq!(runs(&cx), 1);
        write(&mut cx);
        advance(&mut cx, SLOW);
        advance(&mut cx, CHANGES_PAUSE);
        assert_eq!(runs(&cx), 1, "just after a slow run");
        advance(&mut cx, SLOW * CHANGES_REST);
        assert_eq!(runs(&cx), 2, "the write is not forgotten");

        // Long after the last run, a write is followed as soon as after a fast one.
        advance(&mut cx, SLOW + MAX_CHANGES_REST);
        write(&mut cx);
        advance(&mut cx, CHANGES_PAUSE);
        assert_eq!(runs(&cx), 3);

        // Another folder may be another repository.
        let other = temp_folder("slow-status-other");
        explorer.update(&mut cx, |explorer, cx| {
            explorer.set_root(Some(other.clone()), CdAvailability::Unavailable, cx)
        });
        advance(&mut cx, CHANGES_PAUSE);
        assert_eq!(runs(&cx), 4);
        for folder in [folder, other] {
            let _ = fs::remove_dir_all(&folder);
        }
    }

    #[test]
    fn trashing_an_entry_that_is_gone_fails_without_offering_a_permanent_delete() {
        let missing = std::env::temp_dir().join(format!(
            "agentws-trash-missing-{}-{}",
            std::process::id(),
            agent_status::now_micros()
        ));
        let failure = move_to_trash(&missing).expect_err("nothing to trash");
        assert!(failure.gone);
        assert!(!failure.reason.is_empty());
    }

    #[test]
    fn writes_matter_and_reads_do_not() {
        let write = |path: &str| {
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any))).add_path(path.into())
        };
        // A written file may become changed for git; a `.gitignore` changes what it ignores.
        assert!(!FileExplorer::ignores(&write("/repo/.gitignore")));
        assert!(!FileExplorer::ignores(&write("/repo/a.log")));
        let read = Event::new(EventKind::Access(notify::event::AccessKind::Any));
        assert!(FileExplorer::ignores(&read.add_path("/repo".into())));
        let created = Event::new(EventKind::Create(notify::event::CreateKind::File));
        assert!(!FileExplorer::ignores(
            &created.add_path("/repo/a.log".into())
        ));
    }

    #[cfg(unix)]
    #[test]
    fn changed_marks_name_paths_as_the_tree_does() {
        use std::process::{Command, Stdio};
        let base = std::env::temp_dir().join(format!(
            "agentws-marks-{}-{}",
            std::process::id(),
            agent_status::now_micros()
        ));
        let repo = base.join("repo");
        fs::create_dir_all(repo.join("src")).unwrap();
        let git = |args: &[&str]| {
            Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args([
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .current_dir(&repo)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        };
        if !git(&["init", "-q"]) {
            eprintln!("git not available, skipping");
            return;
        }
        fs::write(repo.join("src/kept.rs"), "a\n").unwrap();
        assert!(git(&["add", "."]) && git(&["commit", "-q", "-m", "initial"]));
        fs::write(repo.join("src/kept.rs"), "a\nb\n").unwrap();
        fs::write(repo.join("new.txt"), "x\n").unwrap();

        // The tree shows the repository through a link: marks follow the link's paths.
        let link = base.join("link");
        std::os::unix::fs::symlink(&repo, &link).unwrap();
        let marks = changed_marks(&link);
        assert_eq!(
            marks.get(&link.join("src/kept.rs")),
            Some(&FileChange::Modified)
        );
        assert_eq!(marks.get(&link.join("src")), Some(&FileChange::Modified));
        assert_eq!(
            marks.get(&link.join("new.txt")),
            Some(&FileChange::Untracked)
        );
        assert!(!marks.contains_key(&link), "the root itself isn't marked");
        assert!(changed_marks(&base).is_empty(), "outside a repository");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn rename_never_replaces_an_existing_entry() {
        let folder = std::env::temp_dir().join(format!(
            "agentws-rename-{}-{}",
            std::process::id(),
            agent_status::now_micros()
        ));
        fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("from.txt"), folder.join("to.txt"));
        fs::write(&from, "moved").unwrap();
        fs::write(&to, "kept").unwrap();

        let err = rename_no_replace(&from, &to).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&to).unwrap(), "kept");
        assert_eq!(fs::read_to_string(&from).unwrap(), "moved");

        let free = folder.join("free.txt");
        rename_no_replace(&from, &free).unwrap();
        assert_eq!(fs::read_to_string(&free).unwrap(), "moved");
        assert!(!from.exists());
        fs::remove_dir_all(&folder).unwrap();
    }

    /// A junction is what Windows users get without developer mode; a directory symlink
    /// behaves the same.
    #[cfg(windows)]
    #[test]
    fn removing_a_folder_link_removes_the_link_only() {
        let folder = std::env::temp_dir().join(format!(
            "agentws-remove-link-{}-{}",
            std::process::id(),
            agent_status::now_micros()
        ));
        let (target, link) = (folder.join("target"), folder.join("link"));
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("kept.txt"), "kept").unwrap();
        let made = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&target)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");

        remove_entry(&link).unwrap();
        assert!(fs::symlink_metadata(&link).is_err());
        assert_eq!(fs::read_to_string(target.join("kept.txt")).unwrap(), "kept");
        fs::remove_dir_all(&folder).unwrap();
    }
}
