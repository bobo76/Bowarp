//! Entries renamed from the explorer, and saves that must not write to a path a rename has just
//! left: the file viewers are told on the UI thread, a moment after the file moved.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, Weak};

use crate::file_explorer::GoneEntry;

/// The renames the viewers may not follow yet: each lives until its event was handled. Locked
/// only off the UI thread: for writing while an entry moves, for reading while a file is saved.
static UNDER_WAY: RwLock<Vec<Weak<RenamedEntry>>> = RwLock::new(Vec::new());

/// An entry renamed from the explorer, in the folder it was in.
pub struct RenamedEntry {
    from: GoneEntry,
    to: PathBuf,
}

impl RenamedEntry {
    /// Rename `from` through `rename`, which gives its new path (`None`: nothing to do), with no
    /// file saved meanwhile.
    pub fn rename(
        from: GoneEntry,
        rename: impl FnOnce(&Path) -> Result<Option<PathBuf>, String>,
    ) -> Result<Option<Arc<Self>>, String> {
        let mut under_way = UNDER_WAY.write().unwrap();
        let Some(to) = rename(&from.path)? else {
            return Ok(None);
        };
        let entry = Arc::new(Self { from, to });
        under_way.retain(|entry| entry.strong_count() > 0);
        under_way.push(Arc::downgrade(&entry));
        Ok(Some(entry))
    }

    #[cfg(test)]
    pub fn for_test(from: PathBuf, to: PathBuf) -> Self {
        let from = GoneEntry::resolve(from);
        Self { from, to }
    }

    pub fn old_path(&self) -> &Path {
        &self.from.path
    }

    pub fn path(&self) -> &Path {
        &self.to
    }

    /// Where `file` is now, when it was the entry or in it.
    pub fn new_path(&self, file: &Path) -> Option<PathBuf> {
        let moved = |from: &Path, to: PathBuf| {
            let rest = file.strip_prefix(from).ok()?;
            // Joining an empty path would end the file's with a separator.
            Some(match rest.as_os_str().is_empty() {
                true => to,
                false => to.join(rest),
            })
        };
        moved(&self.from.path, self.to.clone()).or_else(|| {
            let real = self.from.real_path.as_ref()?;
            moved(real, real.with_file_name(self.to.file_name()?))
        })
    }
}

/// Run `write` on the file `path` gives, at the path a rename just gave it, with nothing renamed
/// meanwhile. `None` when `path` gives none. Not on the UI thread: a rename may be slow.
pub fn write_in_place<T>(
    path: impl FnOnce() -> Option<PathBuf>,
    write: impl FnOnce(PathBuf) -> T,
) -> Option<T> {
    let under_way = UNDER_WAY.read().unwrap();
    let path = path()?;
    let moved = under_way
        .iter()
        .filter_map(Weak::upgrade)
        .find_map(|entry| entry.new_path(&path));
    Some(write(moved.unwrap_or(path)))
}
