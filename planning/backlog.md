# Agent Workspace - Backlog

Work to do, in order within each section. Each item starts with the to-do in bold, in terms a
user would notice; the details after it are for whoever builds it. The target is
[docs/features.md](../docs/features.md); built features waiting for a manual check are in
[planning/manual-checks.md](manual-checks.md); ideas not committed to are in
[planning/ideas.md](ideas.md); limitations of built features are in
[docs/known-limitations.md](../docs/known-limitations.md).

## Backlog

### Merge Requests

The Merge Requests page (docs/features.md "Merge Requests Page"), one PR per step, in order:

- **Stop the merge request state chip looking like a button**: drop its border, its faint
  background and the padding and rounding they needed, keep the icon and the colored text (info
  color when accented, muted otherwise), so it reads as a label, not something to click. The
  Draft chip gets the same look, so the two match. `state_chip` and the Draft chip in
  `title_line`, `crates/app/src/merge_requests_page/list.rs` (`CHIP_TINT` goes away); check both
  themes. Update docs/ux-decisions.md "Merge Requests page" (Rows and States: "accented chips").
- **Show that Retry is working on a failed merge request refresh**: today a click on Retry (e.g.
  VPN down) gives no sign anything happened when the poll fails again. While the refresh runs,
  Retry shows a spinner and is disabled (the header's Refresh busy state, `Button::loading`).
  Both Retry buttons: `banner` in `crates/app/src/merge_requests_page/list.rs` and the first
  failed check's, `not_listed` in `merge_requests_page.rs`. Keep the poller's `refreshing`
  (`merge_request_poller.rs`) at least about half a second, so an instant failure still shows on
  them and on Refresh; only for a refresh the user asked for. R does the same, and does nothing
  while a refresh runs (today it restarts it). The error's text stays until the result arrives.
  Notify only when the busy state changes.
- **Give each merge request row an "Open in browser" button** at its left, before the title, in
  Mine and To review: a real `gpui-component` button, icon only (hover and pressed looks, pointer
  cursor), always shown, its tooltip "Open in browser" without a key (Enter opens the selected
  row, not the hovered one), in `merge_requests_page/list.rs`. It does what opening the row does
  today (browser, marks it read), once: its click must not also reach the row. Not a Tab stop
  (`tab_stop(false)`), or Tab would stop on every row. The green dot and the alarm clock keep
  their spot in the left padding, before the button, and the title still ends in an ellipsis in a
  narrow window. Clicking elsewhere on the row and Enter keep opening it, as today. Update
  docs/ux-decisions.md "Rows" and README.md when built.
- **Show a toast when a merge request's review moves on**, not only when one is opened, leaves
  Draft or gets a comment on yours (today's alerts). When a check finds that someone else:
  - approved yours: "Approved by <name>" ("Approved by 2" for several new ones);
  - resolved the last open thread on yours: "No open threads". Read `resolved_by` from the
    discussion notes (`review_state.rs`) to leave out threads the user resolved; no toast when
    GitLab doesn't send it;
  - pushed or replied on theirs after the user's last comment: "To re-check", once until the
    user comments again.

  No toast for the rest: an approval withdrawn (the user's own push can reset approvals, and a
  403/404 reads as nobody), "Reviewed by others" and approvals on others' merge requests
  (comments there stay with the dot), a change of the thread count alone, or a change to or from
  "State unknown".

  Same rules as today's alerts: one toast per merge request, the summary past three, click
  selects the row, none while the page shows or with In-app notifications off, never for the
  user's own actions, nothing on a project's first check. A comment and the state change it
  causes make one toast, the comment's. "To re-check" also sets the green dot and the count,
  through a saved unseen mark cleared like the dot; the other two don't. Save the last alerted
  state and approvers in `merge_requests.json` (an entry without them is recorded silently); add
  the `AlertKind`s and the comparison in `workspace-model/src/gitlab/seen.rs`, unit-tested.
  Update docs/features.md (the alerts line) and docs/ux-decisions.md "Alerts" and "Count".
- **Show a toast when the pipeline of one of your merge requests fails** ("Pipeline failed"),
  Drafts included, also when the user's own push started it; none for one that passes, runs or is
  canceled. Same rules as the other alerts otherwise. It sets the green dot and the count,
  through the unseen mark of the step above.
  - The open merge requests list doesn't give the pipeline: read `head_pipeline` (id and status)
    from the single merge request; check the `read_api` scope is enough. A pipeline ending may
    not change the merge request's update time, so read it at every check, for the user's own
    only (one more request each). A failed read leaves the review state and the last pipeline
    as they were.
  - Once per pipeline: save the last alerted id. One retried keeps its id, so failing again
    stays silent (docs/known-limitations.md when built).
  - With a comment or another alert in the same check, one toast says both ("<name> commented ·
    Pipeline failed"), so the failure is never recorded without being shown.

  Update docs/features.md and docs/ux-decisions.md ("Alerts", "Request budget").
- **Show who the reviewers are on each merge request, with "you" in bold.** "Show reviewers"
  (`gitlab_show_reviewers`) in Settings → Merge Requests, off by default (a plain `bool`, so the
  lenient default fits), disabled with the Merge Requests page switch off. The assigned reviewers
  come from `reviewers` in the open merge requests list already fetched (no extra request): add
  them to `MergeRequest` (`workspace-model/src/gitlab/merge_requests.rs`), none when GitLab
  doesn't send them. The words are made in `workspace-model`, unit-tested.
  - On the row's second line, after the author in To review and after the !iid in Mine (which
    shows no author), before the approval. The user is matched by user id and comes first.
  - One: "Reviewer: **you**" or "Reviewer: Bob". Two: "Reviewers: **you**, Bob". More:
    "Reviewers: **you** and 2", or "Reviewers: 3" without the user. All named on hover; nothing
    when none is assigned.
  - The line is one joined string today (`detail_line`): the bold needs styled text, still cut
    with an ellipsis in a narrow window.

  Off keeps today's rows. Update docs/features.md, README.md and docs/ux-decisions.md "Rows".
- **Add a switch to list the merge requests you review first.** "List merge requests I review
  first" (`gitlab_my_reviews_first`), off by default, same group and rules as "Show reviewers"
  but independent of it. In To review, projects holding one the user is a reviewer of come first,
  and those merge requests come first in their project; then today's order (state, then longest
  waiting). Both the project order (`project_urgency`) and the row order (`by_state`) in
  `merge_requests.rs`, unit-tested. Mine doesn't change; the list follows the switch at once.
  Update docs/features.md, README.md and docs/ux-decisions.md "Rows".
- **Add a switch to be notified only of the merge requests you review.** "Only notify me of merge
  requests I review" (`gitlab_notify_my_reviews_only`), off by default, same group, independent of
  the two above. On: toasts and reminders about others' merge requests come only for those the
  user is a reviewer of; the user's own notify as today. One with no reviewer assigned doesn't
  notify (the setting's description says so). The lists and green dots don't change.
  - Alerts left out are still recorded as seen, so turning the switch off doesn't release old
    toasts.
  - Made a reviewer of a known merge request later: "You were asked to review", once, only with
    the switch on. Save whether the user was a reviewer in `merge_requests.json` with the switch
    off too (an entry without it is recorded silently).
  - A reminder left out is skipped entirely: no toast, no alarm clock, nothing in the news count,
    and not recorded as given. Clocks already showing follow the switch at once, as with the
    Reminders switch.

  Off keeps today's rule that every subscriber is a reviewer. Update docs/features.md, README.md
  and docs/ux-decisions.md "Alerts".

### General

- **Open the window without waiting on startup work.** `main` (`crates/app/src/main.rs`)
  runs on the UI thread before the first frame: `launcher::discover` (PATH search, WSL
  distros), `start_hooks`, `shell_integration::scripts_warning` (writes the scripts),
  `InstanceLock::acquire`, settings and `tabs_file::load`, then each restored tab's spawn.
  Measure each first (timing log, a network or WSL folder), then move what the first frame
  doesn't need to a background thread (`cx.background_spawn`, crates/app/CLAUDE.md) and
  apply it when ready: the window shows at once, tabs fill in as their sessions start.
- **Add a switch to bring the window to the front when the wheel scrolls over it in the
  background.** "Wheel brings the window to the front" (`wheel_activates_window`, off by
  default; a plain `bool`, so the lenient default fits). Today a wheel over an inactive window
  (Windows scrolls the window under the pointer) acts as if it were focused: wheel reports to a
  mouse-tracking program, or Up/Down arrows on the alternate screen, which can move a background
  Copilot or Claude Code through its history or menus unseen. On: a wheel over the inactive
  window activates it (`window.activate_window()`) and focuses the terminal under the pointer,
  then scrolls as usual, so the user sees what the wheel does. `TerminalView::on_scroll`
  (`terminal_view/pointer.rs`) checks `window.is_window_active()`; activate once per gesture,
  not per wheel event. If the system refuses the activation (Windows' foreground lock, some
  Linux window managers), accept it: no fallback, the wheel scrolls as today; off keeps today's
  behavior. List it in docs/known-limitations.md when built.
- **Add OpenAI Codex CLI as a third agent**, with the same status (Working / Waiting / Ready for
  review) as Claude Code and Copilot CLI (the other agents are under "More agents" below).
  Found on `PATH` with the id `codex`, an icon and a `+` menu entry, a launch arguments
  setting, restored from `tabs.json`, and typed `codex` running in place in shell tabs.
  Status from Codex's hooks or its `notify` program (turn complete only; look for newer hooks)
  through `agentws-hook`, set per tab and never written into the user's
  `~/.codex/config.toml`; OSC 9;4 progress or the title where events are missing, the gaps
  listed in docs/known-limitations.md.
- **Add a switch to turn agent status off for agent tabs.** "Agent status" (on), the parent of
  "Agent status for agents typed at the prompt" (shown disabled under it). Off: new Claude Code
  and Copilot tabs start without the generated `--settings` hooks and the plugin, and show
  "Recent activity" like a shell, with no Working / Waiting / Ready for review, toasts or
  attention requests. Applies to agents started afterwards; running ones keep theirs. The hook
  listener may still start (other features need it) but tells no tab anything.
- **Add a switch to turn off the marks on background tabs** that rang the bell or finished a long
  command. "Bell and finished-command marks" (on): off means a bell, or a long command ending,
  in a tab that isn't selected leaves no mark. Merge with the planned "Long-command completion
  status" switch below, or keep that one under it; decide when building.
- **List each command once in the history popup, keeping the copy run in the tab's folder.**
  Sort the matches first (run elsewhere, then run in the tab's folder next to the prompt), then
  drop the duplicates farthest from the prompt, so a command shows once, in its nearest place.
  Today a command is kept once per shell, and under "All" `newest_use_per_command` dedups
  before `by_folder` (`workspace-model/src/history.rs`): the newest use wins, so a command
  run here in one shell and later elsewhere in another lands in the "elsewhere" group. Dedup
  after the split instead (`here` counts the kept entries; the rule row follows), unit-tested
  with the same command in two shells and two folders.

### UX review items

Small fixes from [reviews/combined-review.md](../reviews/combined-review.md) section 5 (#N are its
UX item IDs), in order:

- **Give shell tabs useful names** instead of all reading `user@host: ~/path` (#4,
  docs/ux-decisions.md "Shell tab names"). With shell integration, name the tab by the running
  command, else the folder's last component; the program title moves to the hover card. A
  custom name always wins; agent tabs keep their titles.
- **Show shortcut keys in menus and tooltips, and reword some labels** (#29, #28, #8).
  "Close tab" shows Ctrl+Shift+W (`tab_menu.rs:124`); "Copy pane title" becomes "Copy title"
  (`tab_menu.rs:102`); "Close explorer" tooltip shows its key (`file_explorer.rs:866`);
  "Search tabs..." gets a tooltip with Ctrl+Shift+S; all through `shortcuts::with_shortcut` /
  `menu_label_with_hint`. "Bowarp's history" becomes "the command history"
  (`settings_page.rs:536`, `:572`); the inline suggestions description
  (`settings_page.rs:561`) says the last session's command is accepted with Right or End only
  (Tab doesn't take it); the Keyboard page's '"Copy" in settings.json.' line
  (`keyboard.rs:92`) moves to a tooltip. The hover card's bare "+5" (`sidebar.rs:994`,
  `:1113`) reads "+5 lines".
- **Keep the Settings page's Font family field inside the page** (#25).
  `SettingsView::sidebar_width(px(200.))` (`settings_page.rs`) and a max width on text
  inputs.
- **Keep the keyboard when the sidebar is hidden while typing in it.** Ctrl+Shift+B while
  the search field or a tab name editor has the keyboard leaves focus on an element no longer
  drawn (only the tab list itself hands the keyboard back, `toggle_sidebar` checks
  `is_focused`): check the whole sidebar (`contains_focused` plus the search input's focus
  handle) and focus the terminal.

### Features

- **Shorten long durations** ("1d 3h 12m" instead of hundreds of hours), on the sidebar and
  hover card ("Running for", lap times such as "Working · 2m 14s"):
  - Under a day: as today (seconds kept).
  - A day or more: drop the seconds, add days ("1d 3h 12m").
  - A month or more (30 days): add months, drop the hours and minutes ("2mo 5d").

  One shared formatter in `workspace-model`, unit-tested at the boundaries (59 s, 1 d,
  29 d 23 h, 30 d), used by the row, the hover card and the group hover card.

- **Mark a background shell tab done (or failed) when a long command finishes**, like an
  agent tab is. When a command that ran longer than a threshold (default 10 s, in the settings
  file) ends while its tab isn't selected, the tab is marked done, or failed when the OSC 133
  `D` exit code isn't 0, until it is viewed. Needs shell integration. Same notification and
  sound as the agent notifications. Switch "Long-command completion status" (Notifications
  page, on): off means no Done/failed marks or notifications; command tracking stays for
  busy-close protection and the threshold setting is kept.
- **Add find and replace to the file viewer's source view** (today only the rendered Markdown view
  has Ctrl+F). The rendered Markdown view's Ctrl+F bar (`file_viewer/search.rs`) also in the
  raw/source editor and rendered JSON (a switch between two views that search keeps the bar
  and re-runs the query, docs/ux-decisions.md "File viewer search"); Ctrl+H adds a replace
  field with Replace and Replace all in editable source mode. Replacements update the editor
  buffer and mark it unsaved, using the existing Save and unsaved-edit confirmation flow;
  read-only and rendered views only get search. Today Ctrl+F in the source editor (Raw, and
  under the unreadable-file note) opens the editor's own search panel, which
  docs/ux-decisions.md "File viewer search" says stays off: replace it with the bar.
- **Add Ctrl+Shift+X to close the file viewer.** From either the terminal or the viewer, using the
  same unsaved-edit confirmation as its close button. Return focus to the terminal after
  closing; do nothing when no viewer is open.
- **Let Ctrl+scroll zoom a tab's text**, like Windows Terminal. Ctrl+wheel up / down over the
  terminal makes the font bigger / smaller one point per notch (clamped, e.g. 6-48 pt), also
  Ctrl+= / Ctrl+- and Ctrl+0 to reset. Build on the existing terminal font-size setting,
  re-measuring cells and resizing the pty when zoom changes. The zoom is per tab: it changes
  only the tab under the mouse (or the focused one, for the keys), and a new tab starts at the
  settings size, which acts as the default zoom. Zooming never changes the setting and isn't
  saved (Ctrl+0 and a restart go back to the settings size). Ctrl+wheel is never sent to the
  program, even with mouse reporting on.
- **Let the user choose a new tab's folder** (today it opens in the selected tab's folder).
- **Enrich the group hover card**, listing each tab and counting running shell commands (today:
  the tab count and the Working / Waiting / Ready for review counts):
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
- **Let programs in the terminal read the clipboard, not just write it** (today they can only
  copy to it). Answer OSC 52 clipboard reads (`ESC ] 52;c;? BEL`): refused today by
  alacritty's default `Osc52::OnlyCopy`; writes are already stored.
- **Keep sending a mouse drag to the program when it leaves the terminal** (e.g. selecting in
  Claude Code past the edge). Report drags that leave the terminal area (GPUI only delivers
  moves while hovered).
- **Track the current folder of remote shells more reliably.** Working directory from OSC 7:
  `alacritty_terminal` does not parse it, but the pty reader wrapper
  (`term-core/src/prompt.rs`) could find it.
- **Update libraries** (no visible change), each on its own: `gpui-kit` 0.7.3 -> 0.8.0 (likely
  API changes in GPUI / `gpui-component`), `windows-registry` 0.6 -> 0.100 (its Rust 1.95
  minimum is already the MSRV), `parking_lot` 0.13, `generic-array`.
- **Stop PowerShell tabs from showing "Running" while a multi-line command is typed.** The
  integration writes the `C` mark on Enter even when PSReadLine only adds a line to an
  unfinished command (`if ($x) {`); write it only for accepted lines (needs a machine with
  pwsh to check).
- **Let the user pick each shell's icon in the new-tab menu**, and its tabs show it. The icon
  for each launcher entry, picked from the bundled `LauncherIcon` set (Bash, PowerShell, Command
  Prompt, Zsh, Fish, Ubuntu, ...) and saved in the settings file (settings page row); it shows
  in the new-tab menu and on the sidebar row of every tab started from that entry (restored
  tabs included). "Automatic" keeps the current detection (`shell_icon` / `distro_icon` in
  `workspace-model/src/launcher_icon.rs`), e.g. for a wrapper script that `shell_icon` only
  sees as `Shell`.
- **Keep the prompt at the bottom of shell tabs**, with the history popup just above it and
  each finished command separated by a thin line showing its folder and duration
  ([reference](../docs/ui-reference/revers_command_line_order.png)). Today a new tab or `clear`
  puts the prompt at the top and the popup then opens below it. Shell tabs with shell
  integration only; the alternate screen (vim, less, an agent's TUI) and agent tabs draw as
  today. Steps:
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
     Not planned from the screenshot: the separate input box with the folder chip (the prompt
     is the shell's own, in the grid) and the panel's "Configure" button.
- **Add more agents: OpenCode and Gemini CLI** (plus Antigravity's CLI if it ships as its own
  program), each with status like Claude Code / Copilot CLI today (Codex is its own item
  above). One agent per step, each tested; add them to docs/features.md when picked.
  - Launcher: found on `PATH` (`launcher.rs`) with a stable id (`opencode`, `gemini`), an
    icon in `LauncherIcon`, a `+` menu entry, a launch arguments setting, and restored from
    `tabs.json`.
  - Agent status: find each CLI's hook or event mechanism and map it to Working / Waiting /
    Ready for review through `agentws-hook` and the `HookServer`, set per tab (like
    Copilot's `--plugin-dir`), never written into the user's own config. To check against the
    installed versions: OpenCode plugins (session idle, permission events), Gemini CLI hooks.
    Where events are missing, fall back to OSC 9;4 progress or the title, like Copilot, and
    list the gaps in docs/known-limitations.md.

### Bugs

- **Stop the idle window from using CPU after the tab search was used.** Once the "Search tabs..."
  field has had the keyboard, the idle window keeps redrawing (about 22 CPU ticks/s in Xvfb,
  even after going back to the terminal; a fresh start idles at 0-2). Find what keeps
  notifying (cursor blink of the unfocused input?) and stop it.
- **Show large Markdown files in the file viewer (a blank page today).** A 1.9 MB `.md` never shows
  in the rendered view (one core busy in a debug build). Find where the time goes (parse,
  layout) and render big files incrementally or fall back to the source view with a note.
- **Find why a Claude Code tab sometimes reacts 2-3 s late, then catches up.** The next steps (a
  Shift-selection test, the same conversation in Windows Terminal, a timing log) are in
  [reviews/combined-review.md](../reviews/combined-review.md) section 1.

### Remote sessions

Tabs whose programs run on another machine through `agentws-server` over ssh; design and
limitations in [docs/remote.md](../docs/remote.md). In order:

- **Bring remote tabs back after a restart**, reattached to their still-running sessions.
  `tabs.json` saves a remote tab's host and session id; on start, attach to it again (or
  offer to start a new one when it is gone); a host's running sessions not shown in a tab are
  listed to attach.
- **Show Running, Working and Waiting on remote tabs like on local ones.** The server writes the
  shell integration scripts and sets the mark token, forwards
  `CommandStarted/Finished/Executed`, `AgentStarted/Finished` and progress as protocol
  events; agents get their hook settings and the server's own `HookServer`, whose reports are
  forwarded to the app.
- **Show the git branch and a `~` folder on remote tabs** like local ones. The server reads the
  branch (`workspace-model` git, in the folder from `/proc`) and sends it with
  `FolderChanged`, and sends its home folder in the hello so the tab shows the folder
  shortened to `~`. Protocol bump; the card, row and hover card show them like a local tab's.
- **Make the file explorer work for remote tabs.** Until built, the explorer shows "Files on
  <host> aren't available yet" instead of "No folder". Then a request/reply pair in the
  protocol (answered off the UI thread) for folder listings and file reads, run by
  `workspace-model` file tree on the server: first read-only (tree, git-ignored dimming,
  viewer), then refresh on change (a watcher on the server), then create, rename and delete.
- **Support a Windows machine as a remote host.** Build and test `agentws-server` there (named
  pipe, detached start).
- **Ship the remote server with the Linux release**, with install instructions. Ship
  `agentws-server` in the Linux release and document installing it on the server (README); a
  version check that names both versions when they differ.

### Git

On the Git page.

- **Let the user discard part of a file's changes**, a hunk or the selected lines (today only
  a whole file), from the diff's unstaged side, with a confirmation naming what is lost, like
  discarding a file.
- **Add fetch, pull and push to the Git page.** Authentication without a prompt
  (`GIT_TERMINAL_PROMPT=0`; rely on credential helpers); pull, merge and rebase only with a
  clean working tree (no staged, unstaged or untracked file), explaining the block, never
  stashing or discarding; conflicts, remote tracking; refresh every tab in the repository
  afterwards.
- **Let the `+N` in a tab's hover card open the Git page on its repository.**
- **Color the diff's code like the editor does** (syntax colors, as VS Code's diff; today
  plain text on the added/removed tint), and add Java to the highlighted languages.
  - Highlight whole files, not diff lines one by one (so Javadoc, block comments and `"""`
    text blocks color right): in `read_file_diff` (already off the UI thread) read the old and
    new versions of the file (HEAD or index blob, index or working file, per `DiffSide`),
    run gpui-component's `SyntaxHighlighter` (`update` then `styles`) once on each, language
    from `file_view::editor_language`; plain text for unknown languages and very large files.
  - Pure mapping in `workspace-model` (unit-tested): split the styles per line, shift them for
    the tab expansion of `display_text(TAB_WIDTH)`, attach them to each `DiffLine` by its old
    (removed, context) or new (added) line number.
  - `diff_view::line_text`: merge the syntax colors with the changed-text backgrounds into
    sorted, non-overlapping ranges (split where they overlap, each part keeps both).
  - Re-highlight on a theme change (light/dark), like the changed-text setting is followed;
    check the colors stay readable on the added/removed tints.
  - Enable gpui-kit's `tree-sitter-java` feature (about 0.5 MB on the exe; its highlight query
    is compiled only when a Java file is shown), which also colors Java in the file viewer.
  - Update docs/features.md, README.md and CHANGELOG.md when built.
- **Add a side-by-side view to the diff.**
- **Add smaller Git page actions**: stash, amend, line staging of untracked files (intent-to-add),
  cancelling a long commit hook.
