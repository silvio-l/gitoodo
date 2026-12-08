<!-- description: Coding agents take your ready GitHub issues, open a pull request for each and merge it after the required checks. On GitLab with merge requests. -->

# Let coding agents work through your GitHub issues

With Gitoodo, a ready GitHub issue becomes a merged pull request without you starting a session: a worker takes the issue, opens a pull request, and the dispatcher merges it once the checks your repository requires have passed. This page shows each step of the way and what you set up once. GitLab works the same way with merge requests.

## What you need

- A GitHub account and a token. The token assistant opens GitHub's classic token page with the permissions preselected and explains each one; a fine-grained token works too, with the permissions set by hand. The list is in [Forge tokens](dev:forge-tokens).
- An agent CLI you already use and are signed in to: Claude Code, Codex or Gemini CLI. Workers run under your subscription; Gitoodo needs no API key.
- Gitoodo in orchestrator mode; [Getting started](doc:getting-started) walks you through the setup.

## From issue to merge

1. **The issue becomes ready.** An issue from someone you trust (you, people with write access, members of the owning organisation, your trusted authors) is ready once its description is complete, or as soon as it carries the `ready` label. Issues from anyone else get an approval question first and never start a worker on their own.
2. **A worker starts.** For each ready issue the dispatcher starts a worker in its own worktree and branch, such as `gitoodo/42-login-fix`. You see it as a session under the repository in the sidebar and can take over at any time.
3. **The agent asks if a decision is missing.** It writes the question into the issue; Gitoodo shows it under **Asked of me** as an answer card with the recommendation preselected. Your answer goes back as a short comment, and the worker carries on. See [Questions](doc:questions).
4. **A pull request opens.** The worker pushes its branch and opens a pull request with `Closes #42`. It holds no token of its own: Gitoodo pushes for it with the connected account. The issue moves to `in-review`.
5. **The checks decide.** Gitoodo reads the required checks from the branch protection and the rulesets of the base branch. If a check fails, the pull request goes back to its worker with the failure; if the branch is behind, Gitoodo updates it.
6. **The merge.** Gitoodo merges in the style your repository allows (squash by default), exactly the commit that was checked, closes the issue and removes the worktree.

## Set up once

- **Required checks.** Without any check, Gitoodo waits three minutes for one to appear and then merges. Add a CI workflow and require it in your branch protection or ruleset. [Safe auto-merge](doc:safe-auto-merge) lists everything that has to be true before a merge.
- **Merge account.** If your rule restricts who may push, the merge account must be on that list. **Allow the merge account** adds a user; a team you change on GitHub. Details in [Branch rules](dev:branch-rules).
- **Merge style.** Set the default under Settings → Dispatcher and a repository's own style in its settings under **Merging**; see [Merge and release](doc:merge-and-release).

## GitLab: issues and merge requests

On GitLab, workers open merge requests. With "Pipelines must succeed", the head pipeline decides; on projects with fast-forward or semi-linear merges, GitLab rebases the branch itself. The merge account needs **Allowed to merge** on the protected base branch. Gitoodo does not read GitLab's branch rules yet: if a merge is refused, a card links to the setting.

## Get started

[Download Gitoodo](site:#download) and follow [Getting started](doc:getting-started) from the installation to the first merged pull request.
