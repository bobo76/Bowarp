# Agent Workspace - Backlog

Work to do, in order within each section. The target is [FEATURES.md](FEATURES.md); built
features waiting for a manual check are in [MANUAL-CHECKS.md](MANUAL-CHECKS.md); ideas not
committed to are in [IDEAS.md](IDEAS.md); limitations of built features are in
[docs/known-limitations.md](docs/known-limitations.md).

## Backlog

### General

- Tests that need a session but not its program: build the `Session` without spawning a
  ConPTY child, then drop the Windows `ignore` from
  `search_shortcuts_keep_input_out_of_the_program`,
  `duplicate_shortcut_does_not_send_eof_to_the_original_terminal` and
  `settings_toggle_focuses_then_closes_and_restores_the_terminal`. On a loaded Windows CI runner
  the child's exit sometimes isn't reported within 30 s, failing the test.
- Cache the active TerminalView (`.cached(...)`) so sidebar animation frames and other
  WorkspaceView re-renders don't re-render the terminal; every input the view shows (focus,
  resize, selection, session wakeup) must notify it; check with Xvfb.
- File explorer drag and drop: drag a file or folder onto another folder (or a root) to move
  it there, with the drop target highlighted while hovered; a name clash asks before
  replacing, and a folder can't be dropped into itself or its children. Dropping onto the
  terminal types the quoted path (`file_tree::quote_path`) instead. Files dropped from the
  system file manager onto a folder are copied there. The tree and an open viewer follow the
  moved file; moves run in the background like Delete.
- OpenAI Codex CLI as an agent like Claude Code and Copilot CLI (the other agents are under
  "More agents" below): found on `PATH` with the id `codex`, an icon and a `+` menu entry, a
  launch arguments setting, restored from `tabs.json`, and typed `codex` running in place in
  shell tabs. Agent status (Working / Waiting / Ready for review) from Codex's hooks or its
  `notify` program (turn complete only; look for newer hooks) through `agentws-hook`, set per
  tab and never written into the user's `~/.codex/config.toml`; OSC 9;4 progress or the title
  where events are missing, the gaps listed in docs/known-limitations.md.
- Agent status switch for agent tabs, "Agent status" (on), the parent of "Agent status for
  agents typed at the prompt" (shown disabled under it). Off: new Claude Code and Copilot
  tabs start without the generated `--settings` hooks and the plugin, and show "Recent
  activity" like a shell, with no Working / Waiting / Ready for review, toasts or attention
  requests. Applies to agents started afterwards; running ones keep theirs. The hook listener
  may still start (other features need it) but tells no tab anything.
- Background tab marks, switch "Bell and finished-command marks" (on): off means a bell, or a
  long command ending, in a tab that isn't selected leaves no mark. Merge with the planned
  "Long-command completion status" switch below, or keep that one under it; decide when
  building.

### UX review items

From [reviews/ux-review.md](reviews/ux-review.md) (#N are its item IDs), in order:

- Shell tab names (#4, docs/ux-decisions.md "Shell tab names"): a shell row shows the
  program's title (`user@host: ~/path`), so shells in different folders look the same. With
  shell integration, name the tab by the running command, else the folder's last component;
  the program title moves to the hover card. A custom name always wins; agent tabs keep their
  titles.

- Shortcut hints and wording (#29, #28, #8): "Close tab" shows Ctrl+Shift+W
  (`tab_menu.rs:124`); "Copy pane title" becomes "Copy title" (`tab_menu.rs:102`); "Close
  explorer" tooltip shows its key (`file_explorer.rs:866`); "Search tabs..." gets a tooltip
  with Ctrl+Shift+S; all through `shortcuts::with_shortcut` / `menu_label_with_hint`.
  "Bowarp's history" becomes "the command history" (`settings_page.rs:536`, `:572`); the
  inline suggestions description (`settings_page.rs:561`) says the last session's command is
  accepted with Right or End only (Tab doesn't take it); the Keyboard page's '"Copy" in
  settings.json.' line (`keyboard.rs:92`) moves to a tooltip. The hover card's bare "+5"
  (`sidebar.rs:994`, `:1113`) reads "+5 lines".
- Settings layout (#25): `SettingsView::sidebar_width(px(200.))` (`settings_page.rs`) and
  a max width on text inputs so the Font family field stays inside the content column.
- "Hold Shift to select" hint (#19): on the first drag in a mouse-reporting tab per run, an
  info toast "Hold Shift to select text". One flag.
- Hiding the sidebar (Ctrl+Shift+B) while the search field or a tab name editor has the
  keyboard leaves focus on an element no longer drawn (only the tab list itself hands the
  keyboard back, `toggle_sidebar` checks `is_focused`): check the whole sidebar
  (`contains_focused` plus the search input's focus handle) and focus the terminal.

### Features

- Long durations on the sidebar and hover card ("Running for", lap times such as "Working · 2m 14s"):
  - Under a day: as today (seconds kept).
  - A day or more: drop the seconds, add days ("1d 3h 12m").
  - A month or more (30 days): add months, drop the hours and minutes ("2mo 5d").
    One shared formatter in `workspace-model`, unit-tested at the boundaries (59 s, 1 d, 29 d 23 h,
    30 d), used by the row, the hover card and the group hover card.
- Long command finished in a shell tab: when a command that ran longer than a threshold
  (default 10 s, in the settings file) ends while its tab isn't selected, the tab is marked
  done, or failed when the OSC 133 `D` exit code isn't 0, until it is viewed. Needs shell
  integration. Same notification and sound as the agent notifications.
  Switch "Long-command completion status" (Notifications page, on): off means no Done/failed
  marks or notifications; command tracking stays for busy-close protection and the threshold
  setting is kept.
- File viewer search and replace: the rendered Markdown view's Ctrl+F bar
  (`file_viewer/search.rs`) also in the raw/source editor and rendered JSON (a switch between
  two views that search keeps the bar and re-runs the query, docs/ux-decisions.md "File viewer
  search"); Ctrl+H adds a replace field with Replace and Replace all in editable source mode.
  Replacements update the editor buffer and mark it unsaved, using the existing Save and
  unsaved-edit confirmation flow; read-only and rendered views only get search.
- File viewer close shortcut: Ctrl+Shift+X closes the selected tab's file viewer from
  either the terminal or the viewer, using the same unsaved-edit confirmation as its close
  button. Return focus to the terminal after closing; do nothing when no viewer is open.
- Zoom with Ctrl+scroll, like Windows Terminal: Ctrl+wheel up / down over the terminal makes
  the font bigger / smaller one point per notch (clamped, e.g. 6-48 pt), also Ctrl+= / Ctrl+-
  and Ctrl+0 to reset. Build on the existing terminal font-size setting, re-measuring cells
  and resizing the pty when zoom changes. The zoom is per tab: it changes
  only the tab under the mouse (or the focused one, for the keys), and a new tab starts at the
  settings size, which acts as the default zoom. Zooming never changes the setting and isn't
  saved (Ctrl+0 and a restart go back to the settings size). Ctrl+wheel is never sent to the
  program, even with mouse reporting on.
- New-tab folder picker (currently the selected tab's folder).
- Sidebar search: the filter/sort button from the
  [reference screenshot](docs/ui-reference/sidebar-hover-card.png).
- Configurable tab background color: a color picked per tab from the tab menu (a small
  palette plus "Default") that tints the tab's sidebar row and its terminal background; saved
  with the tab in `tabs.json` and restored. The terminal's foreground colors stay unchanged,
  so the palette must keep text readable in light and dark themes.
- Group hover card (today: the tab count and the Working / Waiting / Ready for review counts):
  - Running shell commands: "Working" counts only agent tabs (Claude Code / Copilot
    `TabStatus::Working`), so a group whose shells run a long command shows "Working: 0".
    `GroupSummary::running` is already counted (the collapsed header shows its chip) but
    `sidebar::group_card` never prints it. Add a "Running: N" line (or rename the lines so
    agent vs. shell is clear) and unit-test the summary for a mixed group.
  - One line per tab with kind icon, name, status and lap time ("Working · 2m 14s",
    "Running for 40s") and branch, in sidebar order; tabs that need attention (Waiting, Ready
    for review or failed) first.
  - Common folder or branch shown once in the header when every tab shares it.
  - Clicking a line selects that tab (expanding the group). The card ticks the lap times while
    it shows (`set_card_clock` for each working tab) and is built only while it shows; no
    card during a drag. Empty groups keep their basic zero-count card.
- Draw box-drawing and block characters procedurally; font glyphs leave small gaps between rows for heavy/double verticals (`┃`, `║`).
- Answer OSC 52 clipboard reads (`ESC ] 52;c;? BEL`): refused today by alacritty's default
  `Osc52::OnlyCopy`; writes are already stored.
- Report drags that leave the terminal area (GPUI only delivers moves while hovered).
- Working directory from OSC 7 (only useful for remote shells): `alacritty_terminal` does not
  parse it, but the pty reader wrapper (`term-core/src/prompt.rs`) could find it.
- Dependency updates, each on its own: `gpui-kit` 0.7.3 -> 0.8.0 (likely API changes in GPUI /
  `gpui-component`), `windows-registry` 0.6 -> 0.100 (its Rust 1.95 minimum is already the
  MSRV), `parking_lot` 0.13, `generic-array`.
- PowerShell: the integration writes the `C` mark on Enter even when PSReadLine only adds a
  line to an unfinished command (`if ($x) {`), so the tab shows Running while typing; write it
  only for accepted lines (needs a machine with pwsh to check).
- Configurable terminal icon: the icon for each launcher entry, picked from the bundled
  `LauncherIcon` set (Bash, PowerShell, Command Prompt, Zsh, Fish, Ubuntu, ...) and saved in
  the settings file (settings page row); it shows in the new-tab menu and on the sidebar row
  of every tab started from that entry (restored tabs included). "Automatic" keeps the
  current detection (`shell_icon` / `distro_icon` in `workspace-model/src/launcher_icon.rs`),
  e.g. for a wrapper script that `shell_icon` only sees as `Shell`.
- Prompt at the bottom ([reference](docs/ui-reference/revers_command_line_order.png)): in a
  shell tab the prompt stays on the last rows, the HISTORY panel (Up) opens just above it, and
  the earlier commands and their output sit above the panel. Today a new tab or `clear` puts
  the prompt at the top and the popup then opens below it. Shell tabs with shell integration
  only; the alternate screen (vim, less, an agent's TUI) and agent tabs draw as today. Steps:
  1. Bottom-anchored grid: while the rows below the cursor are empty, `terminal_element`
     draws the screen shifted down by that many rows (blank space at the top), so the prompt
     line is the last row. Selection, links, mouse reports, the IME box and the history popup
     use the same offset (one `row_offset` in the geometry). No pty resize, so output and
     `tput lines` are unchanged; scrollback and `display_offset` work as before. Unit-test the
     offset (empty screen, full screen, cursor mid-screen after `tput cup`, alternate screen).
  2. Docked HISTORY panel: always above the prompt (drop the below-the-prompt placement and
     `MIN_ROWS_ABOVE`), full terminal width, newest row next to the prompt as now. It pushes
     the rows above the prompt line up by its height instead of covering them, so the last
     command's output stays readable right above it; closing it puts them back.
  3. Command blocks: from the OSC 133 marks, record each finished command's prompt line (as
     an absolute grid line, kept through scrolling and dropped when it leaves the scrollback),
     folder and duration (`C` to `D`). Draw a thin separator above each prompt line and the
     folder and duration ("~/.config/stock-watcher (0.02s)") right-aligned on it, dimmed; a
     failed exit code tints the separator. A resize that reflows lines drops the blocks.
     Switches (Terminal page, both on when built, independent): "Prompt at the bottom" (off:
     today's top-anchored layout; with the history popup off, no docked panel is built) and
     "Command separators and details" (off: no separators, folder or duration labels, and no
     command-block metadata recorded).
     Not planned from the screenshot: the separate input box with the folder chip (the prompt is
     the shell's own, in the grid) and the panel's "Configure" button.
- More agents: OpenCode and Gemini CLI (plus Antigravity's CLI if it ships as its own program),
  each integrated like Claude Code / Copilot CLI today (Codex is its own item above). One agent
  per step, each tested; add them to FEATURES.md when picked.
  - Launcher: found on `PATH` (`launcher.rs`) with a stable id (`opencode`, `gemini`), an icon
    in `LauncherIcon`, a `+` menu entry, a launch arguments setting, and restored from
    `tabs.json`.
  - Agent status: find each CLI's hook or event mechanism and map it to Working / Waiting /
    Ready for review through `agentws-hook` and the `HookServer`, set per tab (like Copilot's
    `--plugin-dir`), never written into the user's own config. To check against the installed
    versions: OpenCode plugins (session idle, permission events), Gemini CLI hooks. Where
    events are missing, fall back to OSC 9;4 progress or the title, like Copilot, and list the
    gaps in docs/known-limitations.md.

### Bugs

- Idle redraw after tab search: once the "Search tabs..." field has had the
  keyboard, the idle window keeps redrawing (about 22 CPU ticks/s in Xvfb, even after going
  back to the terminal; a fresh start idles at 0-2). Find what keeps notifying (cursor blink of
  the unfocused input?) and stop it.
- File viewer: a large Markdown file (a 1.9 MB `.md`) never shows in the rendered view (blank
  page, one core busy in a debug build). Find where the time goes (parse, layout) and render
  big files incrementally or fall back to the source view with a note.
- Claude Code tab lags 2-3 s, then catches up: the next steps (a Shift-selection test, the same
  conversation in Windows Terminal, a timing log) are in
  [reviews/claude-tab-lag.md](reviews/claude-tab-lag.md).

### Remote sessions

Tabs whose programs run on another machine through `agentws-server` over ssh; design and
limitations in [docs/remote.md](docs/remote.md). In order:

- Restore: `tabs.json` saves a remote tab's host and session id; on start, attach to it again
  (or offer to start a new one when it is gone); a host's running sessions not shown in a tab
  are listed to attach.
- Shell integration and status on the server: the server writes the integration scripts and
  sets the mark token, forwards `CommandStarted/Finished/Executed`, `AgentStarted/Finished`
  and progress as protocol events; agents get their hook settings and the server's own
  `HookServer`, whose reports are forwarded to the app.
- Git branch and `~` folder for remote tabs: the server reads the branch (`workspace-model`
  git, in the folder from `/proc`) and sends it with `FolderChanged`, and sends its home
  folder in the hello so the tab shows the folder shortened to `~`. Protocol bump; the card,
  row and hover card show them like a local tab's.
- File explorer for remote tabs: until built, the explorer shows "Files on <host> aren't
  available yet" instead of "No folder". Then a request/reply pair in the protocol (answered
  off the UI thread) for folder listings and file reads, run by `workspace-model` file tree
  on the server: first read-only (tree, git-ignored dimming, viewer), then refresh on change
  (a watcher on the server), then create, rename and delete.
- Server on Windows: build and test `agentws-server` there (named pipe, detached start).
- Packaging: ship `agentws-server` in the Linux release and document installing it on the
  server (README); a version check that names both versions when they differ.

### Git

On the Git page.

- Discard a hunk or the selected lines from the working tree (the diff's unstaged side), with
  a confirmation naming what is lost, like discarding a file.
- Fetch / pull / push: authentication without a prompt (`GIT_TERMINAL_PROMPT=0`; rely on
  credential helpers); pull, merge and rebase only with a clean working tree (no staged,
  unstaged or untracked file), explaining the block, never stashing or discarding; conflicts,
  remote tracking; refresh every tab in the repository afterwards.
- Open the Git page on a tab's repository from its hover card's `+N`.
- Git page diff: syntax highlighting (the file viewer's tree-sitter highlighting could provide
  it), word-level highlights inside changed lines, and a side-by-side view.
- Git page, smaller items: stash, amend, line staging of untracked
  files (intent-to-add), cancelling a long commit hook.
