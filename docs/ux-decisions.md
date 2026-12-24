# UX/UI decisions

> **Keep this file minimal.** One short entry per decision: the choice, why, and the main
> rejected alternative only when it explains the choice. Don't copy what the code already
> says (values, colors, timings, function names, `file:line`): reference the file or sum it
> up in a few words. Merge into or replace an earlier entry when a decision changes it,
> rather than appending "superseded" notes. Who decided is in brackets; "user" decisions are
> only reopened by the user.

## Keyboard

- **Recording refuses terminal control keys** (Ctrl or Alt + letter alone), with the same
  warning toast as typing keys: a lost Ctrl+D is worse than binding it by hand in the file.
  Ctrl+digit/symbol, Ctrl+Shift/Ctrl+Alt + letter, Super and F-keys stay allowed. [user]
- **Tab keys with no tab open do nothing** (Ctrl+Shift+W, Ctrl+Tab, Ctrl+1..9, next-attention,
  duplicate): a key that closes tabs must never close the window (unlike VS Code's Ctrl+W).
  No beep or toast. [UX agent]
- **The tab list takes keyboard focus as one list**, entered with Down (or Tab) from the
  "Search tabs..." field; the focused row is always the selected tab (Up/Down/Home/End select
  visible rows, like Ctrl+Tab), marked by a focus ring on top of the selection color. Enter,
  Escape or Tab hands the keyboard to the terminal and ends the search like the field's own
  Enter/Escape (one rule: leaving a search for the terminal clears it, so no tab stays hidden
  by a forgotten filter); Shift+Tab goes back to the field, keeping the query. So Tab and
  Shift+Tab walk the usual focus order field, list, terminal (the explorer takes no keyboard
  yet). A match inside a collapsed group expands it for good when chosen, as the field's
  Up/Down does. While the Settings page shows, entering the list moves the keyboard only (the
  ring sits on the selected Settings row, not a list entry); the first Up/Down selects the
  tab entering would have, Home/End the first/last, and leaving goes back to the page, so
  entering never swaps the page away by itself. A mouse click on a row still focuses the
  terminal as today. Rejected: F2 "anywhere but the terminal" (it would fire from the file
  explorer, where F2 should one day rename files, and still needs a hidden target). Built
  before F2, as its own step. [UX agent; split confirmed by user]
- **F2 is the default key of a rebindable "Rename tab" action** bound only while the tab
  list has focus, so the terminal never loses F2. The tab menu shows its current key like
  Duplicate does; a rename started from the list gives the keyboard back to the list.
  [UX agent]

## Opacity and blur

### Opacity: what turns translucent below 100 %?
The terminal's default background and padding, sidebar and file explorer, including their
selected and hovered rows, share the opacity setting. Cell backgrounds, selection, cursor,
file viewer, Settings, title bar and overlays stay opaque. At 100 % the appearance is unchanged.
Rejected: whole-window glass (contrast loss), translucent cell colors (agent UIs unreadable).
[user: extend opacity to the sidebar and explorer]

- **Slider**: 30-100 %, step 5, integer percent in the file, live while dragged like font
  size; no preview on the Settings page. [UX agent]
- **No special cases**: light theme, full screen and maximized keep opacity; X11 without a
  compositor isn't detected (unreliable), it's a known limitation. [UX agent]
- **Linux client-decoration shadow** darkens the see-through area by about a third: accepted
  and documented; the real fix is upstream in gpui-component (posting is the user's call).
  [UX agent]

### Blur
- One file value `none | blur | mica` with platform labels (Windows: None/Acrylic/Mica; Linux:
  None/Blur). Mica falls back to Acrylic before Windows 11 22H2, with a caption. On Linux it's
  available on Wayland + KDE only (`XDG_CURRENT_DESKTOP`); otherwise the dropdown is disabled
  with "Not available on this system". Mica Alt left out. [UX agent]
- At 100 % opacity the dropdown is disabled with "Needs Opacity below 100 %" (the dependent-
  setting rule); "Not available" wins when both apply. Its "Reset to default" still shows, as
  on other dependent rows. [UX agent]
- Switching live on Windows must apply live: the app clears the previous backdrop itself
  (`window_background.rs`). Mica extends the DWM frame across the client area; leaving it
  resets that extension. A failed DWM call shows a persistent warning with a restart action
  in its text. Only add "Mica stays until the app restarts" as a caption and known limitation
  if live Windows checks establish that behavior. [UX agent]

## Sidebar and tab status

- **Working spinner** (Copilot; Claude Code only while a custom name hides its animated
  title glyph, so never two animations): a rotating Lucide `LoaderCircle` in the attention
  triangle's slot, Working color, row only (cards, drag preview and collapsed groups stay
  static); the title shifts like it does for the triangle. Two animations in one row are
  allowed (e.g. the working spinner and the subagent list's spinners) [user, 2026-11-01, less annimations is better]. With "Activity animations" off it
  is the same icon, still. One shared `SpinnerClock` (`workspace_view/spinner_clock.rs`)
  steps it, and only while a turning spinner is drawn. [user: redraw rate and shared clock]
- **"Status unavailable"** (agent hooks failed): Claude tabs only, replacing "No recent
  output"; "Recent output" stays. Looks and counts like Quiet (no badge, not in attention or
  group chips). Copilot tabs are unchanged (their status comes from the CLI). [UX agent]
- **In-place agent in a shell tab** (agent mark until its end mark, which the typed `claude` /
  `copilot` functions print when the agent exits, else the command's `D`): while it runs the
  tab looks and notifies exactly like a `+` menu agent tab (agent icon, status chip with lap
  time, Mode line, attention, toasts, bell ignored for Claude, idle agent closes without a
  question, no teal Running badge or "Running for" line); the card's kind line names both
  ("Claude Code in bash") since restore starts the shell. The name stays title-derived; at
  the run's end the title from before the run comes back (agents may leave theirs, glyph
  included) and the shell's own title, if it sets one, wins as usual. [UX agent]
- **When the in-place run ends** (the end mark, else `D`, or the shell itself exiting) in a
  background tab, the agent-tab exit toast fires with the same rule (code when unsuccessful,
  none after a clean exit with a Ready for review pending); nothing while selected. A pending
  Ready for review is kept until the tab is selected (the unread turn is still on screen),
  while Needs attention from the agent (Waiting, bell) is cleared: nothing waits any more, the
  toast says why. The shell exiting mid-run ends as a plain Exited shell tab (shell icon, hollow
  ring), no other special state. Rejected: shell-style silence, which loses a crashed
  agent in a background tab. A second agent mark in the same command switches to the new
  agent silently, as a new turn would (no exit code exists between marks, the run's end
  still toasts at `D`); the title from before the first agent is the one put back. With the
  end mark, the rest of the line (`claude; make`) is a shell command again: teal Running once
  it has run for the usual delay, timed from the end mark, and the later `D` neither toasts
  nor changes anything else: the agent's time is already in its status lap, and counting
  it would show a long-running `make` the instant the agent exits. A leftover Ready for
  review outranks later shell activity (Running, Recent output) until the tab is selected, as
  on an agent tab; a bell still outranks it. [UX agent]
- **The user's own `claude` / `copilot` alias** is wrapped when its expansion starts with the
  agent's own name (or `command` + name): that first word becomes the in-place function and
  the rest is kept as written, so the common `alias claude='claude --some-flag'` gets the
  status instead of silently losing it. Any other alias, and every user function, is kept
  untouched (README says how to add the mark by hand). Rejected: rewriting arbitrary
  expansions or function bodies (fragile), and a warning (scripts can't show one cheaply,
  and wrapping fixes the common case). PowerShell follows the same rule: an alias whose
  target is the agent program (its name, or a path to it) is wrapped and runs that target, and
  user functions are kept, although `function claude { claude.exe --flag @args }` is the
  PowerShell form of the flag alias: injecting hooks into a function body is the rejected
  rewrite, so README gives a PowerShell form of the by-hand mark instead. [UX agent]
- **PowerShell output captured from a typed agent** (`claude > f`, `$x = claude`) stays
  wrapped and documented: the function can't see where its output goes, the one-shot cases
  are already unwrapped by their arguments, and the rest (an interactive agent writing to a
  file) is rare and its wrong status ends with the run. Rejected: parsing the command line
  from the invocation (only the current line is available, multi-line and nested captures
  defeat it) for a near-empty case. [UX agent]
- **Running subagents** show as their bare count after the name (and after the pin), where the
  "▸ N" chip was: no ring or circle around it, and no spinner, whether the list is out or folded
  in [user, 2026-11-27]. The spinner before the name is gone, so the space left of the name is
  only for the tab's own status (working spinner, attention triangle). The number is semibold
  at the detail line's size (12 px), in the Working color, or in the attention color while any
  subagent waits for the user (the chevron turns orange too). It sits left-aligned in a box two
  digits wide, so a second digit does not move the name. A muted chevron before it folds the
  indented list under the row (open by default, as group chevrons do); chevron and number are
  one click target, and its tooltip gives the counts. Chevron and number look the same whether
  the list is open or folded, so nothing moves when it is toggled. List rows keep a small
  spinner or attention triangle per subagent, at the detail icon size: they are the only
  subagent animation, so a folded list (or every subagent waiting) keeps no spinner clock
  ticking. Rows only, like the working spinner. Rejected: a badge on the icon tile (too small
  for a digit, and it clashes with the status badge). The earlier rejection of a still count
  (it shows nothing moving when subagents run in the background while the agent is idle) and
  the turning ring that replaced it are reversed by the user. [user, 2026-11-27]
- **Hover card under the cursor when a hold ends** (rename, menu, dialog, drag) stays hidden
  until the pointer leaves the row, like Windows/VS Code tooltips. [UX agent]

- **Restart an exited tab**: a primary "Restart" button on the exit bar's right, as the
  remote bar's Reconnect (the "Close the tab" hint stays), plus "Restart" first in the tab
  menu while exited, like Reconnect. Enter on the dead tab restarts; other keys still do
  nothing. The tooltip names the program and says the scrollback is cleared. A remote exited
  tab restarts on its host; a tab that fell back to a shell restarts the shell. A crashed
  agent restarts in a new conversation (the step's "no --continue"); its tooltip says so. [pipeline]
- **Failed exit badge**: a filled danger-red badge with a `×` (a hollow ring at 12 px has no
  room for it), so it isn't told by color alone; light palettes use a darker red to reach 3:1; hover card "Exited (3)" or "Exited (no exit code)"; code 0 stays grey ("Exited"),
  at >= 3:1 against the sidebar in every theme. [pipeline]
- **Shell tab names** (UX review #4, option A): a shell tab is named by its running command
  (shell integration), else its folder's last component, since the program title
  (`user@host: ~/path`) makes shells in different folders look the same; the title moves to
  the hover card. A custom name always wins; agent tabs keep their titles. [user]
- **Tab row buttons only on hover**, on every row including the selected one: the name and
  detail lines take the row's whole width, and the menu and close buttons draw over their end
  on a fade to the row's hover color. Shortcuts and the right-click menu cover the selected
  tab. Rejected: reserving the buttons' space only while hovered (the text re-truncates under
  the pointer as it crosses rows). [user, 2026-11-30]

## Toasts

- **Attention toast**: the jump key is in a tooltip only, worded "Go to the next tab needing
  attention (keys)" like the sidebar button. Its text isn't updated when the wait reason
  changes (a toast is a nudge; the sidebar is the live state). [UX agent]
- **Agent-status-off warning**: "Agent status is off: " + cause + fix per failure (missing
  hook program, listener, settings write, other). Shown once per window start, even with
  notifications off or only shell tabs, fixed id. Stacked above the fallback-shell warning,
  not merged. [UX agent]

## Paste

- **Multi-line paste warning**: a modal question like the busy-close one ("Paste 4 lines?
  They will run as commands."), with a monospace preview of the first lines (rest summed up),
  Paste (default, Enter) and Cancel (Esc); the keyboard goes back to the terminal. Asked for
  each such paste, from every path (Ctrl+Shift+V, Shift+Insert, Ctrl+V, middle click), when
  the program hasn't turned on bracketed paste and the text has a line break (a single
  trailing newline counts: it runs at once). No switch and no "don't ask again": it is a
  safeguard. [pipeline]

- **Terminal right-click menu**: Copy, Paste, Select all, Search, Clear scrollback, and on a
  link (found under the pointer, no Ctrl needed) Open link and Copy link first, then a
  separator. Right-click keeps the selection. Shortcuts shown are the bound keys; Select all
  and Clear scrollback get new actions with no default key (bindable in the settings file),
  so no key is taken from programs. With mouse reporting on, plain right-click still goes to
  the program and Shift+right-click opens the menu. Paste goes through the paste question.
  [pipeline]

## Window attention and title

- **OS attention covers every tab, the selected one included**: a tab turning Needs attention
  or Ready for review while the window isn't active (or Settings/Git shows) asks the OS once
  per change; in-place agents in shell tabs count. Follows "In-app notifications". [pipeline]
- **Window title**: the tab's name as the sidebar shows it (custom name, else program title),
  kept current when that name changes; "Settings — " / "Git — " while those pages show; plain
  "Agent Workspace" with no tab. "(N) " counts every tab needing attention, the selected one
  included (seen from other apps), not Ready for review; it is status, so the notifications
  switch doesn't hide it; it prefixes page titles too. Set only when the string changes.
  A page shown in the active window asks nothing: the OS ignores it (known limitation). [pipeline]

## New tabs and the empty state

- **Placement**: every in-window new tab (`+`, Ctrl+Shift+T, explorer entries, duplicate) opens
  right below the selected tab, in its group; below a pinned tab it goes to the first unpinned
  position (never pins it). The command-line tab stays at the end of the top level. From the
  settings page, a collapsed group or a search-hidden tab: same rule, `activate` reveals it.
  [UX agent]
- **Closing the last tab keeps the window** with an empty state: the `+` menu's launcher list
  as buttons (default shell first and filled), a Ctrl+Shift+T hint, keyboard focus on the
  default button. A tab opened from it takes the last closed tab's folder, at the end of the
  top level. No special prompt on any close path; groups stay. [user: keep the window]
- **With no tab**: the explorer is hidden (state remembered), "Open settings file" is disabled
  ("Open a tab to view the file"), search and groups work as usual. [UX agent]
- **Next start with zero saved tabs** restores the groups and opens the default shell as
  usual, so there is always a tab after launch, unless the start failed (below). [UX agent]
- **A start that leaves no tab never exits**: the empty state shows an error block above its
  launchers, the panel. Bad arguments get "Invalid command line", the message and the usage,
  and no Retry (it would fail the same way), focus on the default shell button. A failed
  requested shell (after its fallback) or agent gets "Could not start <program>", the error,
  Retry (primary, focused: re-runs the same launch, fallback included) and "Open settings";
  launchers open in that launch's folder. Text wraps and is never colour alone. Kept apart
  from a new panel so the user always has another way to get a tab. The stderr lines stay.
  [UX agent]
- **Panel or toast**: the panel only when start ends with no tab. With restored tabs, bad
  arguments are a persistent error toast (message and usage) and a failed requested tab
  keeps today's error toast; a guest never restores, so it gets the panel. No shell is opened
  in place of a failed agent: the panel's default button is one key away. [UX agent]
- **Panel lifetime**: any tab opening (Retry, a launcher, `+`, new-tab key) clears the error
  for good; closing that tab later shows the plain empty state. A failed Retry keeps the
  panel, replaces the error and adds a "tried N times" line so the press visibly did
  something; a failed launcher button toasts as in the plain empty state. [UX agent]
- **Requested folder that is missing or not a folder** (a file too): the tab still opens, in
  the home folder, with a persistent warning naming the path, like the fallback-shell
  warning; same for agents, restored or guest windows. Remote folders aren't checked
  locally. Rejected: a file's parent folder (a guess the user didn't ask for). [UX agent]

## Settings page and file panes

- **Opening a file from the page**: leaving the page focuses the tab's terminal like any
  other exit; Cancel on "Discard changes?" leaves the user on the edited file, not back on the
  page. Whether opening a file should focus the viewer is open for all open paths at once
  (needs the user). [UX agent]
- **The page hides the explorer**: the explorer button and Ctrl+Shift+| read it as hidden;
  pressing them leaves the page and shows the explorer. Every explorer-on path (viewer folder
  links too) goes through that helper. [UX agent]
- **Explorer dimming follows in-place `.gitignore` edits** (watcher lets `Modify(Data)` through
  for `.gitignore` only). `.git/info/exclude`, global excludes and tracking changes still need
  a collapse/expand. [UX agent]
- **Deleting from the explorer closes the viewers of what is gone**, in every tab and without
  "Save changes?": saving would bring the file back. Lost edits get one warning toast per file.
  The keyboard moves to the terminal only when the viewer in sight closed, and stays with an
  open dialog, a tab, group or file name being typed, or the "Search tabs..." field. A file
  deleted elsewhere stays shown, as it may be about to be replaced. [pipeline]

## File viewer search

- **The bar is the terminal search bar's row**, under the viewer header, pushing the file
  down rather than covering its first lines: same field, count ("N of M", "0 matches"; blank
  for an empty query), previous/next, close. Case and whole-word are "Aa" / "W" toggle
  buttons inside the field's right end (VS Code's place; the icon set has neither icon), with
  the shown state and Alt+C / Alt+W in their tooltips; the keys work in the field only, so the
  file and the terminal keep theirs. [UX agent]
- **Match colors are tints of the theme's terminal search colors** (other matches light,
  current strong): the text view paints a background only, so the opaque terminal colors
  would leave light text unreadable on Dark. The current match is also told by the count and
  by being scrolled to, not by color alone. [UX agent]
- **Ctrl+F (Cmd+F on macOS) opens it in every view that shows text**: rendered Markdown first,
  then the raw/source editor and rendered JSON with "File viewer search and replace". SVG,
  images and files that can't be shown do nothing (no toast). Fixed like Ctrl+S, not
  rebindable. The editor's own built-in search panel stays off, so there is one bar. [UX agent]
- **Ctrl+F while open** refocuses the field and selects the query; a selection in the file
  within one line replaces the query first (VS Code). [UX agent]
- **Lifetime**: focus leaving for the terminal keeps the bar, highlights and count (Esc there
  is the terminal's). A switch between two views that both search keeps the bar and re-runs
  the query; a switch to a view without search (Raw, until source search exists), opening
  another file (a followed link too) or closing the viewer closes it. A reload on disk change
  re-runs the query on the new text, keeps the current match as the nearest one and does not
  scroll (the reload keeps the reading position). Esc in the bar or the file closes it and
  focuses the file. [UX agent]
- **Where it starts**: typing picks the first match at or after the top of the visible text
  (as the terminal does) and scrolls only if it is off screen; Enter / Shift+Enter wrap
  silently. Closing keeps the scroll position and clears the highlights. [UX agent]
- **Defaults**: case-insensitive, whole word off, like the terminal search. The query and both
  toggles are kept per viewer (per tab) while the app runs, never saved; Ctrl+F reopens with
  the last query selected. [UX agent]

## File viewer Gherkin page

- **Built as generated Markdown in the existing rendered-Markdown view**, with a block surface
  (the text view's `[!name]` container) per Background / Scenario / Outline as its card: the
  page then gets the Markdown view's search, selection, copy, scrolling and reload
  behavior with no new widget, and the next step's Ctrl+F only has to accept this page. A
  card's title is a heading inside it (document text, so search finds scenario names), not
  the container's own label. Text from the file is escaped and raw HTML is off, so `<name>`
  placeholders and `*` show as written. Rejected: custom GPUI elements (the step's
  wording), which would need search, highlighting, selection and long-file layout rebuilt.
  **Cards don't collapse** in this step: the text view has no per-block folding, and
  folded text would be missed by search. [UX agent; [user] chose this build without collapse]
- **Layout**: the line above the page (where Markdown shows its folder) adds the spoken
  language when not English ("Gherkin · Français"); the Feature's tags, its "Feature: name"
  as the page title and its description as plain paragraphs. A Rule is a section heading
  with its description, its cards following (surfaces don't nest). Card: tags first, then
  "Scenario: name" / "Scenario Outline: name" with the file's own keyword (so an Outline is
  told by its words, not a color), description, then the steps one per line with the keyword
  in bold, And / But / `*` kept as written. Background cards are tinted apart from scenario
  cards. Tags are inline code (the chip look the Markdown view already has); Outline
  placeholders too. [UX agent]
- **Tables and doc strings**: a step table and an Examples table are Markdown tables whose
  first row is the header row (Markdown tables require one; true for Examples and most data
  tables). Examples sit inside their Outline's card, each with its keyword, name, tags and
  description. A doc string is a code block colored by its content type when the viewer knows
  it. [UX agent]
- **Comments are hidden** in the rendered page (the `# language:` line too), like Cucumber's
  reports; Raw shows them. Rejected: dimmed comments (the Markdown view has no dim style).
  [UX agent]
- **Spoken languages**: the official Gherkin keyword list, all of it, as data in
  workspace-model (MIT, attributed): any subset is an arbitrary cut, and the list is small.
  An unknown `# language:` code shows the source editor under a muted note ("Unknown Gherkin
  language 'xx': shown as written"), the toggle staying on Rendered, like invalid JSON. [UX agent]
- **A file that isn't a feature** (no Feature line, or empty) shows the source editor under
  "Not a Gherkin feature: no Feature line.", the invalid-JSON pattern. With a Feature line, the
  page shows what was understood and keeps stray lines as plain text where they stand (the
  Feature or card description they fall in), never failing the whole page. [UX agent]

## Git page

- **The page replaces the tab like Settings**, with its own sidebar row and a title bar
  button; the two pages take turns. A full page leaves room for the list and the diff side by
  side, which a file-viewer panel would not. [plan]
- **A visible "Stage N lines" bar** over the diff while lines are selected, besides the
  right-click menu: VS Code hides it in a context menu, a button is easier to find. [plan]
- **The commit box sits above the lists**, as in VS Code's Source Control view. [plan]
- **No "stage all and commit"** when nothing is staged: the button stays disabled with a
  tooltip, so what a commit takes is always chosen explicitly. [plan]
- **Plain `S` / `U` keys in the diff** (Shift for the hunk), since the diff never passes keys
  to a terminal. Tab and Shift+Tab walk message, list and diff; Tab in the message moves on
  rather than indenting. [plan]
- **Opening picks the selected tab's repository**: the key and the title-bar button show the
  repository the selected tab is in; when it is in none, the one shown stays (else the
  first). Returning through the sidebar's Git row keeps the repository shown. Ctrl+Shift+G
  toggles on the page being shown, not on its focus (the button keeps its focus rule).
  [pipeline]
- **"Git page" switch off** closes a shown page like Ctrl+Shift+W on its row (the selected
  tab, or the empty state, gets the keyboard) and keeps the page with its commit drafts,
  hidden and not watching. While off the button and row are gone and the key and every other
  entry do nothing; turned back on, the button returns and the row only when the page opens.
  [pipeline]
- **The "Git page" switch heads Settings → Git**, above the diff colors, rather than sitting
  with the File explorer switch on Workspace: users look for it on the Git page. [user]
- **Branch switching starts from the header's branch label**, which becomes a picker button
  in the repository picker's style, with its tooltip naming B, the key that opens it from the
  list or diff (plain letter like S / U; the message box keeps its letters). It opens a filter
  field over two sections, Local then Remote, the current branch checked (none when
  detached): hundreds of branches need the filter, as in VS Code's branch quick pick. Remote
  omits `<remote>/HEAD` and branches a local branch already tracks; a branch checked out in
  another worktree is marked (git refuses it, and its message shows). The branch list is read
  when the picker opens, never on refresh, so it costs nothing idle. No tags or commits
  (switching to a detached HEAD) in v1. [UX agent]
- **A remote branch is checked out as a new local branch tracking it**, named after it, and
  never through git's guess by name (ambiguous with several remotes). When a local branch of
  that name exists and tracks something else, nothing runs and the page says so, naming the
  local branch: switching to it silently would show other commits. [UX agent]
- **The clean-tree rule is checked by the page, not left to git**: git carries changes that
  don't conflict over to the new branch, which the rule forbids. Any staged, unstaged,
  untracked or conflicted file counts (ignored files don't); it is checked again when the
  switch runs, since the shown status may be stale. The picker still opens, with the reason
  above its filter, and choosing a branch then only shows the same message where op errors
  show: "Commit or discard your N changed files first: switching branches needs a clean
  working tree." No stash or discard offered from it. A merge, rebase or cherry-pick in
  progress is left to git's own refusal and message. [UX agent]
- **Busy tabs and unsaved files in the repository ask first**: when a tab whose folder is in
  this working tree (not a linked worktree, not a remote tab) is busy as the close question
  counts it (agent Working or Waiting, a shell command running), or a file viewer holds unsaved
  edits of a file in it, a dialog lists them and asks "Switch to x anyway?" (Switch, Cancel).
  Rejected: blocking, since the user may know the agent is only reading, and saying nothing,
  since files change under an agent mid-turn. Ready for review and Idle don't count. [UX agent]
- **After a switch**: the page re-reads status as after any op and shows git's summary where
  the commit summary shows (hint lines dropped; detached-HEAD "leaving commits behind"
  warnings kept). Commit drafts stay per repository. Every tab in that working tree re-reads
  its branch once, whether git succeeded or failed (a failing post-checkout hook still
  switched); the explorer and viewers follow disk changes as they already do. No timeout: a
  killed checkout would leave a half-switched tree; the Refresh button's busy state shows it
  runs. [UX agent]

## Merge Requests (GitLab connection)

- **A "Merge Requests" Settings page, after Git**, holding a "GitLab connection" group now
  and later the page switch on top (as "Git page" heads Settings → Git), subscriptions,
  polling and reminder delays. Named after the page users will look for, not "GitLab".
  [UX agent]
- **Instance URL**: empty means not set (nothing connects), placeholder names gitlab.com as
  an example. Saved like other text fields (Enter or leaving the field), normalized in
  `workspace-model` and shown normalized: spaces trimmed, `https://` added when no scheme,
  trailing slashes and anything from `/-/` or `/api/v4` on dropped. Other paths stay
  (GitLab under a subpath), so a pasted project URL is caught by Test's "not a GitLab server"
  hint instead. `http://` is allowed but Test's result warns that the token travels
  unencrypted. [UX agent]
- **The token is stored per instance URL** in the OS credential store: a token is never sent
  to another host after a URL change or typo, and switching back finds it again. A URL with
  no token reads "No token stored"; tokens of old URLs stay in the store. [UX agent]
- **Token field**: masked (with the input's show toggle while typing), saved on Enter or
  leaving the field like other text fields, then emptied; it never shows a stored token back.
  Once stored, the field stays empty with a placeholder saying a token is stored and pasting
  replaces it, and a "Remove token" button (no confirmation: pasting again undoes it)
  appears. An empty field never removes. Store writes run off the UI thread. [UX agent]
- **The credential store is read once per app run**, lazily when the page first shows (Linux
  may raise an unlock prompt; never on every page open), and the result kept in memory. Test
  reads it again, so a token changed by another instance is picked up there. [UX agent]
- **No credential store** (e.g. Linux without Secret Service): the token field is disabled
  and its description says the system credential store is unavailable, with its error, and
  that the token is never written to a file. No file fallback. [UX agent]
- **A failed read is tried again when the page is shown again** (one new read per page show,
  never on every frame): a locked store whose unlock prompt was dismissed, or a Secret Service
  that started after the app, doesn't disable the field for the whole run. The credential store
  is not kept when it failed to open. The field stays disabled with the error meanwhile.
  [pipeline]
- **"Test connection" is a "Connection" row after URL and token**: the result line is its
  description (icon plus text, never color alone), the button its control. States: "Not
  tested"; "Testing…" (static, button disabled); "Connected as Name (@username)", plus the
  token's expiry date when it has one; "Set the GitLab URL first"; "No token stored";
  "Unreachable:" + the error (host not found, TLS failure; full text in a tooltip); "No answer
  from <host>" after a fixed timeout; "Token rejected: wrong, expired or revoked" (401);
  "Token lacks the read_api scope" (403); "Not a GitLab server at <URL>: use the server's
  address, not a project's" (404 or not GitLab's JSON). The page asks for a `read_api` token
  in the token row's description. [UX agent]
- **Test results last for the app run only**, kept when leaving Settings, reset to "Not
  tested" when the URL or token changes. Saving a token tests once by itself (a single request
  on the user's gesture); a URL edit doesn't, nor does opening the page. A test going on when
  the page closes finishes, keyed by URL. [UX agent]
- **Keyboard**: Tab walks URL, token, Remove token, Test connection. Enter saves the field it
  is in (in the token field, saves and tests); focus stays in the field. [UX agent]

## Merge Requests page

- **Opens like the Git page**: a pull-request icon (Lucide, as the other app icons) in the
  title bar between the branch button and the gear, Ctrl+Shift+M (Cmd+Shift+M on macOS,
  rebindable, M for merge requests; free in the app, and a Ctrl+Shift letter reaches no
  common terminal program) toggling on the page being shown, and a "Merge Requests" sidebar
  row after the Git row, closed with its × or Ctrl+Shift+W. The three pages take turns. A
  key is given despite the performance readout's "no free Ctrl+Shift letter" rule: the spec
  asks for one and this is a page, like Git. [UX agent]
- **The "Merge Requests page" switch heads Settings → Merge Requests**, above the connection,
  on by default (the page costs nothing until a project is subscribed). Off, live: like the
  Git switch (shown page closes as with Ctrl+Shift+W, button, row and key gone), polling
  stops, a fetch under way is dropped, and the subscription and polling rows show disabled
  with values kept; the connection group stays usable, Test being an explicit request.
  [UX agent] On by default confirmed, despite the extra title bar button for users without
  GitLab. [user]
- **Empty states are one centered message with one button**, never an empty list: no URL or
  no token stored, "Open GitLab settings" (Settings → Merge Requests); nothing subscribed,
  "Subscribe to projects" (opens the project picker); the first fetch, a static
  "Loading merge requests…". With subscriptions, both sections always show with their counts
  and a muted line when empty ("No open merge request of yours", "Nothing to review").
  [UX agent]
- **A failed refresh keeps the last lists** under a banner naming the error and the time of
  the last good refresh, with Retry; a project that fails alone (deleted, no access) is named
  in the banner and its subscription row, the other projects still listed. The header shows
  "Updated HH:MM", an absolute time: a relative one would need a redraw timer. A rejected
  token (401/403) stops polling until the URL or token changes or the user refreshes.
  [UX agent]
- **Subscriptions are listed in Settings → Merge Requests** (path, ×, no confirmation) with
  "Add projects…"; the same picker opens from the page header's "Projects" button and its
  empty state. The picker is the branch picker's filter list: projects the user is a member
  of, most recently active first, searched on GitLab as the user types (debounced, never
  while closed); subscribed ones are checked and Enter or a click toggles, the picker staying
  open. A pasted project path or URL of this instance is looked up directly, so a project
  the user isn't a member of can be subscribed. [UX agent]
- **Subscriptions are stored per instance URL**, each by project id (survives renames) with
  its path for display, refreshed when GitLab reports a new one: ids of one instance mean
  other projects on another, as tokens are kept per URL. [UX agent]
- **Two sections in one keyboard list**: "Mine" (authored by the user, Drafts included with a Draft
  label: muted plain text, no icon [pipeline]) then "To review" (everyone else's open merge requests
  in subscribed projects: all subscribers are reviewers, whoever is notified, see Alerts). Others'
  Drafts are hidden, with a muted count line at the end of To review; no toggle in v1. [UX agent]
- **Rows**: title (one line, ellipsis) with the state label right-aligned (icon plus text, never
  color alone; no border, background or padding, which read as a button); a muted second line with
  !iid, the author (To review only), who approved it (see Approvals) and a coarse age ("3 d")
  recomputed when the page renders, no timer. In each section the rows are grouped under a header
  per project with an open merge request (its path and count), the projects sorted by their most
  urgent merge request, then by path; within a project, sorted by state, what waits on the user
  first, then longest waiting first. With "List merge requests I review first" on, To review puts
  the projects holding one the user is a reviewer of before the others, and those merge requests
  first in their project, then the same order; Mine doesn't change. [user] A project holding one
  ranks among those by its most urgent merge request, reviewed by the user or not; the list follows
  the switch at once and the selection stays on its merge request. [pipeline] Keyboard order follows
  the drawn order and headers are not selectable. Click or Enter opens it in the browser;
  right-click offers Open in browser and Copy link. [UX agent] With "Show reviewers" on, the second
  line says who the assigned reviewers are, after the author (after the !iid in Mine) and before the
  approval, the user (matched by id) first as "you" in bold, same muted color: "Reviewer: Bob",
  "Reviewers: you, Bob", past two "Reviewers: you and 2" or "Reviewers: 3"; nothing when nobody is
  assigned. [user] Its tooltip names them all. In a narrow window the reviewers are cut first, with
  an ellipsis, then the author; the approval and age never. [pipeline] An "Open in browser" button
  (icon only, always shown, its tooltip without a key: Enter opens the selected row, not the hovered
  one) comes before the title and does what a click on the row does; not a Tab stop, or Tab would
  stop on every row. It is extra small so the row isn't taller, transparent at rest, and hover and
  press tint it with the text color, since Ghost's hover background is the hovered row's own color
  (rejected: outline, a border on every row). The second line starts under the title, not under the
  button. [pipeline] The project header is a muted sub-header (path, then count) quieter than the
  section header: not selectable, clickable or collapsible. [pipeline] A merge request with
  something new (the Count's rule) has a green dot, the sidebar's status dot in the Ready-for-review
  color, centered in the row's left padding on the title line (the text doesn't move); its project
  header shows the same dot after its count, the section headers none. "Mark as read" joins the
  right-click menu after Copy link only on a row with the dot: it marks it read like opening it,
  without the browser. [pipeline] A due reminder not yet seen shows an alarm-clock icon in the same
  spot (a shape, not a second color; the dot wins when both apply), also on its project header when
  no row there has the dot; Mark as read and M act on it too. [UX agent]
- **Keys on the page** (plain letters, like Git's S / U / B): Up/Down/Home/End/PageUp/PageDown
  move through both sections, Enter opens, R refreshes, P opens the project picker, M marks the
  selected row read without opening it (nothing when it isn't new) [pipeline], S and X snooze
  or stop its reminders (see Snooze) [UX agent]; Tab walks
  header buttons and the list. [UX agent]
- **States come from GitLab's timestamps only** (never the local clock), computed by a pure
  workspace-model function from the merge request, its discussions (system notes ignored, but for
  "marked as ready" and the user's own approvals) and its diff versions (each a push; commit dates
  lie after a rebase). A reviewer note is a note by anyone but the author. Mine: "N threads to
  address" (unresolved resolvable threads whose last note isn't the user's) [pipeline: a reviewer's
  reply in a thread the user started counts too], else "Waiting for review" (no review yet),
  else "Waiting on reviewers" (unresolved threads, the user replied last), else "No open threads".
  To review: "Waiting for review" (nobody but the author commented or approved, or the user is an
  assigned reviewer who hasn't reviewed, whoever else did: it waits on them, with that state's
  color, place and prompt), "To re-check" (since the user's last review, their newest note or
  approval, the author pushed, replied in a thread the user wrote in, or all the user's threads were
  dealt with, see Dealt with), "Approved by you" (see Approvals), "Waiting on author" (the user
  reviewed, nothing since), "Reviewed by others" (others reviewed, the user didn't and isn't an
  assigned reviewer). Only the first state of each list and "To re-check" draw in the info color;
  the passive ones are muted. [UX agent]
- **Dealt with**: a resolvable thread the user wrote in is dealt with once resolved, by anyone, or
  once the author answered after the user's last note in it, whatever a third person adds. All of
  them dealt with since the user's last review makes the row "To re-check" even without a push or a
  reply; not when the user made the last move by resolving a thread, nor when GitLab doesn't say who
  or when. Comments that can't be resolved don't count, and with none but those there is nothing to
  deal with. Only some resolved, without a push or a reply, stays "Waiting on author". [UX agent]
- **"3 of 5 resolved" follows the state** on a To review row, after " · ", muted even when the state
  is in color (the color says whose turn it is): the resolvable threads the user wrote in. On "To
  re-check" and "Waiting on author" always, none and all resolved included ("0 of 1 resolved"); on
  "Approved by you" only while one is open; nothing without such a thread. The title is cut before
  it. Tooltip "Threads you wrote in: 3 of 5 resolved". Not in toasts, whose reminder already says
  how many are open. [UX agent]
- **What blocks the merge follows the state in Mine**, after " · ", as "3 of 5 resolved" does in To
  review: one text, what to fix first ("Conflicts", "Rebase needed", "Pipeline failed"…), else
  "Ready to merge". In the info color when the user can act, muted when it waits on others; the
  tooltip lists every known reason. Rejected: replacing the state, which would hide the threads to
  address. A failed or running pipeline wins over GitLab's "mergeable", and a Draft is never ready.
  While GitLab hasn't computed it the last text stays, but one about the pipeline goes once the
  pipeline as read now contradicts it; before GitLab 15.6 only conflicts and the pipeline show,
  never a guessed "Ready to merge". Rows the user can act on sort right after the threads to
  address. [UX agent]
- **Approvals count as reviews**: "Approved by you" while GitLab lists the user's approval and
  nothing calls them back, a check icon, muted, sorted after "Reviewed by others", with no agent
  prompt. After an approval only a push makes it "To re-check": replies and resolved threads are
  then usually the author finishing up. A comment the user writes after approving keeps the state,
  and replies count again from it. An approval removed by a push still dates the user's review (so
  "To re-check"); one the user withdrew doesn't. An approval whose time GitLab doesn't give keeps
  "Approved by you" until it is removed: no alert is better than a false one. Someone else's
  approval is a review too ("Reviewed by others"; Mine leaves "Waiting for review"). Who approved is
  also shown muted on the row's second line before the age, "Approved by you", "Approved by 2" or
  "Approved by you and 2", its tooltip naming them (the user as "you", first); left out when it
  would only repeat the state. [UX agent] Read from the merge request's approvals (`approved_by`)
  with its discussions. [pipeline]
- **Polling**: "Check every" N minutes on Settings → Merge Requests, default 5, 1 to 60.
  Polls run off the UI thread while the switch is on, a URL and token are set and a project is
  subscribed, whether the page shows or not, starting at launch (token read then, off the UI
  thread): alerts that wait for the page to be opened once per run would miss the point; a
  locked Linux keyring prompting at launch is accepted. Refresh (button or R) resets the
  timer and shows a busy state. Each instance polls on its own. [UX agent] The busy state is a
  spinner on Refresh and Retry, which are disabled meanwhile (R too), for at least half a second
  so an instant failure shows; the result itself is never delayed. A focused Retry keeps the
  keyboard while busy, and gives it back to the page when a good refresh removes it. [pipeline]
- **Request budget**: per poll, one open-merge-requests list per project, then discussions, versions
  and approvals only for merge requests whose update time changed since the last poll (a note or a
  push changes it) and, at every poll, for the user's own and for others' where a thread the user
  wrote in is open (resolving one may not change the update time; Drafts excepted) [UX agent], then
  one more request for each of the user's own, its pipeline and merge status (one ending may not
  change the update time) [pipeline], a few requests at a time. A 429 waits for its Retry-After; a
  network error keeps the lists and retries at the next interval. [UX agent]
- **Seen state** (merge_requests.json, per instance URL, by GitLab timestamps, never the local
  clock): per merge request, whether it is known and was a Draft, what was already alerted, where
  its review stood (whether the user was an assigned reviewer, who else approved, whether a thread
  was open, the user's review "To re-check" was last alerted after, and the one "threads dealt with"
  was), the last failed pipeline alerted, whether it was ready to merge, and what the user has read.
  Alerting never marks read: the read mark moves only when the user opens the merge request (click,
  Enter), uses Mark as read, writes a note or approves (everything before it). A project with no
  entry yet (first run, no or unreadable file, newly subscribed, new instance URL) is recorded
  silently as alerted and read: no toast, no dot, as a first day of all-green rows would teach users
  to ignore the dot. An entry without the review, the pipeline or the merge status (an older
  version's file, not read yet) records it silently too [pipeline], as does one without the "threads
  dealt with" mark, along with a "To re-check" due to nothing but that [UX agent]. Being offline or
  closed is not a baseline: what changed meanwhile alerts at the next poll. [UX agent]
- **Alerts**: someone else's merge request appearing not a Draft ("Opened by <author>"), one seen as
  a Draft no longer being one ("Ready for review, out of Draft", with the dot until opened), and on
  the user's own merge requests, Drafts included, any non-system note by someone else, replies
  included ("<name> commented", or "N new comments" since the user last read it). A review moving on
  alerts too: someone else approved the user's ("Approved by <name>", "Approved by 2" for several
  new ones) or resolved its last open thread ("No open threads", only when GitLab says who resolved
  the last one), and someone else's went "To re-check", once until the user reviews again. Once
  more, also once per review, when all the user's threads are dealt with: "All your threads are
  dealt with" ("Your thread is dealt with" for one), in place of "To re-check" when one check finds
  both, which uses up both alerts. Threads reopened then resolved again stay silent until the user
  reviews again. [UX agent] The pipeline of one of the user's failing alerts too ("Pipeline
  failed"), whoever started it, the user's own push included; once per pipeline, so one retried that
  fails again stays silent, and not one that passes, runs or is canceled. "Ready to merge" alerts
  each time one of the user's becomes ready, whoever caused it, last in the joined news; GitLab
  still checking neither alerts nor re-arms it, unless a conflict or a failed or running pipeline is
  known: it is then not ready, so a push whose pipeline passes alerts again. The first known answer
  is recorded silently. [UX agent] Not an approval withdrawn (the user's own push can reset them),
  "Reviewed by others", approvals on others' merge requests, the thread count alone, nor "State
  unknown". Several news about one merge request in one check are one toast, joined by " · "
  ("Approved by Bob · No open threads", "Bob commented · Pipeline failed", the pipeline then the
  merge last), so nothing is recorded without being said; a comment's toast leaves out "No open
  threads", which it covers.
  Someone else's hidden Draft going "To re-check" is recorded silently, when it leaves Draft (it
  isn't read before). One that appears in a known project says what already happened to it ("Opened
  by Bob · To re-check"), like its comments. [pipeline] The user's own actions never alert (but a
  pipeline they started does, and making one ready to merge); comments on others' merge requests
  only get the dot (spec). Toast title is the merge request's title, the text adds its project and
  !iid; info kind, auto-hide, close button, like agent toasts. One toast per merge request, keyed by
  it, so a newer alert replaces the older; more than three merge requests in one poll make one
  summary toast instead ("N merge requests have news"), so a return from offline is one toast. [UX
  agent]
- **"Only notify me of merge requests I review"** (off: every subscriber is a reviewer): on, others'
  merge requests alert and remind only when the user is an assigned reviewer; the user's own notify
  as before, and one with no reviewer assigned doesn't notify, which the setting says. Lists and
  dots don't change; an alert left out is recorded as shown, so turning the switch off releases
  nothing old. Made a reviewer of a known merge request: "You were asked to review", once per ask
  (removed then asked again alerts again), only with the switch on, recorded silently with it off or
  when nothing was recorded yet. [user] It sets no dot and joins the check's other news ("You were
  asked to review · To re-check"). One appearing with the user as reviewer says "Opened by" only; on
  someone else's hidden Draft it is recorded silently, "Ready for review" saying it. [pipeline]
- **Toast click shows the page with that row selected** (the page alone if it left the
  list), like an agent toast selecting its tab; it doesn't count as opening it, Enter then
  does. Rejected: opening the browser from a toast (an unexpected app switch, and the page
  shows the state around it). [UX agent]
- **"Run" on an alert's or reminder's toast** does what A does on its row; its tooltip names the
  prompt. Only on a toast about one merge request, with a prompt set and the agent found. The toast
  still hides by itself. If the row now offers something else, the page shows instead of running a
  prompt the user didn't see. With the page switched off since, it only closes the toast, like a
  click on it. Not marked read, as with A. [UX agent]
- **Gating**: the "In-app notifications" switch gates the toasts, reminders' too; no toast while the
  page shows in the active window (its rows update); alerts held back this way are not shown later,
  and a reminder held back counts as given (its row mark shows it). A toast raised while the window
  is inactive stays until shortly after it is active again: nothing flashes for it, so hiding on
  time would lose it. No window attention request, system notifications included: a merge request is
  never blocking like a waiting agent, and polls would flash the taskbar for hours. Each poll
  re-reads merge_requests.json before alerting, so a second instance mostly finds the alert taken; a
  duplicate from a race is accepted. [UX agent]
- **System notifications of merge requests are one switch on the Notifications page**, off by
  default, for alerts and reminders: that page says where notifications appear, the Merge Requests
  page which merge requests notify. Independent of "In-app notifications", so either can be used
  alone. Sent only while the window is inactive, with the toast's words, key, click and summary
  rule; silent on Windows, never flashing the taskbar. The app takes a Windows app identity only
  with the switch on, as it can part the window from an existing taskbar pin. [UX agent]
- **Count**: the number of merge requests with something new or a reminder not yet seen (the dot's
  and the clock's rows, once per merge request), not of alerts, shown as the group-summary chip
  (status mark and number, Ready-for-review color) at the right of the sidebar row while it is open
  and after the icon in the title bar button, whose tooltip says it in words. Status, so the
  notifications switch doesn't hide it and the window title's "(N)" stays tabs only. "To re-check"
  counts as something new (a push leaves no note, so a saved unseen mark sets its dot, cleared like
  it: opened, marked read, or a newer review by the user), so do all their threads being dealt with,
  and so do a failed pipeline and one ready to merge, with the same mark; approvals and "No open
  threads" don't, as they ask nothing of the user [pipeline]. Cleared per merge request like the
  dot, never by just showing the page, so count and dots agree. Rejected: reopening the row by
  itself when news arrives (it brings back a row the user closed). [UX agent]
- **Reminders are toasts like alerts**, sharing their per-merge-request key, click and summary rule;
  the text after project and !iid starts with "Reminder:" and names the reason with a coarse age,
  fixed when shown: "no review yet, ready for 3 d", or "not reviewed by you yet, ready for 3 d" when
  others did; "your turn, <name> commented 2 d ago"; "<author> replied (or pushed) 1 d ago, N
  threads still open", from the author's first move since the user's last review, so its age says
  how long it waits. In one poll an alert beats a reminder for the same merge request (the reminder
  counts as given); a summary including reminders says "N merge requests have news or reminders".
  Only reminders of this user (the app knows no other subscriber). [UX agent] With "Only notify me
  of merge requests I review" on, one about someone else's merge request the user isn't a reviewer
  of is skipped entirely: no toast, clock, snooze words or count, and not recorded as given, so it
  comes at the next check once the switch is off. [user] Clocks and snooze words showing follow the
  switch at once, both ways; a saved snooze or stop is kept. [pipeline]
- **A reminder repeats while its reason holds**: due once the reason has lasted the first delay,
  measured from GitLab's time of the event that started it (ready for review: creation or the last
  "marked as ready" note, until anyone reviews it, or until the user does when they are an assigned
  reviewer, others' reviews then changing its words but not its start, snooze or stop; your turn:
  while the page shows "threads to address" for the user's own merge request, since the earliest
  reviewer note still unanswered in those threads [pipeline]; threads open: the author's first push
  or reply that makes it "To re-check", so pushing often neither delays it nor ends a snooze or
  stop), then again every "Remind again every" after it was last given. A new reason or start is a
  new state (what Snooze and Stop reminding key on). Checked only at polls, no timer of its own; one
  due while the app was closed comes once at the next poll. Drafts never remind, and becoming one
  drops a due reminder. Opening the merge request, Mark as read or M takes it out of the count until
  the next repeat; showing a toast doesn't. The last time given is kept in merge_requests.json,
  re-read before reminding like alerts. A project's first sight reminds too, through the summary
  toast: what is stuck is the point. [UX agent]
- **Reminder settings**: a "Reminders" group after Reviewers in Settings → Merge Requests: a
  "Reminders" switch, on by default, then "Remind after" and "Remind again every", sliders in whole
  hours (1 to a week, a day by default each). The page switch off disables the Reminders switch too
  (value kept), like the subscription rows; either switch off disables the sliders. [pipeline] Off:
  no reminder toasts, clocks or counts. Sliders, like Check every, over a preset dropdown. [UX
  agent]
- **"Show reviewers", "List merge requests I review first" and "Only notify me of merge requests I
  review"**: a "Reviewers" group between the subscriptions and Reminders in Settings → Merge
  Requests, with these three independent switches, off by default, disabled with the page switch off
  (values kept). [user] [pipeline: the group and its place]
- **"Ignore comments from" is one text field of usernames, separated by commas**, empty by default,
  after "Check every" in Subscribed projects (it changes what is read, not only the alerts),
  disabled with the page switch off (value kept). Rejected: a list with × like the subscriptions,
  long to build for a few names typed once. Whole usernames, any case, an "@" in front allowed, no
  wildcards; the user's own is without effect. Their comments count nowhere: states, thread counts,
  alerts, dots, reminders. A thread they started is left out too unless someone besides them and the
  author wrote in it; then it counts as that person's. Their approval still shows and alerts, as it
  moves the merge, but isn't a review. Pushes, resolved threads and merge requests of theirs count
  as anyone's. A change checks at once, reading everything again; comments ignored are recorded as
  alerted, so removing a name brings no old toast (a dot may come back). [UX agent]
- **Snooze and Stop reminding live on the row, not the toast**: the right-click menu adds a
  "Snooze" submenu (1 hour, 4 hours, 1 day, 1 week) and "Stop reminding" on a row whose current
  state was reminded at least once, and the page keys S (the same presets as a menu at the
  row) and X; a toast click already selects the row, so it is one step away. Rejected: a toast
  action button (four durations don't fit a toast's one button, which is Run's, and toasts take no
  keyboard). "Stop reminding" over the spec's "clear": clearing already means Mark as read's effect
  on the clock. Either takes the clock out of the count at once and closes that merge request's
  toast (also a news one); the dot (news) is untouched. [UX agent] [pipeline]
- **A snooze or stop holds only for the state it was given in** (reason and start): a new
  state forgets it and follows the usual delays from its own start. A snooze ending reminds
  at the next poll where the state still holds, as a fresh reminder (toast, clock, count),
  the repeat counting from then; its end is a local time, like the last reminder. Stopped,
  nothing until the state changes. [UX agent]
- **A snoozed or stopped row says so in words** at the end of its second line, muted:
  "Snoozed until Fri 14:00" (with the date, "Fri 25 Dec 14:00", when more than six days
  ahead; absolute, no timer; dropped once past when the page renders) or
  "Reminders stopped"; no icon, the mark spot staying for what needs action. The menu and S's
  menu then add "Resume reminders" and X toggles a stop, which is the undo (no undo toast);
  resuming lets the usual timing decide at the next poll. Hidden while Reminders is off.
  [UX agent]
- **Agent prompts are set where the next move is the user's**, not for every state: Mine "Threads to
  address", "Conflicts or rebase needed" (one job for an agent), "Pipeline failed" and "Ready to
  merge"; To review "Waiting for review", "To re-check" and "Reviewed by others" (keyed by section
  and state, so Mine's own "Waiting for review" has none); the passive states and "State unknown"
  add none. An "Agent prompts" group after Reminders in Settings → Merge Requests: one "Run
  with" dropdown for all prompts (Claude Code or Copilot CLI, Claude Code by default; prompts are
  agent syntax, so one per prompt adds nothing), then one single-line text row per state titled with
  its label text, its description naming the section, its placeholder an example using the
  variables. The group description lists `{iid}`, `{url}`, `{project}`, `{branch}` and says empty
  means no action. Single-line because a line break would submit early. Disabled with the page
  switch off, values kept, like the subscriptions. [UX agent]
- **Running it**: the row menu adds "Run <filled-in prompt>" after Copy link, only when that state's
  prompt is set, cut with an ellipsis at the end when long (the start names the command). When
  several apply (threads and a failed pipeline), one Run item each, in the settings order, and A
  runs the first one set; rejected: a menu on A, a step more for the common case. The same prompt
  set for several that apply is offered once, at its first place. A does nothing
  when there is none, as M does (rejected: a hint toast on a plain letter key; the menu shows when a
  run exists). The new agent tab opens like a `+` menu tab (below the selected tab, in its group and
  folder, on its host when remote; with no tab, the empty state's folder rule; a project folder
  changes this, see below) and is selected, the page hiding behind its sidebar row, keyboard on its
  terminal: a trust prompt or a failed start must be seen. Each A is a new tab, no deduplication.
  [UX agent]
- **The prompt is passed as the agent's launch argument, not typed**: Claude Code takes it as
  its prompt argument, Copilot CLI as `-i`; both submit it once the agent is ready, which
  the app can't tell for Copilot (no startup hook) and typed bytes could answer Claude's
  folder-trust question, whose default exits. It is one-shot: never saved in tabs.json nor
  reused by Restart or Duplicate. Values come from GitLab and are checked by the filling
  function: a control character in one refuses the run with an error toast; on Windows an
  agent started through a `.cmd`/`.bat` script refuses a prompt holding characters cmd.exe
  interprets, naming them. An agent not found keeps the menu item, disabled with "not
  found"; A then shows the same as a warning toast. [UX agent]
- **A project folder per subscription, in its subscription row**: the row's control becomes a
  path field (placeholder: the selected tab's folder), Browse… (the system folder dialog; when
  it fails, as without a Linux portal, a warning toast says to type the path) and the ×, like
  the token field with its button; empty keeps today's rule. Rejected: a group per project
  (three rows each, a long page). Local folders only: with one set the tab opens on this
  machine whatever the selected tab's host; a host per project waits. [UX agent]
- **The folder is checked, never refused when saved**: off the UI thread when saved and once
  per page show, the result on a line under the field (a row description takes text only),
  icon plus text: "Folder not found"
  (warning), "Not a git repository" (warning: runs open there, without group matching or
  checkout), "Its origin is <path>, not this project" (warning: a fork or mirror may be
  meant), else the repository's top folder. A run whose folder is missing opens nothing and
  shows an error toast naming the folder and where to change it: silently falling back to the
  selected tab's folder would run the agent in another repository. [UX agent; line placement reworded: pipeline]
- **Suggestion from open tabs, never applied by itself**: for an empty folder, the local tabs'
  repositories whose `origin` is the project on this instance (ssh and https forms, a pure
  `workspace-model` function), computed off the UI thread when the page shows and when a
  project is subscribed. That line then names it, with a "Use" button before Browse…;
  several: the selected tab's repository first, else the first in sidebar order, "and N
  others" with a tooltip listing them. Rejected: the path as placeholder (reads as a set
  value) and filling it in silently (a second clone or worktree may be the one meant).
  [UX agent; line placement reworded: pipeline]
- **The tab's place with a folder set**: the selected tab when it is in that repository (same
  git top folder, so a linked worktree is another one (except those the app made for its merge
  requests)) keeps today's rule; else the first tab of that repository in sidebar order gives the
  group, the new tab going after the last tab of that group in that repository, so a repository's
  tabs stay together; else the selected tab's group, below it, as today. A collapsed group expands,
  as selecting a tab in it does. Groups keep storing no folder. [UX agent]
- **"Check out the merge request's branch first"**: one switch in the Agent prompts group, off
  by default (it changes a working tree), acting only on projects with a folder set. Rejected
  for now: a switch per project (a fourth control in each row); revisit if users ask. The run
  fetches the source branch from `origin` (no credential prompt, with a timeout) and switches
  as the Git page's branch picker does (a new local branch tracking it, else the existing one
  fast-forwarded; the same clean-tree refusal, never stash or discard; the same busy-tabs
  question). Meanwhile a static "Checking out <branch>…" toast, like "Connecting to <host>…";
  the tab opens only after a successful switch, so the agent never reads the wrong branch.
  Any refusal or failure (changes, fetch failed, a local branch tracking something else, a
  fork's merge request, not a git repository) opens no tab and shows an error toast with the
  reason (the Git page's words, except for a local branch tracking something else, which has
  no picker to point at, and a local branch that diverged from `origin`, refused before any
  switch so the tree stays where it was) [pipeline]; A again retries. Tabs in that working tree re-read their
  branch, as after a Git page switch. [UX agent]
- **"Run in a separate worktree"**: a second switch after it, off by default, which disables it
  while on; rejected: one dropdown for both, replacing a shipped switch. For projects with a folder
  set. One worktree per merge request, in "<project folder>-worktrees" beside it: same disk, short
  paths, easy to find; rejected: the app's data folder. To review and forks get the merge request's
  head without a branch; the user's own gets its branch, or opens where that branch is already
  checked out. A second run reuses the worktree, brought up to date; with uncommitted changes or
  unpushed commits in it, it is refused with the reason. Its tab goes with the project's tabs. [UX
  agent] Its folder gone with commits only it held: refused, naming the commit and how to keep it;
  an ignored file the new head tracks: refused, naming the file (the checkout in the project's
  folder keeps git's default, which replaces it). [pipeline]
- **A merge request's worktree is removed by itself once it is merged or closed**, only if the app
  made it, no tab is in it and nothing is uncommitted or unpushed; else it is kept, said once in a
  toast, and tried again later. Never forced; the branch stays. Rejected: a question, hours after
  the work, and a menu item on a row that is gone by then. [UX agent] An unfinished rebase, merge or
  bisect keeps it and is said too; a tab in it, or a removal git refuses, isn't. The toast follows
  the alerts' switches, but shows also while the page does, which says nothing of it. Another git
  repository anywhere in it keeps it, said the same way: it may be the user's work. Links to folders
  are taken out first, never followed; rejected: keeping a worktree with links, as pnpm makes them.
  "Made by the app" is a mark in the worktree's own git folder; without it, kept without a word. Its
  folder gone: only the app's record is dropped, as the user may have moved it. Part of the folder
  left because a program uses it: said once, "Delete <folder> yourself.", never tried again. A run
  that would open in a worktree being removed is refused as while one is prepared. [pipeline]

## Remote hosts (Settings page)

- **Server state line**: one line at the top of each host's fields, an icon plus text (never
  color alone), then the Check button; the description keeps the command connecting runs,
  and Remove host stays alone at the bottom. Start/Stop will join Check on that line. States:
  "Connected" (live connection, free, read at render) prefixed to the check result; "Not
  checked"; "Checking…"; "Server running, N sessions"; "Server not running"; "Unreachable:"
  + ssh's last stderr line (full text in a tooltip); "agentws-server not found" (exit 127,
  hint: set Server program); "Server too old to report status: update it". Version follows
  the result. A host without a destination shows no line and no Check. [UX agent]
- **Checks run only on Check**, never on page open or after an edit: each is an ssh login
  per host, up to the connect timeout, and the page must cost nothing idle. A whole check
  gives up after a fixed overall timeout ("No answer from the server"). [UX agent]
- **During a check**: static "Checking…" (no spinner: no redraw loop), Check disabled. The
  check goes on if the page closes; its result is keyed by destination and server program,
  so a row edited or removed meanwhile shows "Not checked" for its new target. [UX agent]
- **Results last for the app run only** (in memory, kept when leaving Settings), with no
  check time shown: a stale state from a past run would mislead. [UX agent]
- **Versions**: shown plainly; only a protocol mismatch is flagged ("speaks protocol N,
  this app M: remote tabs can't open"), the full version comparison is left to Packaging.
  [UX agent]
- **`agentws-server status` output**: one `key=value` per line (version, protocol, daemon
  state, sessions), unknown keys ignored; exit 0 whether or not the daemon runs, nonzero
  only when the check itself failed. Never starts the daemon. [UX agent]
- **A new connection clears the host's last check** (a tab starting or reconnecting there):
  the row reads "Connected · Not checked" rather than pairing Connected with an older "Server
  not running" or "Unreachable". [pipeline]
- **An incompatible daemon hides the protocol clause**: the proxy only relays to the daemon,
  so the installed program's protocol says nothing there, and the line would say "can't
  open" twice. [pipeline]

## Command history popup (per shell)

- **Chips**: "All" first, then shells in new-tab menu order, then unknown keys by label; icon +
  menu name, unselected ones truncate. Alt + underlined first letter switches (again cycles
  same-letter chips; Ctrl+Alt never, for AltGr); click works too. Chips are hidden when only
  the tab's own shell has entries. [UX agent]
- **Opens on the tab's own shell**, even when empty ("No <label> commands yet · Alt+A: all
  shells"), so the state depends on the tab, not the data. [UX agent]
- **Shell key** of a tab: a discovered launcher id, else derived from program + args (WSL
  distro, Git Bash, file stem), computed once at session start. [UX agent]
- **Delete under "All"** forgets the command in every shell; the footer says so. [UX agent]
- **Commands run in the tab's folder rank first**, in the popup (nearest the prompt) and the
  inline suggestion, newest first within each group; "All" ranks the same way. "This folder"
  is the exact folder (path text, ignoring a trailing separator, and case on Windows paths):
  counting subfolders would make the home folder match everything, the most common folder.
  A command counts by its kept (latest) use. Unknown tab folder, or a command without one:
  recency only, as before. [UX agent]
- **The boundary is a thin rule** between the two groups, drawn on a row's edge, shown only
  when both are present: no extra row, so Up/Down, paging and the visible-rows count stay
  per command; the folder chip on each row already says where it ran, so the mark is not
  the only cue. Rejected: header labels ("In this folder"), which cost a row in a short
  popup and would need skipping by the keys. [UX agent]

## Themes and terminal colors

### Light theme too white
One softened Light palette (warm grey, no white surface, darker muted text, visible borders,
theme-specific status colors) instead of a variants picker or user theme files; the Appearance
switch became a Theme dropdown. Built as a data table so variants can follow. Values and
contrast targets: `light_theme.rs` (state is never color-only, so Quiet stays low on purpose).
[UX agent; variants: user]

### Sepia theme
A third Theme choice, built like Light (`light_theme.rs`, `SEPIA`). [user]

### Terminal colors that follow the theme
A "Terminal colors" dropdown (Match theme / Dark / Light / Sepia) [user]. Light and Sepia
palettes map white to greys like VS Code Light, so white text stays readable (rejected:
Solarized-style light white, which vanishes); the background is the theme's raised surface,
never white. Dim blends toward the background on light palettes; Sepia gets its own search
colors (the default ones clash with its selection). Values: `term-core/src/palette.rs`. New
tabs get `COLORFGBG`; it goes stale if the setting changes while a tab runs (known
limitation). [UX agent]

## Performance readout

- **In the title bar, not a floating panel**: right-aligned before the window buttons, one
  line of muted text with no colors for "bad" values. It covers no terminal text (agent status
  lines sit at the bottom, right prompts at the right), shows on every page, in the viewer and
  in full screen, keeps the opaque title bar (no opacity or blur question) and stays part of
  the drag area (no pointer events, no tooltip). Its own cached entity so a refresh re-renders
  only it. Rejected: a corner panel over the terminal (hides output, needs click-through and
  a rule per page). [UX agent]
- **Switch on the About page**, in a "Diagnostics" group under the version info (the page
  already holds what bug reports quote); no "Advanced" page for one row. A Keyboard-page action
  toggles the same saved setting and has **no default key**: every free Ctrl+Shift+letter
  belongs to terminal programs, and this is a diagnostic. [UX agent]
- **Off by default**, an exception to "a new feature's switch starts on" like the notification
  sound: it is a diagnostic that does work while idle by design. [user: step text]
- **Contents**: frames in the last second, the slowest frame of that second, CPU as a percent
  of one core (idle-redraw bugs are a few percent of one core, invisible divided by the core
  count; `top` reads the same way), and resident memory (Windows working set, Linux RSS), all
  of this process only, not its shells or agents. Idle reads 0 fps: the readout's own refresh
  frame is not counted. Placeholders show at once when turned on, filled by the first sample
  about a second later; a platform without CPU/memory code shows placeholders for those. Fixed
  field widths so the numbers don't jitter. [UX agent]
- **App-wide, saved in settings.json, applies live** like other switches. Frames are per
  window; CPU and memory per process (one sampler however many windows). No pause while
  minimized unless a minimized window turns out to draw on each refresh. [UX agent]

## Mark as ready for review

- **Tab menu item "Mark as ready for review"**, after Reconnect/Restart and before Duplicate, no
  shortcut; shown only on an Idle Claude Code or Copilot tab (in place too) that is not already
  Ready for review. It is offered on the selected tab as well: the mark stays until the tab is
  selected again (switching away and back, or re-clicking its row). Marking sends no toast,
  sound or window-attention request; an in-place agent exiting keeps the mark. Not saved in
  tabs.json. [pipeline]

## Command palette

- **Look**: a window-wide overlay centered at the top of the content, just under the title
  bar, over sidebar and terminal, no dimmed backdrop (VS Code, Windows Terminal); a fixed
  width that shrinks with a narrow window, about ten rows, then it scrolls. Built from the
  branch picker's searchable list (field on top, muted section headers), not a new widget.
  Action rows: the Keyboard page's label, the bound keys as chips on the right (none shown
  when unbound). Tab rows: the launcher icon, the sidebar name, the group muted, a still
  attention triangle when the tab needs attention (never a spinner: the palette doesn't
  animate), and the selected tab checked like the current branch. Field placeholder "Search
  actions and tabs"; no result: "No action or tab matches." With no tab, the Tabs section is
  just absent. Its own entity, nothing redrawn while it sits open. [UX agent]
- **One list, no prefix modes**: an empty query shows two sections, Tabs (sidebar order,
  collapsed-group tabs included) then Actions (Keyboard page order); a typed query shows one
  flat list ranked by match score, ties tabs first, so Enter always runs the best match.
  Rejected: VS Code's ">" prefix (hidden, and the spec asks for one palette for both). [UX agent]
- **Which actions**: those a user would pick from a list, hidden (not greyed) when they can't
  apply now, as VS Code hides commands whose condition fails; the Keyboard page stays the full
  list. Left out for good: Copy/Paste "or send" variants (duplicates of Copy and Paste),
  Close find, Select tab 1-9 (the tabs are listed by name). Terminal actions only while the
  selected tab's terminal shows (not on Settings, Git or the empty state); Copy only with a
  selection, Allow/Deny clipboard only while a write is held, Paste not on an exited tab;
  explorer and Git rows only while those features are on. Rename tab is listed: it shows the
  sidebar if hidden and starts the rename on the selected tab's row. Labels are the Keyboard
  page's, one vocabulary. [UX agent]
- **Running and focus**: the palette closes first and the keyboard goes back to what had it
  (terminal, page, viewer, sidebar field with its query untouched), then the action runs
  there; a terminal action focuses the selected tab's terminal first. Choosing a tab selects
  it like a sidebar click (leaving Settings or Git, revealing it from a collapsed group or a
  search), keyboard on its terminal. Esc and a click outside close it, keyboard back as
  before. A rename it started gives the keyboard back the same way. Opening it closes another
  open popup (branch picker, history popup); a dialog keeps the keyboard, so it can't open
  over one. [UX agent]
- **Key**: Ctrl+Shift+P (Cmd+Shift+P on macOS, like the Git key), a rebindable Workspace
  action, "Command palette" on the Keyboard page, so it works from the terminal, pages and
  sidebar; the same key closes it (as Ctrl+Shift+G toggles its page). The muscle memory of VS
  Code and Windows Terminal, and Ctrl+Shift+letter is the app's own range. No title-bar
  button: five already sit there, and the key is the feature. [UX agent]
- **Keys inside**: Up/Down move as in the branch picker, PageUp/PageDown by a page,
  Home/End stay in the field, Enter runs, Esc closes, Tab does nothing (focus stays in the
  palette). Hover highlights, a click runs. The query starts empty at each opening, like VS
  Code and like leaving the sidebar search. [UX agent]
- **Matching**: case-insensitive subsequence, scored for word starts, consecutive runs and a
  prefix; space-separated terms each match, in any order (as sidebar search). Actions match
  their label and their settings-file name (so `ToggleExplorer` finds it); tabs their name and
  group, not folder or branch (a subsequence over a path matches nearly anything; sidebar
  search covers them). Shortcuts never match (`ctrl` would match every row). Matched letters
  in the label are drawn bold in the accent color; ties go to the shorter label, then list
  order. The scorer is pure logic for workspace-model. [UX agent]

- [pipeline] Tab menu commands in the palette (2026-11-28): the selected tab's menu commands
  are listed after the keyboard actions, in menu order and with the menu's labels, only when
  its menu offers them (also over the Settings and Git pages); one "Move to group: <name>" row
  per other group; commands that are already actions (Duplicate, Rename, Close) and colors are
  not listed again; they match by label only and run as from the menu.
