//! Folder watching for the file explorer and the file viewer: the platform watcher, changed
//! paths handed to the owner a batch at a time, and the explorer's set of watched folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedReceiver};
use gpui_kit::{App, Context, Task, Window};
use notify::{Event, RecursiveMode, Watcher};

/// Changes arriving within this time are applied together.
const CHANGE_BATCH: Duration = Duration::from_millis(100);
/// After changes were lost the view reads everything again: not more often than this, however
/// long the burst that overflowed the watcher goes on.
const LOST_PAUSE: Duration = Duration::from_secs(1);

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

    /// The watcher failed or dropped changes (too many at once): anything watched may differ
    /// from what the view read.
    fn on_changes_lost(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

/// What the platform watcher reports.
enum Change {
    Path(PathBuf),
    /// Changes happened that it can't name.
    Lost,
}

/// The platform watcher of one view. A folder is watched on its own (not recursively), except
/// where that would keep the folders above it from being renamed ([`watch_plan`]).
pub struct FolderWatcher {
    /// `None` under the test scheduler or when the platform watcher could not start. Locked
    /// by a [`Self::watch_only`] run for as long as it adds watches, off the UI thread.
    watcher: Option<Arc<Mutex<WatchSet>>>,
    wanted: Arc<Mutex<Wanted>>,
    _changes: Task<()>,
}

/// What [`FolderWatcher::watch_only`] was asked for last.
#[derive(Default)]
struct Wanted {
    folders: HashSet<PathBuf>,
    /// The folders' [`path_key`]s.
    keys: HashSet<PathBuf>,
    root: Option<PathBuf>,
    /// Watches the platform watcher may have dropped, to add again.
    forgotten: HashSet<PathBuf>,
}

impl Wanted {
    fn set(&mut self, folders: HashSet<PathBuf>, root: Option<&Path>) {
        self.keys = folders
            .iter()
            .map(|folder| path_key(folder, cfg!(windows)))
            .collect();
        self.folders = folders;
        self.root = root.map(Path::to_path_buf);
    }

    /// Whether `path` is a wanted folder or directly in one: a recursive watch also reports
    /// what is deeper.
    fn covers(&self, path: &Path) -> bool {
        let key = path_key(path, cfg!(windows));
        self.keys.contains(&key)
            || key
                .parent()
                .is_some_and(|folder| self.keys.contains(folder))
    }
}

struct WatchSet {
    watcher: Box<dyn Watcher + Send>,
    /// The folders watched now, and how: only those whose watch held.
    watched: HashMap<PathBuf, RecursiveMode>,
}

impl WatchSet {
    fn new(watcher: impl Watcher + Send + 'static) -> Self {
        Self {
            watcher: Box::new(watcher),
            watched: HashMap::new(),
        }
    }

    /// Watch what is wanted now, and nothing else.
    fn apply(&mut self, wanted: &Mutex<Wanted>) {
        let (plan, forgotten) = {
            let mut wanted = wanted.lock().unwrap();
            let plan = watch_plan(&wanted.folders, wanted.root.as_deref(), cfg!(windows));
            (plan, std::mem::take(&mut wanted.forgotten))
        };
        let watcher = &mut self.watcher;
        for folder in &forgotten {
            // Windows opens the new watch before it closes the old one, so that no change below
            // a folder watched recursively is missed. Elsewhere the old one may be on a folder
            // that is gone.
            if self.watched.remove(folder).is_some()
                && !(cfg!(windows) && plan.contains_key(folder))
            {
                let _ = watcher.unwatch(folder);
            }
        }
        apply_watches(&mut self.watched, &plan, |change, folder| match change {
            WatchChange::Add(mode) => watcher.watch(folder, mode).inspect_err(|_| {
                if forgotten.contains(folder) {
                    let _ = watcher.unwatch(folder);
                }
            }),
            WatchChange::Remove => watcher.unwatch(folder),
        });
    }
}

/// What [`apply_watches`] asks of the platform watcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WatchChange {
    /// Watch a folder, or watch it in this mode from now on.
    Add(RecursiveMode),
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
        let wanted: Arc<Mutex<Wanted>> = Arc::default();
        let reported = wanted.clone();
        let watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            for change in changes_in::<V>(result, &reported) {
                let _ = sender.unbounded_send(change);
            }
        })
        .inspect_err(|err| log::warn!("{}: no folder watcher: {err}", V::OWNER))
        .ok()
        .map(|watcher| Arc::new(Mutex::new(WatchSet::new(watcher))));
        Self {
            watcher,
            wanted,
            _changes: deliver_batches(receiver, window, cx),
        }
    }

    #[cfg(test)]
    fn with_watcher(watcher: impl Watcher + Send + 'static) -> Self {
        Self {
            watcher: Some(Arc::new(Mutex::new(WatchSet::new(watcher)))),
            wanted: Arc::default(),
            _changes: Task::ready(()),
        }
    }

    pub fn is_available(&self) -> bool {
        self.watcher.is_some()
    }

    /// Watch exactly `folders`, those nested in `root` as [`watch_plan`] says, off the UI
    /// thread: each new watch waits for the file system, slow on a network or WSL path. The task
    /// ends once they are watched; detach it to not wait. Each run applies the set asked for
    /// last, so the newest call wins; a folder whose watch failed is tried again by the next
    /// call.
    pub fn watch_only(&self, folders: HashSet<PathBuf>, root: Option<&Path>, cx: &App) -> Task<()> {
        self.wanted.lock().unwrap().set(folders, root);
        let Some(set) = self.watcher.clone() else {
            return Task::ready(());
        };
        let wanted = self.wanted.clone();
        cx.background_executor()
            .spawn(async move { set.lock().unwrap().apply(&wanted) })
    }

    /// The watch on `folder` itself may be gone (the folder was removed or replaced): the next
    /// [`Self::watch_only`] adds it again.
    fn forget(&self, folder: &Path) {
        let mut wanted = self.wanted.lock().unwrap();
        wanted.forgotten.insert(folder.to_path_buf());
    }

    /// The folders [`Self::watch_only`] was asked for last.
    #[cfg(test)]
    pub fn wanted(&self) -> HashSet<PathBuf> {
        self.wanted.lock().unwrap().folders.clone()
    }
}

/// What the view is told of one report of the platform watcher.
fn changes_in<V: WatchesFolders>(
    result: notify::Result<Event>,
    wanted: &Mutex<Wanted>,
) -> Vec<Change> {
    let event = match result {
        Ok(event) => event,
        Err(err) => {
            log::debug!("{}: folder watcher: {err}", V::OWNER);
            return vec![Change::Lost];
        }
    };
    if event.need_rescan() {
        return vec![Change::Lost];
    }
    if V::ignores(&event) {
        return Vec::new();
    }
    let wanted = wanted.lock().unwrap();
    let paths = event.paths.into_iter();
    paths
        .filter(|path| wanted.covers(path))
        .map(Change::Path)
        .collect()
}

/// `path` as compared with another: Windows ignores case.
fn path_key(path: &Path, windows: bool) -> PathBuf {
    match windows {
        true => PathBuf::from(path.to_string_lossy().to_lowercase()),
        false => path.to_path_buf(),
    }
}

/// Whether two paths are written the same, but for the case on Windows.
pub fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a, cfg!(windows)) == path_key(b, cfg!(windows))
}

/// How to watch `folders`. A watch keeps its folder open, and Windows renames no folder with an
/// open one in it: there, a folder deeper in `root` is covered by a recursive watch on the
/// folder directly in `root` that holds it, which can still be renamed itself.
fn watch_plan(
    folders: &HashSet<PathBuf>,
    root: Option<&Path>,
    windows: bool,
) -> HashMap<PathBuf, RecursiveMode> {
    let root = root.filter(|_| windows).map(|root| path_key(root, windows));
    let in_root = |folder: &Path| {
        let parent = folder.parent().map(|parent| path_key(parent, windows));
        parent.is_some() && parent == root
    };
    let mut plan = HashMap::new();
    for folder in folders {
        match folder.ancestors().skip(1).find(|above| in_root(above)) {
            Some(above) => {
                plan.insert(above.to_path_buf(), RecursiveMode::Recursive);
            }
            None => {
                plan.entry(folder.clone())
                    .or_insert(RecursiveMode::NonRecursive);
            }
        }
    }
    plan
}

/// Make `watched` `wanted` through `change`, keeping only the folders whose watch held. New
/// watches come first: one may take over from another, with no change missed in between.
fn apply_watches(
    watched: &mut HashMap<PathBuf, RecursiveMode>,
    wanted: &HashMap<PathBuf, RecursiveMode>,
    mut change: impl FnMut(WatchChange, &Path) -> notify::Result<()>,
) {
    for (folder, &mode) in wanted {
        if watched.get(folder) == Some(&mode) {
            continue;
        }
        match change(WatchChange::Add(mode), folder) {
            Ok(()) => {
                watched.insert(folder.clone(), mode);
            }
            Err(err) => log::debug!("not watching {}: {err}", folder.display()),
        }
    }
    watched.retain(|folder, _| {
        let keep = wanted.contains_key(folder);
        if !keep {
            let _ = change(WatchChange::Remove, folder);
        }
        keep
    });
}

/// Hand the changes to the view, a batch at a time.
fn deliver_batches<V: WatchesFolders>(
    mut changes: UnboundedReceiver<Change>,
    window: &Window,
    cx: &mut Context<V>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        while let Some(first) = changes.next().await {
            cx.background_executor().timer(CHANGE_BATCH).await;
            // A burst (a build writing one file many times) repeats paths: each goes once,
            // in the order first reported. The channel is drained every batch, so it stays
            // small however fast changes come.
            let mut seen = HashSet::new();
            let mut paths = Vec::new();
            let mut lost = false;
            let mut next = Some(first);
            while let Some(change) = next {
                match change {
                    Change::Path(path) => {
                        if seen.insert(path.clone()) {
                            paths.push(path);
                        }
                    }
                    Change::Lost => lost = true,
                }
                next = changes.try_recv().ok();
            }
            let delivered = this.update_in(cx, |view, window, cx| {
                if !paths.is_empty() {
                    view.on_folder_changes(paths, window, cx);
                }
                if lost {
                    view.on_changes_lost(window, cx);
                }
            });
            if delivered.is_err() {
                break;
            }
            if lost {
                cx.background_executor().timer(LOST_PAUSE).await;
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
    /// The folder the others are in, as of the last sync.
    root: Option<PathBuf>,
    /// Each real path to watch, with the folders showing it.
    watched: HashMap<PathBuf, Vec<PathBuf>>,
    /// The real path of each open folder whose real path is known.
    real_paths: HashMap<PathBuf, PathBuf>,
}

impl WatchedFolders {
    pub fn new(watcher: FolderWatcher) -> Self {
        Self {
            watcher,
            open: HashSet::new(),
            root: None,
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
                self.watcher.forget(path);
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
    /// is still open. The task ends once it is watched.
    pub fn set_real_path(&mut self, folder: &Path, real: Option<PathBuf>, cx: &App) -> Task<()> {
        match real {
            Some(real) if self.open.contains(folder) => {
                self.real_paths.insert(folder.to_path_buf(), real);
                self.apply(cx)
            }
            _ => Task::ready(()),
        }
    }

    /// Watch exactly the folders in `open` (those whose real path is known), all in `root`.
    pub fn sync(&mut self, open: HashSet<PathBuf>, root: Option<&Path>, cx: &App) {
        self.real_paths.retain(|folder, _| open.contains(folder));
        self.open = open;
        self.root = root.map(Path::to_path_buf);
        self.apply(cx).detach();
    }

    fn apply(&mut self, cx: &App) -> Task<()> {
        if !self.watcher.is_available() {
            return Task::ready(());
        }
        self.watched = by_real_path(&self.open, &self.real_paths);
        let root = self
            .root
            .as_ref()
            .and_then(|root| self.real_paths.get(root));
        let folders = self.watched.keys().cloned().collect();
        self.watcher
            .watch_only(folders, root.map(PathBuf::as_path), cx)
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
    use notify::RecursiveMode::{NonRecursive, Recursive};

    #[derive(Default)]
    struct TestOwner {
        batches: Vec<Vec<PathBuf>>,
        losses: usize,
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

        fn on_changes_lost(&mut self, _: &mut Window, _: &mut Context<Self>) {
            self.losses += 1;
        }
    }

    fn paths(names: &[&str]) -> HashSet<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    fn plan(folders: &[(&str, RecursiveMode)]) -> HashMap<PathBuf, RecursiveMode> {
        let folders = folders.iter();
        folders
            .map(|(folder, mode)| (PathBuf::from(folder), *mode))
            .collect()
    }

    /// Records what is asked of it.
    #[derive(Clone, Default)]
    struct FakeWatcher(Arc<Mutex<Vec<(WatchChange, PathBuf)>>>);

    impl FakeWatcher {
        fn take(&self) -> Vec<(WatchChange, PathBuf)> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    impl Watcher for FakeWatcher {
        fn new<F: notify::EventHandler>(_: F, _: notify::Config) -> notify::Result<Self> {
            Ok(Self::default())
        }

        fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
            let mut calls = self.0.lock().unwrap();
            calls.push((WatchChange::Add(mode), path.to_path_buf()));
            Ok(())
        }

        fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
            let mut calls = self.0.lock().unwrap();
            calls.push((WatchChange::Remove, path.to_path_buf()));
            Ok(())
        }

        fn kind() -> notify::WatcherKind {
            notify::WatcherKind::NullWatcher
        }
    }

    #[test]
    fn a_watch_that_failed_is_not_recorded_and_is_tried_again() {
        let mut watched = HashMap::new();
        let calls = std::cell::RefCell::new(Vec::new());
        let missing_fails = std::cell::Cell::new(true);
        let add = WatchChange::Add(NonRecursive);
        let change = |change, folder: &Path| {
            calls.borrow_mut().push((change, folder.to_path_buf()));
            if change == add && folder == Path::new("missing") && missing_fails.get() {
                return Err(notify::Error::generic("not there"));
            }
            Ok(())
        };
        let wanted = plan(&[("kept", NonRecursive), ("missing", NonRecursive)]);
        apply_watches(&mut watched, &wanted, change);
        assert_eq!(watched, plan(&[("kept", NonRecursive)]));

        missing_fails.set(false);
        calls.borrow_mut().clear();
        let wanted = plan(&[("missing", NonRecursive)]);
        apply_watches(&mut watched, &wanted, change);
        assert_eq!(watched, wanted);
        assert_eq!(
            calls.into_inner(),
            [
                (add, PathBuf::from("missing")),
                (WatchChange::Remove, PathBuf::from("kept")),
            ]
        );
    }

    #[test]
    fn on_windows_a_nested_folder_is_watched_from_the_one_in_the_root() {
        let folders = paths(&["/Root", "/Root/a", "/Root/b", "/Root/b/c/d", "/other/e/f"]);
        let alone = ["/Root", "/Root/a", "/other/e/f"].map(|folder| (folder, NonRecursive));
        let mut expected = plan(&alone);
        expected.insert("/Root/b".into(), Recursive);
        assert_eq!(
            watch_plan(&folders, Some(Path::new("/root")), true),
            expected
        );

        let each = plan(
            &["/Root", "/Root/a", "/Root/b", "/Root/b/c/d", "/other/e/f"]
                .map(|folder| (folder, NonRecursive)),
        );
        assert_eq!(watch_plan(&folders, Some(Path::new("/Root")), false), each);
        assert_eq!(watch_plan(&folders, None, true), each);
    }

    #[test]
    fn only_changes_in_wanted_folders_are_told() {
        let wanted = Mutex::new(Wanted::default());
        wanted
            .lock()
            .unwrap()
            .set(paths(&["/root/a", "/root/a/b/c"]), None);
        let told = |path: &str| {
            let event = Event::new(notify::EventKind::Any).add_path(path.into());
            !changes_in::<TestOwner>(Ok(event), &wanted).is_empty()
        };
        for path in ["/root/a", "/root/a/x", "/root/a/b", "/root/a/b/c/x"] {
            assert!(told(path), "{path}");
        }
        for path in ["/root/a/b/x", "/root/a/b/c/d/x", "/root"] {
            assert!(!told(path), "{path}");
        }
        assert_eq!(told("/ROOT/A/x"), cfg!(windows));
    }

    #[test]
    fn a_watcher_error_or_overflow_is_told_as_lost_changes() {
        let wanted = Mutex::default();
        let overflow = Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan);
        for report in [Ok(overflow), Err(notify::Error::generic("failed"))] {
            let changes = changes_in::<TestOwner>(report, &wanted);
            assert!(matches!(changes[..], [Change::Lost]));
        }
    }

    #[cfg(windows)]
    #[test]
    fn watching_a_nested_folder_leaves_those_above_it_free_to_be_renamed() {
        const REPORT_WAIT: Duration = Duration::from_secs(10);
        let dir = std::env::temp_dir().join(format!("agentws-watch-{}", std::process::id()));
        let root = dir.as_path();
        let nested = root.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        let wanted: Arc<Mutex<Wanted>> = Arc::default();
        let folders = [root.to_path_buf(), root.join("a"), nested.clone()];
        wanted.lock().unwrap().set(folders.into(), Some(root));

        let (sender, reports) = std::sync::mpsc::channel();
        let reported = wanted.clone();
        let watcher = notify::recommended_watcher(move |result| {
            for change in changes_in::<TestOwner>(result, &reported) {
                let _ = sender.send(change);
            }
        });
        let mut set = WatchSet::new(watcher.unwrap());
        set.apply(&wanted);

        let written = nested.join("new.txt");
        std::fs::write(&written, "").unwrap();
        let is_written = |change| matches!(change, Change::Path(path) if path == written);
        while !is_written(
            reports
                .recv_timeout(REPORT_WAIT)
                .expect("the file is reported"),
        ) {}
        std::fs::rename(&nested, root.join("a").join("c")).unwrap();
        std::fs::rename(root.join("a"), root.join("d")).unwrap();
        drop(set);
        let _ = std::fs::remove_dir_all(root);
    }

    #[gpui::test]
    fn the_explorers_folders_are_watched_off_the_ui_thread(cx: &mut gpui_kit::TestAppContext) {
        let fake = FakeWatcher::default();
        let mut folders = WatchedFolders::new(FolderWatcher::with_watcher(fake.clone()));
        let folder = Path::new("folder");
        let add = (WatchChange::Add(NonRecursive), folder.to_path_buf());
        let remove = (WatchChange::Remove, folder.to_path_buf());

        let watching = cx.update(|cx| {
            folders.sync(paths(&["folder"]), Some(folder), cx);
            folders.set_real_path(folder, Some(folder.to_path_buf()), cx)
        });
        assert_eq!(fake.take(), []);
        cx.run_until_parked();
        assert!(watching.is_ready());
        assert_eq!(fake.take(), std::slice::from_ref(&add));

        // Reported about itself: watched again once its real path is known again.
        folders.forget_reported(&[folder.to_path_buf()]);
        assert!(folders.needs_real_path(folder));
        cx.update(|cx| folders.set_real_path(folder, Some(folder.to_path_buf()), cx))
            .detach();
        cx.run_until_parked();
        if cfg!(windows) {
            assert_eq!(fake.take(), [add], "replaced with no gap");
        } else {
            assert_eq!(fake.take(), [remove.clone(), add]);
        }

        cx.update(|cx| folders.sync(HashSet::new(), None, cx));
        assert_eq!(fake.take(), []);
        cx.run_until_parked();
        assert_eq!(fake.take(), [remove]);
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
                assert!(!FolderWatcher::new(window, cx).is_available());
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
        sender
            .unbounded_send(Change::Path(PathBuf::from("first.txt")))
            .unwrap();
        cx.run_until_parked();
        sender
            .unbounded_send(Change::Path(PathBuf::from("second.txt")))
            .unwrap();
        // Repeats within a batch go once.
        sender
            .unbounded_send(Change::Path(PathBuf::from("first.txt")))
            .unwrap();
        sender
            .unbounded_send(Change::Path(PathBuf::from("second.txt")))
            .unwrap();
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

    #[gpui::test]
    fn lost_changes_are_told_once_a_pause(cx: &mut gpui_kit::TestAppContext) {
        let cx = cx.add_empty_window();
        let (sender, receiver) = mpsc::unbounded();
        let (owner, _delivery) = cx.update(|window, cx| {
            let owner = cx.new(|_| TestOwner::default());
            let delivery = owner.update(cx, |_, cx| deliver_batches(receiver, window, cx));
            (owner, delivery)
        });
        let lose = |after: Duration| {
            for _ in 0..3 {
                sender.unbounded_send(Change::Lost).unwrap();
            }
            cx.run_until_parked();
            cx.executor().advance_clock(after);
            cx.run_until_parked();
            owner.read_with(cx, |owner, _| owner.losses)
        };
        assert_eq!(lose(CHANGE_BATCH), 1);
        assert_eq!(lose(CHANGE_BATCH), 1);
        lose(LOST_PAUSE);
        assert_eq!(lose(CHANGE_BATCH), 2);
        assert!(owner.read_with(cx, |owner, _| owner.batches.is_empty()));
    }
}
