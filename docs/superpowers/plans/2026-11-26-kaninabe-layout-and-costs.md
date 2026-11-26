# kaninabe layout B and costs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans
> to implement this plan task-by-task.

**Goal:** Box both screens, hide empty dashboard columns, and show each
session's cost on home and the dashboard.

**Architecture:** A new `cost` module records Claude's `total_cost_usd` from a
`kaninabe statusline` wrapper that then runs the user's own status line. The
poller reads cost files beside status files. The UI draws both screens inside
ratatui `Block`s and computes visible dashboard columns per frame.

**Tech Stack:** Rust 1.89, ratatui 0.30, serde_json.

**Spec:** `docs/superpowers/specs/2026-11-26-kaninabe-design.md` (Home,
Dashboard, Keys, Cost).

## Global Constraints

- Hard tabs, no comments unless a why is needed, subject-only commits.
- The statusline wrapper must never break the user's status line. Recording
  failures are swallowed, and the user's command still runs.
- Named ANSI colours only, from `src/ui/mod.rs` style helpers.

## Review Focus

- A user with no status line configured gets an empty status line and no
  error text.
- A `/clear` adds a second conversation to the cost file instead of
  resetting the session's cost.
- A cost payload that lowers a conversation's total keeps the higher value.
- The preview pane size used for `tmux resize-window` matches the inside of
  the preview box, so captured output isn't clipped by the border.
- With only global sessions, the dashboard shows no BRANCH, DIFF or PR
  header.

---

### Task 1: Cost capture

**Files:** Create `src/cost.rs`; modify `src/lib.rs`, `src/claude.rs`,
`src/main.rs`.

**Produces:**
- `cost::record(dir: &Path, id: &str, payload: &str) -> Result<()>` keeps the
  max `total_cost_usd` per payload `session_id` in `<id>.cost.json`, written
  atomically. Ignores invalid ids and payloads without a cost.
- `cost::total(dir: &Path, id: &str) -> Option<f64>` sums the file.
- `cost::user_statusline(project: &Path, config_dir: &Path) ->
  Option<String>` returns the first `statusLine.command` from
  `project/.claude/settings.local.json`, `project/.claude/settings.json`,
  `config_dir/settings.json`.
- `cost::format(usd: f64) -> String` gives `$0.42`, and `$123` from 100 up.
- `write_hook_settings` adds `statusLine` `{type: command, command: "<exe>
  statusline"}`.
- `kaninabe statusline` reads stdin, records, then pipes the same stdin to
  `sh -c <user command>` (project from `workspace.project_dir`, else cwd;
  config dir from `CLAUDE_CONFIG_DIR`, else `~/.claude`) and exits 0.

Tests: `record_keeps_max_per_conversation`, `record_sums_conversations`,
`record_ignores_bad_input`, `user_statusline_precedence`,
`format_cost_rounds`, `settings_include_statusline`.

### Task 2: Costs in the app

**Files:** `src/app.rs`, `src/runtime.rs`.

**Produces:** `App.costs: HashMap<Uuid, f64>`, filled by the Statuses job
through `Msg::Costs`. `forget` drops the cost, and kill removes
`<id>.cost.json`.

Tests: `forget_drops_cached_data` extended with a cost.

### Task 3: Home layout B

**Files:** `src/ui/mod.rs`, `src/ui/home.rs`, `src/ui/tests.rs`.

**Produces:** `LIST_WIDTH = 36` (box including borders). Body starts on row
1. Sessions box titled `sessions [N]`. Rows are `glyph name cost ago`, cost
right-aligned in 6 columns. Preview box titled with name, branch, diff, PR
and cost joined by ` ─ `. `preview_area` returns the inside of the preview
box. Home footer adds `d dashboard` after `r rename`.

Tests: `home_draws_two_boxes`, `home_row_shows_cost`,
`preview_title_carries_details`, `preview_area_is_inside_box`, and existing
tests updated for the new geometry.

### Task 4: Dashboard box and columns

**Files:** `src/ui/dashboard.rs`, `src/ui/tests.rs`.

**Produces:** Box titled `dashboard [N] · sort <order>` (moved out of the top
line). Columns NAME, REPO, BRANCH, DIFF, PR, COST, AGE, ACTIVE, LAST, where
BRANCH, DIFF, PR and COST are dropped when blank for every visible row.
LAST falls back to the dimmed activity word. Totals strip adds the summed
cost.

Tests: `dashboard_hides_empty_columns`, `dashboard_shows_cost_column`,
`last_falls_back_to_state`, `totals_include_cost`.

### Task 5: Help sections and `l`

**Files:** `src/app.rs`, `src/ui/overlay.rs`, `src/ui/tests.rs`, spec Keys.

**Produces:** `l` acts like `enter` on a session. Help groups keys under bold
section headings, Navigate, Sessions, Projects, General and Status, with one
glyph per Status line and padding inside the box.

Tests: `l_attaches_like_enter`, `help_has_sections`.

### Task 6: Fuzzy project picker

**Files:** Create `src/picker.rs`; modify `src/app.rs`, `src/runtime.rs`,
`src/ui/overlay.rs`, spec Dialogs.

**Produces:**
- `picker::scan(home: &Path, max_depth: usize) -> Vec<PathBuf>` finds
  folders holding `.git` under home, depth 6, skipping hidden folders,
  `node_modules`, `target`, `Library` and the insides of repos found.
- `picker::rank(query: &str, paths: &[String]) -> Vec<usize>` keeps
  case-insensitive subsequence matches, best first. Consecutive runs and
  matches in the last path segment score higher, shorter paths break ties.
- The add-project dialog opens empty, lists up to 10 ranked repos (the
  current repo first, existing projects left out) under the input,
  `↑ ↓ ctrl-n ctrl-p` move the highlight, `tab` copies it into the input,
  and `enter` adds the highlight, or the typed path when nothing matches.
- The runtime scans on startup and again each time the dialog opens, in a
  background thread, through `Msg::Repos`.

Tests: `scan_finds_repos_and_skips_noise`, `rank_prefers_tight_matches`,
`add_project_enter_adds_highlight`, `add_project_falls_back_to_typed_path`,
`picker_lists_matches`.
