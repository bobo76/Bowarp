# Agent Workspace

A terminal workspace for running Claude Code, Copilot CLI and shell sessions side by side, with
per-tab agent status. Feature spec: [docs/features.md](docs/features.md). Backlog:
[planning/backlog.md](planning/backlog.md). Known limitations:
[docs/known-limitations.md](docs/known-limitations.md).

## Install on Windows

Run `agent-workspace-windows-x64-setup.exe` from the latest GitHub release. It installs per user
(no admin prompt) into `%LOCALAPPDATA%\Programs\Agent Workspace` and adds a Start Menu shortcut.
Run a newer setup to upgrade: it closes the app and overwrites that folder, so a taskbar pin keeps
opening the current version. The release zip is still there for a portable copy.

## Install on Linux

Unpack `agent-workspace-linux-x64.tar.gz` from the latest GitHub release and run its installer
(per user, no sudo):

```
tar -xzf agent-workspace-linux-x64.tar.gz
agent-workspace-linux-x64/install.sh
```

It puts the binaries in `~/.local/opt/agent-workspace` (linked from `~/.local/bin`), plus the
desktop entry and icons under `~/.local/share`. Run a newer tarball's `install.sh` to upgrade in
place, so a dock pin keeps opening the current version. `install.sh --uninstall` removes it.

## Build and run

On Ubuntu, install the Rust toolchain via `rustup` and the GPUI build dependencies (Vulkan,
X11/Wayland, fonts):

```
sudo apt install build-essential pkg-config libvulkan-dev libwayland-dev libxkbcommon-x11-dev \
  libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev libssl-dev clang cmake
```

Build the whole workspace first: `agentws-hook` must sit next to the app binary, or agent
status is disabled: the app then shows a warning that stays until closed ("Agent status is off:
..." with the cause) and quiet Claude Code tabs read "Status unavailable".

```
cargo build
cargo run -p agent-workspace
```

The first tab runs a shell by default. To start with an agent or in another folder:

```
cargo run -p agent-workspace -- [shell|claude|copilot] [project-dir]
```

A folder that doesn't exist (or is a file) opens the tab in the home folder, with a warning
naming it until dismissed. Unknown arguments, or a first tab that cannot start (its program
and, for a shell, the fallback shell too), never close the app: the window opens on the empty
state with the error above its buttons (the usage for bad arguments; Retry and Open settings
for a failed start, Retry focused), and the launcher buttons open in the requested folder.
With restored tabs, bad arguments show as an error toast instead. Any tab opening clears the
error. The same messages are printed to stderr.

Clippy, rustfmt and cargo-deny checks, locally and in CI: [docs/code-quality.md](docs/code-quality.md). Building and
testing on a Windows machine, natively (Visual Studio Build Tools) or as a Linux build (Docker or
WSL): [docs/linux-build-on-windows.md](docs/linux-build-on-windows.md).

## Tabs

The `+` button above the tab list opens a new tab with one of the supported shells (Bash, Zsh,
Fish, PowerShell) found on `PATH` (the default shell first, see [Settings](#settings)), Claude
Code or Copilot CLI; agents that are not installed are listed but disabled. New tabs start in the
selected tab's folder and open right below it (below a pinned tab: first after the pinned tabs);
with no tab open, they start in the last closed tab's folder, at the end of the list. The tab
named on the command line goes after the restored ones.

A restored Claude Code tab that had a conversation when the window closed starts a new one and
asks in a bar above the terminal: **Resume it** restarts Claude Code with `--resume <id>` on that
conversation (its id comes from the hooks, so it is that tab's conversation, not the folder's
latest), **Start new** keeps the new one; typing a prompt answers Start new too. Unanswered, the
question comes back at the next start. If Claude Code no longer has the conversation, a new one
starts and a warning says so. Copilot CLI tabs always start a new session.

Closing the last tab keeps the window and its groups: the terminal area shows "No open tabs"
with a button per program of the `+` menu, in the same order (the default shell first; Tab and
Shift+Tab move between them, Enter or Space opens one), and the file explorer hides until the
next tab. Closing the window works as usual; at the next start the groups come back and the
default shell opens as the first tab.

Remote hosts (see [Remote hosts](#remote-hosts)) follow the local programs in the `+` menu, one
submenu each, with the host's default shell, Claude Code and Copilot CLI, and named after it
("Shell (box)") until the program sets a title. They start in its home folder, or in the
selected tab's folder when that tab runs on the same host. **Open in folder…** asks for a
folder on the host and what to run there (Shell, Claude Code or Copilot CLI), offering the
selected tab's folder on that host, else your last answer for it (saved in the host's
`last_folder` and `last_program` in `settings.json`); an empty folder is the home folder.
With a remote tab selected, the `+` menu's first entry and its agents open on that tab's
host, in its folder, and say so ("Claude Code · box"); shells picked by name open on this
machine. Connecting takes a moment: a "Connecting to <host>" toast shows meanwhile, and the
tab opens once the session runs there. When it can't start (ssh's own message, e.g. a host it
can't resolve or a key it refuses), an error toast says why and stays until dismissed. Each
submenu ends with the host's server state as last known this run (as on the settings page)
and **Check server**.

| Keys | Action |
|---|---|
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+Alt+Left / Ctrl+Alt+Right | Back / forward through the tabs selected before (also the ← → buttons in the sidebar header) |
| Ctrl+` | Switch with the last tab selected (press again to switch back) |
| Ctrl+1..9 | Select tab 1..9 |
| Ctrl+Shift+T | New tab with the default shell, in the selected tab's folder (no tab: the last closed tab's, at the end) |
| Ctrl+Shift+D | Duplicate the selected tab: same program, its folder (also in the tab menu) |
| Ctrl+Shift+W | Close the selected tab (or the Settings, Git or Merge Requests row while it is selected); nothing with no tab |
| Ctrl+Shift+B | Hide or show the sidebar (also the title bar button) |
| Ctrl+Shift+S | Search tabs (shows the sidebar if hidden) |
| Tab or Down (in the search field) | Move the keyboard into the tab list: Up / Down / Home / End select tabs, Enter, Esc or Tab go to the terminal (clearing the search; see Search and attention) |
| F2 (in the tab list) | Rename the selected tab; the list gets the keyboard back afterwards. In the terminal, F2 goes to the program |
| Ctrl+Shift+\| | Hide or show the file explorer (also the title bar button; the key that types `\|`) |
| Ctrl+Shift+G | Show the Git page on the selected tab's repository; again, back to the tab (Cmd+Shift+G on macOS; also the title bar button) |
| Ctrl+Shift+M | Show the Merge Requests page; again, back to the tab (Cmd+Shift+M on macOS; also the title bar button) |
| Ctrl+Shift+P | Command palette: run an action or go to a tab by name (Cmd+Shift+P on macOS); again, close it (see Command palette) |
| Ctrl+Shift+A | Go to the next tab needing attention; with none, the next one that is Ready for review |
| F11 | Full screen on or off, also from a dialog (F11 is not sent to the program; on Linux the window manager applies it). Quitting in full screen starts maximized next time |

## Terminal

| Keys | Action |
|---|---|
| Ctrl+Shift+C, Ctrl+Insert | Copy the selection |
| Ctrl+Shift+V, Shift+Insert | Paste |
| Ctrl+V | Paste; when the clipboard holds no text (a copied image), sends Claude Code its paste-image key (Alt+V on Windows) and any other program `^V` |
| Ctrl+Shift+F | Search terminal output and scrollback |
| Ctrl+Shift+Y / Ctrl+Shift+N | Allow / deny a program's clipboard write (while its notice shows) |
| Enter / Shift+Enter (in terminal search) | Next / previous match, wrapping around |
| Esc (while terminal search is open) | Close search and return to the terminal |
| Shift+PageUp / Shift+PageDown | Scroll the history by a page |
| Click a link | Open it (use Ctrl/Cmd+click when the program tracks the mouse) |
| Right-click | Terminal menu (Shift+right-click when the program tracks the mouse) |

Pasting text with a line break asks first ("Paste 3 lines? They will run as commands.", with a
preview) when the program hasn't turned on bracketed paste: each line break then reaches it as
Enter, so the lines would run at once (cmd, a nested shell, `cat`). Shells that bracket pastes
(bash, zsh, fish) take the paste without a question. Enter pastes, Esc cancels.

Ctrl+C, Tab and Shift+Tab always go to the program. When a program tracks the mouse (Claude
Code does), clicks and the wheel go to it; hold Shift to select text locally. On Linux a
selection is also copied to the primary selection, and middle-click pastes it. A wheel notch
scrolls 2 lines on Linux, and X11 touchpad scrolling is slowed the same way (Windows uses the
system's lines-per-notch setting).

When a program writes the clipboard or the primary selection through the terminal (OSC 52,
e.g. tmux or vim), a notice above the terminal shows the text's size and a preview,
and the write waits: Allow applies it, Deny drops it, and "Always for this tab" applies it and
every later one until the tab closes. A newer write replaces the waiting one; a background tab
with a waiting write shows Needs attention. Settings → Terminal → Clipboard → **Clipboard
writes from programs** (`clipboard_writes`: `ask`, `allow` or `deny`) can instead allow or deny
every OSC 52 write in every tab without asking; Deny also overrides "Always for this tab".
Programs such as Claude Code and Copilot CLI can also write the system clipboard directly,
especially on Windows. Those native writes bypass the terminal and cannot be blocked by this
setting, even with Deny selected.

Terminal search matches literal text, ignoring case, across the current screen and retained
scrollback, including soft-wrapped lines. All visible matches are highlighted, with the active
match in a different color and its position shown as, for example, `3 of 17`. Enter and
Shift+Enter (or the arrow buttons) scroll to the next and previous matches. Each tab keeps its
own search; Ctrl+Shift+F refocuses it and selects the query for replacement. Closing search
removes highlights without resetting the scroll position. Results update as output arrives
and the terminal resizes. Search cannot retrieve output already evicted from scrollback or
transcript text held internally by a program; alternate-screen programs search their current
screen.

Right-clicking the terminal opens its menu: Copy (only with a selection), Paste (asking first
like the keys), Select all, Search and Clear scrollback, each with its shortcut when one is
bound. On a link it starts with Open link and Copy link (a file link copies its path). The
selection stays. Select all and Clear scrollback have no default key; bind one with
`SelectAll` / `ClearScrollback` (see Keyboard shortcuts). When a program tracks the mouse, the
right button goes to it; Shift+right-click opens the menu.

Links in the output are underlined in blue with a hand cursor on hover. Click to open a URL
(`http`, `https`, `ftp`) or an OSC 8 hyperlink in the browser, or a file path or `file://` URL
naming a file in the file viewer. When a program tracks the mouse, ordinary clicks go to it;
hold Ctrl (Cmd on macOS) to open a link instead. OSC 8 hyperlinks count only for `http`,
`https`, `ftp`, `mailto` and `file`, as their text need not show where they go. Paths are
resolved from the tab's folder (`~/` from home) and are links only when the file exists;
`src/foo.rs:42` or `src/foo.rs:42:7` opens the file at that line, in its raw view. A link the
program wrapped onto the next line counts as one.

When the program exits, a bar below the terminal says so, with its exit code (the terminal
gives up the bar's height, so no output is hidden); the history stays readable until the tab
is closed or restarted, and the cursor is hidden. **Restart** on the bar, Enter in the
terminal or "Restart" in the tab menu starts the same program again in the tab, with the
arguments it was opened with, in its last folder (a remote tab on its host); the tab keeps its
name, color, group and place, and the scrollback is cleared (Claude Code and Copilot CLI start a new conversation). When Claude Code or Copilot CLI quits, the tab instead starts the default shell in
the agent's last folder and becomes a shell tab (icon, status, saved as a shell); the agent's
output is not kept.

## Command history (bash, zsh, PowerShell tabs)

Settings → Terminal → Command history has three switches, all on by default and applied live
(`command_history`, `history_popup`, `inline_suggestions`; missing or non-boolean means on).
Command history off stops recording commands (memory and `history.jsonl`) and turns off the
popup, suggestions and last-command saving and offering; the shell's own history, folder
tracking, agent status and busy-close warnings are unaffected, and stored data is kept. History
popup off: no panel and Up goes to the shell (recording continues). Inline suggestions off: no
dimmed text, and Right, End and Tab go to the shell. Both need Command history and show disabled
without it, keeping their value. "Clear history" and "Clear saved session commands" (with a
confirmation) delete the stored history and each tab's saved last command; nothing is rerun.

| Keys | Action |
|---|---|
| Right / End | At the end of the command line: accept the dimmed suggestion |
| Up | Open the history popup (instead of the shell's own Up history) |
| Up / Down, Page Up / Page Down | Move through the popup |
| Typing, Backspace | Edit the command line; the popup lists the commands that still match |
| Enter, Tab | Put the selected command on the prompt, replacing the typed text (not run) |
| Delete | Remove the selected command from the selected shell's history (under "All": every shell's) and from `history.jsonl` |
| Alt+letter | Switch the popup to the shell chip with that underlined letter (again: the next chip with it) |
| Esc | Close the popup |

Commands run in any bash, zsh or PowerShell tab are kept per shell with their folder and time in
`history.jsonl` in the config folder (latest use per shell wins, newest 2 000 per shell). The
shell is the tab's launcher (Bash, PowerShell, Windows PowerShell, Git Bash, each WSL distro),
so a PowerShell tab doesn't suggest bash commands. While you type, the newest command of the
tab's shell starting with the typed text that ran in the tab's current folder shows dimmed
after the cursor (else the newest from any folder). The popup lists the commands containing
the typed text (all of them on an empty prompt), each with its folder: those run elsewhere
first, then, below a thin rule and next to the prompt, those whose latest use ran in the tab's
current folder (that exact folder, not its subfolders), newest at the bottom of each group. It
selects the bottom row (the newest command run here, if any); click one to put it on the
prompt. Remote tabs, whose folder isn't local, list by recency only. It opens on the tab's
own shell; when other shells have commands, its header shows a chip per shell plus "All"
(each command once, at its newest use), and Alt + the chip's underlined letter or a click
switches between them. Commands saved by earlier versions have no shell and show only under
"All". Commands starting with a space
are not kept, nor bash commands that bash keeps out of its own history (`HISTCONTROL`,
`HISTIGNORE`), nor PowerShell lines that PSReadLine's `AddToHistoryHandler` keeps out of its
history (by default those mentioning a password, token or secret); these are not saved as the
last command either. Up still goes to the program in full-screen programs (`less`, editors), while a
command runs, in Claude Code and Copilot tabs, and in shells without integration (fish, cmd,
WSL shells other than bash, shells started with their own arguments other than Git Bash and
WSL distros).

On restart, an integrated bash, zsh or PowerShell tab (including Git Bash and bash in WSL)
offers its last non-trivial command at its first empty prompt, dimmed with a fainter "last
session" hint when space allows. Right or End accepts it; Tab keeps shell completion, and Enter
never runs the suggestion. Any other line action, including opening HISTORY, dismisses it
for that session. cmd, agent tabs and shells without integration do not offer it.
Commands beginning with `exit`, `logout`, `clear`, `cls`, `reset`, `ls`, `ll`, `dir`, `pwd`,
`cd` or `history` (ignoring case), or with PowerShell's `Clear-Host`, `Set-Location`, `sl`, `cd..`,
`cd\`, `Get-ChildItem`, `gci`, `Get-Location`, `gl`, `Get-History` or `h`, do not replace the saved
command. Private/unrecordable commands are never
saved. Saving to `tabs.json` is queued immediately when a command starts, without a debounce
delay; one background writer saves snapshots in order. A crash can lose an in-flight or queued
update, including a deletion. Deleting a command from HISTORY also forgets it in the tabs of
the selected shell (every tab under "All"). Normal window close waits for pending saves and a
final snapshot before releasing ownership of the saved tabs; guest instances never write them,
and say so in a notice that stays until closed. Opening, closing, renaming, pinning, moving,
grouping and coloring tabs (and collapsing groups) are saved at once, so a crash keeps them.
On Unix, every write makes `tabs.json` owner-only (`0600`); on Windows it inherits the profile
folder's permissions.

These tabs start with a small script that loads your own `~/.bashrc` / zsh startup files /
PowerShell profile and then marks the prompt (OSC 133); the scripts live in `shell-integration/`
in the config folder. zsh reads your `.zprofile` and `.zshrc` itself, from your own `ZDOTDIR`.
The marks carry a per-session token, so output that merely contains such marks (a file you
`cat`, a remote shell over ssh) is not tracked. The bash, zsh and PowerShell scripts also define
`claude` and `copilot` (unless switched off), which run the agent in place (below). bash needs
4.4 or later; PowerShell needs PSReadLine. Git Bash's login shell gets the script too, which
then loads your login files (`/etc/profile`, then `~/.bash_profile`) instead of `~/.bashrc`; so
does a WSL distro whose login shell is bash (it reports Linux folders as
`\\wsl.localhost\<distro>\...`). cmd gets no script: its `PROMPT` (yours, else `$P$G`) is
prefixed with a mark that reports the folder and puts it in the title, so cmd tabs get the
folder but no history and no Running status.

The scroll bar sits in the right margin and shows while you scroll or hover it. Drag the
thumb, or click the track to jump there. It is hidden when there is no history, as on a
full-screen program's screen.

## Tab rows

Each row shows the session icon, the title, and below it the git branch (when the folder is a
repository) or the folder. The folder follows `cd` in a shell (Linux; other platforms show the
launch folder for now).

The badge on the icon shows the status. Hover a row for a moment to see its card: the status,
a remote tab's host (its name from Settings → Remote hosts, else its ssh destination),
the full folder, the branch, the program's title, the session kind and, in a repository, the
lines added in the working tree (`+N`: changes to tracked files from `git diff HEAD` plus new
files not yet added and not ignored, refreshed at most every 5 s). Below it the card lists the
first 8 changed files (a letter as in `git status`: M modified, A added, U untracked, D
deleted, ! conflicted, with `+added −removed`); click one to open it in the tab's file viewer.
No card opens while a tab
is dragged, a name is edited, or a menu or dialog is open; a card hidden that way comes back
after the pointer leaves the row and hovers it again.

While a Claude Code or Copilot CLI agent runs subagents, its row shows their count after the
name: a blue number, orange while one waits for you, the same with the list out or folded in.
Their list shows under the row: each subagent's description (or its type) with a spinner, or a
warning mark while it waits for a permission or an answer. Click the chevron or the number to
fold the list in or out (per tab, not saved). A
subagent shows from its `SubagentStart` hook to its `SubagentStop`; the tab keeps its own status
(Idle once the main turn ends, even while background subagents work).

Appearance → Tab hover card controls the card and its Status, Location, Changes, Changed
files, Program title and Session kind pieces (all on initially except Changed files). The tab
name and Ctrl+number shortcut always remain. Program title appears when a custom name hides
it. Changed files lists the changed files under the `+N` line, each clickable to open; it
needs Changes and doesn't keep the card shown alone. Turning the card off disables, but
remembers, the piece switches; turning every piece off also hides the card. Changes off
skips `git diff`; Status off stops the card's clock. Group cards are unaffected.
Appearance → Group hover cards (on) turns the cards beside group headers off (a collapsed
group still shows its status); Activity animations (on) off makes the Running badge and a
working spinner static and starts no animation timers. Both apply live and are
saved as `group_hover_cards` and `activity_animations` (missing or non-boolean means on).

### Copilot permission and question status (CLI 1.0.105)

Copilot CLI integration is tested against **1.0.105** (`npm install -g
@github/copilot@1.0.105`; `copilot --version` must report that version). Disable its automatic
updates with `COPILOT_AUTO_UPDATE=false` when reproducing these checks.

Each new Copilot tab mounts its own app-owned plugin with the supported
`--plugin-dir <directory>` option. The plugin registers `PermissionRequest`, `Notification`,
`PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `SubagentStart` and `SubagentStop` as
direct `exec` command hooks, and `agentws-hook` forwards them to that tab's local status
socket (`SubagentStart` arrives without an event name; a payload with a subagent and a parent
id is read as one). A permission request is
**Waiting for permission**; a question (`ask_user`, reported as an `elicitation_dialog`
notification) is **Waiting for your reply**. Copilot sends most events in the PascalCase/
snake_case payload, but `PermissionRequest` in its camelCase one (`hookName`), which
`agentws-hook` also reads. Working and Idle still come exclusively from terminal progress
reports. Copilot keeps reporting progress every 5 s while it waits, so repeated progress
leaves Waiting in place; the next tool hook (the user answered) or removed progress (the turn
ended) clears it. Reports retain their I/O observation times so queued older progress cannot
hide a newer request. Copilot emits permission hooks before its approval rules, so an
automatically approved request can briefly report Waiting too.

Bowarp never installs or writes hook configuration into the user's `~/.copilot` or repository.
The per-tab plugin files live in the app's private runtime directory and are removed when
the session exits or its tab closes. Startup removes plugin directories left by processes
that are no longer running; live instances and unrelated files are retained. User settings,
authentication, hooks and plugins are retained. A missing helper,
an unwritable runtime directory, disabled hooks or sandbox-blocked hook
keeps the existing progress-only fallback (Working/Idle, no reliable Waiting).

Verified API sources: installed CLI **1.0.105** `--help` lists `--plugin-dir`, and its native
plugin loader accepts this manifest and these `exec` hooks with no warnings; a live session
logged each payload. See GitHub's [plugin reference](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-plugin-reference)
(`hooks` component and read-only `--plugin-dir` mounts) and
[hook reference](https://docs.github.com/en/copilot/reference/hooks-reference)
(PascalCase payloads and direct executable hooks).

Manual validation pending: README checks 6–9 on Windows and Wayland, including two
simultaneous Copilot tabs, permission denial, disabled hooks and unchanged user configuration.
Checked on Ubuntu X11 with a live Copilot: a background tab's question and permission prompt
stay Waiting, Ctrl+Shift+A reaches them, and answering returns the tab to Working. Automated
tests cover plugin generation, payload parsing, argument ordering, tab routing,
request-to-Waiting and progress recovery.

### Copilot mode extension

The optional Copilot CLI extension adds `Mode: Interactive`, `Mode: Plan` or `Mode: Autopilot`
to the tab's hover card. Mode is independent of activity: progress reports still determine
whether Copilot is working. This requires a Copilot CLI version exposing the extension SDK's
`session.rpc.mode.get()` and `session.mode_changed` event (available in 1.0.103).

Install it user-wide from this checkout in PowerShell:

```powershell
$destination = Join-Path $HOME '.copilot\extensions\bowarp'
New-Item -ItemType Directory -Force $destination | Out-Null
Copy-Item .\crates\app\copilot-extension\extension.mjs, .\crates\app\copilot-extension\bridge.mjs $destination
```

With a custom Copilot configuration directory, use its `extensions\bowarp` folder instead.
On Linux, copy those same two files into `~/.copilot/extensions/bowarp/`. No npm install is
needed: Copilot supplies its SDK. Restart Copilot to discover the extension. A project-local
extension with the same name takes precedence over the user-wide one.

Build and restart Agent Workspace before opening a new Copilot tab. It provides the local
pipe, tab session ID and `agentws-hook` path to the extension via `AGENTWS_PIPE`,
`AGENTWS_SESSION` and `AGENTWS_HOOK`. Outside those tabs the extension does nothing; it does
not change Copilot's mode or add agent tools. Delivery or SDK errors appear in the extension
log. Remove the two installed files to uninstall it.

Run the extension's tests with `node --test .\crates\app\copilot-extension\bridge.test.mjs`.

| Badge | Status |
|---|---|
| blue; a Copilot tab, or a Claude Code tab with a custom name (which hides its animated title), also shows a turning blue ring before the title (still with Activity animations off or on a software-rendered GPU) | Working |
| orange, plus a warning triangle before the title | Needs attention |
| green with a check | Ready for review: finished while you were on another tab (until you select it) |
| green | Idle |
| teal, pulsing for the first 10 s | Running: a command typed at the prompt of a bash, zsh or PowerShell tab has run for half a second (not an agent running in place, which shows its own status); the card shows it and how long it has run (`Running for 2:14`, ticking while the card is open; no pulse on a software-rendered GPU) |
| light grey | Recent output (shell or Copilot) |
| none | No recent output |
| none | Status unavailable (agent status off): a quiet Claude Code tab while the status hooks could not start |
| grey hollow ring | Exited with code 0 |
| red with a cross | Exited with a nonzero code, or without one; the card says `Exited (3)` or `Exited (no exit code)` |

Ready for review marks an unread Working-to-Idle transition, not confirmation that the
agent's work is correct. Selecting the tab acknowledges it and restores Idle; a turn that
finishes in the selected tab stays Idle. The tab menu's "Mark as ready for review" puts it
back on an Idle agent tab you glanced at, the selected one included, without a notification;
it lasts until you next select the tab. New Working or Needs attention reports replace
the unread status. The sidebar, tab hover card, group totals and completion toast use the
same status; there is no extra completion notice. When an agent running in place in a shell
tab exits, a pending Ready for review stays until you select the tab.

Claude Code runs no hook when you interrupt it, so Esc or Ctrl+C sent to a Working or Waiting
Claude Code tab (spawned or run in place) shows Idle at once, without a toast or Ready for
review; its next hook sets the status again.

A tab whose program rings the bell (BEL: Copilot, scripts, anything without status hooks)
while you are on another tab shows Needs attention until you select it. Claude Code tabs with
hooks, and Claude Code running in place in a shell tab, ignore the bell, since their hooks
already report it.

An agent can also run in place in a bash, zsh or PowerShell tab: `claude` or `copilot` typed at
the prompt starts with the tab's status hooks and gets the status, attention, toasts and mode of
a tab from the `+` menu. While it runs, the row shows the agent's icon and the hover card names
both ("Claude Code in bash"); when it exits, the tab is a shell tab again with its earlier title
(a command after it on the same line, as in `claude; make`, shows as a running shell command),
and it is saved, restored and duplicated as the shell. One-shot runs (`claude -p`, `--version`,
`--help`, subcommands such as `claude mcp` or `copilot login`), runs whose input or output isn't
the terminal (`claude -p hi | less`), Claude runs with your own `--settings`, and `command
claude` or `\claude` run the program unchanged. An alias of your own that starts with the agent
(`alias claude='claude --dangerously-skip-permissions'`) gets the status too; other `claude` /
`copilot` aliases and functions of your own are kept as they are; to give them the status, start
the agent in them after the agent mark, with the hooks: `printf '\e]133;N;aw=%s;agent=claude\a'
"$__agentws_token"; command claude --settings "$AGENTWS_CLAUDE_SETTINGS"` (Copilot:
`agent=copilot`, `ConEmuANSI=ON command copilot --plugin-dir "$AGENTWS_COPILOT_PLUGIN"`); the
status then lasts until the command line ends. In PowerShell, `claude` and `copilot` are
functions that run the program PowerShell finds on PATH (`claude.exe`, or npm's `claude.ps1` /
`claude.cmd`); the same runs are left unchanged (pipeline input such as `'hi' | claude -p`
included), the exit status stays in `$LASTEXITCODE`, and an alias of your own that points at
the agent (`Set-Alias claude C:\tools\claude.exe`) gets the status too, running its target.
Other aliases and functions from your profile are kept; to give them the status, start the
agent in them after the agent mark, with the hooks:
`[Console]::Write("$([char]27)]133;N;aw=$__agentws_token;agent=claude$([char]7)"); claude.exe
--settings $env:AGENTWS_CLAUDE_SETTINGS @args` (Copilot: `agent=copilot`,
`$env:ConEmuANSI = 'ON'`, `copilot.exe --plugin-dir $env:AGENTWS_COPILOT_PLUGIN`). To run
the program unchanged, type its file name (`claude.exe`,
`claude.cmd`) or `& (Get-Command claude -CommandType Application -TotalCount 1)`.
Settings → Terminal → "Agent status for agents typed at the prompt" (on by default) turns
this off: shells started afterwards don't get the `claude` and `copilot` wrappers, so typed
agents run unchanged, without status, and your own aliases are left alone; shells already
running keep what they started with.

Background Claude Code and Copilot tabs, and agents running in place in a shell tab, show an
in-app toast when they need attention, finish a turn, or exit (an unsuccessful exit includes
its code when available; for an agent in place, the shell exiting mid-run counts as its
exit). An attention toast
says what the agent waits for: "Waiting for permission", "Waiting for your reply", or "Needs
attention" after a bell; hovering its text shows the key that goes to the next tab needing
attention (nothing while that action has no key). Background means the terminal is hidden:
another tab is selected or Settings is shown, not just that the keyboard is in another pane.
Repeated status reports, titles and output do not repeat the toast. Click a toast to select
its tab, expanding its group; click its close button to dismiss it without switching tabs, or
let it disappear automatically. A newer notice for the same tab replaces the previous one.
There is no sound or OS notification.

When any tab, the selected one included, turns Needs attention or Ready for review (or its
agent finishes a turn) while the window is not the active one, or while the Settings, Git or
Merge Requests page shows, the window asks the system for attention once: the taskbar button
flashes on Windows, the window is marked urgent on X11 (nothing on Wayland). Activating the
window clears it. It follows the In-app notifications switch.

The window title names what it shows: "<tab name> — Agent Workspace" (the name the sidebar
shows), "Settings — Agent Workspace" or "Git — Agent Workspace" while those pages show, plain
"Agent Workspace" with no tab open. While N tabs need attention (the selected one included,
Ready for review not counted) it starts with "(N) ", whatever the notifications switch says.

A tab's name and folder take the row's whole width; its `⋮` and `×` buttons show over their end
while the pointer is over the row (and while its menu is open), the selected row included; they
are not shown while the tab is being renamed.
Right-click a row or use its `⋮` button for the tab menu: "Mark as ready for review" (only on an
Idle Claude Code or Copilot tab, also one running in place: puts back the green check, like an
email's "mark as unread", until you next select the tab), duplicate (Ctrl+Shift+D), pin (pinned tabs stay at the top
and are spared by "Close other tabs" / "Close tabs below"), copy branch name / pane title / working
directory, rename (F2 in the tab list; Enter keeps, Escape cancels, an empty name goes back to
the program's title), "Reset name" (only on a renamed tab: back to the program's title, such
as the agent's own name for the conversation), move up / down, close, and a color marker.
"New group with tab" and "Move to group" put tabs in groups.

Closing a busy tab asks first: one where a shell command or a program started at the prompt
(such as vim) still runs, or whose agent is Working or waiting for an answer. Closing several
tabs (a group's, other tabs, tabs below) or the window asks once, listing every busy tab.
Close (Enter) goes ahead, Cancel (Escape) keeps everything open. Idle prompts, idle agents
(also one running in place in a shell tab) and exited programs close without a question. The
question is a safeguard, not a notification: no setting turns it off.

## Command palette

Ctrl+Shift+P (Cmd+Shift+P on macOS) opens the command palette under the title bar, over the
sidebar and the terminal, from anywhere in the window but a dialog; the same key closes it.
With nothing typed it lists the tabs (sidebar order, the selected one checked, a triangle on
those needing attention) and then the actions of the Keyboard page with their key. Typing
keeps the rows matching every word typed, in any order, as letters in order but not
necessarily together ("nt" finds "New tab"), best match first: a tab by its name or group, an
action by its label or its settings-file name (`ToggleExplorer`). Matched letters show bold.
Actions that can't apply are left out: the terminal's while Settings, Git or no tab shows,
Copy without a selection, Paste on an exited tab, Allow / Deny clipboard write without a held
write, the explorer and Git rows while those features are off. After the actions come the
commands the selected tab's menu offers now, with the menu's labels (Pin tab or Unpin tab,
"Move to group: Backend" for each other group, New group with tab, Remove from group, Copy
branch name, Restart, Mark as ready for review, Close other tabs, ...); Duplicate, Rename and
Close tab are among the actions already.

Up / Down, PageUp / PageDown move the selection; Enter or a click runs it. The palette closes
first and the keyboard goes back to what had it (the terminal, a page, the sidebar's search
field), where the action runs; a terminal action runs on the selected tab's terminal. A tab
is selected as a sidebar click would, keyboard on its terminal. A tab menu command runs as from
the tab menu, with the same questions (Close other tabs on a busy tab). Rename tab and New
group with tab show the sidebar if hidden and edit the name there. Esc or a click outside
closes the palette with the keyboard back where it was. A dialog a shortcut opens over it
(Ctrl+Shift+W on a busy tab) leaves the palette open, and the keyboard returns to its field
when the dialog closes.

## Search and attention

The "Search tabs..." field above the list (Ctrl+Shift+S) keeps the tabs whose name, title,
folder, branch or group name contain every word typed, ignoring case. Groups holding a match
show expanded while searching (their headers do not collapse until the search ends). Enter
selects the first match and clears the search; Escape clears it and returns to the terminal.
Up in the field selects the previous match (wrapping around) and keeps the keyboard in the field;
Enter then keeps the tab moved to.

Tab or Down in the field moves the keyboard into the tab list, as one stop:
it starts on the selected tab, or on the first row when the selected tab is not shown. In the
list, Up / Down select the previous / next tab shown (wrapping around) and Home / End the first
/ last, scrolling to it; with no search, tabs in collapsed groups are skipped, and tabs the
search hides always are; a match inside a collapsed group is listed and choosing it expands the
group. The selected row shows a focus ring while the list has the keyboard. While the Settings
page shows, the list starts on the Settings row (ring included) and the page stays; the first
Up / Down select the tab entering would have started on, and Enter, Escape or Tab give the
keyboard to the Settings page. Otherwise Enter, Escape or
Tab gives the keyboard to the terminal and clears the search, as in the field; Shift+Tab goes
back to the field, keeping it. Clicking a row still gives the keyboard to the terminal. These
list keys are fixed (not on the Keyboard settings page).
F2 in the list renames the selected tab (not while the ring is on the Settings row); Enter or
Escape in the name editor gives the keyboard back to the list (to the terminal when the rename
hides the tab from the search), while clicking elsewhere keeps
the name (if you changed it) and leaves the keyboard where the click put it. Its key can be changed ("Rename tab"
on the Keyboard settings page); it only works while the list has the keyboard.
Selecting a tab the search hides (Ctrl+1..9, Ctrl+Tab, the attention jump) also clears it.

While a tab other than the selected one needs attention, a warning button with the number of
those tabs shows next to the search field. It and Ctrl+Shift+A go to the next tab needing
attention after the selected one; when no other tab needs attention, they go to the next tab
that is Ready for review. A tab in a collapsed group is revealed.

## Groups

Click a group header to collapse or expand it; a collapsed group shows how many of its tabs
need attention, are working, run a command, or are ready for review. Selecting a tab in a collapsed group
(Ctrl+1..9, Ctrl+Tab) expands it. New tabs open right below the selected tab, in its group. A tab
without its own color shows its group's color. Groups stay when their last tab leaves.

Hover any group header for its tab count and Working, Waiting and Ready for review totals, including
zero totals for an empty group. Counts cover the whole group even while searching. The card
does not show individual tabs or run a timer, and is suppressed while dragging a tab.

The group menu (right-click the header or its `⋮` button): rename, collapse, move up / down,
close its tabs, ungroup (the tabs stay, the group goes; "Delete group" when empty), color.

Drag a tab row to move it: the upper or lower half of a row drops above or below it, in that
row's block (dropping among pinned tabs pins it); the upper half of a group header drops above
the group, the lower half into it; the space below the last row drops at the end, ungrouped.

Drag a group header to move the group with its tabs: it drops above another group's header,
above or below an ungrouped tab, or at the end. Groups never go among the pinned tabs or into
another group, so those rows show no drop line.

## File explorer

The file explorer (Ctrl+Shift+|, the title bar button next to the sidebar toggle, closed with
its `×`) sits between the sidebar and the terminal and shows the selected tab's folder; it
follows tab switches and `cd` (off Linux, in bash, zsh and PowerShell tabs only: their script
reports the folder at each prompt). Folders come first, then files, sorted by name, dotfiles
included. Click a folder to expand or collapse it (each root keeps its own expanded folders);
click a file to open it in the file viewer. Expanded folders refresh when their content changes.
Folders are read in the background: one that takes a moment (a large folder, a network share
or a WSL path) shows a "Loading…" row until its entries come.
In a git repository, entries git ignores (such as `target/` or `*.log` in `.gitignore`) and the
`.git` folder are dimmed, as is everything inside an ignored folder; they dim a moment after
the folder shows, once git answers. The order doesn't change, and nothing is dimmed outside a
repository or when git isn't installed. Files that differ from HEAD are colored like their
change (modified yellow, new green, conflicted red), and so are the folders holding them; the
colors follow a moment after a file is written.

The folder-with-an-arrow button in the explorer's header ("Parent folder (cd ..)") moves a
shell tab to the folder above the tree's, and the tree follows. zsh and PowerShell change
folder through a key binding of their script, keeping a half-typed line and redrawing the
prompt; other shells get a typed `cd` line. It is disabled while a command runs in the tab
(bash, zsh and PowerShell tabs, whose script reports it: `cd` would be typed into the
program), at a filesystem or drive root, and in Claude Code and Copilot tabs, whose tree shows
the session's own folder.

Right-click an entry for its menu: New file (in the entry's folder; Enter or clicking elsewhere
creates it, Escape cancels), cd to directory (shell tabs, at the prompt), Open in new tab (the
default shell), Open in new tab with (a submenu: Claude Code or Copilot CLI), Reveal in file
manager, Rename, Delete (asks first, then moves the entry to the system trash: the Recycle Bin or the
desktop's trash; where there is none, as on a network mount or a WSL path, it asks again
before deleting for good), Copy path, Copy
relative path (from the explorer's root). cd and the Open in new tab entries use the folder
itself, or a file's parent folder. Deleting a file, or a folder holding it, closes it in every
tab's file viewer; a warning says so when unsaved edits are lost with it.

## File viewer

A file clicked in the explorer (or a path Ctrl+clicked in the terminal) opens in a panel right
of the terminal (closed with its `×`). Each tab has its own: selecting a tab shows the file it
had open, or no panel. Drag the divider on the panel's left edge to resize it (the panel keeps
at least 240 px, the terminal 480 px, about 60 columns, unless the window is too narrow for
both); double-click it for the default 45% of the space the sidebar and explorer leave. The
width is the same in every tab, follows window resizes and is saved in the settings file.

Markdown, JSON, SVG and Gherkin (`.feature`) have two views, picked in the panel's header:

- **Rendered**: Markdown as a formatted page, whose links to other files open them in the
  panel (folders in the explorer, web links in the browser); JSON laid out one member per
  line, colored, with fold arrows by the line numbers (hover them) to collapse an object or
  array. Keys keep their order and values stay as written. JSON that doesn't parse shows the
  error's line and column above the source, editable: once fixed and saved, it is laid out.
  SVG drawn as an image. A Gherkin feature as a page: the Feature's tags, title and
  description, each Rule as a heading, then a card per Background (tinted apart) and Scenario
  or Scenario Outline with its tags, title, description and steps (keyword in bold, one per
  line); tables as tables, doc strings (after a step) as code blocks (colored when their content type is a
  language the viewer knows), an Outline's `<placeholders>` as code and its Examples inside
  its card. Comments are left out. A `# language:` header picks the spoken language's
  keywords, named above the page when not English. A file with an unknown language, or no
  Feature line, shows its source, editable, under a note saying why; once fixed and saved, it
  is shown as a page.
- **Raw**: the file as written, colored and editable.

Other files open in the raw view only, colored for JSON, JavaScript, TypeScript (and TSX),
Markdown, TOML, YAML, Rust, Bash and Python, plain otherwise. Images (PNG, JPEG, GIF, BMP, WebP,
ICO, TIFF) are drawn fit to the panel, never larger than their own size, with their pixel size
in the header; one that does not decode (AVIF is not supported) shows "The image could not be
read." Files over 2 MB, other binary files and files that aren't UTF-8 are not shown.

The header's overflow menu provides Save (enabled for unsaved edits) and, for Markdown, JSON,
SVG and Gherkin, checked Raw/Rendered choices. The existing mode buttons and Ctrl+S still work.

| Keys | Action |
|---|---|
| Ctrl+S | Save the file (a `●` after its name marks unsaved edits) |
| Ctrl+F | Search the rendered Markdown or Gherkin page (click in the page first); again: back to the field with the query selected |
| Enter / Shift+Enter | Next / previous match, wrapping around (in the search field) |
| Alt+C / Alt+W | Match case / whole word on or off (in the search field) |
| Esc | Close the search bar and go back to the page (in the field or the page) |

Search (rendered Markdown and Gherkin pages only so far; on a Gherkin page card titles, steps,
tables and doc strings) shows a bar under the header: the query, "N of M" (or "0 matches"),
previous / next, close, and the "Aa" (match case) and "W" (whole word) toggles at the field's
right end, both off by default. Every match is tinted in the page with the terminal palette's
search colors, the current one stronger, and scrolled to when it is off screen. A one-line
selection in the page becomes the query. The bar stays while you work in the terminal (Esc
there is the terminal's); the Raw view, a feature file that becomes unreadable on reload,
another file or closing the panel closes it, and a reload on disk change searches the new text
again without scrolling. Each tab's panel keeps its query and toggles until it closes; they are
never saved.

Opening another file, closing the panel or the tab with unsaved edits asks "Save changes?"
(Save, the default, Discard or Cancel); closing the window asks once for every file with
unsaved edits (Save all / Discard / Cancel). A save that fails or is cancelled cancels. When
the file changes on disk (an agent edits it), the panel reloads it where it was scrolled to,
unless it has unsaved edits, which are kept.

## Git page

The branch button in the title bar (before the pull-request button) or Ctrl+Shift+G (Cmd+Shift+G on
macOS; rebindable on Settings → Keyboard) opens the Git page in place of the selected tab, on the
selected tab's repository when it is in one, and adds a Git row under the tabs, like the Settings
page; the pages take turns. Select a tab to go back, select the row to return (to the repository it
showed), and close the row with its × or Ctrl+Shift+W. Ctrl+Shift+G again while the page shows goes
back to the tab; clicking the button again while the page has the keyboard does too. The **Git
page** switch (Settings → Git) turns the page off.

The header's repository picker lists every repository the open tabs are in, sorted by name
(ignoring case); the page opens on the selected tab's. Next to it, the current branch's button
opens the branch picker (also `B` in the file list or the diff), and a Refresh button reads the
status again. The page refreshes by itself when the index, HEAD or a changed file's folder
changes.

Drag the edge between the list and the diff to resize the list (170 to 680 px; a narrow window
narrows the list first, the diff keeping 320 px); double-click it for the default width. The
width is saved (`"git_list_width"` in settings.json).

- **Commit box** (top of the list): a message that grows to six lines, then scrolls, and a
  Commit button, enabled once something is staged and the message has text. Ctrl+Enter
  (Cmd+Enter on macOS) commits; Enter adds a line. The repository's hooks run. On success the
  message empties and git's summary shows; on failure git's message shows and the message
  and staged files are kept. Each repository keeps its own unsent message while the app runs.
- **Staged Changes / Changes**: each changed file with its status letter (M modified, A added,
  D deleted, R renamed, C copied, T type changed, U untracked, ! conflicted); a file changed
  on both sides is in both. A name too long for the list ends in "…": hover it for the full
  path. Hover a file for + (stage) or − (unstage),
  or a group header for Stage all / Unstage all. Click a header to fold its group. In
  Changes, the ↶ button (on a file, or Discard all on the header) throws away unstaged
  changes after a confirmation naming what is lost: a tracked file goes back to its staged
  content (what is staged is kept) and an untracked file is deleted, permanently. Ignored
  files and merge conflicts are left alone.
- **Diff** (right): the selected file's diff for its group, staged or unstaged; an untracked
  file shows as all added. Each hunk header has Stage hunk / Unstage hunk on hover. Click a
  changed line to select it, Shift+click or drag for a range, Ctrl+click to add or remove one;
  a "Stage N lines" bar then shows at the top right, and right-clicking offers the same.
  Scroll bars show at the right and bottom while the diff is taller or wider than the pane;
  a long line scrolls sideways with Shift+wheel, a trackpad or the bottom bar, its line numbers
  with it. Another file starts at the top left.

- **Switching branches**: the branch picker lists the local branches, then the
  remote-tracking ones (Remote, without `origin/HEAD` and the branches a local branch already
  tracks), the current one checked; type to filter, Enter or a click switches, Esc or a click
  outside closes it. A branch checked out in another worktree is marked so (git refuses it). A
  remote branch is checked out as a new local branch of its name tracking it; when a local
  branch of that name tracks something else, nothing runs and the page says so. The working
  tree must be clean: with any staged, unstaged, untracked or conflicted file the picker says
  so above its filter, and choosing a branch only shows "Commit or discard your N changed
  files first"; nothing is stashed or discarded. When a tab in that working tree is busy (an
  agent working or waiting, a command running) or a file viewer has unsaved edits of a file in
  it, "Switch to x anyway?" lists them first (Switch / Cancel). Afterwards git's message shows,
  the page reads the status again and every tab re-reads its branch. The repository's hooks
  run, and a switch is never stopped (the Refresh button spins while it runs).

The page only changes the index and makes commits; discarding and switching branches are the
actions that change your files.

| Where | Keys | Action |
|---|---|---|
| Page | Tab / Shift+Tab | Move between the commit message, the file list and the diff |
| Commit message | Ctrl+Enter | Commit |
| Commit message | Esc | Back to the file list |
| File list | Up / Down | Move between files |
| File list | Space | Stage or unstage the selected file |
| File list | `S` / `U` | Stage / unstage the selected file |
| File list | `R` | Discard the selected file's unstaged changes (asks first) |
| File list, Diff | `B` | Open the branch picker |
| Diff | Up / Down | Move between changed lines |
| Diff | Shift+Up / Shift+Down | Extend the selection |
| Diff | `S` / `U` | Stage / unstage the selected lines (else the cursor's line) |
| Diff | Shift+S / Shift+U | Stage / unstage the cursor's hunk |
| Diff | PageUp / PageDown, Home / End | Scroll |
| Diff | Esc | Clear the selection, then back to the file list |

## Merge Requests page

The pull-request button in the title bar (between the branch button and the gear) or
Ctrl+Shift+M (Cmd+Shift+M on macOS; rebindable on Settings → Keyboard) opens the Merge Requests
page in place of the selected tab and adds a Merge Requests row under the tabs; it takes turns
with the Git and Settings pages. Select a tab to go back, select the row to return, and close
the row with its × or Ctrl+Shift+W. Ctrl+Shift+M again while the page shows goes back to the
tab; clicking the button again while the page has the keyboard does too. The **Merge Requests
page** switch (Settings → Merge Requests) turns the page off.

Until it is connected (no GitLab URL, no token stored for it, or a credential store that can't be
read), the page says so with **Open GitLab settings** (also Enter), which opens Settings on the
Merge Requests page. Connected with no project subscribed, it says so with **Subscribe to projects**
(also Enter), which opens the project picker. Once projects are subscribed, the page lists their
open merge requests in two sections: **Mine** (yours, Drafts included with a Draft label) and **To
review** (everyone else's; their Drafts are hidden, counted on a muted line), each with its count.
In each section the merge requests are grouped under a header per project (its path and count). A
row shows the title with its review state at the right (an icon and its text), then the !iid, the
author (To review), its reviewers when **Show reviewers** is on ("Reviewer: Bob", "Reviewers:
**you**, Bob", "Reviewers: **you** and 2" or "Reviewers: 3"; hover it for their names), who approved
it ("Approved by you", "Approved by 2" or "Approved by you and 2"; hover it for their names) and the
age since the last update ("updated 3 d"; hover it for the created and updated dates). "Approved by
you" isn't repeated there when the review state says it and nobody else approved.
States in Mine: "N threads to address" (open threads where you didn't write last),
"Waiting for review" (nobody else commented or approved yet), "Waiting on reviewers" (you answered
in every open thread), "No open threads". They are followed by what blocks the merge, or "Ready to
merge" (see below). In To review: "Waiting for review" (nobody but the author commented or approved
yet, or you are one of its reviewers on GitLab and didn't, whoever else did), "To re-check" (since
your last comment, the author pushed or answered in a thread you wrote in, or all the threads you
wrote in were resolved, by anyone, or answered by the author; when you approved since that comment,
only a push counts), "Waiting on author" (you commented, nothing since), "Reviewed by others"
(others commented or approved, you didn't and aren't one of its reviewers), "Approved by you" (your
approval stands and nothing calls you back). Withdrawing your approval counts as never having given
it; one that a push removed leaves "To re-check".
"To re-check" and "Waiting on author" are followed by how many of the threads you wrote in are
resolved ("To re-check · 3 of 5 resolved"), when you wrote in one that can be resolved; so is
"Approved by you" while one of them is open.
Comments by the users of **Ignore comments from** (Settings → Merge Requests) count in no state,
alert, dot or reminder. A thread one of them started is left out too, unless someone besides them
and the merge request's author wrote in it: it then counts as that person's. Their approval still
shows and alerts, but isn't a review; their pushes, the threads they resolve and their own merge
requests count as anyone's.
In Mine the state is followed by one thing that blocks the merge, what to fix first ("Waiting for
review · Conflicts"): "Conflicts", "Rebase needed", "Pipeline failed", "Pipeline running", "Pipeline
must pass" (none passed), "Changes requested", "2 approvals missing", "Threads to resolve" (unless
the state says that threads are open), "Blocked by another merge request" or "Merge blocked"
(another reason); else by "Ready to merge", never on a Draft nor while the pipeline runs or after it
failed. Hover it for every known reason. It is in color when you can act on it, muted when it waits
on others. While GitLab works it out again (after each merge into the target branch), the last one
stays, but one about the pipeline goes once the pipeline has moved on.
"State unknown" means its comments couldn't be read; it is read again at the next check.
The first state of each section and "To re-check" stand out in color. Each section lists first the
project whose merge request waits on you most (ties by path), and in each project what waits on you
first (in Mine the threads to address, then what blocks the merge that you can act on and those
ready to merge), then the longest waiting (least recently updated). With **List merge requests I
review first** on, To review puts the projects with a merge request you are a reviewer of before the
others, and those merge requests first in their project. A click on the row or on the **Open in
browser** button before its title, or Enter, opens it in the browser and marks it read for the
alerts; right-click offers Open in browser (the same), Copy link, a **Run <prompt>** for each
agent prompt set for its state (see below), and on a merge request already reminded of (see the
reminders below) **Snooze** and **Stop reminding**.
A merge request with something new (see the count below) has a green dot at the left of its button,
like a tab Ready for review, and its project header one after its count; opening it or **Mark as
read** (right-click, shown only then; it doesn't open the browser) clears it. Up/Down, Home/End and
PageUp/PageDown move through both sections; **M** marks the selected one read; **S** and **X**
snooze or stop its reminders; **A** runs its agent prompt. The header shows "Updated HH:MM" (the
last good refresh), **Refresh** (also R) and **Projects** (also P, the same picker). A failed
refresh keeps the last lists under a banner naming the error, with Retry; Refresh and Retry show a
spinner while a refresh runs (half a second at least), and another click or R then does nothing. A
project that fails alone (deleted, no access) is named there while the others list. A rejected
token stops checking until the URL or token changes or you refresh.

**Run <prompt>** (or A, or **Run** on its toast) starts an agent on the merge request with the
prompt set for its state in Settings → Merge Requests → Agent prompts, e.g. `/gitlab-mr-review !112`
on one waiting for your review: a new agent tab opens below the selected tab, in its folder (on its
host when remote), and is selected, with the keyboard on its terminal; with a folder set for the
merge request's project (Settings → Merge Requests, Subscribed projects) it opens in that folder on
this machine: below the selected tab when that tab is in the same git repository (same top folder: a
linked worktree is another one, except those the app made for its merge requests), else after the
tabs of that repository in the group of its first tab in the sidebar (a collapsed group expands),
else below the selected tab. A folder that no longer exists opens nothing and an error toast names
it; the page stays behind its sidebar row. With **Check out the merge request's branch first** on
(Settings → Merge Requests → Agent prompts), a run in a project's folder first fetches the merge
request's branch from `origin` (never asking for a password or passphrase; given up after a minute)
and switches to it there as the Git page's branch picker does: a new local branch tracking it, else
the existing one, fast-forwarded. A static "Checking out <branch>…" toast shows meanwhile and the
tab opens only once the branch is checked out. Busy tabs or unsaved files in that working tree are
asked about first, as for a switch; uncommitted changes (never stashed or discarded), a failed
fetch, a local branch of that name tracking something else or that diverged from `origin` (nothing
is switched), a merge request from a fork or a folder outside any git repository open no tab and
show an error toast with the reason (A again retries).

With **Run in a separate worktree** on (same settings, used instead of the checkout), a run in a
project's folder opens in a git worktree of its own for the merge request, so uncommitted work in
that folder stays as it is and blocks nothing: `mr-<iid>` in a folder named after the repository's
main folder and beside it (`C:\dev\app` gives `C:\dev\app-worktrees\mr-112`), in the same subfolder
when the project's folder is one. One you review, or one from a fork, gets the merge request's head
without a local branch (fetched from `origin`, forks included); your own gets its branch, like the
checkout, or opens where that branch is already checked out, as it is. Its tab goes with the
project's tabs. A static "Preparing the worktree of !112…" toast shows meanwhile. A second run
reuses the worktree and first brings it to the merge request's current head, after a question when a
busy tab or an unsaved file is in it. Uncommitted changes in it, commits of its own that are neither
pushed nor on a branch (also when its folder is gone: the toast names the commit and how to keep
it), an ignored file the new head would overwrite, a failed fetch, or something else already at that
place open no tab and show an error toast with the reason; nothing is ever stashed, reset or
discarded. A new worktree has no ignored files (dependencies, `.env`).

Once the merge request is merged or closed, the app removes the worktree it made by itself, at a
check for merge requests, and the `-worktrees` folder once empty. **Ignored files in it (`.env`,
build output, dependencies) are deleted with it**; a local branch stays. It is kept, and tried again
at later checks, while a tab or an open file of this window is in it, or while it holds uncommitted
changes (untracked files included), commits of its own that are neither pushed nor on a branch, an
unfinished rebase, merge or bisect, or another git repository; the first time such work keeps it, a
toast says why and where it is. Links to folders in it (a `node_modules` joined to another one) go,
never what they lead to. When a program is using it, part of the folder may stay: a toast says so
once, and you delete the rest. Nothing is ever forced. To keep a worktree, lock it
(`git worktree lock <folder>`).

The prompt is the agent's launch argument (Claude Code's prompt, Copilot CLI's
`-i`), submitted once the agent is ready (after a folder-trust question, if any); it is used once,
never saved in `tabs.json` nor reused by Restart or Duplicate. A merge request's values holding a
control character, or a prompt starting with `-`, aren't run (an error toast); on Windows an agent
started through a `.cmd`/`.bat` script refuses a prompt holding `" % & < > ^ |`. With the agent not
installed the menu item is disabled, toasts have no Run and A shows a warning. The app knows no
skill: the prompt is yours.

Several prompts can apply to one of your own merge requests, e.g. with threads to address and a
failed pipeline, even while its row only says "Conflicts". The menu then has one Run per prompt set,
in the order of the settings (threads, conflicts or rebase, failed pipeline, ready to merge), and A
runs the first one. The same prompt set for several that apply is offered once, at its first place.

The lists are checked every few minutes (**Check every**, Settings → Merge Requests), off the UI
thread, from the app's start, whether the page shows or not; never while the switch is off, no URL
or token is set, or no project is subscribed. Refresh restarts the interval, and when GitLab answers
"too many requests" the next check waits as long as it asks. A merge request's comments, pushes (for
its state) and approvals are read again only once it was updated since the last check, or once you
became or stopped being one of its reviewers, or **Ignore comments from** changed; those where a
thread you wrote in is open are read at every check, and so are your own merge requests, with their
pipeline and whether they can be merged. The stored token is read once per run: at the app's start
while the switch is on and a project is subscribed (on Linux a locked keyring asks to unlock then),
else the first time the page or the Merge Requests settings page shows.

Checks alert you with a toast (title: the merge request's title; text: its project and !iid and what
happened): someone else opened a merge request, not a Draft ("Opened by Name"), or moved one out of
Draft ("Ready for review, out of Draft"); someone commented or replied on one of yours, Drafts
included ("Name commented", or "N new comments" since you last opened it; not the users of **Ignore
comments from**), approved one ("Approved by Name", or "Approved by 2") or resolved its last open
thread ("No open threads"); the pipeline of one of yours failed ("Pipeline failed", once per
pipeline, also one your own push started); one of yours became ready to merge ("Ready to merge",
each time it does, whoever made it so, you included; not one already ready when first seen); or the
author of someone else's pushed, or answered in a thread you wrote in, after your last comment, or
pushed after your approval ("To re-check", once until you comment or approve again); or all the
threads you wrote in on someone else's are resolved, by anyone, or answered by the author ("All your
threads are dealt with", or "Your thread is dealt with", also once until you comment or approve
again, and not when you resolved the last one yourself). When one check finds both, only the second
is said, and a later push stays silent. Your own actions never alert otherwise, nor do comments and
approvals on others' merge requests, or an approval withdrawn. One toast per merge request (a newer
alert replaces it), saying all that happened since the last check ("Approved by Name · No open
threads", "Name commented · Pipeline failed", "Approved by Name · Ready to merge"; a comment's
leaves out "No open threads"); more than three in one check make one "N merge requests have news"
toast. Clicking a toast shows the page with that merge request selected (the page alone once it left
the list); it doesn't count as opening it. When A would run an agent prompt on that merge request
and the agent is installed, its toast has a **Run** button (the tooltip names the prompt) that does
what A does without showing the page or marking it read; if A would by then run something else, it
shows the page instead. No toast appears while the page shows in the active window (those alerts are
not shown later) or with In-app notifications off, and none asks the system for attention. A toast
that comes while the window is inactive stays until 10 seconds after you are back in it, counted
again if you leave before. With **Merge request notifications** on (Settings → Notifications, off by
default), alerts and reminders that come while the window is inactive also go to the system's
notifications, with the same words and click (which brings the window forward), silent on Windows;
they never flash the taskbar and are withdrawn with their toast. What was alerted and read, who
approved, the last failed pipeline and whether yours were ready to merge are kept in
`merge_requests.json` in the config folder, re-read before each check, so another instance mostly
doesn't repeat an alert; a project seen for the first time (first start, newly subscribed, another
GitLab URL) is recorded without alerts, and what changed while the app was closed or offline alerts
at the next check. Writing a comment or approving marks everything before it read.

With **Only notify me of merge requests I review** on (Settings → Merge Requests, Reviewers),
others' merge requests alert and remind only when you are one of their reviewers on GitLab, so one
with no reviewer assigned never does; yours notify as usual. Being made a reviewer of one already
listed then alerts too ("You were asked to review"). The lists and the green dots stay the same.
What was left out isn't shown when you turn the switch off, but reminders still due come at the next
check.

Checks also remind you of merge requests stuck on someone (Reminders, Settings → Merge Requests):
someone else's that nobody commented on or approved since it was opened or marked ready ("Reminder:
no review yet, ready for 3 d"), or, when you are one of its reviewers on GitLab, that you didn't,
whoever else did ("Reminder: not reviewed by you yet, ready for 3 d", counted from the same time: a
review by others doesn't end its snooze or stop); one of yours with threads to address ("Reminder:
your turn, Name commented 2 d ago"); someone else's where you wrote in a thread still open and its
author replied or pushed since your last comment (only a push counts once you approved; "Reminder:
Name replied 1 d ago, 2 threads still open"), counted from the first such reply or push: later ones
don't put it off, nor end its snooze or stop. A reminder comes once the reason has lasted **Remind
after**, then again every **Remind again every** while it holds, unless snoozed or stopped; Drafts
never remind. Reminders are toasts like alerts, after the project and !iid, sharing their merge
request's toast, click and the summary ("N merge requests have news or reminders"); in one check an
alert wins over a reminder for the same merge request. A reminder held back (page showing in the
active window, In-app notifications off) still counts as given. A reminder you haven't seen puts an
alarm clock where the green dot goes (the dot wins when both apply), and on its project header when
no row there has a dot; opening the merge request, Mark as read or M clears it until the next
repeat, and snoozing or stopping clears it. A project seen for the first time reminds too (in the
summary toast past three), and one that fell due while the app was closed comes once at the next
check. When each merge request was last reminded, and its snooze or stop, is kept in
`merge_requests.json`.

A merge request reminded of at least once for its current reason offers, on right-click, a
**Snooze** submenu (1 hour, 4 hours, 1 day, 1 week) and **Stop reminding**; with it selected,
**S** opens the same presets as a menu at the row and **X** stops its reminders. Either clears
the clock and the count at once and closes its toast (the green dot stays); its row then ends
with "Snoozed until Fri 14:00" (this computer's time, with the date a week ahead) or "Reminders
stopped" (hidden while Reminders is off). When a snooze ends, the next check where the reason
still holds reminds afresh, the repeats counting from then; a stop lasts until the reason or
its start changes, and a new reason or start forgets either, following the usual delays.
**Resume reminders** (in both menus once snoozed or stopped; X again on a stopped one) undoes it,
the usual timing deciding at the next check.

The Merge Requests row (while it is open) and the title bar button show how many listed merge
requests have something new or a reminder due you haven't seen, as a green check and a number (the
button's tooltip says it in words): someone else's merge request you haven't opened since it
appeared, one with a comment or reply by someone else since you last opened it, yours and others'
alike, one that went "To re-check" or where all the threads you wrote in were dealt with since then,
one of yours whose pipeline failed or that became ready to merge since then, or one with an alarm
clock. It counts each merge request once, whatever the number of comments, and isn't hidden by
In-app notifications nor added to the window title. Opening a merge request (click, Enter or Open in
browser), Mark as read, writing a comment on it or approving it takes it out of the count, as does
snoozing or stopping a reminder-only one; just showing the page doesn't. Nothing new counts at a
project's first sight (its reminders do), and no chip shows at zero.

The project picker lists the GitLab projects you are a member of, most recently active first
(the first 50; typing narrows them). Typing searches GitLab (project and group names) after a
short pause; a pasted
project path (`group/subgroup/project`) or URL of this server (a page of the project, or its
`git@` remote) is looked up directly, so a project you aren't a member of can be subscribed
too. Subscribed projects are checked; Enter or a click subscribes to the selected one or
unsubscribes from it, and the picker stays open. Esc closes it, the keyboard back where it was.

## Settings

The gear button at the right end of the title bar's buttons opens the settings page in place of the
terminal, the file viewer and the file explorer and adds a Settings row under the tabs (the
viewer keeps its file and unsaved edits, the explorer its width and expanded folders; both come
back with the tab); select a tab to go back, select the row to return, and close the row with
its × or Ctrl+Shift+W. The explorer button or Ctrl+Shift+| on the page goes back to the tab with
the explorer shown. The row isn't reopened at the next start.
Clicking the gear again while the page or one of its controls has focus closes the page and
removes its row, returning focus to the terminal. If another pane has focus, the first click
focuses Settings instead.

The search box filters the rows by title, description and keywords. A change saves to
`settings.json` in the config folder at once; "Reset to default" under a changed row (or the
page's reset button) restores the default. "Open settings file" goes back to the selected tab
and shows `settings.json` in its file viewer, creating it first if it doesn't exist (with no tab
open it is disabled: there is no viewer to show it in); opening a
file from the explorer while the page shows also goes back to the tab. A banner on the page says
when the file can't be read (the defaults apply until it is fixed or a change moves it to
`settings.json.bak`) or a change couldn't be saved. The About page shows the version and the
config folder. Its Diagnostics group has the **Performance readout** switch (off by default,
`"performance_readout"`; also the `TogglePerformanceReadout` action, which has no default
key): one line of muted text at the right of the title bar, before the window buttons,
`0 fps · – ms max · 0.3% CPU · 182 MB`. That is this window's frames in the last second
(the readout's own refresh is not counted, so an idle window reads 0), the slowest of them,
this app's CPU as a percent of one core (above 100 % when it uses several) and its resident
memory (working set on Windows), not counting its shells and agents. It refreshes every
second; off, it does nothing.

The Appearance page's Theme dropdown (Dark / Light / Sepia) changes the UI live and persists
the choice (`"ui_theme": "dark"`, `"light"` or `"sepia"` in `settings.json`, default dark).
Light uses warm grey surfaces rather than white, Sepia paper-toned ones with brown accents;
both use darker status colors that read on them.
The Terminal colors dropdown below it sets the terminal's palette in every tab, live:
Match theme (the default; `"terminal_colors": "match_theme"`) uses the Theme's, or Dark, Light
or Sepia whatever the Theme. Colors a program sets itself (OSC 4/10/11) stay. Programs asking
for the background color (OSC 11) get the current one, and new tabs get `COLORFGBG` (`15;0`
dark, `0;15` light). Following the OS theme is not included.

The Appearance page also sets the terminal font: its family (an installed font's name;
empty, or a font that isn't installed, uses DejaVu Sans Mono, Cascadia Mono on Windows) and
size (the slider applies while dragged and saves when released; the file accepts 6 to 72
points). Each tab re-measures its cells and resizes its terminal when it is next shown.

Appearance → Window sets the terminal, sidebar and explorer background opacity and blur, applied live:

- Opacity (`"window_opacity"`, a percent, default 100; the file accepts 30 to 100, the
  slider steps by 5 and saves when released): below 100 % the desktop shows through the
  terminal's default background and padding, sidebar and file explorer, including selected
  and hovered rows. Text, cells a program colored, the selection, the cursor, title bar,
  Settings, file viewer, menus and other overlays stay opaque.
- Background blur (`"window_blur"`: `"none"` (default), `"blur"` or `"mica"`): what shows
  through. On Windows: None, Acrylic (`"blur"`) or Mica, which needs Windows 11 22H2 or
  later (Acrylic is used before). On Linux: None or Blur, on KDE Plasma (Wayland) only;
  elsewhere (GNOME, X11) the opacity still applies and the dropdown is disabled ("Not
  available on this system"). A saved `"mica"` means Blur on Linux. It needs an opacity
  below 100 %.

The Git page sets the Git diff's colors (`"git_diff_colors"`: `"background"`, `"text"`,
`"added"`, `"removed"`, each a hex color `#RRGGBB` or `#RRGGBBAA`). Empty uses the default:
the theme's background and text, `#294A2B` (green) for added and `#693330` (red) for removed.
The added and removed colors highlight the changed text of a changed line; the whole line gets
the same color dimmed (55 % of each channel: `#172918` and `#3A1C1A` by default). "Diff highlight" (`"git_diff_highlight"`: `"words"`, the
default, or `"characters"`) sets how finely: in each block of removed lines followed by added
lines, the first removed line is compared with the first added one, and so on, and a pair that
shares at least half its words gets the parts that differ highlighted. A selected line shows its
color lighter (and twice as opaque). The picker
applies a color live and saves it when it closes.

The Terminal page sets the default shell: the one the `+` menu lists first and Ctrl+Shift+T,
"Open in new tab" and an agent tab that quits open, and the first tab when no tabs are saved.
"Automatic" (the default) is `$SHELL` (Git Bash on Windows, when installed; when `$SHELL` isn't
in the list, Ctrl+Shift+T opens the first shell listed); the list holds the shells found at
startup. Tabs already open keep their shell. One that isn't found gets the automatic shell.
If the first tab's requested shell cannot start but the fallback does, a warning identifies
the requested shell, retains the original failure reason and says a fallback started; it
stays until dismissed.

On Windows the Terminal page's "WSL tabs start in" (`wsl_start_folder`) picks the folder a new
WSL tab opens in. "Home, unless the folder is in the distro" (`home_unless_in_distro`, the
default) starts it in the Linux home folder (`wsl.exe --cd ~`) unless the folder it opens in is
inside that distro (`\\wsl.localhost\<distro>\...` or `\\wsl$\<distro>\...`); "Home"
(`home`) always starts it there; "Current folder" (`current_folder`) keeps the folder, a Windows
one opening as its `/mnt/<drive>` path. A launch whose arguments already pick a folder (`--cd`,
`~`) is left as is. Tabs already open keep how they started; a restored, restarted or duplicated
WSL tab reopens in its last folder when that folder is inside the distro, else as it started.

`settings.json` saves the shell's launcher id, which later per-launcher settings use too:
`bash`, `zsh`, `fish`, `pwsh` (PowerShell 7) on Linux and macOS; `pwsh`, `powershell`
(Windows PowerShell), `cmd`, `git-bash` and `wsl:<distro>` (e.g. `wsl:Ubuntu`) on Windows; the
agents are `claude` and `copilot`. Written by hand, the id's case doesn't matter, and a menu
name (`Zsh`, `Git Bash`, `Ubuntu`) works too.

The Terminal page also shows each agent's executable path and a free-text arguments field.
`claude_args` and `copilot_args` in `settings.json` default to empty. Quotes group words
(for example `--model opus`, `--permission-mode plan` or `--dangerously-skip-permissions`
for Claude; `--mode autopilot`, `--mode plan` or `--yolo` for Copilot). Copilot's mode is
separate from permission bypass. Repeated `--mode` flags use the last value.
`--plan --mode autopilot` starts in Plan (automatic plan approval happens later), regardless
of flag order. Copilot rejects `--autopilot` combined with `--mode` or `--plan`, and rejects
`--plan` with an explicit mode other than Autopilot.
Parsing uses shell-style quoting and backslash escaping,
without variable expansion or executing a shell; quote Windows paths with single quotes
or escape their backslashes. Unmatched quotes prevent launching and show an error.

These words follow the app's own arguments, including Claude's hooks `--settings`; a user
`--settings` is passed through unchanged, even if it overrides the hooks. The + menu and
explorer agent launches always use the current setting (Ctrl+Shift+T still opens the default
shell). Existing, duplicated and restored tabs keep their original argument vector, saved
in `tabs.json`; changing the setting only affects new launches. A merge request's agent prompt
(see [Merge Requests page](#merge-requests-page)) goes before these words on its tab's first
start only: it is not kept.

The Terminal page's "Agent status for agents typed at the prompt" switch
(`typed_agent_status`, on by default) decides whether `claude` and `copilot` typed in a bash,
zsh or PowerShell tab run in place with the tab's status (see Tab rows). It applies to
shells started after the change; tabs already open keep their shell's behavior until they are
restarted.

Hover-card settings are saved as independent booleans, for example:

```json
"tab_card": {
  "enabled": true,
  "status": true,
  "location": true,
  "changes": false,
  "program_title": true,
  "session_kind": true
}
```

Missing or wrong-typed booleans each default to true. Changes apply live.

### Workspace switches

Settings → Workspace has three switches on by default (`restore_tabs`,
`remember_last_command`, `file_panes`; missing or non-boolean means on) and **Restart running
commands** (`restart_running_commands`), off by default. The Git page's
switch (`git_page`, also on) heads Settings → Git, followed by **Git status in tabs and
explorer** (`git_status`, also on).

- **Restore previous tabs** off: the next start opens one fresh default tab, and `tabs.json`
  is neither read nor written (it is kept as it is, so turning the switch on again restores
  those tabs at a later start, until the next save replaces them). Loading takes effect at the
  next start; saving stops at once, and starts again when the switch is turned back on.
  Window size and position, settings and history are separate files and are not affected.
- **Remember last shell command** off: no new last command is captured or saved, and a saved one
  is not offered; saved values already in `tabs.json` are kept, not erased. It needs Command
  history and Restore previous tabs (shown disabled with a caption naming the first one that is
  off, value kept), and showing the suggestion also needs Inline suggestions. Applies live.
  Folder tracking, agent status and busy-close warnings are unaffected.
- **Restart running commands** on: the command each shell tab is still running when the window
  closes (a dev server, a watcher) is saved with the tabs, and at the next start the restored
  tab types it and presses Enter as soon as its shell shows an empty prompt. Typing in the tab
  first, or the shell starting another command, cancels it; with no prompt within 30 s it is
  dropped. Only shells whose integration reports the command line (Bash, Zsh, Fish,
  PowerShell; not cmd), and only commands Command history would record (no leading space, a
  single line). Agent tabs aren't affected (Claude Code keeps its Resume bar). It needs
  Restore previous tabs (shown disabled otherwise, value kept). Off: no running command is saved
  or run; "Clear saved session commands" removes saved ones too.
- **File explorer and viewer** off (applies live): both panes are hidden, the title bar button
  goes and Ctrl+Shift+| does nothing, no folder is scanned or watched and no file loaded, and
  every open file is closed. When a file has unsaved edits, the viewer's Save/Discard/Cancel
  question comes first (one per file); Cancel keeps the switch on. A Ctrl+clicked file link
  asks "Open externally?" and opens the file with the system's application; "Open settings
  file" does the same. The pane widths (`file_viewer_fraction`, `file_explorer_width`) are kept.
  Turned on again, the panes work as before; files closed meanwhile stay closed.
- **Git page** (Settings → Git) off (applies live): the title bar button goes and
  Ctrl+Shift+G does nothing; a shown Git page closes with its sidebar row (the selected tab
  shows again) and no new `git` command runs for it. Commit messages being written are kept while the app runs. Turned on
  again, the button returns; the row comes back when the page is opened.
- **Git status in tabs and explorer** (Settings → Git) off (applies live): tab rows show the
  folder instead of the branch (also on the hover card, and the tab menu offers no Copy
  branch), the explorer drops its changed-file colors and git-ignored dimming, and the hover
  card shows no `+N` or changed files (their switches show disabled, values kept). No `git`
  runs and no branch is read for them; the Git page is unaffected. Turned on again, the
  branch, colors and `+N` are read again.

### Notifications

Settings → Notifications has two switches. The first is **In-app notifications**
(`in_app_notifications`, on by default; missing or non-boolean means on). Off (applies live): no
toast appears when a background tab's agent needs attention, is ready for review or exits cleanly;
the sidebar status, status dots, attention badges and the "(N)" in the window title are unchanged,
no attention request goes to the system, no merge request alert or reminder toasts (see [Merge
Requests page](#merge-requests-page)), and a toast already on screen stays until it hides. An agent
that exits with a nonzero or unknown exit code still shows its toast. Toasts that answer something
you did (save or delete errors, history cleared, failed starts) and the persistent fallback-shell
warning always show.

**Merge request notifications** (`system_merge_request_notifications`, off by default; missing or
non-boolean means off) also sends merge request alerts and reminders to the system's notifications
while the window isn't active (see [Merge Requests page](#merge-requests-page)). They show merge
request titles, on the lock screen too if your system does, and the system must allow notifications
from Agent Workspace. It doesn't depend on In-app notifications, so either can be used alone; with
the Merge Requests page switch off it is disabled, value kept. On Windows, turning it on gives the
app its own taskbar identity: a pin made before may show a second button.

### Merge Requests

Settings → Merge Requests starts with the **Merge Requests page** switch
(`merge_requests_page`, on by default; missing or non-boolean means on). Off (applies live): the
title bar button goes and Ctrl+Shift+M does nothing; a shown Merge Requests page closes with its
sidebar row (the selected tab shows again). The GitLab connection below stays usable. Turned on
again, the button returns; the row comes back when the page is opened.

Below it is the GitLab connection. **GitLab URL** (`gitlab_url`, empty by
default: not connected) is the server's address, self-hosted included; it is saved with
`https://` when no scheme is given, without trailing slashes or anything from `/-/` or
`/api/v4` on. **Personal access token** (a token with the `read_api` scope) is masked, with a
toggle to show it while typing; Enter or leaving the field saves it to the system credential
store (Windows Credential Manager, the Secret Service on Linux, the macOS Keychain) for that
URL and empties the field. The token is never shown back nor written to `settings.json`: once
one is stored the field says so, pasting another replaces it, and **Remove token** deletes it.
Each URL keeps its own token, so changing the URL shows "No token stored" until one is saved
for it. The store is read once per run, when the page first shows (or at the app's start, see
[Merge Requests page](#merge-requests-page)); without a usable store
(Linux without a Secret Service) the field is disabled and names the store's error.
**Connection** → **Test connection** asks the server who the stored token belongs to (read
again from the store, so a token saved by another instance counts): "Connected as Name
(@username)" with the token's expiry date when it has one, or what went wrong (no URL or
token, unreachable, no answer within 15 s, token rejected, missing the `read_api` scope, not a
GitLab server, a redirect). Saving a token tests it once, and Enter in the empty token field
tests the stored one. TLS is checked against the system's certificates (company CAs
included), `HTTPS_PROXY`/`NO_PROXY` are honored (else Windows' manual proxy setting), and
an `http://` URL is warned about: the token travels unencrypted. Results last for the run,
also when leaving Settings; changing the token resets them.

**Subscribed projects** lists the projects subscribed on the current GitLab URL
(`gitlab_subscriptions` in `settings.json`, per server URL, each project by id and path), each
with its folder and a × that unsubscribes at once. The folder (`folder` in the project's entry)
is where the project's agent runs open, or start from with a separate worktree (see [Merge Requests
page](#merge-requests-page)); empty, the selected tab's folder. **Browse…** opens the system folder
dialog (when there is none, as on Linux without a desktop portal, a warning says to type the path).
The line under it says what the folder holds, checked off the UI thread when saved and each time
Settings show, never refusing it: the repository's top folder, or a warning: "Folder not found",
"Not a git repository" (runs open there, below the selected tab), "Its origin is <path>, not this
project" (a fork or mirror) or "It has no origin remote". With no folder set, the open local tabs'
git repositories whose `origin` is the project on this server (ssh or https) are suggested ("Open in
a tab: <folder>", the selected tab's first, "and N others" with all of them in the tooltip) with
**Use** to set it. **Add projects…** opens the project picker (see [Merge Requests
page](#merge-requests-page)), and needs the GitLab URL. A project renamed or moved on GitLab keeps
its subscription and shows its new path once a search lists it. With the Merge Requests page switch
off, the rows and the button are disabled and the subscriptions kept. **Check every** sets how often
the subscribed projects' open merge requests are listed again, 1 to 60 minutes (5 by default;
`gitlab_check_minutes`), disabled with the switch off. **Ignore comments from**
(`gitlab_ignore_comments_from`, empty by default) lists usernames, separated by commas, whose
comments don't count: bots such as SonarQube or CI ("sonarqube, ci-bot"; whole usernames in any
case, an "@" in front allowed; your own is without effect). See [Merge Requests
page](#merge-requests-page). A change checks at once and reads every merge request again; it is
disabled with the switch off, value kept.

**Show reviewers** (`gitlab_show_reviewers`, off by default) says on each merge request's row who
the reviewers assigned on GitLab are, you first and in bold; nothing when nobody is assigned (see
[Merge Requests page](#merge-requests-page)). **List merge requests I review first**
(`gitlab_my_reviews_first`, off by default) puts them, and their projects, first in To review; Mine
keeps its order. **Only notify me of merge requests I review** (`gitlab_notify_my_reviews_only`, off
by default) keeps the toasts and reminders to your own merge requests and those you are a reviewer
of; one with no reviewer assigned doesn't notify. The three are independent, and disabled with the
Merge Requests page switch off, values kept.

**Reminders** (`gitlab_reminders`, on by default) is followed by **Remind after**
(`gitlab_remind_after_hours`) and **Remind again every** (`gitlab_remind_again_hours`), 1 to
168 hours (24 by default each): a merge request reminds once its reason has lasted Remind
after, then again every Remind again every while it holds (see
[Merge Requests page](#merge-requests-page)). Off, no reminder toasts, clocks or counts. With
the Merge Requests page switch off the Reminders switch is disabled (and reminders are off), and
the two sliders are disabled while either switch is off.

**Agent prompts**: **Run with** (`gitlab_prompt_agent`: Claude Code by default, or Copilot CLI, with
its launch arguments from the Terminal page) and one single-line prompt per state where the next
move is yours: Mine's **Threads to address**, **Conflicts or rebase needed**, **Pipeline failed**
and **Ready to merge** (`gitlab_prompt_mine_threads`, `gitlab_prompt_mine_conflicts`,
`gitlab_prompt_mine_pipeline`, `gitlab_prompt_mine_ready`), To review's **Waiting for review**, **To
re-check** and **Reviewed by others** (`gitlab_prompt_review_waiting`,
`gitlab_prompt_review_recheck`, `gitlab_prompt_review_others`). `{iid}`, `{url}`, `{project}` and
`{branch}` are filled in with the merge request's number, link, project path and source branch;
other braces stay as written. Empty (the default): no Run for that state. **Check out the merge
request's branch first** (`gitlab_checkout_branch`, off by default): a run in a project's folder
checks the merge request's branch out there before its tab opens. **Run in a separate worktree**
(`gitlab_run_in_worktree`, off by default): it opens in a git worktree of its own for the merge
request, beside that folder, instead; while on, the checkout switch is disabled, value kept. The app
removes that worktree once the merge request is merged or closed, with the ignored files in it, such
as `.env` and build output. See [Merge Requests page](#merge-requests-page). All are disabled with
the Merge Requests page switch off, values kept.

### Remote hosts

Settings → Remote hosts lists the machines whose shells and agents can open in tabs here
(`remote_hosts` in `settings.json`), through `agentws-server` over ssh
([docs/remote.md](docs/remote.md)). Add host, then fill in its **Name** (shown in the menu;
empty for the host part of the destination), its **ssh destination** (`[user@]host`,
or a `Host` from your ssh config) and, when `agentws-server` is not on the `PATH` of
non-interactive ssh logins there, its **Server program** (e.g. `~/.cargo/bin/agentws-server`).
Each row shows the command connecting runs; Remove host deletes it. ssh must log in without
asking: use a key or an agent. A host without a destination stays on the page but not in the
menu.

A host with a destination starts with its server's state and a **Check** button. Check runs
`agentws-server status` there over ssh (in the background, up to 20 seconds) and shows "Server
running, N sessions" or "Server not running" with the server's version, or what went wrong:
"Unreachable" with ssh's message (all of it in the tooltip), "agentws-server not found" (set
the Server program), "Server too old to report status", "No answer from the server", or a
protocol the app doesn't speak. "Connected" in front means a remote tab's connection to the
host is open. Hosts are checked only when you click Check; results last until the app quits,
a host whose destination or server program changed shows "Not checked" again, and so does a
host a remote tab has connected to since its last check.

**Start** runs `agentws-server start` there: it starts the server in the background, running
until stopped (a server started by a tab's connection exits a minute after its last session
and connection). **Stop** runs `agentws-server stop`: with no session running it stops the
server; otherwise a dialog lists the sessions and **Stop server** ends them (their tabs here
show the exit) and stops it. Start is off while the server is known to run, Stop while it is
known not to; after each the line shows the server's new state.

```json
"remote_hosts": [
  { "name": "Build box", "destination": "me@build-box", "server_program": "" }
]
```

`--remote <host>` on the command line takes a destination or a host's name; for a host not in
the list, the server program comes from `AGENTWS_REMOTE_SERVER`, else `agentws-server`.

A remote tab's row starts its second line with a server icon (before the folder or branch),
and its hover card names the host above the folder, both also while it is Disconnected.

When the connection drops, the host's tabs show Disconnected and their programs go on running
on the server: **Reconnect** (in the banner below the terminal, or the tab's right-click menu)
brings them all back with their screen. A session closed on the server meanwhile offers
**Start new**, the same program in its last folder.

### Keyboard shortcuts

The `"keybindings"` object in `settings.json` changes the default shortcuts key by key: an
action name binds the key (replacing its default), `null` unbinds a default key so it goes to
the program. For example, to get `^V` back for bash's quoted-insert and vim's visual block and
paste with Ctrl+Shift+V only:

```json
"keybindings": { "ctrl-v": null, "ctrl-alt-t": "NewTab" }
```

Keys are written as GPUI keystrokes: modifiers `ctrl`, `alt`, `shift`, `super` (Windows key)
joined by `-` to a key (`a`, `f5`, `tab`, `escape`, `insert`, `pageup`; a capital letter
adds Shift: `ctrl-V` is `ctrl-shift-v`); a space separates the keystrokes of a sequence
(`ctrl-k ctrl-c`). Actions: `Copy`, `CopyOrSend`, `Paste`, `PasteOrSend`, `Find`, `CloseFind`,
`AllowClipboard`, `DenyClipboard`, `SelectAll`, `ClearScrollback` (in the terminal; the last
two have no default key); `NewTab`, `DuplicateTab`, `CloseTab`, `NextTab`, `PreviousTab`,
`SelectTab1` to
`SelectTab9`, `ToggleSidebar`, `ToggleExplorer`, `ToggleGitPage`, `ToggleCommandPalette`,
`SearchTabs`, `NextAttention`,
`ToggleFullScreen`, `TogglePerformanceReadout` (anywhere in the window; the last has no
default key); `RenameTab` (only while the tab list has the
keyboard). `terminal::Paste` and `workspace::NewTab` also
work. An entry that can't be used (an unknown action, a key that can't be read, a value that
is neither a name nor `null`, `null` for a key with no default) is skipped and named in a
banner on the settings page; the others apply. A change applies when the file is read again:
when the settings page opens, when the file is saved in the file viewer, or at the next
change on the page. Ctrl+C, Tab and Shift+Tab bound to a workspace action still go to the
program while the terminal has the keyboard. Tooltips and menus show the shortcuts in use.

The settings page's Keyboard page edits the same object: one row per action with its keys.
Click a key and press the new shortcut to replace it, `+` to add one, `×` to remove one, and
"Reset to default" (or "Reset all" at the end) to go back to the defaults. Recording takes a
single keystroke (plain Esc cancels). Keys that terminal programs use are refused with a toast:
typing keys (letters, Space, Enter, arrows) and Ctrl or Alt plus a letter (Ctrl+D, Alt+B); use
Ctrl+Shift, Super or a key like F5.
A shortcut already in use moves to the new action, and a toast names the action that had it.
Entries the app can't read are left in the file.

## About

The `i` button in the title bar (after the explorer button) shows the version, with the git
commit it was built from when built from a checkout, and a link to the repository. Copy version
copies the whole line for a bug report (or select part of it and press Ctrl+C); Escape or Close
dismisses it.

The version is the workspace `version` in `Cargo.toml`. `scripts/bump-version.sh
[patch|minor|major]` (default `patch`) raises it, refreshes `Cargo.lock` and prints the new
version; it refuses a `Cargo.toml` with uncommitted changes. Features collect under
"Unreleased" in the changelog until a bump (`patch`, or `minor` when a milestone is finished);
a release is tagged `v<version>`.

## Design decisions

- **Quitting an agent:** when Claude Code or
  Copilot CLI exits in its tab with code 0, the tab starts a new default shell in the agent's
  last folder and becomes a shell tab; the agent's output is not kept. When it exits with an
  error, the tab stays as it was ("Exited (N)"), so the error can be read, and Restart
  starts it again. The agent keeps
  running directly (no shell around it), which:
  - starts faster: no shell startup files (`.bashrc`, `nvm`, `conda`) run before it;
  - uses less memory: no idle shell waiting behind every agent tab;
  - works the same with every default shell, `cmd` and shells without integration included,
    with no command quoting through a shell (fewer Windows pitfalls);
  - keeps a tab's kind fixed while the agent runs, so status and icon need no tracking of what
    runs in it.

  Rejected: launching the agent inside
  the default shell (as if typed at a bash prompt), which would keep the screen and the
  `claude --resume <id>` line and give the agent your shell startup environment, but needs a
  run-first step in every shell integration script and a tab kind that changes over time.

## Manual check

Open 3 Claude Code tabs and 1 shell tab, then check:

1. **Typing and resizing** are smooth in every tab.
2. **Working:** give a Claude tab a prompt and switch to another tab. Its badge turns blue.
3. **Needs attention:** ask a Claude tab for something that needs a permission prompt and switch
   away. Its badge turns orange and a warning triangle shows before the title.
4. **Ready for review / Idle:** give a Claude tab a short prompt (`say hi in one word`) and switch away right
   away. The badge goes blue, then green with a check when the reply finishes; selecting the
   tab turns it into a plain green Idle badge. Confirm "Ready for review" in its hover card,
   group totals and single completion toast; dismissing the toast must not clear the status.
   Repeat with Copilot. Finish a turn without switching away and confirm Idle with no toast;
   start new work or request permission in an unread tab and confirm Working or Needs attention
   replaces Ready for review. If you interrupt a turn with Esc instead, the
   tab stays blue for about a minute, because Claude Code fires no hook on interrupt.
5. **Activity badge:** in the shell tab run

   ```
   sleep 5; for i in $(seq 1 10); do echo tick $i; sleep 1; done
   ```

   and switch to another tab within 5 s. The shell's badge is light grey while ticks print and
   disappears about 2 s after the last one.
6. **Folder and branch:** in a shell tab inside a repository the second line shows the branch;
   `cd /tmp` changes it to `/tmp` once the prompt returns.
7. **Tab menu:** pin the last tab (it moves to the top with a pin icon), rename one, give one a
   color, move one up, then "Close other tabs" on an unpinned tab: the pinned tab stays.
8. **Groups:** "New group with tab" on a Claude tab and name it, drag a second tab onto the
   group header's lower half, collapse the group while one of its tabs is working (the header
   shows a working chip), then press that tab's Ctrl+number: the group expands.
9. **Search and attention:** type part of a folder or branch name in "Search tabs..." and press
   Enter: that tab is selected. Get a Claude tab to a permission prompt in a collapsed group,
   select another tab and press Ctrl+Shift+A: the group expands and the tab is selected. Hover
   a row in a repository with local changes: the card shows `+N`.

Last passed: Ubuntu, Wayland, 2026-10-17 (checks 1–5; checks 6–9 were added later and are not recorded yet).

### Six UX improvements (manual checks pending)

1. Open Settings, focus a field, then click the gear: its row disappears and terminal input
   works again. With Settings shown, focus the file viewer; the first gear click focuses
   Settings, and the second closes it.
2. Open a Markdown, JSON or SVG file. Use the overflow menu to switch Raw/Rendered, edit in
   Raw, and Save. Confirm the check marks, disabled Save for a clean file, the existing mode
   buttons and Ctrl+S; images must not offer Raw/Rendered or an enabled Save.
3. Configure a discovered startup shell whose executable cannot start, with a working
   automatic fallback. Start with no restored tabs: the fallback opens, and the persistent
   warning identifies the requested shell and original error, and says a fallback started.
4. Switch the Theme between Dark, Light and Sepia; check sidebar, Settings, menus, viewer and
   hover-card contrast, and that the terminal follows (Terminal colors: Match theme). Set
   Terminal colors to Dark with a Light theme: open tabs repaint at once. Restart to check
   persistence; also edit `ui_theme` in the settings file and save it in the viewer.
5. Hover expanded, collapsed and empty groups, including while filtering tabs. Confirm total
   tab count and Working/Waiting/Ready for review counts, and no group card during a tab drag.
6. Run Claude Code and Copilot in background tabs through waiting and finished states.
   Confirm one toast per transition, none for foreground turns or ordinary output, notices
   while Settings hides the terminal, click-to-select (including collapsed groups), close
   without selecting, auto-hide, and no sound or OS notices. Check successful and failed
   agent exits too.
