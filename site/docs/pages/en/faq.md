# FAQ

Short answers to the questions that come up most. For a problem in the app, start with [Troubleshooting](doc:troubleshooting).

## Which forges does Gitoodo support?

Forgejo, Gitea, GitHub and GitLab, self-hosted instances too, in both modes. You can connect several accounts on different forges at once.

## Do I need an API key for the agents?

No. Workers and the orchestrator chat run the agent CLIs you already use (Claude Code, Codex or Gemini CLI) under your own subscription. Gitoodo checks that the CLI is installed and signed in; it never asks for an API key.

## What is the difference between orchestrator and direct mode?

As an **orchestrator**, Gitoodo breaks plans into issues, starts a coding agent for every ready issue and merges the result; background services keep labels and the work queue. Every repository with the autopilot on works through its issues by itself; you see the sessions in its view and step in when needed. In **direct mode** only **Asked of me** remains: what waits for you (questions, issues, pull requests, status labels), and you start the work yourself. Both read the same issues; Settings → Mode switches at any time. See [Getting started](doc:getting-started).

## Why is there no orchestrator in the Mac App Store version?

The store sandbox allows no background services and no workers. The orchestrator comes with the direct download; the store version offers direct mode with **Asked of me**.

## Where are my tokens stored?

Only in the system secret store: macOS Keychain, Windows Credential Manager or Secret Service. Headless services read them from systemd credentials or the service environment. Tokens are never written to settings files, logs, error messages or the app's interface. Which permissions a token needs and why is listed in [Forge tokens](dev:forge-tokens).

## Which servers does Gitoodo contact?

Your configured forge servers, the webhook of optional chat notifications, the feedback relay only when you press Send, and the anonymous usage statistics unless you switch them off. The complete list with what is sent is the [network inventory](dev:network-inventory).

## Can I turn off the usage statistics?

Yes. The last step of the introduction shows the switch with what is sent, and Settings → General has it any time. Nothing is sent before you finish the introduction, and the statistics never contain repository or account names, contents, tokens or server addresses.

## Do I have to write every issue myself?

No, there are two ways. You can write issues yourself, on the forge or with **New task** in a repository's view. Or you have them created: describe your goal in the **Chat** tab, and the orchestrator drafts the issues, each as its own card with title, text and labels; an issue is created only when you click **Apply**. Gitoodo treats both alike: the chat writes with your connected account, so either way the issue is yours, becomes ready by itself once its description is complete, and a worker picks it up. See [Chat](doc:chat). A worker can also propose a follow-up issue when it finds work outside its own issue. Gitoodo opens it with a link back to the original issue, and it joins the queue like your own issues. If you want to read each proposal first, switch on **Approve each follow-up before it is worked on** in the repository's settings under Workers; then it waits for your yes under **Asked of me**.

## How do agents ask me something?

A worker that needs a decision writes a question block into its issue, in the open [question format](dev:question-format). Gitoodo shows it under **Asked of me** as an answer card with the recommendations preselected; sending posts a short comment such as `1b 2 yes`. You can always answer with a normal comment on the forge instead. At first the list shows only what waits in repositories with the autopilot on, grouped by repository, questions before tasks; the rest sits behind the note "N more from repos without autopilot – show" at the end and counts nowhere. To see and count everything, turn on "Questions from repos without autopilot too" under Settings → Notifications. See [Questions](doc:questions).

## Do I need the `gitoodo-questions` skill?

No, it is optional. It teaches coding agents to ask in exactly the Gitoodo format. Without it, hand-written questions show as plain text with a free comment field. For Claude Code, install it under Settings → Skill; for Codex and other agents, copy the section of `skill/agents-section.md` into your repository's `AGENTS.md`.

## How does Gitoodo merge pull requests?

The dispatcher merges a finished pull request once its checks pass, in the merge style you choose under Settings → Dispatcher (squash by default), globally or per repository. If the repository does not allow that style, it takes the first allowed one of squash, fast-forward only, merge commit and rebase. Hold and veto labels stop single pull requests; see [Merge and release](doc:merge-and-release) and the [dispatcher reference](dev:dispatcher).

## Can workers run on other machines?

Yes. Further hosts run workers over SSH: `gitoodo host add <name> <ssh-target>` registers a host, which needs `gitoodo` on its `PATH`. See [Satellites](dev:satellites).

## How do I update or remove Gitoodo?

On macOS, Gitoodo updates itself: when there is a new version, the app downloads it, checks its SHA-256, Developer ID signature and notarization like the install line, and restarts as soon as the window is closed. A notice explains this on the first start; switch it off at any time under Settings → About Gitoodo (“Update automatically”), where “Update now” is as well. A package whose checksum or signature does not match is discarded and nothing changes. Running the install line again still updates in place. The uninstall line removes the app, the command, services, settings, caches, logs, stored tokens and the skill; see [Getting started](doc:getting-started#install).

## Where do I report a bug or ask for a feature?

Use **Give feedback** in the Help menu or under Settings → About Gitoodo; it is sent only when you press Send. Code changes go as a pull request against `dev`.
