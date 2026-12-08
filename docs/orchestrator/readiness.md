# Repo readiness

Gitoodo can check whether a repository's forge settings suit the dispatcher and change them
one item at a time. The check only reads; a change happens only when you ask for it, one item
per call, and repeating it is harmless. Nothing here depends on a particular host, account or
folder layout: the profile is built from your own configuration (base branch and merge style
from the dispatcher settings, the label catalogue from the label mapping).
To create a repository and apply the whole profile as one plan, see [repo-setup.md](repo-setup.md).

## States

Every item is one of:

- **fits**: the setting matches the profile.
- **needs change**: it does not; the reason says why. A fix is offered when Gitoodo has an API
  call for it on this forge and the token may use it.
- **unreadable**: the forge cannot report it, or the token may not read it. This is never an
  error and never blocks the other items. Without a configured target branch, a token that may
  not read the repository's settings leaves the target branch unreadable, not missing.

While the target branch does not exist, no item about its rule (protection, required checks,
merge account, reporting checks, push, review and approval checks) offers a fix: there is no
branch to change; the target branch item names the missing one.

## Recommended profile

| Item                          | Recommended                                                                                                                                                                                                                                                                  | Fix                                                                                                                |
| ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| Token permissions             | The token has admin rights on the repo (needed for every fix except labels).                                                                                                                                                                                                 | No. Use a token with admin rights.                                                                                 |
| Target branch                 | The repository's target branch exists on the forge. Not fixable by Gitoodo: it never changes the default branch.                                                                                                                                                             | Forgejo/Gitea, GitHub, GitLab                                                                                      |
| Merge styles                  | The configured merge style is allowed. Squash is the recommended default; fast-forward-only is supported where the forge has it. When the configured style is off, the item shows the style Gitoodo would use instead (fallback order: squash, fast-forward, merge, rebase). | Forgejo/Gitea; GitHub (not fast-forward); not GitLab                                                               |
| Delete branch after merge     | On.                                                                                                                                                                                                                                                                          | Forgejo/Gitea, GitHub, GitLab                                                                                      |
| Protection of the base branch | A protection rule exists. The fix creates a minimal rule that forbids force-push and deletion and keeps an existing rule untouched.                                                                                                                                          | Forgejo/Gitea, GitHub, GitLab                                                                                      |
| Required status checks        | The base branch requires checks to pass.                                                                                                                                                                                                                                     | No: the check names belong to your CI, and a wildcard would block merges in repos without CI. Set it in the forge. |
| Label catalogue               | Every label of the Gitoodo catalogue exists (names compare case-insensitively).                                                                                                                                                                                              | All forges; needs no admin right                                                                                   |

The setup check (#942) adds four items about the rule of the base branch, measured against the
merge account (the worker account, else the repository's own account). Each appears only when
Gitoodo could read it, and never on GitLab; see
[Branch rules that work with the autopilot](branch-rules.md#the-setup-check).

| Item (`id`)                                 | Recommended                                                                                                                                                       | Fix                                                             |
| ------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| Merge account (`merge-account`)             | The merge account is on the rule's merge list, or the rule has none.                                                                                              | Forgejo/Gitea, GitHub ("Allow the merge account"); admin needed |
| Push rights (`worker-push`)                 | The merge account has write access or more.                                                                                                                       | Through _Apply recommended settings_ (step `worker-access`)     |
| Required checks report (`reporting-checks`) | Every required check reported on the newest open pull request whose checks all finished, or else on the base branch's newest commit or another open pull request. | Forgejo/Gitea, GitHub; admin needed (see below)                 |
| Approvals (`approvals`)                     | No required approvals; otherwise the autopilot waits for a person on every pull request.                                                                          | No                                                              |

The fix of `reporting-checks` never leaves a merge waiting. When the only check that never reports
is the gate check (`gate / gate (pull_request)` on Forgejo/Gitea, `gate` elsewhere), it writes the
gate workflow, as the [repo setup](repo-setup.md#ci-gate-workflow) does: only where CI is on, the
file is missing and a runner can take it. A Forgejo/Gitea base branch nobody may push to refuses
the file, so the token's own account may push for that one write, and the rule is closed again
right after, whether or not the write succeeded. Otherwise, or when the workflow cannot be written,
the checks that never report leave the base branch's rule (Forgejo/Gitea keep the other named
checks; GitHub removes just those contexts). GitLab has no named required checks: a link.

Three recommendations against unchecked merges (#2387) follow. Each appears only where it
applies, what the token may not read is left out, and none of them ever holds a worker or a merge:
they are advice for the forge rule, read again on every check (so a changed review mode or
approval policy shows on the next read).

| Item (`id`)                                             | Appears when                                                                                              | Recommended                                                                                                                                  | Fix                                                                                                                                                                                                                                       |
| ------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Direct pushes to the base branch (`base-push`)          | The base branch has a rule and the forge reports who may push or force-push (all three forges).           | Nobody force-pushes, and nobody pushes directly past pull requests. The reason names the accounts, teams or roles allowed, else all writers. | Forgejo/Gitea: one click forbids force-push and direct pushes in the existing rule (nothing else changes; merges through the API still go through). GitLab forbids force-push; GitHub only rewrites a rule as a whole: there it links.    |
| Review as a required check (`review-check`)             | The repository's review is set to "must pass" (`pr_review.mode = require`).                               | `gitoodo/review` is among the required checks (a Forgejo/Gitea glob such as `gitoodo/*` counts).                                             | Forgejo/Gitea and GitHub add it and keep every check already required (GitHub only to a rule that has status checks, or by creating a rule where there is none). GitLab has no named required checks: the item is unreadable with a link. |
| Approval policy as a required check (`approvals-check`) | `.gitoodo/approvals.yml` on the default branch says `mode: enforce` (a broken file by the mode it names). | `gitoodo/approvals` is among the required checks.                                                                                            | As for `review-check`.                                                                                                                                                                                                                    |

Gitoodo waits for its own checks either way; the required check makes the forge hold a merge by
hand too.

Whether a pull without required checks may merge is a separate dispatcher decision
(`dispatcher.md`); this checklist only reports the repository setting.

## Forge differences

- GitLab reports "pipelines must succeed" as a project setting and the admin right as the
  Maintainer access level or higher.
- GitHub has no fast-forward-only merge style.
- An unprotected branch is a normal answer (`needs change`), not an error.

## In the app

The app exposes two commands: `repo_readiness(account, repo)` returns the checklist and
`repo_readiness_fix(account, repo, item)` applies one fix and returns the checklist read again.
Tokens stay in the system keychain; nothing secret reaches the frontend.

### Checklist view

- **Where:** Settings → Repos, the help icon at the end of each repo row (`settings-repos-<account>-<repo>-readiness`),
  and the link "Check this repo's forge settings" in the activation preview of a repo that is about to become
  active (#304, `...-preview-readiness`). One checklist is open on the page at a time; it unfolds below the row.
- **Per item:** a mark (check = fits, amber dot = needs change, hollow dot = cannot be read with this token or
  not supported by the forge), the state in words and a plain-language reason. A merge-style mismatch names the
  style the dispatcher falls back to. Unreadable and unsupported items are never shown as errors; a summary
  counts only the items that could be judged.
- **Fix:** items the token may change (`fixable`) get a "Change" button. It opens an inline confirmation that
  says what will change; only "Change now" calls `repo_readiness_fix`, and the list shows the state read back.
- **Manual:** other items show "How to" with numbered steps and a link to the matching forge settings page,
  opened in the system browser. The URL is derived from the account's base URL and forge kind (the core returns
  no URLs). Unreadable items link to the page where the setting can be looked up.
- **Recheck** reads the whole list again, for example after changing something on the forge.
- Test IDs: `readiness-panel`, `readiness-recheck`, `readiness-close`, `readiness-item-<id>`,
  `readiness-fix-<id>`, `readiness-fix-confirm-<id>`, `readiness-fix-cancel-<id>`, `readiness-steps-<id>`,
  `readiness-open-<id>`.

### Setup check notice

After an add or a switch-on (any place: sidebar, settings, setup assistant, onboarding), the app
reads the checklist in the background. When a rule item needs a change, a notice in the corner names
each problem in one sentence; it stays until dismissed and never blocks the switch. Test IDs:
`setup-check` (with `data-repo`), `setup-check-<id>`, `setup-check-fix-<id>`, `setup-check-open-<id>`,
`setup-check-error-<id>`, `setup-check-done`, `setup-check-guide`, `setup-check-close`.
