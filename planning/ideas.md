# Agent Workspace - Ideas

Not committed to; not in [docs/features.md](../docs/features.md) until picked, then moved to
[planning/backlog.md](backlog.md).

- Collapsible scenario cards on the Gherkin page: the page is shown through the rendered
  Markdown view, whose text view has no per-block folding; folding would also need search to
  open a folded card holding a match.
- Variation-selector emoji as real wide characters: today `EmojiWidener` (workspace-model)
  adds a space after a one-column character that U+FE0F widens (`⚙️`), before the terminal
  parses the output, because `alacritty_terminal` keeps such a character one column wide (its
  `Term::input` sizes each char alone with `unicode-width` and pushes U+FE0F as a zero-width
  extra; 0.26.0 is the newest release). The proper fix: patch `alacritty_terminal` 0.26.0
  (vendored, `[patch.crates-io]`, re-applied on every bump) so that U+FE0F after such a
  character turns its cell into a `WIDE_CHAR` with a `WIDE_CHAR_SPACER` after it, moving it
  to the next line first when it sits in the last column, as for any wide character. Local
  and remote tabs share `Term`, so both get it; then remove `EmojiWidener`. It lifts the
  limitations listed in docs/known-limitations.md (copied text, last-column position).
- Named workspaces (the single window's tabs are already restored): save and open named
  workspaces, offer to relaunch their tabs; restored tabs clearly marked "not running".
  - Entry point: "Save as new config" in the tab context menu
    ([reference](../docs/ui-reference/tab-context-menu.png); "Share session" there is not planned).
  - Opening one replaces every current tab, after a confirmation. No confirmation when the
    window has a single tab and it isn't busy (no command running, agent not Working or
    Waiting): that tab is replaced right away.
  - Each restored tab shows a "Not running" panel with a Start button (the open dialog also
    has "Start all"). Agent tabs start a new session (no `--continue`); shells start as new.
  - Saved: what `tabs.json` holds (kind, folder, names, groups, order, launch arguments),
    plus each tab's file open in the viewer and the viewer and explorer widths. Not the
    scrollback.
- Git worktree and pull request on the sidebar row: a worktree marker when the tab's folder is
  a linked worktree (`.git` is a file), with the main repository in the hover card; the open
  PR's number and state for the branch, from `gh pr view --json` run off the UI thread and
  cached per branch, skipped when `gh` is missing or not logged in.
- Sticky command header: while scrolling back through a shell tab's output, the command that
  produced the top visible line stays pinned above the terminal (from the OSC 133 marks);
  clicking it scrolls to that command's prompt. Needs shell integration; not for agent tabs.
- Secret redaction: text matching secret patterns (API keys such as `sk-...`, `ghp_...`,
  AWS keys, `password=...`, plus user regexes from the settings file) is drawn masked in the
  terminal and copied masked unless the copy is confirmed; hover or a toggle reveals it. Agents
  often print `.env` contents. Display only, the program's output is unchanged.
- Claude Code subagent transcript: clicking a subagent row under a tab opens a read-only pane
  (like the file viewer) that tails
  `~/.claude/projects/<project>/<session>/subagents/agent-<id>.jsonl` with a file watcher and
  shows its messages and tool calls. The JSONL format is undocumented: parse leniently and
  fail gracefully. Claude Code only.
- Notifications and close warnings:
  - Sound for agent events (Waiting, Ready for review): one bundled sound for both events
    (`rodio`). "Notification sounds" switch on the Notifications page, off by default (today
    is silent): off means no agent, long-command or bell sound, and no audio initialization;
    the volume slider stays, disabled, for when it is on. Visual status is unaffected.
    Parked: `rodio` needs the ALSA dev package (`libasound2-dev`) to build on Linux, also in CI.
- File explorer drag and drop: drag a file or folder onto another folder (or a root) to move
  it there, with the drop target highlighted while hovered; a name clash asks before
  replacing, and a folder can't be dropped into itself or its children. Dropping onto the
  terminal types the quoted path (`file_tree::quote_path`) instead. Files dropped from the
  system file manager onto a folder are copied there. The tree and an open viewer follow the
  moved file; moves run in the background like Delete.
- "Hold Shift to select text" hint: in a tab whose program takes the mouse (Claude Code), a
  plain drag selects nothing. On the first such drag per run, an info toast "Hold Shift to
  select text" (UX #19). One flag.
