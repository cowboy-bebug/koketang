# kaninabe design

## What it is

kaninabe is a terminal UI for running many Claude Code sessions side by side,
organised by project. Each project session gets its own git worktree. The
author uses claude-squad today and wants kaninabe to replace it. The name is
Japanese for crab hot pot (many crabs simmering in one pot), and the command
is `kaninabe` (the author will alias it to `kn`).

It is a personal project and lives at `~/github.com/cowboy-bebug/kaninabe`.
It must stay generic, with nothing specific to the author's machine or
directory layout.

## Why

claude-squad works, but its UI makes a busy day hard to follow.

- Sessions sit in one flat list. Nothing groups them by repo, so it is hard to
  recall what each one was about.
- Sessions can't be renamed. claude-squad uses the title as the identity and
  refuses to change it after start.
- Sessions can't be reordered. They stay in creation order.
- There is no search.
- A session always starts in the directory claude-squad was launched from
  (`"."` is hardcoded), so there is no way to start one under a chosen repo.
- It keeps its own session state and worktrees under `~/.claude-squad`, apart
  from Claude Code's own sessions and transcripts. The author dislikes this.

Prior art the author has rejected or doesn't want to copy.

- `claude agents`, Claude Code's built-in background-session view, felt messy
  and unintuitive.
- epilande/ccmux covers similar ground. It assumes you already live in tmux,
  supports eight agents, and carries a daemon, notifications, a sidebar,
  handoff between agents and more. kaninabe aims to be much smaller.

The look the author wants is k9s. One dense, keyboard-driven screen, quiet
colours, and a help overlay for anything beyond the five most used keys.

Success means the author runs kaninabe every day instead of claude-squad, can
find any session by project and name in a couple of seconds, and never loses
work because of it.

## Goals

- Sessions grouped under their project, plus a separate group for global
  sessions.
- Rename, reorder and filter sessions.
- Start a session under a chosen project, or as a global session.
- Every project session isolated in its own worktree, branched from the
  project's default branch.
- See at a glance which sessions are running, waiting on the user, or idle,
  and what each was last doing.
- Attach to a session full screen and get back to kaninabe with one key.
- Sessions survive quitting kaninabe. A session whose tmux process is gone can
  be resumed with its Claude conversation intact.
- Use Claude Code's own session IDs and transcripts. kaninabe keeps only the
  small amount of metadata Claude doesn't (name, project, order, worktree).

## Non-goals

- Agents other than Claude Code (Codex, Cursor and so on).
- Remote machines, phones, or anything over the network.
- Desktop notifications.
- Starting a session from an existing branch or PR. Sessions always branch from
  the default branch (or the project's `base` override).
- Plain-branch sessions without a worktree.
- Managing ports, databases or other resources that parallel worktrees might
  fight over. That is left to the user.
- Committing, pushing or opening PRs on the user's behalf.
- Searching transcript contents. The filter matches names, projects and
  branches.
- Windows support.
- Importing existing claude-squad sessions. kaninabe starts clean, and the
  author will move anything still open by hand.

## Anti-goals

These would make kaninabe a failure even if it technically works.

- It gets busy. Every feature has to earn its place on the screen, and the
  footer never shows more than five keys.
- It loses work. Kill must never silently delete uncommitted changes or a
  branch with unpushed commits.
- It keeps its own copy of conversations or history alongside Claude's.
- It touches the user's own tmux server, tmux config or Claude settings.
- It bakes in the author's setup (hardcoded directories, scanning
  `~/github.com`, assuming GitLab or GitHub).
- The UI freezes while git, tmux or the network is slow.

## Constraints

- Rust, with ratatui 0.30 and crossterm 0.29.
- tmux is a hard dependency. kaninabe checks for it at startup and exits with a
  clear message if it is missing.
- git is a hard dependency. `gh` and `glab` are optional and only power the PR
  column.
- macOS first, Linux should work.
- Files follow the XDG base directory layout on both macOS and Linux (the
  `etcetera` crate's XDG strategy, so macOS uses `~/.config` and friends instead
  of `~/Library`).
- The UI thread never waits on a subprocess. All git, tmux, gh and glab calls
  run off the UI thread. (The author's earlier hn-tui awaited its fetch inside
  the draw loop, which is the pattern to avoid.)

## Approaches

**1. tmux hosts interactive Claude sessions (picked).** Each session is a tmux
session on kaninabe's private socket, running `claude --session-id <uuid>
--name <name>` in the session's worktree. The preview comes from
`capture-pane`. Status comes from Claude Code hooks that kaninabe injects with
`--settings`, and the LAST column comes from those same hooks. Attaching
hands the terminal to `tmux attach`, and `ctrl-q` detaches back. If tmux dies,
`claude --resume <uuid>` in the same worktree brings the conversation back.
The costs are the tmux dependency and polling for the preview.

**2. A front end over Claude Code background sessions.** Sessions would start
with `claude --bg`, be listed with `claude agents --json`, previewed with
`claude logs` and opened with `claude attach`. No tmux needed. It was rejected
because kaninabe would not control attach and detach (`claude attach` returns
to the agent view on `←` and suspends on `ctrl-z`, neither of which comes back
to kaninabe), the JSON shape is undocumented, and `claude logs` failed during
testing (`connect ENOENT .../control.sock`) on a session `agents --json`
listed as blocked.

**Dropped early.** Screen-scraping the pane for status (claude-squad's way) is
fragile and can't provide LAST. Running kaninabe's own PTY server would mean
rebuilding a small tmux.

The author picked approach 1.

## Concepts

**Project.** A git repository the user has added with `A`. kaninabe stores
its path and lets the user set per-project options in the config file.
Projects persist even with no sessions.

**Global session.** A session for work that isn't tied to a repo, such as
asking questions, feature-flag management, searching Confluence or using other
MCP servers. Global sessions all run in `$XDG_DATA_HOME/kaninabe/global` and
have no worktree or branch. Deep dives into a codebase belong in a project
session.

**Project session.** A session inside a project. It always gets its own
worktree and branch.

**Session identity.** A UUID generated by kaninabe and passed to Claude as
`--session-id`, so kaninabe's ID and Claude's are the same. The name is a
label and can change freely. tmux session names come from the UUID (for
example `kn-1a2b3c4d`) so renaming never touches tmux.

## Screens

### Home

Two boxed panels side by side. The left box, titled `sessions [N]`, lists the
sessions grouped under headings, with global sessions first and then each
project in the user's order. Each row shows a status glyph, the name, the
session's cost and how long ago it was last active. The right box is a live
preview of the selected session. Its top border holds the `preview` and `git`
tabs and the session name. The selected session's branch, diff, PR, model,
context and cost live in the details box under the session list. The top line
shows the app name on the left and the number of waiting sessions on the right.

```
 kaninabe                                                     ◎ 1 waiting
 ┌ sessions [3] ──────────────────┐┌ vet partner ─ elim/vet-partner ─ +214 −37 ─ $1.80 ┐
 │ ▾ global                       ││ ● I've updated the referral summary to read       │
 │   ○ confluence      $0.42   2d ││   the vet partner from the consult context.       │
 │ ▾ consultation                 ││                                                   │
 │   ◎ vet partner     $1.80   3m ││ ╭─ Edit file  src/referral/ReferralSummary.tsx    │
 │   ● procedure flags $0.95   1s ││ │ -  const partner = props.partner                │
 │ ▸ org                          ││ ╰─                                                │
 └────────────────────────────────┘└───────────────────────────────────────────────────┘
  enter attach  ·  n new  ·  r rename  ·  d dashboard  ·  / filter  ·  ? help
```

- Status glyphs: a turning half circle (`◐◓◑◒`) for running, `◎` waiting, a
  filled green `●` idle (Claude is up and it is the user's turn) and an empty
  green `○` paused (no Claude running). Filled means alive, empty means asleep.
- Headings show `▾` when open and `▸` when collapsed, so the label never
  moves.
- The cursor starts on the first session. With a heading selected, the
  preview box shows the group's session count and the keys that act on it.
- With no projects and no sessions, the list shows a placeholder line,
  `n start a session  ·  A add a project`.
- On a terminal narrower than 100 columns the preview box is hidden and the
  sessions box takes the full width.
- The sessions box takes about 30% of the width, between 36 and 50 columns,
  and a blank line separates each group from the one above it.
- The sessions box is only as tall as its rows. Below it, a details box shows
  the selected session's project, branch, diff, PR, model and context, cost, age
  and last activity, and LAST wrapped to fit. A selected heading shows its
  session count and path. When the whole list and an eight-row details box don't
  both fit, the list takes the full column and the details box is left out.
- Panels sit one column apart, about 8px, the closest a terminal gets to the
  common 8-point spacing grid, so separate panels read as separate. A blank row
  separates the tab strip from the panels, except on terminals under 20 rows.
- A tab strip sits between the header and the panels, reading `1 home   2
  dashboard`. It works like a row above the list. `k` at the top of the list
  moves the cursor onto it, `h` and `l` then switch tabs, and `j` goes back
  down. The current tab is a solid pill in reverse video, and turns into the
  cyan cursor bar while the strip holds the cursor. Other tabs show their number
  in blue and their name dimmed. The digits jump to a tab from anywhere. More
  tabs are expected, so the keys are not tied to a particular screen.
- Both screens sit under a boxed header in the style of k9s, titled
  `kaninabe <version>`. It shows the session and project count, the
  non-zero status counts, the total cost and any active filter on the left,
  and a `kaninabe` ASCII logo on the right. Below 20 rows or 60 columns the
  header shrinks back to a single top line.

### Git view

`tab` on a project session opens a magit-style, read-only git view inside the
preview box. Its title holds `preview` and `git` as tabs, the active one a
reverse-video pill like the top tabs. The top half lists `Head:` and `Base:`
lines, then foldable sections for untracked files, changes and recent commits.
Recent commits is one log: the branch's own commits, a `── <base> ──` divider at
the fork point, then the base history dimmed. The bottom half shows the selected
commit (`git show`) or file diff in colour and follows the cursor.

In the view, `j` `k` move, `gg` `G` jump to the first and last rows, `J` `K`
scroll the detail, and `enter` opens the item in the pager. `tab` on a section
heading folds it, and `tab` on a file or commit goes back to the preview, the
same split as on home. `q` or `esc` also goes back. Short hashes are yellow, as
git colours them. The data refreshes every five seconds while the view is open.
Global sessions have no git view.

### Dashboard

The dashboard is the second tab, a boxed, full-width table of every session. The
box title shows the session count and the sort order. Waiting sessions sort
first by default. The column header row takes the cursor, between the tab strip
and the first row. On it, `h` `l` move between columns and `enter` sorts by the
one under the cursor, or flips the direction when it already sorts. Text, age
and last active start ascending (newest first for times), and diff, PR, context
and cost start with the biggest first. The sorted column is cyan with a ▴ or ▾
chevron, and blank cells always sort last. A totals strip sits at the top of the
box.

```
 kaninabe                                                     ◎ 1 waiting
 ┌ dashboard [3] · sort status ▴ ────────────────────────────────────────────────────────┐
 │ ● 1 running   ◎ 1 waiting   ○ 1 idle   ◌ 0 paused    +270 −48   1 PR   $3.17        │
 │ ───────────────────────────────────────────────────────────────────────────────────── │
 │    NAME             REPO          BRANCH            DIFF      PR    COST   AGE  ACTIVE  LAST │
 │ ◎  vet partner      consultation  elim/vet-partner  +214 −37  !961  $1.80  1d   3m      Do you want…│
 │ ●  procedure flags  consultation  el/proc-flags     +56 −11         $0.95  5h   1s      Bash(pnpm test)│
 │ ○  confluence       global                                          $0.42  2d   2d      idle  │
 └───────────────────────────────────────────────────────────────────────────────────────┘
  enter attach  ·  d back  ·  / filter  ·  ? help
```

- LAST says what the session is doing now, or else what Claude last said
  (see LAST below), truncated to fit. Waiting rows show it in the waiting
  colour. When there is nothing to say yet, LAST shows the session's state
  (`idle`, `running`, `waiting`) dimmed.
- AGE is time since the session was created. ACTIVE is time since its last
  status change.
- Global sessions show `global` under REPO and leave BRANCH, DIFF and PR
  blank.
- BRANCH, DIFF, PR and COST are hidden when they are blank for every session
  on screen, and LAST takes their width.

### History

The third tab lists killed sessions, newest first, in a full-width table:
NAME, REPO, BRANCH, COST (right-aligned), LIVED (created to killed) and KILLED
(how long ago). `/` filters it by name or project.

The box title holds two tabs, `killed [N]` and `conversation`, the active one a
reverse-video pill like the home preview's `preview` and `git`. `tab` on a row
switches the whole box to that session's conversation, read-only, and the title
adds `─ <name>`. Prompts are bold after `❯`, replies follow `●`, each tool call
is one grey `· Name(argument)` line with its result left out, and a `── /clear
──` divider separates conversations. In the conversation, `j` `k` scroll a line,
`J` `K` scroll ten, `gg` `G` jump to the start and end, and `tab`, `q` or `esc`
switch back to the table, which is also where you pick another session.

Transcripts come from Claude Code's own files,
`<claude config>/projects/*/<conversation id>.jsonl` (`$CLAUDE_CONFIG_DIR`, else
`~/.claude`), read on a background thread and cached for the run. Conversation
ids missing a transcript are skipped, and a session with none says so. Claude
Code removes transcripts older than its `cleanupPeriodDays`, so very old history
can lose its conversation while keeping its row.

### Dialogs

Every pop-up (help and the dialogs below) is a bordered box whose title sits in
the top border as a reverse-video bold pill, the same style as the active top
tab and preview tab, with the border carrying on after it. The border is cyan,
and the kill confirm's border and pill are red.

At startup, before taking over the screen, kaninabe asks the terminal for its
foreground and background colours (OSC 10 and 11, through
`terminal-colorsaurus`, waiting at most 300ms). When it answers, pop-ups are
filled with the background mixed 14% toward the foreground, a little darker on a
light theme and a little lighter on a dark one, like a card on a web page. When
it doesn't, pop-ups keep the terminal's own background. Switching the terminal
theme takes effect on the next start.

- **New session.** A single text field for the name. Nothing else.
- **Add project.** A fuzzy picker in the style of fzf or Telescope. It lists git
  repositories found under the home folder (the current repository first,
  existing projects left out) and narrows them as the user types. `↑` `↓`
  `ctrl-j` `ctrl-k` `ctrl-n` `ctrl-p` move the highlight, `tab` copies it into
  the input, and `enter` adds it. When nothing matches, `enter` adds the typed
  path, which must be inside a git repository. kaninabe stores the repository's
  top level.
- **Rename.** A text field pre-filled with the current name.
- **Kill confirm.** States what will happen, including any uncommitted files
  that will be lost and whether the branch will be kept.
- **Help.** `?` shows every key, grouped under Navigate, Sessions,
  Projects, Git view and General.

### Colours

kaninabe relies on the terminal's theme so it reads in light and dark themes
alike. It uses only the 16 named colours plus bold, underline and dim, never
fixed 256 or RGB colours, and never white, light grey or black for text (they
vanish on one of the two kinds of theme).

- Structure (panel titles, group headings, help sections) is bold in the
  normal text colour. The current tab is a reverse-video pill.
- Cyan only marks the cursor. The selected row in the session list, the
  dashboard, the git view and the picker gets a cyan `▌` at its left edge and
  turns bold, keeping all its own colours. A focused tab is the one place that
  uses a cyan background.
- Yellow means attention: a waiting session's LAST text, context or limits at
  80% or more, and the logo.
- Blue means something you can press (keys in footers and help), and also
  PR numbers.
- Green is the colour of every session glyph (running, waiting, idle and
  paused); the shape tells them apart, and waiting also pulses. Green and red
  are also diff lines added and removed. Magenta is the model.
- Dark grey (bright black) is metadata, borders and per-session costs. The
  header total stays in the normal text colour.

Tabs and headings follow one rule: pills are tabs you can switch, cyan text is a
heading that isn't one. Every row of tabs (the top strip, the preview box and
the history box) is drawn by one helper. Every tab, active or not, takes the
same width (one space of padding each side, one space between tabs), so
switching tabs only changes which one is filled and never moves a label. The
active tab is a bold reverse-video pill, cyan instead when the cursor is on the
top strip. Inactive tabs are plain text in the default colour, with the top
strip's number keys in blue. After the last tab come a space, `─` and the
subject: the session name in cyan, or the history count in yellow. Plain box
titles (`sessions [13]`, the details box, the dashboard) stay cyan headings with
a yellow count.

### Animation

Animation only says that something is happening, and stops when nothing is.
Frames advance about 8 times a second, and only while the intro plays, a
session is running, waiting, starting or stopping, or the picker is
scanning. `animations = false` in `config.toml` turns all of it off.

- On load the crab rises out of the pot, snaps its claws twice and settles.
- While any session runs, bubbles rise beside the crab; while one is waiting
  on the user, its claws snap open and shut; otherwise it sits still.
- Running sessions show a turning half-filled circle (`◐ ◓ ◑ ◒`) instead of `●`,
  and starting or stopping sessions show it dimmed instead of `…`.
- Waiting sessions pulse between bold and normal.
- The add-project picker shows `◐ scanning…` until the repo scan lands.

## Keys

| Key | Where | Action |
|---|---|---|
| `j` `k` and arrows | lists | move |
| `enter` or `l` | session | attach (resumes first if paused) |
| `tab` | group heading | collapse or expand the group |
| `tab` | session | toggle the preview and the git view |
| `gg` `G` | any list | jump to the top or bottom |
| `ctrl-q` | inside a session | detach back to kaninabe |
| `ctrl-q` | kaninabe | attach to the last session again (Claude or shell) |
| `n` | on a project or its sessions | new project session |
| `n` | anywhere else | new global session |
| `A` | anywhere | add a project |
| `r` | session | rename |
| `alt-j` `alt-k` or `alt-↑` `alt-↓` | session | move within its group |
| `alt-j` `alt-k` or `alt-↑` `alt-↓` | project heading | move the project |
| `/` | lists | filter by name, project or branch |
| `ctrl-j` `ctrl-k` | while typing a filter | move through the matches without leaving the filter |
| `s` | session | open a shell in the session's directory |
| `v` | project session | view the full diff against the base |
| `p` | session | pause or resume |
| `R` | session | restart Claude on the same conversation (twice if busy) |
| `x` | session | kill (with confirm) |
| `D` | project heading or session | remove the project, only when it has no sessions |
| `k` | top of a list | move the cursor up onto the tab strip |
| `h` `l` `tab` `shift-tab` | tab strip | previous or next tab (wraps) |
| `j` or `enter` | tab strip | back down to the top of the list |
| `1` `2` `3` | anywhere | jump to the home, dashboard or history tab |
| `tab` | history row | open or close the conversation |
| `j` `k` `J` `K` | open conversation | scroll it by one line or ten |
| `gg` `G` | open conversation | jump to its start or end |
| `k` | top dashboard row | move the cursor up onto the column header |
| `h` `l` `enter` | dashboard header | pick a column, sort by it or flip it |
| `?` | anywhere | help |
| `Q` | anywhere | quit (sessions keep running); plain `q` says so |

`esc` closes any dialog, filter or overlay.

The keys beyond the agreed ones (`n`, `A`, `d`, the dashboard's `o`, and the
home footer) were proposed during design and not explicitly confirmed. They
follow k9s and claude-squad habits and the author can change them.

## Session lifecycle

### Creating a project session

1. Ask for the name.
2. Work out the base. Use the project's `base` setting if set. Otherwise run
   `git fetch origin` and use the remote's default branch
   (`refs/remotes/origin/HEAD`). If the fetch fails, fall back to the local
   default branch and say so in the status line.
3. Create the branch and worktree with `git worktree add -b <branch> <path>
   <base>`. The branch is `<branch_prefix><slug-of-name>`. If that branch
   already exists, add a short suffix.
4. Copy each path in the project's `copy` list from the main checkout into the
   worktree, keeping relative paths. Missing files are skipped with a warning.
5. Start the tmux session in the worktree. If the project has a `setup`
   command, run it first in the same pane so its output shows in the preview,
   then start Claude. If setup fails, keep the pane open on a shell so the user
   can see why.
6. Start Claude with `claude --session-id <uuid> --name <name> --settings
   <kaninabe hooks file>`.

Creation runs in the background. The new row appears straight away with a
"creating" state and fills in when ready.

### Creating a global session

Ask for the name, then start Claude in `$XDG_DATA_HOME/kaninabe/global` the
same way, with no worktree, copy or setup.

### Attaching and detaching

`enter` restores the terminal (leaves the alternate screen and raw mode), runs
`tmux -L kaninabe attach -t <session>` with inherited stdio, waits for it to
exit, then re-enters the TUI and redraws. kaninabe's tmux config has no prefix
key and binds `ctrl-q` in the root table to `detach-client`, so every other
key goes straight to Claude. If kaninabe itself runs inside tmux, it clears
`TMUX` for the attach so the nested attach works.

### Shell

`s` opens a shell (`$SHELL`) in a second tmux window of the same session,
in the session's directory, and attaches to it. `ctrl-q` returns to kaninabe.
Running `s` again reuses the window if it still exists. `enter` always
attaches to the Claude window, and the preview always shows it.

### Diff

`v` suspends the TUI and runs `git diff <base>...` plus uncommitted changes in
the worktree through the user's pager. Quitting the pager returns to
kaninabe.

### Rename

Changes kaninabe's name for the session only. The branch, the worktree folder
and the tmux session name stay as they are, which keeps pushed branches and
open PRs intact. The new name is passed as `--name` the next time Claude is
started or resumed for that session.

### Reorder

`J` and `K` swap a session with its neighbour inside its group, or a project
with its neighbour. The order is saved immediately. Global stays at the top.

### Filter

`/` opens a filter line. Typing narrows both screens to sessions whose name,
project or branch contains the text (case-insensitive). Groups with no matches
are hidden. `esc` clears it. Fuzzy matching is the builder's call.

### Pause and resume

Pause stops Claude and kills the session's tmux session. The worktree, the
branch and any uncommitted changes stay exactly as they are. kaninabe does not
commit anything. Resume (`p` again, or `enter`) starts a new tmux session in
the same directory running `claude --resume <uuid> --name <name> --settings
<hooks file>`.

### Restart

`R` restarts a session's Claude so it picks up a newer `claude` binary. It
kills the tmux session and launches it again exactly as resume does: same
worktree, and `--resume` on the latest conversation when the session has been
prompted. The shell window goes with the tmux session. A paused session just
resumes. While Claude is running or waiting on a question or permission, the
first `R` only says "Claude is busy, press R again to restart anyway", and a
second `R` on the same session within five seconds restarts it.

### Kill

Kill always asks first. After confirming, kaninabe

1. kills the tmux session,
2. removes the worktree (forcing past uncommitted changes, which the confirm
   dialog listed),
3. deletes the branch only when every commit on it beyond the base is also on
   a remote. Otherwise the branch is kept and the status line says so,
4. drops the session from state.

Killing a global session only does steps 1 and 4. Claude's transcript is left
alone in every case.

Before step 4, kaninabe appends a record to `history.jsonl`: id, name, project,
branch and whether it was kept, created and killed times, final cost, and every
conversation id the session used, read from its status and cost files on disk.
The status file keeps that list, adding the hook's `session_id` on each prompt
that brings a new one, so `/clear` doesn't lose earlier conversations. The list
starts with the kaninabe id, which a fresh session's first conversation uses,
and falls back to the latest resume id for sessions from before the list
existed.

### Quitting and starting kaninabe

`q` quits kaninabe and leaves every tmux session running. On start, kaninabe
loads its state and checks each session against tmux. A session whose tmux
session is gone (after a reboot, say) is shown as paused and resumes the same
way. Worktrees whose directory has disappeared stay in the list, flagged in
the row.

## Status, LAST, preview and stats

### Status from hooks

kaninabe writes a settings file containing hooks and passes it to Claude with
`--settings`, so the user's own Claude settings are never edited. Each hook
runs `<path to kaninabe> hook <event>`, which reads the hook's JSON from stdin
(it includes Claude's `session_id`, which is kaninabe's UUID) and writes the
new state to `$XDG_STATE_HOME/kaninabe/status/<uuid>.json` with a timestamp.

| Hook | State |
|---|---|
| `UserPromptSubmit`, `PostToolUse` | running |
| `PreToolUse` for `AskUserQuestion` or `ExitPlanMode` | waiting |
| `PreToolUse` for any other tool | running |
| `Notification` of type `permission_prompt` | waiting |
| `Notification` of type `idle_prompt` | no change |
| `Stop`, `SessionStart` | idle |

Waiting means Claude is blocked on the user mid-turn (a permission prompt, a
question, or a plan to approve). Idle means Claude finished its turn, and it
stays idle however long the user takes to reply. `PostToolUse` moves a waiting
session back to running once the user answers. This mapping is the designer's
call.

Each status file also records what the session is doing now, which feeds
LAST. A waiting state stores the notification's `message`, or the question or
plan text from the tool input. A running state stores a short summary of the
tool in progress (for example `Bash(pnpm test)` or `Edit ReferralSummary.tsx`).

The TUI picks up status files on each tick (or with a file watcher, builder's
call). ACTIVE is the age of the latest status timestamp.

### LAST

LAST follows this order, first match wins.

1. Paused sessions show "paused".
2. Waiting sessions show what Claude is asking, from the status file.
3. Running sessions show the tool in progress, from the status file. If the
   latest event was a prompt with no tool yet, fall through.
4. Otherwise, the first non-empty line of Claude's last message, which the
   `Stop` hook delivers as `last_assistant_message`.

This order matches the dashboard mockup the author picked, and is the
designer's call.

### Preview

The selected session's pane, captured with `tmux capture-pane -p -e -J` about
twice a second and converted with `ansi-to-tui`. Only the selected session is
captured. Unchanged output skips the redraw.

### Diff stats and PR

Diff stats are `git diff --shortstat <base>...` plus uncommitted changes,
refreshed every few seconds in the background for project sessions. The PR
column uses `gh` for GitHub remotes and `glab` for GitLab remotes, looking up
an open PR or MR for the session's branch. If neither tool is installed or the
lookup fails, the column stays blank. PR lookups are cached and refreshed
slowly (around a minute).

### Cost

Claude Code hands its status line command a JSON payload whose
`cost.total_cost_usd` is the running cost of that Claude process. It keeps
counting across `/clear`, and a resumed conversation starts from its earlier
total (both checked against Claude Code 2.1.332). kaninabe's settings file
sets `statusLine` to `<path to kaninabe> statusline`. That command reads the
payload, records the first and highest totals for the current Claude run
(the pane exports `KANINABE_RUN`, the Claude process id) in
`status/<kaninabe id>.cost.json`, then runs the user's own status line
command (from the project's `.claude/settings.local.json`, then
`.claude/settings.json`, then `~/.claude/settings.json`) with the same input
and passes its output through.

A session's cost is the sum over its runs of highest minus first, so a
resume only adds what the new run spends. Costs show as `$0.42`, and as
whole dollars from `$100`. A session with no recorded cost
shows nothing. On a subscription the number is what the API would have
charged, which is still useful for comparing sessions.

Killing a session adds its cost to `status/spent.json` before its cost file is
deleted. The header's cost is the sum over live sessions, and once anything has
been killed it also shows `$N all time`, the live sum plus `spent.json`, so the
running total never goes down.

### Model, context and limits

The same status line payload carries `model.display_name`,
`context_window.used_percentage` and `rate_limits` (`five_hour` and
`seven_day`, each with `used_percentage` and `resets_at`). The wrapper keeps
the latest of these in `status/<kaninabe id>.usage.json`. The dashboard shows
MODEL and CTX columns (hidden when blank), the preview title adds the model
and `6% ctx`, and context at 80% or more shows in the waiting colour. Limits
belong to the account, so the header shows them once, from the session that
reported most recently, on two rows of the header (see below).

The header's left side fills the same four lines as the mascot, as labelled
rows like the details box:

```
sessions  16 in 8 projects   ◐ 1 running   ● 15 idle
cost      $330 · $346 all time
session   5-hour  [▓░░░░░░░░░] 4% (resets 12:00)
          weekly  [░░░░░░░░░░] 2% (resets Fri 09:00)
```

The first row adds `filter /text` when a filter is set. Each limit bar has ten
cells, filled in tenths rounded up, and the bar and its percentage are green,
yellow or red by how full it is. The 5-hour reset is a local clock time and the
weekly reset adds the weekday.

## Files

| Path | Contents |
|---|---|
| `$XDG_CONFIG_HOME/kaninabe/config.toml` | user settings, hand edited |
| `$XDG_STATE_HOME/kaninabe/state.json` | projects, sessions, order |
| `$XDG_STATE_HOME/kaninabe/status/` | per-session status from hooks |
| `$XDG_STATE_HOME/kaninabe/history.jsonl` | one record per killed session |
| `$XDG_STATE_HOME/kaninabe/log/` | logs |
| `$XDG_STATE_HOME/kaninabe/tmux.conf` | generated tmux config |
| `$XDG_STATE_HOME/kaninabe/claude-settings.json` | generated hooks |
| `$XDG_DATA_HOME/kaninabe/global/` | working directory for global sessions |
| `$XDG_DATA_HOME/kaninabe/worktrees/<project>/<slug>-<shortid>/` | worktrees |

Worktrees live outside the repository so they never show up in the repo's
`git status` or tooling. The worktree folder is never renamed.

### config.toml

```toml
branch_prefix = ""

[[project]]
path          = "~/code/my-app"
copy          = ["apps/web/.env.local", ".claude/settings.local.json"]
setup         = "pnpm install"
base          = "origin/develop"
branch_prefix = "me/"
```

Every key is optional. `[[project]]` entries hold settings only and are
matched to projects by path. A project is added with `A`, which records it in
`state.json`. If a project has no entry in the config file it uses the
defaults. Keeping the project list in state and settings in config means
kaninabe never rewrites the user's hand-edited file. This split is the
designer's call.

### state.json

Holds the ordered project list (path), and for each session its UUID, name,
project (or global), branch, base, worktree path, created
time, order within its group and whether it is paused. Writes are atomic
(write a temp file, then rename).

### tmux

kaninabe always runs tmux as `tmux -L kaninabe -f <generated tmux.conf>`, a
private server that never touches the user's own tmux. The generated config
removes the prefix key, binds `ctrl-q` to `detach-client`, sets `escape-time 0`,
and sets a generous history limit. It also puts a one-line status bar at the
bottom of every attached session, as tmux and claude-squad do, so it never looks
like a bare Claude. The bar shows a `kaninabe` badge, the session name and
project (and `shell` in the shell window) on the left, and `ctrl-q detach` on
the right. Attaching sets the label, and kaninabe reloads the config into a
running server at startup.

## Decided by the author

- Rust and ratatui. tmux as a hard dependency.
- Home is the side-by-side layout above. The dashboard tab is the
  full-width table with LAST.
- `A` adds a project from a path prompt pre-filled with the current directory.
  No scanning of hardcoded directories.
- `n` on a project creates a project session, and `n` elsewhere creates a
  global session. Global sessions get their own group at the top. Empty state
  shows the placeholder line.
- Global sessions are for non-code work. Deep dives go in projects.
- XDG paths as listed above.
- Every project session gets its own worktree, branched from the default
  branch after a fetch, with a per-project `base` override.
- Per-project `copy` and `setup`, plus `branch_prefix`. Port clashes are left
  to the user.
- The new-session dialog asks for the name only.
- Kill removes the worktree and keeps the branch when it has unpushed commits.
- Pause stops the session and keeps the worktree as it is, with no
  auto-commit.
- Approach 1 for the session backend.
- The name `kaninabe`.

## Left to the builder

- Threads with channels or an async runtime, as long as the UI never blocks.
- Module layout, error handling, logging crate.
- Text input widget (tui-textarea is stale, so a small hand-rolled input or
  `tui-input` both work).
- Fuzzy or substring filtering.
- Exact colours, the narrow-terminal cut-off, refresh intervals.
- How the default branch is found when `origin/HEAD` is unset (try `main`,
  then `master`).
- How project headings tell apart two repos with the same folder name (for
  example by adding the parent folder).
- Guarding against two kaninabe instances writing state at once (a lock file
  is enough).
- Branch-name slugging and collision suffixes.
- Formatting conventions. The author's earlier Rust TUIs used
  `hard_tabs = true` in `.rustfmt.toml` and an App struct with a mode enum,
  key enum and stateful lists, which are fine to follow.

## Checked during planning

These assumptions about Claude Code 2.1.332 were tested in a throwaway tmux
session before planning.

- **Trust prompt.** A worktree inherits trust from its main repository, even
  when the worktree lives outside it. A plain folder inherits trust from a
  trusted parent, so the global folder needs trusting once. A nested git
  repository does not inherit and asks again.
- **Hooks through `--settings`.** Hooks in a `--settings` file fire for every
  event used here. The user's own hooks live in their settings file untouched.
- **Notification type.** Permission prompts arrive as `Notification` with
  `notification_type` set to `permission_prompt` and the generic message
  "Claude needs your permission". The pending tool comes from the
  `PreToolUse` event just before it.
- **Session ID on resume.** `claude --resume <uuid>` reports the same
  `session_id`, with `source` set to `resume`.
- **Stop payload.** `Stop` carries `last_assistant_message`, so LAST is taken
  from the hook and the transcript is never read.
- **Resume before any prompt.** Still unverified. kaninabe records whether a
  prompt was ever submitted and starts fresh with the same `--session-id`
  when none was.
