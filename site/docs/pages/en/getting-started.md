# Getting started

Gitoodo is an orchestrator for your repositories: you describe what you want to build, Gitoodo turns it into issues and lets coding agents (Claude Code, Codex or Gemini CLI) work on them as **workers** until the pull requests are merged. Each repository is a workplace: the sidebar lists its running sessions under it, its view shows them as tiles, and one switch turns the autopilot on or pauses it. Without the orchestrator only **Asked of me** remains: Gitoodo then collects what is waiting for you. This page takes you from installation to the first worker.

## What you need

- A Mac with Apple Silicon, or Windows 10/11 (x64).
- An account on Forgejo, Gitea, GitHub or GitLab, self-hosted works too.
- For the orchestrator: an agent CLI you already use and are signed in to (Claude Code, Codex or Gemini CLI). Workers run under your own subscription; Gitoodo needs no API key.

## Install

**macOS (Apple Silicon).** One line in Terminal downloads the signed and notarized release, checks its SHA-256, installs Gitoodo to `/Applications` (or `~/Applications`), links the `gitoodo` command into `~/.local/bin` and opens the app. Running it again updates in place; it needs no sudo.

```sh
curl -fsSL https://gitoodo.com/install.sh | bash
```

To remove Gitoodo completely (app, command, services, settings, caches, logs, stored tokens, the agent skill and privacy permissions):

```sh
curl -fsSL https://gitoodo.com/uninstall.sh | bash
```

It asks before it deletes repositories Gitoodo cloned and never touches your own checkouts; `--dry-run` only shows what it would remove.

**Windows 10/11 (x64).** One line in PowerShell reads the release, checks the setup's SHA-256 and its publisher (the code signature), installs Gitoodo for your user only to `%LOCALAPPDATA%\Gitoodo`, puts the `gitoodo` command on your PATH and opens the app. Running it again updates in place; it needs no admin rights.

```powershell
irm https://gitoodo.com/install.ps1 | iex
```

While a release's Windows installer is not signed yet, the command stops before it installs anything and says so; download the setup `.exe` from the download section instead. Windows SmartScreen then warns about an unknown publisher: choose **More info**, then **Run anyway**.

To remove Gitoodo completely (app, command, background task, settings, caches, logs, stored tokens in Credential Manager, autostart and the agent skill):

```powershell
irm https://gitoodo.com/uninstall.ps1 | iex
```

Like on macOS it asks before it deletes repositories Gitoodo cloned and never touches your own checkouts. Options go after the script, for example `& ([scriptblock]::Create((irm https://gitoodo.com/uninstall.ps1))) -DryRun`. You can also download the setup `.exe` from the project's Releases page and run it; check the publisher before you approve a system prompt. Removing Gitoodo under Windows Settings → Apps removes only the app: with the MSIX package a background service you set up, settings and stored tokens stay; the line above removes them too.

**From source.** With Rust, Node.js and the Tauri 2 prerequisites installed, `npm ci` and `npm run tauri build` build the installers for the current system; see [Building](dev:building).

## The introduction

On first start Gitoodo walks you through a short introduction. You can skip any step and repeat the whole introduction later under **Help & Feedback → Getting started**.

1. **Language.** Gitoodo follows the system language; Settings → General changes it.
2. **How should Gitoodo work?** Choose **Orchestrator** (recommended) or **Direct**. You can switch at any time under Settings → Mode.
3. **Connect your forge.** Enter the server address and a token. The token assistant asks what Gitoodo should do with your repositories (preselected from the mode you just chose), opens your forge's token page and lists every permission the token needs for that in one block, with its reason and the role your account needs. Confirm that you set these permissions, paste the token and click **Check**. The token goes to the system secret store (macOS Keychain, Windows Credential Manager), never into a file or a log.
4. **Repos.** Switch on the repositories Gitoodo should read. Switched-off repositories are not queried at all.
5. **Set up the orchestrator** (orchestrator mode only). Gitoodo sets up every repository you just picked the same way: labels, switching on and a local copy, plus the background service, the skill and the dispatcher.
6. **Notifications.** Allow notifications, so Gitoodo can tell you when a decision is waiting, even with the window closed. A click on a notification opens what it is about: the question, the issue in its repository, the worker machines or the status page.
7. **Start and shortcut.** Decide whether Gitoodo starts at login and which keyboard shortcut opens it from any app.
8. **Usage statistics.** The last step shows the anonymous usage statistics with what they send; you can switch them off there. Nothing is sent before you finish the introduction.

Gitoodo then lives in the macOS menu bar or the Windows notification area as a check mark. When the check mark turns red, something is waiting for you.

## Orchestrator mode first

If you chose the orchestrator, the introduction ends with the **setup assistant**. It checks each part of the setup right away and does what is missing:

- the background service (`gitoodo service install`: launchd, a systemd user unit or a scheduled task),
- the status labels in each repository,
- switching the repository on for orchestration and a local working copy,
- the agent instructions and the optional `gitoodo-questions` skill,
- the dispatcher, which starts the workers, and a check that your agent CLI is installed and signed in.

You can open the assistant again under Settings → Mode with **Start setup**; every step also works by hand, see [Orchestrator setup](dev:orchestrator-setup).

From then on the work goes like this:

1. Get issues into the repository, either way: describe your plan in the **Chat** tab, and the orchestrator suggests repositories and issues and creates them only after your click; or write issues yourself, on the forge or with **New task** in a repository's view. Gitoodo treats both alike.
2. The dispatcher starts one worker per ready issue, each in its own worktree and branch. Each runs as a session: under its repository in the sidebar and as a tile in that repository's view. A click enlarges the tile; there you take over, send the agent an instruction, pause, continue, cancel or restart. The header says in every view whether everything runs or how many things need you.
3. When a worker needs a decision, it asks in its issue. The question appears under **Asked of me** as an answer card with the recommendation preselected.
4. Finished pull requests are merged in the style your repository allows; see [Merge and release](doc:merge-and-release).

The store version for the Mac App Store has no orchestrator: its sandbox allows no background services and no workers. The orchestrator comes with the direct download.

## Only “Asked of me” (direct mode)

Direct mode needs nothing but an account. Gitoodo polls your forges from the app and shows what waits for you across repositories and accounts: questions in issues, assigned issues, review requests and status labels, with the tray counter and notifications. It does not start workers and leaves labels alone. Both modes read the same issues, so you can start in direct mode and switch to the orchestrator later under Settings → Mode.

## Next steps

- [Daily use](doc:daily-use): the four tabs and how a day with Gitoodo looks.
- [Questions](doc:questions): how agents ask and how you answer.
- [Settings](doc:settings): every setting in one place.
- [Troubleshooting](doc:troubleshooting) and the [FAQ](doc:faq) if something does not work.
