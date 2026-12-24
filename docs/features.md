# Agent Terminal Workspace - Desired Features

## Purpose

A fast, lightweight desktop terminal workspace for running multiple independent
Copilot CLI and Claude Code sessions. The application organizes and displays
existing command-line tools; it does not provide its own AI assistant or connect
directly to model APIs.

## Terminal Sessions

- Run multiple interactive terminal sessions simultaneously.
- Launch Copilot CLI, Claude Code, or a regular shell in a selected project folder,
  from a new-tab menu listing the installed shells (the default shell, chosen in the settings,
  first) and agents, each with its own icon.
- On Windows, a new WSL tab starts in the Linux home folder unless its folder is inside that
  distro; a setting picks always the home folder or always the tab's folder (a Windows folder
  then opens as its `/mnt` path). Restored, restarted and duplicated tabs reopen in their
  folder when it is inside the distro.
- Support normal interactive CLI behavior, including permission prompts,
  cancellation, multiline input, colors, and terminal resizing.
- Provide copy/paste, text selection, scrollback, and terminal search, also from a
  right-click menu (with Open and Copy link on a link).
- Ask before pasting text whose line breaks would run as commands (the program hasn't
  turned on bracketed paste), with a preview of the lines.
- Search terminal output and retained scrollback with Ctrl+Shift+F: case-insensitive literal
  matching, visible match highlights, a current/total count, Enter/Shift+Enter navigation
  with wrapping, and Escape to close.
- Pass mouse wheel, clicks and motion to programs that ask for them (scrolling a Claude Code
  transcript), with a modifier to keep local selection.
- Shell command history kept per shell (with folder and time): an inline suggestion from
  the tab's own shell while typing and a history popup above the prompt (Up) that opens on
  the tab's shell, with a chip per shell plus "All" to switch (Alt + the chip's letter, or a
  click); deleting a command forgets it in the selected shell only ("All": in every shell).
  Commands run in the tab's current folder (that exact folder, not its subfolders) come
  first in both, nearest the prompt in the popup below a thin rule, newest first within each
  group, under "All" too; with the tab's folder unknown (remote tabs), recency only.
- Open URLs and file paths printed in the output with Ctrl+click; a `path:line` opens in
  the file viewer at that line.
- When an agent (Claude Code, Copilot CLI) quits normally (exit code 0), its tab goes on as a
  shell in the agent's folder; when it fails, the tab keeps its last screen to read the error.
- Support split panes, adjustable pane sizes, and quick switching between sessions.
- Run any action or jump to any tab from a command palette.
- Toggle full screen (F11).
- Choose the terminal font family and size, applied live to every tab.
- Light and dark themes, terminal color schemes, and adjustable window opacity.
  - Opacity applies to the terminal's default background, sidebar and file explorer; text,
    colored cells, the file viewer, Settings, title bar and overlays stay opaque.
    Background blur where the system allows it (Windows
    Acrylic or Mica, KDE Plasma on Wayland); elsewhere the blur choice is shown unavailable.
- Warn before closing a session or workspace with running processes.
- Check on request whether each remote host's server is reachable and running, with its
  session count and version; start and stop it from the app, asking first when sessions
  still run there. Show the last known state in the host's `+` submenu.

## Remote Sessions

- Run shells and agents on another machine over ssh (`agentws-server` on the host), in
  tabs like local ones; a lost connection shows the tab Disconnected with Reconnect, and the
  session keeps running on the host.
- On the host, `agentws-server list` shows each session's attached clients (count and
  machine names); a client that reconnects replaces its lost connection instead of being
  counted twice, and a dead connection is dropped without waiting for ssh to time out.
- On the host, `agentws-server show <id>` prints a session's screen (and optionally its
  scrollback) without attaching to it or changing its size.

## Tabs and Groups

- Organize terminal tabs into named, collapsible groups, such as projects or tasks.
- Collapse a group without interrupting its sessions.
- Create, rename (or reset to the program's title), reorder (menu or drag and drop), duplicate,
  and move tabs between groups.
  A new tab opens right below the selected one, in its group (first after the pinned tabs
  when a pinned tab is selected).
- Closing the last tab keeps the window and its groups, with buttons to open a new tab; the
  groups are kept for the next start too.
- Pin tabs to the top of the list.
- Show each tab's git branch, or its current folder outside a repository, under its name.
- Show a tab's details on hover: status, full folder, branch, program title, session
  kind, and lines added in the working tree.
- Search tabs by name, title, folder, branch, or group, moving through the results with
  Up/Down.
- Copy a tab's branch, title, or working directory; close other tabs or the tabs below.
- Hide and show the sidebar.
- Assign colors to individual tabs and groups, with tabs optionally inheriting
  their group's color.
- Display an icon identifying the session type, with manual icon overrides.
- Mark tabs whose program runs on another machine, and name that machine in the tab's
  details.
- Keep session identity, custom colors, and activity status visually distinct.
- Provide keyboard shortcuts for opening, closing, and switching tabs and panes.
- Move the keyboard from the tab search into the tab list and pick a tab with the arrow keys;
  rename the selected tab there with a key (F2 by default) that the terminal never loses.
- Let users rebind, add or remove shortcuts in the settings file; a removed shortcut's key
  goes to the terminal program, and invalid entries are skipped and listed in settings.
- Edit shortcuts on a Keyboard settings page: record a key, add or remove keys, reset one
  action or all; keys that belong to the terminal (typing keys, Ctrl or Alt + a letter) are
  refused. Menu and tooltip hints show the keys in use.

## Project Files

- Browse the selected session's folder in a collapsible file tree that follows the
  session's current folder and refreshes when files change. The tree's width is resizable.
  Entries git ignores are dimmed, without changing the order.
- Act on files and folders from the tree: create, rename, delete, open a shell or an agent
  session or `cd` there (or to the parent folder), and copy paths. Deleting closes the
  viewers showing what was deleted.
- View and edit a clicked file beside the terminal: Markdown rendered or as source, JSON
  laid out and colored with foldable blocks, Gherkin feature files as a page of cards (one per
  Background and Scenario, with tags, steps, tables and doc strings, in any of Gherkin's
  spoken languages) or as source, other text colored by language, images (SVG
  drawn or as source; up to 50 MB, animated GIF and WebP up to 2 MB); saving with Ctrl+S, and reloading when the file changes on disk
  (keeping the scroll position); find and replace in the open file. Links between documents
  open in the viewer. The viewer is resizable, and each tab keeps its own open file.

## Git Page

- Open a Git page from the title bar or with a key (pressed again, back to the tab), on the
  selected tab's repository, in place of the selected tab, with its own sidebar row; it and the
  Settings page take turns. A switch turns the page off.
- Pick any repository the open tabs are in, listed by name (ignoring case, same-named ones by
  folder); the page opens on the selected tab's; see its branch.
- List the changed files in "Staged Changes" and "Changes" groups with their status letters;
  stage or unstage a file, or all of them. A long name is cut short with "…" (full path in a
  tooltip) so a row's buttons stay in reach.
- Show the selected file's unified diff (staged or unstaged side; an untracked file as all
  added lines), with the changed words (or characters, a setting) of a changed line
  highlighted when it resembles the line it replaces. A line wider than the pane scrolls
  sideways with its whole row (line numbers included), by Shift+wheel, a trackpad or a scroll
  bar; each scroll bar shows while its direction overflows. A divider between the file list and
  the diff resizes the list; its width is kept.
- Stage or unstage a hunk or the selected lines from the diff, with the mouse or the keyboard.
- Commit what is staged with a message (Ctrl+Enter); the repository's hooks run, and a failure
  shows git's message and keeps the message typed.
- Discard a file's unstaged changes, or all of them, after a confirmation naming what is lost
  (an untracked file is deleted).
- Switch to a local branch, or check out a remote-tracking one as a new local branch tracking
  it, from a filterable picker on the branch label (a key opens it). Only with a clean working
  tree (no staged, unstaged, untracked or conflicted file; never stashing or discarding);
  asking first when a tab working there is busy or a file there has unsaved edits. Afterwards
  the tabs re-read their branch.
- Run one action at a time (no two `git` racing for the index lock), with the repository's
  hooks.
- Change the working tree only to discard or switch branches: otherwise the page changes only
  the index and makes commits.

## Merge Requests Page

- Open a Merge Requests page from the title bar or with a key (pressed again, back to the tab),
  in place of the selected tab, with its own sidebar row, like the Git page; a switch turns the
  page off.
- Connect to a GitLab instance (its URL, self-hosted included) with the user's personal access
  token, kept out of the settings file.
- Subscribe to GitLab projects: only the projects a user subscribes to send them alerts and
  reminders, and all users of the app subscribed to a project are its reviewers (no server, no bot
  account: each app asks GitLab what waits on its own user). Optionally (one switch, off by default)
  only the reviewers assigned on GitLab are alerted and reminded about others' merge requests.
- List the open merge requests of the subscribed projects in two groups: the user's own, and the
  others' to review, each grouped by project (optionally, one switch off by default, the ones the
  user is a reviewer of first), with its state (waiting for review, N threads to address, to
  re-check, approved by the user), on the user's own what blocks the merge, what to fix first
  (conflicts, rebase, pipeline, approvals, threads...), or that it is ready to merge, on the others'
  how many of the resolvable threads the user wrote in are resolved, and who approved it, optionally
  (one switch, off by default) who its assigned reviewers are, a dot on the ones with something new
  since the user last opened them (cleared by opening, or by "Mark as read"), and a link to open it
  in the browser.
- Alert the user when someone else opens a merge request in a subscribed project, or moves one out
  of Draft, when someone comments on, approves or resolves the last open thread of one of the user's
  merge requests, when the pipeline of one of those fails, each time one of those becomes ready to
  merge, and when someone else's needs a re-check (its author pushed or replied after the user's
  last comment, or pushed after their approval), once more when all the threads the user wrote in
  are resolved, by anyone, or answered by its author. With only the assigned reviewers notified,
  also when the user is made a reviewer of a known one.
- Let the user list usernames (bots such as SonarQube or CI) whose comments count in no state,
  alert, dot or reminder. A thread one of them started counts only once someone besides them and the
  merge request's author wrote in it. Their approval shows and alerts but isn't a review; all else
  they do counts as anyone's.
- Remind, while a merge request is open and not a Draft:
  - nobody has reviewed it yet (commented or approved): every subscriber but its author (only its
    assigned reviewers with that switch on); an assigned reviewer until they reviewed it themselves,
    whoever else did, the merge request showing as waiting for review to them meanwhile;
  - reviewers commented and its author has not started (no reply to a thread, no push since
    the first review comment): its author;
  - its author started but threads are still unresolved: the reviewers who commented, counted from
    the author's first push or reply after the reviewer's last comment, or first push after their
    approval.
- Show these alerts and reminders as in-app toasts, none while the page shows in the active window;
  one raised while the window is inactive stays until shortly after it is active again.
- Let the user set the delay before the first reminder and between reminders, or turn reminders
  off.
- Keep the GitLab URL, subscriptions, reminder delays and polling interval in the settings
  file, and the snoozes, clears and what was already seen in a plain JSON file in the config
  folder (read-modify-write, entries dropped once a merge request is merged or closed); GitLab
  itself stays the source of the merge requests and their threads.
- Offer on each reminder: snooze it for a chosen number of hours, or clear it (no more
  reminders for that merge request until its state changes).
- Start an agent on a merge request from its state: a prompt per state waiting on the user (threads
  to address, conflicts or a rebase needed, a failed pipeline or ready to merge on their own;
  waiting for review, to re-check or reviewed by others on the others'; Settings → Merge Requests,
  `{iid}`, `{url}`, `{project}`, `{branch}` filled in; empty: no action) and the agent to run it
  (Claude Code or Copilot CLI); "Run <prompt>" in the row's menu (one per prompt set that applies,
  in the settings' order) and A (the first of them) open a new agent tab below the selected one with
  the prompt as its launch argument, used once. "Run" on the toast of an alert or reminder about one
  merge request does what A does; if A would by then run something else, it shows the merge request
  instead.
- Run a merge request's agent in its project's folder: a local folder per subscribed project
  (Settings → Merge Requests, empty: the selected tab's folder), checked off the UI thread, and
  suggested from the open tabs' repositories whose `origin` is the project. The tab opens next
  to that repository's tabs (in the group of its first one) unless the selected tab is in it;
  a folder that is gone opens nothing and says so. Optionally (one switch, off by default) the
  merge request's branch is fetched and checked out there first, like the Git page's branch
  picker switch: refused with the reason while the working tree has changes, never stashing or
  discarding, and the tab opens only once the branch is checked out.
- Optionally (another switch, off by default, used instead of the checkout), run it in a git
  worktree of its own beside the project's folder, whose uncommitted work then blocks nothing: the
  merge request's head without a branch (forks included), or the user's own branch, opened where it
  is already checked out if it is. One worktree per merge request, reused and brought up to date by
  a second run; refused with the reason while it holds uncommitted changes or unpushed commits,
  never forcing, stashing or discarding. Once GitLab says the merge request is merged or closed, the
  app removes the worktree it made, never forcing: kept while a tab is in it or while it holds
  uncommitted changes, unpushed commits on no branch, an unfinished git operation or another git
  repository, which is said once; the branch stays, ignored files go, what links lead to stays.
- Show the alerts and reminders as in-app notifications and, optionally (off by default), as system
  notifications while the window is inactive, and as a count on the page's sidebar row; checking
  GitLab runs off the UI thread, every few minutes, and never while the page is switched off or no
  project is subscribed.

## Agent Activity and Attention

- Indicate when an agent is working, idle, waiting for user input or permission,
  or has exited, when reliable status information is available.
  - A tab whose program exited with a failure (nonzero or unknown code) is marked apart
    from a clean exit, and an exited tab can be restarted in place, in its last folder.
  - A working Copilot tab shows a slowly turning ring left of its title in the sidebar
    (Claude Code animates its own title, so a Claude Code tab shows the ring only once renamed);
    still when activity animations are off.
- Show status on individual tabs, including tabs that are not currently selected.
- Show how long an agent has been working on its current turn.
- Show when a command typed at a shell tab's prompt is running, and which command (shell
  integration).
- Show how long the current command has been running in a shell tab.
- Mark an agent that finished while its tab was not selected as "Ready for review" until it
  is viewed; this indicates unread work, not confirmation that the work is correct.
- Mark a tab that rang the bell, or whose long shell command finished (or failed), while
  it was not selected, until it is viewed.
- Read agent status from the CLI's own hooks without changing the user's CLI settings.
- Give an agent typed at a shell tab's prompt (`claude`, `copilot`) the status, attention and
  notifications of an agent tab until it exits, then show the tab as a shell again (shell
  integration).
- Show aggregate status on collapsed groups, such as the number of working
  sessions, running shell commands and sessions needing attention.
- Make sessions needing attention easy to locate and select.
- Ask the OS for attention (taskbar flash, urgency hint) when a tab needs attention or is
  ready for review while the window is in the background, and name the selected tab and the
  number of tabs needing attention in the window title.
- Support completion and attention notifications.
- When reliable agent status is unavailable, label terminal output activity as
  "recent activity" rather than claiming the agent is thinking or working.
- Do not treat a running process as proof that the agent is actively working,
  or terminal silence as proof that it is idle.
- When agent status can't start (its helper missing next to the app, or its listener
  failing), say so once per start in a warning that stays until dismissed, with the cause
  and the fix, and show quiet agent tabs as "Status unavailable".
- Always open the window, even when the start fails: bad command-line arguments or a
  program that can't start show the error (with Retry where it can help) in place of the
  terminal, and a folder that doesn't exist opens the tab in the home folder with a warning.

## Workspace Persistence

- Reopen the window with its last size, position, file explorer and viewer widths, and tabs (programs,
  folders, names, colors, pins, groups, order, and selection), starting fresh sessions.
- Clearly distinguish restoring a layout from restoring a live process or an
  agent's conversation.
- Keep preferences in a settings file that survives hand edits, other running windows and
  unknown or mistyped entries; a file that can't be read is set aside, never lost.
- Edit preferences on a settings page opened from the title bar: searchable pages of
  settings applied as they change, a reset per setting, the file's errors shown, and a
  button to open the settings file itself. The page takes the place of the terminal, the file
  explorer and the file viewer, which come back as they were when it closes.
- Let the user switch optional behavior on or off (hover cards, activity animations),
  applied live; a setting that depends on another is shown disabled with the reason.
- Let the user switch command history, the history popup and inline suggestions on or off,
  and clear the stored history and the saved session commands, with a confirmation.
- Let the user opt in to running again, in each restored shell tab, the command it was still
  running when the window closed, once its shell is at its prompt.
- Let the user turn off restoring the previous tabs at start and remembering the last shell
  command; the stored tab snapshot is kept untouched while restoring is off, except that
  clearing saved commands still removes them from it.
- Let the user turn off the file explorer and viewer: both panes and their entry points
  disappear after unsaved edits are resolved, nothing is watched or scanned for them, and
  file links in the terminal are offered to the system's own application instead.
- Let the user turn off git status outside the Git page: tabs show their folder instead of
  the branch, the explorer has no changed-file colors or git-ignored dimming, the hover card
  no `+N`, and no `git` runs for them; the Git page is unaffected.
- Let the user turn off in-app notifications for agent events; status and attention badges
  stay, and a crashed agent, failures and warnings are still shown.
- Let the user turn off agent status for `claude` / `copilot` typed at a shell prompt: shells
  started afterwards run them unchanged (no wrappers), shells already running keep theirs.

## Optional Behavior

- Make each major optional behavior switchable, rather than adding a switch for every
  action. Defaults keep today's behavior (a new feature's switch starts on; notification
  sound and diagnostic displays such as the performance readout start off). Theme, color
  schemes, opacity, blur, shell and icon choices are pickers or sliders, not extra switches.
- Switches are saved in the settings file (a missing or mistyped value uses its default) and
  apply live unless stated. A setting that needs another is shown disabled, keeping its value,
  with a caption naming the setting it needs.
- Command history is the master switch for the app's history features. Turning it off closes
  the popup and removes suggestions at once, but keeps the shell integration that folder
  tracking, agent status and close warnings need.
- Turning a feature off is not deleting its data: stored history and saved session commands
  are kept and unused while it is off, and removed only by explicit Clear actions. Saved
  commands are never rerun automatically.
- A feature that is off does no work for itself: no card clocks or diffs, suggestion searches,
  command-block metadata, toast queues, audio, animations or file scans and watchers. Work
  another enabled feature still needs continues.
- Safeguards are not switches: clipboard Allow/Deny, the unsaved-edit confirmation, warnings
  before closing busy tabs and persistent failure warnings always apply.

## Performance and Usability

- Prioritize Windows support.
- Keep typing, scrolling, resizing, and switching sessions responsive while
  multiple agents produce output.
- Minimize startup time, idle CPU usage, and memory overhead.
- Avoid unnecessary background polling and expensive output processing.
- Offer an optional performance readout in the title bar (frames per second, the slowest
  frame, the app's own CPU and memory); while on, it refreshes once a second, the one
  accepted exception to no work when idle.
- Keep the interface focused on terminals, organization, and session visibility.
- Show the version and build in an About dialog.
- Do not require an application account or a separate AI subscription beyond
  whatever the chosen CLI tools require.

## Out of Scope

- Built-in AI chat, model selection, prompt orchestration, or direct model API calls.
- Reimplementing Copilot CLI or Claude Code authentication, permissions, or
  conversation management.
- Recreating all features of Warp or a full IDE.
- Guaranteed survival of terminal processes after the application exits.

## Expected Experience

A user can open a project group, launch several Copilot CLI or Claude Code
sessions, distinguish them by name, color, and icon, and collapse the group
without losing visibility into activity or requests for attention. Reopening
the application restores the workspace organization without falsely implying
that previously running processes are still alive.
