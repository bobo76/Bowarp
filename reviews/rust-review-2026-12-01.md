# Rust review — whole codebase at `main` (2026-12-01)

Scope: every production Rust file in `crates/*` (about 53k lines, tests read only to check
coverage) at 0f6b5ba (v0.4.13). Review only; no code changed. The code was split across eight
parallel reviewers, and each Major finding was re-read against the source afterwards. Severity
scale: Critical / Major / Minor.

**Verdict: not ready until Problems 1–8 are fixed.** Problems 1–6 are confirmed correctness
bugs. Problems 7 and 8 are medium confidence. Problems 9–18 are Minor and don't block. Problems 12, 14, 19 and 20 were
removed after triage as not worth doing.

## Toolchain

| Check | Result |
|---|---|
| `cargo fmt --all --check` | PASSED |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASSED, 0 warnings (Windows) |
| `cargo test --workspace --locked --no-fail-fast` (debug, Windows) | PASSED, 0 failed |
| `#[cfg(unix)]` remote server/proxy tests, `#[cfg(windows)]`-only lint | not run |
| Native UI check | not done |

Context: edition 2024, MSRV 1.95, `alacritty_terminal =0.26.0`. Problem 1 was reproduced with
git 2.47.1. Problem 7 comes from reading the code; no exploit was run.

## Major

### Problem 1: [Major] `crates/workspace-model/src/git/actions.rs:175-176` – Discard All fails before deleting untracked files when the index is empty
```rust
let restore = ["restore", "--worktree", "--ignore-unmerged", "--", ":/"];
run_write(root, &restore, None)?;
```
- **Trigger:** a fresh `git init` repo, or any repo with an empty index, that has only untracked
  files. Click Discard All and confirm the "N files not tracked by git are deleted" prompt.
- **Consequence:** git fails with `error: pathspec ':/' did not match any file(s) known to git`
  (exit 1, reproduced). The `?` returns before the `git clean` loop, so the user sees an error
  and nothing is deleted.
- **Fix:** run the restore only when `files` holds a discardable tracked (non-untracked) change,
  or ignore that specific no-match failure. Add a test with an unborn repo that has only
  untracked files.
- **Confidence:** high.

### Problem 2: [Major] `crates/workspace-model/src/settings.rs:523-536` (seen through `crates/app/src/settings_file.rs:191-195`) – A setting whose save failed is silently undone at the next reload
```rust
SettingsLoad::Loaded(settings) => {
    self.settings = *settings;
    self.load_error = None;
    self.unsaved = false;
}
```
- `save()` (`settings.rs:603-610`) only sets `unsaved = false` when the save succeeds; nothing
  marks a failed change as pending, and `reload()` replaces memory with any readable file.
- **Trigger:** settings.json can be read but not replaced: the file is read-only, or on Windows
  an editor or antivirus holds it so the rename in `write_atomic` fails. The user changes a
  setting and the save fails.
- **Consequence:** any of these re-reads the old file and silently undoes the change: the next
  `settings_file::update`, opening the settings page (`settings_pane.rs:81`), a divider drag
  (`save_layout`), or a viewer save of any file (`ViewerEvent::Saved`). This contradicts the
  documented "the change still applies for this run". The test
  `failed_save_is_kept_until_one_succeeds` only covers a missing or broken folder.
- **Fix:** on a failed save, keep the change pending (set `unsaved = true`, or keep the failed
  change and apply it again after `reload`) until a save succeeds. Add a test with a readable
  but read-only file.
- **Confidence:** medium.

### Problem 3: [Major] `crates/app/src/main.rs:62` – `std::env::args()` panics on a non-UTF-8 argument, so the app never starts
```rust
parse_launch_args(std::env::args().skip(1), || std::env::current_dir().ok()).map_err(
```
- **Trigger:** `agent-workspace shell <dir>` where the folder name is not valid UTF-8 on Linux
  (an old-encoding name, or a file manager's "open here"), or contains an unpaired surrogate on
  Windows.
- **Consequence:** the app panics before the window opens. A Windows release build has no stderr,
  so nothing is shown at all.
- **Fix:** iterate `args_os()`. Read the kind with `to_str()` and return
  `StartError::InvalidArguments` when that fails. Keep the folder as an `OsString` and build it
  with `PathBuf::from`.
- **Confidence:** high.

### Problem 4: [Major] `crates/app/src/main.rs:94-99` – A relative project folder is never made absolute, so it is saved and restored in the wrong folder
```rust
let folder = args.next().map(PathBuf::from);
let folder = if host.is_some() {
    folder
} else {
    folder.or_else(current_dir)
};
```
- **Trigger:** `agent-workspace claude .` (or `shell src`) typed in a terminal. Nothing in
  `main.rs`, `launcher.rs`, `launch.rs` or `terminal_view.rs` makes the path absolute. Off
  Linux an agent tab has no prompt marks, so `TerminalView::current_folder`
  (`terminal_view.rs:676-685`) falls back to `launch_folder`, which is `"."`.
- **Consequence:** `tabs.json` stores `"."`. The next start, from the Start menu or another
  working directory, reopens the tab in the app's own folder, and a Claude Resume runs in the
  wrong project and can't find the conversation. Until then the sidebar location and link
  resolution also use `"."`.
- **Fix:** for local launches, make a relative folder absolute in `parse_launch_args` with
  `std::path::absolute` (stable since 1.79, within the MSRV) or by joining it onto
  `current_dir()`.
- **Confidence:** medium on the full restore path, high on the cause.

### Problem 5: [Major] `crates/remote/src/client.rs:553-561` – A Spawn reply that arrives after the timeout leaves an orphan program running on the server
```rust
if let Err(mpsc::SendError(Ok(unwanted))) = reply.send(Ok(RemoteSession { session, info }))
{
    // Nobody waits for it any more (timed out): detach instead of ending it.
    self.feeds.lock().unwrap().remove(&id);
    drop(unwanted);
    let _ = self.send(ClientMessage::Detach { session: id });
}
```
- `Pending::Attach` serves both `spawn` and `attach` (`client.rs:319-369`). `wait` gives up
  after `REPLY_TIMEOUT` (`client.rs:381-391`).
- **Trigger:** a slow link where `Attached`, with its snapshot, sits behind other sessions'
  output in the server outbox (up to 32 MB, `server.rs:33, 637`) past the timeout.
- **Consequence:** `RemoteStart::run` fails with "the server did not answer", but the session
  has started. The late reply is detached, not closed, so the shell or agent keeps running on
  the host with no tab and stops the daemon from ever exiting when idle. A retry starts a
  second copy.
- **Fix:** record the request kind (spawn vs attach) in `Pending::Attach` and send
  `ClientMessage::Close` for an unwanted spawn reply. Detach stays right for an attach.
- **Confidence:** medium.

### Problem 6: [Major] `crates/term-core/src/search.rs:180-185` – The active search match jumps to another match when output scrolls
```rust
if let Some(previous) = previous {
    return Some(
        self.matches
            .binary_search_by_key(previous.start(), |range| *range.start())
            .unwrap_or_else(|_| self.current.unwrap_or(0).min(self.matches.len() - 1)),
    );
}
```
- Alacritty numbers grid points from the top of the screen, so a match keeps its `Point` only
  while nothing scrolls.
- **Trigger:** output scrolls during a search. Example: "a needle" / "b needle" on a 2-line
  screen with "a" active; after one `\r\n`, "b needle" sits at Line(0) and becomes active. When
  no match sits exactly at the old point, the old index is reused; once the 10,000-line
  scrollback is full, that index points at a later match.
- **Consequence:** the highlighted match and the "N of M" counter change while the user is only
  reading, and the next Up/Down step starts from the wrong match. This is common in agent logs
  where the search term repeats. `rebuilding_keeps_the_active_match_or_clamps_its_old_index`
  tests a static screen only.
- **Fix:** record `history_size` at rebuild and find the previous match by its absolute line
  (`line + history_size`), accounting for lines dropped once the history is full. Add a test
  that feeds `\r\n` between two rebuilds.
- **Confidence:** high.

### Problem 7: [Major] `crates/remote/src/transport.rs:39-42, 107-124` – On a Windows host, the daemon pipe name can be squatted and the peer is never checked
```rust
#[cfg(not(unix))]
fn user_tag() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}
...
#[cfg(not(unix))]
fn from_same_user(_stream: &Stream) -> bool {
    true
}
```
- **Trigger:** a Windows host with several users that runs `agentws-server`. Another user
  creates `\\.\pipe\agentws-server-<victim USERNAME>.sock` first; the name is predictable and
  the pipe namespace is shared by all users.
- **Consequence:** the victim's `proxy`, `list` or `stop` connects to the other user's pipe,
  and its `Spawn` env, arguments and every keystroke go to that user. The doc comment on
  `connect` says this case fails, which holds only on Linux. Also, `USERNAME` is not unique (a
  local `admin` and a domain `admin`) and can be empty; two such users collide and `proxy` times
  out with no clear reason.
- **Fix:** on Windows, check the pipe server's owner (`GetNamedPipeServerProcessId`, then compare
  its token SID with ours) before trusting the stream, and put the user SID in the name. At the
  least, correct the `connect` doc comment and record the gap in `docs/known-limitations.md`.
- **Confidence:** medium (needs a hostile local user on a shared Windows server).

### Problem 8: [Major] `crates/app/src/git_page.rs:600-604` (also `folder_watcher.rs:186-208`, `file_viewer.rs:610-623`) – Folder watches are added on the UI thread and can freeze it
```rust
for folder in wanted.difference(&self.watched) {
    if let Err(err) = self.watcher.watch(folder) {
```
- On Windows, notify 9's `watch` (`windows.rs`, `watch_inner` → `send_action_require_ack`)
  waits until its server thread has run `metadata()` and `CreateFileW` on the folder. On
  Linux, `inotify_add_watch` blocks the same way on a slow mount.
- **Trigger:** open the Git page for a repository on a WSL (`\\wsl$\…`) or network path with
  many changed folders. `watched_folders` returns up to 258 folders, and `sync_watches` adds them
  one after another inside `take_status` on the UI thread. The explorer (`set_real_path` →
  `apply` → `watch`) and the viewer (`load` → `watch(path.parent())`) do the same.
- **Consequence:** the window freezes for one file-system round trip per new watch, each time the
  page shows or the set of changed folders grows. This breaks `crates/app/CLAUDE.md`.
- **Fix:** register and unregister watches from a background task and apply the result in the
  view; at minimum for the Git page's bulk set.
- **Confidence:** high that it blocks (Windows), medium on how slow it gets in practice.

## Minor

### Problem 9: [Minor] `crates/remote/src/status.rs:213-223` – `session_summary` reads the clients column as the title
- `agentws-server list` prints `id\tkind\tstate\tclients\tmachines\ttitle`
  (`bin/agentws-server.rs:111`). `fields.nth(1)` after `id` and `kind` skips `state` and returns
  `clients`.
- **Trigger:** Settings → Remote hosts → Stop server while a session runs.
- **Consequence:** the confirmation dialog (`remote_hosts.rs:382-385`) lists "shell 4: 1"
  instead of "shell 4: ~/src". The test in `status/tests.rs:356-364` still uses the old
  4-column line, so it passes.
- **Fix:** take the title from field 5 (with a column-count check) and update the test to the
  real `list` format.
- **Confidence:** high.

### Problem 10: [Minor] `crates/app/src/git_page.rs:605` – A failed watch is recorded as watched and never retried
- `self.watched = wanted;` also stores the folders whose `watch` failed (only logged at debug
  level), so later syncs never try them again. `WatchedFolders::apply` deliberately keeps only
  the watches that worked.
- **Trigger:** the git folder or a changed file's folder is briefly missing when the status is
  read, for example mid-checkout.
- **Consequence:** changes in that folder never refresh the page until it is hidden and shown
  again.
- **Fix:** keep only the successful watches in `self.watched`.
- **Confidence:** medium.

### Problem 11: [Minor] `crates/app/src/instance_lock.rs:102-105` – On Windows and macOS a reused pid keeps a stale `tabs.lock` held, so every start is a Guest
- **Trigger:** the app ends without `on_window_closed` running (crash, kill, a logoff or update
  reboot), and the pid saved in `tabs.lock` is later given to another process. Windows reuses
  pids quickly.
- **Consequence:** `held_by_other` returns true, so the app starts as `TabOwnership::Guest`: no
  tabs are restored and nothing is saved, on every start until that process exits or the user
  deletes `tabs.lock`. Only Linux checks the program name (`/proc/<pid>/comm`).
- **Fix:** on Windows compare the process image (`QueryFullProcessImageNameW`) with
  `current_exe()`, or store the process start time next to the pid and compare it.
- **Confidence:** medium.

### Problem 13: [Minor] `crates/remote/src/transport.rs:55-62` – The daemon accept loop spins with no backoff
```rust
Err(err) => {
    log::warn!("connection failed: {err}");
    continue;
}
```
- **Trigger:** the daemon runs out of file descriptors (EMFILE/ENFILE).
- **Consequence:** every `accept` fails at once, so the daemon burns a core and floods the log
  until an fd is freed.
- **Fix:** sleep a short retry delay before `continue`, as `HookServer` does
  (`ipc.rs:354-358`).
- **Confidence:** high on the code, medium on how often it happens.

### Problem 15: [Minor] `crates/app/src/terminal_view/pointer.rs:16-25` with `terminal_view.rs:796-803` – Mouse-report state survives `hide()`, leaving a reported button stuck
- **Trigger:** in a tab whose program reports the mouse (vim with `mouse=a`, Copilot CLI), press
  the left button, switch tabs with a keyboard shortcut while holding it, then release.
- **Consequence:** the hidden view never gets the mouse-up, so `reported_buttons` keeps `Left`.
  Back on that tab, `on_mouse_move` sends drag-motion reports on every move until the next
  left release, and a local selection doesn't extend or finish.
- **Fix:** in `hide()`, send release reports for `reported_buttons`, then clear it, `selecting`
  and `last_motion_cell`.
- **Confidence:** medium.

### Problem 16: [Minor] `crates/app/src/shell_integration.rs:241-252` – A failed script write disables shell integration with only an `eprintln!`
- **Trigger:** the scripts under `shell-integration/` can't be written (read-only or redirected
  AppData, disk full).
- **Consequence:** `scripts_dir()` caches `None` for the whole run, so every shell tab starts
  without OSC 133 marks: no command history, no Running status, no folder tracking off Linux,
  no in-place agent hooks. Windows release builds have no stderr, so the user is never told.
- **Fix:** return the error and show a one-time warning, as `hooks_warning` does through
  `warn_agent_status_off`.
- **Confidence:** medium.

### Problem 17: [Minor] `crates/app/src/workspace_view.rs:2120` – The "Open externally?" dialog shows the path in Debug format
- `let name = format!("{path:?}");` shows `"C:\\Users\\me\\notes.md"` with quotes and doubled
  backslashes on Windows.
- **Trigger:** Ctrl+click a file link while the file panes are off.
- **Fix:** use `path.display()`, quoted by hand if wanted.
- **Confidence:** high.

### Problem 18: [Minor] `crates/workspace-model/src/git.rs:73-83` – The branch shows as ".invalid" in reftable repositories
```rust
if let Some(reference) = head.strip_prefix("ref:") {
    let reference = reference.trim();
    let branch = reference.strip_prefix("refs/heads/").unwrap_or(reference);
    return Some(Self::Branch(branch.to_string()));
```
- **Trigger:** a repository created with `git init --ref-format=reftable` (git 2.45+), whose
  `.git/HEAD` holds the placeholder `ref: refs/heads/.invalid`.
- **Consequence:** the tab card, sidebar search and hover card show the branch as ".invalid".
- **Fix:** treat `.invalid` as unknown and fall back to `git symbolic-ref` off the UI thread
  (`Location::read` already runs in `background_spawn`), or at least return `None`.
- **Confidence:** high (reviewer checked the placeholder with git 2.47.1).

## Summary

| Severity | Count | Problems |
|---|---|---|
| Critical | 0 | |
| Major | 8 | 1–8 |
| Minor | 8 | 9–11, 13, 15–18 |

Top issues: Discard All on an empty index (1), lost settings changes after a failed save (2),
the start-up panic and the relative project folder (3, 4), and the orphaned remote spawn (5).

Areas checked with nothing found:
- **term-core:** `session.rs` lock order, exit and reaping, the `kill_child` unsafe; `prompt.rs`
  marks and wake; `snapshot.rs`, `mirror.rs`, `palette.rs`.
- **agent-status and the hook binary:** `status.rs` and `mode.rs`; the IPC wire format and
  token check; the hook binary.
- **remote:** protocol frame and size limits; server lock order, watchdog and outbox
  overflow; `identity.rs`.
- **workspace-model:** the settings, history, tabs-state and window-state writers;
  `osc133.rs`, `progress.rs`, `clipboard_guard.rs`; `file_tree` quoting and `file_view`;
  `links`; `box_drawing`; `git/runner`, `branches`, `diff`, `patch`.
- **app:** hook message routing; restore, remote and session-swap tab paths; the close and
  busy-close chains; `terminal_element`, `terminal_links`, `launcher`, `hooks.rs`; the
  explorer's read and trash flows; the viewer's save chain; the git page op queue and line
  staging.
