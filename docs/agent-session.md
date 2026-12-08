# Agent session per repository (#433)

An agent session is an interactive coding-agent conversation that Gitoodo opens for one repository in
the system terminal. The agent already knows the repository and how Gitoodo works with it. Unlike the
dispatcher workers, the user drives the session. Since #991 it runs in the app as one of the
repository's own sessions (below); the store builds and the other entry points still open it in the
system terminal.

## Own sessions in the app (#991)

The repository's work area has "New session" next to the sessions (`repo-agent-session`). The dialog
asks for the agent and the place (working copy or fresh worktree), as described below, and starts the
agent here in the app:

- **Host:** each session runs under its own `gitoodo worker-host`, the host the dispatcher's workers
  use (#965), started by the app and detached from it. The session survives page changes, closing the
  window and a restart or update of the app. Its record is `<state>/own-sessions/<id>.json` (no
  secret in it); the terminal key is `own:<id>`. The host never ends the session for want of a
  viewer; only the person ends it, by closing it or by ending the agent. On macOS the host runs
  from the copy of the service helper for its build (`<bin>/hosts/<build>/GitoodoService.app`,
  see "Host program per build" in `docs/orchestrator/dispatcher.md`), so an app update never
  replaces its program and the session keeps the local network.
- **Reconnect after an update:** a session whose host still ran the helper inside the app bundle
  (started before the copies existed) loses the local network once an update replaces that
  program. Its tile then says "Since the update, this session has no local network." with
  "Reconnect session" (also in the large view). That ends the agent and starts it again under a
  new host in the same folder on the same branch (`own_session_reconnect`, `own_session.reconnected`):
  Claude Code resumes its newest conversation in the folder (`--resume`, primer as before),
  Codex its newest session (`codex resume`), neither with a first prompt; Gemini CLI and a session
  that is not found start afresh with the primer. The folder is never settled or removed on the
  way; when the start fails, the old record stays and is settled as an ended session. A plain
  terminal has no session to resume and is not offered.
- **Lost record or socket (#2582):** every record is also copied to `<state>/own-sessions.mirror/`
  and keeps the host's and the agent's process ids with their start times. When `own-sessions/`
  (or a record, or a socket) is deleted by hand while the host runs on, the app restores the
  record from its copy (`own_session.restored`) and tells a host that still runs (under its id
  runs a `worker-host` that started at the recorded time) from an ended one. Such a session
  never vanishes: its tile shows "Disconnected" with "Reconnect session". Reconnecting ends the
  old host and agent through their process ids (on macOS by removing the host's launchd job)
  only when its socket does not answer, and signals only the recorded processes: the host under
  its id and start time, the agent under its id and start time as the host's child. An id the
  system gave to another process meanwhile (another worker's host, any program) is left alone.
  It then starts the session again in the same folder,
  resuming its conversation as above; a plain terminal starts a fresh shell there. This holds for
  every session kind in the records folder (own, terminal, release and stall sessions); the
  start-up pass never treats a restored session's worktree as abandoned. Copies of ended
  sessions go.
- **Not a worker:** the dispatcher never sees it. It has no issue lease, no run file and does not
  count towards "workers at once"; nothing of the dispatcher stops, restarts or resumes it.
- **Tile:** it shows as a tile marked "Your session" / "You drive", in one grid with the workers' tiles: own sessions first, all the same width,
  and the arrow keys move across both (#2726).
  A click opens it large, with the same terminal as a worker (typing, copy and paste, maximize).
  "Close session" ends the agent; it asks first only when the folder holds uncommitted changes.
- **Sidebar ring (#2279):** while a session's agent works on its turn, the repository's icon in
  the sidebar turns the same working ring as for a worker, whatever the autopilot does (on,
  paused, off, or direct mode), and a folded group, owner or Favourites node sums it like its
  workers. The tooltip and the screen reader say "Your session is working" ("2 of your sessions
  working"). "Working" is the agent's own live state, the same one a worker's tile shows
  (`crates/core/src/agent/live.rs`): its status sequence or window title (a braille spinner or
  Claude Code's turning `◐ ◑ ◒ ◓`). Own sessions run without worker hooks, so where the terminal
  shows no state (an agent whose title Gitoodo does not know, or a host started by an older
  Gitoodo) the session counts as working while its terminal printed within the last 5 seconds
  (`own_session_state`). Idle at its prompt (`✳`), waiting for a permission or an answer, a plain
  shell, a kept or an ended session turn nothing. The app polls the hosts every 10 seconds
  (`own_session_live`). The ring stops after 4.4 seconds and stays still with "Reduce motion",
  like every working ring (#2022, #1387). Own sessions run only on this computer, so worker
  machines add none; the phone app shows no working ring, and its "sessions" of a repository are
  the dispatcher's workers.
- **Edge cases:** only agents that are installed and signed in on this computer appear in the
  dialog (including Antigravity), plus "Terminal (no agent)"; when no agent is ready, the dialog
  falls back to the plain terminal (or names the missing chat agent on an issue session); without
  a local copy the dialog says so (`no_local_copy`) and starts nothing, since a worktree is cut from
  it too; while one session
  already runs in the working copy, the dialog proposes a worktree for the next one; an agent at its
  usage limit shows the reset time and still starts. Any number of sessions may run side by side.

### Solve with an agent (#919)

"Solve" → "Solve with an agent" on a stuck issue in "Asked of me" (`docs/states.md`) starts an own
session for that issue (`stall_session_start`, `src-tauri/src/stall_session.rs`):

- **Place:** the issue's worktree, the folder and branch its workers use
  (`<worktree root>/<repo>/<n>` on `<prefix>/<n>-<slug>`). An existing one is taken as it is; else
  it is cut from the base branch the way the dispatcher cuts a worker's (the branch from the forge
  comes along when a worker on another machine pushed it) and gets Gitoodo's ownership marker. The
  local copy is cloned first when it is missing. The record says `workspace: "issue"` and the
  issue's number; the start dialog never offers this place.
- **Agent:** the one last used for the repository, else the chat agent; the first installed one
  when that one is missing here. Claude Code gets the folder trusted as for any own session.
- **First message** (`gitoodo_core::stall_solve::prompt`): the repository, forge, issue number,
  title and body; why the autopilot gave up (`stall.json`); for a conflict the conflicting files
  against the current base (`git merge-tree`, the checkout is not touched); the end of the last
  worker run's screen (its transcript, at most 40 lines); and how to go on (look first and change
  nothing, then tell the user in the app language what went wrong and end with one concrete
  question with two or three ways and a recommendation; commit on this branch as agreed, leave the
  labels alone, then "Hand back to the autopilot"). It is the session's **first prompt**, not a
  hidden primer (`task_command`): Claude Code and Codex get it as their positional prompt, Gemini
  CLI through `--prompt-interactive`, all interactive. So the agent starts working at once, and the
  person sees it read the situation and then ask, instead of an empty prompt. Everything passes the
  log redaction, and the text is capped at 10,000 characters with the closing kept. No token,
  secret or credential: the issue is read and the base fetched in the core with the account's
  token from the system store, which never reaches the prompt, the record or the frontend.
- **The autopilot keeps out:** the issue keeps `stalled`, which the queue never takes, also with
  `ready` beside it. The dispatcher's hygiene leaves the worktree alone while the session's record
  exists (`own_session::manual_issues`). Answer detection is not involved, since no `needs-human`
  is set.
- **Hand back:** "Hand back to the autopilot" on the issue's line sets `ready` and closes the ended
  session tiles of the issue; closing never touches the issue's worktree, which stays for the
  next worker. A second "Solve with an agent" while a session for the issue runs opens that one.
- **Edge cases:** the store builds have no own sessions and refuse it (`no_host`); no agent
  installed says so; a failed start leaves the issue's worktree as it is.

### Release sessions (#1146)

The terminal icon of a release in the release view (see `docs/orchestrator/release.md`) starts an own session for that release
(`release_session_start`, `src-tauri/src/release_session.rs`):

- **Place:** the working copy or a fresh worktree on an `agent-session/…` branch, exactly as "New
  session" (`agent_session::place_session`); the local copy is cloned first when it is missing.
- **What it gets:** the core reads the release from the forge with the account's token
  (`release_run::session::gather`): its version, base branch, issues and merged pull requests and
  the notes the completion would write. The session's environment carries `GITOODO_RELEASE_VERSION`,
  `GITOODO_RELEASE_TAG`, `GITOODO_RELEASE_MILESTONE`, `GITOODO_RELEASE_BASE`, `GITOODO_REPO`,
  `GITOODO_RELEASE_NOTES` (at most 32 KiB) and two files in the session's own folder of the
  records, written owner-only: `GITOODO_RELEASE_ISSUES` (JSON, every item) and
  `GITOODO_RELEASE_NOTES_FILE`. The files go with the record. No token, secret or credential is in
  any of it.
- **Agent:** the chosen one (else the one last used for the repository, else the chat agent) gets
  one first message (`release_run::session::prompt`): repository, forge, version, base branch, the
  issues and pull requests (at most 60 listed, all in the file), the notes (shortened first), the
  repository's task or the default, and the closing (work only in this folder, never tag, publish
  or close the milestone, since completing happens in the app, answer in the app language). It
  runs with the repository's worker permissions, sandbox and trust like any own session and is
  capped at 14,000 characters.
- **Terminal:** the person's own shell (`$SHELL`, else zsh, bash or sh; on Windows PowerShell, else
  `cmd`) in that folder with the same environment; it prints one line saying where the values are. The
  tile says "Terminal" with a terminal glyph instead of an agent.
- **One per release:** a second start while a session for the release runs opens that one. The
  record carries `release` (milestone id and title), so the tile says "Release v1.4.0" and the
  release view finds it again after a restart.
- **Edge cases:** the store builds refuse it (`no_host`); a release that is gone or closed says so
  (`release_missing`); no agent installed says so as for "New session".

### Terminal without an agent (#1645)

For what the person has to do by hand, Gitoodo opens their own shell as an own session
(`src-tauri/src/terminal_session.rs`), under the same detached `gitoodo worker-host` as an agent
session: the same cleaned environment (`own_session::session_env`: no token, no credential-like
variable, none of Gitoodo's own variables), the same redaction of the screen in the app
(`dispatcher::forward`), the same tile and the same cleanup of a session worktree. The shell is
the release session's (`$SHELL`, else zsh, bash or sh; on Windows PowerShell, else `cmd`); it
prints one line naming the repository, the folder and the branch (`GITOODO_SESSION_BANNER`,
`own_session::terminal_banner`). The tile says "Terminal" with a terminal glyph.

- **New session:** "Terminal (no agent)" beside the coding agents (`own_terminal_start`) opens
  the shell in the working copy or a fresh worktree, exactly as an agent's place
  (`agent_session::place_session`). The choice is not remembered as the repository's agent. A
  session focused on an item (`issue` set) does not offer it.
- **From a question:** "Open terminal" in the toolbar of a question on an issue
  (`issue_terminal_start`) opens the shell in the issue's worktree on its branch, the folder its
  workers use, made like a worker's when it is missing (`stall_session::issue_worktree`). The
  record is an issue session (`Workspace::Issue`), so no worker starts on the issue and the
  hygiene leaves the worktree alone while it is open (`own_session::manual_issues`); closing it
  never touches the worktree. A second "Open terminal" while it runs opens that one; "Solve with
  an agent" does not take it for its own session.
- **Commands:** when the question's options name commands in backticks
  (`src/views/detail/terminalCommands.ts`), a short dialog offers them, "No command" chosen. The
  chosen one is typed into the prompt once the shell has drawn it (its first output, then 400 ms
  of quiet, at most 10 s each), on one line without any control character
  (`own_session::prefill_text`, at most 1,000 characters), so it is never sent: the person
  presses Enter. A terminal that already runs gets no command typed.
- **Edge cases:** the store builds offer neither way in and refuse both commands (`no_host`, see
  `internal-notes`); no shell found says so (`agent_missing`).

### Cleanup of session worktrees

When a worktree session ends (the agent exited, or it was closed), its worktree goes together with
its local branch `agent-session/<stamp>` only when that loses nothing: no uncommitted or untracked
changes and no commits that are on no remote branch (the hygiene's rule, #971 and earlier). Unknown
facts count as work. Otherwise the tile stays as "Kept", names what it holds and offers "Clean up…":

- **Open folder:** the worktree stays as it is.
- **Push as branch and remove:** commits open changes, pushes `agent-session/<stamp>` to the forge
  (for a pull request, for example), then removes the worktree.
- **Back up:** commits open changes, pushes them as `<prefix>-backup/session-<stamp>-<time>`, then
  removes the worktree.
- **Discard:** after a confirmation, removes the folder and the local branch with everything in them.

At app start a pass treats leftover session worktrees the same way. It never removes a worktree a
running session uses, the repository's working copy, anything that is not exactly
`<dispatch.worktree_root>/<repo>/session-<stamp>` on an `agent-session/…` branch, or anything whose
facts cannot be read. Only `git worktree remove`, `git worktree prune` and `git branch -D` on the
local session branch run; remote branches are never deleted. The coding agents' own data of a session
(transcripts and the like) is left alone; the agent-data cleanup of #971 covers only worker runs.

### Maximize

The session's toolbar has "Maximize" (icon, the tooltip names the shortcut). Maximized, the terminal
fills the window except a slim title bar with the name, the status and the actions, and "Restore".
⌘⇧M (Ctrl+Shift+M on Windows/Linux) maximizes and restores, also while typing in the terminal. Esc
restores only when the focus is outside the terminal; inside, Esc stays the agent's, as every plain
key does (Shift-Esc leaves the terminal first). Each toggle resizes the agent's terminal, so it draws
for the new size. The state is kept per session while the app runs; a restart opens all of them in
their normal size. The same applies to workers' terminals.

## Opening a session

- In Settings → Repos, use the terminal button on a repo row (`settings-repos-<account>-<repo>-agent-session`).
- In the repository view, "New session" sits in the work area above the sessions (`repo-agent-session`, #991).
- In the orchestrator chat, the button sits next to the scope chip when the scope is a repo or an item
  (`chat-agent-session`).
- On the board (#518), each repo and item has a terminal button (`dashboard-orchestrator-session-repo-<id>`,
  `dashboard-orchestrator-session-<repo>-<n>`), and the item sheet has a labelled one
  (`dashboard-orchestrator-sheet-session`). A session for an item tells the agent which issue to focus
  on. When the chat agent cannot start (store build, not installed, not signed in) the button stays
  focusable but does nothing and names the reason; the sheet also shows it as text with the fix.
- The shortcut is ⌘⇧A (Ctrl+Shift+A on Windows/Linux). It opens a session for the repo that has focus
  (a repo row), or else for the repo of the open detail view or chat scope. When there is no repo it does
  nothing.

A dialog (`agent-session-dialog`) then asks in a dropdown which coding agent opens
(`agent-session-dialog-agent`; only agents installed and signed in on this computer are listed,
including Antigravity, plus "Terminal (no agent)" in the app; the terminal variant asks only when
more than one ready agent is available, `agent_session_agents`). The last choice for the repo is
preselected (`ai.session.agents["<account>/<repo>"]`), otherwise the chat agent, otherwise the
first ready agent (or the plain terminal in the app when no agent is ready). A second dropdown (`agent-session-dialog-workspace`) asks where the agent should work; the line
under it (`agent-session-dialog-workspace-hint`) explains the chosen place, its effect and when it
fits:

- **Working copy** (`local_copy`): the repo's existing local copy, as found for the dispatcher (#427).
- **Fresh worktree** (`worktree`): a new worktree under `dispatch.worktree_root/<repo>/session-<stamp>`
  on the new branch `agent-session/<stamp>`, cut from the default branch. The user's copy is not touched.

The choice is saved per repo in `ai.session.workspaces["<account>/<repo>"]` and is preselected next time.

## What runs

- **Agent:** the agent picked in the dialog (by default the chat agent from `ai.agents.chat`): Claude
  Code, Codex or Gemini CLI. It is always started interactively, never with `-p`/`exec`, and it uses
  the CLI's own login.
- **Permissions and sandbox, like the workers:** every session the person starts (the terminal
  window, the in-app session, "Solve with an agent") runs in the same permission mode as the
  repository's workers (`worker_permissions`, `docs/security.md`), built by the same function
  (`gitoodo_core::agent::worker::permission_args`):
  - unattended (the default): Claude Code `--dangerously-skip-permissions`, Codex
    `--dangerously-bypass-approvals-and-sandbox`, Gemini CLI `--yolo`, Antigravity
    `--dangerously-skip-permissions --mode accept-edits` (plus session settings with
    `toolPermission: "always-proceed"`, `enableTerminalSandbox: false`,
    `allowNonWorkspaceAccess: true`, `artifactReviewPolicy: "always-proceed"`); no permission
    prompts and no sandbox;
  - guarded (the repository's "Agent permissions" setting): Claude Code `--permission-mode auto`,
    Codex's `workspace-write` sandbox with `-a never`, Gemini CLI `--yolo --sandbox`, Antigravity
    `--mode auto --sandbox` (with `toolPermission: "proceed-in-sandbox"` and
    `allowNonWorkspaceAccess: false`), each with the clone's git directory as the one extra
    writable folder. This is also how to give your own sessions the agent's checks back.

  Codex also gets the workers' startup settings (`--no-daemon`, no update offer or notices that wait
  for a key). Sessions start with the chat step's model and Gitoodo's default medium thinking effort
  (changeable interactively via `/effort` or `/model`); what stays out are worker hooks, status
  line, worker brief, turn-end rules and worker tool limits (sub-agents and lean start stay
  available).

- **Folder trust:** the person opened the folder on purpose, so the agent does not ask whether to
  trust it. Codex gets the folder and the repo's working copy for this run only (`-c projects=…`,
  nothing is written to its config), trusted or untrusted in the same mode as a worker's worktree;
  Claude Code gets the folder marked trusted in its own config, as for workers; Antigravity gets
  the folder and the repo's working copy in its session settings (`trustedWorkspaces`, never
  saved).
- **Environment:** the launcher script unsets every API key, token, secret, password and credential
  variable (`*_API_KEY`, `*TOKEN*`, `*_SECRET`, `*_PASSWORD`, `*CREDENTIALS*`) before it starts the
  agent. No API key is ever stored or passed. It also drops the markers a running agent leaves for its
  child processes, so a session opened from inside another agent session still starts as its own.
- **Git account:** on a forge host with an orchestrator account (the worker account chosen in
  setup, `orchestrator_accounts`), a plain `git push` or `git fetch` in the session authenticates
  as that account, not with whatever the computer's git credential helper (the macOS keychain, a
  credential manager) has stored for the host. The session's environment carries git configuration
  (`GIT_CONFIG_COUNT`, in a PowerShell window `GIT_CONFIG_PARAMETERS`) that clears the configured
  helpers for that host only and adds `gitoodo git-credential` as its helper; the helper reads the
  token from the system store when git asks and answers only for that host. No token is in the
  environment, the launcher script or a log. Every other host keeps the computer's own helpers,
  and without an orchestrator account nothing changes. The same applies to the in-app sessions
  (release, stall and terminal sessions included) and to prompt automations. Under **Settings →
  Worker account** a note names a different login the computer's keychain holds for that host
  (never a secret); the keychain entry itself is left alone, so your own terminal keeps using it.
- **Terminal:**
  - macOS uses iTerm if it is installed, otherwise Terminal. Both are driven by `osascript`. A
    terminal that was not running opens its first window on launch; the session uses that window
    instead of a second one.
  - Windows uses Windows Terminal (`wt`), otherwise a console window.
  - Linux uses `$TERMINAL` or the first known emulator.
- **Launcher script:** it is written readable only by the user and deletes itself when it starts.
- **Window title:** each session gets a title of the form "Gitoodo: <repo>", so several parallel
  sessions are easy to tell apart.
- **Workers:** the session is its own OS process. Closing it never stops or affects dispatcher workers.

All commands are built as data in `gitoodo_core::agent_session` and tested there. The app crate
(`src-tauri/src/agent_session.rs`) only gathers facts, writes the script and spawns the terminal.

## Primer

The first message tells the agent the repository, the forge kind and host (never the URL with
credentials), the default branch, the merge style, the workspace, how the dispatcher works and that it replies in
the app language.

- **Size:** it is at most 1600 characters (about 400 tokens).
- **No secrets:** credential-like words (tokens, URLs with credentials, long hex keys) are replaced
  with `[redacted]`.
- **Template:** the template can be edited in Settings → AI assist → "Agent session primer"
  (`settings-aiAssist-primer`), using the placeholders `{repo}`, `{forge}`, `{default_branch}`,
  `{merge_style}`, `{workspace}`, `{dispatcher}` and `{language}` (the app language, which the
  agent replies in).
- **Built-in template:** an empty template (`ai.session.primer`) means the built-in one, and "Reset"
  restores it.

## Errors

The dialog shows a readable reason (`agent-session-dialog-error`) for each of these errors:

- `no_local_copy`: there is no working copy.
- `agent_missing`: the agent is missing or not logged in.
- `no_terminal`: no terminal was found.
- `worktree_failed`: the worktree could not be created.
- `script_failed` or `spawn_failed`: the launcher script could not be written, or the terminal could not
  be started.

## Known limits

- The Mac App Store sandbox may block driving Terminal/iTerm through Apple Events. This needs the
  automation entitlement and the user's consent, and has not yet been checked in a store build.
- The Windows launch path is covered by tests as data only and has not been run on a real Windows system.
- In-app sessions (#991): the dialog offers no custom program; a program path set for the agent in
  `dispatch.agent_programs` is used. They run on this computer only (no worker machine), have no
  entry in the sidebar and are not yet checked on a real Windows system. The store builds keep the
  system terminal, since they ship no CLI and may run no process that outlives the app.
