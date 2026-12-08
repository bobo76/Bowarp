//! Commands run in the app's shell tabs, for the prompt's inline suggestion and the history
//! popup. Each entry keeps the shell it ran in (the tab's launcher id, see
//! [`crate::shell_key`]), the folder and when. A command is kept once per shell, at its latest
//! use, and only the newest [`CommandHistory::DEFAULT_CAP`] of each shell are kept, so a busy
//! shell doesn't push the others out.
//!
//! Saved as JSON lines (`history.jsonl` in the config folder): each run appends one line, so
//! saving costs no rewrite and two instances can append to the same file. Loading replays the
//! lines, oldest first, and the file is rewritten compacted once it holds many more lines than
//! entries ([`CommandHistory::needs_compaction`]).

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// One command as it ran.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    #[serde(rename = "cmd")]
    pub command: String,
    /// The folder it ran in; `None` when unknown or not UTF-8 (JSON holds only UTF-8 paths).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    /// Seconds since the Unix epoch.
    #[serde(default)]
    pub time: u64,
    /// The launcher id of the shell it ran in (`bash`, `pwsh`, `git-bash`, `wsl:Ubuntu`);
    /// `None` for commands saved before history was kept per shell: they show only under
    /// "All".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
}

impl HistoryEntry {
    /// Whether this is `command` run in a shell `scope` covers.
    fn is(&self, command: &str, scope: &HistoryScope) -> bool {
        self.command == command && scope.covers(self.shell.as_deref())
    }

    /// Whether its kept (latest) use ran in `folder` (see [`same_folder`]).
    fn ran_in(&self, folder: &str) -> bool {
        let dir = self.dir.as_deref().and_then(Path::to_str);
        dir.is_some_and(|dir| same_folder(dir, folder))
    }

    pub fn new(command: impl Into<String>, dir: Option<PathBuf>, time: u64) -> Self {
        Self {
            command: command.into(),
            dir: dir.filter(|dir| dir.to_str().is_some()),
            time,
            shell: None,
        }
    }

    /// The same command, run in the shell with launcher id `shell`.
    pub fn in_shell(mut self, shell: impl Into<String>) -> Self {
        self.shell = Some(shell.into());
        self
    }
}

/// Which commands a history list covers: one shell's, or every shell's ("All", which also
/// holds the commands saved without a shell).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryScope {
    All,
    /// A shell's launcher id.
    Shell(String),
}

impl HistoryScope {
    /// Whether a command run in `shell` belongs to this scope.
    pub fn covers(&self, shell: Option<&str>) -> bool {
        match self {
            Self::All => true,
            Self::Shell(key) => shell == Some(key.as_str()),
        }
    }
}

/// A history list: the matching entries, oldest first, with the ones run in the tab's folder
/// last (nearest the prompt), each group oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryMatches<'a> {
    pub entries: Vec<&'a HistoryEntry>,
    /// How many of the last entries ran in the tab's folder; 0 when that folder is not known.
    pub here: usize,
}

impl<'a> HistoryMatches<'a> {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&'a HistoryEntry> {
        self.entries.get(index).copied()
    }

    /// The index of the oldest entry run in the tab's folder, when entries run elsewhere come
    /// before it: where the popup draws the rule between the two groups.
    pub fn boundary(&self) -> Option<usize> {
        (self.here > 0 && self.here < self.len()).then(|| self.len() - self.here)
    }

    /// The row drawing the rule, when it is below `first_visible` (the header's border is
    /// already above the top visible row).
    pub fn rule_row(&self, first_visible: usize) -> Option<usize> {
        self.boundary().filter(|&boundary| boundary > first_visible)
    }
}

/// Whether `a` and `b` name the same folder, comparing their text only (no disk access):
/// a trailing separator is ignored, and so are case and `/` versus `\` when both are
/// Windows paths (a drive letter or a `\\` UNC prefix, `\\wsl.localhost\...` included).
/// A subfolder is a different folder.
fn same_folder(a: &str, b: &str) -> bool {
    let windows = is_windows_path(a) && is_windows_path(b);
    let (a, b) = (trim_separators(a, windows), trim_separators(b, windows));
    if !windows {
        return a == b;
    }
    // Per entry and frame while the popup is open: compared char by char, no allocation.
    windows_chars(a).eq(windows_chars(b))
}

/// `path`'s chars as Windows compares them: `/` as `\`, case folded.
fn windows_chars(path: &str) -> impl Iterator<Item = char> + '_ {
    path.chars()
        .map(|c| if c == '/' { '\\' } else { c })
        .flat_map(char::to_lowercase)
}

/// Whether `path` is written the Windows way: a drive letter (`C:`) or a UNC `\\` prefix.
fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    drive || path.starts_with("\\\\")
}

/// `path` without its trailing separators (`\` too for a Windows path).
fn trim_separators(path: &str, windows: bool) -> &str {
    path.trim_end_matches(|c| c == '/' || (windows && c == '\\'))
}

/// Whether `command` belongs in the history: not blank, a single line without control
/// characters (it is typed back into a prompt), and not starting with a space, which shells
/// (`HISTCONTROL=ignorespace`, zsh `HIST_IGNORE_SPACE`) use to keep a command out of history.
pub fn is_recordable(command: &str) -> bool {
    !command.trim().is_empty()
        && !command.starts_with(' ')
        && !command.chars().any(char::is_control)
}

/// The commands, oldest first, each command at most once per shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandHistory {
    entries: Vec<HistoryEntry>,
    /// How many entries each shell has (`None`: saved without a shell); no zero counts.
    counts: BTreeMap<Option<String>, usize>,
    /// Entries kept per shell.
    cap: usize,
}

impl Default for CommandHistory {
    fn default() -> Self {
        Self::new(Self::DEFAULT_CAP)
    }
}

impl CommandHistory {
    pub const DEFAULT_CAP: usize = 2_000;

    pub fn new(cap: usize) -> Self {
        Self {
            entries: Vec::new(),
            counts: BTreeMap::new(),
            cap: cap.max(1),
        }
    }

    /// Replay JSON lines, oldest first; damaged or unrecordable lines are skipped. Returns the
    /// history and how many lines the text held.
    pub fn from_jsonl(text: &str, cap: usize) -> (Self, usize) {
        let lines: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        let cap = cap.max(1);
        let mut seen = HashSet::new();
        let mut counts: BTreeMap<Option<String>, usize> = BTreeMap::new();
        let mut newest_first = Vec::new();
        for line in lines.iter().rev() {
            let Ok(entry) = serde_json::from_str::<HistoryEntry>(line) else {
                continue;
            };
            let count = counts.entry(entry.shell.clone()).or_default();
            if *count >= cap || !is_recordable(&entry.command) {
                continue;
            }
            if seen.insert((entry.shell.clone(), entry.command.clone())) {
                *count += 1;
                newest_first.push(entry);
            }
        }
        newest_first.reverse();
        counts.retain(|_, count| *count > 0);
        let history = Self {
            entries: newest_first,
            counts,
            cap,
        };
        (history, lines.len())
    }

    /// All entries as JSON lines, oldest first.
    pub fn to_jsonl(&self) -> String {
        self.entries.iter().filter_map(entry_line).collect()
    }

    /// Whether a file of `lines` lines holding this history should be rewritten: it has grown
    /// past half the cap beyond its entries (or beyond the cap, while fewer).
    pub fn needs_compaction(&self, lines: usize) -> bool {
        lines > self.len().max(self.cap) + self.cap / 2
    }

    /// Record `entry` as the latest use of its command in its shell, dropping its earlier use
    /// there and that shell's oldest entry beyond the cap. Returns false (nothing recorded)
    /// when the command is not recordable.
    pub fn add(&mut self, entry: HistoryEntry) -> bool {
        if !is_recordable(&entry.command) {
            return false;
        }
        let before = self.entries.len();
        self.entries
            .retain(|old| old.shell != entry.shell || old.command != entry.command);
        let shell = entry.shell.clone();
        let count = self.counts.entry(shell.clone()).or_default();
        *count = *count + 1 - (before - self.entries.len());
        let over_cap = *count > self.cap;
        self.entries.push(entry);
        if over_cap && let Some(oldest) = self.entries.iter().position(|old| old.shell == shell) {
            self.entries.remove(oldest);
            self.counts.entry(shell).and_modify(|count| *count -= 1);
        }
        true
    }

    /// Forget `command` in the shells `scope` covers. Returns whether it was there.
    pub fn remove(&mut self, command: &str, scope: &HistoryScope) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| !entry.is(command, scope));
        if self.entries.len() == before {
            return false;
        }
        self.recount();
        true
    }

    fn recount(&mut self) {
        self.counts.clear();
        for entry in &self.entries {
            *self.counts.entry(entry.shell.clone()).or_default() += 1;
        }
    }

    /// Forget every command.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.counts.clear();
    }

    /// The shells that have commands, by launcher id; `None` for commands saved without one.
    pub fn shells(&self) -> impl Iterator<Item = Option<&str>> {
        self.counts.keys().map(Option::as_deref)
    }

    /// How many entries `scope` holds (under "All": counting a command once per shell).
    pub fn count_in(&self, scope: &HistoryScope) -> usize {
        match scope {
            HistoryScope::All => self.entries.len(),
            HistoryScope::Shell(key) => self
                .counts
                .iter()
                .find_map(|(shell, count)| (shell.as_deref() == Some(key)).then_some(*count))
                .unwrap_or(0),
        }
    }

    /// Oldest first.
    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// What the most recent command run in `shell` (a launcher id) starting with `typed` adds
    /// to it, for the inline suggestion: the newest one run in `folder` (the tab's, when
    /// known), else the newest from anywhere. Case-sensitive, since accepting it types the rest
    /// after what is there. `None` for an empty `typed` or when no longer command starts with
    /// it.
    pub fn suggestion(&self, typed: &str, shell: &str, folder: Option<&Path>) -> Option<&str> {
        if typed.is_empty() {
            return None;
        }
        let folder = folder.and_then(Path::to_str);
        let mut newest = None;
        for entry in self.entries.iter().rev() {
            let Some(rest) = completion(entry, typed, shell) else {
                continue;
            };
            if folder.is_none_or(|folder| entry.ran_in(folder)) {
                return Some(rest);
            }
            newest.get_or_insert(rest);
        }
        newest
    }

    /// The entries of `scope` containing `query` (ignoring case), all of them for a blank
    /// query, with the ones run in `folder` (the tab's, when known) last. Under "All" a command
    /// run in several shells is listed once, at its newest use, which decides its group.
    pub fn matching(
        &self,
        query: &str,
        scope: &HistoryScope,
        folder: Option<&Path>,
    ) -> HistoryMatches<'_> {
        by_folder(self.found(query, scope), folder.and_then(Path::to_str))
    }

    /// The entries of `scope` containing `query`, oldest first, once per command under "All".
    fn found(&self, query: &str, scope: &HistoryScope) -> Vec<&HistoryEntry> {
        let query = query.trim();
        // Called on every frame while the popup is open: no allocation per entry for the usual
        // ASCII query, except "All"'s once-per-command set when several shells have commands.
        let lowercase = (!query.is_ascii()).then(|| query.to_lowercase());
        let contains = |command: &str| match &lowercase {
            _ if query.is_empty() => true,
            None => command
                .as_bytes()
                .windows(query.len())
                .any(|window| window.eq_ignore_ascii_case(query.as_bytes())),
            Some(query) => command.to_lowercase().contains(query),
        };
        let found = self
            .entries
            .iter()
            .filter(|entry| scope.covers(entry.shell.as_deref()) && contains(&entry.command));
        if *scope != HistoryScope::All || self.counts.len() < 2 {
            return found.collect();
        }
        newest_use_per_command(found, self.entries.len())
    }

    /// Load the history saved at `path`, rewriting the file compacted when it has grown too
    /// long. A missing or unreadable file gives an empty history.
    pub fn load(path: &Path, cap: usize) -> Self {
        let _lock = match lock_history(path) {
            Ok(lock) => lock,
            Err(err) => {
                eprintln!("agent-workspace: failed to lock {}: {err}", path.display());
                return Self::new(cap);
            }
        };
        let Ok(bytes) = fs::read(path) else {
            return Self::new(cap);
        };
        // A line that is not UTF-8 (damaged) is skipped; it must not hide the rest.
        let mut text = String::with_capacity(bytes.len());
        for line in bytes.split(|&byte| byte == b'\n') {
            if let Ok(line) = std::str::from_utf8(line) {
                text.push_str(line);
                text.push('\n');
            }
        }
        let (history, lines) = Self::from_jsonl(&text, cap);
        if history.needs_compaction(lines)
            && let Err(err) = compact_locked(path, history.to_jsonl().as_bytes())
        {
            eprintln!(
                "agent-workspace: failed to compact {}: {err}",
                path.display()
            );
        }
        history
    }
}

/// The history popup's selection, counted from the newest match (0), and how many of the
/// newest matches are scrolled out below the visible rows. The list shows the newest match at
/// the bottom, next to the prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistorySelection {
    pub selected: usize,
    pub hidden_below: usize,
}

impl HistorySelection {
    /// Move `by` rows up, toward older matches, scrolling to keep the selection in view.
    pub fn older(&mut self, by: usize, total: usize, rows: usize) {
        self.selected = (self.selected + by).min(total.saturating_sub(1));
        self.keep_in_view(total, rows);
    }

    /// Move `by` rows down, toward the newest match.
    pub fn newer(&mut self, by: usize, total: usize, rows: usize) {
        self.selected = self.selected.saturating_sub(by);
        self.keep_in_view(total, rows);
    }

    /// Bring the selection and the scroll back in range after the matches changed.
    pub fn keep_in_view(&mut self, total: usize, rows: usize) {
        let rows = rows.max(1);
        self.selected = self.selected.min(total.saturating_sub(1));
        if self.selected < self.hidden_below {
            self.hidden_below = self.selected;
        } else if self.selected >= self.hidden_below + rows {
            self.hidden_below = self.selected + 1 - rows;
        }
        self.hidden_below = self.hidden_below.min(total.saturating_sub(rows));
    }

    /// The visible matches as indices into the oldest-first list, top to bottom.
    pub fn visible(&self, total: usize, rows: usize) -> Range<usize> {
        let end = total.saturating_sub(self.hidden_below);
        end.saturating_sub(rows.min(total))..end
    }

    /// The selected match as an index into the oldest-first list.
    pub fn index(&self, total: usize) -> Option<usize> {
        total.checked_sub(self.selected + 1)
    }
}

/// `entry` as one JSON line, newline included.
pub fn entry_line(entry: &HistoryEntry) -> Option<String> {
    let mut line = serde_json::to_string(entry).ok()?;
    line.push('\n');
    Some(line)
}

/// Options creating the history file (or its compacted copy) readable by the owner only:
/// command lines may hold secrets.
fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Lock a stable sibling, not the history inode that compaction replaces. Keep it open for the
/// entire read/modify/write operation; an appender must acquire it before opening the history.
fn lock_history(path: &Path) -> io::Result<File> {
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        fs::create_dir_all(folder)?;
    }
    let file = private_file()
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
}

/// Replace the history while the caller holds its sibling lock.
fn compact_locked(path: &Path, text: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(format!("jsonl.{}.tmp", std::process::id()));
    // A leftover from a crash keeps its mode when reopened.
    let _ = fs::remove_file(&temp);
    let written = private_file()
        .write(true)
        .truncate(true)
        .open(&temp)
        .and_then(|mut file| file.write_all(text).map(|()| file));
    crate::window_state::rename_into_place(&temp, path, written)
}

/// Empty the history file at `path` (the "Clear history" action). A missing file is fine.
pub fn clear_history_file(path: &Path) -> io::Result<()> {
    let _lock = lock_history(path)?;
    match fs::metadata(path) {
        Ok(_) => compact_locked(path, b""),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Drop every line of the history file at `path` that holds `command` run in a shell `scope`
/// covers, keeping the other lines as they are (damaged ones too). A missing file is fine.
pub fn remove_command(path: &Path, command: &str, scope: &HistoryScope) -> io::Result<()> {
    let _lock = lock_history(path)?;
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let kept: Vec<&[u8]> = bytes
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty() && !holds_command(line, command, scope))
        .collect();
    let text = kept.iter().fold(Vec::new(), |mut text, line| {
        text.extend_from_slice(line);
        text.push(b'\n');
        text
    });
    compact_locked(path, &text)
}

/// What `entry`, when run in `shell`, adds to `typed`; `None` unless it is longer and starts
/// with it.
fn completion<'a>(entry: &'a HistoryEntry, typed: &str, shell: &str) -> Option<&'a str> {
    if entry.shell.as_deref() != Some(shell) {
        return None;
    }
    entry
        .command
        .strip_prefix(typed)
        .filter(|rest| !rest.is_empty())
}

/// `found` (oldest first) split stably into the entries run elsewhere, then those run in
/// `folder`; no split when the folder is not known.
fn by_folder<'a>(found: Vec<&'a HistoryEntry>, folder: Option<&str>) -> HistoryMatches<'a> {
    let Some(folder) = folder else {
        return HistoryMatches {
            entries: found,
            here: 0,
        };
    };
    let (here, mut entries): (Vec<_>, Vec<_>) =
        found.into_iter().partition(|entry| entry.ran_in(folder));
    let count = here.len();
    entries.extend(here);
    HistoryMatches {
        entries,
        here: count,
    }
}

/// `found` (oldest first) with each command kept once, at its newest use.
fn newest_use_per_command<'a>(
    found: impl DoubleEndedIterator<Item = &'a HistoryEntry>,
    capacity: usize,
) -> Vec<&'a HistoryEntry> {
    let mut seen = HashSet::with_capacity(capacity);
    let mut newest_first: Vec<&HistoryEntry> = found
        .rev()
        .filter(|entry| seen.insert(entry.command.as_str()))
        .collect();
    newest_first.reverse();
    newest_first
}

fn holds_command(line: &[u8], command: &str, scope: &HistoryScope) -> bool {
    serde_json::from_slice::<HistoryEntry>(line).is_ok_and(|entry| entry.is(command, scope))
}

/// Append `entry` to the history file at `path`, creating it and its folder.
pub fn append_entry(path: &Path, entry: &HistoryEntry) -> io::Result<()> {
    let Some(line) = entry_line(entry) else {
        return Ok(());
    };
    let _lock = lock_history(path)?;
    let mut file = private_file().read(true).append(true).open(path)?;
    // After a crash in the middle of a write the last line has no end; start a new one, so
    // this line is not glued to it.
    let text = if ends_unterminated(&mut file)? {
        format!("\n{line}")
    } else {
        line
    };
    // The lock also keeps partial writes and repairs of unterminated lines together.
    file.write_all(text.as_bytes())
}

fn ends_unterminated(file: &mut File) -> io::Result<bool> {
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0u8];
    file.read_exact(&mut last)?;
    Ok(last[0] != b'\n')
}

#[cfg(test)]
mod tests;
