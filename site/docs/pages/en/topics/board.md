<!-- after: lead -->

**All repos** shows all your repositories in one place and is split into subpages. In orchestrator mode they are **Sessions**, **Issues** and **Release**; in direct mode **In progress**, **Issues** and **Pull requests**. The overview with its statistics is not one of them: it is the start page, which the app opens on; the navigation's first entry, **Overview**, leads back to it, and so does the Gitoodo logo at the top left. Gitoodo remembers the subpage you used last and opens it again, also after a restart. If you closed the window in a repository's view, the app opens there again. Clicking an issue anywhere in **All repos** opens its details: repository, state, labels, priority, what it depends on, milestone, who works on it and, if it belongs to the next release, why.

<!-- after: now -->

Direct mode only: the page shows what needs you: how many questions wait in **Asked of me**, the counters **Question open**, **Blocked**, **CI failing** and **Stale** (a click filters the list under **Issues**), the recent throughput and a link to the open pull requests.

<!-- after: work -->

**Issues** lists every issue and pull request of your switched-on repositories. In orchestrator mode they are grouped by repository: **Search the board** finds items by text, **Filters** narrow the list by repository, state or label, and **Clear filters** shows everything again. In a large window the list and the selected item's details sit side by side.

Above the list, **Quick filters** show with one click what used to have pages of its own: **Held merges** (every pull request you held or vetoed, with **Release** beside it), **Failing checks**, **Blocked**, **Stalled** and **Up next**. Each shows its count and appears only when it finds something; it keeps the chosen repositories and the search, and a second click clears it.

In orchestrator mode each row carries the actions that fit its state: **Terminal** for a running worker; **Pause** (or **Continue**), **Restart** or **Cancel** to steer a worker (cancelling and restarting ask first); **Boost** to move a ready issue to the front of the queue; and **Control merge** to hold or veto the pull request of an issue in review. In direct mode, **Group by** switches between **Status**, **Repo**, **Account**, **Numbers** (a table of counts; click a number to open the filtered list) and **Needs you**.

<!-- after: pulls -->

Direct mode only: every open pull request of your repositories, grouped by repository. Each one shows whether its checks passed, failed (with the name of the first failing check), are running or are missing, whether it can be merged or has a conflict, and which issues it closes. Pull requests that need a look stand out, and **In progress** counts them. A click opens the pull request on the forge.

<!-- after: release -->

**Release status per repository** shows how far each repository's next release is and what is still open in it. **Copy summary** copies the release plan as text; with **Attach a link to Gitoodo** it ends with a link to Gitoodo.

<!-- after: sessions -->

**Sessions** shows the running sessions of every repository as live tiles that get smaller the more there are; a click enlarges one across the full width. Beside them is the **Queue**: the ready issues of every repository in the order the autopilot takes them, each with its repository and number. The repository view shows the same for a single repository.

In an enlarged tile the terminal fills the view; only it scrolls. It follows new output; scroll up and it stays put, and **Jump to latest** takes you back. Click into the terminal and you type straight into the agent's input line: every key, Esc, Tab and Ctrl-C included, goes to the agent, nothing to the forge. Copy with ⌘C on macOS (Ctrl-C goes to the agent there), on Windows and Linux with Ctrl-C while text is selected or Ctrl-Shift-C. A click outside or Shift-Esc leaves the terminal; outside it, Esc goes back to all sessions. An instruction from Gitoodo waits while the terminal holds a half-typed input: send or delete it.

A session (a **worker**) is an AI coding session Gitoodo started for an issue that is running now, on this device or on a worker machine named in the row. Only workers count on this page and in the number on the tab. **On other machines** lists issues another machine, known by name, holds with a reservation that is still valid. The overview's **Worker slots** tile counts the same workers. The row actions are the same as under **Issues**: **Terminal** opens the live terminal (macOS and Linux) and **Detach** leaves it while the worker keeps running; **Pause** stops the agent gently: it finishes the step it is on and waits, the tile says “Paused”, and Gitoodo does not restart it as stuck meanwhile; **Continue** lets it carry on. **Restart** puts a fresh agent on the same issue in the same worktree, **Cancel** ends the session and puts the issue back into the queue. An enlarged tile in a repository's view carries the same buttons.

**Orphaned** are issues that still carry “in progress” but no worker runs for them, for example because the dispatcher was stopped while workers ran. Each row names why: **no reservation**, **reservation expired**, **worker ended** (this machine's dispatcher had taken it) or **reservation without a known machine**. Orphaned issues take no worker slot and hold nothing up, but they do not return to the queue by themselves. On its next start the dispatcher releases the issues of its own ended workers. Pick any others one by one, per repository or all at once, and **Reset** them to “ready” after a confirmation. Gitoodo reads each issue fresh for this and leaves it untouched if a worker does run for it.
