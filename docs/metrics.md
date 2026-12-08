# Loop metrics

Loop metrics (#702) say how the social loops around Gitoodo's questions run. Everything is
computed locally in the Rust core from the user's own forge data; nothing is sent anywhere and
there is no telemetry.

## Placement

The status page answers only "is everything running?" (#924). The weekly review (#707,
`docs/support.md`) shows the last full week's answered questions, answer time, merges and closed
issues from the overview's daily activity (`activity_metrics` below), not from `loop_metrics`:
the overview's bar of that week shows the same four figures, so they can be found again after
the card is closed (#1388).

## Data

`loop_metrics(repos, days, end)` (`src-tauri/src/metrics.rs`) reads, per repository of the
dashboards (once every account finished its first poll), the issues and pull requests updated
since `end - max(days)` (`ForgeAdapter::recent_threads_page`; on GitLab issues and merge
requests) and their comments. Repos that are gone, forbidden or unsupported are skipped.

### Reading fast (#337)

`crates/core/src/metrics/threads.rs` and `src-tauri/src/thread_cache.rs`:

- **Comments repo-wide.** GitHub and Gitea/Forgejo list the comments of all threads changed since
  a time (`GET /repos/{owner}/{repo}/issues/comments?since=`, `ForgeAdapter::repo_comments_page`);
  they are grouped by thread number. Only threads whose comment count the listing does not
  explain (comments older than the window, deletions) are read one by one, at most 150 per repo
  and run (`MAX_READS`, newest change first); the rest are marked unread, left out of the first
  reaction and tried again next run. GitLab has no such listing and reads thread by thread under
  the same limit.
- **Parallel pages.** Once page 1 tells the total (`X-Total-Count`), the remaining pages are read
  at once; without it (GitHub) one after the other.
- **One gate.** All repos of all accounts read at once, but at most three forge requests are in
  flight (`PARALLEL`). On a self-hosted Forgejo with 36 repos, 2 to 4 answered fastest; 6 and more
  were two to four times slower, as the requests only queue on the server.
- **Cache on disk.** Each repo's threads of the last 379 days (the heat map's year and a spare week; the loop metrics read their 90 days from the same copy) are kept in memory and in the state
  folder (`metrics-threads/<hash>.json`; issue and comment texts, never a token). On start the
  copy is shown at once and refreshed in the background; a refresh asks only for threads and
  comments changed since the last read (minus 10 minutes against clock skew) and merges them by
  number and comment id. A copy younger than 5 minutes is not read again. The test access build
  keeps everything in memory.
- **Partial results.** `activity_metrics` waits at most 1.5 s, then answers with what is there
  and `progress` (`repos`, `ready`, `pending`, `failed`); the overview asks again every second
  while repos are pending (for at most three minutes). A repo whose read fails or takes longer
  than 2 minutes is left out and named in `failed`; an older copy of it still counts. Only when
  every repo failed does the activity show the error. `loop_metrics` waits for all reads (bounded
  by the same budget) and never fails because of one repo.

Measured against a Forgejo on a NAS with 36 repos (6,700 threads and 11,000 comments changed in
92 days). Before: the repos were read one after another, one comment request per thread, cut at
150 threads per repo: about 1,500 requests and 17 to 20 s on every start and every ten minutes,
all or nothing, for a third of the threads. Now: the first read ever needs 436 requests for all
threads and took 22 to 52 s depending on the server's load, but the first repos are read after
0.2 s and half of them after about 5 s, and the overview shows them as they come. Every later
read, also after a restart, needs 72 requests and about 1.5 s, while the copy from disk is shown at
once (14 MB for all 36 repos).

## Definitions

Questions are the blocks of `docs/question-format.md`, found in the issue body and in comments;
for a repeated id the first one counts.

| Number                      | Definition                                                                                                                                                                                              |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Answered                    | Questions answered in the window. A comment answers a block when it carries the answer marker with the block's id, is a plain answer to the latest block before it, or comes from the mentioned person. |
| Answer time (per addressee) | Median time from the question to its first answer, overall and per addressee (`unaddressed` without one).                                                                                               |
| From Gitoodo                | Share of those answers carrying the `<!-- gitoodo:answer` marker.                                                                                                                                       |
| Answerers per repo          | Distinct people who answered questions in the repo.                                                                                                                                                     |
| First reaction              | For issues opened in the window by someone who is none of the configured accounts: median time to the first comment by someone other than the author, and how many got one.                             |
| Waiting approvals           | Open threads with an unanswered approval question: count, median and oldest age.                                                                                                                        |
| Merged / closed             | Pull requests merged and issues closed in the window.                                                                                                                                                   |

Answers and posts after `end` are ignored. Times are seconds; the app formats them.

## Limits

- An approval waiting longer than the window without any activity on its thread is not seen,
  because the read only covers threads updated in the window.
- In very busy repos, threads beyond 150 one-by-one comment reads per run are counted for
  closes, merges and questions in their body and listed comments, but not for the first reaction
  until a later run reads them.

## Release forecast (#2671)

Every open release in the release tree carries a forecast of when it is likely done
(`orchestration/release_forecast.rs`, computed in the release read model with every poll, no extra
forge request: the closing times come with the issue list). With agents working in parallel, how
long one issue takes says little about the finish date; how many issues the repository closes per
day does.

- **Throughput**: the repository's closed issues (every issue, not only the release's) per 24-hour
  span over the last 28 days. Days of the window before the repository's first issue do not count.
  Outliers are clamped to the 5th and 95th percentile, so one cleanup day does not carry the
  forecast; when that would leave only zeros (most days without a close), the raw days stay.
- **What is left**: the release's open issues of this repository, its dependencies included; for
  a later release also the open issues of the releases before it, because the work goes in that
  order. Issues of other repositories are not this repository's pace and stay out.
- **Range**: 2,000 runs draw a day of the window at random for each coming day until nothing is
  left (fixed seed: the same history gives the same range). The 10th, 50th and 90th percentile of
  the days that took, counted from today in this machine's calendar, are shown as "likely 9 Dec"
  with "between 7 Dec and 14 Dec" in the tooltip: 8 in 10 runs end in that range. A likely date
  after the release's due date is marked like an overdue date.
- **No date**: under 14 days of history (since the repository's oldest issue) or under 20 issues
  closed in the window ("no forecast yet", the tooltip says what is missing); nothing closed in the
  window (the same, "No issue was closed in the last 28 days"); more than a year at that pace
  ("no end in sight").
- **Growing**: when more of the release's members (no dependencies) were opened in the last 14
  days than were closed, the release grows faster than it shrinks and gets that warning instead of
  a date. Opening counts as joining, so an older issue moved into the release later does not count
  as growth.
- A release with nothing open has no forecast. The lead time of single issues does not enter it.

## Overview dashboard

The overview (#736, #933) is the app's start page (`docs/startup.md`, "Where the window opens";
the navigation's first entry "Overview" opens it, the wordmark in the header too) and holds statistics only: a throughput strip, a utilisation strip
(orchestrator mode), one activity block (bars for the last twelve weeks, the running one included,
and a heat map of the last year) and calm achievements. It names no single issue or repo; a tile leads at most to a filtered list.
The tray panel shows two tiles per row and one chart at a time.

Today (#1612, #1811, both modes, no click), a strip of four tiles above the throughput strip
(`TodayStrip`, `dayKpi`, `leadKpi`). It reads the same `activity_metrics` days, so it needs no further read:

| Tile            | Source                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Merged today    | `mergedPulls` of the last day read: since local midnight in the system time zone (the day list is `activityDays`, the core counts up to now). The line below, "Week avg", is the sum of the seven full days before today divided by seven, rounded to one decimal; today is left out, so a running day is not its own yardstick.                                                                                                                                                             |
| Closed today    | `closedIssues`, same rule.                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Answered today  | `answered`, same rule.                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Lead time today | `medianLeadSecs` of the last day read (#1811): the median over the pull requests merged today of the time from the creation of the issue a pull request closes (`Closes #12` in its description, same repository, read in the same listing) to its merge; a pull request that closes no issue read counts from its own creation. The line below, "Week median", is `medianLeadWeekSecs`: the median over every merge of the seven full days before today, pooled. "–" without a merge today. |

A muted arrow beside the figure says above or below the shown average (none when equal; screen
readers hear the words); for the lead time "up" means longer, and spans within a tenth of the week
median count as equal. The definition is behind the tile's question mark (#1847). With fewer than seven full days read
the average reads "–" and no arrow shows. The failing-checks rate has no day value and stays in the
week strip only. The strip lays out like the week strip (two by two, one row of four from 760 px),
so each today tile sits above its week tile and the lead time above the failing checks. The lead
time comes from the forge alone: the time a worker started is not part of it, so an issue that
waited in the queue counts with its waiting time, which is what the person who opened it waited.

Throughput (both modes, no click):

| Tile                  | Source                                                                                                                                                                                                                                          |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Merged this week      | `mergedPulls` of the running week from `activity_metrics` (`countKpi`). The line below: last week's total on a week's first day, else the trend against last week up to the same weekday ("+3 vs. last week"), today's count in the first week. |
| Closed this week      | `closedIssues`, same rule.                                                                                                                                                                                                                      |
| Answered this week    | `answered`, same rule; the line below shows the median answer time of the twelve weeks once there is one.                                                                                                                                       |
| Failing checks (rate) | `checksRate`: of the open pull requests in the shown repos whose checks finished (success or failure), the share that fails; pending or missing checks are no verdict. Opens Issues filtered to failing checks.                                 |

Utilisation (orchestrator mode only; only repos with the autopilot on count):

| Tile         | Source                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Worker slots | Running workers of autopilot repos from `dispatcher_workers`, out of the pool size from `dispatcher_status`, split by agent (icon and count) and by machine; leases other orchestrators hold; paused / not reachable as in the header. Opens Sessions.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| Queued       | `queued` from `dispatcher_status`; the line below is the queue waiting time (median of the running week, last week beside it) from `queue_wait_metrics`, "no data" without a running dispatcher. Opens Issues filtered to ready.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Active repos | Shown repos whose orchestrator state is active, out of all shown (switched-on) repos, paused ones as the hint. Opens Issues.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| Agent limit  | The weekly percent of every agent taking part that reports limits (#1713): the figure is the agent work goes on with, the same as "Quota lasts" leads with (#1874), its icon beside it; without a forecast the one closest to its limit. The line below names the others with their percent, one at its limit with when it is free again ("100 % · free again Tue 14:39"), and agents without limits. An agent billed by API key shows its month's cost instead ("≈ 12,40 $"). Opens the status.                                                                                                                                                                                                                                                                                |
| Quota lasts  | How long work goes on at the current pace (#1713, #1846, #1874, see below), for the agent whose quota lasts longest, its icon beside the figure. Label, small words and figure read as one phrase: "Quota lasts 1d 17h" (de "Kontingent reicht noch 1 T 17 Std.") when it runs out before its reset, else "Quota lasts to the reset 5d 19h"; "used up" with when it is free again only once every agent is at its limit (the one free first leads); an agent on an API key with a budget leading "to the month's end 7d". The line below: when the lead runs out and resets ("used up Wed 08:40 · resets Sun 10:40"), then each other agent on its own ("used up in 2d", "to the reset in 5d 19h"), those at their limit first with when they are free again. Opens the status. |

Quota forecast (#1713, `src/core/usageForecast.ts`): for every agent taking part that reports
limits, each of its usage windows (Claude Code and Codex: five hours and a week, Codex' other
windows by their length, Gemini CLI's quota per model as a day) is projected on its own. The pace
is the window's percent divided by the time it has run (its reset minus its length); for a weekly
window the average peak of the agent's last four finished weeks (`UsageStatus.weeks`) blends in,
so a quiet or busy start does not decide alone. The blend is a credibility weight (#1846): the
week's own pace counts with `elapsed / (elapsed + 1 day)`, the history with the rest, so after one
day the running week weighs as much as the history, after three days 75 %, after six 86 %. One day
is the shortest stretch (a full rhythm of work and night) whose pace says something about the week;
the earlier weight by the share of the week passed kept the history in charge for half the week,
so 36 % used one day after the reset still read "lasts" on a quiet history week, although that
pace ends the week on day 3. A finished week counts only when it was watched to late in its window:
the weekly percent counts from the window's start, so the peak holds all use up to the window's
last report (`WeekUsage.last_seen`, kept by the dispatcher) and misses only what came after; the
last report must lie at least four of the seven days in, or the week reached 100 %. Weeks written
before `last_seen` was kept have unknown coverage and do not count. Without such a history a
window that has run less than a tenth of its length (at least 30 minutes) projects not at all
("too little data"). A weekly window is the exception once at least 25 % of its quota is used
and at least 30 minutes have passed (#2461): it projects at its own pace already, so substantial
early consumption does not hide behind "too little data" for 16.8 hours. For example, 38 % in
2 h 33 min leaves about 4 h 9 min at that pace. This early estimate can change sharply when
the pace changes; the hover sentence gives the consumption, elapsed time and pace. History
blending and the minimum time for other windows stay the same. Per agent the window that runs out first
counts, else the weekly one that lasts until its reset; the tile's figure follows the agent that
lasts longest, because work goes on while one agent still has quota.

Lead agent and checkable numbers (#1874): "Agent limit" and "Quota lasts" lead with the same agent
(`longestLasting`, `leadAgent`): one lasting to its reset beats one that runs out, a later run-out
an earlier one, an agent without a projection (it still has quota) one at its limit, and while every
agent is at its limit the one free first leads. An agent is at its limit while one of its windows
reads 100 % or the dispatcher pauses it (`locked_until`); it is free again at the latest reset of
its used-up windows or the end of the pause, whichever is later (`AgentForecast.freeAt`). The
sentence on hover gives the basis of the projection (`ForecastBasis`): the percent used, the time
since the window started (its reset minus its length), the pace per hour the projection uses
(blended with the finished weeks where they count, and then says so), the time until it is used
up and the time to the reset, so that `(100 − percent) / pace` gives the time shown. Example:
41 % in 29 hours is 1.41 % an hour; the 59 % left last 41.7 hours, "Quota lasts 1d 17h", with the
reset 5d 19h away. Nothing is read beyond the dispatcher's
status for the windows; agents signed in with an API key report none.

API-key budget (#1713, `src/core/apiBudget.ts`): an agent billed by API key (`docs/agents.md`)
shows the cost of the dispatcher's runs in this calendar month, Claude Code's own figure or an
estimate from the tokens and the price list ("≈ … estimated"). With a monthly budget it joins the
forecast: the month is a window whose 100 % is the budget, projected as above, with last month's
cost blended in as the finished weeks are when the record covers that whole month. It says
"budget lasts" or "budget lasts until <day>"; a model without a price says "price unknown" and
projects nothing. A run counts in the month it was last read in. `agent_spend(since)`
(`src-tauri/src/agent_spend.rs`) reads `agent-spend.json` and each agent's billing.

Worker machines (#1859): runs on a satellite come with its name and the billing of the login there
and count by that billing; one whose login tells nothing counts by the billing here. An agent on a
subscription here and on an API key on a worker machine keeps its limits in "Agent limit" and
"Quota lasts" and gets a second entry for the key's spend, named with the machine ("Claude Code on
ubu: 12,10 $ of 30,00 $ this month", the line below "ubu: 12,10 $"); that entry never leads while
another agent has a figure. A satellite of an older build reports no spend: "Agent limit" then
says "Spend of <machine> not reported – update Gitoodo there" when a budget is shown.

Usage per week (#484, #1679, #1713, #2411): one compact table across every agent with a weekly
window (rows) and the last eight calendar weeks (columns, oldest to running), each from its own
records, never one agent's figures for another. The section closes the page, below the activity
(#1811), with a help tip for the calendar-week rule. Each agent row names its running subscription
window's reset, and each cell's tooltip carries the full calendar range and subscription window end.
The running calendar week always shows the running subscription window, even when most of it fell
into the previous week (a window resetting on Tuesday); finished windows go to the week that holds
their midpoint (`usageHistory.ts`).

Queue waiting time (#483): the dispatcher records each start's wait from the classifier's ready
decision to the pickup (the `queue.wait` step of `docs/logging.md`) and the spans of time it ran
in `queue-waits.json` of its state folder (thirteen weeks, at most 5000 waits), because its log
rotates after a few days. `queue_wait_metrics(weeks, end)` (`src-tauri/src/dispatcher.rs`) asks the
running dispatcher (`queue_waits` on its socket) and buckets the history into the caller's local
weeks (`metrics::queue_wait::weekly`): starts, median and longest wait per week, and `covered` when
the dispatcher ran in that week. Without a dispatcher, in a week it did not run, or from an older
dispatcher the tile says there is no data instead of showing 0; a week it ran without a start says
nothing started from the queue.

Achievements (`achievementsOf`, from the same daily counts; only what was reached shows, nothing
while nothing was merged in the weeks read):

- **Merge streak**: days in a row with at least one merged pull request, counted back from today;
  a running today without a merge does not break it. "At least" when it reaches the first day read.
- **Best week** and **best day**: the most merges of one week or day in the weeks read, marked
  "this week" or "today" when the record is current. Shown once a second week was read.
- **Reached**: the highest of 10, 25, 50, 100, 250, 500, 1000, 2500 and 5000 merges in the weeks read.

Not shown yet, for lack of data in the core: the time to merge (opened to merged) and the slot
history over the day; both need new fields in `activity_metrics` and the dispatcher status.

A value that is not known yet (no dispatcher, loading, read failed) shows "–" with the reason,
never 0.

`activity_metrics(repos, days, factsFrom, end)` (`src-tauri/src/metrics.rs`, `loops::daily`) reads the same
cached threads as `loop_metrics` and counts per day: issues closed, pull requests merged, answers to
questions that mention one of the user's logins (or no one), and `leftWaiting`, the user's questions
that at the end of the day had waited longer than 24 hours with no answer on an open thread, and
`answerSecs`, each of the day's answers' time from question to answer (#1388), so any week's answer
time is the median of its days' spans (`periodTotals`, rounded as the core rounds). The
app sends the local midnights of the days (so days follow the system time zone and clock changes,
and weeks start on the region's first weekday), at most 378: the heat map's 53 weeks back to the
first weekday 52 weeks ago. `factsFrom` is the first day of the last twelve weeks; the answer count
and time cover only the answers from it on, so the answer time is the median of those answers in the
twelve weeks. The bars, tiles, streak and achievements use the last twelve weeks of the same answer
(`recentReport`).

- **Heat map** (#485): one cell per day of the last year, issues closed + pull requests merged +
  answers, in five steps: none, and the quarter it reaches of the 95th percentile of the days with
  activity (`heatMax`, nearest rank), so one outlier does not push every other day into the lowest
  step; busier days are all in the top step. Month names above the week columns where a month
  begins (`monthMarks`, at least four columns apart). Each cell is labelled with its date including
  the year and its numbers; arrow keys move by day and week and keep the picked day in view, Home
  and End jump to the first day and today. Cells grow from 8 to 14 px with the width; narrower, the
  year scrolls sideways and opens on today. The five steps are checked in `src/ui/contrast.test.ts`
  for every theme and accent: each further from the page than the last, any activity at least 2:1
  against the page, the top step at least 3:1, neighbours at least 1.25:1 apart.
- **Weekly bars**: the same three series per week, the running week lighter. A hidden table
  carries every number; the line below the charts reads the picked week or day, for a week with
  its answer time. The weekly review's "Im Überblick ansehen" opens the bars on the week it showed
  (`focusWeek` in `src/views/overview/weekFocus.ts`), so its four figures read there (#1388).
- **Streak**: days in a row that ended with `leftWaiting` 0, counted back from today. Today
  counts once it is kept and never breaks the streak while it runs (the live list also counts:
  a question overdue or waiting over a day now keeps today open). One missed day is forgiven, two in a row end
  it. Shown only while it is above 0 and after at least one answer in the twelve weeks, as "at least" when it reaches the first day read. The
  numbers are recomputed from the cached forge data on every call.

The limits above apply: threads not updated in the year read are not counted. The throughput
tiles and the achievements use the same answer, so they appear together with the chart. While repos are still
read the block shows the chart of the repos read so far with "updating (12 of 25 repos)"; repos
left out are counted in a short note whose tooltip names them.
