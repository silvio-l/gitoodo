<!-- description: Coming from another app for coding agents? What changes when your issues become the queue, what stays as it is, and your first steps with Gitoodo. -->

# Coming from another coding agent app

If you already run coding agents in parallel with another app, Gitoodo changes one thing above all: you no longer start each session yourself. Your issues are the queue, and Gitoodo starts a worker as soon as one is ready. This page shows what changes, what stays as it is, and how to try it with one repository.

## What changes

- **Issues instead of sessions you start.** You write issues on your forge or in Gitoodo, or describe a plan in the chat and let Gitoodo draft the issues. Each ready issue gets its own worker, worktree and branch.
- **Questions come to you.** A worker that needs a decision asks in its issue. You answer on a card under **Asked of me**, instead of watching terminals for a prompt.
- **The pull request is the result.** Each worker ends with a pull request, and Gitoodo merges it after the checks your repository requires, in the style your repository allows.
- **The state lives on the forge.** Labels, comments and pull requests record what happened. Gitoodo rebuilds its view from them; if you stop using it, the work and its history stay on the forge.

## What stays as it is

- **Your agent CLI and its sign-in.** Workers run Claude Code, Codex or Gemini CLI as installed on your computer, signed in with your account and on your subscription. Gitoodo needs no API key. Permission and sandbox settings for workers apply per session and are not written into the agent's own configuration.
- **Your checkouts.** In a copy of yours, Gitoodo only fetches and adds its own `gitoodo/…` branches and worktrees in a folder of its own. It never checks out, resets or cleans your working tree, and never touches your branches, stashes or the worktrees other tools made.
- **Your forge and your rules.** Branch protection, required checks and reviews stay in charge; Gitoodo waits for them.
- **You can still step in.** Every worker is a session you can open, take over, send an instruction to, pause or cancel.

## First steps

1. [Download Gitoodo](site:#download), install it and choose **Orchestrator** in the introduction.
2. Connect your forge and switch on a single repository. For open issues, choose to handle only new ones, so nothing old starts by itself.
3. Let the setup check your branch rules and install the background services. Make sure the repository has a CI job; see [Safe auto-merge](doc:safe-auto-merge).
4. Create a small test task with **New task** in the repository's view, or give an existing issue the `ready` label.
5. Watch the worker as a session under the repository, answer its questions under **Asked of me**, and look at the pull request it opens.

Once that works, switch on more repositories and raise the number of workers; see [Run several coding agents in parallel](doc:parallel-coding-agents).

## Get started

[Getting started](doc:getting-started) covers the installation and the introduction in detail.
