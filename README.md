<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/gitoodo-lockup-dark.svg">
  <img src=".github/assets/gitoodo-lockup-light.svg" alt="Gitoodo" width="340">
</picture>

### Coding agents work through your issues.

An issue-, pull-request- and Git-based orchestrator for AI coding agents.<br>
A coding agent starts on every ready issue, opens the pull request and Gitoodo merges it.<br>
When a decision is missing, the question reaches you as a card.

macOS and Windows · Forgejo, Gitea, GitHub and GitLab · Open source (MIT)

[Website](https://gitoodo.com/?mtm_campaign=github-readme) ·
[Documentation](https://gitoodo.com/docs/?mtm_campaign=github-readme) ·
[Download](https://github.com/silvio-l/gitoodo/releases/latest) ·
[Changelog](CHANGELOG.md) ·
[FAQ](https://gitoodo.com/docs/faq/?mtm_campaign=github-readme)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/shots/en-dark-wide-15-overview.png">
  <img src="site/shots/en-light-wide-15-overview.png" alt="The Gitoodo overview: figures on running workers, questions waiting for you, active repos and merges this week, a list of the questions that need you, and the activity of the last twelve weeks.">
</picture>

## What Gitoodo does

An issue-, pull-request- and Git-based orchestrator for AI coding agents, as a desktop app for macOS
11+ (Apple silicon) and Windows 10/11 on Forgejo/Gitea, GitHub and GitLab (Linux is coming later).

You describe what you want to build. Gitoodo breaks it down into issues with dependencies and
priorities, starts an agentic coding tool (Claude Code, Codex or Gemini CLI) as a **worker** for every
ready issue, each in its own worktree and branch, and merges the pull request in your repository's
style. The forge is the ledger: every state can be rebuilt from issues, labels and pull requests. You
are only asked when a decision is missing.

- **Issues either way:** write them yourself, on the forge or with **New task** in a repository's view (you describe
  the task, Gitoodo writes the title), or
  have them created: in the **orchestrator chat** you talk about your plan, Gitoodo drafts the
  repository and the issues and creates or changes something only after your click. Both kinds are
  handled alike. Workers can propose follow-up issues for work they find outside their own;
  those join the queue too, or wait for your approval where you switch that on per repository.
- **Workers:** one per ready issue, on this machine or on further machines over SSH; you see each
  worker live and can step in. Each is a single agent session, without sub-agents unless a
  repository allows them.
- **Questions to you:** a worker that needs a decision asks in its issue. A question in the
  [Gitoodo format](#question-format) is shown as an answer card with the recommendations
  preselected; sending posts a short comment such as `1b 2 yes`.
- **On your phone:** the Gitoodo app for iPhone and Android, paired once by QR code, answers the
  questions and switches the autopilot per repository away from the desk, end-to-end encrypted to
  your own computer, with notifications for new questions (see [phone](docs/mobile.md)).
- **Your subscription:** workers run the agent CLIs you already use; no API key needed.
- **Setup assistant:** service, labels, repository, agent instructions and the first worker, each
  step checked and done for you.

**The repository is your workplace.** The sidebar lists your repositories and, under each, its
running sessions with their state; the large area shows the selected repository: one tile per
running session (the grid shrinks as more run, a click enlarges one) and the queue beside it. Each
repository has one switch, **autopilot on** or **paused**. In a session you click into the terminal and type
straight into the agent's terminal (nothing goes to the forge), pause, continue, cancel or restart it. The
header says in every view whether everything runs or how many things need you, and a click leads
there. **All repos** gathers the sessions, issues, release and activity of every repository; the
status page says in one sentence whether everything runs, with one line per part.

**Asked of me** lists what waits for you in repositories with the autopilot on (questions first,
then tasks), grouped by repository; a setting brings in the other repositories too. Without the
orchestrator (direct mode, also the store build) Gitoodo is only this list across repositories and
accounts, with a tray counter and notifications. Both read the same issues; you can switch at any
time.

Network access happens only in the Rust core: your forge servers, plus anonymous usage statistics
you can switch off, feedback you send yourself, the update check, your agent's plan usage and what
you set up (chat webhooks, worker machines). Every connection is listed in the
[network inventory](docs/privacy-network-inventory.md).

Documentation for users and developers, in six languages and rebuilt with every release, is on
the website: [gitoodo.com/docs](https://gitoodo.com/docs/?mtm_campaign=github-readme). Changes: [CHANGELOG.md](CHANGELOG.md).

## Safe by default

- **Merges wait for your checks.** A pull request is merged only after the checks your repository
  requires have passed. A repository with no CI at all is merged after a short wait (180 s by
  default, `dispatch.ci_grace_seconds`), so set up CI first.
- **Every pull request is reviewed first.** Before the merge, a review session of its own reads
  the worker's change with the code around it and reports only findings that hold up against a
  counter-check: line comments, a short summary and the check `gitoodo/review`. Important findings
  go back to the worker. Per repository off, report only (default) or must pass, at three levels
  (Quick, Standard, Thorough), on your own agent logins. Details:
  [pull request review](docs/orchestrator/pr-review.md).
- **Required reviews count.** If branch protection requires approvals, Gitoodo waits for them and
  shows you a card instead of merging.
- **You can stop anything.** Hold or veto any pull request, pause one repository or everything;
  pausing also stops the running workers.
- **Only trusted people steer workers.** Issues from people you don't trust start a worker only
  after your approval, and their comments never reach a worker unmarked.
- **Guarded mode.** For repositories where more is at stake, **Workers with permission checks**
  runs each worker with its agent's own permission checks and sandbox. Details:
  [security model](docs/security.md).

## How it works

1. **Issues.** You write them yourself or plan them in the chat. Labels, dependencies and
   priorities (p0 to p3) decide what is ready; Gitoodo maintains the status labels `ready`,
   `in-progress`, `in-review` and `blocked`.
2. **Workers.** For every ready issue an agent starts in its own worktree. A lease keeps two
   agents from taking the same issue, and a worker that hangs is restarted.
3. **Questions.** When the agent needs a decision, it asks in the issue in the
   [question format](#question-format). You answer from the card; the answer goes back to the
   issue as a short comment.
4. **Merge.** Gitoodo reviews the pull request itself, the worker fixes what is important, and the
   pull request is kept up to date and merged in your repository's style (squash, merge, rebase or
   fast-forward) once the checks your repository requires have passed. You step
   in only when an agent asks, a merge conflict needs a person or checks keep failing; afterwards
   the worktree and the branch are removed.

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="site/shots/en-dark-wide-05-chat.png">
        <img src="site/shots/en-light-wide-05-chat.png" alt="The orchestrator chat: a plan is split into three issues, and the first one waits as a proposal card for your OK.">
      </picture>
      <p align="center"><sub><b>Chat:</b> nothing is written until you click Apply</sub></p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="site/shots/en-dark-wide-03-question-card.png">
        <img src="site/shots/en-light-wide-03-question-card.png" alt="A question card: which storage backend the cache should use, with three options and the agent's recommendation preselected.">
      </picture>
      <p align="center"><sub><b>Questions:</b> the recommendation is preselected</sub></p>
    </td>
  </tr>
</table>

## Installation

To hear about new releases, watch this repository on GitHub (**Watch → Custom → Releases**).

**macOS 11 or later on Apple silicon (Intel Macs are not supported):** download `Gitoodo-<version>-macos-arm64.dmg`
from the landing page or the project's **Releases** page, open it and drag Gitoodo onto
Applications. The app is signed with a Developer ID and notarized by Apple.

**Or one line in Terminal** – downloads the same signed and notarized release,
checks its SHA-256, installs Gitoodo to `/Applications` (or `~/Applications`), links the `gitoodo`
command into `~/.local/bin` and opens the app. Running it again updates in place; no sudo.
Afterwards the app updates itself (Settings → About Gitoodo → “Update automatically”, on by
default and explained on the first start): it checks every package like the install line does.

```sh
curl -fsSL https://gitoodo.com/install.sh | bash
```

Remove Gitoodo completely – app, command, services, settings, caches, logs, stored tokens, the
agent skill and privacy permissions – with the line below. The repositories Gitoodo cloned and
its worker worktrees go only after asking (or with `--purge-repos`), never while they hold
uncommitted or unpushed work; your own checkouts are never touched. It ends with a check that
lists anything left; `--dry-run` only shows what it would remove, `--check` only checks,
`--keep-repos` keeps the working copies without asking.

```sh
curl -fsSL https://gitoodo.com/uninstall.sh | bash
```

Remote machines added as workers keep their own clones; remove those there.

**Windows 10 (2004 or later) and 11, x64:** download `Gitoodo-<version>-windows-x64.msix` from the
landing page or the **Releases** page and open it; Windows' App Installer installs Gitoodo for your
user only (no admin rights), shows the verified publisher and puts the `gitoodo` command on the
PATH. Settings → Apps removes the app again, but a background service you set up, settings and
tokens stay; `uninstall.ps1` (below) removes everything. Opening `Gitoodo.appinstaller`
from the same release instead installs the same package and lets Windows keep it updated. The
MSIX needs the Windows signing certificate; releases without it offer only the setup below.

**Or one line in PowerShell** – reads the release's `releases.json`, checks the installer's SHA-256
and its publisher signature, installs Gitoodo for your user only and opens the app; running it
again updates in place. It takes the MSIX (and registers Windows' automatic updates for it) when
the release has a signed one, otherwise the per-user setup (installs to `%LOCALAPPDATA%\Gitoodo`
and puts the `gitoodo` command on your user PATH). `-Package setup` or `-Package msix`
(`$env:GITOODO_PACKAGE`) picks one; switching keeps settings, tokens and services.

```powershell
irm https://gitoodo.com/install.ps1 | iex
```

Remove Gitoodo completely – app, command and PATH entry, background task, settings, caches, logs,
WebView data, stored tokens in Credential Manager, autostart and the agent skills – with the line
below. Repositories follow the same rules as on macOS: Gitoodo's clones and worktrees go only after
asking (or with `-RemoveRepos`), never while they hold unsaved work; your own checkouts are never
removed. It ends with a leftover check. Options (`-DryRun`, `-Check`, `-RemoveRepos`, `-KeepRepos`,
`-Yes`) go after the script:
`& ([scriptblock]::Create((irm https://gitoodo.com/uninstall.ps1))) -DryRun`, or as
environment variables (`$env:GITOODO_DRY_RUN=1`) before the `irm | iex` line.

```powershell
irm https://gitoodo.com/uninstall.ps1 | iex
```

Or download `Gitoodo-<version>-windows-x64-setup.exe`, the classic per-user setup, and run it;
uninstall it under Settings → Apps (that removes the app and its background task, but keeps
settings and tokens). Removing the MSIX under Settings → Apps keeps settings, tokens and a
background service you set up (an MSIX has no uninstall step of its own; the app says so where
you set up the service); the line above removes those too. Check the publisher before approving
any system prompt.

A Homebrew cask for macOS and a winget package for Windows are prepared but not published yet.

**Linux** is coming later.

Every download has a `.sha256` beside it. Maintainers: release steps, including the website and
docs rebuild, are in [docs/release.md](docs/release.md).

### Build from source

Only needed if you want to build Gitoodo yourself; the installers above are the normal way.

Prerequisites are listed under [Development](#development): Rust (stable), Node.js (current LTS)
and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for the OS (macOS: Xcode
Command Line Tools; Windows: Microsoft C++ Build Tools and WebView2).

```sh
npm ci
npm run tauri build
```

The installers land in `target/release/bundle/` (`dmg` and `.app` on macOS, `msi` and `nsis` on
Windows). Builds are made on the target OS; there is no cross-compilation.

## Getting started

### First launch and token assistant

Gitoodo lives in the macOS menu bar or Windows notification area (possibly under the hidden-icons
arrow). Click its icon, open **Settings**, then **Add account**. Choose Forgejo/Gitea, GitHub or
GitLab and enter your server address. The token assistant opens your forge's token page and
lists the required permissions with the reason for each; create a token there, paste it into the
assistant, and click **Check**. Once the account is connected, Gitoodo starts syncing; use the same
assistant for additional accounts. When a token expires or a new version needs more permissions,
**Replace token …** on the account takes the new token in one step; the account keeps its settings.

| Forge               | Permissions (as on the forge's token page)                                                 |
| ------------------- | ------------------------------------------------------------------------------------------ |
| GitHub classic      | `repo`, `read:user`                                                                        |
| GitHub fine-grained | Metadata: Read-only, Issues: Read and write                                                |
| GitLab              | `api` (`read_api` only reads)                                                              |
| Forgejo/Gitea       | user: Read, repository: Read, issue: Read and write (set by hand; no preselection by link) |

The reasons per permission and how to replace a token are in
[docs/token-permissions.md](docs/token-permissions.md).

### Direct and orchestrator mode

Settings → Mode chooses where the main view gets its picture; onboarding recommends orchestrator mode.
**Orchestrator** shows the picture of the Gitoodo services instead: the classifier keeps labels
and the work queue, each repository's view shows its sessions and queue, and "All repos" lists
each issue with readiness, score, dependencies, cycle marker and current lease holder. The app reads it over the
local socket; if no classifier answers, it starts `gitoodo classifier` once (next to the app,
else from `PATH`). When that fails, the view shows the error with a retry button – it never
switches back to direct mode on its own.
**Direct** (the stored default until onboarding or Settings choose otherwise) polls your forges
from the app itself, leaves labels alone and shows "Asked of me" for every repository.

### Optional agent skill

The skill `gitoodo-questions` teaches Claude Code to ask in exactly this format. It is optional:
Gitoodo works without it, only hand-written questions then show as plain text with a free comment.
Install it either in the app (**Settings → Skill → Install skill**, which writes only
`~/.claude/skills/gitoodo-questions/SKILL.md`) or by hand:

```sh
mkdir -p ~/.claude/skills
cp -R skill/gitoodo-questions ~/.claude/skills/
```

Remove it by deleting that folder. For Codex and other agents, copy the section in
[skill/agents-section.md](skill/agents-section.md) into the `AGENTS.md` of your repository (the app has a button
for it too).

## Orchestrator

The orchestrator runs as the `gitoodo` command line and its headless services; the app is its
front end. Only direct mode works without them. Full reference: [docs/daemon.md](docs/daemon.md) and
[docs/orchestrator/spec.md](docs/orchestrator/spec.md).

- **Setup:** Settings → Setup assistant guides you through service, account, labels, repository
  and first worker, checks each step and does it for you; every step also works by hand, see
  [setup](docs/orchestrator/setup.md).
- **Services:** `gitoodo service install` registers the classifier (launchd, systemd user unit or
  scheduled task); `gitoodo dispatcher` starts workers
  ([dispatcher](docs/orchestrator/dispatcher.md)). Check a setup with `gitoodo doctor`, which also
  names the active token source.
- **Modes:** Settings → Mode switches the app between direct and orchestrator mode (see above). In
  orchestrator mode the footer status bar shows Claude's 5-hour and weekly usage, a lock or reached
  threshold, running workers and the queue.
- **Satellites:** further hosts run workers over SSH (`gitoodo host add`, `gitoodo attach`), see
  [satellites](docs/orchestrator/satellites.md).
- **Chat:** talk to the orchestrator in the app, see [chat](docs/orchestrator/chat.md).
- **Release planning:** `release:next` and `priority:p0` items with their dependencies form the
  release scope; `gitoodo release` and the app's release view show progress, see
  [release](docs/orchestrator/release.md).
- **Configuration:** `settings.json` (accounts, poll interval, mode, overview labels) is shared by
  app and CLI; `orchestration.json` enables repositories and sets states, lease time and label
  names. Both live in the config folder listed in [docs/daemon.md](docs/daemon.md#shared-configuration).
- **Tokens:** the system secret store, or on headless hosts systemd credentials
  (`gitoodo-token-<id>`) or the service environment (`GITOODO_TOKEN_<ID>`); see
  [docs/daemon.md](docs/daemon.md#tokens).

### Dispatcher

`gitoodo dispatcher` starts one Claude worker per ready issue in its own worktree, renews leases,
restarts hung workers, merges finished pull requests and cleans up; workers ask humans with
`gitoodo ask`. In orchestrator mode each running worker is a session tile in its repository's view
with a live terminal (output, input, detach; macOS and Linux). See
[docs/orchestrator/dispatcher.md](docs/orchestrator/dispatcher.md).

A failed check that is flaky costs no worker restart: the dispatcher starts it once more when it
failed before a test ran, was green on the same commit before, or is marked flaky in the
repository's house rules. The house rules (`.gitoodo/pr-care.md` on the default branch, edited in
the repository settings under Merging) also say which checks count, how lockfiles and generated
files are made again, who settles review comments and when the base branch comes in; see
[Checks](docs/orchestrator/dispatcher.md#checks).

### Orchestrator chat

In orchestrator mode you talk to the orchestrator in the "Chat" tab of the main window. It is your
session of the agent you picked in the settings: Claude Code (stream-json), or Codex or Gemini CLI
over ACP, always under your own subscription and never with an API key. Its only tool source is
`gitoodo mcp`, so it can read the ledger and inspect workers. Every change it suggests (comments,
labels, new issues, answers to questions, pausing or resuming a repository, stopping a worker) is
shown as a card and only applied after your OK. Details: [docs/orchestrator/chat.md](docs/orchestrator/chat.md).

### Satellites

Further machines can run workers: `gitoodo host add <name> <ssh-target>` registers a host (no secrets
in the config; needs `gitoodo` on the remote `PATH`), `gitoodo attach [<host>] <issue>` opens a
worker's terminal. `gitoodo host add --test <name> <ssh-target>` adds a test machine instead: no AI
agent ever runs there, and workers elsewhere use its desktop for desktop tests
(`gitoodo host role <name> worker|test` switches it later). Details:
[docs/orchestrator/satellites.md](docs/orchestrator/satellites.md).

### Question format

Agents ask in a machine-readable block inside an issue body or comment; a person can also answer a
question with a normal comment. The single source of truth is
[docs/question-format.md](docs/question-format.md); the parsers, the agent skill and the tests
follow it. It is an open standard with a stable, versioned address,
https://gitoodo.com/spec/questions/v2/, which the site build generates from that
document. In short:

```text
<!-- gitoodo:questions v2 id="cache-strategy" kind="worker" -->
@silvio **Silvio** (answer e.g. `1b` or `2 yes`)
1. How should the list be cached?
   a) In memory – fast, lost on restart
   b) On disk – survives restarts, slightly slower
   Recommendation: a
2. Start with the implementation now? (yes/no)
   Recommendation: yes
<!-- /gitoodo:questions -->
```

## Privacy and feedback

### Privacy

Tokens are kept in the system secret store (macOS Keychain, Windows Credential Manager, Secret
Service) or, for headless services, in the service environment or systemd credentials; never in
settings files or the frontend's persistent storage.
Gitoodo contacts your configured forge servers to sync your data; optional chat notifications
contact the webhook you configure.
Feedback is sent only when you press Send, never automatically;
see [Feedback](#feedback) and the [privacy policy](docs/privacy.md).
Anonymous usage statistics are on by default: the last onboarding step shows the switch with what
is sent, you can switch it off there or any time in Settings → General, and nothing is sent before
you finish onboarding. They never contain repo or account
names, contents, tokens or your server addresses; all connections are listed in the
[network inventory](docs/privacy-network-inventory.md).

### Feedback

Feedback goes only when you press **Send**, via the GbR's own relay
(behind Cloudflare) by mail to the GbR mailbox. Your text and the category are always sent;
technical details, logs, screenshots and a reply address only if you choose so for that
message, with a preview first. The reply address is off by default. The relay stores no
content and logs only metadata (sender ID, time, reference ID, result, size, daily-salted IP
hash) for 14 days. Nothing is published. Every message carries an app-generated idempotency ID,
so a retry never arrives twice; the thank-you with the reference ID appears only after the relay
accepted the message. Without a connection (or on 429/503) the message waits in a local outbox and
is retried with backoff, respecting `Retry-After`, for up to 24 hours; your text stays in the
dialog and can be sent again or copied. One message per 60 seconds. Details: [docs/privacy.md](docs/privacy.md).

### Sharing and build settings

**Give feedback** (Help menu or **Settings → About Gitoodo**) opens a private dialog: an optional
category, your text, then **Send**. Nothing is sent
automatically; **Recommend Gitoodo** copies the project link.
There are no automatic feedback prompts. Store builds may show the system's own rating
request; Settings → System turns it off or stops it for good.

Distributors can set `VITE_PROJECT_URL`, `VITE_FEEDBACK_RELAY_URL` and `VITE_FEEDBACK_SENDER` in the build environment or
`.env.local` before `npm run tauri build`. The default project is
`https://github.com/silvio-l/gitoodo`; an empty `VITE_FEEDBACK_RELAY_URL` hides the
feedback entries. Release builds send as `gitoodo`, dev and test-access builds as `gitoodo-test`
(subject `[TEST][Gitoodo]`). The app holds no secret.

The help menu ("?" in the footer, Cmd-? on macOS, F1 on Windows) reads its links from the same
build config (`src/core/buildConfig.ts`): `VITE_DOCS_URL` (default: the docs of the website; the
help center links each topic to its page there) and `VITE_CHANGELOG_URL`; an entry without a URL is
hidden. `VITE_REPO_PUBLIC=1` adds the
public repo link and "Report a bug on GitHub (public)".
**Keyboard shortcuts** (help menu, or "?" when no text field has focus) lists every shortcut of
the app, grouped and searchable. All bindings live in one registry (`src/ui/shortcuts.ts`), which
also feeds this sheet.
Use public HTTPS destinations without credentials or private host addresses. These are public
build settings, never secrets. This direct-download build has no store rating action.

## Development

Prerequisites: Rust (stable, edition 2024), Node.js (current LTS), and the Tauri 2 system
prerequisites for your OS.

```sh
npm ci
npm run tauri dev        # run the app
npm run tauri build      # build installers for the current OS
```

Every build embeds its identity (`src-tauri/build.rs`): the short and the full commit, `-dirty` for
a modified work tree, `unknown` without Git metadata (`GITOODO_COMMIT` overrides it), the build time
in UTC (`SOURCE_DATE_EPOCH` when set, for reproducible builds) and the variant `direct` or `store`.
The status bar shows the plain version; a click on it opens "About Gitoodo" (also in the macOS app
menu, the help menu and Settings), which shows version, commit, build time in the local time zone,
variant, system and licence and copies them for a bug report. The log names the build at start,
and on macOS the commit is readable without starting the app:

```sh
plutil -extract GitoodoCommit raw /Applications/Gitoodo.app/Contents/Info.plist
```

### Stack

- Tauri 2 shell (`src-tauri`, crate `gitoodo-app`, binary `gitoodo-app`), kept thin.
- Core logic in `crates/core` (crate `gitoodo-core`, no Tauri): forge adapters, settings, sync,
  secrets. All network access happens in Rust; tokens live only in the system secret store or the
  service environment, never in files.
- Frontend: React + TypeScript + Vite (`src/`).

### Quality gates

`scripts/ci-gates.sh` runs every repository gate: typos, `cargo fmt`, `clippy -D warnings`,
`cargo test`, `cargo machete`, `cargo deny`, Prettier, `tsc`, ESLint (type-aware), Knip, Vitest and
the frontend build. `GATES_FULL=1` makes a missing tool fail instead of being skipped:

```sh
GATES_FULL=1 bash scripts/ci-gates.sh
```

Extra tools: `cargo install cargo-machete cargo-deny`, plus `typos` and `gitleaks`.

Before the Rust gates it checks the free disk space: 10 GB without a `target/` folder, 4 GB with
one. With less it stops at once and says so; `GATES_MIN_FREE_GB=<n>` sets the requirement, `0`
switches the check off.

The GitHub CI (`.github/workflows/ci.yml`) runs the same checks on every pull request.

#### Version pins

- `typescript` is pinned to `~6.0`: `typescript-eslint` 8.x declares the peer range `<6.1.0`.
  Lift the pin once `typescript-eslint` supports the next TypeScript minor.
- `deny.toml` ignores a few advisories that come only through Tauri's Linux stack (GTK 3, zbus 5);
  each entry names when it is lifted.

## Support

Gitoodo is open source and stays fully usable. If it saves you work, you can support its
development voluntarily. Supporting unlocks nothing, and every feature works the same without it.
You choose the amount at the provider; monthly only if you pick it there.

- [GitHub Sponsors](https://github.com/sponsors/silvio-l): monthly or one-time, with a GitHub
  account
- [Ko-fi](https://ko-fi.com/silviol): one-time or monthly, no account
- [PayPal](https://www.paypal.com/donate/?hosted_button_id=GY8ZQQGJB9XPY): one-time, any amount,
  no account
- [Buy Me a Coffee](https://buymeacoffee.com/silvio.lindstedt): one-time, with card, Apple Pay or
  Google Pay

Without money: a star on the repository or a recommendation helps more people find Gitoodo. These
are the same ways as in the app (Settings → Support development, see
[docs/support.md](docs/support.md)).

## Contributing

Bug reports and ideas go to the issue tracker of the project, or use **Give feedback** in the app.
For code changes see [CONTRIBUTING.md](CONTRIBUTING.md): open a pull request against `main`;
`scripts/ci-gates.sh` must pass. Security problems: [SECURITY.md](SECURITY.md). Everyone taking
part follows the [Code of Conduct](CODE_OF_CONDUCT.md). By contributing you agree that your work is
released under the MIT licence.

## Security

Please report vulnerabilities privately, not as a public issue: see [SECURITY.md](SECURITY.md).

## Licence

MIT, see [LICENSE](LICENSE).
