# "All repos": pages and where things went

"All repos" is the second entry of the navigation, after "Overview". In orchestrator mode it has four pages (#933, #2364):

| Page         | What it holds                                                                                                                                                     |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Sessions     | The running sessions of every repository as tiles, the queue, workers on other machines and orphaned issues. The default page.                                    |
| Issues       | Every issue and pull request, grouped by repository, with search, filters and the quick filters; the row actions (terminal, pause, restart, boost, hold or veto). |
| Release      | The release status of every repository of the sidebar, with or without autopilot (`docs/orchestrator/release.md`, "Which repositories").                          |
| Distribution | Every repository with autopilot switched on, its worker-slot precedence (High / Normal / Low) and the live slot-share preview across active weights.              |

Direct mode keeps In progress (its default), Issues and Pull requests.

The statistics ("Overview": throughput with its trend, utilisation, the activity of twelve weeks
and achievements, `docs/metrics.md`, "Overview dashboard") are no page of "All repos" any more:
they are the app's start page (`docs/startup.md`, "Where the window opens"). The app opens on it,
and the navigation's first entry, "Overview" (or the Gitoodo wordmark in the header), leads back to it from anywhere. Its tiles
lead on: "Worker slots" to Sessions, "Queued" and "Active repos" to Issues, "Failing checks" to
Issues with that quick filter.

## Done issues (#1458)

Each repository on Issues ends with the group "Done", collapsed by default: its recently closed
issues, newest close first, with the closing date, "not planned" where the forge records why
(GitHub; Forgejo, Gitea and GitLab do not), and the merged pull request that closed it (`Closes
#12` in its description). The app reads them only when the group opens, one forge page (50
closed issues and pull requests) at a time; "Load more" reads the next. The classifier's poll
never reads closed issues. The Rust core keeps the pages per repository for five minutes
(`crates/core/src/done.rs`); when the forge cannot be reached later, the older copy shows with a
note. An issue reopened since disappears as soon as the read model lists it as open.

The quick filter "Done" counts the issues closed this week, from the same activity as the
overview's "Closed, week"; a click shows just those, across the repositories in scope. Search and
label filters leave done issues out unless "incl. done" (next to the filters, shown while
searching) is on; readiness, failing checks and held merges concern open issues only.

## Where did it go

Before #933 orchestrator mode also had "In progress", "Activity" and "Control", and the overview
listed what needed the user. Nothing of them was dropped without a new place:

| Before                                                            | Now                                                                                                               |
| ----------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| In progress: run line (running, paused, not reachable)            | The header's overall state and "Stop all"; the status page names the stopped part.                                |
| In progress: running workers with Terminal, "Left behind"         | Sessions (tiles, terminal, "Orphaned").                                                                           |
| In progress: pull requests ready to merge                         | Issues, "In review" group of each repository.                                                                     |
| In progress: up next                                              | Issues, quick filter "Up next"; the queue on Sessions.                                                            |
| In progress: stuck (blocked, stalled, held, needs a human)        | Issues, quick filters "Blocked", "Stalled" and "Held merges"; questions and approvals on "Asked of me".           |
| Control: pause switch "Orchestrator on/off"                       | "Stop all" in the header (also its keyboard shortcut); both always set the same switch.                           |
| Control: merge control (held and vetoed pull requests, by number) | "Control merge" on the pull request's row under Issues; quick filter "Held merges" lists them all with "Release". |
| Control: pause single repositories                                | The autopilot switch of the repository in the sidebar and in its settings.                                        |
| Control: leftovers with unsaved work                              | Settings › Storage, section "Leftovers" (only while there are any).                                               |
| Control: why a ready issue waits for a worker machine             | Status page, on the line of the affected part, with the same steps (name this computer, show the labels).         |
| Control: "Clean up now" while the disk is low                     | Status page, on the workers' line next to the low-disk note.                                                      |
| Control: token problems                                           | Every page of "All repos" (only while there is a problem), and the status page.                                   |
| Activity: the log of every write to the forge                     | Status page, "Activity", collapsed and loaded on demand.                                                          |
| Overview: "Needs you" list and questions tile                     | The header's count and "Asked of me".                                                                             |
| Overview: failing checks list                                     | Overview tile "Failing checks" (the rate), which opens Issues with the quick filter "Failing checks".             |
| Overview: work in flight                                          | Sessions.                                                                                                         |
| Overview: the statistics page of "All repos"                      | The start page, the navigation's first entry "Overview" (the header's wordmark leads there too).                  |

A saved last view or a deep link to a removed page opens its new place: "Control" opens Issues,
"Activity" the default page (`legacyBoardPage` in `src/state/lastView.ts`). A saved "Overview"
opens the start page, and "All repos" then opens on its default page. The help topics
"All repos", "Overview", "Merge control" and "Status" and the site docs say the same.
