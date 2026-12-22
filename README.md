<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/mascot-dark.gif">
    <img src="assets/mascot.gif" width="240" alt="koketang mascot">
  </picture>
</p>

# koketang ([꽃게탕](https://en.namu.wiki/w/꽃게탕))

A Claude Code multiplexer and session manager, built on tmux.
Inspired by [claude-squad](https://github.com/smtg-ai/claude-squad).

[![CI](https://github.com/cowboy-bebug/koketang/actions/workflows/ci.yml/badge.svg)](https://github.com/cowboy-bebug/koketang/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/cowboy-bebug/koketang)](https://github.com/cowboy-bebug/koketang/releases/latest)
[![License](https://img.shields.io/github/license/cowboy-bebug/koketang)](LICENSE)

![koketang demo](assets/demo.gif)

## Features

- Every session's status (running, waiting for you or idle), cost, context,
  model and last message
- Sessions grouped by project (a git repo), and projects into groups of your
  own
- Each session gets its own git worktree and branch, so parallel sessions don't
  clash, or runs in the project folder itself (no worktree)
- Per-project config copies files like `.env` into new worktrees and runs a
  setup command before Claude starts
- Its own tmux server with no prefix key to remember (`ctrl-q` detaches), so
  your tmux config stays untouched
- `alt-n` captures a TODO from anywhere, even inside a session; start a session
  from it later
- Git view of each session's untracked files, changes and commits
- A sortable table of every session, with branch, diff, open PR (`gh` or
  `glab`), model, context and cost
- Dashboard with this month's spend, budget, weekly limit, activity and cost by
  project
- Pause a session to stop Claude and resume it later; killed sessions keep their
  conversation
- A mascot that bubbles while Claude works and snaps its claws when a session
  needs you

<table>
  <tr>
    <td><img src="assets/home.png" alt="home"></td>
    <td><img src="assets/dashboard.png" alt="dashboard"></td>
    <td><img src="assets/sessions.png" alt="sessions"></td>
  </tr>
  <tr>
    <td align="center">home</td>
    <td align="center">dashboard</td>
    <td align="center">sessions</td>
  </tr>
</table>

## Quickstart

```sh
brew install cowboy-bebug/tap/koketang
koketang
```

1. Press `A` to add a project from the git repos in your home folder.
2. Press `n` to start a session. `tab` switches between a worktree and the
   project folder.
3. Press `enter` to attach, and `ctrl-q` to come back.
4. Press `x` to kill the session when you're done.

## Requirements

- macOS or Linux, on arm64 or x86_64
- tmux 3.3 or newer (on 3.6 or newer, the `alt-n` popup also shows a faded
  copy of the window behind it)
- git
- [Claude Code](https://code.claude.com/docs) (`claude` on
  your `PATH`)
- Optionally `gh` or `glab`, to show each session's open PR

## Install

```sh
brew install cowboy-bebug/tap/koketang
```

Or with the shell installer.

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/cowboy-bebug/koketang/releases/latest/download/koketang-installer.sh | sh
```

Both also install `kkt` as a shorter name. Building from source needs Rust 1.89
or newer.

```sh
cargo install --git https://github.com/cowboy-bebug/koketang
```

## Usage

Quitting koketang leaves your sessions running.

| Key           | Action                                   |
|---------------|------------------------------------------|
| `j` `k`       | move                                     |
| `enter`       | attach                                   |
| `ctrl-q`      | detach                                   |
| `h` `l`       | collapse or expand, `l` again for TODOs  |
| `tab`         | fold a project, or a session's git view  |
| `n`           | new session                              |
| `x`           | kill                                     |
| `alt-n`       | capture a TODO, from anywhere            |
| `?`           | every key                                |

<details>
<summary>All keys</summary>

**Navigate**

| Key           | Action                                   |
|---------------|------------------------------------------|
| `j` `k`       | move, `k` at the top for the tabs        |
| `enter` `l`   | attach, expand a project, or its TODOs   |
| `h`           | collapse, go up, or back from a pane     |
| `tab`         | fold a project, or a session's git view  |
| `shift-tab`   | fold or unfold every project             |
| `gg` `G`      | jump to the top or bottom                |
| `1` `2` `3`   | home, dashboard, sessions                |
| `/`           | filter sessions                          |
| `esc`         | close a dialog, clear the filter         |

**Sessions**

| Key           | Action                                   |
|---------------|------------------------------------------|
| `n`           | new session                              |
| `r`           | rename                                   |
| `s`           | shell in its folder                      |
| `v`           | full diff against the base               |
| `p`           | pause or resume                          |
| `R`           | restart Claude                           |
| `x`           | kill                                     |
| `alt-j` `k`   | move up or down                          |
| `ctrl-q`      | detach, or back to the last session      |

**Projects**

| Key           | Action                                   |
|---------------|------------------------------------------|
| `A`           | add a project                            |
| `D`           | remove it, if it has no sessions         |
| `N`           | new group                                |
| `m`           | move to a group                          |

**TODOs**

| Key           | Action                                   |
|---------------|------------------------------------------|
| `alt-n`       | capture a TODO, from anywhere            |
| `enter`       | start a session from it, or attach       |
| `e`           | edit                                     |
| `d`           | mark done, or reopen                     |
| `x`           | delete                                   |
| `alt-j` `k`   | move up or down                          |
| `tab`         | fold a section                           |
| `h`           | back to the sessions                     |

**Git view**

| Key           | Action                                   |
|---------------|------------------------------------------|
| `tab`         | fold a section                           |
| `h`           | back to the sessions                     |
| `J` `K`       | scroll the detail                        |
| `enter`       | open in your pager                       |

**Killed sessions**

| Key           | Action                                   |
|---------------|------------------------------------------|
| `tab`         | show the conversation                    |
| `x`           | delete forever                           |
| `j` `k` `J` `K` | scroll it, by 1 or 10                  |

</details>

On macOS, set your terminal's Option key to send Alt (or Meta, or Esc+) so
`alt-n` and `alt-j/k` work.

## Configuration

Optional, in `~/.config/koketang/config.toml`.

```toml
branch_prefix  = "me/"
monthly_budget = 200          # shown against your projected spend
animations     = true         # the mascot in the header
metrics        = true         # the dashboard's activity charts

[[project]]
path  = "~/code/my-app"
copy  = [".env.local"]        # copied into each new worktree
setup = "pnpm install"        # run before Claude starts
base  = "origin/develop"      # branch new worktrees start from
```

## How it works

koketang starts its own tmux server, separate from yours, and runs Claude in a
tmux session per koketang session. Claude hooks report whether each one is
running, waiting or idle.

The hooks and koketang's status line reach each session through Claude's
`--settings` flag, so your `~/.claude/settings.json` stays as it is and your
own status line still shows. The tmux server reads its own config, so your
`~/.tmux.conf` is left alone too.

| Path                         | What                            |
|------------------------------|---------------------------------|
| `~/.config/koketang`         | config                          |
| `~/.local/state/koketang`    | sessions, TODOs, history, logs  |
| `~/.local/share/koketang`    | worktrees                       |

## Update and uninstall

Update with `brew upgrade koketang`, or by running the shell installer again.

To uninstall, stop the sessions, remove the binary and delete koketang's
folders.

```sh
tmux -L koketang kill-server
brew uninstall koketang       # or rm ~/.cargo/bin/koketang ~/.cargo/bin/kkt
rm -rf ~/.config/koketang ~/.local/state/koketang ~/.local/share/koketang
```

Deleting `~/.local/share/koketang` removes the worktrees. Commit or push
anything you want to keep first, and run `git worktree prune` in each project
afterwards.

## Development

```sh
cargo run
cargo test
cargo clippy --all-targets
```

Bug reports and ideas are welcome in
[issues](https://github.com/cowboy-bebug/koketang/issues).

## Status

Always simmering. koketang is cooked a little more every day, so expect new
ingredients and the odd breaking change before 1.0.

## License

MIT
