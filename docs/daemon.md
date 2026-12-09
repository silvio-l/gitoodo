# Classifier daemon and command line

`gitoodo` is the headless side of Gitoodo: the classifier daemon that polls the forges of the configured
accounts and a command line that asks it for the queue picture. The app does not need it and
works unchanged without it.

## Commands

```text
gitoodo status [--changed] [--json] [--ack]
gitoodo service install|uninstall
gitoodo classifier
gitoodo next --worker session-1 --host win [--repo owner/repo] [--account id] [--json]
gitoodo done --worker session-1 --lease <id> [--result "PR ready"] [--json]
gitoodo usage [--refresh] [--json]
```

- `status` prints one line per open issue and pull request of the covered repos, grouped like
  the `lage` picture: repo, `issue#N` / `pr#N`, status labels, age bucket, warnings, title, and a
  summary line at the end. Issues without status labels show `[ohne Einordnung]`, `ready` issues
  the release focus holds back `outside focus (<release>)` (also in `--json`). An account the
  last poll could not read (server unreachable, token missing) adds `, 1 account not read` to the
  summary line, its errors go to stderr with a hint to check address, network and token and run
  `gitoodo doctor`, and the command exits 3: an unreachable forge never looks like an empty one.
- `--json` prints the whole reply (`picture`, `changed`, `digest`, `polled_at`, `errors`);
  `picture.summary.not_read` counts the accounts not read.
- `--changed` prints nothing (unless `--json`) and exits 0 when the waking lines changed since the
  last `--ack` or an issue lacks status labels, 1 otherwise. `--ack` stores the current state as
  seen. Typical wake check: `gitoodo status --changed && gitoodo status --ack`.
- `usage` prints the usage of each agent of the dispatcher (5-hour and weekly window, "paused
  until" at the limit); `--refresh` first has the dispatcher and every worker machine ask each
  agent again, as "Check limits now" in the app (at most once per 30 seconds, see
  `docs/orchestrator/dispatcher.md`, "Usage limits"). `--json` prints the providers.
- Exit code 2: the daemon is not reachable. 3: the last poll could not read an account or the
  configuration (`--changed` still exits 0 on a change). 64: wrong usage.
- `classifier` runs the classifier daemon in the foreground; the service runs exactly this.
  `daemon` is a deprecated alias that runs the same thing and prints a note.

## Classifier role and read model

The classifier (spec section 6) polls every repository in state `observed` (read only), `paused`
and `active`; repositories in state `off` are listed but never read. After each poll it builds a
read model in memory and serves it to the app and the CLI over the local socket:

- request `{"cmd":"read_model"}`, reply `{"reply":"read_model", ...}` with `polled_at` and per
  repository `account_id`, `full_name`, `state` and the open issues, highest score first. After a
  start the request waits up to two minutes for the first poll; `{"cmd":"read_model",
"immediate":true}` answers at once instead (`polled_at` then is `null` and `repos` empty). The app
  always asks `immediate` and gives up after 15 s as `busy`, so a long first poll never keeps its
  views loading (`read_model_now`);
- per issue: `number`, `title`, `html_url`, `labels`, computed `readiness` (`ready`, `blocked`,
  `needs-clarification`, `needs-approval`, `needs-human`, `in-progress`, `in-review`, `stalled`,
  `held`), `dependencies` (`owner/repo#n`), `cycle`, `score` and the `lease` holder if any;
- readiness uses the dependency graph (open dependencies block, cycles and self-dependencies need
  clarification, unknown dependencies fail closed), the trust decision of section 5.3 and the
  label catalog; the score is the dispatcher order of section 7.1 with the weights of the
  `score` section of the orchestration config.

Request `{"cmd":"poll"}` (reply `{"reply":"poll_scheduled"}`) ends the wait between two polls;
the app sends it after the user unlocked or granted a keychain token, so an account that waited
for approval is read again at once. Each poll writes its errors to the activity file right before
its `poll` record; rule notes such as "… more questions pending" go to the record's `notes`, never
to `labels_set`.

The types and the client (`ping`, `read_model`, `poll_now`, `request_at`) live in
`gitoodo_core::service_rpc`.
The classifier idles at a few MB; an integration test keeps it under 30 MB RSS without accounts.

## Queue writer and leases

The daemon is the only Gitoodo process that writes status labels. `next`, `done` and label
maintenance share one asynchronous lock, including their fresh forge reads. Run **one writer
daemon per repository**; a second host must use that daemon, not start another writer for the
same repository. An OS-held `daemon.lock` in the configuration folder prevents simultaneous
writers for the same configuration, even during startup; the OS releases it after a crash.

Exactly one classifier runs per configuration (#593, #600):

- While no service is registered, the app starts `gitoodo classifier` itself with its process id
  in `GITOODO_PARENT_PID`. That classifier (and a dispatcher the app starts) stops within two
  seconds once the app is gone (quit, crash, update), so the app leaves no orphan. On Unix the
  child notices that it was re-parented; on Windows, which re-parents nothing, it holds a handle
  on the app's process from its start and checks whether that process has ended (#1331).
- Once the classifier service is registered, the app starts only the service, and a classifier
  the app started stops by itself and hands over.
- The service definitions set `GITOODO_SERVICE=1`. A classifier service whose lock is still held
  waits for it instead of exiting, so launchd or systemd do not restart it in a loop; it logs
  `took over the classifier lock` when it does.
- Windows: the parent watch is Unix-only for now; the app's exit stops its children there.
  Worker identities live inside the local OS-user trust boundary; the dispatcher
  ([`orchestrator/dispatcher.md`](orchestrator/dispatcher.md)) is the only component that starts workers.

Enable repositories explicitly in `<config>/orchestration.json` (Gitoodo's own configuration):

```json
{
  "repos": [
    {
      "account_id": "nas",
      "full_name": "owner/repo",
      "human": "maintainer-login",
      "releases": true
    }
  ],
  "lease_seconds": 14400,
  "profile": {
    "names": {},
    "extra_labels": []
  }
}
```

Missing configuration keeps the daemon read-only. Invalid configuration blocks mutations.
Accounts must exist in `settings.json`; disabled repositories cannot be assigned. Maintenance
runs during polling for enabled repositories, including those outside the dashboard view.
`next --repo` selects an enabled, non-disabled repository. The daemon never edits the config; the
only service that does is the dispatcher, which at its start only tidies former start-mode fields
and keeps `halted` as it was. While `halted` is set, `next` returns no assignment and the
maintenance pass writes nothing ([`orchestrator/dispatcher.md`](orchestrator/dispatcher.md),
"Emergency stop").

`next` and `done` are the lease commands the dispatcher works the queue with. From the command
line (`gitoodo next`, `gitoodo done`) they never compete with it (#953):

- in an automation session (`GITOODO_ISSUE` is `automation:<id>`) both are refused with the code
  `automation_session`: an automation reports, it does not take or finish issues;
- for a repository whose autopilot is on (state `active`), `next` is refused with the code
  `autopilot_on` and names the repositories: the autopilot works that queue. `done` from the command
  line does not finish a lease in such a repository either (same code).

The dispatcher's own requests are not affected; the command line marks its requests with
`"cli": true`.

`next` returns JSON with an `assignment` (or `null` when no work is eligible). An assignment
contains the full issue and its lease: id, worker, host, account, repository, issue number,
expiry and completion flag. Candidates must be open, carry only `ready` (legacy `status:bereit`), have no
`needs-human` (the legacy name `an:mensch` is not recognised), `stalled` or `extern`, and either have no host restriction or a
matching `host:` label. For `--host local` a `host:` label matches this machine's name
(`orchestration.json` › `local_host.name`, default the sanitised short host name), any of its
`local_host.aliases` and `local`, without case — the same matcher as the dispatcher
(`docs/orchestrator/spec.md`, 7.1 item 3). Satellites match only their own configured name. A
`host:` value that names no configured machine but a platform (`mac`, `win`, `ubu`, ...; see
spec 7.1) matches any host running that system. Candidates are taken in the order the app's
queue shows (spec 7.1 item 4): the next release and boosted issues first, then by score (priority
weight, age per hour, manual boost, release bonus, with the repository's own weights when it has
them), highest first; ties go to the earlier creation
time, then the lower issue number, then the configured account/repository order. Priorities are
`priority:p0`..`p3` (legacy `prio:1..3`); an issue without one counts as `priority:p1` when it
carries a bug label (`bug`, `typ:bug`, `type:bug`, `kind/bug`, …, #1635) and as `priority:p2`
otherwise. A priority label always wins over the type.

**Changing the priority in the app.** In a repository the orchestrator works on, every queued
issue, every open issue of "Issues and pull requests" and an open issue's detail offer "Raise
priority" and "Lower priority" (two arrows that show on hover or focus; in the detail always),
and on a focused row `+` and `-`. A step swaps the priority label on the forge for the next one
(the profile's name, created on the forge when missing; every other priority label goes, legacy
ones included); an issue without a label starts where the dispatcher puts it (`priority:p2`, a
bug `priority:p1`) and moves from there. At
`priority:p0` raising is off and says "Highest priority", at `priority:p3` lowering. The write
runs in the core (`set_issue_priority`, `labels::set_priority`) on every forge, reads the issue's
labels fresh first and never touches other labels. The queue re-sorts at once with the new score
(the repository's own weights) and goes back when the forge refuses, with the reason in a short
note; afterwards the app asks the classifier to read the repositories again, so the dispatcher
takes the issue in its new place from its next pick. The release view (#1707) also sets the
priority of several issues at once: `set_issues_priority` takes the step `{"to": n}` per issue,
which leaves exactly the profile's label for `priority:p<n>` (an issue that already carries only
that label is left alone), one issue after the other, so a refusal stops none of the others.

Dependencies are declared by a line of their own, in the body or in a comment a person wrote. The
line starts (after an optional list bullet `-`, `*`, `+` or `1.` and optional bold `**`) with one
of `Depends on`, `Blocked by`, `Waits for`, `Wartet auf`, `Abhängig von`, `Blockiert bis`,
`Abhängigkeit(en)`, `Depende de` or `Bloqueado por` (any case), an optional colon, and the
references, separated by commas, spaces, `and` or `und`:

```text
Wartet auf: #12, owner/other#3
- **Depends on:** #7 and #8
```

`#12`, `repo#12` and `owner/repo#12` are supported, including nested GitLab namespaces; the list
ends at the first word that is no reference. Anything else is no dependency: a mention in the
middle of a sentence, a closing reference, a status line such as `Worker fertig: PR #1382, wartet
auf gate/nas.` and every comment Gitoodo wrote itself (its machine marker, see
[`question-format.md`](question-format.md)). A referenced issue or pull request must be verifiably
closed or merged; an open, missing or inaccessible one blocks assignment. The app's queue uses the
same rule and the same lookup, so such an issue shows as blocked there, never as the queue head.
When the dispatcher passes over a ready issue for open dependencies it logs `dispatch.skip`
(`reason` `dependencies_open`, `refs` the blocking references) once per issue and change, so
`gitoodo trace owner/repo#n` explains the wait.

Assignment adds `in-progress` before removing `ready`, adds the forge account's authenticated
login to the assignees (people already assigned stay; GitHub adds atomically, Gitea/Forgejo and
GitLab write the fresh list plus the login), then writes a `gitoodo:lease v1` audit comment naming
the worker and lease. Worker ids identify sessions, not forge logins. A partial or ambiguous
failure leaves the reservation in place.

Claims are compare-and-confirm across installs (release-gate review M10): after its lease comment
the writer reads the comments again. Every active (not completed, not withdrawn, not expired)
lease comment of Gitoodo's own logins posted since the issue was read as ready (plus 10 s for
request latency) belongs to the race; the oldest comment wins. The loser posts the same lease
again with `"withdrawn": true`, removes only its own login from the assignees (and only when it
added it and the winner is another login), leaves labels alone and backs off for this round. A
withdrawn lease never holds an issue. Two installs only see each other's leases when their logins
are known writers of the forge host (the same account, or listed orchestrator accounts).

People see one calm line per lease comment in the forge's language ("Gitoodo is working on this
(attempt 2, macbook)"); the lease itself is in the comment's hidden part. `done` edits the run's
own lease comment into "finished" with the result folded away instead of adding a second one (a
forge that cannot edit gets a new comment), so an issue carries one comment per attempt (#1493).

`done` verifies the current audit from the authenticated account (the newest lease comment
whose lease was not withdrawn), changes
the status to `in-review`, removes the worker account's assignee and records the result. On an
issue that is already closed (the dispatcher closes it with the merge before it reports the run
done) it removes `in-progress`/`in-review` instead of setting `in-review` (#848). Repeating an already completed report has no further effects. Leases are reconstructed from
forge comments after a restart; they do not depend on the volatile SQLite cache.

Rejected reports return JSON `reply: "rejected"` with a stable `code` and a human-readable
`message`, exit status 1: `foreign_lease`, `expired_lease`, `stale_lease`, `status_changed`,
`invalid_worker`, `configuration_error`, `forge_unavailable` (server error, rate limit or
unreachable forge: worth retrying) or `forge_error` (any other forge refusal). Expiry is inclusive and never releases
the issue automatically. Recovery of expired or partially assigned work is done by the
dispatcher's sweeper or by an explicit human decision. A timed-out `next` may have taken
effect; inspect the issue/audit before requesting more work.

## Label template and hygiene

The default profile embeds the English label catalog (`priority:p0`..`p3`, `os:*`, `host:*`, `needs-clarification`, `blocked`, `ready`, `in-progress`, `in-review`, `stalled`, `needs-human`, `needs-issue-link`, `release:next`, `gitoodo:care`, `gitoodo:care-merge`). Legacy German or older English names (`status:bereit`, `prio:1`, `an:mensch`, `ready-for-human`) are no longer recognised (#464, #467); they only feed the activation preview, which renames them on the forge. `profile.names` keys are canonical catalog names. `profile.names` maps
canonical names to your own names, for example `{"ready":"Ready", "host:win":"Windows"}`.
All rules use those mappings, including classification, host filtering, status transitions and
milestone allocation. Extra catalog labels use `name`, six-digit hex `color`, and `description`.
Names must be unique; descriptions are limited to 100 characters for portability. Config is
reloaded on every poll and work request. The API contracts follow the
[GitHub label schema](https://docs.github.com/en/rest/issues/labels),
[GitLab label ownership/filtering](https://docs.gitlab.com/api/labels/), and
[GitLab milestone states](https://docs.gitlab.com/api/milestones/).

Enabling a repository transfers its label catalog to Gitoodo: missing labels are created,
colors/descriptions corrected. Labels outside the
catalog are never deleted automatically.
Stop the former `label-sync` job for these repositories so there is only one writer.

The daemon performs the label and milestone rules of `label-sync`:

- No classification labels (`typ:*`, `schwere:*`, `release:muss`/`später`, `einordnung:fehlt`, `status:neu`)
  are set or read any more (#567); existing ones are left alone.
- Keep the most advanced status (review, in progress, blocked, ready; none = waits for the intake). An
  umbrella issue (legacy `prd`) carries a status like any issue: `blocked` while a child is open. Closed issues lose status and human-question labels.
- Assign pending human questions, detect an answer in the last human-authored comment, set
  no label is set (the last comment is the answer), and release the human assignee. Active worker assignments are preserved.
- Lift blockades when all named dependencies are closed. An unexplained blockade returns to
  ready, or new when classification is missing. `needs-human` and `extern` remain blocked.
- Allocation goes to one open milestone: with several open, the earliest due date wins, else the
  lowest version in the title (numeric), else the oldest. A tie on due date and version skips the
  allocation with a logged reason; the multiple-milestones finding is reported either way.
  Allocate `release:next` items; which other issues join a release (follow-ups of items in a
  release, urgent issues, own rules) is decided by the repository's assignment rules
  (`docs/orchestrator/release.md`, "Assignment rules"). Existing open milestone assignments stay.
- Remove closed milestones from open issues with an audit comment, returning them to backlog.
- With no open milestone, create one release-planning issue; keep the old `label-sync` marker
  and honor its 28-day snooze after closing. `releases: false` disables this planning rule.

Only explicitly enabled repositories are maintained. The former Forgejo-admin notification
cleanup and impersonated unsubscribe operations are not label/milestone rules and are not
performed; Gitoodo does not need an administrator token.

## Shared configuration

App and CLI use the same folder (`gitoodo_core::paths::config_dir`) and the same `settings.json`:
accounts, poll interval, disabled repos and the first "agent dashboard" view (its accounts and
repos; without one, every repo of every account). The daemon reads the settings again before
every poll, so changes in the app apply without a restart.
The poll interval is valid from 30 to 900 seconds; a stored value outside that range (only
possible by editing `settings.json` by hand) is clamped silently to the nearest bound, and the app
shows the effective value.

|         | Config                                         | State and socket                                                                |
| ------- | ---------------------------------------------- | ------------------------------------------------------------------------------- |
| Linux   | `$XDG_CONFIG_HOME/de.gitoodo.app`              | `$XDG_STATE_HOME/de.gitoodo.app`, socket `$XDG_RUNTIME_DIR/gitoodo/daemon.sock` |
| macOS   | `~/Library/Application Support/de.gitoodo.app` | `~/Library/Application Support/de.gitoodo.app/state`, socket in it              |
| Windows | `%APPDATA%\de.gitoodo.app`                     | `%LOCALAPPDATA%\de.gitoodo.app`, pipe `\\.\pipe\gitoodo-<user>`                 |

`GITOODO_CONFIG_DIR` and `GITOODO_STATE_DIR` override both folders (tests, several setups on one
machine). A Unix socket path must stay below 104 bytes: on macOS the longest one, an own
session's `state/own-sessions/w-<12 hex>.sock`, fits for account names up to 14 characters.

The state folder holds what running work needs: the SQLite file, leases, remote runs and the
records and sockets of running sessions. On macOS it lay in `~/Library/Caches/de.gitoodo.app`
until #2572; users, cleaning tools and macOS itself empty that folder at any time, and running
sessions and leases went with it. Every process moves the old folder once before it first uses
the state (`crates/core/src/state_migration.rs`): a rename, or entry by entry where the new folder
exists already (an entry the new folder has wins). Records of sessions and dispatcher runs that
name their socket below the old folder are pointed at the same socket in the new one (through a
link in `~/.gitoodo-sock` where the new path is too long for a socket), so hosts that were running
stay reachable when the caches are emptied again. The old path stays as a symbolic link to the new
folder for processes of the previous version that still run. The store build does the same inside
its sandbox container.

## Tokens

Gitoodo writes a token to a file only on a machine without a system keyring (headless Linux), and
then only as the systemd credential of the services (see "Headless setup" below). The daemon asks
these sources in order, per account:

1. systemd credential `gitoodo-token-<id>` in `$CREDENTIALS_DIRECTORY` (read-only, set by the
   service manager through `LoadCredential=` or `SetCredentialEncrypted=`),
2. environment variable `GITOODO_TOKEN_<ID>` of the service environment (no systemd, or a
   different supervisor),
3. the credential file `gitoodo account add` kept in `<state>/credentials/gitoodo-token-<id>`
   (what the services load; this is how a terminal on the same machine reads it),
4. a token kept in memory (set while no system store is usable; lost on restart),
5. the system keyring the app uses (macOS Keychain, Windows Credential Manager, Secret Service).

Names derive from the account id: the credential is `gitoodo-token-` plus the id in lower case,
the variable `GITOODO_TOKEN_` plus the id in upper case; every character other than a letter or
digit becomes `-` (credential) or `_` (variable). Account `gitea-nas.1` reads credential
`gitoodo-token-gitea-nas-1` or variable `GITOODO_TOKEN_GITEA_NAS_1`. Surrounding whitespace in the
value is ignored.

On Linux the Secret Service is used only when it answers without a dialog: a locked or missing
keyring (no unlock prompt, 2 s limit, rechecked every minute) is skipped, never blocks startup,
and tokens set meanwhile stay in memory. macOS and Windows always use their keychain.

### Headless setup (#1208)

On a server without a desktop the command line sets up everything the app would, without editing
a file by hand:

```sh
gitoodo account add --forge forgejo --url https://git.example.org --token-stdin < token.txt
gitoodo account list                    # the new account's id, e.g. acc-18f…-0
gitoodo repo list <account>             # every repository with its state
gitoodo repo activate <account> owner/repo              # preview only: labels, open issues
gitoodo repo activate <account> owner/repo --backlog new
gitoodo service install all
gitoodo doctor
```

`account add` takes the token on stdin only, never as an argument (shell history, process list);
on a terminal it asks for it with hidden typing. It checks the token with the forge (its login and
missing scopes, as the app's wizard) and keeps it:

- in the system keyring when one answers without a dialog (a desktop session),
- otherwise (`--store credential`, the default on headless Linux) as a systemd credential: the
  file `<state>/credentials/gitoodo-token-<id>` (folder 0700, file 0600, readable only by you) and
  a drop-in per service, `~/.config/systemd/user/gitoodo.service.d/gitoodo-token-<id>.conf` and
  the same for `gitoodo-dispatcher.service`, with
  `LoadCredential=gitoodo-token-<id>:<that file>`. It then reloads systemd and restarts the
  services that run; installing the services later picks the drop-ins up.

`--label` names the account (default: the login), `--id` chooses its id (letters, digits, `-`,
`_`, `.`). Commands take an account by id, label or login. `gitoodo account token <account>
--token-stdin` replaces a token (it must belong to the same login; a credential stays a
credential), `gitoodo account remove <account>` removes the account with its credential, drop-ins
and keyring entry.

`repo activate` without `--backlog` writes nothing: it prints the label changes (renamed, created,
kept) and what each backlog choice does to the open issues, as the app's preview. With `--backlog
ask|ready|new` it renames and creates the labels, switches the repository on (`--paused`: labels
and comments, no workers) and asks a running classifier to poll at once. A repository that writes
already switches between active and paused without a new backlog line; `gitoodo repo pause` and
`gitoodo repo observe` switch it back.

A user unit needs systemd 250 or newer for `LoadCredential=`. An encrypted credential
(`SetCredentialEncrypted=`, output of `systemd-creds encrypt`) in a drop-in of your own works
as well. Without systemd, set the variable in the manager's memory, for example
`systemctl --user set-environment GITOODO_TOKEN_NAS=…`.

`gitoodo doctor` prints the active sources, for example
`secret backend (daemon): systemd credentials; system keyring locked, skipped` or
`memory only (no system store, tokens are lost on restart)`. It asks the running daemon, because
only its service environment holds the credentials directory; without a daemon it reports what the
calling process sees.

It then prints one line per account: whether this terminal reads the token without a keychain
prompt (`readable`, `missing` or the keychain error). A token only the services read (a systemd
credential, the service environment the classifier's last poll read it from) is no warning: the
line says the services have it. On Linux without a graphical session the lines name the command
line (`gitoodo account token <id> --token-stdin`) instead of the app. A command never shows the prompt, and on
macOS the app keeps the token in its own keychain item, so a terminal often gets
`keychain access needs approval`. The line then names the ways on: the app's System check (`/doctor`
in the chat), `gitoodo token-access --account <id> --grant` (choose "Always Allow"), or the token in
the command's environment as `GITOODO_TOKEN_<ID>`, which is read before the keychain and never
stored. `gitoodo labels migrate` answers the same error with the same hint and names its in-app
equivalent, Settings › Repos › <repo> › Migrate old labels….

## State

The daemon keeps the last snapshot per repo and the acknowledged digest in
`<state>/daemon.sqlite`. It is not a source of truth: a missing, corrupt or older file is deleted
and created empty, and the next poll fills it from the forge. Deleting it while the daemon runs is
noticed at the next poll. Only `--ack` is lost then, so the next `--changed` reports a change.

## Local access only

The CLI talks to the daemon over one JSON line each way, never over TCP:

- Unix: socket with mode 0600 in a folder with mode 0700, owned by the user.
- Windows: named pipe with the default security of the creating user, remote clients refused.

## Services

|                  | Definition                                                                                                                     | Restart            | After reboot                                                       |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------ | ------------------ | ------------------------------------------------------------------ |
| Linux            | `~/.config/systemd/user/gitoodo.service`                                                                                       | `Restart=always`   | `WantedBy=default.target` and lingering (`loginctl enable-linger`) |
| macOS 13+        | login item of the app: `Gitoodo.app/Contents/Library/LaunchAgents/de.gitoodo.app.daemon.plist`, registered with `SMAppService` | `KeepAlive`        | `RunAtLoad` at login                                               |
| macOS 11/12, dev | `~/Library/LaunchAgents/de.gitoodo.app.daemon.plist`                                                                           | `KeepAlive`        | `RunAtLoad` at login                                               |
| Windows          | scheduled task `Gitoodo\Daemon`                                                                                                | `RestartOnFailure` | logon trigger                                                      |

As a login item the service runs the program inside the app bundle (the service helper when the
build has it); an app update is a service update, and the app restarts the running services on the
new program at its next start. Login items appear under System Settings › General › Login Items;
when macOS waits for approval there, the setup and `/doctor` open that pane. Elsewhere the service
starts the binary at the path from which `service install` ran (the stable copy, #355); install
again after moving it. Older plist agents move to login items once at app start
([permissions](permissions.md), "Login items"). The service writes `classifier.jsonl` in the log
folder ([logging](logging.md)); stderr goes to the journal (`journalctl --user -u gitoodo`), on
macOS to `classifier.stderr.log` there. `gitoodo doctor` prints how each service is registered.

### Quitting the app and the services (#737)

"Quit" in the tray or the app menu (Cmd+Q) asks while a service runs or is about to be restarted:
quit the app and keep the services working, quit everything, or cancel. "Don't ask again" stores
the answer as `quit_services` (`ask`, `keep_running`, `stop_all`), changeable under Settings ›
General › When quitting. Signing out or shutting down never asks. The decision and the service
control live in `crates/core/src/service_control.rs`.

"Stop services too" stops each service for real, so neither the restart rule nor the next sign-in
brings it back, and checks afterwards that it no longer runs:

| Platform | Stop until the next app start                         | Back at the next app start                                                                              |
| -------- | ----------------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| macOS    | `launchctl disable gui/<uid>/<label>`, then `bootout` | `enable`, `bootstrap gui/<uid> <plist>`, `kickstart`; a login item: `enable`, `SMAppService.register()` |
| Linux    | `systemctl --user disable --now <unit>`               | `systemctl --user enable --now <unit>`                                                                  |
| Windows  | `schtasks /Change /TN <task> /DISABLE`, then `/End`   | `/Change … /ENABLE`, then `/Run`                                                                        |

At start the app brings stopped services back in orchestrator mode
(`service_control::services_wanted`) and never stops a running one. Whether the orchestrator
dispatches is its on/off switch, `paused` in the control state (#735): the dispatcher reads it
before every round, so with the switch off the services keep running, answer the status and
dispatch and notify nothing. The quit dialog and the status window read that through the one
run-state rule (`runStateOf`), the tray through `human_control::is_paused`: "Services running in
the background" (or "Services running, orchestrator off") with "Stop services", and the status
window lists each service as running, restarting, stopped or off until the next start. Store
builds have no services and quit without asking.

## Open points

- macOS and Windows services are implemented but not yet proven on a device.
- Windows runs a per-user scheduled task, not a service of the service control manager (that
  would run without the user's keychain); the pipe uses the default DACL, not a dedicated one.
- The sandboxed Mac App Store build keeps its config in the container; a CLI outside it needs
  `GITOODO_CONFIG_DIR` pointing there.
- PR labels are not part of the forge's pull status yet, so PR lines show checks and merge state
  only. The `lage` sections on hosts and workers are not part of the picture.

## Repository states and trust

`RepoState` per repository: `off` (not polled), `observed` (read only: no labels, comments or
other forge writes), `paused` (writes, no dispatch) and `active` (writes and dispatch). A repo
listed in `orchestration.json` without `state` is `active` (the behaviour before the field
existed), an unlisted repo is `observed`, and `settings.json` `disabled_repos` means `off`.

`orchestration::trust::decide` implements the trust rule (spec 5.3) as a pure function: maintainers
(admin/maintain/write), the own worker account and `trusted_authors` are trusted; a reopen by a trusted actor
is an approval, a reopen by anyone else asks again; untrusted pull requests never auto-merge.
The classifier applies it when it computes readiness. `orchestration::activation::activation_preview`
lists which existing labels are mapped, which catalog labels would be created and which stay untouched.
Nothing is deleted automatically. `label_cleanup` lets the user delete leftover labels (no catalog
entry) from the preview, one or all at once: `access` checks the right to manage labels (the role in
the repo and the token's missing scopes), `usage` counts the issues and pull requests per label
for the confirmation, and `delete` makes one forge call per label after re-reading the repo's labels,
refuses catalog names and reports an error per label while the others continue (Forgejo/Gitea,
GitHub, GitLab).
