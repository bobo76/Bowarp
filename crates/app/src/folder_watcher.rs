//! Folder watching for the file explorer and the file viewer: the platform watcher, changed
//! paths handed to the owner a batch at a time, and the explorer's set of watched folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedReceiver};
use gpui_kit::{App, Context, Task, Window};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

/// Changes arriving within this time are applied together.
const CHANGE_BATCH: Duration = Duration::from_millis(100);

/// A view told about changes in the folders its [`FolderWatcher`] watches.
pub trait WatchesFolders: Sized + 'static {
    /// Names the view in log messages.
    const OWNER: &'static str;

    /// Whether this event is of no interest to the view.
    fn ignores(event: &Event) -> bool;

    /// The watched paths that changed, a batch at a time.
    fn on_folder_changes(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

/// The platform watcher of one view, each folder watched on its own (not recursively).
pub struct FolderWatcher {
    /// `None` under the test scheduler or when the platform watcher could not start. Locked
    /// by a [`Self::watch_only`] run for as long as it adds watches, off the UI thread.
    watcher: Option<Arc<Mutex<WatchSet>>>,
    /// The folders [`Self::watch_only`] was asked for last.
    wanted: Arc<Mutex<HashSet<PathBuf>>>,
    _changes: Task<()>,
}

struct WatchSet {
    watcher: RecommendedWatcher,
    /// The folders [`FolderWatcher::watch_only`] watches now: only those whose watch held.
    watched: HashSet<PathBuf>,
}

/// What [`apply_watches`] asks of the platform watcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WatchChange {
    Add,
    Remove,
}

impl FolderWatcher {
    pub fn new<V: WatchesFolders>(window: &Window, cx: &mut Context<V>) -> Self {
        // Native callbacks (including sender teardown) can wake tasks from outside GPUI's
        // deterministic scheduler. Tests inject changes into deliver_batches instead.
        if cx.is_test() {
            return Self {
                watcher: None,
                wanted: Arc::default(),
                _changes: Task::ready(()),
            };
        }
        let (sender, receiver) = mpsc::unbounded();
        let watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
            let Ok(event) = result else {
                return;
            };
            if V::ignores(&event) {
                return;
            }
            for path in event.paths {
                let _ = sender.unbounded_send(path);
            }
        })
        .inspect_err(|err| log::warn!("{}: no folder watcher: {err}", V::OWNER))
        .ok()
        .map(|watcher| {
            Arc::new(Mutex::new(WatchSet {
                watcher,
                watched: HashSet::new(),
            }))
        });
        Self {
            watcher,
            wanted: Arc::default(),
            _changes: deliver_batches(receiver, window, cx),
        }
    }

    pub fn is_available(&self) -> bool {
        self.watcher.is_some()
    }

    /// Start watching `folder`. Fails when the platform watcher could not start.
    pub fn watch(&mut self, folder: &Path) -> notify::Result<()> {
        match self.watcher.as_ref() {
            Some(set) => set
                .lock()
                .unwrap()
                .watcher
                .watch(folder, RecursiveMode::NonRecursive),
            None => Err(notify::Error::generic("no folder watcher")),
        }
    }

    pub fn unwatch(&mut self, folder: &Path) {
        if let Some(set) = self.watcher.as_ref() {
            let _ = set.lock().unwrap().watcher.unwatch(folder);
        }
    }

    /// Watch exactly `folders` (of those watched through this method; don't mix it with
    /// [`Self::watch`]), off the UI thread: each new watch waits for the file system, slow on a
    /// network or WSL path. Each run applies the set asked for last, so the newest call wins;
    /// a folder whose watch failed is tried again by the next call.
    pub fn watch_only(&self, folders: HashSet<PathBuf>, cx: &App) {
        *self.wanted.lock().unwrap() = folders;
        let Some(set) = self.watcher.clone() else {
            return;
        };
        let wanted = self.wanted.clone();
        cx.background_executor()
            .spawn(async move {
                let mut set = set.lock().unwrap();
                let wanted = wanted.lock().unwrap().clone();
                let WatchSet { watcher, watched } = &mut *set;
                apply_watches(watched, &wanted, |change, folder| match change {
                    WatchChange::Add => watcher.watch(folder, RecursiveMode::NonRecursive),
                    WatchChange::Remove => watcher.unwatch(folder),
                });
            })
            .detach();
    }

    /// The folders [`Self::watch_only`] was asked for last.
    #[cfg(test)]
    pub fn wanted(&self) -> HashSet<PathBuf> {
        self.wanted.lock().unwrap().clone()
    }
}

/// Make `watched` `wanted` through `change`, keeping only the folders whose watch held.
fn apply_watches(
    watched: &mut HashSet<PathBuf>,
    wanted: &HashSet<PathBuf>,
    mut change: impl FnMut(WatchChange, &Path) -> notify::Result<()>,
) {
    watched.retain(|folder| {
        if wanted.contains(folder) {
            return true;
        }
        let _ = change(WatchChange::Remove, folder);
        false
    });
    for folder in wanted {
        if watched.contains(folder) {
            continue;
        }
        match change(WatchChange::Add, folder) {
            Ok(()) => {
                watched.insert(folder.clone());
            }
            Err(err) => log::debug!("not watching {}: {err}", folder.display()),
        }
    }
}

/// Hand the changed paths to the view, a batch at a time.
fn deliver_batches<V: WatchesFolders>(
    mut changes: UnboundedReceiver<PathBuf>,
    window: &Window,
    cx: &mut Context<V>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        while let Some(first) = changes.next().await {
            cx.background_executor().timer(CHANGE_BATCH).await;
            // A burst (a build writing one file many times) repeats paths: each goes once,
            // in the order first reported. The channel is drained every batch, so it stays
            // small however fast changes come.
            let mut seen = HashSet::from([first.clone()]);
            let mut paths = vec![first];
            while let Ok(path) = changes.try_recv() {
                if seen.insert(path.clone()) {
                    paths.push(path);
                }
            }
            if this
                .update_in(cx, |view, window, cx| {
                    view.on_folder_changes(paths, window, cx)
                })
                .is_err()
            {
                break;
            }
        }
    })
}

/// A set of folders kept watched, each watched once by its real path (what the watcher
/// reports): a folder and a symlink to it share one watch. The real paths are looked up off the
/// UI thread by the owner and handed in ([`Self::set_real_path`]); a folder is watched once
/// its real path is known.
pub struct WatchedFolders {
    watcher: FolderWatcher,
    /// The folders to keep watched, as of the last sync.
    open: HashSet<PathBuf>,
    /// Each watched real path, with the folders showing it.
    watched: HashMap<PathBuf, Vec<PathBuf>>,
    /// The real path of each open folder whose real path is known.
    real_paths: HashMap<PathBuf, PathBuf>,
}

impl WatchedFolders {
    pub fn new(watcher: FolderWatcher) -> Self {
        Self {
            watcher,
            open: HashSet::new(),
            watched: HashMap::new(),
            real_paths: HashMap::new(),
        }
    }

    /// Each watched real path, with the folders showing it.
    pub fn watched(&self) -> &HashMap<PathBuf, Vec<PathBuf>> {
        &self.watched
    }

    /// Forget the watched folders among `paths`: a watched folder reported about itself was
    /// removed or replaced, and the watcher drops its watch then, so it is watched again once
    /// its real path is handed in again.
    pub fn forget_reported(&mut self, paths: &[PathBuf]) {
        for path in paths {
            if self.watched.remove(path).is_some() {
                self.real_paths.retain(|_, real| real != path);
            }
        }
    }

    /// Whether the owner should look up `folder`'s real path: it is not known yet, and there
    /// is a watcher to use it.
    pub fn needs_real_path(&self, folder: &Path) -> bool {
        self.watcher.is_available() && !self.real_paths.contains_key(folder)
    }

    /// `folder`'s real path as looked up (`None` when the folder is not there): watch it if it
    /// is still open.
    pub fn set_real_path(&mut self, folder: &Path, real: Option<PathBuf>) {
        let Some(real) = real else {
            return;
        };
        if !self.open.contains(folder) {
            return;
        }
        self.real_paths.insert(folder.to_path_buf(), real);
        self.apply();
    }

    /// Watch exactly the folders in `open` (those whose real path is known).
    pub fn sync(&mut self, open: HashSet<PathBuf>) {
        self.real_paths.retain(|folder, _| open.contains(folder));
        self.open = open;
        self.apply();
    }

    fn apply(&mut self) {
        if !self.watcher.is_available() {
            return;
        }
        let mut watched = by_real_path(&self.open, &self.real_paths);
        for real in self.watched.keys() {
            if !watched.contains_key(real) {
                self.watcher.unwatch(real);
            }
        }
        // Only folders whose watch holds are recorded, so a failed one is tried again.
        watched.retain(|real, _| {
            self.watched.contains_key(real)
                || self
                    .watcher
                    .watch(real)
                    .inspect_err(|err| {
                        log::debug!("file explorer: not watching {}: {err}", real.display())
                    })
                    .is_ok()
        });
        self.watched = watched;
    }
}

/// The open folders whose real path is known, grouped by that path.
fn by_real_path(
    open: &HashSet<PathBuf>,
    real_paths: &HashMap<PathBuf, PathBuf>,
) -> HashMap<PathBuf, Vec<PathBuf>> {
    let mut watched: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for folder in open {
        if let Some(real) = real_paths.get(folder) {
            watched
                .entry(real.clone())
                .or_default()
                .push(folder.clone());
        }
    }
    watched
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::AppContext;

    #[derive(Default)]
    struct TestOwner {
        batches: Vec<Vec<PathBuf>>,
    }

    impl WatchesFolders for TestOwner {
        const OWNER: &'static str = "test owner";

        fn ignores(_: &Event) -> bool {
            false
        }

        fn on_folder_changes(
            &mut self,
            paths: Vec<PathBuf>,
            _: &mut Window,
            _: &mut Context<Self>,
        ) {
            self.batches.push(paths);
        }
    }

    fn paths(names: &[&str]) -> HashSet<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_watch_that_failed_is_not_recorded_and_is_tried_again() {
        let mut watched = HashSet::new();
        let calls = std::cell::RefCell::new(Vec::new());
        let missing_fails = std::cell::Cell::new(true);
        let change = |change, folder: &Path| {
            calls.borrow_mut().push((change, folder.to_path_buf()));
            if change == WatchChange::Add && folder == Path::new("missing") && missing_fails.get() {
                return Err(notify::Error::generic("not there"));
            }
            Ok(())
        };
        apply_watches(&mut watched, &paths(&["kept", "missing"]), change);
        assert_eq!(watched, paths(&["kept"]));

        missing_fails.set(false);
        calls.borrow_mut().clear();
        apply_watches(&mut watched, &paths(&["missing"]), change);
        assert_eq!(watched, paths(&["missing"]));
        assert_eq!(
            calls.into_inner(),
            [
                (WatchChange::Remove, PathBuf::from("kept")),
                (WatchChange::Add, PathBuf::from("missing")),
            ]
        );
    }

    #[test]
    fn folders_are_grouped_by_real_path_once_it_is_known() {
        let open: HashSet<PathBuf> = ["real", "link", "unresolved"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let real_paths: HashMap<PathBuf, PathBuf> = [("real", "real"), ("link", "real")]
            .into_iter()
            .map(|(folder, real)| (PathBuf::from(folder), PathBuf::from(real)))
            .collect();
        let mut watched = by_real_path(&open, &real_paths);
        let mut showing = watched.remove(Path::new("real")).unwrap();
        showing.sort();
        assert_eq!(showing, [PathBuf::from("link"), PathBuf::from("real")]);
        assert!(
            watched.is_empty(),
            "a folder is not watched before its real path is known"
        );
    }

    #[gpui::test]
    fn deterministic_scheduler_does_not_start_a_native_watcher(cx: &mut gpui_kit::TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let owner = cx.new(|_| TestOwner::default());
            owner.update(cx, |_, cx| {
                let mut watcher = FolderWatcher::new(window, cx);
                assert!(!watcher.is_available());
                assert!(watcher.watch(&std::env::temp_dir()).is_err());
                watcher.unwatch(&std::env::temp_dir());
            });
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn injected_changes_are_delivered_in_batches(cx: &mut gpui_kit::TestAppContext) {
        let cx = cx.add_empty_window();
        let (sender, receiver) = mpsc::unbounded();
        let (owner, _delivery) = cx.update(|window, cx| {
            let owner = cx.new(|_| TestOwner::default());
            let delivery = owner.update(cx, |_, cx| deliver_batches(receiver, window, cx));
            (owner, delivery)
        });
        cx.run_until_parked();
        sender.unbounded_send(PathBuf::from("first.txt")).unwrap();
        cx.run_until_parked();
        sender.unbounded_send(PathBuf::from("second.txt")).unwrap();
        // Repeats within a batch go once.
        sender.unbounded_send(PathBuf::from("first.txt")).unwrap();
        sender.unbounded_send(PathBuf::from("second.txt")).unwrap();
        cx.run_until_parked();
        assert!(owner.read_with(cx, |owner, _| owner.batches.is_empty()));

        cx.executor().advance_clock(CHANGE_BATCH);
        cx.run_until_parked();
        assert_eq!(
            owner.read_with(cx, |owner, _| owner.batches.clone()),
            vec![vec![
                PathBuf::from("first.txt"),
                PathBuf::from("second.txt")
            ]]
        );
        drop(sender);
        cx.run_until_parked();
        assert_eq!(owner.read_with(cx, |owner, _| owner.batches.len()), 1);
    }
}
