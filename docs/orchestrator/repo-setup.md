# Repo setup plan

Builds on the [readiness checklist](readiness.md): the same recommended profile, but as a plan
that can also create the repository and add a CI gate. Core in `crates/core/src/repo_setup.rs`,
app flow under Settings → Set up project (see [In the app](#in-the-app)).

## Recommended profile

| Part           | Recommendation                                                                                                                                                              |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Target branch  | the repository's own (default: the forge's default branch); a new repository starts with the branch you choose, `main` by default. Gitoodo never changes the default branch |
| Merge style    | squash allowed (the default style)                                                                                                                                          |
| Branches       | deleted after merge                                                                                                                                                         |
| Protection     | base branch and, when set and different, the release branch; nobody                                                                                                         |
|                | pushes or force-pushes to the base branch past pull requests                                                                                                                |
| Required check | the gate job (`gate` by default) must pass before merging, required                                                                                                         |
|                | only together with a workflow that reports it                                                                                                                               |
| Labels         | the label catalogue of the profile, matched case-insensitively                                                                                                              |
| CI gate        | workflow from a bundled template (on by default), only where the forge                                                                                                      |
|                | has CI and a runner can take it                                                                                                                                             |
| Merge account  | a separate merge (worker) account has write access                                                                                                                          |

## Plan and apply

- `plan(forge, kind, target, profile)` reads the current state and returns only the missing
  steps, in the order that works on every forge: labels, then test guidance and CI, then the required
  check, then the protection. The workflow comes before the check that needs it, and before the
  rule, because a base branch nobody may push to refuses Gitoodo's own file write as well. The
  required check comes before the protection because Gitea and GitHub create the rule together
  with the check. A repository that does not exist is the single step `create-repo` (account or
  organisation, name, visibility, start branch).
- Settings the forge cannot do or the token may not read are listed as `skipped` with a reason
  (`unsupported`, `denied`, `no-ci`) and never become failing steps. A configured release branch
  that does not exist yet skips `protect-release` as `no-branch`; a later run protects it once it
  is there. A failed read of the release branch fails the plan like any other read.
- The target branch is resolved once per run (the setting, else the forge's default branch):
  `apply` plans and runs every step on that same branch.
- The gate check is required only where a job reports it; otherwise every merge would wait for
  it forever. When the rule requires no check yet and the workflow neither exists nor is written
  in this run, `require-gate-check` is skipped: `no-workflow` (CI off or the switch off),
  `no-runner` (no runner can take the workflow), `unverified` (the forge did not list its runners
  to the token: the workflow is written, the check stays optional). If the workflow step fails
  during `apply`, the check's result is `skipped` with `workflow-failed`. A skipped result is
  neither done nor failed (`StepResult::skipped`); the activation of a new project still follows.
- Every rule Gitoodo creates lets nobody push to the branch directly: Forgejo/Gitea
  `enable_push: false`, GitHub a required pull request (no approval) with `enforce_admins`, GitLab
  `push_access_level: 0`. Merges through the forge's API are no pushes and still go through
  (checked on Forgejo with a fast-forward-only and a squash merge). An existing rule that still lets
  someone push or force-push is closed by `lock-base` on Forgejo/Gitea (`ForbidForcePush`, then
  `ForbidDirectPush`); GitHub only rewrites a rule as a whole and GitLab only by recreating the
  protected branch, so there it is skipped as `unsupported` and the readiness item links to the
  forge.
- `apply` plans again, runs every step on its own (a failure does not stop the others) and
  returns one result per step. A second apply right after finds nothing to do.
- Merge account (`worker-access`, #380): when the orchestrator pushes and merges with a separate
  account on this forge host (the worker account, `SetupProfile::merge_login`), the plan adds the
  step unless that account can already write; for a repository that does not exist yet it always
  follows `create-repo`. The app sets `merge_login` only when the worker account differs from the
  account that sets the repository up. `apply_with` runs it through the caller's `GrantAccess`
  (the person's own token, `orchestration::prepare::OwnerGrant`): Forgejo/Gitea
  `PUT /repos/{owner}/{repo}/collaborators/{login}` with `write` (also in organisations, no team is
  changed), GitHub the same call with `push` (the invitation is accepted with the worker's token
  when it is stored, otherwise the step fails as `accept_invitation`), GitLab a project member with
  Developer, or Maintainer where only maintainers may merge into the protected default branch.
  Admin rights are checked first (`forbidden` with the missing permission); a forge refusal fails
  the step as `failed` with the forge's text. A token that may not read the permission skips the
  step as `denied`. _Apply recommended settings_ in a repository's settings runs the same plan, so
  it also fixes the readiness item `worker-push`.
- A refused step carries `missing_permission`: the scope the forge reported, otherwise the
  permission the step needs on that forge (for example Gitea `write:repository`, GitHub
  `Administration: write`, GitLab `api` scope with the Maintainer role). A base branch that takes
  no direct commit is not a missing permission: the gate workflow then comes as a pull request
  (see below).
- Forge pages: a failed step, and a step skipped as `unsupported` or `denied` (the CI workflow
  also for `no-ci` and, on Forgejo/Gitea, `no-runner`), carries the page where a person can do it
  by hand (`StepResult::settings_url`, `Skipped::url`, `repo_setup::manual_url`): the repository
  settings for merge style and branch deletion, the branch rules for the check, protection, lock
  and merge allowlist, the labels, the collaborators and the CI settings (`/settings/actions/runners`
  for a missing runner). The app rewrites their origin to the account's address and shows
  _Change on the forge_ under the step; the chat names the page in its failure text.

## Baseline CI and test guidance

New project, Adopt existing repo and project creation from chat use the same setup plan. When
a local folder is published, the setup plans again against the commit on the forge. It detects
Rust, Node.js or Python from the root manifests and picks the first supported stack in that
order. A repository with no recognized manifest can receive CI when setup runs again after
the manifest is added.

The bundled templates write `.github/workflows/ci.yml` on GitHub, `.forgejo/workflows/ci.yml`
on Forgejo, `.gitea/workflows/ci.yml` on Gitea or `.gitlab-ci.yml` on GitLab. They run a
small pre-merge gate and reserve full builds and tests for post-merge and on-demand runs.
Documentation-only changes skip builds and full tests. The selected runner must be available
before the setup requires its gate status.

Setup writes the test-strategy section of the built-in repository instructions to `AGENTS.md`
when there is no root context file. If there is a CI workflow or a root context file already,
the setup shows the relevant generated text as a suggestion. The user can consult it while
editing their file. If the generated file is already present, the same setup has no file change
to offer. Missing files on protected branches come through pull requests.

## Legacy gate workflow

The readiness fix and forges without tree access use the legacy gate workflow described below.

Templates live in `crates/core/templates/ci/` (compiled in). The placeholders `{{check}}`,
`{{branch}}` and `{{runner}}` are filled from the profile. Paths: Gitea/Forgejo
`.forgejo/workflows/gate.yml`, GitHub `.github/workflows/gate.yml`, GitLab `.gitlab-ci.yml`. The
step is skipped when CI is switched off in the repository, when the forge has no file access, and
when the file exists.

Every template runs the same shell step (`crates/core/templates/ci/checks.sh`, put in at the
placeholder `{{checks}}`), POSIX `sh`, so it runs on any runner or image with a shell:

- `.gitoodo/gate.sh` in the repository runs alone when it exists; its exit code is the check's.
  This is where a project puts its own checks.
- Otherwise the step finds the projects by their files at the root and runs their usual commands,
  all of them in a repository with several: Node.js (`package.json`; pnpm, yarn, bun or npm by
  the lockfile, `ci`/frozen install, then the scripts `lint`, `typecheck`, `test` and `build` it
  declares, npm's placeholder test excluded), Rust (`cargo test --workspace`, `--locked` with a
  lockfile), Go (`go vet` and `go test`), Python (uv or poetry by the lockfile, otherwise a venv
  with the requirements and the package; `pytest` when installed, otherwise `unittest`), Maven,
  Gradle (their wrappers first), .NET, Ruby (`bundle exec rake` with a Rakefile), PHP (`composer
test` when declared), and as the last resort a `Makefile` with a `check` or `test` target.
- A tool the runner lacks fails the check on purpose, so no change merges unchecked. The log
  names the tool and the project, and the ways out: a runner or image that has it (the
  forge-specific `GATE_FIX` text: Forgejo/Gitea change `runs-on` or register a runner, GitHub add
  the setup step, GitLab set `image`), installing it in a step before, or `.gitoodo/gate.sh`. On
  GitHub and Forgejo it is also an error annotation.
- A repository with nothing the step knows passes with a warning that nothing was checked.

The GitHub workflow reads the repository only (`permissions: contents: read`), does not keep the
checkout's credentials and cancels a run superseded by a new push; every job stops after 30
minutes.

A base branch that takes no direct commit (protected, and its rule does not let every writer
push: Forgejo/Gitea `enable_push` off or an allowlist, GitHub and GitLab rules that do not say)
refuses the file, Gitoodo's own write included. The plan marks the step `via_pull`, and `apply`
writes the workflow as one commit on a new branch `gitoodo/gate-workflow-<unix seconds>` from the
base's head and opens a pull request into the base (`StepResult::pull` with number and link). A
commit the forge refuses although the plan saw no lock (a rule the token could not read, a GitHub
ruleset) takes the same way. The gate check is then not required in the same run
(`workflow-pull`): until the pull request is merged nothing on the base reports it, and requiring
it would hold every other pull request. While that pull request is open, the plan skips the step
as `pull-open` with its link and opens no second one; once it is merged, a new run finds the file
and requires the check. Only when the pull request cannot be opened either does the step fail,
with the permission it needs. The readiness fix of `reporting-checks` keeps its own way on
Forgejo/Gitea (it lets the token's account push for that one write and closes the rule again).

On Forgejo/Gitea the job must name a label a runner of the instance carries, or it never starts
and its check never reports. `repo_setup::gate_runner` reads the runners the token may list
(`ForgeAdapter::ci_runners`): the repository's, the owner's (organisation, or the token's own
account) and the instance's (site admins only). It picks the label like this:

- A configured label (`dispatch.ci_runner_label` in `orchestration.json`, for instances that
  list their runners only to site admins) is used when an online runner carries it.
- Otherwise the best online Linux label: `ubuntu-latest`, then `gate` labels, then `ubuntu*`,
  then `linux`/`debian`/`docker`, then any other. Windows and macOS labels are never picked.
- When no online runner is listed and the list was complete, there is no runner (`no-runner`):
  no workflow is written, and the check is not required.
- When a scope could not be read, the configured label, or else `ubuntu-latest`, is written
  unverified. The check then is required only with a configured label.

The Forgejo/Gitea job fetches the pull request's head commit with plain `git` and the job token
(`git fetch` from `github.server_url`). It downloads no action: runners without access to the
action's home failed on `actions/checkout@v4`, while the fetch worked on every runner of the dev
instance. GitHub and GitLab use their hosted runners and keep their usual templates.

A test machine can run this gate as the repository's or owner's own runner: it registers with
the label `gitoodo-gate`, which the pick above takes. Setting it up is an explicit choice per
machine with a full preview; see `satellites.md`, "Test machine as CI runner".

## In the app

Settings → _Set up project_ (#399) offers two modes on one page:

- **New project**: account (when more than one is connected), owner (login, organisation or
  group, nested groups as `team/sub`), name and visibility. Owner and name are checked in the app
  with the same rule as the core before any forge call. The plan shows `create-repo` and, below
  it, the steps that follow once the repository exists. If the name is already taken, the plan
  says so and lists only what differs from the profile.
- **Adopt existing repo**: a repository the account can see; the plan lists only the items that
  differ from the profile, plus the skipped ones with their reason.

The _CI gate workflow_ switch is on by default and offers the bundled workflow for the detected
stack. Its hint gives the reason when the plan skips it. Any input change discards the shown plan.
_Confirm and set up_ is the only confirmation; the result lists every executed step as done or
failed with the error category and, for a refused step, the exact missing permission. _Run again_
plans and applies once more and is always safe because `apply` is idempotent; after a run the
readiness checklist of the repository can be opened in place.

Tauri commands: `repo_setup_plan(account, repo, create, ci)` and
`repo_setup_apply(account, repo, create, ci)`; `create` is `{ private, folder?, allow_secrets?,
activate? }` for a new repository and `null` to adopt. Tokens stay in the keychain; the frontend
only receives step kinds, details, error categories and permission names.

## New project with a local folder (#1653)

The sidebar's **New project** (below its heading) opens the page in _New project_ mode; _Back_
returns to where it was opened, and the result opens the repository's settings. The page adds:

- **Local folder**: _New folder_ (the default; the path is suggested as
  `<clone folder>/<owner>/<name>`, `project_folder_suggest`), _Existing folder_ (typed or picked
  with the folder dialog) or _No folder_.
- **Turn on in Gitoodo** (on by default) and **Start the autopilot right away** (off by default):
  the repository is adopted `paused` (or `active`) with backlog _ask_, and the folder becomes its
  working copy (`local_path`), as "Use repository" and "Local copy" do in its settings.

_Show plan_ first checks the folder (`project_folder_check(account, repo, path)` →
`FolderCheck`, `crates/core/src/project_folder.rs`; reads only):

| `kind`    | Meaning                                                                                                                                                                     |
| --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `clone`   | missing or empty: the repository is created with a first commit and cloned into the folder                                                                                  |
| `publish` | files: the repository is created empty and the folder's state becomes its first push                                                                                        |
| `refused` | `not_folder`, `inside_repo` (below another repository's top), `foreign` (a clone of another repository, its address without credentials) or `no_files` (everything ignored) |

`publish` names what happens: `init` (no repository yet, `git init` on the base branch), `commit`
(a first commit is made from the files, honouring `.gitignore`), `files`, `gitignore`, `secrets`
(secret-looking names such as `.env` or private keys), `large` (50 MiB or more), `uncommitted`
(changes that stay local) and `branch` (an existing repository's branch, pushed as the base
branch; its history is kept). A refused folder stops before the forge is asked; secret-looking
files keep _Confirm and set up_ disabled until the person ticks the confirmation (sent as
`allow_secrets`).

Order of a run (`apply_with` in `repo_setup.rs`, with a `LocalStep`): `create-repo`, then for
`publish` the step `local-copy` right away (the profile's protection must not refuse the first
push), then the profile steps, then for `clone` the step `local-copy`, and last `activate`
(only when every step before succeeded). A failed push stops before the profile steps; _Run again_
finds the repository and pushes again. When a rejected push's commit already belongs to the
target branch's history, setup continues and updates the local tracking ref. A divergent branch
still yields `push_rejected`. The first commit uses the
person's git identity, otherwise the account's login at the forge's no-reply address; hooks and
signing are skipped for it. The token reaches git only through the askpass helper and is never
written to `.git/config`. Error categories of the local steps: `folder_secrets`, `push_rejected`,
`git_failed`, `clone_failed`, `clone_exists`, `store`; each result may carry git's `message`.

On GitHub, a repository created with a first commit starts on the forge's default branch; it is
renamed to the profile's base branch right away. The orchestrator chat creates repositories
through the same path (`create_repo`, see [chat.md](chat.md)).

## Limits

- GitHub cannot create a missing base branch through the settings API; such a step fails with
  the forge's reason.
- On GitLab the required check is the project-wide "pipelines must succeed" switch.
- Nothing depends on a particular server, account, path or script.
