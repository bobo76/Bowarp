# Performance review: whole workspace (2026-12-23)

Performance only: startup, UI-thread blocking, redraws, slow functions. Reviewed at `96a6f03`
(v0.4.20), and line numbers are from that commit. Validated the same day at `35cecb5`, by reading
the code again and measuring: **5 worth fixing** (1 Major, 4 Minor), 1 to do as part of another,
6 not worth fixing.

**[Worth]** means confirmed and worth fixing. **[M]** means measured outside the running app. No
frame of the running app was profiled.

**Verdict:** fix 1, 3, 4, 5 and 6. Suggested order: 3, 4 and 5 (small changes), 6, then 1 (the
largest) with 8.

**Fixed** on branch `fix-performance-review-2026-12-23`: 1 (with 8), 3, 4, 5 and 6, each with
tests. The gains were not measured again.

| # | Result | Why |
|---|---|---|
| 1 | **Fixed** (Worth, Major) | About 37 ms of frozen window per tab, on every new tab and every saved one |
| 2 | Not worth | Needs another instance stuck on the lock; the normal load takes 1 to 12 ms |
| 3 | **Fixed** (Worth, lowered to Minor) | Repeats while Claude Code works, but each redraw is about 1 ms |
| 4 | **Fixed** (Worth, Minor) | The explorer more than doubles the cost of every frame |
| 5 | **Fixed** (Worth for Merge Requests only) | 7 ms per frame with 100 rows, 27 ms with 300 |
| 6 | **Fixed** (Worth, Minor) | Redraws and git runs repeat while files are written, with nothing to show |
| 7 | Not worth | Partly wrong; the rest is one or two frames per key typed |
| 8 | **Fixed** with Problem 1 | 1.5 ms per tab |
| 9 | Not worth | 12 to 15 ms, once, on Select All with a full scrollback |
| 10 | Not worth | 8 ms; slow only with an unreachable network folder in PATH |
| 11 | Not worth | 10 ms, once per start |
| 12 | Not worth | At most 0.12 ms per frame |

Measurements: release builds on one Windows 11 machine. Frame times come from tests drawing a real
`WorkspaceView` or page (1600 x 1000) on GPUI's test platform, which does not shape text or use the
GPU, so real frames cost more.

## Worth fixing

### Major

**Problem 1: [Major] [Worth] [M] `crates/app/src/workspace_view.rs:1127-1129` - Every tab's process
is started on the UI thread, and at boot all of them before the first frame**

```rust
let (layout, selected) = state.layout.filter_map_selected(state.selected, |saved| {
    let spec = tabs_file::launch_spec(&saved);
    match self.spawn_tab(spec.clone(), saved.meta, window, cx) {
```

- **Cause:** `restore` runs while the window is built and calls `Session::spawn` for each saved
  tab in turn, hidden ones included. `start_session` (735-781) does the same for a new tab.
- **Measured:** 28 to 55 ms per `Session::spawn`, so 0.32 to 0.43 s for 10, over 6 runs with
  `cmd.exe` and `powershell.exe`. The first review's 3.3 s for 10 (up to 938 ms each) was not
  reproduced; that machine was probably busy.
- **Effect:** the `tabs.json` on this machine holds 24 tabs, so about 0.9 s before the window shows,
  more on a busy machine. Each new tab freezes the whole window for 2 or 3 frames.
- **Fix:** create the pty and process in `cx.background_spawn` and show the tab as "Starting…"
  until the session arrives. At boot, start the selected tab first, then the others. Handle a tab
  closed or a start that fails meanwhile. This is the largest part of the backlog item "Open the
  window without waiting on startup work".
- **Include Problem 8** (`crates/app/src/hooks.rs:205-236`): each shell tab also writes the Copilot
  plugin folder first (two folders, two files). It takes 1.5 ms, too little to fix alone, but it is
  disk work on the UI thread and belongs in the same background step.

### Minor

**Problem 3: [Minor, was Major] [Worth] `crates/app/src/terminal_view.rs:1046-1049` - Each title
change redraws the window and reads git, even for a hidden tab**

```rust
SessionEvent::TitleChanged(title) => {
    self.title = title;
    self.refresh_location_and_notify(cx);
}
```

- **Trigger:** Claude Code animates its title while it works (`docs/features.md:207`), so this
  repeats in every working tab. Nothing upstream drops a title equal to the last one. The rate was not
  measured.
- **Effect:** each event searches for `.git` and reads `HEAD` in the background, syncs the
  explorer and redraws the window. A tab with a custom name does it for a title nobody sees.
- **Why Minor:** the git read is off the UI thread and a redraw is about 1 ms, so nothing freezes.
  It is repeated work for nothing, multiplied by the number of working tabs.
- **Fix:** return when the title is unchanged. When it changed, redraw only if it is shown (no
  custom name).
- **Careful:** for shells the title change is how the app notices `cd` and `git checkout`
  (comment on `refresh_location_and_notify`), so keep the location read there. Agent tabs already
  refresh it on status changes.

**Problem 4: [Minor] [Worth] [M] `crates/app/src/workspace_view.rs:2550` - The file explorer is not a
cached view**

- **Effect:** `.child(self.explorer.clone())` rebuilds the visible rows on every terminal frame,
  spinner tick and sidebar hover. The terminal (2892) and the viewer (2920) are cached, and
  `crates/app/CLAUDE.md` asks for the same here.
- **Measured:** a frame takes 0.4 ms without the explorer and 0.9 to 1.0 ms with it (60 files).
- **Fix:** `.cached(StyleRefinement::default().size_full())`. `set_root` already notifies when
  the "cd" availability changes. Check the rename field, the open menu, the panel opacity setting, and
  `left_editor`, which since `35cecb5` runs in `render` and needs a frame when focus moves.

**Problem 5: [Minor] [Worth, Merge Requests page only] [M] `crates/app/src/workspace_view.rs:2910` -
The Merge Requests page is not cached**

- **Effect:** while the page shows, each spinner tick (4 per second) and each `TabChanged` of any tab
  rebuilds it. Its list is not virtualized (`merge_requests_page/list.rs:162-275`) and holds every
  open merge request of the subscribed projects, except other people's drafts.
- **Measured:** 1.1 ms per frame with 20 rows, 7.4 ms with 100, 27 ms with 300. With 300 rows that
  is more than a 60 Hz frame, several times a second.
- **Fix:** cache the page. It already notifies itself for the settings, tokens and poller; check
  the ages and snooze times, which come from the clock. Virtualizing the list would also help
  the page's own redraws (hover, selection), but is a larger change.
- **Not the Git page** (2909): its lists are virtualized, so a rebuild is cheap, and caching it
  needs new notifications (font, diff colors) for little gain.

**Problem 6: [Minor] [Worth] `crates/app/src/file_explorer.rs:225-241` - Any write in an open folder
redraws the window**

- **Cause:** `reread` always ends in `refresh`, which rebuilds the tree and notifies, before knowing
  whether the listing changed. `set_listing` does compare. Only expanded folders are watched, but
  saving an existing file there is enough.
- **Effect:** a build or agent writing files causes up to 10 redraws per second (`CHANGE_BATCH`),
  and `git status` runs again 300 ms after each run ends, which is heavy in a large repository.
- **Fix:** in the `reread` path, notify only when the rows changed. Lengthen the pause between
  `git status` runs when the last one was slow.
- **Careful:** other callers of `refresh` change what is drawn without changing the rows (selection,
  rename field), so they must still notify.

## Not worth fixing

**Problem 2: `crates/workspace-model/src/history.rs:479` - Startup waits without limit for the
history lock.** True, but it takes another instance suspended or stuck in the few milliseconds it
holds the lock; a crashed one releases it. The normal load is 1 ms, 12 ms the first time (105 KB,
this machine's real history). Loading in the background would need merging with commands recorded
meanwhile, which is more risk than the problem.

**Problem 7: `crates/term-core/src/search.rs:156-171` - Terminal search scans the whole scrollback on
the UI thread.** Partly wrong: next/previous does not scan again when nothing is stale (0.001 ms
measured), because `refresh_now` only skips the wait between rebuilds. A scan does take 16 to 30 ms
with a full scrollback, but that is one or two frames per key typed, and output is already limited
to 5 scans a second. A debounce would delay every search to save that.

**Problem 9: `crates/term-core/src/session.rs:584-618` - Selecting builds a text that Windows throws
away.** True, but the 12 to 15 ms need Select All on a full scrollback, once per action. A mouse
selection is usually a few lines.

**Problem 10: `crates/app/src/launcher.rs:486-494` - Program search probes PATH before the window
opens.** 8 ms on local disks. The slow case needs an unreachable network folder in PATH, and the
backlog item on startup already lists it.

**Problem 11: `crates/app/src/hooks.rs:334` - Startup lists the whole temp folder.** 9 to 11 ms for
19,430 entries, once. Not noticeable next to Problem 1; the same backlog item covers it.

**Problem 12: `crates/app/src/terminal_element.rs:1025` - Each cell scans its whole batch again.**
0.14 ms instead of 0.02 ms per frame in the worst case (200 x 50, every cell filled, one style).

## Already recorded elsewhere

Not counted above:

- [combined-review.md](combined-review.md): Performance 2 (whole-window redraw; Problems 3 to 6 are
  what makes it frequent), 6 (path checks, settings save, rename and create on the UI thread), 7
  (up to seven terminal locks per frame), 8 (one shaped line per non-ASCII cell), 9 (scrollback
  memory).
- [rust-review-2026-12-23.md](rust-review-2026-12-23.md): Problems 10, 33 and 44.

## Checked, no problem found

- Output is coalesced, and hidden tabs do not redraw for it.
- Resizing with a full scrollback: about 2 ms per column step, 12 ms at worst **[M]**.
- Explorer, Git status and diff lists are virtualized; file reads, diffs, GitLab calls and
  performance counters run off the UI thread.
- Tabs and history are written by worker threads; closing a session does not block.

## Limits

- The `remote` crate, the settings page and the command palette were only skimmed.
- Opening a large file (up to 2 MB) sets the editor's text on the UI thread; its cost was not
  measured.
- Next measurement worth making: the timing log of the backlog item, for boot phases in the
  running app.
