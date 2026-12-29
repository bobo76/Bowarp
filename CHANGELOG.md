# Changelog

User-visible changes are listed by release. Maintenance work and internal refactors are
omitted unless they affect how the app is used.

## Unreleased

- Linux installer: the app's icon shows even when another app left an outdated icon cache; the
  desktop showed a gear instead.

## 0.4.21

- Startup and new tabs: the window opens without waiting for the saved tabs' programs, which start
  one after the other in the background, the selected tab's first. A new or restarted tab no
  longer freezes the window while its program starts; a slow start shows "Starting…" in the tab.

- Less work while agents and builds run: the file explorer and the Merge Requests page are no
  longer drawn again with every terminal update, an agent animating its title redraws nothing
  when the tab has its own name, and `git status` runs less often in large repositories.

- File viewer: a file renamed in the explorer stays open under its new name, unsaved edits
  included; saving no longer brings the old file back. New lines in a file with Windows line
  endings are saved with them. JSON and Gherkin files starting with a byte order mark are shown
  like the others.

- File explorer and viewer: on Windows, an expanded folder or an open file no longer keeps the
  folders above it, within the tab's folder, from being renamed. Both catch up when the system
  drops file changes, and the explorer no longer waits on slow folders to watch them. Switching to
  another window while typing a name keeps the editor open.

- Tabs: a `tabs.json` that can't be read is moved aside with a warning instead of being
  overwritten. Closing a tab behind the selected one leaves the search, the groups and the
  keyboard as they are; closing several asks about unsaved edits last. A tab's name editor left
  without typing no longer turns the program's title into the tab's own name. A restarted tab gets
  the keyboard back from its find bar and from the command palette.

- Terminal: a multi-line paste can no longer run its lines through a pasted Ctrl+C, Ctrl+Z or
  Ctrl+\. Text of a cancelled input method composition is no longer left drawn. Ctrl+click on a
  file path opens it also when Ctrl is released right after the click. A command picked in the
  history popup waits (up to half a second) for what you typed before it to show.

- bash tabs: with `erasedups` in `HISTCONTROL`, a command run before is reported again (but not
  one repeated straight away), and so are commands with a history shared between terminals.

- Remote tabs: reconnecting keeps tab characters, wrapped lines and half-received output in place,
  and never attaches to another session after the server restarted. A folder can start with `~`,
  and one that isn't there gives an error instead of starting in the server's own. A server of
  another version says so also when ssh prints a banner.

- Merge Requests: checks go on after the access token couldn't be read once; removing it, or
  unsubscribing from every project, clears the count; subscriptions made in another window of the
  app are kept. "Ready for review" always comes with the green dot. A second run in a folder whose
  branch is being checked out is refused.

- Git page: a conflicted file says so instead of "No changes", and Discard isn't offered for
  submodules and nested repositories, which it left as they were.

- Settings: `settings.json` may start with a byte order mark and may be a symbolic link, which
  saving keeps. On Windows, a window moved while maximized opens again on the right screen.

- Merge Requests: a second alert says when all the threads you wrote in on someone else's merge
  request are dealt with (resolved, or answered by the author), after the one for their first
  push. It comes also when the threads were only resolved, which now shows as "To re-check".

- Merge Requests: a To review row waiting for you to re-check, or on its author, shows how many of
  the threads you wrote in are resolved ("To re-check · 3 of 5 resolved").

- Merge Requests: the reminder about your threads still open counts from the author's first push or
  reply after your last comment, so an author who pushes often no longer puts it off or ends its
  snooze.

- Merge Requests: your approval counts as a review, even without a comment: the row says "Approved by
  you", its reminders end, and a later push shows and alerts "To re-check". Someone else's approval
  counts too: "Reviewed by others", or "No open threads" on your own merge request.

- Merge Requests: when you are an assigned reviewer, someone else's review no longer ends your
  reminder: the merge request stays "Waiting for review" and reminds you ("not reviewed by you yet")
  until you comment or approve.

- Merge Requests: "Ignore comments from" (Settings → Merge Requests, empty by default) takes the
  usernames of bots such as SonarQube or CI, whose comments then count in no state, alert, dot or
  reminder.

- Merge Requests: your own merge requests say what blocks their merge after their review state
  ("Conflicts", "Rebase needed", "Pipeline failed", "2 approvals missing"…), or "Ready to merge", with
  every known reason in the tooltip; the ones you can act on come right after those with threads to
  address. An alert says when one becomes ready (GitLab 15.6 or later).

- Merge Requests: agent prompts for your own merge requests with conflicts or a rebase needed, with a
  failed pipeline and ready to merge (Settings → Merge Requests → Agent prompts, empty by default).
  When several apply, the row's menu offers each and A runs the first.

- Merge Requests: an alert or reminder that comes while the page is open but the app is in the
  background is no longer lost. Toasts raised in the background stay until shortly after you come
  back to the window.

- Merge Requests: alerts and reminders can also go to the system's notifications while the window
  isn't active, so you see them from another app (Settings → Notifications → Merge request
  notifications, off by default).

- Merge Requests: an alert's or reminder's toast has a "Run" button when an agent prompt is set for
  that merge request: it starts the agent as A does on the row, without opening the page.

- Merge Requests: an agent can run in a git worktree of its own for each merge request, beside the
  project's folder, so uncommitted work there doesn't block it (Settings → Merge Requests → Run in a
  separate worktree, off by default).

- Merge Requests: the worktree made for a merge request is removed by itself once the merge request is
  merged or closed, with the ignored files in it (`.env`, build output). It is kept while a tab is in
  it or it holds work that isn't committed or pushed, and a toast says so once.

## 0.4.20

- Merge Requests: "Only notify me of merge requests I review" (Settings → Merge Requests →
  Reviewers, off by default) keeps notifications and reminders to your own merge requests and
  those you are an assigned reviewer of, and tells you when you are asked to review one.

- Merge Requests page: "List merge requests I review first" (Settings → Merge Requests →
  Reviewers, off by default) puts those you are an assigned reviewer of, and their projects, at
  the top of To review.

- Merge Requests page: "Show reviewers" (Settings → Merge Requests → Reviewers, off by default)
  says who reviews each merge request ("Reviewers: you and 2"), with "you" in bold and all their
  names on hover.

- Merge Requests: an in-app notification, with the green dot, when the pipeline of one of your
  merge requests fails, once per pipeline.

- Merge Requests: an in-app notification also when someone approves one of yours, when someone
  else resolves its last open thread, and when one you commented on needs a re-check (its author
  pushed or replied since), which also shows the green dot. Several news about one merge request
  come in one notification.

- Merge Requests page: each row has an "Open in browser" button before its title, which opens the
  merge request and marks it read like a click on the row.

- Merge Requests page: Retry shows a spinner while a failed refresh is tried again, for at least
  half a second, like Refresh; pressing R or clicking again meanwhile does nothing. R, the arrows
  and the page's other keys now also work while Retry has the keyboard.

- Merge Requests page: a merge request's review state and Draft mark are now plain labels, without
  the border and background that made them look like buttons.

## 0.4.19

- File explorer: deleting a file, or a folder that contains it, closes it in every tab's file
  viewer instead of leaving it open; a warning names each file whose unsaved edits are lost. The
  keyboard goes back to the terminal, unless a dialog is open or you are typing a name or a tab
  search.

- Windows: a tab whose program exits right after it starts now shows it as ended, instead of
  sometimes staying open as if it still ran.

- Claude Code tabs: a slow status hook no longer makes Claude Code refuse a tool call ("the hook
  did not finish, so this call was not run"), and hooks start faster, without a shell. Status
  hooks now need Claude Code 2.1.139 or later.

## 0.4.18

- Merge Requests: "Check out the merge request's branch first" (Settings → Merge Requests →
  Agent prompts, off by default) fetches and switches to the merge request's branch in the
  project's folder before its agent starts; refused with the reason, and no tab opened, when the
  working tree isn't clean, the local branch has diverged or the merge request comes from a fork.

- Merge Requests: each subscribed project can have a local folder (Settings → Merge Requests,
  typed, picked with Browse… or suggested from an open tab whose repository is that project); a
  merge request's agent tab then opens there, in the group of a tab already in that repository.

- Merge Requests: start an agent on a merge request whose next move is yours. Settings → Merge
  Requests → Agent prompts holds a prompt per state, with {iid}, {url}, {project} and {branch}
  filled in, and the agent to run it (Claude Code or Copilot CLI); "Run …" in the row's
  right-click menu or A opens it in a new tab. The prompt is not kept with the tab.

- Merge Requests page: each merge request says who approved it ("Approved by you", "Approved by
  2", "Approved by you and 2"), with their names on hover.

- Merge Requests page: snooze a reminder for 1 hour, 4 hours, 1 day or 1 week, or stop reminders
  for a merge request until its state changes, from its right-click menu or with S and X;
  the row says "Snoozed until …" or "Reminders stopped", and Resume reminders undoes either.

- Merge Requests: reminders about stuck merge requests, as an in-app notification and an alarm
  clock on the row and its project header, counted with the news: one nobody has reviewed yet,
  yours with threads to address, or one where the author answered but your threads are still
  open. Settings → Merge Requests → Reminders: a switch, "Remind after" and "Remind again every"
  (hours, 24 by default).

- Merge Requests page: a green dot marks a merge request with something new (one you haven't
  opened yet, or a comment by someone else since you last looked), and its project's header;
  opening it, "Mark as read" in its right-click menu or M clears it.

- Merge Requests: the page's sidebar row and the title bar button count the merge requests with
  something new (one you haven't opened yet, or a comment by someone else since you last looked);
  opening a merge request takes it off the count.

- Merge Requests: an in-app notification when someone else opens a merge request in a
  subscribed project or moves one out of Draft, and when someone comments on yours; click it to
  see it on the Merge Requests page. Follows the In-app notifications switch; none while the
  page shows. Checking GitLab now starts when the app starts.

- Merge Requests page: Mine and To review group their merge requests by project, under a
  header with the project's path and count, the project with the most urgent merge request
  first; rows no longer repeat the project path.

## 0.4.17

- Merge Requests page: each merge request shows its review state (Waiting for review, N threads
  to address, To re-check, Waiting on reviewers or author, ...) as a chip, and each list puts
  first what waits on you, then the longest waiting.
- Merge Requests page: lists the open merge requests of subscribed projects in "Mine" and "To
  review" (others' Drafts hidden behind a count), each with its project, number, author and
  time since its last update; click or Enter opens it in the browser, right-click offers Copy
  link. Refreshed every 5 minutes ("Check every" in Settings → Merge Requests) and with Refresh
  (R); a failed refresh keeps the last lists under a banner with Retry.
- Merge Requests: subscribe to GitLab projects from Settings → Merge Requests ("Add projects…")
  or the page (its button, or P): search your projects, or paste a project's path, page URL or
  git remote; Enter or a click subscribes or unsubscribes, × in Settings removes one.
- Merge Requests page: a new page opened from the title bar's pull-request button or
  Ctrl+Shift+M (again, back to the tab), with its own sidebar row like the Git page; it says
  when GitLab isn't connected yet (with a button to its settings). The "Merge Requests page"
  switch (Settings → Merge Requests) turns it off. Lists come in later releases.
- Settings → Merge Requests: Test connection checks the GitLab URL and token and says who they
  connect as (and when the token expires), or why not: unreachable, no answer, token rejected,
  missing read_api scope, not a GitLab server. Saving a token tests it once. TLS is checked by
  the system, and the Windows proxy setting (with its bypass list) or the proxy environment
  variables are used.
- Settings: a new Merge Requests page takes the GitLab instance URL (self-hosted included) and a
  personal access token, kept in the system's credential store (Windows Credential Manager, the
  macOS Keychain or the Linux Secret Service), never in the settings file; Remove token deletes it.
- Git page: the branch picker shows the current branch's name in neon green.

## 0.4.16

- Git page: the repository picker lists repositories by name (ignoring case) instead of in tab
  order; the page still opens on the selected tab's repository.
- File viewer: Ctrl+F searches the Gherkin page (scenario names, steps, tables and doc strings),
  like rendered Markdown.
- File viewer: `.feature` files open as a readable Gherkin page (Feature, Rules, a card per
  Background and Scenario with tags, bold step keywords, tables and doc strings), in any
  spoken language Gherkin supports; Raw shows the file as written.
- File viewer: when a reload turns a shown JSON or Gherkin file unreadable, the keyboard moves
  to its source instead of being lost.
- Git page: the diff shows scroll bars when it is taller or wider than the pane, so the end of a
  long line can be reached; Shift+wheel and trackpads scroll it sideways.
- Command history: commands last run in the tab's current folder come first, both in the inline
  suggestion and in the history popup (nearest the prompt, set apart by a thin line), under
  "All" too.
- WSL tabs open in the distro's Linux home folder instead of the Windows folder (`/mnt/c/...`),
  unless the folder is already inside that distro. Settings → Terminal → **WSL tabs start in**:
  "Home, unless the folder is in the distro" (default), "Home" or "Current folder".
- Settings → Workspace → **Restart running commands** (off by default): a shell tab that was
  still running a command when the window closed (a dev server, a watcher) runs it again at the
  next start, once its shell shows its prompt. Typing in the tab first cancels it.
- Git page: the diff highlights the words that changed inside a changed line (Settings → Git →
  Diff highlight: Words or Characters). The "Added" and "Removed" colors in Settings → Git now
  color the changed text, and the whole line gets a dimmed version of the same color, so one
  pick sets both; a color set before now shows brighter, on the changed text.
- Git page: Discard All in a new repository with only untracked files deletes them instead of
  failing. Watching for changes no longer freezes the window on a network or WSL repository,
  and a folder that couldn't be watched is tried again at the next status.
- Settings: a change whose save failed (a read-only settings file, say) is no longer undone
  when the settings are read again; it is saved at the next change that succeeds.
- Start-up: `agent-workspace claude .` (or any relative folder) saves the tab with the full
  path, so it reopens in the right project; a folder name that isn't valid Unicode no longer
  stops the app from starting.
- Terminal search: the highlighted match stays on the same text while output scrolls.
- Terminal: an emoji written with a variation selector (`⚙️`, `☀️`, `❤️`) takes two columns, as
  the program expects: Claude Code tables with one no longer shift their borders or leave stray
  `│` characters behind.
- Terminal: switching tabs by key while holding a mouse button in a program that tracks the
  mouse no longer leaves the button held when you come back.
- Tab cards: a reftable repository's branch no longer shows as ".invalid".
- Remote hosts: Stop server lists each session's title instead of its client count; a session
  whose start was answered too late is ended on the server instead of left running.
- "Open externally?" shows the file's path as written, not with doubled backslashes.
- Remote daemon on a Windows server: `proxy` refuses a pipe created by another user, and the
  pipe is named after the user's SID, so a local and a domain account with the same name no
  longer collide. The new version doesn't find a daemon started by an older one: run
  `agentws-server stop` before updating.
- Windows: after a crash, a stale tab lock whose process id now belongs to another program no
  longer opens every start as a window whose tabs aren't saved.
- File viewer: opening a file on a network or WSL path no longer freezes the window while its
  folder starts being watched.
- Shell tabs: when the shell integration scripts can't be written (a read-only settings folder,
  a full disk), a warning says so at start instead of tabs silently losing command history and
  Running status.

## 0.4.13

- File viewer: large JSON and SVG files no longer freeze the window while they open or reload:
  the JSON is pretty-printed and the SVG drawn in the background.

## 0.4.12

- File viewer: long Markdown files open faster and scroll smoothly, and typing in a terminal
  no longer lags while one is shown: the page lays out only the part in view. The folder line
  above the page stays in place instead of scrolling away with it.

## 0.4.11

- Performance: sidebar animations, hover and typing in the tab search no longer redraw the
  terminal, so agents working in the background cost less CPU.
- Terminal: box-drawing characters (light, heavy, double and dashed lines, their junctions,
  rounded corners and diagonals) and block elements are drawn to fill the cell, so frames and
  bars join without gaps between rows and columns.
- Sidebar: tab names and folders use the row's whole width; the menu and close buttons show
  only while the pointer is over the row (the selected row too), fading over the end of the
  text, and stay while that tab's menu is open. Ctrl+Shift+W and the right-click menu still
  work on the selected tab.

## 0.4.10

- Command palette: Ctrl+Shift+P opens a search over the app's actions, each with its
  shortcut, and over the tabs by name; Enter runs the best match (an action runs on the
  selected tab, a tab is selected). The key can be changed on the Keyboard page.
- Command palette: the selected tab's menu commands (Pin, Move to group, Copy branch name,
  Restart, Close other tabs...) are listed too, when its menu would offer them.
- File viewer: fixing a file in the "Not valid JSON" view and saving it shows it laid out at
  once, with the keyboard still in the viewer; before, the error stayed until reopened.
- File explorer: a folder that is slow to read (a network share, a WSL path) shows "Loading…"
  under it until its entries come; revealing a folder from the viewer no longer waits on the
  disk.

## 0.4.9

- Claude Code tabs: interrupting a turn with Esc or Ctrl+C shows the tab Idle at once; before,
  it stayed Working, since Claude Code reports nothing on an interrupt.
- Subagents: an agent tab's subagent count is a bare number after the name (blue, orange
  while one waits for you), no longer in a ring, and it stands still whether the list is out
  or folded in; a folded list no longer redraws the window several times a second.
- Tab menu: "Mark as ready for review" on an Idle Claude Code or Copilot tab puts back the
  green check, so a finished turn you only glanced at stays in Ctrl+Shift+A's Ready for
  review pass and the group card's count until you select the tab again.
- Performance readout: Settings → About → Diagnostics → "Performance readout" (off by
  default) shows the window's frames per second, its slowest frame, and the app's CPU and
  memory at the right of the title bar, refreshed every second. A key can be bound to
  `TogglePerformanceReadout` on the Keyboard page.
- Terminal links: paths holding CJK characters or emoji are now detected (Ctrl+click).
- Remote tabs: a paste over 16 MB arrives whole; before, it silently stopped all typing in
  the tab until the connection dropped about 45 s later.
- Settings → Remote hosts: editing or removing a host acts on that host even when another
  app window or a hand edit reordered the list meanwhile.
- Saved tabs: after running an older version, a tab or color it doesn't know drops only that
  tab (or its color) at start-up; before, every saved tab was lost.
- Links: a `file://` link naming another computer (`file://server/share/x`) is no longer a
  link in the terminal (one naming this computer, as `ls --hyperlink` writes, still opens),
  and a Markdown link in the file viewer opens only web and mail
  addresses; others (`smb:`, network shares, other registered handlers) show "Can't open".
- File viewer: opening a FIFO, a device or a link to one (`notes.txt -> /dev/zero`) says
  "Only regular files can be shown." instead of hanging or running out of memory.
- Git page: Discard all deletes only the untracked files its confirmation counted; a file
  created meanwhile (by an agent, say) is kept. With more than 10,000 changed files it
  refuses and says why, since the confirmation can't list them all.
- Remote tabs: connecting to a host that is reachable but never answers (a stuck server, a
  shell startup file waiting for input) now fails after 30 s with "the server did not answer",
  instead of waiting forever and holding up every other tab on that host.
- Remote servers on Linux: `agentws-server proxy` refuses a daemon socket owned by another
  user, and a client sending a bad terminal size can no longer crash the server.

## 0.4.6

- Git page: switch branches from the header. Click the branch name (or press B in the list or
  diff) to open a picker with a filter, local branches first, then remote ones; picking a
  remote branch creates a local branch tracking it. A switch needs a clean working tree
  (nothing staged, changed or untracked) and never stashes or discards; when a tab working in
  the repository is busy, or a file there has unsaved edits, it asks first. Tabs in the
  repository show the new branch afterwards.
- Git page: drag the divider between the file list and the diff to resize the list
  (double-click resets it); its width is kept. On a narrow window the list shrinks first so the
  diff stays readable.
- Git page: a long file name is cut short with "…" so the stage and discard buttons stay in
  reach; hover the name for the full path.
- PowerShell tabs restored after a restart offer their last command, as bash and zsh tabs do.
  Lines PSReadLine keeps out of its history (passwords, tokens) are not saved, and commands
  like `Clear-Host` or `cls` never replace the saved one.
- File viewer: Ctrl+F searches a rendered Markdown file. Every match is highlighted, Enter and
  Shift+Enter move between them, and the bar shows the count, with Match case (Alt+C) and
  Whole word (Alt+W) toggles. A selected word starts the search there; Esc closes the bar.
- Settings → Git: a **Git status in tabs and explorer** switch (on). Off: tabs show their
  folder instead of the branch, the explorer drops changed-file colors and git-ignored dimming,
  the hover card shows no `+N`, and no `git` runs for them. The Git page is unaffected. The
  settings group "Git page" is now "Git".
- Windows: the explorer colors changed files again in a folder reached through a short (8.3)
  name such as `C:\Users\RUNNER~1`.
- `+` menu, remote hosts: **Open in folder…** in each host's submenu opens a shell, Claude
  Code or Copilot CLI in a folder you type on that host, offering the selected tab's folder
  there, else the last one used. The host's Shell, Claude Code and Copilot CLI entries start
  in the selected tab's folder when that tab runs on the same host, as the top-level entries
  do, and send the agents' launch arguments from the settings, as the top-level entries do.
- With a remote tab selected, the `+` menu's first entry and its agents say which host they
  open on ("Claude Code · box"), and the first entry opens the host's shell, as New tab does.

## 0.4.5

- Git page: discard a file's unstaged changes with the ↶ button on its row in Changes or the
  `R` key, or every unstaged change with Discard all on the Changes header, after a
  confirmation. A tracked file goes back to its staged content; an untracked file is deleted.
  `S` and `U` stage and unstage the selected file, as they do lines in the diff.
- On Windows, a tab or group hover card closes when the pointer leaves the window. Before,
  it stayed open until the pointer came back and left its row.
- The file explorer's Delete moves files and folders to the system trash (Recycle Bin or the
  desktop's trash) instead of deleting them for good. Where there is no trash (a network
  mount, a WSL path), it asks again before deleting permanently.
- Settings → Remote hosts: **Start** and **Stop** for each host's server. Start keeps it
  running until stopped; Stop asks first, listing the sessions that would end. New
  `agentws-server start` and `stop [--force]` commands. The protocol is now 7: update
  `agentws-server` on the hosts together with the app.
- Each remote host's `+` submenu shows its server's last known state and a **Check server**
  entry.

## 0.4.4

- The "Git page" switch moved from Settings → Workspace to the top of Settings → Git.
- Closing the window asks again after "Save changes?" was cancelled with its Cancel button.
  Before, the window's close button and Alt+F4 then did nothing, not even ask about busy
  tabs, until the app was restarted.
- The window can't be made narrower than 720 px or lower than 400 px. Before, it could be
  shrunk until the file viewer was pushed past its right edge.
- On Windows, Ctrl+V in a Claude Code tab attaches a copied image (a screenshot from
  PrtSc, Alt+PrtSc or Win+Shift+S). Before, it did nothing: Claude Code reads an image with
  Alt+V there, not Ctrl+V.

## 0.4.3

- `agentws-server show <id> [--scrollback]` prints a session's screen (and its history) as
  plain text on the server, without attaching, so the tab showing it keeps its size. The app
  and `agentws-server` must be updated together (protocol version 6).

## 0.4.2

- An app whose network dropped leaves `agentws-server list` within about 45 s, without
  configuring sshd: the server pings each app and drops one that stops answering. The app
  and `agentws-server` must be updated together (protocol version 5).

## 0.4.1

- `agentws-server list` names the machine of each attached app, in a column after the client
  count. An app that reconnects after losing its connection replaces it at once instead of
  counting twice. The app and `agentws-server` must be updated together (protocol version 4).

## 0.4.0

- `agentws-server list` shows how many apps are attached to each session, in a column
  before the title, also for a session whose program exited. The app and `agentws-server`
  must be updated together (protocol version 3).

## 0.3.9

- Open the Git page with Ctrl+Shift+G (Cmd+Shift+G on macOS); pressed again, it goes back to
  the tab. The key is never sent to the terminal, shows in the title bar button's tooltip and
  can be rebound on the Keyboard settings page.
- The Git page now opens on the selected tab's repository, from the key or the title bar
  button.
- Add a "Git page" switch (Settings → Workspace, on): off hides the title bar button, closes
  the page and its sidebar row and makes the key do nothing; commit messages being written
  are kept.

## 0.3.8

- Add a "Changed files" piece to Settings → Tab hover card for the list of changed files
  under +N. It is off initially, so the hover card now shows only +N until it is turned on;
  it needs Changes on.

## 0.3.7

- Right-click in the terminal for a menu: Copy, Paste, Select all, Search and Clear
  scrollback, plus Open link and Copy link on a link; each entry shows its shortcut. When a
  program tracks the mouse, Shift+right-click opens it. Clear scrollback is unavailable while
  a full-screen program shows.
- Add "Select all" and "Clear scrollback" terminal actions, with no default key, which can be
  bound on the Keyboard settings page.

## 0.3.6

- Ask before pasting text with line breaks when the program hasn't turned on bracketed paste
  (cmd, a nested shell, plain ssh), where each line would run as a command at once: "Paste 4
  lines?" with a preview, Paste (Enter) or Cancel (Esc). Applies to Ctrl+Shift+V,
  Shift+Insert, Ctrl+V and the middle click.

## 0.3.5

- Size the file viewer from the space the sidebar and explorer leave, and keep the terminal
  at least 480 px (about 60 columns) wide beside it. A saved viewer width now gives a
  narrower viewer than before. Dragging the divider in a window too narrow for both panes
  no longer changes the saved width.

## 0.3.4

- Restart an exited tab in place: a Restart button on the exit bar, Enter on the exited tab,
  or Restart in the tab menu starts the same program again in its last folder (remote tabs on
  their host), keeping the tab's name, color and place. The scrollback is cleared; Claude Code
  and Copilot CLI start a new conversation.
- Mark a tab whose program failed (nonzero or unknown exit code) with a red badge and `×`,
  and show "Exited (3)" in its hover card; a clean exit keeps a grey ring, now easier to see.
- Hide the cursor once a tab's program has exited.

## 0.3.3

- Open the window when the start fails instead of quitting silently (on Windows the app
  seemed not to start): bad command-line arguments show the error and the usage in place of
  the terminal (or in a toast when saved tabs were restored), and a shell or agent that can't
  start shows the error with Retry and Open settings, next to the usual new-tab buttons.
- Open a tab in the home folder, with a warning naming the path, when the folder given on the
  command line doesn't exist or isn't a folder.

## 0.3.2

- Ask the OS for attention when a tab needs attention or is ready for review while the window
  is in the background (taskbar flash on Windows, urgency hint on X11; nothing on Wayland).
  Follows the "In-app notifications" setting.
- Show the selected tab's name in the window title, prefixed "(N)" while N tabs need
  attention; "Settings" or "Git" while those pages show.

## 0.3.1

- Git Bash: accepting the restored last command (Right arrow) after a restart no longer
  sometimes loses its first letter. Tabs now start at the terminal's size instead of 80x24.

## 0.3.0

- Drag a group header to move the group, with its tabs, in the sidebar.
- Tab names, pins, order, groups and colors, and opened and closed tabs, are saved as they
  change instead of only when the window closes, so a crash or a killed session keeps them.
- A second window (started while another runs) says that its tabs are not saved or restored.
- A restored Claude Code tab offers to resume the conversation it had when the window closed
  (Resume it / Start new, in a bar above the terminal); a conversation Claude Code no longer
  has starts a new one with a warning.
- See what the agent changed: the tab's hover card lists the changed files under `+N` (with
  their status and line counts), and clicking one opens it in the viewer. The file explorer
  colors changed files and the folders holding them.
- Back and Forward through the tabs you selected, like a browser: ← → buttons in the sidebar
  header and Ctrl+Alt+Left / Ctrl+Alt+Right. Ctrl+` switches with the last tab selected.
  Closed tabs drop out of the history. All three can be rebound on Settings → Keyboard.
- File viewer: "Discard changes?" is now "Save changes?" with Save (the default, Enter),
  Discard and Cancel, when opening another file or closing the viewer or the tab.
- Closing the window asks about files with unsaved edits in the viewer (Save all / Discard /
  Cancel) instead of dropping the edits.
- Remote tabs: a session whose scrollback is too large to send at once (dense truecolor
  output) attaches again with its oldest scrollback lines left out, instead of disconnecting
  every tab on that host. The server no longer keeps a closed session's screen in memory.
- Holding Ctrl over a network path (`\\host\share\…`) in terminal output no longer freezes the
  window on Windows while it tries to reach that host; such paths are not links.
- Holding Ctrl over a path on a network drive or mount that does not answer (a mapped drive,
  NFS, sshfs) no longer freezes the window: the file is looked up in the background.
- Windows: deleting a folder link or junction in the file explorer works (it removed nothing
  and showed "permission denied"); the folder it points to is kept.
- Git page (title bar button): see what changed in the repositories the tabs are in, stage or
  unstage files, hunks or single lines from the diff, and commit with a message (Ctrl+Enter);
  hooks run, and a failure shows git's message. The page never changes your files.
- Settings has a Git page to choose the Git diff's colors: background, text, added and
  removed lines. Added and removed lines now default
  to `#14803D` and `#7F1D1D`, and a selected line shows lighter.

## 0.2.61

- Settings → Remote hosts: Check no longer takes 20 seconds on hosts whose ssh config keeps a
  shared connection open (`ControlPersist`).
- `agentws-server status` reports an error instead of "not running" when it can't reach the
  server's socket, and gives up after 5 seconds on a server that doesn't answer.

## 0.2.60

- Settings → Remote hosts shows each host's server state on a line above its fields, with a
  Check button: Connected while a tab uses it, and after a check whether the server is
  running (with its session count and version), not running, unreachable (ssh's message),
  not found, too old to report or not answering. Checks run only when you press Check.
- `agentws-server status` prints whether the server runs on that machine, its version,
  protocol and session count, without starting it.

## 0.2.59

- Remote tabs show a server icon on their second line in the sidebar, and their hover card
  names the host (its name from Settings → Remote hosts, else the ssh destination).

## 0.2.58

- Remote tabs (docs/remote.md): shells, Claude Code and Copilot CLI running on another
  machine through `agentws-server` over ssh, and still running there when the connection
  drops. Hosts are set on the new settings page Remote hosts (name, ssh destination, server
  program) and each gets a submenu in the `+` menu; `agent-workspace --remote <host>` opens one
  from the command line. Connecting doesn't block the window: a toast shows meanwhile, and
  ssh's error stays on screen until dismissed when it fails.
- Claude Code and Copilot CLI tabs show their running subagents: their count in a ring after the
  tab name (turning while the list is folded in, orange while one waits for you) and their list
  under the row (description or type, a warning mark while waiting); click the ring to fold the
  list. The tab's own status is unchanged.
- Remote sessions: a systemd user unit (`crates/remote/systemd/agentws-server.service`) keeps
  `agentws-server` running on the server instead of starting it on the first connection, and
  docs/remote.md explains the `command not found` an ssh login gives when `~/.cargo/bin` is
  only added by rustup's line at the end of Ubuntu's `~/.bashrc`.
- Remote tabs show their folder on the server, and follow `cd`. With a remote tab selected,
  Claude Code or Copilot CLI in the `+` menu, "New tab" and Duplicate open on the same server
  in that folder (they opened on this machine before), and an agent that exits in a remote tab
  falls back to the server's shell. The app and `agentws-server` must be updated together
  (protocol version 2).
- A remote tab whose connection drops shows Disconnected (an unplug badge and a banner with the
  reason) instead of "Process exited", with Reconnect in the banner and the tab's right-click
  menu: it attaches to the session still running on the server, screen included, for all the
  host's disconnected tabs at once. A session closed on the server meanwhile offers Start new.

## 0.2.57

- Add the switch "Agent status for agents typed at the prompt" (Settings, Terminal, Agents at
  the prompt; on by default): off, `claude` and `copilot` typed in bash, zsh and PowerShell
  tabs run as plain programs, without agent status. Applies to newly started shells.

## 0.2.56

- Typing `claude` or `copilot` in a PowerShell or Windows PowerShell tab now runs the agent in
  place with its status, attention and toasts, as in bash and zsh tabs. One-shot and piped
  runs, and `claude --settings ...`, run unchanged; type `claude.exe` (or `.cmd`) to skip it.
  An alias of yours that points at the agent program gets the status too; your own functions
  are kept as they are.
- PowerShell tabs now report each command's exit status, so the exit toast of an agent run in
  place shows its code, and your own prompt (oh-my-posh, starship) sees the real last status.

## 0.2.55

- Typing `claude` or `copilot` at a bash or zsh tab's prompt now runs the agent in place with
  its status, attention and toasts; the tab is a shell tab again as soon as the agent exits,
  so `claude; make` shows `make` as a running command. Your own alias starting with `claude` /
  `copilot` gets the status too; other aliases and functions are kept as they are.
- One-shot and piped runs (`claude -p`, `--version`, `--help`, subcommands such as
  `claude mcp`, `echo x | claude -p`), `claude --settings ...`, `command claude` and `\claude`
  run unchanged, without agent status.

## 0.2.54

- Show agent status in place in bash and zsh tabs: Claude Code or Copilot CLI started with
  the tab's hook settings after the agent mark (see README) gets the agent's icon, status,
  hover card, attention and toasts; the tab is a plain shell tab again when the command ends.
  Typing plain `claude` / `copilot` will do this in a later version.
- Shell tabs now get the hook variables (`AGENTWS_CLAUDE_SETTINGS`,
  `AGENTWS_COPILOT_PLUGIN`, ...) in their environment.

## 0.2.53

- Down in "Search tabs..." now moves the keyboard into the tab list while a search is typed
  too, as Tab does, so the focus ring shows and F2 renames the match; Up still steps through
  the matches in the field.
- The tab menu no longer shows F2 next to "Rename tab": the key only works while the tab list
  has the keyboard, not after clicking a tab.

## 0.2.52

- Rename the selected tab with F2 while the sidebar tab list has the keyboard; the terminal
  still gets F2. The key is "Rename tab" on the Keyboard settings page and shows next to
  "Rename tab" in the tab menu. When the rename ends the keyboard goes back to the list.
- Enter in a tab or group name editor no longer also ends a tab search and moves the keyboard
  to the terminal.

## 0.2.51

- Move the keyboard into the sidebar tab list: Tab (or Down with an empty query) in "Search
  tabs..." enters it, Up / Down / Home / End select tabs, Enter, Escape or Tab return to the
  terminal and clear the search, Shift+Tab goes back to the field. A focus ring marks the row.

## 0.2.50

- Add "Reset name" to the tab menu of a renamed tab: the tab shows the program's title again
  (the agent's own name for Claude Code and Copilot tabs).

## 0.2.45

- Show the turning working spinner on renamed Claude Code tabs, whose custom name hides
  Claude Code's own animated title.
- When an agent's status hooks can't be installed for a tab, a warning now appears in the app
  instead of only on the console (which Windows release builds don't have).
- Agent status keeps arriving from sessions started by an older running instance after the
  app is upgraded in place.

## 0.2.43

- Keep agent launch arguments and font-family edits when leaving their Settings fields.
- Clarify that clipboard Ask / Allow / Deny controls terminal OSC 52 writes, not native
  clipboard access by programs such as Claude Code and Copilot CLI.
- Known Copilot Autopilot sessions ignore automatically approved permission hooks instead of
  showing false Waiting notices; real questions still need attention. Launch mode is available
  before the optional extension's first report.
- Copilot launch mode follows flag precedence: the last `--mode` wins, while
  `--plan --mode autopilot` starts in Plan and keeps permission attention enabled.
- Window opacity now also applies to the sidebar and file explorer, including selected and
  hovered rows, while the file viewer, Settings, title bar and overlays stay opaque.
- Extend the Windows Mica backdrop into the client area and reset the frame extension when
  leaving Mica. A failed DWM call now shows a persistent warning instead of failing silently.

## 0.2.42

- A softer light theme: warm grey surfaces instead of white, darker muted text, visible
  borders, and status colors that stay readable on the light sidebar.
- A Sepia theme: paper-toned surfaces with brown text and accents.
- Settings > Appearance picks the theme from a Theme dropdown (Dark / Light / Sepia) instead
  of a Light theme switch.
- The terminal follows the theme: Light and Sepia get light terminal colors. A Terminal colors
  setting keeps a fixed scheme instead (e.g. a dark terminal with the Light theme); changing it
  repaints open tabs at once.

## 0.2.41

- Keep command history per shell: each shell keeps its own newest 2 000 commands, and the
  inline suggestion comes from the tab's own shell only, so a PowerShell tab no longer
  suggests bash commands.
- The HISTORY popup opens on the tab's shell, with a chip per shell plus "All"; switch with
  Alt + the chip's underlined letter (press again for the next chip with that letter) or a
  click. Delete forgets a command in the selected shell only, or in every shell under "All".
- Commands saved before this version have no shell: they show under "All" only and are no
  longer suggested inline.

## 0.2.40

- Copilot CLI tabs show Waiting again while a permission prompt is open, and now also while
  Copilot asks a question ("Waiting for your reply"), with the toast and Ctrl+Shift+A; the
  status stays Waiting until the prompt is answered.

## 0.2.39

- Dim the entries git ignores in the file explorer (`target/`, `.git`, `*.log`...), keeping
  the folder order; folders outside a repository show as before. Saving a `.gitignore`
  updates the dimming of the open folders.
- The working Copilot tab's spinner turns once a second (was every two seconds); several
  working Copilot tabs now turn together on one timer instead of one each.

## 0.2.38

- Keep the window open when the last tab closes: it shows "No open tabs" with a button per
  shell and agent (the default shell first, focused), and the sidebar keeps every group.
  Ctrl+Shift+T opens the new tab in the last closed tab's folder.
- Keep the groups (names, colors, order) at the next start when no tab was open on quit; the
  default shell opens as the first tab.
- With no tab open, tab shortcuts (Ctrl+Shift+W, Ctrl+Tab, Ctrl+1..9) do nothing, the file
  explorer is hidden until the next tab, and "Open settings file" is disabled.

## 0.2.37

- Say when agent status is off at start (for example "Agent status is off: agentws-hook not
  found next to the app. Reinstall to fix."), in a warning that stays until closed. Quiet
  Claude Code tabs then read "Status unavailable" instead of "No recent output".

## 0.2.36

- Open new tabs (the `+` menu, Ctrl+Shift+T, the explorer's "Open in new tab") right below
  the selected tab, in its group, instead of at the end of the group or list. With a pinned
  tab selected, a new or duplicated tab goes first after the pinned tabs.

## 0.2.35

- Hide the file explorer while the settings page shows; it comes back as it was (width,
  expanded folders) when the page closes. The explorer button and Ctrl+| on the page leave
  the page and show the explorer.

## 0.2.34

- Attention toasts say what the agent waits for: "Waiting for permission" or "Waiting for
  your reply" (a bell still shows "Needs attention"); hovering the toast shows the key that
  goes to the next tab needing attention.

## 0.2.33

- Don't show tab and group hover cards while a name is being edited, or a menu or dialog is
  open; a card hidden that way shows again once the pointer leaves the row and comes back.
- After dropping a dragged tab, the card under the pointer no longer pops up at once.

## 0.2.32

- Hide the file viewer while the settings page shows, so the page gets the full width; the
  viewer keeps its file and unsaved edits and comes back with the tab.
- **Open settings file** and opening a file from the explorer while the settings page shows
  now go back to the selected tab and show the file there, instead of beside the page.

## 0.2.31

- Add **Clipboard writes from programs** (Ask, Allow, Deny) to Settings → Terminal → Clipboard,
  also `clipboard_writes` in the settings file: Allow or Deny answers every program's clipboard
  write in every tab without showing the notice.
- Fix the Linux release build not starting on Ubuntu 24.04 (it needed glibc 2.43).

## 0.2.30

- Show a blue ring turning in quarter steps left of a working Copilot tab's title in the
  sidebar; it stops when Copilot is no longer working. With **Activity animations** off it
  stays still. It doesn't animate in a collapsed group or a minimized window.
- Stop the Running badge's pulse while the window is minimized.

## 0.2.29

- Add **Opacity** (30-100 %) and **Background blur** to Settings → Appearance → Window, also
  `window_opacity` and `window_blur` in the settings file. Opacity applies live to the
  terminal's default background only; text, colored cells and the rest of the window stay
  opaque.
- Blur offers None / Acrylic / Mica on Windows (Mica uses Acrylic before Windows 11 22H2) and
  None / Blur on KDE Plasma (Wayland). Elsewhere, or at 100 % opacity, the choice is disabled
  and says why.
- Save a slider value (such as the font size) when no settings file exists yet; it was lost.

## 0.2.28

- Add a **Keyboard** settings page to edit shortcuts: click a key to record a new one, **+** to
  add a key, **×** to remove one, **Reset to default** per action and **Reset all**. A key
  taken from another action moves to the new one, and a notice says so.
- Refuse keys that belong to the terminal program while recording: typing keys and Ctrl or
  Alt plus a letter alone (Ctrl+D, Ctrl+C, Alt+B). Esc cancels recording.
- Show the keys in use in menu and tooltip hints, and no key while an action is unbound. The
  explorer hint now reads Ctrl+|, the key that is actually bound.

## 0.2.27

- Rebind, add or remove keyboard shortcuts with a `"keybindings"` section in the settings file,
  e.g. `{"ctrl-v": null, "ctrl-alt-t": "NewTab"}`. A removed shortcut's key goes to the
  program, so `"ctrl-v": null` gives bash and vim their Ctrl+V back. Changes apply when the
  settings are read again (opening Settings or saving the file in the viewer).
- List each skipped shortcut entry (unknown action, key that can't be read) on the settings
  page; the other entries still apply.
- Allow rebinding F11 (full screen) like the other shortcuts.

## 0.2.26

- Ask before a program writes the clipboard or the primary selection (OSC 52, e.g. Copilot
  CLI's copy on Windows, tmux, vim): a notice above the terminal shows the text's size and a
  preview, and **Allow** (Ctrl+Shift+Y), **Deny** (Ctrl+Shift+N) or **Always for this tab**
  answers it. A newer write replaces the waiting one, and a background tab with a waiting write
  shows Needs attention.
- Show both texts in the notice when a program writes different text to the clipboard and
  the primary selection.

## 0.2.25

- Ask before closing a tab whose command is still running or whose agent is working or
  waiting for an answer. Closing several tabs (a group, other tabs, tabs below) or the window
  asks once and lists every busy tab; idle prompts and idle agents close without asking.
- Refuse an unknown session kind on the command line (such as a typo, or a folder given
  without `shell`/`claude`/`copilot`) with a usage message instead of opening a shell.

## 0.2.24

- Add an **In-app notifications** switch (Settings → Notifications). Off hides agent
  status toasts (Needs attention, Ready for review, clean exits); status and attention
  badges stay, and a crashed agent, user-action feedback and persistent warnings still show.

## 0.2.23

- Add a **File explorer and viewer** switch (Settings → Workspace). Off resolves unsaved
  edits first (Discard or Cancel), then hides both panes and their shortcuts and stops
  watching folders; terminal file links ask to open externally. Pane widths stay saved.

## 0.2.22

- Add a Workspace settings page with **Restore previous tabs** and **Remember last shell
  command** switches. Turning restoring off takes effect at the next start and leaves the
  saved tab snapshot untouched; clearing saved session commands also removes them from that
  retained snapshot. Remembering the last command needs both Command history and restoring
  on, and is shown disabled otherwise.

## 0.2.21

- Add **Command history**, **History popup** and **Inline suggestions** switches
  (Settings → Terminal); the last two are disabled while command history is off. Existing
  history is kept, not erased, while a feature is off.
- Add **Clear history** and **Clear saved session commands** buttons that act after a confirmation;
  a failed clear shows an error.

## 0.2.20

- Add **Group hover cards** and **Activity animations** switches (Settings → Appearance).
  Controls that depend on another switch now show as disabled with the reason.

## 0.2.19

- Keep workspace shortcuts from also reaching the terminal, including preventing
  Ctrl+Shift+D from sending EOF to the tab being duplicated.
- Save last-command snapshots in the background without a debounce delay; normal close
  waits for the latest state. A crash can still lose queued or in-flight updates.
- Clean up Copilot permission plugins when sessions close, exit, are replaced or fail
  to launch, and remove stale plugins from exited instances at startup.
- Explain Windows path quoting in agent argument settings.

## 0.2.18

- Label unread background agent completions "Ready for review" in the sidebar, tab hover
  cards, group summaries and existing completion toast. Selecting the tab restores Idle;
  new Working or Needs attention reports replace it. This does not certify the work's correctness.

## 0.2.17

- Offer a restored bash/zsh tab's last useful command as a one-shot suggestion, accepted
  with Right or End, never run automatically.
- Configure tab hover cards and individual details on the Appearance settings page.
- Mark Copilot CLI tabs Waiting on permission requests through isolated per-tab plugins
  (CLI 1.0.103); Working/Idle still use terminal progress reports.
- Configure extra Claude Code and Copilot CLI launch arguments on the Terminal settings
  page; restored and duplicated tabs keep their original arguments.

## 0.2.16

- Close a focused Settings page from the gear button, or focus it first from another pane.
- Add a file viewer overflow menu for Save and Raw/Rendered, keeping the existing controls.
- Show a persistent warning with the failure reason when startup uses a fallback shell.
- Show tab counts and Working/Waiting/Done totals when hovering a group, including empty groups.
- Show silent in-app toasts when background agents need attention, finish a turn, or exit;
  click a toast to select its tab.
- Persist a light/dark UI choice and apply it live without changing terminal colors.

## 0.2.15

- Show Copilot CLI's interaction mode in the tab hover card through an optional extension.
- Search terminal output and scrollback with Ctrl+Shift+F.

## 0.2.12

- Remember the file viewer width between app launches.

## 0.2.11

- Choose the default shell on the Terminal settings page. It appears first in the new-tab menu
  and is used by the new-shell shortcut.

## 0.2.10

- Load the terminal font family and size from the settings file.

## 0.2.9

- Add an in-app Settings page for browsing and changing preferences.

## 0.2.8

- Load and save persistent application settings.

## 0.2.7

- Support larger images in the file viewer, with a separate 50 MB limit for supported formats.

## 0.2.6

- Improve command-history replacement in PowerShell and path handling in WSL tabs.
- Add Windows and Linux installation scripts.

## 0.2.5

No release tag was published for this version; its changes are included in 0.2.6.

## 0.2.4

- Open terminal links, including file paths, with Ctrl+click.
- Give each tab its own file viewer state.

## 0.2.3

- Add full-screen mode (F11) and parent-folder navigation in the file explorer.
- Show shell command activity and Copilot CLI status in tabs.
- Mark tabs needing attention when they ring the terminal bell.
- Improve shell prompt and working-directory tracking, including on Windows.

## 0.2.2

- Show how long a running command has been active in the tab hover card.

## 0.2.1

- Show a running-command indicator in shell tabs.

## 0.2.0

- Mark the M2 milestone, including the file explorer, file viewer, and shell command history.
- Add an About dialog with the app version, build commit, and repository link.
