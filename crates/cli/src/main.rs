//! `gitoodo`: classifier daemon and command line for Gitoodo.
//!
//! ```text
//! gitoodo classifier                      run the classifier daemon in the foreground
//! gitoodo status [--changed] [--json] [--ack]
//! gitoodo service install|uninstall|start|stop [classifier|dispatcher|all]
//! gitoodo --version
//! ```

mod account_cmd;
mod acp_run;
mod agent_updates;
mod ask_cmd;
mod attach_cmd;
mod autoclean_cmd;
mod classifier;
mod clean_cmd;
mod context_cmd;
mod control;
mod dispatcher;
mod fleet;
mod freeze;
mod git_credential;
mod host_cmd;
mod host_runner_cmd;
mod inputs_fetch;
#[cfg(unix)]
mod interrupt;
mod issue_files;
mod knowledge_cmd;
mod labels_cmd;
mod logs_cmd;
mod mcp;
mod memory_cmd;
mod nested_agents;
mod paste_file;
mod pi_run;
mod promise_checks;
mod pty_host;
mod release_runs_cmd;
mod repo_cmd;
mod rules_cmd;
mod run_trace;
mod satellite;
mod satellite_logs;
mod screen;
mod setup_cmd;
mod state;
mod submit;
mod terminal_queries;
mod test_run_cmd;
mod trace_cmd;
mod typed_line;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unlinked_files;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod unlinked_files {
    pub(crate) fn pressure(
        _: &std::path::Path,
        _: bool,
        _: impl Fn(&str, Option<&std::path::Path>) -> bool,
    ) -> (u64, Vec<gitoodo_core::hygiene::status::UnlinkedFile>) {
        (0, Vec::new())
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod emergency_brake;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod orphan_watch;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod real_mysql;
mod version_cmd;
mod work;
mod worker_broker;
mod worker_cmd;
mod worker_host;
#[cfg(target_os = "macos")]
mod worker_reap;
mod worker_scope;

use gitoodo_core::cli_install;
use gitoodo_core::service_install::{self, Registration, Service};
use gitoodo_core::service_rpc::{self as client, Reply, Request, StatusReply};
use std::io::Write as _;
use std::process::ExitCode;

const USAGE: &str = "usage: gitoodo <command> [options]   (gitoodo <command> --help shows one command)
docs: https://gitoodo.com/docs/dev/cli/

Everyday:
  gitoodo status [--changed] [--json] [--ack]
      queue picture of all configured accounts: what waits for you and what the workers do
      --changed  exit 0 when the lines that wait for a person changed since the last --ack, 1 otherwise
      exit 3 when the last poll could not read an account (the summary counts it) or the config
      --json     machine-readable output; --ack remembers the current lines as seen
  gitoodo stop-all
      emergency stop: no new work, running workers are stopped and released (worktrees kept), no
      merges and no classifier writes until `gitoodo resume`; survives restarts
  gitoodo resume
      lift the emergency stop; every repo continues in the state it had before
  gitoodo attach [--host <name>] <issue>
      terminal of a worker, raw mode, detach with Ctrl-]; the worker keeps running
  gitoodo usage [--refresh] [--json]
      usage limits of the coding agents (5-hour and weekly window, paused until); --refresh checks
      every agent on every machine now (at most every 30 s), a lifted limit starts workers at once
  gitoodo --version
      print the CLI version (the app compares it with its own)

Diagnosis:
  gitoodo doctor
      diagnostics: where the daemon takes tokens from (systemd credentials, service environment, system keyring or memory only)
      and, per account, whether this terminal reads the token; when the keychain wants approval it
      names the ways on: the app's System check, token-access --grant, or GITOODO_TOKEN_<ID>
  gitoodo restore-config
      replace a broken orchestration.json with the last valid copy Gitoodo saved
      (orchestration.json.bak); the broken file is kept as orchestration.json.corrupt
  gitoodo trace <owner/repo#n | run-id> [--local] [--output]
      timeline of one issue or run from the logs: every step from the classifier's decision over
      host choice, worktree, worker, pull request and checks to merge and cleanup, with durations;
      also asks the worker machines for their lines (--local: this machine only); read-only,
      redacted; names the worker transcripts kept on this machine (--output: prints them)
  gitoodo diagnose [--hours <n>]
      summary of the last 24 hours (or n): runs, count and p50/p95 per step, top wait reasons,
      errors by kind, the log folder against its budget and the cleanup state (leftover worktrees
      and branches, disk, errors); read-only, redacted
  gitoodo token-access --account <id> [--grant]
      whether the background services read the account's token without a keychain prompt; prints
      readable, needsPrompt, missing or failed; --grant asks once so \"Always Allow\" can be chosen
  gitoodo clean [--dry-run]
      remove what coding agents keep of Gitoodo's runs whose worktree is gone (session transcripts,
      project and state folders), as the dispatcher does every round; --dry-run only lists it. The
      user's own sessions and the data of runs that may resume stay
  gitoodo autoclean [--plan] [--disk-low]
      one pass of the automatic disk cleanup the dispatcher runs on its schedule (caches of
      installed tools, build output of managed repositories, old temp files); --plan checks
      everything and removes nothing, --disk-low applies the rules for a full disk

Releases and setup:
  gitoodo release [--repo <owner/name>] [--json]
      release planning: open, in-progress and merged items of the next release
      (https://gitoodo.com/docs/dev/release-planning/)
  gitoodo release-version --repo <owner/name> [--account <id>] [--json] [--check]
      suggested next version from the next release's issues and the last released version, with
      its reason; a script scheme runs the repo's script in the local checkout without a token;
      --check only checks the stored version config
  gitoodo release-rules --repo <owner/name> [--account <id>] [--json]
      release assignment rules in effect, their problems and the suggestions waiting for
      approval; read only, the rules are edited in the app
  gitoodo release-runs [--repo <owner/name>] [--account <id>] [--json]
      completed releases and the state of their automation steps; read only, releases are
      completed and steps retried or skipped in the app
  gitoodo labels migrate <account> <owner/repo> [--yes]
      switch an active repo from legacy label names to the catalog by renaming (issues keep their
      labels); prints the preview and changes nothing without --yes; same in the app: Settings ›
      Repos › <repo> › Migrate old labels… (when this terminal may not read the token: token-access
      --grant, or GITOODO_TOKEN_<ID> in the command's environment)
  gitoodo account add --forge forgejo|gitea|github|gitlab --url <url> --token-stdin [--label <name>] [--id <id>] [--store keyring|credential]
  gitoodo account token <account> --token-stdin [--store keyring|credential] | list | remove <account>
      forge accounts without the app (a server without a desktop): the token comes on stdin only
      (typed hidden on a terminal), is checked with the forge and kept in the system keyring or,
      where none answers (headless Linux), as a systemd credential both services load (a file
      only you can read in the state folder plus a drop-in per service, which this writes)
  gitoodo repo list <account> | activate <account> <owner/repo> [--backlog ask|ready|new] [--paused]
  gitoodo repo pause|observe <account> <owner/repo>
      the repository switch without the app: list shows each repository's state; activate shows
      the label changes and what happens to open issues per backlog choice and writes nothing
      until --backlog is given, then creates the labels and switches the repo on (--paused:
      labels and comments, no workers); an account is named by id, label or login
  gitoodo host add [--test] <name> <ssh-target> | list | remove <name> | role <name> worker|test
      configure worker machines (satellites: other computers that run workers for this one over
      SSH); ssh target only, no secrets. --test or role test: a test machine, which never runs an
      AI worker and keeps its desktop free for desktop checks
  gitoodo host runner <name> plan|install|status|remove [--repo <owner/name>] [--owner [<owner>]] [--account <id>] [--yes]
      a machine (meant for test machines) as self-hosted CI runner of a repository or its owner,
      only on your explicit choice: plan shows what is installed (the forge's official runner,
      its source, version and checksum), where, as which service and account, where it registers
      with which labels, and that jobs (also of pull requests) run code there; install does it
      only with --yes; remove stops the service, deletes the files and unregisters the runner
  gitoodo memory list [--repo <owner/name> [--account <id>] | --global] [--kind <kind>] [--status active|proposed|disputed|archived|all] [--json]
  gitoodo memory show|archive|remove <id> [--json]
  gitoodo memory add --kind fact|procedure|preference|location [--repo <owner/name> [--account <id>]] [--origin human|worker|optimization] [--status active|proposed] [--pin] (<text> | --text-stdin) [--json]
  gitoodo memory edit <id> [--text <text> | --text-stdin] [--kind <kind>] [--repo <owner/name> [--account <id>] | --global] [--status <status>] [--pin|--unpin] [--json]
      knowledge Gitoodo keeps across repositories (memory.sqlite in the config folder): facts,
      procedures, preferences and where things are found, global or per repository; list shows
      what applies (with --repo: global and that repository's), each with a token estimate; show
      prints the history of every change; texts that look like a token, key or password are
      refused (keep where a secret is, never the secret); entries from a worker wait as proposed
  gitoodo memory review <id> (<note> | --text <note> | --text-stdin) [--json]
      a note for the next optimisation run, which must answer it with a new proposal (rewrite,
      archive, or keep with a reason); an empty note withdraws it
  gitoodo memory optimize input [--unused-days <n>] | submit [--check] [--json] | request
  gitoodo memory optimize list | show <run> | apply|reject|undo <run> [--change <n> | --cut <n>] | remove <run> --change <n> [--json]
      the memory optimisation (a weekly automation, or request for a run now): the agent reads
      input and hands its answer in with submit; changes to pinned entries or ones a person wrote
      wait for apply, every applied change can be undone; remove archives a waiting change's
      entries instead; an applied rule cut is this installation's text of that worker rule until
      undone or until Gitoodo changes its own text
  gitoodo knowledge list | show <name> | search <words> [--json]
      the person's reference documents (definitions such as what premium means, house style):
      list gives title, aliases and summary, show the full text of a title or alias, search the
      documents with any of the words. Read-only; inside a worker the dispatcher answers, on a
      worker machine the main host, so every worker reads the same documents
  gitoodo knowledge discover [--json] | add <path> [--title <title>] [--alias <alias>]... | dismiss <path>
      the person's, on the main machine: discover proposes files and folders the agents'
      instruction files lead to (user-level and every repository's), each with the chain of
      references; add adopts one (a folder keeps an index, a file's text comes when a task names
      it); dismiss hides a proposal for good. Discovery stores nothing and changes no prompt
  gitoodo context optimize input | submit [--check] [--json] | request <owner/name> [--account <id>]
  gitoodo context notes <owner/name> [--all] [--account <id>] [--json] | runs <owner/name> [--account <id>] [--json]
      the per-repository context optimisation (#2241, a daily automation, each repository at most
      weekly): what workers learn about one repository waits as its notes; the agent reads input
      and hands its answer in with submit, and Gitoodo opens a pull request that edits the
      repository's AGENTS.md, CLAUDE.md or GEMINI.md item by item with the tokens before and after

Services:
  gitoodo service install|uninstall|start|stop [classifier|dispatcher|all]
      background services with the system service manager (restart on crash and reboot);
      default classifier; install copies this CLI to a stable per-user folder first
  gitoodo classifier
      run the classifier daemon in the foreground (what the service starts)
  gitoodo daemon
      deprecated alias of `gitoodo classifier`
  gitoodo dispatcher
      run the dispatcher in the foreground: one coding agent worker per ready issue
      (https://gitoodo.com/docs/dev/dispatcher/)
  gitoodo satellite [--stdio | --restart-idle | --drop-carried]
      worker machine service: runs workers for a main host (https://gitoodo.com/docs/dev/satellites/);
      --stdio is the SSH bridge, --restart-idle lets an idle service take up the installed build
      after an update, --drop-carried removes every main host's carried setup and credentials from
      this machine
  gitoodo mcp [--scope all|<account>/<owner>/<name>[#<n>]]
      MCP server over stdio: the ledger and the dispatcher as read tools plus change proposals
      that wait for the human's OK (https://gitoodo.com/docs/dev/orchestrator-chat/); --scope
      narrows them to one repository or item
  gitoodo token-purge
      remove every Gitoodo token from the data protection keychain (the uninstaller runs it through
      the service helper, which shares the app's keychain group); prints removed or unavailable

Used by workers (run inside a worker session, not by hand):
  gitoodo ask [--issue <key>] [--check]
      post a question block (JSON spec on stdin) to the issue and wait for a human;
      `--check` only tests the spec and prints the block, nothing is posted;
      `gitoodo ask --help` shows the spec's fields and a complete example
  gitoodo worker test-run [--commit <rev> | --stop]
      build and launch the approved revision with the repository's test account, or end the run
  gitoodo worker context
      print compact assigned work item context as JSON; requires GITOODO_WORK or GITOODO_ISSUE
  gitoodo worker read '#N' ['repo#N' | 'owner/repo#N' ...]
      print up to ten issues or pull requests in configured repositories of the assigned account
  gitoodo worker push | pr [--title <t>] [--body <text>]
      push the branch and open the pull request that closes the issue, through the account
      connected in Gitoodo (the worker never holds a token); `pr` first runs the checks of the
      repository's promises (.gitoodo/promises.md) the branch touches and refuses while one fails
  gitoodo worker promises
      run the checks of the promises the branch touches, without delivering
  gitoodo worker follow-up --title <t> --body-file <path|-> [--size <s|m|l>] [--label <kind>]
                          [--repo <owner/name>]
      propose a follow-up issue for work outside the own issue; the dispatcher creates it
      with a back-reference, in the own repository or, with --repo, in another repository
      Gitoodo manages with the same account that accepts worker follow-ups
  gitoodo worker split --plan <path|->
      split an issue too big for one run into parts (JSON plan) before writing code; the
      dispatcher creates them, and the issue waits until all parts are closed
  gitoodo worker blocked --on <#n[,#m]> --reason <text>
      the issue cannot go on before other issues land; the dispatcher records the
      dependency on the issue, ends the run, and the issue waits until they are closed
  gitoodo worker close [--already-delivered] (--summary <text> | --summary-file <path|->)
      close the issue without a pull request: an umbrella whose child issues are all
      closed delivered what it asks, or the issue needs no change (delivered already,
      obsolete, or a measurement, audit or manual test whose report is the result); the
      dispatcher checks the children, or refuses while your branch or worktree changes a
      file, then posts the summary and closes the issue
      use --already-delivered after the old pull request is closed and the work is
      verified on the base branch, even if the old forge branch still differs
  gitoodo worker needs --tool <name[,name]> --reason <text>
      the issue cannot be done without a command this machine lacks; the dispatcher
      labels it tool:<name>, ends the run, and a machine that has the command takes it
  gitoodo worker needs --data <path[,path]> --reason <text>
      the issue cannot be done without local files that cannot come to this machine;
      the issue goes to the main machine, which has them (never a tool: label)
  gitoodo worker needs --desktop <name[,name]> --reason <text>
      the issue needs a test desktop of this Gitoodo that this worker computer cannot
      reach (push your work first); the issue goes on from its branch on the main
      machine, which reaches every test desktop (never a tool: label)
  gitoodo worker needs --resource <name> [--minutes <n>] --reason <text>
      a shared resource someone else holds is busy (a test machine slot, a device, a
      benchmark host); push your work first. The run ends without counting as a failure,
      the slot is freed, and the issue goes on from its branch after <n> minutes (5-480;
      without it 30, doubling with each wait); after 6 waits a person decides
  gitoodo worker input <path>
      copy a further local file or folder of the main machine (relative to the
      repository, a session transcript <id>.jsonl, or a log file of Gitoodo such as
      log:dispatcher.jsonl with its older generations) into the worktree
  gitoodo worker remember --scope global|repo --kind <kind> --text <t> [--from-answer] [--everywhere]
      propose a lesson (fact, procedure, preference, location) later runs need and cannot
      read from the code, never a secret. --scope repo writes a note of this repository for
      its context files; --scope global proposes a memory entry for every repository, used
      once a person approves it or workers of 3 issues proposed it. A global lesson about
      this repository becomes its note; --everywhere confirms one the rules cannot place
  gitoodo worker dispute <id> --reason <text>
      report memory entry <id> as wrong or outdated: it is kept, marked disputed and no
      longer given to workers until a person looks at it
  gitoodo desktop guide
      show the worker rules and test desktops for UI, browser and device checks
  gitoodo desktop [--on NAME] <command> [args]
      Agent Desktop (desktop control through the accessibility tree) as Gitoodo installed it; in a
      worker it takes turns at the test desktop; --on reaches another machine's desktop over SSH
  gitoodo desktop-turn [--on NAME] \"WHAT\" | --done
      wait in line for a test desktop (prints OK, BUSY or PERSON) or give it back
  gitoodo hook status-line|stop|stop-failure|activity|tool-start|tool-end|needs-you|session-start|
      session-end|subagent-start|subagent-stop
      Claude Code or Codex hook ping to the dispatcher (silent without one)
  gitoodo next --worker <id> --host <host> [--repo <owner/name>] [--account <id>] [--json]
  gitoodo done --worker <id> --lease <id> [--result <text>] [--json]
      take the next ready issue (a lease: a time-limited claim so no other worker takes it) and
      give it back when done; the dispatcher uses them, from the command line they are refused in
      an automation session and for repositories whose autopilot is on (it works that queue)";

/// Exit code when the daemon is not reachable.
const NO_DAEMON: u8 = 2;
/// `status`: the last poll could not read an account (forge unreachable, token missing) or the
/// configuration, so the picture lacks what it could not read (#1381).
const NOT_READ: u8 = 3;
/// Exit code for usage errors.
const BAD_USAGE: u8 = 64;

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Work(Request),
    /// The ACP agent as a headless worker (#1821).
    AcpRun(acp_run::AcpRun),
    /// A Pi worker behind its progress wrapper (#2477).
    PiRun(pi_run::PiRun),
    Classifier {
        deprecated_alias: bool,
    },
    Status {
        changed: bool,
        json: bool,
        ack: bool,
    },
    Doctor,
    TokenAccess {
        account: String,
        grant: bool,
    },
    TokenPurge,
    /// `stop-all` (`true`) or `resume` (`false`).
    Halt(bool),
    /// `restore-config`: the last valid copy of `orchestration.json` back in place (#1382).
    RestoreConfig,
    /// `usage [--refresh] [--json]`: the agents' usage limits, checked now with `--refresh`.
    Usage {
        refresh: bool,
        json: bool,
    },
    Release {
        repo: Option<String>,
        json: bool,
    },
    ReleaseVersion(version_cmd::VersionArgs),
    ReleaseRules(rules_cmd::RulesArgs),
    ReleaseRuns(release_runs_cmd::RunsArgs),
    Service {
        action: ServiceAction,
        targets: Vec<Service>,
    },
    Version,
    Dispatcher,
    Ask(ask_cmd::AskArgs),
    Worker(worker_cmd::WorkerCommand),
    Askpass(String),
    /// `gitoodo git-credential <action>`: git's credential helper in the sessions and automations
    /// Gitoodo starts (`gitoodo_core::session_git`). Internal, not in the usage text.
    GitCredential(String),
    Hook(gitoodo_core::dispatcher_rpc::HookEvent),
    Satellite {
        stdio: bool,
    },
    /// `gitoodo satellite --restart-idle`: after an update, lets an idle satellite service take
    /// up the installed build (run over ssh by the main host).
    SatelliteRestart,
    /// `gitoodo satellite --drop-carried` (#1416): removes everything main hosts carried here.
    SatelliteDropCarried,
    WorkerSetup,
    /// `gitoodo worker-host` (#965): holds one worker apart from the dispatcher; started only by
    /// the dispatcher, with the start command on standard input; `--io <dir>`: as a launchd job,
    /// with the start command in a pipe there (macOS, #1933).
    WorkerHost(Option<std::path::PathBuf>),
    /// `gitoodo process-watch [--orphans]` (internal): one look of the emergency brake and, with
    /// `--orphans`, the orphan sweep, in a process of its own; started by the services every
    /// minute (`orphan_watch::tick`).
    ProcessWatch {
        orphans: bool,
    },
    /// `gitoodo worker-check`: assistants and their real sign-in state, for the machine check.
    WorkerCheck,
    /// `gitoodo desktop <args>`: Agent Desktop as installed by the worker setup; on Windows from
    /// an SSH session the command runs in the signed-in user's desktop session.
    Desktop(Vec<String>),
    /// `gitoodo desktop-turn [--on NAME] "WHAT" | --done` (#986, #995); `--remote` is the
    /// request of a worker elsewhere for this machine's desktop.
    DesktopTurn(Vec<String>),
    /// `gitoodo desktop-access [--request] [--reset LIST]` (#1449, #1450): the grants of the
    /// workers' desktop control, read (and requested) as the service's program; the app runs it
    /// as a job of that program in the desktop session.
    DesktopAccess {
        request: bool,
        reset: Vec<String>,
    },
    Host(host_cmd::HostCommand),
    Labels(labels_cmd::MigrateArgs),
    Account(account_cmd::AccountCommand),
    Repo(repo_cmd::RepoCommand),
    Attach(attach_cmd::AttachArgs),
    Mcp(gitoodo_core::orchestrator_chat::ChatScope),
    Memory(memory_cmd::MemoryArgs),
    Knowledge(knowledge_cmd::KnowledgeArgs),
    Context(context_cmd::ContextArgs),
    Logs(logs_cmd::LogsCommand),
    Trace(trace_cmd::TraceArgs),
    Diagnose(trace_cmd::DiagnoseArgs),
    /// `gitoodo clean [--dry-run]` (#971): agent data of removed worktrees.
    Clean {
        dry_run: bool,
    },
    /// `gitoodo autoclean [--plan] [--disk-low]`: one pass of the automatic disk cleanup.
    Autoclean {
        plan: bool,
        low: bool,
    },
    /// `gitoodo keychain-guard <security|codesign> [args…]` (#1607): what a worker runs as
    /// `security` or `codesign` on macOS; never opens a keychain dialog. Internal, not in the
    /// usage text.
    KeychainGuard(Vec<String>),
    Help,
    /// `<subcommand> --help` (or `help <subcommand>`): that subcommand's usage, exit 0 (#986).
    HelpFor(String),
}

/// Parses argv. git runs `GIT_ASKPASS` as `<binary> "<prompt>"` (exactly one argument), so a lone
/// non-subcommand argument is an askpass prompt when `askpass_env` says the askpass variables
/// are present (#422); `askpass <prompt>` keeps working and nothing changes without the variable.
fn parse_with_env(args: &[String], askpass_env: bool) -> Result<Command, String> {
    if askpass_env
        && let [prompt] = args
        && !is_known_word(prompt)
    {
        return Ok(Command::Askpass(prompt.clone()));
    }
    parse(args)
}

/// Whether `word` is a subcommand or flag the parser knows by name.
fn is_known_word(word: &str) -> bool {
    matches!(
        word,
        "next"
            | "usage"
            | "done"
            | "classifier"
            | "daemon"
            | "dispatcher"
            | "ask"
            | "worker"
            | "askpass"
            | "git-credential"
            | "hook"
            | "satellite"
            | "worker-setup"
            | "worker-check"
            | "acp-run"
            | "pi-run"
            | "worker-host"
            | "process-watch"
            | "keychain-guard"
            | "desktop"
            | "desktop-turn"
            | "desktop-access"
            | "host"
            | "labels"
            | "account"
            | "repo"
            | "attach"
            | "mcp"
            | "memory"
            | "knowledge"
            | "context"
            | "logs"
            | "doctor"
            | "token-access"
            | "token-purge"
            | "--version"
            | "-V"
            | "version"
            | "service"
            | "help"
            | "--help"
            | "-h"
            | "status"
            | "release"
            | "release-version"
            | "release-rules"
            | "release-runs"
            | "trace"
            | "diagnose"
            | "clean"
            | "autoclean"
    )
}

/// Flags whose next word is a value, so `--title --help` is a title, not a help request.
const VALUE_FLAGS: &[&str] = &[
    "--title",
    "--body",
    "--body-file",
    "--label",
    "--issue",
    "--repo",
    "--account",
    "--scope",
    "--host",
    "--worker",
    "--lease",
    "--result",
    "--hours",
    "--forge",
    "--url",
    "--id",
    "--store",
    "--backlog",
    "--kind",
    "--status",
    "--text",
    "--origin",
];

/// The usage blocks of `sub` from [`USAGE`]: a run of `gitoodo` lines that names it, with their
/// indented explanation. Empty for an unknown word.
fn usage_for(sub: &str) -> String {
    let mut out = Vec::new();
    let mut group: Vec<&str> = Vec::new();
    let mut matched = false;
    let mut in_text = false;
    let flush = |group: &mut Vec<&str>, matched: &mut bool, out: &mut Vec<String>| {
        if *matched {
            out.extend(group.iter().map(|l| (*l).to_owned()));
        }
        group.clear();
        *matched = false;
    };
    for line in USAGE.lines().skip(1) {
        // Blank lines and group headings (not indented) only structure the full help.
        if line.is_empty() || !line.starts_with(' ') {
            flush(&mut group, &mut matched, &mut out);
            in_text = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("  gitoodo ") {
            if in_text {
                flush(&mut group, &mut matched, &mut out);
                in_text = false;
            }
            let word = rest.split_whitespace().next().unwrap_or_default();
            matched |= word == sub;
            group.push(line);
        } else {
            in_text = true;
            group.push(line);
        }
    }
    flush(&mut group, &mut matched, &mut out);
    out.join("\n")
}

/// The text of `<subcommand> --help`: its usage lines; `ask` adds the spec and an example.
fn help_for(sub: &str) -> String {
    let usage = format!("usage:\n{}", usage_for(sub));
    if sub == "ask" {
        format!("{usage}\n{}", ask_cmd::help())
    } else {
        usage
    }
}

/// `<subcommand> … --help|-h …` or `help <subcommand>`: the subcommand, when it has usage text.
fn help_request<'a>(words: &[&'a str]) -> Option<&'a str> {
    let (first, rest) = words.split_first()?;
    if matches!(*first, "help" | "--help" | "-h") {
        return rest
            .first()
            .copied()
            .filter(|sub| !usage_for(sub).is_empty());
    }
    let mut value_next = false;
    for word in rest {
        if value_next {
            value_next = false;
            continue;
        }
        if matches!(*word, "--help" | "-h") {
            return (!usage_for(first).is_empty()).then_some(*first);
        }
        value_next = VALUE_FLAGS.contains(word);
    }
    None
}

/// `[--on NAME] ("WHAT" | --done)` or `--remote <payload>`.
fn desktop_turn_args(rest: &[&str]) -> bool {
    match rest {
        ["--remote", _] => true,
        ["--on", _, tail @ ..] => tail.len() <= 1,
        other => other.len() <= 1,
    }
}

fn parse(args: &[String]) -> Result<Command, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    // Everything after `desktop` belongs to Agent Desktop, including `--help`.
    if let ["desktop", rest @ ..] = words.as_slice() {
        return Ok(Command::Desktop(
            rest.iter().map(|w| (*w).to_owned()).collect(),
        ));
    }
    // Everything after `keychain-guard` belongs to the system tool, including `--help`.
    if let [gitoodo_core::keychain_guard::COMMAND, rest @ ..] = words.as_slice() {
        return Ok(Command::KeychainGuard(
            rest.iter().map(|w| (*w).to_owned()).collect(),
        ));
    }
    if let Some(sub) = help_request(&words) {
        return Ok(Command::HelpFor(sub.to_owned()));
    }
    match words.as_slice() {
        ["next" | "done", ..] => work::parse(&words).map(Command::Work),
        ["classifier"] => Ok(Command::Classifier {
            deprecated_alias: false,
        }),
        ["daemon"] => Ok(Command::Classifier {
            deprecated_alias: true,
        }),
        ["dispatcher"] => Ok(Command::Dispatcher),
        ["ask", flags @ ..] => ask_cmd::parse_ask(flags).map(Command::Ask),
        ["worker", rest @ ..] => worker_cmd::parse(rest).map(Command::Worker),
        ["askpass", prompt] => Ok(Command::Askpass((*prompt).to_owned())),
        ["git-credential", action] => Ok(Command::GitCredential((*action).to_owned())),
        ["hook", event] => gitoodo_core::dispatcher_rpc::HookEvent::parse(event)
            .map(Command::Hook)
            .ok_or_else(|| format!("unknown hook event {event}")),
        ["worker-setup", "--stdio"] => Ok(Command::WorkerSetup),
        ["worker-check"] => Ok(Command::WorkerCheck),
        ["acp-run", rest @ ..] => acp_run::parse(rest).map(Command::AcpRun),
        ["pi-run", rest @ ..] => pi_run::parse(rest).map(Command::PiRun),
        ["worker-host"] => Ok(Command::WorkerHost(None)),
        ["process-watch"] => Ok(Command::ProcessWatch { orphans: false }),
        ["process-watch", "--orphans"] => Ok(Command::ProcessWatch { orphans: true }),
        ["worker-host", "--io", dir] => Ok(Command::WorkerHost(Some((*dir).into()))),
        ["desktop-turn", rest @ ..] if desktop_turn_args(rest) => Ok(Command::DesktopTurn(
            rest.iter().map(|w| (*w).to_owned()).collect(),
        )),
        ["desktop-access", rest @ ..] => setup_cmd::parse_access(rest),
        ["satellite"] => Ok(Command::Satellite { stdio: false }),
        ["satellite", "--stdio"] => Ok(Command::Satellite { stdio: true }),
        ["satellite", "--restart-idle"] => Ok(Command::SatelliteRestart),
        ["satellite", "--drop-carried"] => Ok(Command::SatelliteDropCarried),
        ["host", rest @ ..] => host_cmd::parse(rest).map(Command::Host),
        ["labels", rest @ ..] => labels_cmd::parse(rest).map(Command::Labels),
        ["account", rest @ ..] => account_cmd::parse(rest).map(Command::Account),
        ["repo", rest @ ..] => repo_cmd::parse(rest).map(Command::Repo),
        ["attach", rest @ ..] => attach_cmd::parse(rest).map(Command::Attach),
        ["memory", rest @ ..] => memory_cmd::parse(rest).map(Command::Memory),
        ["knowledge", rest @ ..] => knowledge_cmd::parse(rest).map(Command::Knowledge),
        ["context", rest @ ..] => context_cmd::parse(rest).map(Command::Context),
        ["logs", rest @ ..] => logs_cmd::parse(rest).map(Command::Logs),
        ["mcp"] => Ok(Command::Mcp(
            gitoodo_core::orchestrator_chat::ChatScope::All,
        )),
        ["mcp", "--scope", scope] => gitoodo_core::orchestrator_chat::ChatScope::parse(scope)
            .map(Command::Mcp)
            .ok_or_else(|| format!("invalid chat scope {scope}")),
        ["doctor"] => Ok(Command::Doctor),
        ["trace", rest @ ..] => trace_cmd::parse_trace(rest).map(Command::Trace),
        ["diagnose", rest @ ..] => trace_cmd::parse_diagnose(rest).map(Command::Diagnose),
        ["clean", rest @ ..] => clean_cmd::parse(rest).map(|dry_run| Command::Clean { dry_run }),
        ["autoclean", rest @ ..] => {
            autoclean_cmd::parse(rest).map(|(plan, low)| Command::Autoclean { plan, low })
        }
        ["token-access", flags @ ..] => parse_token_access(flags),
        ["token-purge"] => Ok(Command::TokenPurge),
        ["stop-all"] => Ok(Command::Halt(true)),
        ["resume"] => Ok(Command::Halt(false)),
        ["restore-config"] => Ok(Command::RestoreConfig),
        ["usage", flags @ ..] => {
            let (mut refresh, mut json) = (false, false);
            for flag in flags {
                match *flag {
                    "--refresh" => refresh = true,
                    "--json" => json = true,
                    other => return Err(format!("unknown option {other}")),
                }
            }
            Ok(Command::Usage { refresh, json })
        }
        ["--version" | "-V" | "version"] => Ok(Command::Version),
        ["service", action, rest @ ..] => parse_service(action, rest),
        [] | ["help" | "--help" | "-h"] => Ok(Command::Help),
        ["status", flags @ ..] => {
            let (mut changed, mut json, mut ack) = (false, false, false);
            for flag in flags {
                match *flag {
                    "--changed" => changed = true,
                    "--json" => json = true,
                    "--ack" => ack = true,
                    other => return Err(format!("unknown option {other}")),
                }
            }
            Ok(Command::Status { changed, json, ack })
        }
        ["release", flags @ ..] => {
            let (mut repo, mut json) = (None, false);
            let mut flags = flags.iter();
            while let Some(flag) = flags.next() {
                match *flag {
                    "--json" => json = true,
                    "--repo" => {
                        repo = Some(flags.next().ok_or("--repo needs owner/name")?.to_string());
                    }
                    other => return Err(format!("unknown option {other}")),
                }
            }
            Ok(Command::Release { repo, json })
        }
        ["release-version", flags @ ..] => version_cmd::parse(flags).map(Command::ReleaseVersion),
        ["release-rules", flags @ ..] => rules_cmd::parse(flags).map(Command::ReleaseRules),
        ["release-runs", flags @ ..] => release_runs_cmd::parse(flags).map(Command::ReleaseRuns),
        [other, ..] => Err(format!("unknown command {other}")),
    }
}

/// `token-access --account <id> [--grant]` (#369).
fn parse_token_access(flags: &[&str]) -> Result<Command, String> {
    let (mut account, mut grant) = (None, false);
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        match *flag {
            "--grant" => grant = true,
            "--account" => {
                account = Some(
                    flags
                        .next()
                        .ok_or("--account needs an account id")?
                        .to_string(),
                );
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    let account = account.ok_or("token-access needs --account <id>")?;
    Ok(Command::TokenAccess { account, grant })
}

/// Reads the account's token the way the services do and returns only the resulting state word.
/// Without `grant` the read never prompts; with it the system prompt may appear, and choosing
/// "Always Allow" lets this binary read silently from then on (it is the binary the services run).
fn token_access(account: &str, grant: bool) -> ExitCode {
    use gitoodo_core::secrets::{
        KeyringStore, SecretStore as _, ServiceEnvStore, ServiceTokenAccess, background_read_error,
    };
    let store = ServiceEnvStore::new(KeyringStore::new());
    let result = if grant {
        store.get_interactive(account)
    } else {
        store.get(account).map_err(background_read_error)
    };
    out(ServiceTokenAccess::of(true, &result).word());
    ExitCode::SUCCESS
}

/// Removes the data protection keychain items (#594). Run through the service helper, which is in
/// the app's keychain group; any other binary prints `unavailable` and removes nothing.
fn token_purge() -> ExitCode {
    use gitoodo_core::secrets::{KeyringStore, SecretError};
    match KeyringStore::new().purge_protected() {
        Ok(()) => {
            out("removed");
            ExitCode::SUCCESS
        }
        Err(SecretError::ProtectedUnavailable) => {
            out("unavailable");
            ExitCode::SUCCESS
        }
        Err(error) => {
            err(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

/// `gitoodo usage [--refresh] [--json]`: the coding agents' usage limits as the running
/// dispatcher holds them; `--refresh` first asks every metered agent's usage source again (the
/// same as "Check limits now" in the app), so a limit that is gone frees its workers at once.
async fn usage(refresh: bool, json: bool) -> ExitCode {
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::dispatcher_rpc::{Reply, Request};
    let requests: Vec<Request> = if refresh {
        [
            AgentKind::ClaudeCode,
            AgentKind::Codex,
            AgentKind::Antigravity,
        ]
        .into_iter()
        .map(|agent| Request::Recheck { agent })
        .collect()
    } else {
        vec![Request::Status]
    };
    let mut last = None;
    for request in &requests {
        match control::request(request).await {
            Ok(Reply::Status { status }) => last = Some(*status),
            Ok(Reply::Error { message }) => {
                err(&message);
                return ExitCode::FAILURE;
            }
            Ok(_) => {
                err("dispatcher: unexpected reply");
                return ExitCode::FAILURE;
            }
            Err(message) => {
                err(&message);
                return ExitCode::FAILURE;
            }
        }
    }
    let Some(status) = last else {
        return ExitCode::FAILURE;
    };
    if json {
        match serde_json::to_string_pretty(&status.providers) {
            Ok(text) => out(&text),
            Err(e) => {
                err(&e.to_string());
                return ExitCode::FAILURE;
            }
        }
    } else {
        for line in usage_lines(&status.providers) {
            out(&line);
        }
    }
    ExitCode::SUCCESS
}

/// One line per agent: its windows and, at the limit, until when it is paused (UTC); an agent
/// without limits (Gemini CLI) says so, and each names its share of new workers when known.
fn usage_lines(
    providers: &[gitoodo_core::orchestration::dispatch::pool::ProviderUsage],
) -> Vec<String> {
    use gitoodo_core::orchestration::dispatch::usage::Window;
    let when = |at: i64| {
        time::OffsetDateTime::from_unix_timestamp(at)
            .ok()
            .and_then(|t| {
                t.format(&time::format_description::well_known::Rfc3339)
                    .ok()
            })
            .unwrap_or_else(|| at.to_string())
    };
    let window = |name: &str, w: Option<Window>| w.map(|w| format!("{name} {}%", w.percent));
    providers
        .iter()
        .map(|p| {
            let mut parts: Vec<String> = [
                window("5h", p.usage.five_hour),
                window("week", p.usage.seven_day),
            ]
            .into_iter()
            .flatten()
            .collect();
            // Antigravity's other group of models (its own limits, e.g. Claude and GPT models).
            if p.agent == gitoodo_core::agent::AgentKind::Antigravity {
                parts.extend(p.usage.models.iter().map(
                    |(name, w)| match name.strip_suffix(" · 5h") {
                        Some(group) => format!("{group} 5h {}%", w.percent),
                        None => format!("{name} week {}%", w.percent),
                    },
                ));
            }
            if p.usage.problem
                == Some(gitoodo_core::orchestration::dispatch::usage::Problem::Unsupported)
            {
                parts.push("no limits reported".to_owned());
            } else if parts.is_empty() {
                parts.push("no values yet".to_owned());
            }
            if let Some(share) = p.share {
                parts.push(format!("{share}% of new workers"));
            }
            if let Some(until) = p.locked_until {
                parts.push(format!("paused until {}", when(until)));
            } else if p.blocked {
                parts.push("paused at its limit".to_owned());
            }
            let name = p.agent.id();
            format!("{name}: {}", parts.join(" · "))
        })
        .collect()
}

/// `gitoodo stop-all` / `gitoodo resume`: the emergency stop in `orchestration.json`, which the
/// dispatcher and the classifier read on every round.
fn halt(halted: bool) -> ExitCode {
    let dirs = gitoodo_core::paths::config_dir()
        .and_then(|c| gitoodo_core::paths::state_dir().map(|s| (c, s)));
    let (config_dir, state_dir) = match dirs {
        Ok(dirs) => dirs,
        Err(e) => {
            err(&e.to_string());
            return ExitCode::FAILURE;
        }
    };
    match gitoodo_core::orchestration::halt::set_halted(&config_dir, &state_dir, halted) {
        Ok(_) => {
            out(if halted {
                "halted: no new work; running workers stop and release their issues"
            } else {
                "resumed: every repo continues in its own state"
            });
            ExitCode::SUCCESS
        }
        Err(e) => {
            err(&e);
            if let Some(hint) = restore_hint(&config_dir) {
                err(hint);
            }
            ExitCode::FAILURE
        }
    }
}

/// The hint for a broken `orchestration.json` that has a last valid copy (#1382).
fn restore_hint(config_dir: &std::path::Path) -> Option<&'static str> {
    use gitoodo_core::orchestration::config::Config;
    (Config::load(config_dir).is_err() && Config::has_backup(config_dir))
        .then_some("the last valid copy can be restored with `gitoodo restore-config`")
}

/// `gitoodo restore-config`: puts the last valid copy of `orchestration.json` back (#1382).
fn restore_config() -> ExitCode {
    use gitoodo_core::orchestration::config::Config;
    let dir = match gitoodo_core::paths::config_dir() {
        Ok(dir) => dir,
        Err(e) => {
            err(&e.to_string());
            return ExitCode::FAILURE;
        }
    };
    if Config::load(&dir).is_ok() {
        out("orchestration config: valid, nothing to restore");
        return ExitCode::SUCCESS;
    }
    match Config::restore_backup(&dir) {
        Ok(config) => {
            out(&format!(
                "orchestration config restored from the last valid copy ({} repos{}); the broken file is kept as orchestration.json.corrupt",
                config.repos.len(),
                if config.halted { ", all halted" } else { "" }
            ));
            ExitCode::SUCCESS
        }
        Err(e) => {
            err(&e);
            ExitCode::FAILURE
        }
    }
}

/// What `gitoodo service <action>` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServiceAction {
    Install,
    Uninstall,
    Start,
    Stop,
}

/// `service <action> [classifier|dispatcher|all]`; without a target the classifier, as before.
fn parse_service(action: &str, rest: &[&str]) -> Result<Command, String> {
    let action = match action {
        "install" => ServiceAction::Install,
        "uninstall" => ServiceAction::Uninstall,
        "start" => ServiceAction::Start,
        "stop" => ServiceAction::Stop,
        other => return Err(format!("unknown service action {other}")),
    };
    let targets = match rest {
        [] => vec![Service::Classifier],
        ["all"] => Service::ALL.to_vec(),
        [name] => vec![Service::from_arg(name).ok_or_else(|| format!("unknown service {name}"))?],
        _ => return Err("service takes one target: classifier, dispatcher or all".to_owned()),
    };
    Ok(Command::Service { action, targets })
}

/// Runs a service action; install first copies this CLI to the stable per-user location, so the
/// registered service survives moving or updating the app (#355).
fn run_service(action: ServiceAction, targets: &[Service]) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    let exe = match action {
        ServiceAction::Install => {
            let own = std::env::current_exe().map_err(|e| format!("own path: {e}"))?;
            // Run from an app that ships the agents (macOS 13+): old plist agents become login
            // items first, once (#594).
            notes.extend(service_install::migrate_to_login_items());
            // Run from an app bundle with the service helper, the services run the helper (#594).
            let binary = cli_install::install_service(&own)?;
            notes.extend(binary.notes);
            Some(binary.exe)
        }
        _ => None,
    };
    for service in targets {
        let done = match (action, &exe) {
            (ServiceAction::Install, Some(exe)) => service_install::install(*service, exe),
            (ServiceAction::Uninstall, _) => service_install::uninstall(*service),
            (ServiceAction::Start, _) => service_install::start(*service),
            (ServiceAction::Stop, _) => service_install::stop(*service),
            (ServiceAction::Install, None) => Err("no CLI to register".to_owned()),
        };
        match done {
            Ok(done) => notes.extend(done),
            // What happened before the failure (a move to login items) is still worth reading.
            Err(e) => {
                notes.push(format!("{}: {e}", service.arg()));
                return Err(notes.join("\n"));
            }
        }
    }
    if action == ServiceAction::Uninstall
        && Service::ALL
            .iter()
            .all(|s| service_install::registration(*s) != Registration::Installed)
    {
        match cli_install::remove() {
            Ok(()) => notes.push("stable cli copy removed".to_owned()),
            Err(e) => notes.push(format!("warning: {e}")),
        }
    }
    Ok(notes)
}

fn out(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn err(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

/// Starts the JSONL log of a service process (`<log dir>/<proc>.jsonl`, `docs/logging.md`) with
/// its panic hook and disk budget, and caps the stderr files that older versions let grow in
/// the state folder.
fn start_service_log(proc: &'static str) {
    use gitoodo_core::logging::budget;
    #[cfg(windows)]
    let stderr_failed = capture_service_stderr(proc);
    // A login item's stderr goes nowhere unless the service opens its capture file (#594).
    if let Some(service) = Service::from_arg(proc) {
        service_install::capture_stderr(service);
    }
    // Before the logging set-up, so an app that quits meanwhile is still recognised (#600).
    classifier::capture_app_parent();
    if let Some(dir) = gitoodo_core::logging::init_service(proc) {
        tracing::info!(
            event = "service.started",
            component = "service",
            version = env!("CARGO_PKG_VERSION"),
            "{proc} started"
        );
        #[cfg(windows)]
        if let Some(error) = &stderr_failed {
            tracing::warn!(
                event = "service.stderr_failed",
                component = "service",
                error = %error,
                "stderr of the scheduled task is not captured"
            );
        }
        // Transcripts a crashed predecessor left as parts become readable files (#749).
        if proc != "classifier" {
            std::thread::Builder::new()
                .name("gitoodo-transcripts".into())
                .spawn(move || {
                    let done = gitoodo_core::logging::transcript::finish_orphans(&dir);
                    if !done.is_empty() {
                        tracing::info!(
                            event = "worker.transcripts_recovered",
                            count = done.len(),
                            "transcripts of an earlier run written out"
                        );
                    }
                })
                .ok();
        }
    }
    if let Ok(state) = gitoodo_core::paths::state_dir() {
        for legacy in ["daemon.log", "dispatcher.log"] {
            budget::truncate_if_over(&state.join(legacy), budget::STDERR_CAP_BYTES);
        }
    }
}

/// Logs how a service process ends, writes the log out and passes the exit code on. A fatal
/// error also goes to stderr, the only place a service manager shows.
fn end_service_log(proc: &str, result: Result<(), String>) -> ExitCode {
    let code = match result {
        Ok(()) => {
            tracing::info!(
                event = "service.stopped",
                component = "service",
                "{proc} stopped"
            );
            ExitCode::SUCCESS
        }
        Err(message) => {
            tracing::error!(
                event = "service.fatal",
                component = "service",
                error = %message,
                "{proc} stopped with an error"
            );
            err(&format!(
                "gitoodo-{proc}: {}",
                gitoodo_core::logging::redact::clean_field(&message)
            ));
            ExitCode::FAILURE
        }
    };
    gitoodo_core::logging::flush();
    code
}

/// `classifier --service` / `dispatcher --service` (the Windows scheduled task, #749): drops
/// the flag and reports it. Any other use of the flag stays and fails as unknown.
fn strip_service_flag(args: &mut Vec<String>) -> bool {
    let service = matches!(
        args.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
        ["classifier" | "dispatcher", flag] if *flag == gitoodo_core::service_rpc::SERVICE_FLAG
    );
    if service {
        args.truncate(1);
    }
    service
}

/// A Windows scheduled task has no redirect: the service points its own standard error at
/// `<service>.stderr.log`, capped and pruned like launchd's capture on macOS (#749).
/// Returns why it failed, for the log that starts right after.
#[cfg(windows)]
fn capture_service_stderr(proc: &str) -> Option<String> {
    if !gitoodo_core::service_rpc::under_service_manager() {
        return None;
    }
    let Some(file) = gitoodo_core::service_rpc::stderr_log_file(proc) else {
        return Some("log folder not writable".to_owned());
    };
    gitoodo_pipe_security::redirect_stderr(file)
        .err()
        .map(|e| e.to_string())
}

fn main() -> ExitCode {
    // The satellite's fixed starter (#1657) only starts the installed program and waits for it:
    // before anything else, so the program gets the environment exactly as launchd gave it.
    #[cfg(unix)]
    if let Some(code) = launch_mode() {
        return code;
    }
    // First, while no thread exists: service tokens leave the environment and stay in memory,
    // so no child (git in a worker's checkout, its hooks) inherits them.
    gitoodo_core::secrets::hold_service_env_tokens(gitoodo_pipe_security::take_prefixed_at_start(
        gitoodo_core::secrets::SERVICE_TOKEN_ENV_PREFIX,
    ));
    // `ssh` runs this binary as `SSH_ASKPASS` for a remote machine with a kept password (#446):
    // the env names a keychain account, the password goes to ssh on stdout and nowhere else.
    if let Some(ok) = gitoodo_core::remote_machine::askpass_serve() {
        return if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if strip_service_flag(&mut args) {
        gitoodo_core::service_rpc::mark_service_manager();
    }
    let askpass_env = std::env::var_os(gitoodo_core::worker_pr::ASKPASS_TOKEN_ENV).is_some();
    let command = match parse_with_env(&args, askpass_env) {
        Ok(command) => command,
        Err(message) => {
            err(&format!("{message}\n{USAGE}"));
            return ExitCode::from(BAD_USAGE);
        }
    };
    // A headless install has no app to move the former identifier's folders (#595): the commands
    // a user runs after an update do it (the app moves services and tokens as well).
    if matches!(
        command,
        Command::Service { .. } | Command::Status { .. } | Command::Doctor | Command::Diagnose(_)
    ) {
        let migrated = gitoodo_core::identity_migration::migrate_folders_here();
        for note in &migrated.notes {
            err(&format!("gitoodo: {note}"));
        }
        migrated.mark_shown();
    }
    // Every command that may be the first to read the state (the services among them): the state
    // folder leaves `~/Library/Caches` once (#2572); afterwards this only looks at one path. Not a
    // session host, the agent wrapper or a service's process watch: their parent moved it already
    // and handed them their paths.
    if !matches!(
        command,
        Command::WorkerHost(_) | Command::PiRun(_) | Command::ProcessWatch { .. }
    ) {
        for note in gitoodo_core::state_migration::migrate_here() {
            err(&format!("gitoodo: {note}"));
        }
    }
    // Ctrl+C does not reach git in its own process group: end it here (#2887). The services
    // stop in their own way afterwards; every other command ends as Ctrl+C ends it.
    #[cfg(unix)]
    interrupt::watch(matches!(
        command,
        Command::Classifier { .. } | Command::Dispatcher
    ));
    match command {
        Command::Work(request) => with_runtime(work::run(request)),
        Command::Help => {
            out(USAGE);
            ExitCode::SUCCESS
        }
        Command::HelpFor(sub) => {
            out(&help_for(&sub));
            ExitCode::SUCCESS
        }
        Command::Version => {
            out(&format!("gitoodo {}", gitoodo_core::version()));
            ExitCode::SUCCESS
        }
        Command::Service { action, targets } => match run_service(action, &targets) {
            Ok(notes) => {
                for note in notes {
                    out(&note);
                }
                ExitCode::SUCCESS
            }
            Err(message) => {
                err(&message);
                ExitCode::FAILURE
            }
        },
        Command::Classifier { deprecated_alias } => with_runtime(async move {
            if deprecated_alias {
                err("note: `gitoodo daemon` is deprecated, use `gitoodo classifier`");
            }
            start_service_log("classifier");
            end_service_log("classifier", classifier::run().await)
        }),
        Command::Status { changed, json, ack } => with_runtime(status(changed, json, ack)),
        Command::Doctor => with_runtime(doctor()),
        Command::TokenAccess { account, grant } => token_access(&account, grant),
        Command::TokenPurge => token_purge(),
        Command::Halt(halted) => halt(halted),
        Command::RestoreConfig => restore_config(),
        Command::Usage { refresh, json } => with_runtime(usage(refresh, json)),
        Command::Release { repo, json } => with_runtime(release(repo, json)),
        Command::ReleaseVersion(args) => with_runtime(version_cmd::run(args)),
        Command::ReleaseRules(args) => rules_cmd::run(&args),
        Command::Memory(args) => memory_cmd::run(&args),
        Command::Knowledge(args) => with_runtime(knowledge_cmd::run(args)),
        Command::Context(args) => context_cmd::run(&args),
        Command::Logs(command) => logs_cmd::run(&command),
        Command::ReleaseRuns(args) => release_runs_cmd::run(&args),
        Command::Dispatcher => with_runtime(async {
            start_service_log("dispatcher");
            // The build satellites are compared with, measured before an update could replace
            // this binary on disk.
            let _ = gitoodo_core::build_id::reference();
            let code = dispatcher::run().await;
            gitoodo_core::logging::flush();
            code
        }),
        Command::Ask(args) => with_runtime(ask_cmd::ask(args)),
        Command::Worker(command) => with_runtime(worker_cmd::run(command)),
        Command::Askpass(prompt) => worker_cmd::askpass(&prompt),
        Command::GitCredential(action) => git_credential::run(&action),
        Command::Hook(event) => with_runtime(ask_cmd::hook(event)),
        Command::Satellite { stdio } => {
            // The `--stdio` bridge only pipes bytes for one SSH session; the service logs.
            if !stdio {
                start_service_log("satellite");
            }
            satellite::run(stdio)
        }
        Command::SatelliteRestart => satellite::restart_idle(),
        Command::SatelliteDropCarried => satellite::drop_carried(),
        Command::WorkerSetup => with_runtime(setup_cmd::worker_setup()),
        Command::WorkerCheck => with_runtime(setup_cmd::worker_check()),
        Command::AcpRun(run) => with_runtime(acp_run::run(run)),
        Command::PiRun(run) => with_runtime(pi_run::run(run)),
        Command::WorkerHost(io) => worker_host::run(io),
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        Command::ProcessWatch { orphans } => {
            orphan_watch::run_once(orphans);
            ExitCode::SUCCESS
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        Command::ProcessWatch { .. } => ExitCode::FAILURE,
        Command::Desktop(args) => setup_cmd::desktop(&args),
        Command::KeychainGuard(args) => {
            ExitCode::from(u8::try_from(gitoodo_core::keychain_guard::run(&args)).unwrap_or(1))
        }
        Command::DesktopTurn(args) => setup_cmd::desktop_turn(&args),
        Command::DesktopAccess { request, reset } => setup_cmd::desktop_access(request, &reset),
        Command::Host(command) => with_runtime(host_cmd::run(command)),
        Command::Labels(args) => with_runtime(labels_cmd::run(args)),
        Command::Account(command) => with_runtime(account_cmd::run(command)),
        Command::Repo(command) => with_runtime(repo_cmd::run(command)),
        Command::Attach(args) => with_runtime(attach_cmd::run(args)),
        Command::Mcp(scope) => with_runtime(mcp::run(scope)),
        Command::Trace(args) => with_runtime(trace_cmd::trace(args)),
        Command::Diagnose(args) => trace_cmd::diagnose(args),
        Command::Clean { dry_run } => clean_cmd::run(dry_run),
        Command::Autoclean { plan, low } => autoclean_cmd::run(plan, low),
    }
}

fn with_runtime(future: impl Future<Output = ExitCode>) -> ExitCode {
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(future),
        Err(e) => {
            err(&format!("runtime: {e}"));
            ExitCode::FAILURE
        }
    }
}

async fn ask(request: &Request) -> Result<Reply, ExitCode> {
    let socket = gitoodo_core::paths::socket_path().map_err(|e| {
        err(&e.to_string());
        ExitCode::FAILURE
    })?;
    match client::request_at(&socket, request).await {
        Ok(Reply::Error { message }) => {
            err(&format!("daemon: {message}"));
            Err(ExitCode::FAILURE)
        }
        Ok(reply) => Ok(reply),
        Err(e @ client::ClientError::Unreachable(_)) => {
            err(&format!(
                "{e}\nstart it with `gitoodo service install` (or `gitoodo classifier`)"
            ));
            Err(ExitCode::from(NO_DAEMON))
        }
        Err(e) => {
            err(&e.to_string());
            Err(ExitCode::FAILURE)
        }
    }
}

/// Prints how each service is registered (login item, launchd agent, systemd unit, scheduled
/// task) and the token backend: the running daemon's (its service environment decides), else
/// what this process sees, which lacks the daemon's credentials directory.
async fn doctor() -> ExitCode {
    for service in Service::ALL.into_iter().filter(|s| s.supported_here()) {
        let text = tokio::task::spawn_blocking(move || service_install::describe(service))
            .await
            .unwrap_or_default();
        out(&format!("{} service: {text}", service.arg()));
    }
    // M9: a broken orchestration.json, with the file and the position (never its content).
    if let Ok(dir) = gitoodo_core::paths::config_dir() {
        match gitoodo_core::orchestration::config::Config::load_checked(&dir) {
            Ok(_) => out("orchestration config: valid"),
            Err(problem) => {
                out(&format!(
                    "orchestration config: {problem}; the dispatcher keeps the last valid configuration for running work and starts no new work"
                ));
                if let Some(hint) = restore_hint(&dir) {
                    out(&format!("orchestration config: {hint}"));
                }
            }
        }
    }
    let socket = gitoodo_core::paths::socket_path();
    let daemon = match socket {
        Ok(socket) => match client::request_at(&socket, &Request::Status).await {
            Ok(Reply::Status(reply)) if !reply.secret_backend.is_empty() => Some(reply),
            _ => None,
        },
        Err(_) => None,
    };
    match &daemon {
        Some(reply) => out(&format!(
            "secret backend (daemon): {}",
            reply.secret_backend
        )),
        None => {
            let store = gitoodo_core::secrets::ServiceEnvStore::new(
                gitoodo_core::secrets::KeyringStore::new(),
            );
            out(&format!(
                "secret backend (this process; no daemon answered): {}",
                store.describe()
            ));
        }
    }
    doctor_tokens(daemon.as_ref());
    ExitCode::SUCCESS
}

/// One line per account: whether this terminal reads its token without a keychain prompt, and
/// what to do when not. A token only the services read (a systemd credential, the service
/// environment) is no problem (#1208). Never prompts and never stops the report.
fn doctor_tokens(daemon: Option<&StatusReply>) {
    use gitoodo_core::secrets::{
        KeyringStore, SecretStore as _, ServiceEnvStore, background_read_error,
    };
    let Ok(dir) = gitoodo_core::paths::config_dir() else {
        return;
    };
    let Ok(loaded) = gitoodo_core::store::settings::load_settings(&dir) else {
        return;
    };
    let store = ServiceEnvStore::new(KeyringStore::new());
    let headless = account_cmd::headless();
    for account in &loaded.settings.accounts {
        let result = store.get(&account.id).map_err(background_read_error);
        let services = services_reach(&account.id, daemon);
        out(&doctor_token_line(
            &account.id,
            &result,
            services.as_deref(),
            headless,
        ));
    }
}

/// How the services reach the token of `account` when this terminal does not see it: the
/// credential `gitoodo account add` kept for them, or the running classifier's last poll that
/// read the account through its own sources (credentials directory, service environment).
fn services_reach(account: &str, daemon: Option<&StatusReply>) -> Option<String> {
    if gitoodo_core::service_credentials::present(account) {
        return Some(format!(
            "systemd credential {}",
            gitoodo_core::secrets::service_credential_name(account)
        ));
    }
    let reply = daemon?;
    daemon_reads(
        account,
        reply.polled_at.is_some(),
        &reply.errors,
        &reply.approvals_needed,
        &reply.secret_backend,
    )
}

/// Whether the classifier's last poll (`polled`) read `account` from a source of its own: no
/// error or pending approval names it, and its tokens do not live in memory only.
fn daemon_reads(
    account: &str,
    polled: bool,
    errors: &[String],
    approvals: &[String],
    backend: &str,
) -> Option<String> {
    let read = polled
        && !errors
            .iter()
            .any(|e| e.split_once(':').is_some_and(|(id, _)| id == account))
        && !approvals.iter().any(|id| id == account)
        && !backend.starts_with("memory only");
    read.then(|| format!("the classifier reads it ({backend})"))
}

fn doctor_token_line(
    account: &str,
    result: &Result<Option<gitoodo_core::secrets::Token>, gitoodo_core::secrets::SecretError>,
    services: Option<&str>,
    headless: bool,
) -> String {
    let add = format!("gitoodo account token {account} --token-stdin");
    let state = match (result, services) {
        (Ok(Some(_)), _) => "readable".to_owned(),
        (Ok(None), Some(how)) => {
            format!("not kept for this terminal; the services have it ({how}), nothing to do")
        }
        (Ok(None), None) if headless => format!("missing (keep it for the services: {add})"),
        (Ok(None), None) => format!("missing (add the account in the app, or: {add})"),
        (Err(error), _) => {
            let text = error.to_string();
            work::keychain_hint_on(
                &text,
                account,
                "the System check (/doctor in the chat) shows the token access of the \
                 services and offers the approval",
                headless,
            )
            .unwrap_or(text)
        }
    };
    format!("token {account} (this terminal): {state}")
}

async fn release(repo: Option<String>, json: bool) -> ExitCode {
    let model = match ask(&Request::ReadModel { immediate: false }).await {
        Ok(Reply::ReadModel(model)) => model,
        Ok(_) => {
            err("daemon: unexpected reply");
            return ExitCode::FAILURE;
        }
        Err(code) => return code,
    };
    let report = gitoodo_core::orchestration::release::report(&model, repo.as_deref());
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => out(&text),
            Err(e) => {
                err(&e.to_string());
                return ExitCode::FAILURE;
            }
        }
    } else {
        out(gitoodo_core::orchestration::release::render(&report).trim_end());
    }
    ExitCode::SUCCESS
}

async fn status(changed_only: bool, json: bool, ack: bool) -> ExitCode {
    let reply = match ask(&Request::Status).await {
        Ok(Reply::Status(reply)) => reply,
        Ok(_) => {
            err("daemon: unexpected reply");
            return ExitCode::FAILURE;
        }
        Err(code) => return code,
    };
    if json {
        match serde_json::to_string_pretty(&reply) {
            Ok(text) => out(&text),
            Err(e) => {
                err(&e.to_string());
                return ExitCode::FAILURE;
            }
        }
    } else if !changed_only {
        print_text(&reply);
    }
    if ack {
        match ask(&Request::Ack).await {
            Ok(Reply::Acked { .. }) => {}
            Ok(_) => {
                err("daemon: unexpected reply");
                return ExitCode::FAILURE;
            }
            Err(code) => return code,
        }
    }
    ExitCode::from(status_exit(&reply, changed_only))
}

/// `status` exit code: a change `--changed` waits for wins (the lines it has are new), then a
/// poll that could not read everything (3), then `--changed` without a change (1).
fn status_exit(reply: &StatusReply, changed_only: bool) -> u8 {
    if changed_only && reply.changed {
        0
    } else if !reply.errors.is_empty() {
        NOT_READ
    } else if changed_only {
        1
    } else {
        0
    }
}

fn print_text(reply: &StatusReply) {
    if reply.polled_at.is_none() {
        err("note: the daemon's first poll has not finished; the picture may be incomplete");
    }
    for error in &reply.errors {
        err(&format!("warning: {error}"));
    }
    out(reply.picture.text().trim_end());
    if !reply.errors.is_empty() {
        err(NOT_READ_HINT);
    }
}

/// Next step after a poll that could not read everything (#1381).
const NOT_READ_HINT: &str = "hint: the picture lacks what could not be read; check the server \
     address, the network and the token, then run `gitoodo doctor`";

/// `launch -- <program> <args>`, the satellite's fixed starter on macOS (#1657): starts
/// `program` as its child, so macOS files the child's desktop grants under this frozen copy, passes
/// the signals launchd and the user send on to it and ends with its exit code. `None` for every
/// other command line.
#[cfg(unix)]
fn launch_mode() -> Option<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (program, rest) = gitoodo_core::service_launcher::parse_launch(&args)?;
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            err(&format!("gitoodo launch: runtime: {e}"));
            return Some(ExitCode::FAILURE);
        }
    };
    Some(runtime.block_on(launch(program, rest)))
}

#[cfg(unix)]
async fn launch(program: &str, args: &[String]) -> ExitCode {
    use tokio::signal::unix::{SignalKind, signal};
    let mut command = tokio::process::Command::new(program);
    command.args(args);
    if let Ok(me) = std::env::current_exe() {
        command.env(gitoodo_core::service_launcher::ENV, me);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            err(&format!("gitoodo launch: cannot start {program}: {e}"));
            return ExitCode::from(127);
        }
    };
    let pid = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .map(nix::unistd::Pid::from_raw);
    let kinds = [
        (SignalKind::terminate(), nix::sys::signal::Signal::SIGTERM),
        (SignalKind::interrupt(), nix::sys::signal::Signal::SIGINT),
        (SignalKind::hangup(), nix::sys::signal::Signal::SIGHUP),
    ];
    let mut streams = Vec::new();
    for (kind, sig) in kinds {
        if let Ok(stream) = signal(kind) {
            streams.push((stream, sig));
        }
    }
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    for (mut stream, sig) in streams {
        let tx = tx.clone();
        tokio::spawn(async move {
            while stream.recv().await.is_some() {
                if tx.send(sig).is_err() {
                    return;
                }
            }
        });
    }
    drop(tx);
    loop {
        tokio::select! {
            status = child.wait() => {
                return match status {
                    Ok(status) => exit_code_of(status),
                    Err(e) => {
                        err(&format!("gitoodo launch: {e}"));
                        ExitCode::FAILURE
                    }
                };
            }
            Some(sig) = rx.recv() => {
                if let Some(pid) = pid {
                    let _ = nix::sys::signal::kill(pid, sig);
                }
            }
        }
    }
}

/// The exit code a shell would report for `status`: the child's own, or 128 + its signal.
#[cfg(unix)]
fn exit_code_of(status: std::process::ExitStatus) -> ExitCode {
    use std::os::unix::process::ExitStatusExt as _;
    let code = status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .unwrap_or(1);
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn askpass_call_form_of_git() {
        let prompt = "Username for 'http://host:3000': ";
        assert_eq!(
            parse_with_env(&args(&[prompt]), true),
            Ok(Command::Askpass(prompt.to_owned()))
        );
        assert!(parse_with_env(&args(&[prompt]), false).is_err());
        assert_eq!(
            parse_with_env(&args(&["askpass", prompt]), false),
            Ok(Command::Askpass(prompt.to_owned()))
        );
        assert_eq!(
            parse_with_env(&args(&["askpass", prompt]), true),
            Ok(Command::Askpass(prompt.to_owned()))
        );
        assert_eq!(
            parse_with_env(&args(&["doctor"]), true),
            Ok(Command::Doctor)
        );
        assert_eq!(
            parse_with_env(&args(&["--version"]), true),
            Ok(Command::Version)
        );
    }

    fn reply(changed: bool, errors: &[&str]) -> StatusReply {
        let mut picture = gitoodo_core::queue::picture(&[], time::OffsetDateTime::UNIX_EPOCH);
        picture.summary.not_read = errors.len();
        StatusReply {
            picture,
            changed,
            digest: String::new(),
            polled_at: None,
            errors: errors.iter().map(|e| (*e).to_owned()).collect(),
            secret_backend: String::new(),
            approvals_needed: Vec::new(),
        }
    }

    /// #1381: an unreachable forge is no empty success; the summary and the exit code differ.
    #[test]
    fn status_tells_an_account_not_read_from_the_empty_state() {
        let empty = reply(false, &[]);
        let down = reply(false, &["acc-local: the server is unreachable"]);
        assert_eq!(status_exit(&empty, false), 0);
        assert_eq!(status_exit(&down, false), NOT_READ);
        assert_ne!(empty.picture.text(), down.picture.text());
        assert!(down.picture.text().contains("1 account not read"));
        // --changed: a change still wakes, no change with an error is not the quiet 1.
        assert_eq!(status_exit(&empty, true), 1);
        assert_eq!(status_exit(&down, true), NOT_READ);
        assert_eq!(status_exit(&reply(true, &["acc: unreachable"]), true), 0);
        assert!(NOT_READ_HINT.contains("gitoodo doctor"));
    }

    /// The scheduled task's flag (#749) is taken off before parsing; elsewhere it is unknown.
    #[test]
    fn the_service_flag_marks_only_the_services() {
        for service in ["classifier", "dispatcher"] {
            let mut words = args(&[service, "--service"]);
            assert!(strip_service_flag(&mut words));
            assert_eq!(words, args(&[service]));
        }
        let mut words = args(&["status", "--service"]);
        assert!(!strip_service_flag(&mut words));
        assert!(parse(&words).is_err());
        let mut words = args(&["classifier"]);
        assert!(!strip_service_flag(&mut words));
    }

    /// #986: every subcommand answers --help with its own usage and exit 0.
    #[test]
    fn every_subcommand_has_help() {
        for sub in [
            "ask",
            "worker",
            "next",
            "done",
            "host",
            "labels",
            "attach",
            "mcp",
            "service",
            "trace",
            "diagnose",
            "token-access",
            "status",
            "release",
            "release-version",
            "release-rules",
            "release-runs",
            "stop-all",
            "hook",
            "satellite",
            "dispatcher",
            "classifier",
            "doctor",
        ] {
            for help in ["--help", "-h"] {
                assert_eq!(
                    parse(&args(&[sub, help])),
                    Ok(Command::HelpFor(sub.to_owned())),
                    "{sub} {help}"
                );
            }
            assert!(usage_for(sub).contains(&format!("gitoodo {sub}")), "{sub}");
        }
        assert_eq!(
            parse(&args(&["worker", "pr", "--help"])),
            Ok(Command::HelpFor("worker".to_owned()))
        );
        assert_eq!(
            parse(&args(&["help", "ask"])),
            Ok(Command::HelpFor("ask".to_owned()))
        );
        // A launchd job in front of a host (macOS, #1933).
        assert_eq!(
            parse(&args(&["process-watch", "--orphans"])),
            Ok(Command::ProcessWatch { orphans: true })
        );
        assert_eq!(
            parse(&args(&["process-watch"])),
            Ok(Command::ProcessWatch { orphans: false })
        );
        assert_eq!(
            parse(&args(&["worker-host"])),
            Ok(Command::WorkerHost(None))
        );
        assert_eq!(
            parse(&args(&["worker-host", "--io", "/s/runs/w-1.io"])),
            Ok(Command::WorkerHost(Some("/s/runs/w-1.io".into())))
        );
        assert!(usage_for("next").contains("gitoodo done"));
        // A worker reads the whole spec with an example it can copy.
        let ask = help_for("ask");
        assert!(
            ask.contains("gitoodo ask [--issue <key>] [--check]"),
            "{ask}"
        );
        assert!(
            ask.contains(gitoodo_core::question_render::ASK_EXAMPLE),
            "{ask}"
        );
        assert!(!help_for("next").contains("Example:"));
        assert!(usage_for("worker").contains("follow-up"));
        assert!(!usage_for("worker").contains("gitoodo ask"));
        // a flag value that reads --help stays a value
        assert_ne!(
            parse(&args(&["worker", "pr", "--title", "--help"])),
            Ok(Command::HelpFor("worker".to_owned()))
        );
    }

    #[test]
    fn full_help_starts_with_everyday_commands() {
        // The first terminal screen (24 lines) shows the commands people run by hand.
        let first: Vec<&str> = USAGE.lines().take(24).collect();
        for cmd in ["status", "stop-all", "resume", "doctor"] {
            let line = format!("  gitoodo {cmd}");
            assert!(first.iter().any(|l| l.starts_with(&line)), "{cmd}");
        }
        let groups: Vec<&str> = USAGE
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with(' ') && l.ends_with(':'))
            .collect();
        assert_eq!(groups.len(), 5, "{groups:?}");
        assert!(groups[0].starts_with("Everyday"));
        assert!(groups[1].starts_with("Diagnosis"));
        assert!(groups[4].starts_with("Used by workers"));
        let pos = |cmd: &str| USAGE.find(&format!("\n  gitoodo {cmd}")).expect(cmd);
        assert!(pos("doctor") > pos("status") && pos("next") > pos("ask"));
        // Documents are named by their published address, never by repository path.
        assert!(!USAGE.contains("docs/orchestrator/"));
        assert!(USAGE.contains("https://gitoodo.com/docs/dev/dispatcher/"));
        // Group headings stay out of a single command's help.
        assert!(!usage_for("resume").contains("Diagnosis"));
        assert!(!usage_for("--version").contains("Diagnosis"));
        assert!(usage_for("next").contains("gitoodo done"));
    }

    #[test]
    fn commands_and_flags_parse() {
        assert_eq!(
            parse(&args(&["status", "--json", "--changed"])),
            Ok(Command::Status {
                changed: true,
                json: true,
                ack: false
            })
        );
        assert_eq!(
            parse(&args(&["release", "--repo", "o/r", "--json"])),
            Ok(Command::Release {
                repo: Some("o/r".into()),
                json: true
            })
        );
        assert_eq!(
            parse(&args(&["token-access", "--account", "a1", "--grant"])),
            Ok(Command::TokenAccess {
                account: "a1".into(),
                grant: true
            })
        );
        assert_eq!(
            parse(&args(&["token-access", "--account", "a1"])),
            Ok(Command::TokenAccess {
                account: "a1".into(),
                grant: false
            })
        );
        assert!(parse(&args(&["token-access"])).is_err());
        assert_eq!(parse(&args(&["token-purge"])), Ok(Command::TokenPurge));
        assert_eq!(parse(&args(&["stop-all"])), Ok(Command::Halt(true)));
        assert_eq!(
            parse(&args(&["usage", "--refresh"])),
            Ok(Command::Usage {
                refresh: true,
                json: false
            })
        );
        assert_eq!(
            parse(&args(&["usage"])),
            Ok(Command::Usage {
                refresh: false,
                json: false
            })
        );
        assert!(parse(&args(&["usage", "--now"])).is_err());
        assert_eq!(parse(&args(&["resume"])), Ok(Command::Halt(false)));
        assert_eq!(
            parse(&args(&["restore-config"])),
            Ok(Command::RestoreConfig)
        );
        assert!(parse(&args(&["token-purge", "--all"])).is_err());
        assert!(parse(&args(&["token-access", "--account"])).is_err());
        assert!(parse(&args(&["release", "--repo"])).is_err());
        assert!(parse(&args(&["release", "--all"])).is_err());
        assert_eq!(
            parse(&args(&["service", "install"])),
            Ok(Command::Service {
                action: ServiceAction::Install,
                targets: vec![Service::Classifier]
            })
        );
        assert_eq!(
            parse(&args(&["service", "stop", "dispatcher"])),
            Ok(Command::Service {
                action: ServiceAction::Stop,
                targets: vec![Service::Dispatcher]
            })
        );
        assert_eq!(
            parse(&args(&["service", "start", "all"])),
            Ok(Command::Service {
                action: ServiceAction::Start,
                targets: Service::ALL.to_vec()
            })
        );
        assert!(parse(&args(&["service", "start", "nope"])).is_err());
        assert!(parse(&args(&["service", "restart"])).is_err());
        assert_eq!(parse(&args(&["--version"])), Ok(Command::Version));
        assert_eq!(parse(&args(&[])), Ok(Command::Help));
        assert!(parse(&args(&["status", "--all"])).is_err());
        assert!(parse(&args(&["service"])).is_err());
    }

    #[test]
    fn worker_side_commands_and_flags_parse() {
        assert_eq!(parse(&args(&["dispatcher"])), Ok(Command::Dispatcher));
        assert_eq!(
            parse(&args(&["mcp"])),
            Ok(Command::Mcp(
                gitoodo_core::orchestrator_chat::ChatScope::All
            ))
        );
        assert_eq!(
            parse(&args(&["mcp", "--scope", "acc/o/r#3"])),
            Ok(Command::Mcp(
                gitoodo_core::orchestrator_chat::ChatScope::Item {
                    account: "acc".into(),
                    repo: "o/r".into(),
                    number: 3
                }
            ))
        );
        assert!(parse(&args(&["mcp", "--scope", "o/r"])).is_err());
        assert_eq!(
            parse(&args(&["ask", "--issue", "a/o/r#1"])),
            Ok(Command::Ask(ask_cmd::AskArgs {
                issue: Some("a/o/r#1".into()),
                check: false,
            }))
        );
    }

    #[test]
    fn worker_and_machine_commands_parse() {
        assert!(parse(&args(&["hook", "nonsense"])).is_err());
        assert_eq!(
            parse(&args(&["worker", "push"])),
            Ok(Command::Worker(worker_cmd::WorkerCommand::Push))
        );
        assert!(parse(&args(&["worker"])).is_err());
        assert_eq!(
            parse(&args(&["askpass", "Password for 'x': "])),
            Ok(Command::Askpass("Password for 'x': ".into()))
        );
        assert_eq!(
            parse(&args(&["satellite"])),
            Ok(Command::Satellite { stdio: false })
        );
        assert_eq!(
            parse(&args(&["satellite", "--stdio"])),
            Ok(Command::Satellite { stdio: true })
        );
        assert_eq!(
            parse(&args(&["satellite", "--restart-idle"])),
            Ok(Command::SatelliteRestart)
        );
        assert_eq!(
            parse(&args(&["satellite", "--drop-carried"])),
            Ok(Command::SatelliteDropCarried)
        );
        assert!(matches!(
            parse(&args(&["host", "add", "nas", "me@nas"])),
            Ok(Command::Host(_))
        ));
        assert!(parse(&args(&["host"])).is_err());
        assert!(parse(&args(&["attach"])).is_err());
    }

    /// Headless Linux (#1208): no line points to the app, and a token only the services read is
    /// no warning.
    #[test]
    fn doctor_on_a_headless_server_names_the_command_line_not_the_app() {
        let missing = doctor_token_line("nas", &Ok(None), None, true);
        assert_eq!(
            missing,
            "token nas (this terminal): missing (keep it for the services: gitoodo account token \
             nas --token-stdin)"
        );
        assert!(!missing.contains("app"), "{missing}");
        let services = doctor_token_line(
            "nas",
            &Ok(None),
            Some("systemd credential gitoodo-token-nas"),
            true,
        );
        assert!(!services.contains("missing"), "{services}");
        assert!(services.contains("nothing to do"), "{services}");
        assert!(!services.contains("app"), "{services}");
        // With a desktop the app stays the first way.
        assert!(doctor_token_line("nas", &Ok(None), None, false).contains("in the app"));
    }

    #[test]
    fn the_services_reach_a_token_the_last_poll_read() {
        let backend = "systemd credentials; no system keyring";
        let other = vec!["other: no token".to_owned()];
        let reach = daemon_reads("nas", true, &other, &[], backend).unwrap();
        assert!(reach.contains("systemd credentials"), "{reach}");
        let failed = vec!["nas: no token".to_owned()];
        assert_eq!(daemon_reads("nas", true, &failed, &[], backend), None);
        assert_eq!(
            daemon_reads("nas", true, &[], &["nas".to_owned()], backend),
            None
        );
        assert_eq!(daemon_reads("nas", false, &[], &[], backend), None);
        let memory = "memory only (no system store, tokens are lost on restart)";
        assert_eq!(daemon_reads("nas", true, &[], &[], memory), None);
    }

    /// A terminal that may not read the keychain item learns why and what to do instead, and the
    /// error keeps the prefix the app matches.
    #[test]
    fn doctor_explains_an_unreadable_token_and_names_the_ways_on() {
        use gitoodo_core::secrets::{SecretError, Token};
        let line = doctor_token_line("gitea-nas.1", &Err(SecretError::AccessNeeded), None, false);
        assert!(
            line.starts_with("token gitea-nas.1 (this terminal): keychain access needs approval: ")
        );
        assert!(line.contains("System check"), "{line}");
        assert!(
            line.contains("gitoodo token-access --account gitea-nas.1 --grant"),
            "{line}"
        );
        assert!(line.contains("GITOODO_TOKEN_GITEA_NAS_1=<token>"), "{line}");
        assert_eq!(
            doctor_token_line("a", &Ok(Some(Token::new("secret-value"))), None, false),
            "token a (this terminal): readable"
        );
        assert!(doctor_token_line("a", &Ok(None), None, false).contains("missing"));
        let other = doctor_token_line("a", &Err(SecretError::Keychain("boom".into())), None, false);
        assert_eq!(other, "token a (this terminal): keychain error: boom");
        let migrate = work::keychain_hint_on(
            "keychain access was denied",
            "acc",
            "Settings › Repos › o/r › Migrate old labels…",
            false,
        )
        .unwrap();
        assert!(migrate.starts_with("keychain access was denied: "));
        assert!(migrate.contains("in the app: Settings › Repos › o/r › Migrate old labels…"));
        assert!(work::keychain_hint("repository o/r is not active", "acc", "x").is_none());
    }

    /// `gitoodo usage` lists every agent (#963): Gemini CLI says it reports no limits instead
    /// of being left out, and each line names the agent's share of new workers.
    #[test]
    fn usage_lists_every_agent_with_its_share() {
        use gitoodo_core::agent::AgentKind;
        use gitoodo_core::orchestration::dispatch::pool::ProviderUsage;
        use gitoodo_core::orchestration::dispatch::usage::{Problem, Tracker, Window};
        let provider = |agent, share| {
            let mut tracker = Tracker::default();
            if agent == AgentKind::Gemini {
                tracker.set_problem(Some(Problem::Unsupported));
            }
            let mut usage = tracker.status(0);
            if agent == AgentKind::ClaudeCode {
                usage.five_hour = Some(Window {
                    percent: 34,
                    resets_at: None,
                });
            }
            ProviderUsage {
                subscription_ended: false,
                share,
                agent,
                ready: true,
                usage,
                blocked: false,
                locked_until: None,
                wait: None,
                login: None,
            }
        };
        let lines = usage_lines(&[
            provider(AgentKind::ClaudeCode, Some(70)),
            provider(AgentKind::Codex, Some(30)),
            provider(AgentKind::Gemini, Some(0)),
        ]);
        assert_eq!(
            lines,
            [
                "claude_code: 5h 34% · 70% of new workers",
                "codex: no values yet · 30% of new workers",
                "gemini: no limits reported · 0% of new workers",
            ]
        );
        // An older dispatcher sends no shares: the lines stay as they were.
        assert_eq!(
            usage_lines(&[provider(AgentKind::Gemini, None)]),
            ["gemini: no limits reported"]
        );
        // Antigravity's other model group follows its own windows, named by the group.
        let mut agy = provider(AgentKind::Antigravity, Some(100));
        let window = |percent| Window {
            percent,
            resets_at: None,
        };
        agy.usage.five_hour = Some(window(7));
        agy.usage
            .models
            .insert("Claude · 5h".to_owned(), window(12));
        agy.usage.models.insert("Claude".to_owned(), window(40));
        assert_eq!(
            usage_lines(&[agy]),
            ["antigravity: 5h 7% · Claude week 40% · Claude 5h 12% · 100% of new workers"]
        );
    }
}
