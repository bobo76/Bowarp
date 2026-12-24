# Agent Workspace - Manual checks

Built features waiting for a manual check (Windows included), listing the checks still to do,
not what was already tested. Remove an entry once checked; a failed check becomes a bug in
[planning/backlog.md](backlog.md).

- Merge Requests page (Windows, macOS for Cmd+Shift+M; Xvfb drove Ctrl+Shift+M, the
  not-connected message, Enter opening Settings on Merge Requests, and Ctrl+Shift+W): the
  pull-request button opens and closes the page and its tooltip names the key; the sidebar row
  selects and closes with its × and the three pages (Settings, Git, Merge Requests) take turns
  by mouse. With a URL and a stored token, the page says "No project subscribed" with a
  disabled "Subscribe to projects"; with a URL but no token, it names the URL; on Linux with a
  locked keyring and a project subscribed, the app start raises the unlock prompt once. The
  "Merge Requests page" switch off closes a shown page live and hides the button.

- Merge request approvals (a real GitLab with a second account; tests used canned answers and
  checked the words and that the row draws them, not their look or tooltip): approving one of
  the other account's merge requests shows the state "Approved by you", muted with a check
  icon, after the "Reviewed by others" ones, within a check or two (an approval touches the merge
  request), and doesn't repeat it on the second line; a push to it then turns it to "To re-check"
  with one toast and the dot, "Approved by you" back on the second line when the approval stands;
  the other account approving yours shows "Approved by 1" and both "Approved by you and 1";
  hovering the words shows "Approved by you and <name>"; revoking the approval removes them at
  the next check; a long title or narrow page truncates the !iid and author first, keeping the
  approval and age; the words keep the muted color on a hovered and a selected row and while the
  row's menu is open; withdrawing the approval gives back the state
  from before it.

- Merge request reviewers (a real GitLab with a second account; tests used canned answers and
  checked the words, that the rows draw them with the switch on, and which part a narrow page
  cuts, not their look or tooltip): with Settings → Merge Requests → Show reviewers on, a merge
  request you and others review reads "Reviewers: you, Bob" or "Reviewers: you and 2" after its
  author (after the !iid in Mine), only "you" bold and all in the muted color, also on a hovered
  and a selected row; hovering names everyone, you first; a narrow page cuts the names with an
  ellipsis before the author. The Reviewers group's look, disabled with the page switch off.

- List merge requests I review first (a real GitLab with a second account; gpui tests checked the
  order, the selection and that nothing is polled, with canned answers): with the switch on in
  Settings → Merge Requests → Reviewers, To review starts with the projects holding a merge
  request you are a reviewer of, headers and counts right, those first in their project; Mine
  keeps its order; off, the order is back at once. The row's look and its long title in a narrow
  window, disabled with the page switch off.

- Only notify me of merge requests I review (a real GitLab with a second account; gpui tests checked
  the alerts, clocks and count with canned answers): with the switch on in Settings → Merge Requests
  → Reviewers, a merge request the other account opens with no reviewer gets its green dot but no
  toast; assigning you to it on GitLab toasts "You were asked to review" at the next check, once;
  one opened with you as reviewer toasts "Opened by". An alarm clock on one you don't review goes as
  soon as the switch is on and is back when off, and the sidebar count follows. The row's look and
  description, disabled with the page switch off.

- Merge request project folders (a real GitLab with a prompt set; Xvfb drove the settings rows:
  the suggestion with Use, the folder checks, the no-portal toast; gpui tests drove the run with
  stand-in sessions): with a desktop portal (GNOME, KDE) and on Windows/macOS, Browse… opens the
  system folder dialog and the folder picked is saved, Cancel changes nothing. Run a prompt on a
  merge request of a project with a folder set, from a tab elsewhere: the agent tab opens in that
  folder after the repository's tabs in their group (a collapsed group expands), selected, with
  the keyboard on its terminal; from a tab in that repository it opens below that tab; from a
  remote tab it opens on this machine; with the folder deleted, an error toast names it and no tab
  opens. Hover, focus and disabled looks (the page's switch off) of the field, Use, Browse… and ×
  in light and dark themes; a long folder path truncates its line with the whole path in the
  tooltip.

- Merge request branch checkout (a real GitLab over ssh and https, Windows included; gpui tests
  drove it against a local bare origin): with "Check out the merge request's branch first" on
  and a project folder set, A on a merge request shows "Checking out <branch>…", then the agent
  tab opens on that branch (a new local branch tracking origin's, or the existing one
  fast-forwarded) and the sidebar tabs in that working tree show the new branch. With a busy
  agent tab in that working tree, the "Switch to … anyway?" question comes first and Cancel opens
  nothing. With an ssh key needing a passphrase not in an agent, or an https remote with no
  stored credential, the fetch fails at once with an error toast, no prompt or askpass window
  (also with Git Credential Manager on Windows). A merge request from a fork shows the fork
  error. The switch row's hover, focus and disabled look (the page's switch off) in light and
  dark themes.

- Merge request worktrees (a real GitLab over ssh and https, Windows included, with Claude Code and
  Copilot CLI; gpui tests drove it against a local bare origin): with "Run in a separate worktree"
  on and a project folder with uncommitted changes, A on a merge request to review, then on one from
  a fork, shows "Preparing the worktree of !<iid>…", then the agent's tab in
  `<folder>-worktrees/mr-<iid>` next to the project's tabs, the folder untouched; note whether the
  agent asks to trust the new folder. After a push by the author, A again brings the worktree to it.
  On one of your own, the agent can commit and push. In Settings → Merge Requests → Agent prompts,
  turning the switch on disables "Check out the merge request's branch first" at once, its
  description ending "Not used while Run in a separate worktree is on."; both rows' hover, focus and
  disabled looks in light and dark themes.

- Removing merge request worktrees (a real GitLab, Windows included; tests used a stand-in server
  and local repositories): with a worktree made by a run, close its tab and merge the merge request:
  at the next check its folder is gone, and "<folder>-worktrees" once empty, without a toast, also
  with installed dependencies in it (long paths on Windows). With an untracked file in it: one toast
  "Worktree of !<iid> kept: it has uncommitted changes (<folder>)", as a system notification too
  with that switch on and the window inactive, not again at later checks nor after a restart; its
  click shows the page. With the agent's tab still open: nothing, until it is closed. On Windows,
  with dependencies installed by pnpm (junctions) and a `node_modules` joined to the project's own:
  the worktree goes, the project's `node_modules` and pnpm's store stay whole. With a program
  running in the worktree outside the app: one toast "Worktree of !<iid> only partly removed: a
  program was using it. Delete <folder> yourself.", not again at later checks.

- Merge request agent prompts (a real GitLab, Claude Code and Copilot CLI; tests checked the
  launch arguments with a stand-in session, nothing ran a real agent): set To review's "Waiting
  for review" to `/gitlab-mr-review !{iid}`; right-click a merge request waiting for your review
  shows "Run /gitlab-mr-review !<iid>" after Copy link (a long prompt ends in "…"), none on a
  state without a prompt; the item and A open a Claude Code tab below the selected tab, in its
  folder, selected with the keyboard on its terminal, the page behind its row. Live check of the
  argument order: with Claude Code arguments `--allowedTools Bash`, the prompt is still
  submitted (not eaten by the variadic flag) once Claude is ready, also after the folder-trust
  question in a new folder; with Run with = Copilot CLI, `-i` submits it once Copilot is ready.
  Restart and Duplicate of that tab, and the app restarted, start the agent without the prompt.
  With the agent not installed the item draws disabled "(Claude Code not found)" and A shows a
  warning toast. On Windows with Copilot CLI installed by npm (`copilot.cmd`), a prompt with `&`
  is refused naming it, `!{iid}` runs. From a remote tab the agent opens on its host. The menu
  item's look while hovered and keyboard-selected, and the Agent prompts group disabled with
  the page switch off (values kept).

- Merge request agent prompts for the merge (a real GitLab; tests drove A and the menu with canned
  answers): set the prompts of Conflicts or rebase needed, Pipeline failed and Ready to merge; one
  of your merge requests in conflict with a failed pipeline offers two Run items, in that order,
  and A runs the first; one GitLab can merge offers only the Ready to merge one. The three rows in
  Settings → Merge Requests → Agent prompts, their placeholders not cut at the usual width.

- Merge request reminder settings (Windows; Xvfb drove the Reminders group on Linux: the
  switch saving `gitlab_reminders`, a slider click saving `gitlab_remind_after_hours`, and the
  sliders disabled and unchanged by a click with the switch off): with the Merge Requests page
  switch off, the Reminders switch and both sliders draw disabled, and the "168 h" label fits.

- Ignore comments from (Windows and Linux against a real GitLab with a bot or second account; tests
  used canned answers, the row wasn't drawn): on Settings → Merge Requests the field shows after
  "Check every" with its placeholder readable, and draws disabled, its value kept, with the page
  switch off. List the other account's username: leaving the field checks at once and its threads
  leave the states; it comments on yours: no toast, dot or reminder; it approves: the toast and
  "Approved by 1" show. Empty the field: its threads count again without an old toast.

- Merge request alerts (Windows and Linux against a real GitLab with a second account; tests used
  canned answers and injected alerts): with the page closed, the other account opens a merge request
  in a subscribed project: within one check an info toast titled with it reads "group/project !N ·
  Opened by Name", hides by itself and has a close button; a Draft opened then marked ready toasts
  "Ready for review, out of Draft". A comment or reply on one of your merge requests toasts "Name
  commented", two more before you open it "3 new comments". Five new merge requests at once (or
  after unplugging the network a while) make one "5 merge requests have news" toast. Clicking a
  toast shows the page with that row selected and the keyboard on the page (arrows move from it);
  with the page showing in the active window, nothing toasts; In-app notifications off, nothing
  toasts. Opening it (click, Enter) then a new comment counts only that one. Restart the app:
  nothing re-toasts; a newly subscribed project doesn't toast its existing merge requests.
  `merge_requests.json` in the config folder holds the marks and loses merged or closed ones.

- Merge request toasts of an inactive window (Windows and Linux against a real GitLab with a second
  account; gpui tests checked when they show and hide with injected alerts): with the Merge Requests
  page showing and another app in front, the other account opens a merge request: its toast shows
  and stays. One click on it both activates the window and selects the row. Again with a second one,
  but come back with the taskbar or Alt+Tab: the toast hides about 10 seconds later. The same with
  the window minimized while the merge request is opened.

- "Run" on a merge request toast (Windows and Linux against a real GitLab with a second account;
  gpui tests clicked it with injected alerts and lists): with a prompt set for Waiting for review
  and another tab selected, the other account opens a merge request: its toast has a small outlined
  Run after the text, in Light, Sepia and Dark, also with a long title; hovering it shows "Run
  <prompt>" over the toast and keeps the toast up. Click it: the agent's tab opens as with A, the
  page doesn't show. With another app in front, one click on Run activates the window and runs.

- Merge request system notifications (Windows installed and portable, GNOME and KDE on Linux,
  against a real GitLab with a second account; gpui tests used the test platform, no real one was
  sent): with Settings → Notifications → Merge request notifications just turned on and another app
  in front, the other account opens a merge request: one silent system notification with its title
  and text, beside the toast, and the taskbar button doesn't flash. Clicking it brings the window
  forward with the row selected and doesn't leave the taskbar button flashing; the toast closes. A
  second one, coming back by Alt+Tab: both go about 10 seconds later (on Linux the system one
  stays). A comment on the same merge request replaces the older one on Windows. A name with `<b>`
  or `&` shows as it is on GNOME and on KDE (not `&amp;`). On Windows, turning the switch on live
  and starting with it on, from an existing taskbar pin: note whether the window gets a second
  taskbar button; if live turning on misbehaves, take the identity at the next start only. With the
  switch never turned on, the pin and taskbar button are as before and no `AppUserModelId` key is
  written. Turned on with the Merge Requests page switch off, the row is disabled.

- Merge request review toasts (Windows and Linux against a real GitLab with a second account;
  tests used canned answers, nothing drove GitLab): with the page closed, the other account
  approves one of yours: within one check a toast reads "group/project !N · Approved by Name";
  revoking it toasts nothing, approving again toasts again. It resolves your merge request's last
  open thread: "No open threads" (resolving one of two: nothing; you resolving the last one:
  nothing, also when your push resolves outdated threads by itself). Both between two checks: one
  toast, "Approved by Name · No open threads", readable at the toast's width; a comment with the
  resolving: "Name commented" only. On one of theirs you commented on, the other account pushes:
  "To re-check", with the green dot and the count; a second push toasts nothing; opening it or a
  comment of yours clears the dot, and a push after your comment toasts again. Restart: nothing
  re-toasts; the first start after updating toasts none of the approvals already there.

- Toast when all your threads are dealt with (Windows and Linux against a real GitLab with a second
  account; tests used canned answers, nothing drove GitLab): with the page closed, write two threads
  on the other account's merge request. It pushes: "To re-check"; it resolves one: nothing; it
  resolves or answers the other: within one check "All your threads are dealt with", with the green
  dot and the count. With new threads it only resolves, without a push: the row goes from "Waiting
  on author" to "To re-check" with that toast alone, also when resolving doesn't change the update
  time; one thread: "Your thread is dealt with". You resolving the last one: nothing. The first
  start after updating toasts none already dealt with.

- Merge request pipeline toasts (Windows and Linux against a real GitLab with CI and a `read_api`
  token; tests used canned answers, nothing drove GitLab): with the page closed, push a commit
  that fails CI to one of your merge requests (then to a Draft): within one check of its end a
  toast reads "group/project !N · Pipeline failed", with the green dot and the count; a passing,
  running or canceled one toasts nothing. Retry it and let it fail again: nothing; push again and
  fail: a new toast. A comment by a second account in the same check: one toast, "Name commented ·
  Pipeline failed", readable at the toast's width. Opening it, Mark as read or a comment of yours
  clears the dot. Restart: nothing re-toasts; the first start after updating toasts none of the
  pipelines already failed. Merge requests without a pipeline show no error or banner.

- Merge status in Mine and its toast (Windows and Linux against a real GitLab 15.6+ with CI,
  required approvals and a second account; tests used canned answers, nothing drove GitLab): a real
  conflict shows "· Conflicts" in the info color after the state within one or two checks, its
  tooltip listing every reason; an approval still required shows "· 1 approval missing", muted; a
  running pipeline "· Pipeline running". With the page closed, the last approval given and the
  pipeline passed: a toast ends "Ready to merge", once, with the green dot and the count; another
  merge into the target branch toasts nothing and the words stay. Pushing again, once its pipeline
  passed: a second toast. A Draft never says it. The words read well in Light, Sepia and Dark, and
  only the title is cut in a narrow window.

- Merge request count (Windows and Linux against a real GitLab with a second account; tests
  used canned answers and an injected count): restart with projects subscribed: no chip. The
  other account opens a merge request: after one check the title bar button shows a green check
  and "1" after its icon, its tooltip ends "1 merge request with something new", and the
  Merge Requests row shows the same chip at its right, selected and unselected, hovered (the ×
  appears next to it), with the tab list focused (focus ring), and with a long label in a
  narrow sidebar. A comment by the other account on one of yours makes "2" (more comments on
  it don't). Showing the page changes nothing; clicking or Enter on a row drops it by one at
  once; at zero both chips go. In-app notifications off: the count still shows; the window
  title has no "(N)" for it. Light, Sepia and Dark themes: the chip reads on the button.

- Merge request reminders (Windows and Linux against a real GitLab with a second account; tests
  used canned answers, the real clock and injected reminders; not driven in Xvfb, no GitLab
  stand-in): with Remind after at 1 h, a merge request by the other account nobody reviewed for
  over an hour toasts "group/project !N · Reminder: no review yet, ready for N h" at the next
  check; one of yours with an unanswered thread toasts "Reminder: your turn, Name commented ..."
  and one where the author replied in your open thread "Reminder: Name replied ..., 1 thread
  still open". The row shows an alarm clock in the dot's spot, centered like the dot, in the
  dot's color, selected and unselected, hovered, with the context menu open, in Light, Sepia
  and Dark; its project header shows one after its count unless a row there has a dot; a row
  both new and reminded shows the dot. The count includes it once. Right-click offers Mark as
  read on a clock row; it, M or opening clears the clock and the count until the next repeat
  (Remind again every), when it toasts again. Toast click selects the row. Reminders off: no
  toast, no clock, no count. Restart the app: a reminder already given doesn't come again
  before its repeat; `merge_requests.json` holds `reminded` and `reminder_unseen`.

- Reminder kept for an assigned reviewer (a real GitLab with a second and a third account; tests
  used canned answers): on the second account's merge request you are a reviewer of, a comment by
  the third keeps "Waiting for review" in color with its eye icon, place and Run prompt, and the
  reminder then says "not reviewed by you yet, ready for N h"; a snooze or stop set before
  that comment stays. Your own comment or approval ends it. Being added or removed as a
  reviewer, nothing else changing, switches between "Reviewed by others" and "Waiting for review"
  at the next check.

- Merge request snooze and stop (Windows and Linux against a real GitLab; gpui tests used
  canned answers, not driven in Xvfb, no GitLab stand-in): on a row with a reminder,
  right-click shows a separator, "Snooze ▸" (1 hour, 4 hours, 1 day, 1 week; the submenu opens
  on hover and with Right) and "Stop reminding"; a row never reminded shows neither. Pick
  4 hours while its toast shows: the toast closes, the clock and the count go at once, the
  green dot (if any) stays, and the second line ends "· Snoozed until <weekday> HH:MM" in local
  time, muted, also selected, hovered and with a long title in a narrow window (the title
  line truncates, the words don't). S on the selected row opens the presets as a menu just
  under the row (also near the window's bottom edge: it stays inside), Esc and a pick give the
  keyboard back to the list (arrows move the selection). X shows "Reminders stopped"; X again
  or "Resume reminders" removes it. With Remind again every at 1 h and a 1 hour snooze, the
  check after it ends toasts again with the clock. Reminders off: no words, no entries.
  Restart: the snooze or stop holds; `merge_requests.json` has `snooze` / `stop` with
  reason and since. Snooze or stop a "Name pushed ..., N threads still open" one: another push by
  its author keeps it, and the reminder's age still counts from the first push.

- Merge request dots (Windows and Linux against a real GitLab with a second account; tests used
  canned answers and gpui draw checks, nothing drove the page): the other account opens a merge
  request: after one check its row has a green dot left of its button, centered in the padding
  and on the title line, the title not shifted, and its project header a dot after its count
  (section headers none); the dot reads selected, hovered and unselected, in Light, Sepia and
  Dark. Right-click: Open in browser, Copy link, Mark as read; Mark as read clears both dots and
  the count without opening the browser, and the menu then lacks it. A comment by the other
  account on one of yours brings its dot back; clicking the row or Enter clears it.

- Merge request lists (Windows and Linux against a real GitLab; tests used canned answers):
  with projects subscribed, the page shows "Loading merge requests…", then Mine and To review
  with their counts, your Drafts with a Draft label and others' Drafts counted; rows read the
  title, !iid, author (To review) and age, long titles cut with an ellipsis. Click and
  Enter open the merge request in the default browser; right-click → Open in browser and Copy
  link work, and after the menu closes the keyboard is back on the page (arrows move the
  selection); Up/Down/Home/End/PageUp/PageDown scroll the selected row into view in a long
  list. "Updated HH:MM" shows the local time. R and the Refresh button show the busy icon, then
  a new time. Unplug the network: the next check keeps the lists under the banner with the last
  update time; Retry after plugging back clears it. Unsubscribe a project: its rows go at once.
  Revoke the token: the banner says checking stopped; saving a new token lists again. A project
  you lose access to is named in the banner while the others list. Set Check every to 1 minute
  and watch a new merge request appear within a minute; with the page closed (row closed),
  checks go on (a proxy log or GitLab's access log shows them); the switch off stops them.

- Merge requests "Open in browser" button (Windows and Linux; tests used canned answers and gpui
  draw checks, nothing drove the page): every row of Mine and To review has the external-link
  icon button before its title, level with it, readable in Light, Sepia and Dark, also on a
  hovered and a selected row; hovering it shows a hand pointer, the tooltip "Open in browser"
  and its own background, visible on a selected row too (all three themes, also with a
  translucent window); pressing it a stronger one. The green dot and the alarm clock, left
  of it, don't touch it, also while it is hovered. A click opens one browser tab, not two. In a
  narrow window a long title still ends in an ellipsis.

- Merge requests Retry (Windows and Linux; tests used canned answers, nothing drove the page):
  with the network or VPN off, click Retry in the banner, then R, then Refresh: each time both
  buttons show a spinner, dimmed, for about half a second, the error text staying, and further
  clicks do nothing. The same with Retry in the page's middle (start the app offline). The
  button's change of width with the spinner doesn't disturb the text; Light, Sepia and Dark.
  Tab to Retry, press Enter with the network back: the lists show and the arrows move the
  selection at once.

- Merge requests grouped by project (Windows and Linux against a real GitLab; tests used canned
  answers and a gpui draw check, nothing drove the page): with open merge requests in two or
  more subscribed projects, Mine and To review each show a muted header per project (path,
  then count) quieter than the section header, rows under it without the project path; the
  project with the most urgent state comes first, ties by path. Arrows step over the headers
  in drawn order, and moving up onto a project's first row in a long list scrolls it into
  view. A long project path is cut with an ellipsis; light and dark themes stay readable.

- Merge request review states (Windows and Linux against a real GitLab; tests used canned
  answers, nothing drove the page with real merge requests): each row shows a plain label at the
  right with an icon and text, no border or background (your Drafts' muted "Draft" before it
  matches), not looking clickable, readable in light and dark themes, also on a hovered and a
  selected row, the accented ones ("N threads to address", "Waiting for review" in To review,
  "To re-check") standing out. With real merge
  requests in each state: yours with no comment (Waiting for review), with a reviewer's open
  thread (1 thread to address), after replying in it (Waiting on reviewers), after it is
  resolved (No open threads); someone else's with no comment (Waiting for review), commented by
  another reviewer only (Reviewed by others, or Waiting for review when you are an assigned
  reviewer), after your comment (Waiting on author), after the
  author pushes or answers your thread (To re-check). A comment or push shows the new state at
  the next check; a check with nothing changed asks no discussions or versions for others' merge
  requests (proxy or GitLab access log; yours are read every check). Each section lists the
  states that wait on you first. A long title still ends in an ellipsis before the label.

- Merge request resolved threads (a real GitLab with a second account; tests used canned answers
  and checked the words, where they draw and that a narrow page cuts only the title, not their
  look or tooltip): after you start two threads on someone else's merge request, its row reads
  "Waiting on author · 0 of 2 resolved"; one resolved, "1 of 2 resolved" within a check; after a
  push, "To re-check" in color with the count still muted, also on a hovered and a selected row,
  in light and dark themes; the label and the count sit on one line, evenly spaced; hovering the
  count shows "Threads you wrote in: 1 of 2 resolved". Your own merge requests, and those where
  you only left comments that can't be resolved, show no count.

- GitLab project subscriptions (Windows and Linux against a real GitLab; tests used canned
  answers and a local fake HTTP server, Xvfb drove only the picker opening from Settings, typing
  in it, its unavailable-store error, Esc, and the × of a subscription): with a stored token,
  "Add projects…" lists your projects most recently active first; typing searches after a short
  pause (one request per burst) and shows matches; Enter and a click check and uncheck a
  project, the picker staying open, and the Settings rows and the page follow. Paste the URL of
  a project in a group and in a subgroup (also a merge request page of it, and its `git@`
  remote): it is found, including a project you aren't a member of; a URL of another server
  says so. With more than 50 projects, typing finds those past the first 50. The page's
  "Subscribe to projects", its header "Projects" button and P open the same picker, and Esc
  gives the keyboard back to the page. Rename a subscribed project on GitLab: the next search
  listing it updates its path in Settings.

- GitLab token in the credential store (Windows Credential Manager; Linux with a Secret
  Service such as GNOME Keyring or KWallet, and one without; tests use an in-memory store):
  Settings → Merge Requests, set a GitLab URL, paste a token and press Enter: the field empties,
  its placeholder and description say a token is stored, Remove token appears, and Windows
  Credential Manager lists `<url>.agent-workspace-gitlab`. Restart the app: the page still says
  a token is stored (one read, a Linux unlock prompt at most once per run). Remove token: the
  entry is gone. Change the URL: "No token stored"; switch back: the token is found again.
  Linux without a Secret Service: the token field is disabled and names the store's error.

- GitLab Test connection (Windows and Linux; tests used a local fake HTTP server, Xvfb drove
  only "Set the GitLab URL first" and the unavailable store): against gitlab.com with a
  `read_api` token, "Connected as Name (@username)" plus the expiry date; a token with an
  expiry removed shows none. A self-hosted instance behind a company CA (installed in the
  Windows store / the Linux system bundle): connects, no TLS error. Behind a proxy set in
  `HTTPS_PROXY` (and a host listed in `NO_PROXY` going direct): connects. An expired or
  revoked token: "Token rejected"; a `read_user`-only token: "Token lacks the read_api
  scope". A project URL as the GitLab URL: "Not a GitLab server"; `http://` to an instance
  redirecting to https: "redirects to https://...: use that address". A host that drops
  packets: "No answer from <host>" after about 15 s, the button disabled meanwhile; a long
  "Unreachable" error cut with an ellipsis shows whole in its tooltip. Pasting a token and
  pressing Enter tests once; leaving Settings during a test and coming back shows its result.

- Gherkin page in the file viewer (Windows, and Linux on a real display; Xvfb checked the
  page, both notes, Raw/Rendered, a French file and a 4 800-line file in dark and light):
  step keywords show in bold (no Markdown bold shows under Xvfb's variable Ubuntu font); the
  cards and tag chips read well in the sepia theme; a 2 MB `.feature` opens without freezing
  the window. Ctrl+F on the page (Xvfb checked Linux): matches in a card title, a step, a
  table cell and a doc string are tinted on Windows too, and in the sepia and light themes.

- Git page diff scroll bars (Windows, Linux with a real mouse and trackpad; Xvfb checked
  dragging both bars, Shift+wheel and wheel buttons 6/7 only): on a file with a line wider than
  the pane, a two-finger sideways swipe and a tilt wheel scroll the rows sideways; the bottom
  and right bars are visible in the dark, light and sepia themes and widen when the pointer is
  on their thumb; on Windows Shift+wheel scrolls sideways; on a HiDPI monitor (150 %) the end
  of the widest line scrolls clear of the right bar.

- Command history folder-first (Windows): in a PowerShell tab run commands in `C:\Users\me`
  and in another folder, then `cd c:\users\ME\` and press Up: the commands from
  `C:\Users\me` are listed last (nearest the prompt) below a thin rule, and the inline
  suggestion prefers them; same in a Git Bash and a WSL bash tab. With more matches than rows,
  scroll (Up / Page Up) until the first command run here is the top visible row: no rule is
  drawn under the header there, and it comes back one row down.

- WSL tabs start in (Windows, with a WSL distro whose login shell is bash, and one with another
  login shell if available): from a tab in `C:\...`, the `+` menu's distro opens in the Linux
  home folder (`pwd`), with the prompt marks working (history popup on Up, folder in the
  title); from a tab in `\\wsl.localhost\<distro>\home\me\x` it opens in `/home/me/x`; a
  tab in another distro's folder opens home. Settings → Terminal → "WSL tabs start in": "Home"
  opens home from a distro folder, "Current folder" opens `/mnt/c/...` from a Windows folder;
  the row is absent on Linux. With the distro as the default shell, Ctrl+Shift+T and the first
  tab at startup (no saved tabs) follow the setting. A home-started tab that `cd`s to
  `~/x`: restart the app (restore on), Duplicate tab and Restart (exited tab) each reopen in
  `~/x`. The tab's commands still record under the distro's HISTORY chip.

- Cached terminal (Windows with a real GPU; Linux checked under Xvfb, where software
  rendering hides the CPU saving): with a Claude Code or Copilot tab working (spinner) next to
  a selected shell tab full of text, the perf readout's CPU drops against the previous release.
  The selected terminal still updates at once for: output, typing, IME composition, a mouse
  selection, Ctrl+hover link underline, the scroll bar's fade, Ctrl+Shift+F search, the history
  popup, the right-click menu, the exit and clipboard banners, a font, size, opacity or theme
  change in Settings, Alt+Tab away (hollow cursor) and back, and moving the window to a monitor
  with another scaling.

- Git page changed-text highlight (Windows, Linux): on a modified file, a renamed identifier
  shows only its word on the brighter green/red, over the dim line tint, in the dark, light and
  sepia themes; a selected line (click) shows both lighter; switching Settings → Git → Diff
  highlight to Characters and back updates the open diff without reselecting the file; a long
  minified line and a file with a large diff open without a visible delay.

- Box-drawing lines (Windows; Linux checked under Xvfb at 100 % only): heavy and double frames
  (`┃` `║`, e.g. a TUI or `printf '┃\n┃\n║\n║\n'`) join between rows with no gap at
  100 %, 125 % and 150 % display scaling and at font sizes 8 and 32; junctions (`╋` `╬` `╟`
  `╤`) meet their lines; shades `░▒▓` show the foreground at partial opacity over the theme
  background at 50 % window opacity; a selection, a search match and the focused block cursor
  on a box character recolor it like text. Dashed lines (`┄┅┆┇┈┉┊┋╌╍╎╏`) keep even spacing
  across cells; rounded corners (`╭╮╯╰`) join their lines smoothly and look antialiased;
  diagonals (`╱╲╳`) meet corner to corner between rows and columns, at 100 % and 125 %
  (e.g. `printf '╭──╮\n│╲╱│\n│╱╲│\n╰┄┄╯\n'`).
- Tab row buttons on hover (Windows, Linux): a long tab name and folder run under the `⋮` and
  `×` area and end in "…" only at the row's edge; hovering any row, the selected one included,
  shows the buttons over a short fade with no text moving. Check the fade in the dark and light
  themes and at 50 % opacity (the buttons sit on an opaque patch of the row's hover color, with
  blur on and off). Open a row's `⋮` menu and move onto the menu: the buttons stay; Esc or a
  click outside hides them unless the pointer is back on the row. A tab running subagents keeps
  its chip clickable while hovered. With the tab list focused (ring), the buttons still wait for
  the pointer.
- File explorer loading (Windows, Linux): expand a folder of 50,000 entries and a folder on a
  slow network share or a WSL path (`\\wsl.localhost\...` from Windows): after a moment a
  muted italic "Loading…" row shows under it until the entries come, and the window (terminal,
  sidebar) stays responsive meanwhile; a fast local folder shows no row (no flash). Collapse
  the folder while it loads: the row goes. A watched folder that changes keeps its entries
  while read again. Reveal a folder from a Markdown link in the viewer on a slow share: the
  tree expands and selects it once resolved; a folder outside the tree says so in a toast.
- Command palette (Windows, Linux): Ctrl+Shift+P opens it under the title bar, centered over
  the sidebar and terminal, about ten rows tall, scrolling past that; a narrow window shrinks
  it. Tab rows show the sidebar's icon, the name, the group muted, the triangle on a tab
  needing attention, the check on the selected tab; action rows the Keyboard page label and
  the key chips. Typing highlights the matched letters bold in the accent color (dark and light
  themes). Hover highlights a row and a click runs it; a click outside closes it with the
  keyboard back where it was (the terminal, the sidebar's search field with its query, the
  file viewer, a page). From the Git page with the branch picker open and from a shell tab
  with the history popup open, opening the palette closes them. Run Copy (with a selection),
  Paste, Find, Allow / Deny clipboard write (with a held OSC 52 write) and Full screen from
  it. Rename tab with the sidebar hidden and with the tab in a collapsed group: the name
  editor shows in its row, Enter or Esc give the keyboard back. Switch to another app and back
  while it is open: it stays, the keyboard still in it. A screen reader reads each row's
  name or label. Tab menu commands from it, on a pinned, a grouped, a remote (Reconnect), an
  exited (Restart) and an idle agent tab (Mark as ready for review): each listed only when the
  tab menu offers it, with the menu's label; Copy branch name / pane title / working directory
  fill the clipboard; New group with tab with the sidebar hidden edits the group's name, Enter
  or Esc give the keyboard back; Close other tabs / below on a busy tab asks first.
- File viewer, rendered JSON (Windows, Linux): open a `.json` file with a syntax error, fix it
  in the editor under "Not valid JSON" and save with Ctrl+S: the pretty-printed view replaces
  the error at once.
- Interrupting Claude Code (Windows, Linux), in a spawned Claude Code tab and with `claude`
  run in place in a bash tab: Esc and Ctrl+C mid-thinking and during `Bash(sleep 20)`, and
  Esc on a permission prompt, turn the tab Idle at once, with no toast, sound, taskbar flash
  or Ready for review, and the hover card's "Working · …" lap ends; the next prompt shows
  Working again. Esc with the find bar open only closes it (the tab stays Working).
- "Mark as ready for review" (Windows, Linux) with a real Claude Code and a real Copilot tab,
  and with `claude` run in place in a bash tab: after a finished turn, right-click the tab:
  the item shows only while it is Idle (not Working, Waiting, already Ready for review, on a
  shell tab). Choosing it gives the green check with no toast, sound or taskbar flash; the
  group card's Ready for review count goes up; Ctrl+Shift+A from another tab reaches it;
  selecting it clears it. Marked in place, then `/exit`: the check stays until selected.
- Performance readout (Windows and Linux): Settings → About → Diagnostics → "Performance
  readout" on shows placeholders (`– fps`) at the right of the title bar at once, filled
  about a second later; off removes it. Bind `TogglePerformanceReadout` to a key in
  `"keybindings"`: the key turns it on and off, and the About switch follows. An idle window
  reads 0 fps; typing, scrolling output and dragging a divider raise it; the slowest frame is
  plausible. CPU and MB match Task Manager's (Details: CPU per core × cores, working set) /
  `top` (%CPU, RES) for the app process. The title bar still drags and double-clicks over
  the readout; the numbers don't shift sideways as they change; a minimized window costs
  nothing visible (no CPU climb) and reads sensibly when restored; a second window counts its
  own frames.
- Windows: with a tab in a git repository and the explorer open, turn Settings → Git → "Git
  status in tabs and explorer" off: the tab shows its folder, the explorer's colors and
  dimming go, the hover card has no `+N`; on again brings them back.
- Windows, pwsh 7 and Windows PowerShell 5.1: run `git status`, then `dir`, restart the app;
  the restored tab offers `git status` dimmed at its first empty prompt (with the "last
  session" hint), Right or End types it, Enter doesn't run it; with PSReadLine's inline
  prediction on, a command accepted while a prediction showed saves only what was typed.
- Git page discard (Windows, Linux): hover a Changes row, ↶ asks, Cancel and Esc keep the
  file, Discard restores it (its staged part kept) and the open file viewer reloads it; ↶ on
  an untracked file deletes it; Discard all on the header; `R`, `S` and `U` on the selected
  file; no ↶ on a conflicted file or in Staged Changes.
- Git page branch switching (Windows; Linux with real agents): on a repository with a remote,
  switch to a local branch and check out a remote one from the branch label's picker; a
  Claude Code or Copilot tab Working or Waiting in the repository asks "Switch to x anyway?",
  Idle and Ready for review don't; a busy tab in a linked worktree of it or in another
  repository isn't listed; afterwards every tab's row shows the new branch. Windows: paths with
  backslashes and a drive letter compare equal to git's (the question finds the tab).
- Windows: Alt+PrtSc, then Ctrl+V in a Claude Code tab attaches the image (`[Image #1]`), in a
  Claude tab and in a shell tab running `claude`; Ctrl+V with copied text still pastes it.
- Windows: a tab hover card (and a group card) closes as soon as the pointer leaves the window
  over its row; back over the same row it stays hidden until the pointer leaves the row.
- Markdown search (Ctrl+F in the rendered view): on the Light and Sepia themes the match tints
  keep the text readable and the current match stands out; Windows: Ctrl+F, Alt+C / Alt+W in
  the field; macOS: Cmd+F.

Explorer Delete to the trash:

- Linux and Windows: Delete on a file, a folder and a link to a folder asks "Move ... to the
  trash?"; the entry shows in the Recycle Bin / desktop trash and restores from there (a
  link's target stays). On a network mount or a WSL path (`\\wsl$\...`): "Couldn't move ...
  to the trash" with the reason, and Delete permanently removes it; Cancel keeps it.
- Windows: no console window or shell dialog shows during the move.
- Windows: with a file open in two tabs' viewers, with unsaved edits in one, Delete on it (then
  on a folder holding an open file) closes both viewers, one warning names the file, and typing
  goes to the terminal; the same through Delete permanently on a WSL path. Linux trash was
  checked in Xvfb.

Remote host Start and Stop (rebuild app and server: protocol 7):

- Over real ssh, Settings → Remote hosts: Start on a host whose server isn't running shows
  "Starting…" then "Server running, 0 sessions"; the server is still up after several
  minutes with no tab. Stop with no session: "Server not running". Stop with a remote tab
  open: the dialog lists it; Cancel keeps it; Stop server shows the tab exited and "Server not
  running". Start / Stop dim as the state says. Windows: no console window flashes.
- The `+` menu's host submenu: "Not checked" and Check server; after a check, Start or Stop
  on the settings page, the next opening shows the new state.

Remote tabs (`--remote <host>`, docs/remote.md), checked in Xvfb with a stand-in for ssh:

- Settings → Remote hosts: Add host, type the three fields (the row title and "Connects with"
  line follow), Remove host on a middle host (the fields below show the right values); a host
  edited by hand in `settings.json` shows on the page. Linux and Windows.
- `+` menu: a submenu per host with a destination, none for a host without one; Shell, Claude
  Code and Copilot CLI open on the host in its home folder, named "Shell (host)"; the window
  stays responsive while connecting (toast "Connecting to ..."), and two tabs started quickly
  on a host share one ssh connection.
- An unreachable host (wrong name, refused key, missing server program): the error toast
  shows ssh's message and stays until closed; `--remote <unreachable>` the same, after the
  local tab opens.

- Windows app to a Linux host over real ssh (`ssh.exe` with a key): the tab opens without a
  console window flashing up, typing, resizing, colors and Claude Code's full screen work;
  pulling the network shows the tab Disconnected, and `agentws-server list` on the host
  still shows the session.
- Reconnect (rebuild app and server): pulling the network (or killing the tab's `ssh`) turns
  its remote tabs Disconnected (unplug badge, banner "Connection to <host> lost: ..." with
  Reconnect, not "Process exited"); Reconnect from the banner or the tab's right-click menu
  shows "Reconnecting to <host>…", then the screen comes back and typing works, in place
  (name, color, group, focus kept), for all the host's disconnected tabs at once over one
  ssh. Host still unreachable: an error toast, and the tab can try again. A session that
  exited meanwhile shows "Process exited with code N"; one closed with `agentws-server close`
  shows "The session is gone ..." with Start new, which starts the same program in its last
  folder. Linux and Windows.

- Remote folder (rebuild app and server: protocol 2): `cd` in a remote shell tab updates the
  folder on its card and row; with it selected, Claude Code from the `+` menu, "New tab"
  (Ctrl+T) and Duplicate open on the host in that folder; a shell picked by name opens here;
  `/exit` in a remote Claude tab falls back to the host's shell in the same folder.

- Attached clients (rebuild app and server: protocol 3): over real ssh, `agentws-server list`
  on the host shows 1 in the clients column for a tab's session and 2 once a second app
  attaches to it; pulling one app's network keeps it counted for up to about 45 s (the
  server's ping), then 1.

- Named clients (rebuild app and server: protocol 4): over real ssh, `agentws-server list`
  names the Windows machine in the machines column; kill the app's ssh (or pull the network),
  Reconnect: still 1 client, named once, at once.

- Ping (rebuild app and server: protocol 5): over real ssh, pull the Windows app's network:
  within about 45 s `agentws-server list` on the host drops that client, with no sshd setting
  (`ClientAliveInterval` unset), and its `agentws-server proxy` process exits.

- Show (rebuild app and server: protocol 6): over real ssh, `agentws-server show <id>` on the
  host prints a remote Claude Code tab's screen (and `--scrollback` its history too) while the
  tab stays the same size and `list` still counts one client.

- Remote tab marker: a remote tab's row shows only the server icon on its second line until
  its folder is known (over a slow real ssh); a host renamed in Settings → Remote hosts shows
  its new name in the next hover card; Location off in the tab card settings hides the host
  line. On Windows: the server icon on the row and the card.

- Remote host status (rebuild app and server): over real ssh, Check on Settings → Remote
  hosts shows "Server running, N sessions" / "Server not running" with the version; a host
  that is off or unknown shows "Unreachable: ..." within ssh's 10 s connect timeout; a server
  built before `status` shows "Server too old to report status"; a daemon left running from
  an older protocol after updating the program shows "A server of another version is
  running"; an app of another protocol shows "speaks protocol N, this app M". Quitting the
  app mid-check leaves no `ssh` running past its timeout. On Windows: no console window
  flashes up during a check.

Git page switch and key:

- In the app: Ctrl+Shift+G from a terminal running a program (e.g. `cat`) opens the page and
  sends nothing to it; again goes back to the tab. With two tabs in different repositories,
  the key and the button show the selected tab's repository; the sidebar row returns to the
  one shown. The button's tooltip reads "Git (Ctrl+Shift+G)"; Settings → Keyboard lists
  "Show the Git page, or go back to the tab" and a rebind applies.
- Repository picker order (Windows, Linux): with tabs in three repositories named e.g.
  `zeta`, `Alpha`, `beta` and `zeta` selected, the page opens on `zeta` and the picker
  lists `Alpha`, `beta`, `zeta` with `zeta` checked; two same-named worktrees are listed by
  folder.

Tab hover card "Changed files" piece:

- In a repo with changes: Settings → Tab hover card shows "Changed files" (off) below
  "Changes"; the hovered tab's card shows `+N` without the file list. On: the list appears
  live, files open on click; Changes off hides both; Tab hover card off disables the row.

Multi-line paste warning:

- Plain `ssh` to a host whose shell has bracketed paste on doesn't ask; in a nested `sh` it
  asks.

Start failures open the window:

- Windows: a default shell whose program cannot start, with the automatic shell (Git Bash /
  PowerShell) working, still opens the fallback with its warning.

Window attention and title:

- A real X11 desktop (GNOME/KDE on Xorg): the urgency mark (highlighted taskbar entry) appears
  and clears when the window is focused.
- The taskbar / Alt+Tab label follows the selected tab, its "(N)" count and the Settings / Git
  pages (a Linux desktop).

Git page, diff view:

- Modified, added, deleted, renamed (staged), untracked, binary and CRLF files show right in
  the dark and light themes.
- An agent editing the selected file updates the diff without losing the scroll; Up/Down
  through many files stays responsive; the CPU is idle with the page shown and nothing
  changing.

Git page, commit:

- Commit from the page with the button and with Ctrl+Enter, then check `git log` in a shell
  tab; Enter adds a line, Tab moves to the list, Esc goes to the list.
- A failing hook in a real project (e.g. a lint hook): its output shows, the message and the
  staged files are kept.
- A commit with signing turned on (note how it behaves on Windows and Linux), and one while an
  agent tab is running in the same repository.
- The message grows to six lines, then scrolls; each repository keeps its draft when switching
  in the picker.

Git page, list divider:

- Windows and Linux: the pointer turns to the resize cursor over the edge between the list
  and the diff; dragging it past the window's edge and releasing there keeps the width.
- Windows (and Linux with display scaling): a Changes row with a long file name, one in a deep
  folder and a staged rename keep + / ↶ and the status letter in view and clickable at every
  list width and in a 720 px window; hovering the name shows the full path ("... from <old>"
  for the rename).

Git page, line and hunk staging:

- Stage a single line, a range across two hunks (Shift+click, drag) and a hunk, then compare
  with `git diff --cached` in a shell tab; unstage them again from the Staged diff.
- A CRLF file, a file without a final newline, a deleted file (staging part of it keeps the
  file in the index) and a new staged file (unstaging part of it).
- With an agent editing and staging the file meanwhile: no wrong lines are staged, an error
  shows instead.
- Keys in the diff: Up/Down over changed lines only, Shift+Up/Down, `S`/`U`, Shift+`S`/`U`,
  Escape twice; the right-click menu and the selection bar.

- Tabs saved as they change: rename, pin, color, group and move tabs, then kill the app
  (`kill -9`) and start it again: the arrangement is back. A second window shows "Tabs in
  this window aren't saved..." until closed; none with Restore previous tabs off.

- Resume on restore: a Claude Code tab with a conversation, closed and reopened, shows the bar;
  Resume it shows the old conversation (`--resume <id>`), Start new and typing a prompt hide
  the bar; a conversation deleted from `~/.claude/projects` gives the warning and a fresh
  Claude; `/clear` then close and reopen offers the new conversation; Copilot tabs show no bar.
  The `agentws-hook` installed with the app must be the new one (it sends the id).

- Changed files: the hover card lists them under `+N` and stays open while the pointer moves
  onto the list; clicking a file opens it in that tab's viewer (also with the settings page
  open, and for a non-selected tab). The explorer colors a file an agent writes within a
  second, and its parent folders; colors in light and dark themes are readable. Windows paths
  (`git rev-parse` gives `C:/...`) match the tree.

- Tab Back / Forward / Last tab: Ctrl+Alt+Left/Right and Ctrl+` work under GNOME, whose
  default workspace switch also uses Ctrl+Alt+Left/Right; Settings → Keyboard lists and
  rebinds them.

- Unsaved viewer edits: opening another file asks "Save changes?"; Save writes and goes on,
  Discard drops, Cancel keeps; Save on a file changed on disk asks first, and its Cancel
  cancels. Closing the window (title bar button, Alt+F4) with edits in two tabs asks once
  (Save all saves both and closes; Discard closes; Cancel keeps all), and after the
  question's Cancel button the next close asks again, also about busy tabs. Linux.

Subagent list (Claude Code 2.1.316, Copilot CLI 1.0.105):

- Real Claude Code: a background subagent (`run_in_background`) shows under the tab with its
  description while the main tab goes Idle, and goes away when it finishes; a subagent's
  permission prompt turns its row and the subagent count orange. Killing a background agent
  from the task panel removes it (else note it in docs/known-limitations.md).
- Real Copilot CLI: a sync and a background `task` subagent show and go away; under
  `--autopilot` its permission requests do not mark it waiting.
- Windows: the same, with the bare count after the name (blue, orange while one waits; no
  ring, still whether the list is out or folded in, a second digit not moving the name) and
  the list under the row, folded in and out by clicking the chevron or the number.
- Real Claude Code on Linux: with the list folded in and only background subagents running
  (tab Idle), the bare count shows and nothing animates (CPU stays at idle).

Agent running in place in a shell tab (from its `N` mark until the command's `D`):

- Linux and Windows: real Copilot CLI in place (`ConEmuANSI=ON copilot --plugin-dir
  "$AGENTWS_COPILOT_PLUGIN"` after the mark): Working spinner from progress, Waiting on a
  permission prompt, Mode line from the extension; Claude Code in Plan mode via hooks.
- zsh: the same as bash (mark by hand, status, title back at `D`, exit toast code from
  `exit=`).
- Typed `claude` / `copilot` (bash, zsh with oh-my-zsh, Git Bash on Windows): the real agents
  run in place with status (Copilot's Working spinner needs the `ConEmuANSI=ON` the function
  sets); `claude; sleep 5` shows teal Running for `sleep` once Claude exits, and a background
  tab gets one exit toast, at the agent's exit; `claude -p hi`, `claude --version`,
  `claude mcp list`, `copilot login`, `claude -p hi | cat`, `\claude` and `command claude`
  run unchanged; a `claude` alias in `~/.bashrc` / `~/.zshrc` is kept.
- Typed `claude` / `copilot` in PowerShell (pwsh 7 and Windows PowerShell 5.1, Windows and
  Linux; the pwsh tests only run where pwsh is installed, e.g. the Windows CI): the real
  `claude.exe`, npm's `claude.ps1` / `claude.cmd` shims and `copilot` run in place with status
  and see the terminal (a native program run from a function keeps the console); which of
  `claude.ps1` / `claude.cmd` `Get-Command` picks first; `claude -p hi`, `'hi' | claude -p`,
  `claude | Out-String`, `claude.exe`, `claude mcp list` run unchanged; a `claude` function
  in the profile is kept; Ctrl+C in Claude and Copilot (the X mark or the `D` ends the run,
  `ConEmuANSI` restored); a background tab's exit toast code; D's `exit=` after a failed
  program, a failed cmdlet and success; an oh-my-posh / starship prompt still shows the
  failure of the last command (`$?` restored before the user's prompt).
- Switch "Agent status for agents typed at the prompt" off (Settings → Terminal), then a new
  zsh (oh-my-zsh), PowerShell (pwsh 7 and 5.1), Git Bash and WSL bash tab: typed `claude` /
  `copilot` run unchanged with no agent icon, a `claude` alias of your own is untouched,
  `$AGENTWS_TYPED_AGENTS` / `$env:AGENTWS_TYPED_AGENTS` is unset in the shell; switched back
  on, the next new tab wraps them again and tabs already open keep their behavior.

Down enters the tab list during a search:

- Linux: type a search, press Down: the ring shows on the match and F2 renames
  it; Up in the field still steps through the matches.

Wine test runner:

- Linux with Wine: run `scripts/test-windows.sh`; the app tests finish serially with only
  `duplicate_shortcut_does_not_send_eof_to_the_original_terminal` skipped. Other crates run
  normally.

Copilot Autopilot permission hooks:

- Interactive Autopilot without `--allow-all`: check whether Copilot still asks the user (in
  `-p` mode, 1.0.105, it denies the tool instead; the app hides its permission events under
  Autopilot, so a real prompt there would show no Waiting). Otherwise Autopilot stays Working
  without a Waiting triangle, toast or attention shortcut target, while a real question still
  waits. Check mode changes with the optional extension, and `--mode autopilot` /
  `--autopilot` launches without it; `--yolo` alone is not Autopilot.

Sidebar and explorer opacity:

- On a composited Windows/Linux desktop, check Dark, Light and Sepia at 100 % and below:
  normal, selected and hovered sidebar/explorer rows stay readable; the file viewer,
  Settings, title bar, menus, cards, dialogs and toasts stay opaque. Check long explorer lists.
- Recheck the reported opacity leak on the affected desktop with its platform/compositor,
  theme, opacity, blur and a screenshot; distinguish the newly translucent panels from a leak.

Windows Mica client area:

- Check Windows 10's Acrylic fallback. Add a restart-only Mica caption/known limitation only
  if the live Windows check actually shows it cannot be removed.

Softer light theme:

- Terminal colors (Linux): Match theme follows each Theme; a fixed scheme repaints open
  tabs, alternate-screen programs (vim, htop) included; `ls --color`, git, dim text,
  selection and search highlights read well on Light and Sepia. Claude Code and Copilot CLI
  started in a light terminal pick readable colors (OSC 11).

Command history per shell:

- Windows: a second WSL distro records under its own chip, and a removed WSL distro with
  commands keeps its chip, with a generic icon.
- A German or French layout (Linux): Alt+letter switches; on a Cyrillic layout (Linux and
  Windows), clicking a chip does.
- Upgrade: with a `history.jsonl` written by the previous version, its commands show under
  "All" only and the previous version still reads the new file.

Dimmed git-ignored entries in the file explorer:

- A machine without git (Windows): nothing dims, with no console window flashing.

Agent status off shows in the UI:

- The status listener failing to start (e.g. a socket/pipe that can't be created) shows "could
  not start the status listener (...). Restart the app to retry."; with a broken default shell
  too, both warnings show, agent status first.

Clipboard writes setting:

- Linux: Settings → Terminal → Clipboard Ask / Allow / Deny (Windows: Deny can't block native
  clipboard writes, see docs/known-limitations.md).

Copilot working spinner:

- Linux: minimize/restore through a real window manager.

Feature switches (0.2.20-0.2.24):

- Running badge pulse with Activity animations on and off, on a hardware GPU.
- Terminal history switches: confirming the Clear history / Clear saved session commands
  dialogs, the last-session suggestion across a real restart, zsh and PowerShell, and two
  instances running together.
- File explorer and viewer switch: the "Open externally?" dialog and system launch, "Open
  settings file" while off, a hand edit of `settings.json` to off with an unsaved file, the
  prompt chain with two or more unsaved files, and Windows.
- Busy-close warnings: the Linux title bar's close button (not drivable under Xvfb).
- Clipboard notice: Copilot CLI's copy on Windows (Allow should then copy as before).
- `"keybindings"` overlay: vim's visual block with Ctrl+V unbound, a keystroke sequence
  (`ctrl-k ctrl-c`), the reload on saving `settings.json` in the file viewer, and Windows
  (PowerShell, cmd, Git Bash).
- Keyboard settings page: recording while a dialog or toast has the keyboard, closing the
  Settings row with its × while recording, AltGr and non-US layouts (`setxkbmap de`), the
  Ctrl+number hint in the tab hover card, the clipboard notice tooltips, and Windows
  (Super/Win key).
- Window opacity and blur: the desktop actually showing through and the blur, on GNOME
  Wayland (see-through, dropdown "Not available on this system", the title bar shadow over
  the background), KDE Plasma Wayland
  (Blur on and off live), X11 with a compositor (see-through) and without one (darker
  background) and Windows 10 (Acrylic; Mica shows the fallback caption and looks like
  Acrylic).

Earlier features (0.2.17-0.2.19), Windows and Linux unless noted:

- Workspace shortcut capture: Ctrl+Shift+D on a live shell, idle and while a command runs:
  the original stays open (no Ctrl+D sent to it); tab navigation and sidebar/explorer
  shortcuts work, and plain Ctrl+D still reaches the shell.
- Last-command persistence: run distinct useful commands in several integrated shell tabs,
  delete a saved command from HISTORY, close and reopen: the latest tab layout and
  suggestions, no deleted suggestion, no saves from a second guest instance. The UI stays
  responsive during frequent commands and shutdown with pending writes.
- Copilot plugin lifecycle: with two Copilot tabs, close/exit/relaunch one: only its plugin
  is removed; after an app crash, startup removes stale plugins but keeps a live instance's
  plugins and unrelated files. Launch agents with a quoted Windows path.
- Initial shell fallback (Windows): the persistent warning keeps the requested shell's
  failure reason.
- Light theme switch: an unchanged terminal palette, and Linux.
- Restore a shell tab's last command: run a useful command then `cd`/`ls`, restart: the
  useful command is suggested; Right/End accept, Tab/Enter pass through, dismissal, the
  narrow-window hint, crash recovery and forgetting across tabs. Windows: Git Bash and bash
  in WSL.
- Restart running commands (on): start `npm run dev` (or `sleep 999`) in a Bash, a Git Bash
  and a PowerShell tab, a finished command in another, close and reopen: only the running ones
  run again, once at their prompt, in their folder; typing during startup cancels; off: nothing
  runs. Windows: WSL bash.
- Agent launch arguments: quoted arguments, empty fields, malformed quotes, Claude
  `--permission-mode plan`/`--model opus` and Copilot `--mode plan`/`--yolo`; after changing
  the settings, duplicated and restored tabs keep the old arguments. On Windows, edits
  survive leaving the field, Enter, closing/reopening Settings and restart; clearing and
  resetting work, new tabs use the saved arguments, and Font family keeps its edits too.

File viewer off the UI thread, cached (reviews/combined-review.md):

- Open a text file, an image and a Markdown file from the explorer and by Ctrl+click on
  `file:line` in the terminal: each shows without a visible empty flash, and the cursor
  lands on the line.
- While a file is open, change it from a shell tab: the viewer follows; with unsaved edits
  it keeps them, and Ctrl+S then asks before overwriting. Hold Ctrl+S: no error, the file
  holds the last text.
- With the viewer open beside a tab printing output: typing in the raw view, scrolling the
  Markdown page, the `●` mark, Rendered / Raw, the image size in the header, hover and
  selection all redraw as before; switch the theme and drag the viewer divider.
- Expand folders in the explorer (a symlinked one too), then add and remove files in them
  from a shell tab: the tree follows. Delete and recreate an expanded folder: it follows
  again.

Packaged app on Linux: a smoke test and the About dialog's version and commit.

Remote hosts, folder choice in the `+` menu (Windows app, Linux host):

- With a remote shell tab selected, `cd` somewhere: the `+` menu's first entry reads
  "Shell · <host>" and its agents "Claude Code · <host>"; each opens on the host in that
  folder. The host submenu's Shell / Claude Code / Copilot CLI open there too, and in the home
  folder from a local tab or a tab on another host.
- Host submenu → Open in folder…: the field holds the selected tab's folder on that host, else
  the last answer (with its program picked), selected and focused. Enter and Open open it,
  Escape and Cancel close it without opening, an empty field opens the home folder, a missing
  folder gives the server's error toast; the new tab gets the keyboard once it opens.
- `settings.json`: the host gets `last_folder` and `last_program`, and keeps them when edited
  on the settings page.

- Tabs starting in the background (Windows and Linux; tests used stand-in sessions and programs
  that don't exist): with many saved tabs, the window shows at once with all of them, the selected
  one usable first, and each fills in with its folder and branch; clicking one still waiting starts
  it; text typed right after opening a tab reaches the shell; a tab with a folder on a slow share
  shows "Starting…" centered in the terminal, readable in light and dark themes; a Copilot tab still
  reports its status; Restart, Resume and an agent's exit to a shell switch without a visible flash;
  closing the window while tabs still start leaves no process and reopens them all next time.

- Cached file explorer and Merge Requests page (tests counted draws and checked the known inputs):
  hover, selection, rename field, menus, scrolling, resizing the panes, a theme change and the
  panel opacity all show at once in both.
