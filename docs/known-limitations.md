# Known limitations

How built features behave at their edges, decided on purpose or accepted for now. Work still
to do is in [planning/backlog.md](../planning/backlog.md); the target spec is
[docs/features.md](features.md). Remove an entry when the limitation is lifted.

- The terminal is cached, so the sidebar's own frames (spinners, pulses, hover, typing in its
  search) don't draw it again; but terminal output still redraws the whole window, sidebar
  included: GPUI marks every view above a notified one as changed.

- Below 100 % opacity, a hovered tab row's `⋮` / `×` buttons sit on an opaque patch of the
  row's color (with its fade), which shows against the see-through rest of the row: a patch
  as translucent as the row would let the name show through under the buttons.
- The command palette's rows are read when it opens: a tab renamed, needing attention or
  closed meanwhile, or a selection made in the terminal, shows as it was until it is opened
  again. Action rows show an action's first key only, as tooltips and menus do.
- Busy-close warnings know only what the shell integration marks and agent status report:
  a tab counts as busy while a command started at its prompt runs (OSC 133 `C` without `D`)
  or its agent is Working or Waiting. Never busy: cmd tabs (no `C` mark), shells without the
  integration's marks (a shell started inside a tab, ssh), jobs left running in the
  background (`&`), Copilot before its first progress report and agents without status
  hooks.
- The multi-line paste question goes by the bracketed-paste mode only: a program that hasn't
  turned it on asks before every paste with a line break, also when it would not run the
  lines (an editor, PowerShell's PSReadLine without bracketed paste), and one that has turned
  it on never asks, whatever it does with the lines. Exited tabs don't ask. A preview line is
  cut by characters, so wide characters or a narrow window can clip it without the `…`. A
  single-line paste outside bracketed paste can still hold control bytes (ESC sequences such as
  keypad Enter, or a control key the shell binds to accept-line) that run it, without a
  question.

- An emoji a variation selector widens (`⚙️`, `☀️`) is kept one cell wide by the terminal, with
  a space added after it so what follows lands where the program expects; copying it copies
  that space too, and at the end of a line the emoji stays in the last column while a program
  expects it on the next line (what follows lands right either way). A selector after an escape
  sequence (a color change between the character and U+FE0F) is not widened. The proper fix
  is in planning/ideas.md.
- The terminal's right-click menu offers Open link / Copy link for a path only when the file
  lookup answers within 300 ms (a slow network mount opens the menu without them). Copy link
  copies a file link's resolved path, not the text as printed (`:42` is dropped). Clear
  scrollback on a remote tab clears this window's copy only: the server keeps its scrollback,
  and a reconnect shows it again. Clear scrollback is unavailable while a full-screen program
  (vim, less) shows; leave it first.
- In-app notifications off drops only the agent status toasts (Needs attention / Waiting for
  permission / Waiting for your reply, Ready for review, Agent finished on a clean exit); a
  toast already shown stays until it hides. A background agent that exits with a nonzero or
  unknown code still toasts, as do user-action feedback (save, delete, clear history, start
  failures) and the persistent fallback-shell and agent-status-off warnings. Agent toasts are
  keyed per tab, so a new one replaces the tab's earlier one.
- The window's attention request (taskbar flash, X11 urgency) does nothing on Wayland, and nothing
  while the app is the active window, also when the Settings, Git or Merge Requests page hides the
  tabs: X11 and Windows ignore a request from the active window. Windows flashes the taskbar button
  once. Programs that ring the bell in the selected tab, or a tab whose status is already Needs
  attention, ask nothing new.
- The performance readout's CPU and memory are read on Windows and Linux only: other
  platforms (macOS) show `–` for them, frames still count. Its frame time is the UI thread's
  work for the window (render, layout, paint), not the GPU's, and leaves out the popups drawn
  on top (history popup, terminal context menu); a frame drawn together with the readout's own
  refresh is not counted (at most one a second), nor is the first frame after a minimized
  window comes back.
- Start failures: Retry in the empty state re-runs the launch as resolved at start, so a
  default shell changed meanwhile in Settings is not picked up by Retry (the launcher buttons
  and Ctrl+Shift+T use it). A folder named with `--remote` is not checked before connecting.
  Only start-up shows the error in the empty state; a tab that fails to open later toasts.
- Remote tabs: attaching to a running session (opening it, a reconnect) doesn't bring back
  its scroll region (DECSTBM), tab stops, charsets, colors changed by OSC 4/10/11, or the
  primary screen behind a full-screen program; they come back when the program sets or
  redraws them.
- Claude Code runs no hook on an interrupt (checked with 2.1.332: Esc or Ctrl+C mid-thinking,
  mid-tool or on a permission prompt fires nothing, and no `idle_prompt` follows within
  90 s), so the app reads the key itself: a bare Esc or Ctrl+C sent to a Working or Waiting
  Claude Code tab shows Idle. An Esc that only closes one of Claude Code's own menus mid-turn
  shows Idle too, until the next hook (the next tool call, prompt or notification) sets
  Working again; a turn that ends without another hook stays Idle, which is then right. Keys
  the app keeps (Esc closing the find bar or the history popup) change nothing. Copilot CLI
  is left to its progress reports.
- Agent status off (`agentws-hook` missing or the status listener could not start): Claude
  Code tabs fall back to output activity ("Status unavailable" when quiet) and a bell asks for
  attention as in a shell; a Copilot CLI permission prompt reads Working, not Needs attention,
  unless it rings the bell. The warning shows once per start, not again when an agent tab opens.
- Windows, installed from the release zip: Claude Code can report "UserPromptSubmit hook
  [...agentws-hook.exe] timed out after 5s — output discarded", and agent status lags or is
  wrong. The cause is the antivirus, not the app: the binaries are unsigned and extracting the
  zip copies its Internet mark (`Zone.Identifier`, ZoneId=3) to every file, so each launch of
  `agentws-hook.exe` is scanned again and the result is not cached. Measured on a corporate
  machine (2026-11-15): installed hook 19–58 s per launch; the same file unblocked 1.5–15 s; a
  local `cargo build` 12 s on its first run, then 25–45 ms. The hook timeout is 5 s
  (`HOOK_TIMEOUT_SECS`), so events past it are dropped, most of them silently (Claude Code shows
  the message for UserPromptSubmit). A tool call waits for its hook until that timeout, then
  runs: the hooks set `onFailure: "continue"`, without which Code Mode refuses the call ("the
  hook did not finish, so this call was not run"). They also set `args`, so Claude Code starts
  `agentws-hook` without a shell (needs Claude Code 2.1.139 or later). Workaround:
  `Get-ChildItem "$env:LOCALAPPDATA\Programs\AgentWorkspace" -Recurse | Unblock-File`
  (partial gain), or an antivirus exclusion for that folder. Lifting it needs signed binaries
  or an installer (MSI, winget) whose files carry no Internet mark. Separately, the hook's pipe
  connect (`forward_hook`) waits without limit when the pipe is busy (`WaitNamedPipe` forever),
  so a stuck app also ends in this timeout instead of a quick, clean exit.
- Subagents show from their start hook to their stop hook. A subagent whose stop hook never
  arrives (e.g. if killing one from the agent's task panel sends none) stays listed until the
  agent exits. Copilot CLI gives the description only on the spawning tool call, not on the
  start: subagents started at the same moment can swap descriptions, and one with none shows
  its type.
- Copilot CLI Waiting ends on its next tool hook or when the turn ends: after a question is
  answered, a reply with no tool call keeps the tab Waiting until the turn finishes.
- Copilot Autopilot permission hooks do not show Waiting when the mode is known. The optional
  extension reports live mode changes; without it, only the launch mode (`--mode`,
  `--plan` or `--autopilot`) is known. `--plan --mode autopilot` starts in Plan, so permission
  hooks still ask for attention until the extension reports Autopilot.
  Switching modes inside the CLI without the extension can therefore
  leave the app's mode stale. `--yolo` grants permissions; it does not select Autopilot.
- Clipboard protection covers terminal OSC 52 writes only. Native system clipboard writes
  by programs such as Claude Code and Copilot CLI (especially on Windows) bypass the terminal:
  Ask cannot hold them and Deny cannot block them. One answer covers held OSC 52 clipboard
  and primary-selection writes; a write held when the program exits is dropped.
  "Always for this tab" survives an agent tab going on as a shell. No toast: a background tab
  only shows Needs attention.
- Not supported in the file viewer: AVIF images (GPUI's decoder lacks it: "The image could
  not be read."), a `#heading` in a document link (the file opens at the top).
- Search of the rendered Markdown and Gherkin pages in the file viewer starts at the top of the
  page, or at the current match when the query or a toggle changes, not at the first line in view:
  the rendered page tells where a text offset is drawn but not which text is at the top. Searching
  the page needs the page to have keyboard focus first (click in it): Ctrl+F in the explorer or the
  terminal does not reach the viewer. Matches are literal and case is compared one character at a
  time (`İ` matches only itself). A match in what the page draws outside its text (HTML blocks,
  inline objects) counts but is not tinted.
- Gherkin page in the file viewer: cards don't collapse; a table cell's `\n` shows as a space;
  a `# language:` header counts only among the comments and blank lines that start the file;
  a step or table outside a Background, Scenario or Outline (or Examples, for tables) shows
  as description text; a `"""` or ```` ``` ```` line opens a doc string only right after a
  step (as in Cucumber), elsewhere it is text.
- File viewer images: still WebP files share animated GIF/WebP's 2 MB limit (other images
  50 MB), and images over 16384 pixels on a side are refused rather than scaled down.
- An OSC 8 link spanning several lines: only its row is underlined.
- With no tab open (the empty state), the file explorer is hidden and can't be used to pick a
  folder first; the next tab starts in the last closed tab's folder, which is kept in memory
  only: after a restart with no tab saved, the first tab starts in the app's working folder.
- A WSL tab started in the Linux home folder whose shell reports no folder (a login shell
  other than bash) is restored, restarted or duplicated in the home folder, not in the folder
  it was in; one that was back in a Windows folder (`/mnt/c/...`) also reopens in the home
  folder.
- An agent running in place in a shell tab: WSL tabs get the hook variables but don't pass them
  into the distro (no `WSLENV` entry), and cmd tabs can't print the mark. The agent's title is
  put back to the shell's when the `D` mark is read, so a title the agent sets in its very last
  output, read together with the mark, can stay until the shell sets one. With the mark printed
  by hand (no end mark), one command line running two agents switches to the second at its mark
  without an exit toast for the first, and a command after the agent on the same line (`claude;
  make`) runs under the agent's icon and status, without a Running badge or a close question,
  until the line's `D` mark. The same holds when the agent is killed by a signal (bash and zsh
  then abort the rest of the line, end mark included). An agent suspended with Ctrl+Z ends its
  run (bash goes on with the line); `fg` resumes it as a plain shell command, without the
  agent's status.
- Typed `claude` / `copilot` (bash and zsh): only an interactive run at the prompt gets the
  hooks. Not wrapped: a user function of the same name, or a user alias that doesn't start with
  the agent's name (they win: put the hooks in them by hand; a function defined later at the
  prompt, e.g. by re-sourcing `~/.zshrc`, needs `unalias claude` first: zsh refuses it),
  `sudo claude`, `env claude`, `xargs claude` and scripts (only the typed word is an alias),
  and an agent started from another program. A Claude run with its own `--settings` (typed or
  in an alias) runs unwrapped, without the status; Copilot's `--plugin-dir` can be repeated, so
  it is wrapped. Which runs are one-shot is decided from
  the arguments: a subcommand first, or `-p`/`--print`/`--prompt`, `-v`/`--version`,
  `-h`/`--help` anywhere before `--` (an option value equal to one of these counts too); a
  subcommand added by a later agent version runs in place until the list is updated.
- Typed `claude` / `copilot` (PowerShell): the same rules, with these differences. The
  functions apply wherever PowerShell runs them, scripts run in the tab included. Output
  redirected to a file or assigned to a variable (`claude > out.txt`, `$x = claude`) isn't
  detected: such a run gets the agent mark and status until it exits. After Ctrl+C stops the
  command line, no end mark is printed: the prompt's `D` mark ends the run. PowerShell's `D`
  mark reports 0 on success, else the last program's exit code, else 1; after a failed cmdlet
  it repeats the code of a program that failed earlier (`$LASTEXITCODE` isn't reset), and a
  function (the agent functions included) counts as a success whatever its programs returned.
  `--` may be removed by PowerShell before the function sees it. A function of your own that
  starts the agent by hand (see the README) has the status until the line's `D` mark, and the
  program's exit code isn't reported: the line counts as a success.
- An agent tab going on as a shell starts in the agent's last known folder: on Linux its
  `/proc` folder as of its last title change or hook event, elsewhere the folder it started in.
- Window opacity: on X11 without a compositor the window can't be see-through, and the
  terminal's background probably looks darker instead (seen under Xvfb, not checked on real
  hardware). With the Linux title bar's window shadow, the shadow
  darkens the see-through background by about a third, most visible at low opacity (at 30 %
  the window looks about 53 % opaque); not on a maximized window (from GPUI's shadow shader;
  not checked on real hardware). On Windows before 10 1809 (build
  17763) GPUI applies neither transparency nor acrylic. Linux blur is offered only on KDE Plasma's
  Wayland session (`XDG_CURRENT_DESKTOP` naming KDE): another compositor with KDE's blur
  protocol is shown as unavailable. A program that paints its whole screen with its own
  background color (some vim themes) stays opaque.
- F11 has no menu entry: the app has no window menu (a right-click on the title bar opens the
  window manager's own).
- No command history in cmd tabs: cmd's prompt prints only the `D` mark, not the `A` / `B`
  marks that locate the prompt.
- Command history off keeps stored history and each tab's saved `last_command` (still
  written to `tabs.json` unchanged) but uses neither; "Clear history" truncates
  `history.jsonl` on the UI thread (like deleting one command), and a second instance only
  sees either clear after its next restart (history is loaded at start). Clearing saved
  session commands reaches only tabs open in this instance.
- Command history per shell: commands saved before it have no shell and show only under the
  HISTORY popup's "All" chip (never as an inline suggestion). Alt+letter switches chips by
  the Latin letter the key reports: on non-Latin layouts (Cyrillic, Greek...) it may not
  switch; click the chip instead. While the popup shows chips, Alt+ a chip's letter doesn't
  reach the shell (readline's Alt+B / Alt+F when a chip starts with B or F). A tab's shell is
  fixed when its session starts, from the launcher with the same program and arguments, else
  from the program's name (`wsl -d X`, Git for Windows' bash): a shell started through a
  wrapper script records under the script's name. With "Restore previous tabs" off,
  deleting a command still removes it from every saved tab in `tabs.json`, whatever its
  shell (the saved tabs don't record one). Starting an older version rewrites a long history
  file without shells (all of it then shows only under "All") and keeps only its newest 2 000
  commands.
- Git Bash can drop the next key after its terminal is resized while it waits at the prompt
  (a bug below the app, in MSYS2's console layer). Tabs start at the size the terminal last
  had, saved in `window.json`, so restarting no longer triggers it; resizing the window or a
  pane, or a tab whose panes leave the terminal another size, still can (an accepted
  suggestion then loses its first letter). The first start without a saved size uses 80x24.
- Last-command saves go through a background writer: a crash can lose queued or in-flight
  updates, including a command just deleted from HISTORY.
- Tab names, pins, order, groups, colors, opened and closed tabs are saved as they change;
  each tab's folder and conversation only with the next such change, a last command or the
  window closing, so a crash can bring a tab back in an earlier folder.
- Restart running commands: the command is typed as if by the user, from the start of its
  line, in the tab's last folder: anything the command depended on (an environment variable
  set earlier, a virtualenv, `cd` inside a compound command) is not replayed, and a command
  that changed the folder before the window closed reruns where the shell then was. It reruns
  whatever was running, including commands not safe to repeat (a half-finished deploy) and a
  `claude` typed at the prompt (a new conversation). A crash keeps the running command of the
  latest save: one ending with the crash can rerun. A remote tab is not restored, so neither is
  its command. A shell that shows no prompt within 30 s of the tab opening (slow rc files, a
  cold WSL start, rc files waiting for input) drops the command without a message.
- Restore previous tabs off: `tabs.json` is kept unread and unwritten (the one exception:
  "Clear saved session commands" and forgetting a command remove just the matching
  `last_command` and `running_command` values from it, on the tabs writer thread), so the next
  save after turning it back on replaces the old snapshot; loading is decided once at start
  (turning it on mid-session restores nothing until the next start). Window bounds are not
  part of the snapshot and are still saved. A second instance's restore decision uses its own
  settings read at its start. "Remember last shell command" off still writes retained
  `last_command` values back unchanged while restoration is on: a command run meanwhile is
  not recorded, and the older value returns when it is switched on again (as with Command
  history off).
- Settings file: a field with a value of the wrong type gets its default silently and the
  value is dropped at the next change. A file that isn't a JSON object is ignored (reason
  printed and kept for the settings page) and moved to `settings.json.bak` at the first
  change. Unknown fields are kept but rewritten in alphabetical order; JSON comments aren't
  allowed. Edits made on disk while running apply when the settings page opens, when the
  file is saved in the file viewer, or at the next change from the app; edits made in another
  editor while the page shows apply only then (no file watch).
- Activity animations: the switch gates the Running badge's pulse and the working
  spinner (Copilot, or Claude Code with a custom name). Under software rendering both are
  already still. A window covered by others keeps animating on Windows and under
  compositing X11 window managers (GPUI reports it visible there); minimized stops it.
- Terminal font: a family that isn't installed (exact name; any case on Windows) silently uses
  the built-in one (DejaVu Sans Mono, Cascadia Mono on Windows); the page doesn't say so. So do
  GPUI's `.`-names (`.SystemUIFont`) and a localized or secondary family name (Linux lists only
  each font's first family name), even when the font would load under it. A font
  change shows in a tab's terminal when it is next drawn, so background tabs (and their pty
  size) catch up when selected. The slider covers 8-32 points; the file takes 6-72.
- Box-drawing characters: all box-drawing and block elements (U+2500-U+259F), dashed lines,
  rounded corners and diagonals included, are drawn by the app, so they ignore the font's design
  and bold. Dashes and gaps round to whole pixels, so at small sizes they can differ by one. One
  carrying a combining mark is drawn from the font.
- Default shell (Terminal page): only the shells found at startup are offered (one installed
  while the app runs shows up at the next start). The choice is saved by its launcher id
  (`zsh`, `git-bash`, `wsl:Ubuntu`); the file also takes a menu name (`Zsh`). One that isn't
  found shows as "(not found)" and the automatic shell opens instead. A change applies to new
  tabs only: open and restored tabs keep the shell they started with. On Unix, when `$SHELL`
  isn't listed, the first tab runs it but Ctrl+Shift+T opens the first listed shell (the
  page then says just "Automatic").
- File viewer width: saved as a share of the width the sidebar and explorer leave
  (`file_viewer_fraction`, 0-1 in the file; the viewer's 240 px and the terminal's 480 px
  minimums still apply) when a divider drag ends or the divider is double-clicked, not on the
  settings page. Another running instance shows it only after it reloads the settings file
  (see above). While the file is broken the width isn't saved (the file is left for the user
  to fix) and lasts until the file is read again. A drag whose release the app misses (a
  right or middle button released outside the window, or on Windows a focus change such as
  Alt+Tab mid-drag) keeps the dragged width and saves it at the next mouse release anywhere;
  it is lost only if the app quits first. A fraction saved by an earlier version (a share of
  the whole window) now gives a narrower viewer, as the same share of the free width.
- File explorer width: dragged by the 6 px strip on the explorer's right edge (double-click
  for 300 px), kept between 150 and 600 px whatever the window size (a narrow window can
  leave the terminal and viewer below their usual minimums), and saved in pixels
  (`file_explorer_width`) with the same rules as the viewer width: once when the drag ends,
  not on the settings page, not while the file is broken, other instances after a reload.
- Resuming a restored Claude Code tab: Claude Code starts on a new conversation while the bar
  asks, and Resume restarts it (the new one, still empty, is dropped). The bar has no keyboard
  shortcut. The conversation is saved with the tab's next layout change, last command or the
  window closing, so after a crash an earlier conversation may be offered. Copilot CLI tabs can't resume.
- File explorer loading: the "Loading…" row shows only for a folder's first read (expanded,
  or shown after another root), 300 ms after it starts. A folder read again after a change keeps
  showing its old entries, with no sign of the read, until the new ones come. A read is never
  given up: a folder on a share that stopped answering shows "Loading…" until it is collapsed.
- File explorer colors of changed files: git is asked again when an open folder's entries or
  files change, or the tab's folder changes; a commit, checkout or stash made while nothing
  in the open folders is written shows once something is, or the tab is selected again. A file
  changed only in a folder that is not expanded colors its folders, not itself, until shown.
- Deleting from the file explorer closes the viewers of the files that went. When deleting a
  folder for good fails halfway, none closes, even those of the files already deleted. A viewer
  that names the file through another link than the explorer's folder or its real path stays
  open. A save made while the deletion runs can create the file again. When another dialog is
  open at that moment and the file had the keyboard, click the terminal once that dialog is
  closed (the viewer's own questions give the keyboard back themselves). An open command
  palette closes when the shown file goes, and the keyboard moves to the terminal.
- File explorer dimming of git-ignored entries: git is asked again for a folder only when it is
  read again (expanded, or its entries change), and for every open folder when a `.gitignore`
  in one of them changes; a change to `.git/info/exclude` or the global excludes file, or a
  file starting or stopping being tracked
  shows once the folder is collapsed and expanded again. Each check gives up after 5 s (nothing
  dimmed in that folder). Inside a nested repository or submodule, git answers for that
  repository. A name that isn't valid UTF-8 is sent to git as displayed and isn't dimmed.
- File explorer and viewer switch (`file_panes`): turning it off closes every open file, so a
  tab's viewer starts empty after turning it on again (the explorer stays hidden until its
  button or Ctrl+Shift+| is used). `tabs.json` never held a tab's open file, and no file
  associations are saved anywhere, so nothing of either is kept. The unsaved-edit prompt is
  the viewer's Save/Discard/Cancel one, asked once per file; a pending
  chain blocks a second one, and Cancel (or Esc) ends it.
  The switch is written off and then back on while the prompt is open, so
  settings.json briefly reads off (a second running instance or a reload may read it), a hand
  edit to off is undone without a message, and if the write-back fails the switch may stay off
  until the next change. With the panes off a Ctrl+clicked file link asks "Open externally?"
  (system handler) and "Open settings file" opens the file externally.
- `"keybindings"` apply when the settings file is read again (settings page opened, file saved
  in the file viewer, a change on the page), not on an edit made elsewhere alone. A key name
  GPUI doesn't know (`ctrl-foo`) is accepted
  but never matches; a `"keybindings"` value that isn't an object is ignored like any mistyped
  setting and dropped at the next save. Ctrl+C, Tab and Shift+Tab bound to a workspace action
  still go to the program while the terminal has the keyboard. Ctrl+Shift+| (explorer) is
  bound as `ctrl-|`: GPUI on Linux reports it without Shift, so `ctrl-shift-|` never matches;
  hints and the Keyboard page show it as Ctrl+|.
- Keyboard settings page: recording takes one keystroke, not a sequence (`ctrl-k ctrl-c` can
  only be written in the file; a sequence from the file shows and can be removed or reset).
  Plain Esc cancels recording, so it can't be recorded (Shift+Esc and the like can; Close find
  gets plain Esc back with Reset). Keys that type or edit text without Ctrl, Alt or Super
  (letters, Space, Enter, arrows) and Ctrl or Alt plus a letter alone (Ctrl+D, Alt+B) are
  refused, so Ctrl+V can only come back with Reset. A key already used is taken from its action
  with a toast naming it; a key only reaches a workspace action from the terminal if the
  terminal doesn't keep it (Ctrl+C, Tab, Shift+Tab). Row descriptions elsewhere on the
  settings page and README name the default keys. Recording ends on a click outside the
  recording chip, Esc or the keystroke; if the chip is hidden another way (no click), the next
  keystroke ends it and goes on as usual.
- Rename tab (F2) runs only while the tab list has the keyboard: another key for it, from the
  Keyboard page or the file, is bound in the list too, never window-wide. A key runs one action
  whatever the context, so giving F2 to another action (for the whole window) takes it from
  Rename tab, and the terminal then no longer gets F2.
- Hover cards are held back only for the menus the sidebar and the file explorer build (tab,
  group, `+`, explorer entry menus) and for any dialog: a dropdown on the settings page or in
  the file viewer doesn't hold them. A card open when a hold ends stays hidden until the
  pointer leaves its row; keeping the pointer still, the card needs a move out and back.
- Remote hosts' Check (Settings → Remote hosts): the version shown is the installed
  `agentws-server`'s, not the running daemon's (a daemon of another protocol shows as "A
  server of another version is running"). Results are kept in memory only, so every app start
  shows "Not checked". "Connected" is read when the page draws: a connection lost while the
  page shows reads Connected until the page redraws. The state in a host's `+` submenu is
  read when the submenu opens. Start leaves a server already running as it is: one started
  by a tab's connection still exits a minute after its last session and connection. Stop
  can't stop a server of another protocol (it refuses the stop's hello): end it on the host
  (`pkill -f "agentws-server serve"`).
- Themes: an app version older than the Sepia theme reads `"ui_theme": "sepia"` as Dark (unknown
  values fall back to the default), and `"terminal_colors"` values it doesn't know as Match theme.
- Terminal colors changed while a tab runs: `COLORFGBG` keeps the value the tab started with,
  and programs that read the background color (OSC 11) only at start keep their first choice
  until restarted. Agents' own themes (Claude Code's `/theme`) are not changed.
- Git page line staging: dragging a line selection past the top or bottom of the diff does not
  scroll it (Shift+click or Shift+Up/Down extend further). Untracked, conflicted, binary and
  too-large files, and type changes, stage only whole (an untracked file can be staged by line
  once added). There is no undo: unstaging the same lines from the Staged diff reverses a
  stage. Selecting part of a change at the end of a file without a final newline stages the
  rest of that change too (git can't apply it otherwise).
- Git page refresh: the page watches the git folder (`index`, `HEAD`), the top folder and the
  folders of the changed files (up to 256). An edit elsewhere, such as a new file in a folder
  with no change yet, shows on Refresh or the next watched change.
- Folder renames on Windows: a watched folder keeps those above it from being renamed. Within the
  tab's folder (the repository, on the Git page) the watch is on the folder directly in it, with
  all it holds, so everything there can be renamed; the tab's folder itself and those above it,
  or above an open file outside it, can't be until the tab, page or file closes. In a tab on a
  very large folder (the home folder, a drive), showing a nested folder or file watches all of
  the folder directly in it: its changes elsewhere are dropped, but not for free, and a burst too
  big for Windows to report reads the open folders again, at most once a second.
- bash with `erasedups` in `HISTCONTROL`: a command repeated straight away is reported without its
  text, as bash's history then looks the same as when `ignorespace` or `HISTIGNORE` left one out,
  which must stay hidden.
- Git page sizes: at most 10,000 changed files are listed, and a diff over 8 MB isn't shown
  (the file can still be staged whole). The diff has no syntax highlighting.
- Git page changed-text highlight: removed and added lines are paired in order within a block,
  so a line moved or inserted in the middle of the block pairs with the wrong partner (and
  usually gets no highlight, being unlike it). When a pair's differing middle is too long to
  compare (over 250,000 token pairs, or past a budget for the whole diff), only its common
  start and end count as kept: by words the pair then usually gets no highlight (too unlike),
  by characters all of the middle shows as changed.
- Git page commits: staging, discarding and committing are never stopped (git killed
  halfway would leave `.git/index.lock` behind) and can't be cancelled: a hook that never
  ends keeps the page busy until it does. Signing that needs a passphrase prompt (GPG, SSH)
  can't be answered from the app: it fails, or waits while a GUI pinentry is pending. The "missing identity" hint reads
  git's English message only. Unsent messages are kept per repository while the app runs, not
  across restarts. No amend, sign-off or "stage all and commit".
- Git page discard: an untracked file is deleted for good, not moved to the trash, and its
  folder stays even when that leaves it empty. Discard all refuses when more than 10,000 files
  changed, and deletes only the untracked files its confirmation counted. Hunks and single lines can't
  be discarded yet.
- Git page branch switching: local and remote-tracking branches only (no tags, commits or
  detached HEAD, no new branch); a remote branch whose name a local branch already uses for
  something else can't be checked out from the page. The question before a switch counts busy
  tabs as the busy-close warning does, and a busy tab whose folder isn't known isn't listed; a
  branch checked out in another worktree is asked about before git refuses it. A switch has no
  timeout and can't be cancelled. A checkout typed in a terminal, or made from another app
  instance, shows in the other tabs of that working tree only on their next output, title
  change or hook event, or when they are selected.
- Git page merge conflicts are listed (`!`) but can't be resolved, discarded or staged by line
  on the page. No key opens the page (the title bar button does).
- The GitLab token is kept per instance URL: tokens of URLs no longer set stay in the system
  credential store until removed by hand there (Remove token removes only the current URL's).
  On Linux the token needs a Secret Service (GNOME Keyring, KWallet) over D-Bus: without one
  the token can't be saved, and it is never written to a file instead.
- GitLab Test connection: the proxy comes from `ALL_PROXY`/`HTTPS_PROXY`/`HTTP_PROXY` and
  `NO_PROXY`, else on Windows from the system's manual proxy setting (its per-protocol `https=` or
  `http=` entry, and its bypass list); a PAC/WPAD file (automatic configuration) is not
  followed, and a proxy asking for NTLM or Kerberos authentication is not supported.
  Redirects are never followed (the token would go
  with them): a URL that redirects reads "redirects to ...". Results last for the run and
  are kept per URL, so going back to an earlier URL shows its earlier result. A test replaced
  by a newer one (a token saved during a test) still waits for its request to end in the
  background, up to its 15 s timeout, without showing it.
- GitLab project picker: it lists the first 50 projects a search finds (most recently active
  first) with no "more" row: type to narrow. A pasted URL must be of the GitLab URL set (the
  token is that server's). A subscribed project's path is refreshed only when a search lists it.
- Merge request lists: a project lists at most 2,000 open merge requests (20 pages of 100);
  pages are followed through GitLab's `X-Next-Page` header. "Mine" is matched by the token's
  user id, so a merge request you opened under another account lists in To review. Ages and
  "Updated HH:MM" are recomputed only when the page redraws (a refresh, a key, a click), not on
  a timer. A `Retry-After` given as a date (not seconds) waits 60 s.
- Merge request alerts: any note by someone else counts as a comment, bots and CI included unless
  listed in "Ignore comments from". Two instances checking at the same moment can both toast the
  same alert, and an entry lost to a write racing another instance's alerts once more. Alerts come
  only at each check (every "Check every" minutes), and nothing alerts while the app is closed (what
  changed meanwhile alerts at the next
  start). Who moved a merge request out of Draft isn't known: you doing it on someone else's alerts
  you too. Nor is who pushed: your own push to someone else's merge request you commented on or
  approved alerts "To re-check". "No open threads" needs GitLab to say who resolved the last thread;
  the last open one deleted, not resolved, also says it when someone else resolved the one before.
  An approvals request answered 403/404 once reads as nobody, so the approvals alert again after it.
  A failed pipeline retried keeps its id, so failing again stays silent; one the token's user may
  not see never alerts. Only the pipeline of the last commit at each check counts: one that failed
  and was replaced between two checks doesn't alert. Note times are kept to the second. A merge
  request past a project's first 2,000 alerts as opened once newer ones close and it enters the
  list. Pressing Refresh or changing the settings at the very moment a check is saving drops its
  alerts. If `merge_requests.json` cannot be read (permissions), checks and read marks are skipped,
  with a log warning, until it can; a "To re-check" or threads dealt with found by a skipped check
  alert only once that merge request is read again: updated, a thread you wrote in open, or the app
  restarted. A missing or broken file counts as nothing seen. Once all your threads are resolved,
  one reopened shows only when the merge request's update time changes. Threads dealt with need
  GitLab to say who resolved them and when.
- What blocks a merge, and "Ready to merge": before GitLab 15.6 only conflicts and the pipeline
  show, never "Ready to merge" nor its alert. GitLab gives one reason at a time, so another may
  follow once it is fixed. It works the status out when asked, so what shows can be one check late:
  until then the last words stay, or nothing shows once a pipeline they were about has passed. One
  that became ready and was blocked again between two checks doesn't alert, nor does a push whose
  pipeline started and passed between two checks. Without the number of missing approvals (Community
  Edition) it says "Approval missing".
- Only notify me of merge requests I review: GitLab doesn't say who assigned a reviewer, so making
  yourself one also alerts "You were asked to review". Being removed and asked again between two
  checks, or asked for a new review while still a reviewer, doesn't alert. On a server that sends no
  reviewers, others' merge requests never notify with the switch on.
- Merge request reminders: a Draft marked ready on GitLab before 14 (other note text: "unmarked
  as a Work In Progress") counts "ready for" from the creation time, so a long-open Draft
  readied today reminds at once. So may one you are made a reviewer of late: GitLab doesn't say
  since when you are one, so it counts from the ready time too. Reminders come only at checks
  while the app runs (one due while it was closed comes once at the next check). The delays
  count nights and weekends. Due times
  compare GitLab's times with this computer's clock, so a clock off by hours reminds early or
  late; the age in a reminder's text is fixed when it shows. A merge request whose comments
  couldn't be read yet (first check after a failure or a 429) reminds at a later check. A
  state that ends and returns with the same start time (a thread resolved, then open again)
  shows its old clock again without a new reminder, and gets its stop or snooze back. A snooze
  ends by this computer's clock; one that ended while the app was closed reminds at the next
  check.
- Merge request checkout ("Check out the merge request's branch first"): a merge request from a
  fork isn't checked out (its branch is in another project; an error toast says so): check it
  out yourself, turn the switch off, or turn on "Run in a separate worktree", which takes forks. The
  branch is always fetched from the `origin` remote, whatever remote points at the project. A fetch
  needing a password, a passphrase or an unknown host's confirmation fails instead of asking (ssh in
  batch mode); `GIT_SSH` alone (no `GIT_SSH_COMMAND` or `core.sshCommand`) keeps ssh as configured,
  without batch mode; PuTTY's `plink` gets `-batch` and TortoisePlink nothing (an `ssh.variant`
  override isn't read). A branch whose local copy has diverged from `origin` is refused before
  switching (an error toast says so, nothing changes, no tab opens): reconcile it yourself. A second
  run in the same folder is refused while the first checks out or asks, but only within one app
  instance.
- Merge request worktrees ("Run in a separate worktree"): ignored files (dependencies, build output,
  `.env`) and submodules' contents aren't in a worktree. An agent may ask to trust each new folder.
  `origin` must be the project itself, not a fork of it: the merge request's number is looked up
  there. A fetch has the checkout's limits above, and so has a second run (one app instance). While
  your own branch is being rebased in another working tree, git refuses it to the worktree. A
  worktree whose folder is gone is made again; if it was only renamed or moved, the old folder then
  shares git's state with the new one, so put it back first when it has uncommitted changes. An
  older version of the app writing `merge_requests.json` drops the list of the worktrees made.
- Removing merge request worktrees: only those of subscribed projects, while the page is on, and
  only the ones the app recorded and marked when it made them (not those made by a version without
  the removal). Tabs of another app instance, other programs, and a tab whose shell doesn't report
  its folder (cmd.exe) gone there with `cd` aren't seen. Kept without a word, until removed by hand
  (`git worktree remove <folder>`): one with a submodule fetched or files in a submodule's folder, a
  locked one, one with another worktree of the repository in it, one with files marked
  `--skip-worktree` or `--assume-unchanged`, one with references of its own (`refs/worktree`), one
  with a junction in place of a tracked folder, one with a folder that can't be read, one whose
  merge request GitLab no longer shows (asked again every hour). Commits left behind on a detached
  HEAD in it, on no branch, go with its reflog. A bare repository in an ignored folder isn't
  recognized, and goes with it. On Windows, git deletes what a junction leads to when a program
  makes that junction while git removes the worktree. The links to folders are taken out first, so a
  removal git then refuses leaves the worktree without them. A worktree whose folder is gone is only
  forgotten: git may still list it until `git worktree prune`. When the app is closed during a
  removal that a program in the folder then stops halfway, nothing says that part of it is left.
- Merge request count: it shows only after the first check of each run, and a merge request opened
  in another instance leaves this one's count at the next check. Your own new merge requests never
  count until someone else comments, their pipeline fails or they become ready to merge. Merge
  requests first seen by a version without the count count as opened. A comment counts once the
  merge request's comments are read (the check after its update).
- System notifications of merge requests: the app can't know when the system refuses them (turned
  off for the app, Focus, no daemon), so nothing says so. Linux needs a notification daemon; a newer
  one doesn't replace the older there, none is withdrawn when you are back (clicking one whose toast
  is gone only brings the app forward), on Wayland a click may not bring the window forward, and a
  desktop that shows notification texts as plain text may show `&amp;` for a `&` in a name.
  Windows shows a generic icon, keeps the registry key
  `HKCU\Software\Classes\AppUserModelId\Bowarp.AgentWorkspace` after the app is removed, and a
  taskbar pin made before the switch was turned on may show a second button. macOS needs a bundled
  app. After the app quits, a click does nothing.
- Merge request review states: any note by someone other than the author counts as a reviewer's,
  bots and CI included unless listed in "Ignore comments from" (a bot's comment moves a merge
  request out of "Waiting for review", unless you are one of its assigned reviewers).
- Ignore comments from: whole usernames only, no wildcards (a project's access token bot has its
  own username, to list too). A thread left out can still block merging on GitLab while it is open.
  Adding a user whose thread was the last open one on yours can toast "No open threads" once.
  Removing one can bring a dot back, and the next comment's toast counts their unread ones too;
  removing the author of a merge request you reviewed can toast "To re-check" for an earlier reply.
  An approval GitLab gives no time for (no `approved_at`, and its "approved this merge request" note
  not found) shows "Approved by you" until it is removed, whatever is pushed after it, and doesn't
  mark what came before it read. Approvals are read
  with the comments, mostly once the merge request was updated (GitLab's approval note updates it);
  an instance or project answering the approvals request with 403/404 shows none. Pushes come from
  diff versions: a rebase or a force-push counts as a push (To re-check) even when nothing changed.
  Only the first 2,000 threads and versions of a merge request are read (20 pages of 100). A state
  that couldn't be read shows "State unknown" until the next check reads it. Others' Drafts are
  never read (they are hidden). Your own merge requests are read at every check (4+ requests each,
  as resolving a thread or a pipeline ending may not change their update time), others' once
  updated or once you became or stopped being a reviewer, and at every check while a thread you
  wrote in is open (3+ requests each).
- A merge request's agent prompt (Run <prompt>, A) checks only this machine for the agent: from
  a remote tab the item is disabled when the agent isn't installed here, although the tab would
  open on the host, and the Windows `.cmd` check doesn't apply to the host. A one-word Claude
  Code prompt equal to one of its commands (`update`, `mcp`…) runs that command. Invisible
  Unicode in a GitLab value (direction overrides, zero-width spaces) isn't refused, so the menu
  label may read differently from what the agent gets.
- A subscribed project's folder is a folder on this machine: there is no project folder on a
  remote host, so with one set the run opens here even from a remote tab, and remote tabs are
  neither suggested nor matched for the tab's group. The folder is used as typed (no `~`), a
  relative one from the app's working directory. Suggestions and checks are made when Settings
  show and when the subscriptions or folders change, not when a tab changes folder meanwhile.
  An origin written `host:path` without a user (scp form) isn't recognized as the project.
