# Dashboard design

## Intent

The sessions tab lists sessions. The dashboard shows how Claude use looks
across all of them, in charts. It answers five questions, in this order.

1. What needs me right now?
2. Will I hit my usage limits?
3. Where is the money going?
4. What have my sessions been doing?
5. Which sessions are about to compact?

## Tabs

The top tabs become `1 home`, `2 dashboard`, `3 sessions`.

## Panels

- **Status strip.** Waiting, running, idle and paused counts, plus the session
  that has waited longest and for how long. `enter` attaches to it.
- **Weekly limit.** A braille line chart of the weekly percentage over the
  current window, with a dotted projection and "runs out Tue 15:00" or "on
  track". The 5-hour limit is a line of text under it.
- **Spend, last 14 days.** Vertical bars per local day, today in cyan, with
  the total and the daily average.
- **Cost by project.** Horizontal bars from live session costs plus killed
  sessions in the history.
- **Activity, last 3 hours.** One lane per live session. Running is green
  `▓`, waiting yellow `▒`, idle default `░`, blank when paused or not yet
  started.
- **Context.** Gauges per live session, fullest first, coloured like the
  header limits.

Panels stack in one column on narrow terminals. Panels that need the log say
"collecting since 14:02" until they have data.

## The metrics log

`metrics.jsonl` in the status directory, one JSON event per line, each with
`"v":1` and a `kind`.

- `status` (time, session, activity). The hook writes it when the activity
  changes.
- `cost` (time, session, running total). The statusline writes it when the
  total changes.
- `limits` (time, 5-hour and weekly percentage and reset time). The
  statusline writes it when either percentage changes.
- `paused` and `killed` (time, session). koketang writes them.

The hook and statusline already run inside every session koketang starts, so
the log grows while the UI is closed. A failed write is ignored and never
affects Claude. Reading skips lines that don't parse or carry an unknown
version. koketang drops events older than 90 days on startup.

`metrics = false` in `config.toml` turns logging off. koketang passes
`KOKETANG_METRICS=0` to new sessions, and the dashboard says logging is off.

## Calculations

- **Spend per day** is the sum of each session's cost increases in that local
  day. A session's first `cost` event is its starting point and adds nothing,
  so spend from before the log began never lands on one day.
- **Projection** fits a line through the weekly percentage over the last six
  hours of the current window. If the line reaches 100% before the reset, the
  panel shows when.
- **Lanes** run each activity until the session's next event. The last one
  runs to now while the session is live, and stops at a `paused` or `killed`
  event.

The log is read and summarised in a background thread when the dashboard
opens, then every 30 seconds while it is shown. The status strip and context
gauges use live data.

## Out of scope

Throughput and model charts, choosing a time range, and back-filling from
Claude's transcripts.

## Approaches

- **Hooks and statusline write the log (chosen).** No new setup, and no gaps
  when the UI is closed.
- **The UI poller writes the log.** Simpler, but every quit leaves gaps.
