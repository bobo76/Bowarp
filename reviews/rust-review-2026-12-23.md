# Rust review: whole workspace (2026-12-23)

Reviewed at `96a6f03` (v0.4.20): 0 Critical, 11 Major, 25 Minor still listed here after validation.
**[Worth]** means the finding was checked again against the source and is worth fixing. **[R]**
means the failure was reproduced outside the app; everything else comes from reading the code.

Eight Minors were removed as not confirmed or not worth fixing, so their numbers are missing: 19,
28, 32, 36, 37, 50, 54 and 56.

Nineteen confirmed problems that are unlikely to happen were moved to section 8 of
[combined-review.md](combined-review.md): 1, 2, 4, 7, 12, 18, 20, 22, 26, 31, 35, 38, 45, 47, 48,
52, 57, 59 and 62.

**Verdict:** ready after fixing the 11 Majors below. Suggested order: 6 (small fix for unintended
command execution), then 3 and 5 (ways to lose tabs or edits), then 10 (probably affects daily work
on Windows the most).

## Major

### Data loss

**Problem 3: [Major] [Worth] `crates/workspace-model/src/tabs_state.rs:102-104` - An unreadable
`tabs.json` is overwritten**

- **Cause:** `fs::read_to_string(path).ok()?` treats a parse or read error the same as a missing
  file.
- **Effect:** the app opens a fresh tab and saves over the file. All tabs, groups and conversation
  ids are lost, with no backup or message.
- **Fix:** separate `NotFound` from other errors. Otherwise move the file to `.bak` and show a
  toast.

**Problem 5: [Major] [Worth] `crates/app/src/file_explorer.rs:803-812` - Renaming a file open in the
viewer leaves the viewer on the old path**

- **Effect:** the next save recreates the old file with the edits, and the renamed file keeps the
  old text. If a parent folder was renamed, saves fail.
- **Fix:** emit a `Renamed { from, to }` event and update the viewers' paths.

### Security and stability

**Problem 6: [Major] [Worth] [R] `crates/app/src/keys.rs:66-72` - `^C` in a bracketed paste lets
pasted lines run**

- **Cause:** only ESC is stripped.
- **Effect:** in bash, U+0003 in the clipboard text ends the paste. The following lines then run,
  and the multi-line question is skipped because bracketed paste is on.
- **Fix:** strip `\x03` too, and consider `\x1a` and `\x1c`.

### Wrong target or blocked work

**Problem 8: [Major] [Worth] `crates/app/src/workspace_view/merge_requests_pane/checkout.rs:60,
104-126` - Two runs in one folder can put an agent on the wrong branch**

- **Trigger:** press A on a second merge request of the same project while the first is still
  fetching.
- **Effect:** nothing serializes the checkouts, so both can succeed and the first agent works on
  the second branch.
- **Note:** `docs/known-limitations.md` accepts that git may refuse the second run, not that both
  succeed.
- **Fix:** track working trees with a pending checkout, and re-check `in_use` just before
  switching.

**Problem 9: [Major] [Worth] `crates/remote/src/server.rs:553`, `crates/remote/src/client.rs:364` -
Reconnecting after a server restart can attach to another session**

- **Cause:** session ids restart at 1 in each daemon, and `reattach` compares only the id.
- **Trigger:** the host restarts, a new tab is opened there, then the old one is reconnected.
- **Effect:** both tabs share a session and the new tab freezes. Closing the old tab kills the new
  tab's program.
- **Fix:** add a per-daemon instance id, or start ids from a unique base.

**Problem 10: [Major] [Worth] [R] `crates/app/src/folder_watcher.rs:133, 281-290` - Expanded folders
block renaming their parents (Windows)**

- **Trigger:** expand `a\b`, or open a file in it, then rename `a` from anywhere.
- **Effect:** "Access is denied" for the explorer, shells and agents alike, with no hint that this
  app is the cause.
- **Fix:** use one recursive watch on the root and filter its events.

**Problem 11: [Major] [Worth] `crates/remote/src/server.rs:771-776` - A bad remote folder is
silently ignored**

- **Cause:** alacritty ignores a failed `chdir` on Unix, and `~` is never expanded.
- **Effect:** an agent asked to start in `~/src/app` or a mistyped path starts in the daemon's
  folder with no error. `planning/manual-checks.md` expects an error toast here.
- **Fix:** expand `~` and return an error when the path is not a directory.

### Remote terminal display

**Problem 13: [Major] [Worth] [R] `crates/term-core/src/snapshot.rs:54-67` - Tabs are replayed twice
on reconnect**

- **Effect:** text after a tab character shifts right and may wrap.
- **Fix:** write a space when the cell holds `\t`. `row_text` in
  `crates/term-core/src/session.rs:713` needs the same.

**Problem 14: [Major] [Worth] [R] `crates/term-core/src/snapshot.rs:45-76` - A blank row after a
wrapped row disappears on reconnect**

- **Effect:** rows shift, so the cursor no longer lines up with the text.
- **Fix:** write at least one cell on a row that follows a wrapped one.

### Merge request alerts

**Problem 15: [Major] [Worth] `crates/workspace-model/src/gitlab/seen.rs:297` - A second instance
with older subscriptions keeps erasing a project's seen state**

- **Trigger:** two instances are open, and a project is subscribed to in one.
- **Effect:** each check by the other deletes that project's entry. Alerts, dots and snoozes are
  lost, and reminders repeat.
- **Fix:** drop entries only on an explicit unsubscribe, or re-read the subscriptions first.

**Problem 16: [Major] [Worth] `crates/app/src/merge_request_poller.rs:365, 401` - One failed
credential read stops polling silently**

- **Trigger:** the keyring locks during a background check.
- **Effect:** the token state becomes `Unavailable`, which cancels the poll loop. Alerts stay off
  until the page or its settings are opened.
- **Fix:** keep retrying at the interval, or show a toast.

## Minor

### Git page

- **Problem 17:** [Worth] [R] `crates/workspace-model/src/git/actions.rs:162-171` - Discarding a
  nested repository or a submodule does nothing but reports success.
- **Problem 21:** [Worth] `crates/app/src/git_page/diff_view.rs:179-181` - A conflicted file shows
  "No changes in the content".

### Tabs and window

- **Problem 23:** [Worth] `crates/app/src/workspace_view/busy_close.rs:63-65` - Closing several tabs
  moves the keyboard to the terminal behind the "Save changes?" dialog, so Enter goes to the shell
  or agent.
- **Problem 24:** [Worth] `crates/app/src/workspace_view.rs:1034-1038` - Swapping a tab's session
  loses the keyboard when the find bar or palette had it.
- **Problem 25:** [Worth] `crates/app/src/workspace_view.rs:1634` - Closing a background tab reopens
  a collapsed group, clears the search and takes focus. No recorded decision asks for it.
- **Problem 27:** [Worth] `crates/app/src/workspace_view.rs:1914-1922` - Leaving a rename without
  typing fixes the live title as a custom name. Skip the rename on blur when the text is unchanged.
- **Problem 29:** [Worth] `crates/workspace-model/src/window_state.rs:135` - A window moved to
  another monitor and then maximized reopens on the old monitor (Windows).

### Remote and terminal core

- **Problem 30:** [Worth] `crates/remote/src/client.rs:204-212` - Any ssh stderr text, such as a
  banner or locale warning, replaces the version-mismatch message.
- **Problem 33:** [Worth] `crates/remote/src/transport.rs:277-285` - The proxy wakes 20 times a
  second while idle. Block on a channel instead.
- **Problem 34:** [Worth] [R] `crates/term-core/src/mirror.rs:119-123` - A snapshot omits bytes of a
  half-parsed sequence, and everything held back by a synchronized update in progress.

### Terminal view

- **Problem 39:** [Worth] `crates/app/src/history_popup.rs:249-254, 792-797` - Picking a history
  entry before the last key is echoed leaves that character in front. `accept_suggestion` already
  has the guard.
- **Problem 40:** [Worth] `crates/app/src/terminal_view.rs:1783-1786` - Cancelled IME text can stay
  drawn because nothing notifies, and `hide()` doesn't clear it.
- **Problem 41:** [Worth] `crates/app/src/terminal_view/link_hover.rs:121-126` - Releasing Ctrl
  cancels an accepted click while a slow path is still being checked.

### Files

- **Problem 42:** [Worth] `crates/app/src/file_explorer.rs:763` - Switching windows commits a
  half-typed file name.
- **Problem 43:** [Worth] `crates/app/src/folder_watcher.rs:69-79` - Watcher overflows and errors
  are dropped, so the view stays stale.
- **Problem 44:** [Worth] `crates/app/src/folder_watcher.rs:275-290` - The explorer still adds and
  removes watches on the UI thread. The earlier fix covered only the viewer.
- **Problem 46:** [Worth] `crates/app/src/file_viewer.rs:629, 1616` - New lines in a CRLF file are
  saved as LF.
- **Problem 49:** [Worth] `crates/workspace-model/src/file_view.rs:221`,
  `crates/workspace-model/src/settings.rs:582` - A UTF-8 BOM makes JSON "invalid". For
  `settings.json`, that means defaults at start. Gherkin files are affected too.

### GitLab

- **Problem 51:** [Worth] `crates/app/src/merge_request_poller.rs:451-459` - Unsubscribing the last
  project, or removing the token, leaves a count that can't be cleared.
- **Problem 53:** [Worth] `crates/app/src/settings_page/merge_requests.rs:292-293` - "Check every"
  says checks start when the page opens; they start at launch.
- **Problem 55:** [Worth] `crates/workspace-model/src/gitlab/seen.rs:769` - "Ready for review"
  alerts without a dot when the Draft was already there at the project's first check, but with one
  when it appeared later and was never opened.

### Settings, shell integration and CI

- **Problem 58:** [Worth] `crates/workspace-model/src/window_state.rs:178` - Saving replaces a
  symlinked `settings.json` with a regular file.
- **Problem 60:** [Worth] [R] `crates/app/shell-integration/agentws.bash:81, 103` - Commands are
  missing from history with `erasedups`, or with history shared across terminals.
- **Problem 61:** [Worth] `.github/workflows/windows.yml:34`, `.github/workflows/ubuntu.yml:91` - CI
  never lints `#[cfg(windows)]` code, although CLAUDE.md says it does, and never runs the Copilot
  bridge tests.

### Tests

- **Problem 63:** [Worth] The Major cases, moved ones included, have no test coverage. The most
  useful additions are snapshot round trips with tabs and blank wrapped rows, reattaching to a new
  server, a damaged `tabs.json`, and discarding a replaced file.

## Checks

| Check | Result |
|---|---|
| `cargo fmt --all --check` | Pass |
| `cargo clippy --workspace --all-targets --locked` | Pass |
| `cargo test --workspace --locked` (debug) | Pass |
| `cargo deny check` | Pass |
| `node --test` (Copilot bridge) | Pass, 6 of 6 |

**Not covered:** the build, lint and test runs were Windows only, so Unix-only code was read but not
compiled. The release-mode tests and the app itself were not run, and nothing was tested against a
live GitLab, ssh host or real IME. Test files were mostly skimmed.
