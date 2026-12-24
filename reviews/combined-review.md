# Combined review (open items)

Merged on 2026-12-01 from every file that was in `reviews/`: `claude-tab-lag.md`,
`code-review.md` (2026-10-24), `fable_review.md` (2026-11-09), `gpui-kit-0.10-upgrade.md`
(2026-11-25), `headless-ui-tests.md`, `performance-review.md` (2026-11-12),
`rust-review-2026-11-20.md` with its verification, `rust-review-2026-11-21-backlog.md`,
`ux-review.md` (2026-11-12) and `rust-review-2026-12-01.md`. The originals are in git history.

Duplicates are merged into one entry, and items fixed since are listed only under "Resolved".
"Built" was checked with a quick look at the code on 2026-12-01 (main after `c9e9bfa`); the
other open items were not re-checked line by line. Items keep their source IDs (UX `#N` / `F` /
`E` / `M`, Performance N, gpui-kit N) because planning/backlog.md and other docs refer to them.

## Contents

1. Claude tab lag (investigation)
2. Performance
3. Correctness leftovers
4. gpui-kit 0.10 upgrade: to check
5. UX/UI
6. Headless UI tests (proposal)
7. Resolved
8. Confirmed but unlikely (Rust review 2026-12-23)

## 1. Claude tab lag (investigation, backlog "Bugs")

**Symptom.** In a Claude Code tab, selecting text and typing show 2–3 s late, then catch up; other
tabs still respond.

**What it means.** With `"tui": "fullscreen"` Claude Code turns on mouse reporting, so the app
forwards the mouse (`pointer.rs`, `mouse::is_reporting_to_program`) and draws no selection; on
Windows "the text is copied" is Claude's own OSC 52. Both symptoms are the same round trip
input → pty → Claude → output → paint. The delay is in one of:

- **(a)** the app writing input to the pty;
- **(b)** Claude Code or the Windows console host (inbox `conhost.exe`, no `conpty.dll` shipped);
- **(c)** the app reading the output and painting it;
- **(d)** the app's main thread being busy (then the whole window lags). Performance 2 is the
  remaining candidate here; Performance 7 doesn't apply to Claude tabs.

**Checked, clean (code reading):** per-wakeup work, the terminal lock (one `pty_read`, ≤64 KB, per
lease), wakeup re-arming, the shell-integration mark filter (off for Claude tabs), hooks
(~100 ms per `agentws-hook.exe` run, none fire on typing), git branch / explorer sync, CPU (~10 %
of a core with 8 Claude tabs).

**Found, doesn't explain it:** output may stall until the next input on Windows after a read
stopped at the 64 KB cap (`MAX_LOCKED_READ`; alacritty's pipe reader signals only after an empty
read). Would look like "frozen until I press a key". Test: one burst over 64 KB, a pause, a
marker line, no input.

**Next steps.**
1. Shift test: when it lags, Shift-drag (the app draws that selection). Instant → (a)/(b)/(c);
   late too → (d).
2. Same conversation in Windows Terminal (`claude --resume`), fullscreen on. Lags there too →
   Claude Code or the machine.
3. Timing log behind an environment variable, written to the config folder: `Session::write` and
   the pty write; each `pty_read` (bytes, duration, hit the cap); wakeup received, paint
   start/end; any main-thread step over 50 ms. Build this before the sidebar half of
   Performance 2.

## 2. Performance

Code reading only (2026-11-12), nothing profiled. The rules for new code are in
`crates/app/CLAUDE.md`; Performance 6 and 7 are the code that doesn't follow them yet.

### Performance 2: [Medium] the whole window redraws for any change
`workspace_view.rs` (`impl Render for WorkspaceView`). Any notify outside the cached views
(terminal, file viewer) redraws from the root: a terminal frame rebuilds the title bar and every
sidebar row. Fix: extract the sidebar (`render_sidebar`) into a cached entity, only if the timing
log (section 1) shows it matters.

### Performance 6: [Low] small path checks and file writes on the UI thread
One check or write each, on a user action; slow only on network, WSL or hung mounts.
- Markdown link click: `is_file` / `is_dir` / `exists` (`FileViewer::open_link`).
- Settings save: `settings_file::is_file` canonicalizes two paths.
- Explorer `canonicalize` (`file_explorer.rs`, around line 306).
- Explorer rename and create (`file_explorer.rs`; trash and delete already use
  `background_spawn`).
- `tabs_state.rs`: `is_dir` up every ancestor of each tab's folder at restore.

Fix: leave unless network or WSL folders are common; rename/create can move to
`background_spawn` like trash.

### Performance 7: [Low] up to seven terminal locks per frame in a shell tab
`history_popup.rs`, `terminal_element.rs`: `refresh_history`, `render_history_popup`,
`history_suggestion` and `restored_suggestion` each call `prompt_input` (and `popup_placement`
reads `display_offset`), besides the `take_snapshot` lock. Each can wait for one 64 KB parse
under heavy output. Shell tabs only. Fix: read the prompt input once in `take_snapshot`.

### Performance 8: [Low] one shaped line per non-ASCII cell
`terminal_element.rs`: only ASCII cells batch, so a 200-column `─` rule is 200 `shape_line`
calls and paints per frame. Fix: merge runs of the same single-width character or cache shaped
glyphs; measure first (fallback-font advance may not match the cell width; GPUI's line cache may
already absorb it).

### Performance 9 = UX E2: [Low] scrollback is fixed at 10,000 lines, no control
`term-core/src/session.rs` uses `term::Config::default()`. At ~24 bytes per cell (unverified), a
full 200-column history is ~48 MB per tab. Search can't reach evicted output; there is no key for
top/bottom (only Shift+PageUp/PageDown). Fix: a "Scrollback lines" setting (say what a line
costs, maybe lower for alternate-screen agent tabs) and Shift+Home / Shift+End. (Clear
scrollback is built.)

## 3. Correctness leftovers

From the Rust reviews and the 2026-10-24 code review; everything else they found is fixed
(section 7).

- **Duplicate session kind in hover cards** (code review #2). `tab_card.rs` builds `kind_label`
  from `launcher::default_name` without comparing it with the shown name, so a default-named
  agent can show "Claude Code" twice. Suppress the label when it equals the name (keep the icon
  and different custom names); test both. Not re-checked on screen.
- **`TabsState::to_json` panics** on a non-UTF-8 folder (`tabs_state.rs`,
  `expect("tabs state serializes")`); guarded by the app today. Map to `io::Error`.
- **Test gaps** (2026-11-21 M2, not re-checked): the branch picker's dirty-tree test
  (`git_page/branch_picker/tests.rs`) uses `SwitchPlan::Nothing`, which never emits, so it would
  pass without `switch_blocker()` (use `SwitchPlan::Run` and assert the notification);
  `chorded_presses_report_every_release` doesn't cover a drag between the releases.
- **Known limitation, documented:** snapshots don't restore the scroll region (DECSTBM),
  in `docs/known-limitations.md`.

Not worth doing (verification of 2026-11-20): `status.rs` lossy non-UTF-8 pathspecs (fails
safely), git runner reader-thread leak (bounded), pty drop on the UI thread after a failed spawn
(fd exhaustion only), `settings_pane.rs` `reload` on open.

## 4. gpui-kit 0.10 upgrade: to check

From diffing gpui-kit 0.7.3 → 0.10.0 (taffy 0.13 → 0.15, gpui-pre 0.3.12) against the app's use;
none was checked in the running app. Fixed already: settings sliders collapsing to their thumb.
Rule to remember: `flex_1()` + a fixed size inside a content-sized parent ignores the size, and
percentage sizes along a content-sized parent's main axis no longer resolve.

- **gpui-kit 1: redraws capped at ~30 fps** in an unfocused window and on Windows low power
  (`FramePacer`, `low_power_frame_interval`). Affects background-window output and the sidebar
  pulse. Option: `low_power_frame_interval: None` in `main.rs` `WindowOptions` (unknown whether
  it lifts the unfocused cap).
- **gpui-kit 2: shortcut chips may no longer wrap** (`settings_page/keyboard.rs`, `flex_wrap` row
  in a content-sized column). Check 3–4 shortcuts on one action in a narrow window; fix with a
  `max_w`. Lower risk: the file viewer search bar.
- **gpui-kit 3: Windows scrollbars show on hover** (auto-hide now maps to `Hover`, off to
  `Always`): settings page, branch picker, long menus. Old behavior:
  `Theme::set_scrollbar_mode(ScrollbarMode::Scrolling, cx)` after init and on system changes.
- **gpui-kit 4: settings page navigation:** the nav highlight follows scroll; clicking the shown
  page's title folds its groups; Escape clears a non-empty search; "No results" panel.
- **gpui-kit 5: file viewer and Markdown:** tabs drawn to tab stops (check caret placement);
  Markdown table rows highlight on hover (a redraw each); `set_text` clears the selection on
  reload; spaces collapse, short table rows unpadded, reference images render (About dialog
  too); Ctrl+Enter in a multi-line input always submits (the file editor no longer inserts a
  line).
- Minor, probably fine: 250 ms dialog close animation; submenu flipping; dropdowns open at the
  checked item; tooltips stay hidden after a click; 1 px caret; touch pans scroll the terminal
  (or send wheel reports); right-click menus run first and stop propagation; `PopoverContent`
  key context; `Label` duplicate-id panic in debug with a screen reader; cached viewer key
  includes opacity; `InputEditsEvent` before each `Change`.

## 5. UX/UI

Merged UX reviews of 2026-10-25 (live screenshots under Xvfb) and 2026-11-11 (docs and code
only). Impact / cost: S under a day, M a few days, L more. "User" = needs the user's decision.
The small fixes #4, #8, #25, #28, #29 are already items in planning/backlog.md; #19 is in
planning/ideas.md.

**Verdict (2026-11-11), what's left:** (1) losing work silently: the agent's last screen (F4),
remote sessions ended on close (F7); (2) attention stops at the window edge beyond the taskbar
flash (#11 steps 2–3) and remote tabs have no status (F8, M3); (3) terminal comforts: scrollback
control, prompt navigation (E2, E3); (4) nothing explains the app from inside (E6, F10);
(5) the spec says "panes" but one terminal shows at a time (M1).

| ID | Area | Suggestion | Impact | Cost | User |
|---|---|---|---|---|---|
| M1 | Layout | Split panes: a minimal one, or take them out of the spec | High | L | yes |
| #3 | Layout | Resizable sidebar, saved like the explorer width | Medium | M | no |
| #4 | Sidebar | Name shell tabs by command / folder (in backlog) | High | S | decided |
| #5 | Sidebar | Group rail so membership is visible | Medium | S | no |
| #7 | Sidebar | Compact row density | Medium | M | yes |
| #8 | Sidebar | Label the hover card's `+N` (in backlog) | Low | S | no |
| #10 | Sidebar | Prompt redraws shouldn't count as "Recent output" (unverified) | Low | S | no |
| #11 | Attention | OS notification and sound when unfocused (flash is built) | High | S-M | yes |
| #12 | Attention | Window title follows the selected tab and attention count | Medium | S | no |
| #16 | Errors | Say when a folder can't be watched | Low | S | no |
| F4 | Agents | Keep the agent's last screen when its tab goes on as a shell | High | M | yes |
| #18 | Terminal | Close a shell tab on a clean `exit` | Medium | S | yes |
| #19 | Terminal | One-time "Hold Shift to select" hint (in ideas) | Low | S | no |
| E2 | Terminal | Scrollback size, Shift+Home/End (= Performance 9) | Medium | S | no |
| E3 | Terminal | Jump to previous / next prompt; copy last command's output | Medium | S-M | no |
| #20 | Tabs | Reopen closed tab | Medium | M | yes |
| E7 | Launch | Custom entries in the `+` menu | Medium | M | no |
| F7 | Remote | Closing a remote tab: Detach or End | High | M | yes |
| F8 | Remote | Say on the tab that status isn't available for remote tabs | Medium | S | no |
| M3 | Remote | Agent status for remote tabs (in backlog), before operator tools | High | L | no |
| #23 | Explorer | Keyboard navigation in the file tree | Medium | M | no |
| M5 | Files | Quick open in the command palette | Medium | M | no |
| #25 | Settings | Narrow settings nav, inputs inside the row (in backlog) | Medium | S | no |
| #26 | Settings | One-sentence row descriptions | Medium | M | no |
| #27 | Settings | Say when the font family isn't installed | Medium | S | no |
| #28 | Settings | Wording fixes (in backlog) | Low | S | no |
| E8 | Appearance | UI text size; follow the OS theme; cursor shape and blink; reduced motion | Medium | S-M | no |
| E9 | Settings | Apply `settings.json` edits when the file changes | Low | S | no |
| E10 | Copilot | Install the mode extension from Settings | Low | S | no |
| #29 | Shortcuts | Shortcut hints in menus/tooltips; "Copy title" (in backlog) | Low | S | no |
| #30 | Shortcuts | `TogglePin`, `MoveTabUp`, `MoveTabDown` actions | Medium | S | no |
| #31 | Shortcuts | Ctrl+9 selects the last tab | Low | S | yes |
| #32 | Title bar | Drop the `i` About button | Low | S | yes |
| E6 | Onboarding | First-run tips and a status legend | Medium | S | no |
| F10 | Docs | Split the README; fix contradictions | Medium | S-M | no |
| M4 | Updates | "Check for updates" on the About page, on click | Medium | S-M | yes |
| #33 | A11y | Give Running a shape, not only teal | Low | S | no |
| #34 | A11y | Left accent bar on the selected row | Low | S | no |

### Layout

- **M1. Split panes.** docs/features.md says "split panes" and "tabs and panes", the README "side
  by side"; one terminal shows at a time. Smallest useful version: one vertical split showing
  the selected tab plus one "kept visible" tab, no nesting; the sidebar stays the session list.
  Decision: build that, or remove panes from the spec and README.
- **#3. Resizable sidebar.** Fixed 240 px (`SIDEBAR_WIDTH`); titles truncate after ~16
  characters; 37 % of a 640 px window. The explorer's 6 px edge strip, 180–400 px, double-click
  resets, saved as `sidebar_width`. Hover cards and the drag preview must follow the live width.

### Sidebar and tab rows

- **#4. Shell tab names** (backlog; docs/ux-decisions.md "Shell tab names").
- **#5. Group rail.** Grouped rows differ only by a 12 px indent. A 2 px line from the header to
  the group's last row in the group's color; nothing when collapsed; matched rows only in search.
- **#7. Compact rows.** 57 px rows, ~12 tabs at 800 px. "Row density: Comfortable / Compact" on
  Appearance; compact is one 32 px line. Contradicts features.md "branch under its name".
- **#8.** "+5" → "+5 lines" (backlog).
- **#10. "Recent output" at a prompt** (unverified): in integrated shells, output between the
  `D`/`A` and `B` marks shouldn't refresh Active.

### Status and attention

- **#11. Reach the user outside the window.** Step 1, `request_attention` (taskbar flash), is
  built. Left: (2) OS notifications (`App::show_system_notification`, works on Wayland) behind
  their own switch; (3) sound (planning/ideas.md, parked on ALSA). Needs defaults from the user.
- **#12. Window title** "<tab name> — Agent Workspace", "(2) " prefix while tabs need attention;
  set on selection, rename and status change only. Not re-checked whether built.
- **#16. Folder can't be watched:** a watcher error only logs; show a muted "Not following
  changes" caption with a refresh button in the explorer / viewer header.

### Agents, terminal and tabs

- **F4. Agent's last screen.** When an agent exits with 0, the fallback shell replaces its screen
  (final summary, cost, `claude --resume` hint). Start the shell below the last output, or print
  the last screen into the new session. Changes a README design decision. (A failed agent
  already keeps its screen.)
- **#18. Close a shell tab on a clean `exit`**, keep the bar (with Restart) on nonzero.
- **#19. "Hold Shift to select" hint** (ideas).
- **E3. Prompt marks for navigation:** Ctrl+Shift+Up/Down to the previous/next prompt; "Copy
  output of last command" in the terminal menu.
- **#20. Reopen closed tab:** keep the last 10 closed tabs' `tabs.json` entries in memory; entry
  at the bottom of the `+` menu and an unbound `ReopenClosedTab` action.
- **E7. Custom `+` menu entries:** a `launchers` list in `settings.json` (name, base launcher or
  command, arguments, folder, icon), saved in `tabs.json` by id. Overlaps the backlog's
  per-shell icon item.

### Remote

- **F7.** docs/remote.md promises tmux-like sessions, but closing the app ends them. Ask "End
  the session on <host>" / "Leave it running"; list left sessions in the host's `+` submenu.
  Ship with the backlog's remote Restore item.
- **F8.** Until M3, the hover card says "Status isn't available for remote tabs yet"; check that
  a remote bell still raises Needs attention.
- **M3.** Agent status for remote tabs should come before client counts and `show`.

### Explorer and files

- **#23. Keyboard navigation:** Up/Down, Right/Left expand/collapse, Enter opens, F2, Delete,
  Shift+F10 / Menu key; visible focus row; the explorer shortcut focuses it, Esc returns.
- **M5. Quick open:** a file mode in the command palette, fuzzy under the tab's folder,
  skipping git-ignored entries, read off the UI thread.

### Settings and appearance

- **#25, #28** (backlog).
- **#26.** One sentence per row (what it does + what off means); details in a tooltip.
- **#27.** A missing font family falls back silently: caption "Not installed; using …", later a
  dropdown of installed monospace fonts.
- **E8.** "Interface size" (rem); "System" theme following the OS; cursor shape and blink (blink
  off by default, tied to Activity animations); start with animations off when the OS asks for
  reduced motion.
- **E9.** Watch `settings.json` and apply hand edits (today only on opening the settings page or
  saving in the viewer).
- **E10.** Settings → Terminal row "Not installed / Installed / Older version" with Install /
  Remove for the Copilot extension (today copied by hand after every update).

### Shortcuts and discoverability

- **#29** (backlog).
- **#30.** Pin and move are `TabCommand`s only, so they can't be bound or called from the
  palette. Add `TogglePin`, `MoveTabUp`, `MoveTabDown`; Ctrl+Shift+PageUp/PageDown for move.
- **#31.** Ctrl+9 = last tab (Chrome, VS Code, Windows Terminal); today the 9th.
- **#32.** The title bar `i` button (`about.rs`) duplicates Settings → About.
- **E6.** One-time "Getting started" card; a status legend (About page or `?` by the attention
  button); disabled agents in `+` say how to install; pointer to the Keyboard page.
- **F10.** README is a builder's document: split into a short README (screenshot, install, quick
  start, key shortcuts) and `docs/user-guide.md`. Contradictions to re-check: product name
  ("Agent Workspace" vs "Bowarp" vs `agentws`); viewer width "not saved yet" vs saved; click vs
  Ctrl+click to open links; a stray "www.google.ca" in features.md; which shells follow `cd`.
- **M4.** "Check for updates" on the About page, one request on click; automatic check behind a
  switch that starts off.

### Accessibility

- **#33.** Working and Running are both 12 px dots; give Running an inner dot or ring.
- **#34.** A 2 px accent bar at the selected row's left edge.

### Suggested order

1. Backlog small fixes (#4, #29 + #28 + #8, #25), then #12 and #19.
2. Terminal comforts: E2, E3.
3. Attention beyond the flash: #11 steps 2–3.
4. Onboarding and docs: E6, F10.
5. Remote, as one theme: F8 now; F7 with Restore; M3 before the operator tools.
6. Worth doing: #30, #5 / #33 / #34, #16, F4.
7. Later: M1, #3, #23, M5, #20, E7, E8, E9, E10, M4, #7, #26, #27, #18, #31, #32, #10.

**Decisions for the user:** #7, #11 (notification and sound defaults), #18, #20, #31, #32, F4,
F7, M1, M4.

## 6. Headless UI tests (proposal)

Decided: Part A only; Part B deferred. The `app` crate has ~74 `#[gpui::test]`s that each repeat
the setup and drive `WorkspaceView` internals instead of what a user clicks.

- **A1. Shared fixture** `crates/app/src/test_support.rs`: `init_app(cx)` (gpui_kit, in-memory
  settings and history, terminal/workspace init, keyboard), `open_workspace(cx, tabs)` (window
  with a `Root`, `TabsWriter::for_test` reporting on a channel, no hooks), `shell_tab(script)`
  and `wait_for_exit`. Move existing tests onto it unchanged. (The tests no longer call the real
  `settings_file::init`.)
- **A2. Input helpers** by `.debug_selector` ids (existing: `sidebar-tab-{n}`, `explorer-row-{n}`,
  `settings-row`, …; add as needed): `click`, `right_click`, `drag`, `keys`, `tab_names`,
  `selected_tab`; an unknown id panics listing the frame's ids. They need `debug_assertions`,
  so such tests carry `#[cfg_attr(not(debug_assertions), ignore = "...")]`.
- **A3. First tests:** menus, tab drags, pin, groups, rename; new UI features use the helpers.

Limits: no pixels or window manager; pty tests are flaky under Wine; won't clear manual checks
that need Windows, real agents or a look at the screen.

**Part B, deferred:** an `automation`-feature local-socket server (`AGENTWS_AUTOMATION`,
`agentws-ctl`: `get_state`, `read_terminal`, `dispatch_action`, `type_text`, `send_keys`,
`wait_for`). The Xvfb harness already covers Linux; revisit if pipeline agents keep failing on
pixel coordinates or for Windows checks (a read-only first step costs about half).

## 7. Resolved

Fixed and confirmed in a later review or in the code; kept as one-liners so they aren't
reported again.

- **2026-12-01 Rust review:** all of Problems 1–18 (Discard All on an empty index, failed
  settings save undone by reload, non-UTF-8 and relative start arguments, orphan remote spawn,
  search match jumping on scroll, Windows pipe squatting and peer check, folder watches on the UI
  thread, `list` title column, failed watches never retried, reused pid in `tabs.lock`, daemon
  accept backoff, stuck mouse report after `hide()`, silent shell-integration failure, Debug path
  in "Open externally?", reftable ".invalid" branch).
- **2026-11-21 backlog review:** H1 remote host field edits lost, H2 reused session id after a
  failed start, H3 `file://<hostname>` and `file://C:/` links, M1 hidden `cd` into a program,
  M3 `cd` file left behind, L1–L12 (TabReader `seen`, `thread::Builder`, accept before peer
  check, cell size clamp, `SessionInfo` reservation, watchdog race, picker on current branch,
  picker left open, doc line, FIFO swap, remote filter in branch switch, DECSTBM documented).
- **2026-11-20 whole-workspace review:** H1 proxy socket owner; M2 size clamp and connection
  guard; M3 connect watchdog; M4 Discard all scope; M5 `index.lock`; M6 FIFO/device reads; M7
  `file://host` guard; M8 Markdown scheme allowlist; M9 one bad tab loses all; M10 tests reading
  the real settings; M11 remote host by value; M12 Clear history; M13 >16 MiB paste; M14 stuck
  Active; M15 scroll bar press; M16 origin-mode cursor; M17 hooks and hidden-cd disk work; and the
  Low table (resize lock, poisoned lock, ipc spin/token/cut lines, predictable names, resume ids
  starting with `-`, chorded releases, wide-char spacers in links, git row index, `trim_end`,
  runner comment, `marks`, fish quoting, `sync_all`, empty lock file, `tab_history`, Windows
  hook quoting, sweep `?`, backdrop retry, zsh quoting, atomic script rewrite, watcher dedup,
  `current_exe` cached).
- **2026-11-09 review:** 1 remote session leak (`Weak` fan-out), 2 Ctrl+hover UNC paths (network
  paths refused, lookup off the UI thread), 3 oversized snapshot frame, 4 directory
  links/junctions delete on Windows, 5 `notification_type` through `token()`; its stderr-only
  startup and shell-integration errors (UX #15, 2026-12-01 Problem 16).
- **2026-10-24 code review:** #1 last-command persistence off the UI thread (`TabsWriter`).
- **Performance:** search rescan per frame, location and explorer reads, change colors, viewer
  reads and saves (1, 3, 4), watcher path resolution (5), viewer cached (2, viewer half),
  `[profile.release]` (10).
- **UX built:** #1, #2 viewer width with a 480 px terminal minimum, #6 failed exit code, #9,
  #11 step 1 taskbar flash, #13, #14, #15 start failures in the window, #17 restart an exited
  tab, #21, #22, #24, E1 terminal right-click menu (with Clear scrollback), E4, E5, E11, F1–F3,
  F5 explorer trash, F6 multi-line paste warning, F9, `RenameTab`, `LastTab`; M2 merged into #11.

## 8. Confirmed but unlikely (Rust review 2026-12-23)

Moved here on 2026-12-23 from [rust-review-2026-12-23.md](rust-review-2026-12-23.md), with their
original numbers. Each was checked against the source, but needs an unusual trigger. **[R]** means
the failure was reproduced outside the app. Problems 1, 2, 4, 18 and 47 lose work when they do
happen.

### Major

**Problem 1: [Major] [R] `crates/workspace-model/src/git/actions.rs:162-166, 187-190` - Discarding a
deleted file destroys the folder that replaced it**

- **Trigger:** tracked `foo` is replaced by a folder `foo/`, and the `D foo` row is discarded.
  "Discard all" does the same.
- **Effect:** `git restore` deletes the whole folder, including untracked and ignored files, and
  exits 0. The prompt only mentions `foo`.
- **Fix:** before restoring, refuse or warn when a tracked path is now a directory.

**Problem 2: [Major] [R] `crates/app/src/file_explorer.rs:1333, 1462` - Renaming a symlink to its
target's name destroys the target (Windows)**

- **Cause:** `same_entry` follows the link, so the no-replace check is skipped.
- **Effect:** the real file is replaced by a link to itself, and the UI reports success.
- **Fix:** take that path only when the two names differ by case alone.

**Problem 4: [Major] `crates/workspace-model/src/settings.rs:656` - After one failed save, newer
edits on disk are overwritten**

- **Cause:** `Loaded(_) if self.save_error.is_some()` discards the good file, and the next
  `update` writes the old in-memory settings.
- **Effect:** hand edits or another instance's changes since the failure are lost.
- **Fix:** take the file and re-apply only the keys that failed to save.

**Problem 7: [Major] [R] `crates/workspace-model/src/file_view.rs:221, 242-245` - A small nested
JSON file exhausts memory**

- **Cause:** indentation grows with the square of the depth, and `IgnoredAny` has no depth limit.
- **Effect:** 40 KB of brackets produces 800 MB. About 200 KB would need 20 GB (calculated), which
  would abort the app and every tab.
- **Fix:** cap the depth or the output size and fall back to the source view.

**Problem 12: [Major] [R] `crates/term-core/src/session.rs:292-303`,
`crates/term-core/src/mirror.rs:74-86` - An unfinished synchronized update freezes a remote tab**

- **Trigger:** a program dies between `?2026h` and `?2026l`.
- **Effect:** nothing more shows, including after a reconnect. Local tabs recover after 150 ms, but
  the remote path never calls `stop_sync`.
- **Fix:** end an expired update with a one-shot timer.

### Minor

- **Problem 18:** [R] `crates/workspace-model/src/git/actions.rs:157-166` - Discarding a
  `git add -N` file leaves it empty.
- **Problem 20:** `crates/app/src/git_page/line_staging.rs:284-298` - If the diff refreshes while
  its right-click menu is open, the menu can stage other lines. Capture the target lines when it
  opens.
- **Problem 22:** [R] `crates/app/src/git_page.rs:775-781` - Pressing Space twice on a deleted file
  shows a false error. Ignore the key while `running`.
- **Problem 26:** `crates/app/src/tabs_file.rs:57` - Failed `tabs.json` saves go only to stderr,
  which Windows release builds don't have.
- **Problem 31:** `crates/remote/src/server.rs:775` - With no folder given, sessions start in the
  daemon's folder, not the documented home folder. The two differ only when `agentws-server` was
  started by hand from another folder (over ssh it starts in home). Fix with Problem 11.
- **Problem 35:** `crates/term-core/src/prompt.rs:698-702` - Suggestions and command recording stop
  after a program dies during a synchronized update.
- **Problem 38:** `crates/app/src/terminal_view.rs:806-814` - `hide()` leaves a scroll bar drag
  active, so the terminal follows the mouse on return.
- **Problem 45:** `crates/app/src/file_viewer.rs:754` - A file that becomes too large, binary or
  unreadable keeps showing its old text with no sign.
- **Problem 47:** `crates/app/src/file_viewer.rs:654-663` - Text typed during a slow save is lost
  when the viewer then moves on.
- **Problem 48:** `crates/app/src/file_explorer.rs:541-569` - Constant changes keep restarting a
  slow folder read, so it may never finish.
- **Problem 52:** `crates/app/src/settings_page/merge_requests.rs:400` - A hand-edited `gitlab_url`
  with a trailing slash isn't normalized, so its token and subscriptions aren't found.
- **Problem 57:** `crates/app/src/settings_page.rs:1409` - Leaving an unedited text field writes its
  old value over a newer one on disk.
- **Problem 59:** `crates/app/src/launcher.rs:487` - An empty `PATH` entry can pick a program from
  the current folder. Skip non-absolute entries.
- **Problem 62:** [R] `scripts/ci-code-changed.sh:24` - Moving a code file into `docs/` counts as
  docs only, so CI is skipped. Add `--no-renames`.
