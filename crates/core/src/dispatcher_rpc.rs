//! Protocol of the dispatcher's local channel (Unix: `<state dir>/dispatcher.sock`, mode 0600 in a
//! 0700 folder; Windows: the per-user named pipe of [`pipe_name`], DACL for the user only). Same framing as the classifier: one JSON object per line. Documented for the
//! app's live terminal in `docs/orchestrator/dispatcher.md`.
//!
//! A connection starts with one [`Request`]. `Park`, `Stop`, `Restart`, `Hook` and `List` get exactly one
//! [`Reply`] line and end. `Attach` turns the connection into a stream: the dispatcher sends
//! [`Frame::Size`], then [`Frame::Output`] lines (first the worker's current screen, then live
//! output) and finally
//! [`Frame::Exit`]; the client may send [`Frame::Input`] and [`Frame::Resize`] lines at any time.
//! A viewer is read-only unless it attaches with `interactive` or switches with [`Frame::Mode`]:
//! the dispatcher drops input and size changes of read-only viewers, so live previews never type
//! into or resize a worker. [`Frame::Size`] tells every viewer the worker terminal's size.

use crate::orchestration::dispatch::merge::UpdateKind;
use crate::orchestration::dispatch::update::UpdateOutcome;
use crate::orchestration::dispatch::usage::{Snapshot, UsageStatus};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Socket file name below the state folder.
pub const SOCKET_NAME: &str = "dispatcher.sock";

/// Version of the satellite protocol ([`Request`], [`Reply`] and the types they carry, #1465).
/// Two builds with the same number understand each other: a worker machine with another build
/// keeps its workers and is restarted on the build it runs while its update waits. Raise it with
/// every change an older satellite cannot serve (a new request, a field it must not ignore, a
/// changed meaning); `tests::the_protocol_changes_only_with_its_number` notices a change.
// 11: `Request::FilesSync`, `FilesBlob` and `FilesDrop` keep the person's chosen files on the
// worker computers.
// 12: `repo` of `Request::FollowUp` and `Reply::FollowUpForward` (#2683): an older main host would
// ignore it and create the follow-up in the worker's own repository.
// `HygieneScope::bases` (#2712) needs no new number: an older satellite ignores it, reads the
// empty `base_branch` of a newer main host as "nothing is known to be merged" and removes nothing.
// 13: `already_delivered` (#2767) changes the close checks. Older peers ignore it in
// `Request::Close` and `Reply::CloseForward`, or reject it in `WorkerAction::Close`.
// 14: `CloseCheck` compares a satellite worktree against a base fetched by the main host (#2843).
pub const PROTOCOL: u32 = 14;

/// Start of the refusal of an [`Request::Instruct`] while the worker's input line holds text a
/// human typed and did not send; the app recognises the case by it.
pub const HALF_TYPED: &str = "the input line holds unsent text";

/// What a soft pause tells the agent (#884): finish the current step, then wait.
pub const HOLD_INSTRUCTION: &str = "Gitoodo: please pause. Finish the step you are on, then stop and wait; do not start anything new until you are told to continue.";

/// What resuming tells the agent (#884).
pub const RESUME_INSTRUCTION: &str = "Gitoodo: continue where you left off.";

/// Longest instruction in characters; a longer text belongs in the issue.
pub const MAX_INSTRUCTION: usize = 4000;

/// The single line an instruction reaches the agent as: line breaks and tabs become spaces,
/// other control characters go (no Enter, Esc or Ctrl key can hide in it), surrounding blanks are
/// trimmed. `None` when nothing is left or it is longer than [`MAX_INSTRUCTION`].
#[must_use]
pub fn instruction_line(text: &str) -> Option<String> {
    let line: String = text
        .chars()
        .filter_map(|c| match c {
            '\r' | '\n' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let line = line.trim();
    (!line.is_empty() && line.chars().count() <= MAX_INSTRUCTION).then(|| line.to_owned())
}

/// How long a satellite worker may go unclaimed while a claiming main host polls before the
/// satellite ends it as an orphan ([`Request::Claim`]): as long as a local worker host waits for
/// the next dispatcher (`handover::ORPHAN_SECS`), long enough for any update or restart.
pub const CLAIM_ORPHAN_SECS: u64 = 15 * 60;
/// A main host counts as present for the orphan rule while its last claim is this recent (about
/// six polls).
pub const CLAIM_PRESENT_SECS: u64 = 2 * 60;

/// A stable id of one main host's dispatcher for the satellites ([`Request::Claim`],
/// `Request::Spawn::owner`): its machine name and a short hash of its state folder, so two
/// dispatchers on one machine (a test instance) differ and a restart keeps the id.
#[must_use]
pub fn main_host_id(machine: &str, state_dir: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(state_dir.to_string_lossy().as_bytes());
    let short: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("{machine}-{short}")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    /// A managed local worker uses its parent's credentials for its assigned task only.
    Worker {
        capability: WorkerCapability,
        issue: String,
        cwd: PathBuf,
        action: WorkerAction,
    },
    /// `gitoodo ask`: the worker waits for a human; stop it and free its slot.
    Park { issue: String },
    /// Steering from the overview (#352): end the worker for good. No restart; the lease is
    /// released and the issue is flagged for a human, so it is not dispatched again by itself.
    Stop { issue: String },
    /// Steering from the overview (#352): kill the worker and start it again in the same
    /// worktree. Counts as a restart.
    Restart { issue: String },
    /// An instruction for a running worker (#883): `text` goes into the agent's terminal as one
    /// line and is sent with Enter, without taking the session over and without touching the
    /// forge. Refused while a human left unsent text in the input line ([`HALF_TYPED`]).
    Instruct { issue: String, text: String },
    /// Soft pause of a running worker (#884): the agent is told to finish the step it is on and
    /// then wait; the dispatcher keeps its lease and slot and does not take the quiet for a hang.
    Hold { issue: String },
    /// Ends a soft pause (#884): the agent is told to carry on, the hang watch starts again.
    Resume { issue: String },
    /// Cancels a worker (#884): the process ends, the lease is released and the issue goes back
    /// into the queue, without a flag for a human.
    Cancel { issue: String },
    /// A Claude hook fired inside the worker (`gitoodo hook <event>`).
    /// `usage` is the `rate_limits` of the status line JSON, when the hook had any.
    Hook {
        issue: String,
        event: HookEvent,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<Snapshot>,
        /// Claude Code's own cost of the session so far (`cost.total_cost_usd` of the status
        /// line) in millionths of a US dollar (#1713); older peers send none and ignore it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost_micros: Option<u64>,
        /// What the hook's input said beyond the event (`agent::hook_payload`): background work
        /// still running, the agent's last message, why a turn failed, how the session started
        /// or ended. Older peers send none and ignore it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<Box<crate::agent::hook_payload::HookDetail>>,
    },
    /// Running workers.
    List,
    /// Usage limits, lock state, worker and queue counts of this host's Claude login.
    Status,
    /// Main dispatcher only: wait for a sleeping desktop host before opening SSH to it.
    WakeDesktop { host: String },
    /// The queue waits the dispatcher measured and when it ran (#483), answered with
    /// [`Reply::QueueWaits`]; older dispatchers answer with an error.
    QueueWaits,
    /// "Resume now" for an agent paused at its usage limit: ask its usage source again at once
    /// (at most once a minute, never against the source's own wait) and answer with the
    /// [`Reply::Status`] after that query. When the limit is gone, new workers start again.
    Recheck { agent: crate::agent::AgentKind },
    /// "Check the machines again" for an issue that waits for a command (the app): the
    /// dispatcher forgets the workers' hand-backs of missing commands, probes this computer at
    /// its next round and the worker machines with their next polls. Answered with [`Reply::Ok`]
    /// at once; only the app's own dispatcher gets it, never a satellite.
    RecheckTools,
    /// Stream the terminal of `issue`. Read-only unless `interactive` is set (older clients that
    /// omit it, such as previews, only watch); `gitoodo attach` sets it. `sizing` (#869): a full
    /// read-only view whose size the worker's terminal follows, so the agent draws for the space
    /// it is shown in; it still cannot type. Previews never set it.
    Attach {
        issue: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        interactive: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        sizing: bool,
    },
    /// Satellite handshake: the caller's version; answered with [`Reply::Hello`].
    Hello { version: String },
    /// Main host to satellite: end the service so the next connection starts the installed
    /// (updated) binary. Only while no worker runs there: answered with [`Reply::Ok`] before the
    /// service ends, else with [`Reply::Error`] naming the running workers. Older satellites do
    /// not know it.
    RestartService,
    /// Main host to satellite (`gitoodo host remove`, #2536): the satellite acknowledges the
    /// removal with [`Reply::Ok`]. Satellites with a registration-based sleep lock release it.
    Retire,
    /// Main host to satellite: start a worker (after creating its worktree when `prepare` is set).
    Spawn {
        issue: String,
        worker: String,
        program: String,
        args: Vec<String>,
        cwd: String,
        env: Vec<(String, String)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prepare: Option<Prepare>,
        /// Branch and base for a restart in an existing satellite worktree.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        assignment: Option<(String, String)>,
        /// The agent of the worker step when it is not Claude Code (#442): the satellite finds
        /// and checks its own installation and starts it with the clean environment; `program`
        /// is then only the program name. Older main hosts omit it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<crate::agent::AgentKind>,
        /// Run ID of the issue attempt (#749): the satellite's log lines and the worker's
        /// `GITOODO_RUN_ID` carry it. Older main hosts omit it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
        /// Whether the repository allows the worker sub-agents (#952): without, the satellite
        /// ends another agent session the worker starts from its shell. Older main hosts omit
        /// it; their workers are only watched.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub_agents: Option<bool>,
        /// The main host that starts the worker ([`main_host_id`]): only that main host's claims
        /// keep it, and only that one's absence of a claim ends it ([`Request::Claim`]). Older
        /// main hosts omit it; their workers are never ended as orphans.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        /// A restart that picks the worker's own agent session in its worktree up again (after
        /// an update of the machine or a switch of the account) instead of starting over with
        /// the brief: the satellite finds the session itself ([`Resume`]). Older main hosts omit
        /// it; older satellites ignore it and start with the brief in the kept worktree.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resume: Option<Resume>,
    },
    /// Main host to satellite (#749, `gitoodo trace`): the satellite's own log lines of one run
    /// or issue, answered with [`Reply::TraceLines`]. Read-only; the lines are already redacted.
    TraceLines {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue: Option<String>,
    },
    /// Main host to satellite (#2558): the satellite's own warn and error lines written after
    /// `since_ms` (Unix milliseconds), answered with [`Reply::LogLines`]; the main host mirrors
    /// them ([`crate::logging::mirror`]). Read-only; the lines are already redacted.
    LogLines { since_ms: i64 },
    /// Main host to satellite (#391): bring the branch checked out in `cwd` up to date with
    /// `base` and push it with the satellite's own git credentials (it holds no token). The push
    /// only replaces `expected_head`. Answered with [`Reply::BranchUpdated`].
    UpdateBranch {
        issue: String,
        cwd: String,
        base: String,
        branch: String,
        expected_head: String,
        kind: UpdateKind,
        /// The main host sent the base with [`Request::CopyReceive`] just before: the satellite
        /// neither fetches nor pushes, it updates the branch on `origin/<base>` as it is in its
        /// copy and answers with the new commits as a bundle the main host pushes. Older main
        /// hosts omit it (the satellite then fetches and pushes with its own git access).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        via_host: bool,
    },
    /// Main host to satellite: what the satellite's copy at `clone` (as in [`Prepare::clone`])
    /// holds, answered with [`Reply::CopyState`]. Older satellites answer `bad request` (see
    /// [`crate::satellite_copy::outdated`]).
    CopyState { clone: String },
    /// Main host to satellite: bring the copy at `clone` to `refs` (only `refs/remotes/origin/…`)
    /// with the main host's objects; the satellite needs no forge access. With `size` > 0, exactly
    /// that many bytes of a git bundle follow as [`crate::satellite_copy::CopyChunk`] lines
    /// (each below [`crate::satellite_copy::MAX_CHUNK_LINE`]); `sha256` is their checksum.
    /// `remove` names tracking refs that no longer exist on the forge. `origin` is the
    /// credential-free forge address the copy keeps as its `origin`. Answered with [`Reply::Ok`];
    /// after an error the satellite closes the connection.
    CopyReceive {
        clone: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<String>,
        refs: Vec<crate::satellite_copy::CopyRef>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remove: Vec<String>,
        size: u64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        sha256: String,
    },
    /// Main host to satellite: the local inputs of the worker that starts in the worktree `cwd`
    /// (as in [`Request::Spawn`], `~/…`), sent before the spawn (`docs/orchestrator/inputs.md`).
    /// Exactly `size` bytes of a [`crate::inputs::archive`] follow as
    /// [`crate::satellite_copy::CopyChunk`] lines; `sha256` is their checksum. The satellite stages
    /// them and places them once the worktree exists. Answered with [`Reply::Ok`]; after an error
    /// the satellite closes the connection. Older satellites answer `bad request`.
    InputsReceive {
        cwd: String,
        size: u64,
        sha256: String,
    },
    /// Main host to satellite: stop the worker of `issue`.
    Kill { issue: String },
    /// Main host to satellite: turn the connection into a stream of [`Reply::AskForward`] lines;
    /// the main host answers each with [`Request::AskDone`]. With `rejoin` (#2541) the satellite
    /// also sends [`Reply::Rejoin`] when its computer woke or joined a network; older satellites
    /// ignore the field and older main hosts leave it out.
    Subscribe {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        rejoin: bool,
    },
    /// Main host to satellite (#1259): the main host's agent sign-ins for agents whose own
    /// sign-in does not work there ([`crate::agent::login_transfer`]), and the agents whose
    /// transferred sign-in it removes (`revoke`). A grant replaces the one held for its agent.
    /// The satellite uses one only while its own sign-in of that agent does not work, keeps the
    /// Claude Code token in memory only, and answers with [`Reply::Ok`]. Older satellites answer
    /// with an error. The values never appear in a log: [`crate::agent::login_transfer::Secret`]
    /// prints as `***`.
    Logins {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        grants: Vec<crate::agent::login_transfer::Grant>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        revoke: Vec<crate::agent::AgentKind>,
    },
    /// Main host to satellite: workers that ended on their own since the last report (drained)
    /// and how long each running worker has been silent; answered with [`Reply::Report`].
    Report,
    /// Main host to satellite, after each [`Request::Report`]: the issues of the workers this
    /// main host's dispatcher owns (it supervises them and holds their leases; all of them, not
    /// only those of this satellite, so a renamed satellite loses nothing). `owner` is the main
    /// host's [`main_host_id`]. A worker its own owner keeps claiming without naming it for
    /// [`CLAIM_ORPHAN_SECS`] is an orphan: the satellite saves its work and ends it, so its slot
    /// frees up. Another main host's claims never touch it, and a worker without an owner (started
    /// by an older main host) is never an orphan. Satellites that do not know the request answer
    /// with an error; main hosts that never send it leave every worker alone.
    Claim {
        issues: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
    /// Worker to its satellite (`gitoodo ask` on a satellite): post `block` as a question. The
    /// satellite forwards it to the main host, which holds the token; the satellite never does.
    Ask { issue: String, block: String },
    /// Main host to satellite on a subscription: the forwarded question `id` was posted
    /// (`error` is `None`) or failed.
    AskDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Worker to its satellite (`gitoodo worker push|pr` on a satellite, #582): deliver the
    /// worker's branch through the main host, which holds the forge token. With `pr` the main host
    /// also opens the pull request that closes the issue.
    Deliver {
        issue: String,
        #[serde(default)]
        pr: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        /// `gitoodo worker pr --replace` (#1644): replace the forge's branch once a person
        /// approved it on the issue. Sent only when set, so an older satellite service reads
        /// every other delivery as before.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replace: bool,
        /// `gitoodo worker pr --replies` (#1567): the worker's answers to the review points, a
        /// JSON list the main host posts after the push. Sent only when set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replies: Option<String>,
        /// Run ID of the calling worker process (`GITOODO_RUN_ID`, #2345), so the satellite
        /// refuses a late request once another run took the issue's slot instead of stamping the
        /// successor's run ID onto it. Omitted by older worker binaries.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
    },
    /// Main host to satellite on a subscription: the forwarded delivery `id` is done (`message`, a
    /// token-free summary) or failed (`error`).
    DeliverDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Main host to satellite (#771): scan its clones and worktree root for Gitoodo's worktrees
    /// and branches, answered with [`Reply::HygieneFound`]. Paths as configured (`~/…`); the
    /// satellite remembers them for its own reconcile rounds.
    HygieneScan { scope: HygieneScope },
    /// Main host to satellite (#771): carry out the main host's decisions on a fresh scan,
    /// answered with [`Reply::HygieneDone`]. Worktrees of running workers are never touched.
    HygieneApply {
        scope: HygieneScope,
        orders: Vec<crate::hygiene::engine::Order>,
    },
    /// Main host to satellite (#886): commit the unsaved work of leftover `id` and send its branch
    /// as a git bundle, answered with [`Reply::HygieneBundled`]. The satellite holds no token; the
    /// main host pushes the backup branch and then orders the removal. A worker's worktree is
    /// refused.
    HygieneBundle { scope: HygieneScope, id: String },
    /// Main host to satellite (#1680): the person confirmed the satellite's suggestion `id`
    /// (`disk::Report::suggestions`). The satellite checks once more that it still is one
    /// (there, rested, the build output it was, used by nothing) and starts its removal: answered
    /// with [`Reply::Ok`] once it started, with [`Reply::Error`] and a short reason when it is
    /// no suggestion any more. The outcome and the bytes freed come with its next reports
    /// (`disk::Report::removals`). The protocol stays: only a satellite that offered suggestions
    /// is asked, and older ones offer none.
    SuggestionRemove { scope: HygieneScope, id: String },
    /// Worker to its satellite (`gitoodo worker needs` on a satellite): the worker cannot do its
    /// issue without `tools`, commands this machine lacks. The satellite ends the worker and
    /// reports the need with its exit ([`ExitInfo::needs`]); the main host labels the issue and
    /// places it on a machine that has them (`machine_tools`). With `data` instead it lacks local
    /// files only the main host has (`docs/orchestrator/inputs.md`): the issue goes there. With
    /// `desktops` it needs test desktops only the main host reaches (`needs --desktop`): the
    /// issue goes there as well. With `resource` it waits for a shared resource someone else
    /// holds (`needs --resource`): the main host holds the issue for a pause, on any machine.
    Needs {
        issue: String,
        #[serde(default)]
        tools: Vec<String>,
        #[serde(default)]
        reason: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        data: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        desktops: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource: Option<crate::resource_wait::ResourceNeed>,
    },
    /// Local `gitoodo worker input` to the satellite service: the worker of `issue` asks for a
    /// local input (`path`, as an issue would name it) the main host has. The satellite forwards
    /// it ([`Reply::InputForward`]); the main host sends the files ([`Request::InputsReceive`])
    /// and confirms with [`Request::InputDone`]; the satellite places them in the worktree and
    /// answers with [`Reply::Delivered`].
    Input { issue: String, path: String },
    /// Main host to satellite on a subscription: the forwarded input request `id` was sent
    /// (`message`, which files) or refused (`error`).
    InputDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Local `gitoodo worker test-run` to the satellite service (#2083): the worker of `issue`
    /// asks for an approved test run of `commit` (as it named it) with the repository's test
    /// account, or ends its run (`stop`). The satellite resolves the commit in the worktree and
    /// asks the main host ([`Reply::TestRunForward`]), which checks the approval and answers with
    /// [`Request::TestRunDone`]; the satellite then builds and starts the run itself
    /// (`crate::test_run`) and answers with [`Reply::Delivered`].
    TestRun {
        issue: String,
        #[serde(default)]
        commit: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stop: bool,
    },
    /// Main host to satellite on a subscription: the test run `id` is approved (`grant`, the
    /// test account and its token, for the started processes only) or refused (`error`).
    TestRunDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grant: Option<crate::test_run::TestGrant>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Local `gitoodo worker resolved` to the satellite service: the resolver run of `issue`
    /// reports its outcome (`docs/orchestrator/resolver.md`). The satellite ends the run and
    /// reports the outcome with its exit ([`ExitInfo::resolved`]); the main host records it.
    Resolved {
        issue: String,
        reason: String,
        #[serde(default)]
        requeue: bool,
        /// The base's commit that already does what the issue asks (#1574); absent from older
        /// versions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        obsolete: Option<String>,
    },
    /// Local `gitoodo worker context` to the satellite service: the assigned context of the
    /// worker's `issue`. The satellite asks the main host, which reads the forge with its own
    /// token ([`Reply::ContextForward`]), and answers with [`Reply::Context`].
    Context { issue: String },
    /// Linked items for the worker assigned to `issue`.
    Read { issue: String, refs: Vec<String> },
    /// The main host's response to a lease-checked read.
    ReadDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Main host to satellite on a subscription: the context of the forwarded request `id`
    /// (`context`, the JSON text `gitoodo worker context` prints) or why it failed (`error`).
    ContextDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Local `gitoodo worker close` to the satellite service (#1816, #1880): the worker of
    /// `issue` checked its umbrella issue, or found nothing to change, and closes it with
    /// `summary`. The satellite asks the main host
    /// ([`Reply::CloseForward`]), which authorizes it against the lease and closes the issue with
    /// its own token, and answers with [`Reply::Delivered`]; the worker is ended then.
    Close {
        issue: String,
        summary: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        already_delivered: bool,
    },
    /// The main host asks the satellite to check its worker against the freshly fetched commit.
    CloseCheck { issue: String, base_head: String },
    /// Main host to satellite on a subscription: the forwarded close `id` is done (`message`, a
    /// token-free summary) or refused (`error`).
    CloseDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Local `gitoodo worker remember|dispute` to the satellite service (#2073): the worker of
    /// `issue` proposes a memory entry or disputes one. The memory is the main host's: the
    /// satellite forwards it ([`Reply::MemoryForward`]) and answers with [`Reply::Delivered`].
    Memory {
        issue: String,
        memory: crate::memory::learn::WorkerMemory,
    },
    /// Main host to satellite on a subscription: the forwarded memory request `id` was carried
    /// out (`message`) or refused (`error`).
    MemoryDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Local `gitoodo worker follow-up` to the satellite service: the worker of `issue` proposes
    /// a follow-up issue (spec 8.3). Only the main host can create it on the forge: the satellite
    /// forwards it ([`Reply::FollowUpForward`]) and answers with [`Reply::Delivered`]; the
    /// worker goes on.
    FollowUp {
        issue: String,
        title: String,
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// The worker's estimate of the work (`s`, `m`, `l`, #2534); older workers send none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<String>,
        /// `--repo` (#2683): another repository Gitoodo manages with the same account, where the
        /// issue goes; none for the worker's own repository.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<String>,
    },
    /// Local `gitoodo worker split` to the satellite service (#1012): the worker of `issue`
    /// splits it by `plan` (the plan file's JSON text). The satellite forwards it
    /// ([`Reply::SplitForward`]) and answers with [`Reply::Delivered`]; the worker is ended then.
    Split { issue: String, plan: String },
    /// Local `gitoodo worker blocked` to the satellite service: the worker of `issue` records
    /// that it waits for the issues `on`, with `reason`. The satellite forwards it
    /// ([`Reply::BlockedForward`]) and answers with [`Reply::Delivered`]; the worker is ended
    /// then.
    Blocked {
        issue: String,
        on: Vec<String>,
        reason: String,
    },
    /// Main host to satellite on a subscription: the forwarded follow-up, split or dependency
    /// `id` is done (`message`, what the worker reads) or refused (`error`, a worker-readable
    /// reason).
    ForwardDone {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Main host to satellite: which of `names` this machine has where a worker looks
    /// (`machine_tools::probe`), answered with [`Reply::Tools`]. Older satellites refuse it; their
    /// commands are unknown.
    Tools { names: Vec<String> },
    /// Main host to satellite ("carry my setup", [`crate::carry`]): what the satellite holds of
    /// `source`'s carried setup, answered with [`Reply::SetupState`]. `source` is the main host's
    /// [`main_host_id`]. Older satellites refuse it; nothing is carried to them.
    SetupState { source: String },
    /// Main host to satellite: one part of a carried file's content (`data` base64, at most
    /// [`crate::carry::BLOB_PART`] raw bytes), in order from `offset` 0; `last` closes it and has
    /// the satellite check it against `sha256`. Answered with [`Reply::Ok`].
    SetupBlob {
        source: String,
        sha256: String,
        offset: u64,
        data: String,
        #[serde(default)]
        last: bool,
    },
    /// Main host to satellite: apply the carried manifest held as content `manifest`
    /// (rebuilds the carried tree; files no longer listed go). `prefer` lets the carried setup win
    /// over the machine's own. Answered with [`Reply::SetupState`].
    SetupCommit {
        source: String,
        manifest: String,
        #[serde(default)]
        prefer: bool,
    },
    /// Main host to satellite: credentials the carried setup references, kept in the machine's
    /// system store (`revoke` removes ids). Values print as `***`. Answered with
    /// [`Reply::SetupState`].
    SetupCredentials {
        source: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        grants: Vec<crate::carry::CredentialGrant>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        revoke: Vec<String>,
    },
    /// Main host to satellite: remove everything carried from `source`, credentials included
    /// (switched off, machine removed). Answered with [`Reply::Ok`].
    SetupDrop { source: String },
    /// Main host to satellite ("files for worker machines", [`crate::satellite_files`]): the
    /// files the person chose, each with its path below the home folder, hash and size. The
    /// satellite removes the copies it placed for `source` that are no longer listed (a copy
    /// changed there since stays) and answers with [`Reply::FilesState`]: which files it holds,
    /// which wait for their content, and which are in conflict with a file of its own, and the
    /// copies it left in place until the person dismisses them (`dismiss`, paths below the home
    /// folder). Older satellites refuse it; nothing goes to them.
    FilesSync {
        source: String,
        #[serde(default)]
        files: Vec<crate::satellite_files::Wanted>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        dismiss: Vec<String>,
    },
    /// Main host to satellite: one part of a listed file's content (`data` base64, at most
    /// [`crate::satellite_files::PART`] raw bytes), in order from `offset` 0. The `last` part
    /// has the satellite check it against `sha256` and `size` and place it, if its place still
    /// waits for it; answered with [`Reply::FilesState`] for that file, earlier parts with
    /// [`Reply::Ok`]. The content never appears in a log (`Chunk` prints its length only).
    FilesBlob {
        source: String,
        rel: String,
        sha256: String,
        size: u64,
        offset: u64,
        data: crate::satellite_files::Chunk,
        #[serde(default)]
        last: bool,
    },
    /// Main host to satellite: remove every copy placed for `source` (machine removed from the
    /// list); copies changed there since stay. Answered with [`Reply::FilesState`].
    FilesDrop { source: String },
    /// The app to its own dispatcher, never to a satellite: the person dismissed the note that
    /// `paths` (below the home folder) were left in place on worker machine `host`. The next
    /// check of that machine passes it on (`FilesSync.dismiss`); answered with [`Reply::Ok`].
    FilesDismiss { host: String, paths: Vec<String> },
}

/// Where a satellite looks for Gitoodo's worktrees (#771).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HygieneScope {
    pub clone_root: String,
    pub worktree_root: String,
    pub branch_prefix: String,
    /// The one global branch of older main hosts. Since #2712 each repository has its own
    /// target ([`Self::bases`]); newer main hosts leave this empty, which an older satellite
    /// reads as "nothing is known to be merged" and removes nothing.
    pub base_branch: String,
    /// The target branch per repository (`owner/name`, the clone's path below the clone root),
    /// as the main host determined it (#2712). A clone without an entry is judged against what
    /// it records as the remote's default branch.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bases: std::collections::BTreeMap<String, String>,
    /// The disk guard's limits (#970), so a satellite holds its disk to the user's settings:
    /// since #1809 what "Für dich frei halten" amounts to (`DispatchConfig::disk_guard`), so an
    /// older satellite follows it too; absent from older main hosts (automatic applies).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_free_disk_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_free_disk_percent: Option<u8>,
    /// The floor a file from before #1809 keeps (`disk::Guard::floor_mb`, `floor_percent`);
    /// absent without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_free_floor_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_free_floor_percent: Option<u8>,
    /// The automatic cleanup as the user set it on the main host (#1675), so a satellite cleans
    /// by the same choices; absent from older main hosts (the satellite's own settings apply,
    /// by default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<CleanupScope>,
    /// The issues the main host holds as it sends the scope (#1675): a lease, work it still
    /// tracks, the person's own session. A satellite's worktree of one of them is in use even
    /// without a worker there, so its build output stays. `None` (an older main host, an
    /// unreadable lease file): unknown, so no worktree without a worker counts as ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Vec<String>>,
}

/// The user's settings of the automatic cleanup a satellite follows (#1675,
/// `autoclean::status::Settings`). Items go by name, so an item one side does not know is
/// skipped instead of failing the whole request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CleanupScope {
    /// The automatic cleanup is switched off as a whole.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// Folders never to touch (G7), as the user picked them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// Items switched off, by their names (`autoclean::Item`, `snake_case`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
}

impl CleanupScope {
    /// What the main host sends for `settings`.
    #[must_use]
    pub fn of(settings: &crate::autoclean::status::Settings) -> Self {
        Self {
            disabled: settings.disabled,
            exclude: settings
                .exclude
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            off: settings
                .off
                .iter()
                .filter_map(|i| match serde_json::to_value(i) {
                    Ok(serde_json::Value::String(name)) => Some(name),
                    _ => None,
                })
                .collect(),
        }
    }

    /// The settings a satellite cleans by. Names it does not know are left out; the finished
    /// worktrees a satellite removes on the main host's word, never by itself.
    #[must_use]
    pub fn settings(&self) -> crate::autoclean::status::Settings {
        crate::autoclean::status::Settings {
            disabled: self.disabled,
            exclude: self
                .exclude
                .iter()
                .filter(|p| !p.trim().is_empty())
                .map(std::path::PathBuf::from)
                .collect(),
            off: self
                .off
                .iter()
                .filter_map(|name| {
                    serde_json::from_value(serde_json::Value::String(name.clone())).ok()
                })
                .collect(),
            remove_safe_worktrees: false,
            // A satellite keeps no repositories of the user's.
            repo_build_when_short: false,
            session_build_idle_hours: None,
        }
    }
}

/// How a restarted worker picks its agent session up again ([`Request::Spawn`]'s `resume`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    /// Unix seconds of the run's last start: a session the agent wrote in the worktree since
    /// then is the worker's own.
    pub since: i64,
}

/// Worktree the satellite creates before it starts a worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prepare {
    /// The satellite's own copy of the repository ([`crate::orchestration::dispatch::satellite::clone_path`]),
    /// `~` for the satellite's home; never a path of the main host.
    pub clone: String,
    pub base: String,
    pub branch: String,
    /// The repository's address without any credential: a missing copy is cloned from it with the
    /// satellite's own git access. The main host's token never goes to a satellite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The main host has just sent the copy ([`Request::CopyReceive`]): the satellite neither
    /// clones nor fetches, and a worker branch that exists on the forge (`origin/<branch>`) is
    /// checked out as it is there. Older main hosts omit it (the satellite then uses its own git
    /// access as before).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub synced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookEvent {
    /// The status line was drawn: the session is alive.
    StatusLine,
    /// The session finished its turn.
    Stop,
    /// The turn ended with an API error (usage limit, overload).
    StopFailure,
    /// The agent works (a prompt was submitted or a tool call finished; Codex, #934; Claude Code,
    /// #1427).
    Activity,
    /// A tool call started (#1427): the agent works until its end, however silent the tool is.
    ToolStart,
    /// A tool call ended (#1427).
    ToolEnd,
    /// The agent waits for a person in its session: a permission prompt or a question (#1427).
    NeedsYou,
    /// The agent's session came up (`source`: a fresh start, a resume, …): proof the start
    /// worked. An older dispatcher refuses the request, which the hook ignores.
    SessionStart,
    /// The agent's session ended (`reason`).
    SessionEnd,
    /// A sub-agent started; one in the background works on after the turn's end.
    SubagentStart,
    /// A sub-agent finished; its input lists the background work still running.
    SubagentStop,
}

impl HookEvent {
    /// Parses the argument of `gitoodo hook`.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "status-line" | "statusline" => Some(Self::StatusLine),
            "stop" => Some(Self::Stop),
            "stop-failure" => Some(Self::StopFailure),
            "activity" => Some(Self::Activity),
            "tool-start" => Some(Self::ToolStart),
            "tool-end" => Some(Self::ToolEnd),
            "needs-you" => Some(Self::NeedsYou),
            "session-start" => Some(Self::SessionStart),
            "session-end" => Some(Self::SessionEnd),
            "subagent-start" => Some(Self::SubagentStart),
            "subagent-stop" => Some(Self::SubagentStop),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerInfo {
    /// The model and rule actually used for this session (#2319).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_choice: Option<crate::agent::issue_model::Choice>,
    pub issue: String,
    pub worker: String,
    pub host: String,
    pub restarts: u32,
    /// The worker's coding agent; absent from older dispatchers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::AgentKind>,
    /// Unix seconds of the worker's (latest) start; absent from older dispatchers. The sidebar
    /// shows how long a worker runs (#723).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    /// Paused softly (#884): the agent finishes its step and waits until it is resumed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// Paused because the disk is almost full (#970): its processes wait and go on once space
    /// is back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disk_paused: bool,
    /// The agent's login hit its usage limit while this worker ran: it waits and gets
    /// "continue" at the reset by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limited: bool,
    /// When that limit is expected to reset (unix seconds); absent while it is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited_until: Option<i64>,
    /// The agent ended its turn without a pull request, question or split and waits at its
    /// prompt, here because a person typed into the session lately (Gitoodo leaves it alone).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub idle: bool,
    /// What the agent does right now, from its hooks or its terminal (#1427); absent before its
    /// first signal and from older dispatchers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<crate::agent::live::Live>,
    /// The session's screen shows a connection to the local network that failed the way a closed
    /// macOS local-network permission does (#2682, [`crate::local_network_loss`]); only on macOS.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub network_lost: bool,
}

/// A worker on a satellite ended on its own (not killed by the main host).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitInfo {
    /// The main host confirmed this run's pull request delivery.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delivered: bool,
    /// The CLI exited on a model refusal; the main host retries with the worker model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub model_refused: bool,
    pub issue: String,
    pub code: Option<u32>,
    /// Run ID of the worker (#749); absent from older satellites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    /// When the worker ended, on the satellite's clock (RFC 3339, milliseconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The satellite ended the worker itself after an idle turn, its work saved and delivered
    /// to the branch first; absent for every other end and from older satellites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<RunEnding>,
    /// The worker handed the issue back because this machine lacks commands it needs
    /// ([`Request::Needs`]); absent for every other end and from older satellites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<ToolNeed>,
    /// The resolver run reported its outcome there ([`Request::Resolved`]); absent for every
    /// other end and from older satellites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<ResolverReport>,
    /// The first error line of a worker that failed right after its start
    /// (`fault::early_exit_line`); absent for every other end and from older satellites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_line: Option<String>,
}

/// What one run on a satellite used so far (#1859), read there from the agent's session logs
/// with the main host's readers (`agent_spend::read_tokens`), with the billing of the agent's
/// login there ([`crate::agent_spend::RunSpend::billing`]; `machine` is left out, the main host
/// knows the satellite's name). The satellite repeats a run's latest reading for a while after
/// its end; the main host keeps one entry per run, so a repeat counts once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpendReport {
    /// The main host the run belongs to ([`main_host_id`]); absent for a worker an older main
    /// host started. Another main host's runs are not recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub spend: crate::agent_spend::RunSpend,
}

/// A resolver run's outcome on a satellite (`gitoodo worker resolved`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolverReport {
    pub reason: String,
    #[serde(default)]
    pub requeue: bool,
    /// The base's commit that already does what the issue asks (#1574).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obsolete: Option<String>,
}

/// Commands a worker needs and its machine lacks (`gitoodo worker needs`, `machine_tools`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolNeed {
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Local files the worker lacks instead of commands (`gitoodo worker needs --data`): the
    /// issue goes to the main host, which has them, and never gets a `tool:` label.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<String>,
    /// Test desktops the worker's machine cannot reach (`gitoodo worker needs --desktop`): the
    /// issue goes to the main host, which reaches every test desktop over SSH. An older main
    /// host ignores the field and, finding neither commands nor data, sends the issue there too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub desktops: Vec<String>,
    /// A shared resource someone else holds (`gitoodo worker needs --resource`,
    /// [`crate::resource_wait`]), instead of commands, files or desktops: the issue waits and goes
    /// on from its branch, on any machine. An older main host ignores the field and, finding
    /// neither commands nor data, sends the issue to itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<crate::resource_wait::ResourceNeed>,
}

/// Why a worker that sat idle at its prompt without a result was ended (on a satellite, see
/// [`ExitInfo::ended`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunEnding {
    /// Its login is at the usage limit and the reset is far off: the slot is freed, the issue
    /// goes back into the queue and goes on from its branch later.
    Limited,
    /// Reminded once and idle again: the issue stalls with "no result".
    Idle,
}

/// Seconds since the last terminal output of a running satellite worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SilentInfo {
    pub issue: String,
    pub secs: u64,
    /// The worker sat silent that long at a screen it cannot pass alone (sign-in, a start
    /// confirmation), read off its terminal there; the main host stops it and gives the issue
    /// to another machine. Absent from older satellites and while the screen shows none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<crate::stall::StallCause>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    Worker {
        result: serde_json::Value,
    },
    Ok,
    Workers {
        workers: Vec<WorkerInfo>,
    },
    Status {
        // Boxed: the status is by far the largest reply.
        status: Box<DispatcherStatus>,
    },
    Error {
        message: String,
    },
    /// Answer to [`Request::QueueWaits`].
    QueueWaits {
        history: crate::metrics::queue_wait::History,
    },
    /// Answer to [`Request::Hello`].
    Hello {
        version: String,
        os: String,
        cores: u32,
        free_memory_mb: u64,
        workers: u32,
        /// The build the satellite runs (`build_id::running`, SHA-256 of its executable); absent
        /// from older satellites, which therefore count as outdated next to a build that has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        build: Option<String>,
        /// Its processor (`std::env::consts::ARCH`); absent from older satellites.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arch: Option<String>,
        /// Another build installed over the running one (an update), which the service takes up
        /// once no worker runs there; absent while none is waiting, and from older satellites.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        installed: Option<String>,
        /// The Git commit the satellite was built from (`build_id::commit`, #1465): compared
        /// across systems, where the builds cannot be. Absent from older satellites and builds
        /// without Git metadata.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
        /// The satellite's [`PROTOCOL`]: with the same one, a satellite of another build serves
        /// every request this one sends (#1465). Absent from older satellites.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        protocol: Option<u32>,
        /// Its network cards with an IPv4 and a MAC address (#2539): the main host keeps the one
        /// it reached the machine on, to wake it with Wake-on-LAN. Absent from older satellites.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        nics: Vec<crate::wake_on_lan::Nic>,
    },
    /// Answer to [`Request::UpdateBranch`]; a failure (no credential, lost lease, dirty
    /// worktree) comes as [`Reply::Error`] with a readable, token-free reason.
    BranchUpdated {
        outcome: UpdateOutcome,
        /// With `via_host`: the updated branch's commits beyond `origin/<base>` as a base64 git
        /// bundle, which the main host pushes with its own token.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle: Option<String>,
    },
    /// Answer to [`Request::CopyState`]: whether the copy exists, whether it is a partial clone
    /// (it then gets a full bundle), its `refs/remotes/origin/…` heads and the address its
    /// `origin` has (#1424: a copy with the same heads and address needs no
    /// [`Request::CopyReceive`]; `None` from older satellites, which always get one).
    CopyState {
        exists: bool,
        #[serde(default)]
        partial: bool,
        #[serde(default)]
        refs: Vec<crate::satellite_copy::CopyRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<String>,
    },
    /// Answer to [`Request::Report`].
    Report {
        exits: Vec<ExitInfo>,
        silent: Vec<SilentInfo>,
        #[serde(default)]
        providers: Vec<crate::orchestration::dispatch::pool::ProviderUsage>,
        /// The satellite's clock when it answered (RFC 3339, milliseconds; #749): the main host
        /// logs it with its own receive time, so traces can correct the clock skew.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<String>,
        /// The satellite's own disk (#970); absent from older satellites.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        disk: Option<crate::hygiene::disk::Report>,
        /// Transferred sign-ins it holds (#1259), by stamp only; absent from older satellites.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        logins: Vec<crate::agent::login_transfer::Held>,
        /// The satellite's own time zone (IANA name): a time its agents write without a zone
        /// (the reset of a usage limit) is that machine's; absent from older satellites.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// What its runs used (#1859): the runs still going every ten minutes, an ended run's
        /// last reading for a while after its end. Absent from older satellites, whose spend the
        /// main host cannot count (the app says so).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        spend: Vec<SpendReport>,
        /// How each agent's login there is billed (#1859); absent from older satellites, which
        /// is how the main host tells that one reports no spend.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billing: Option<Vec<crate::agent_spend::billing::AgentBillingInfo>>,
        /// What its agents offer, as it read them itself (the Codex model list and version): the
        /// main host starts its workers with a model that machine has. Absent from older
        /// satellites and until the first read there; those run the agent's own default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agents: Option<Vec<crate::agent::machine_model::AgentOffer>>,
    },
    /// Answer to [`Request::TraceLines`]: raw JSON lines of the satellite's log, oldest first,
    /// capped; `truncated` when older lines were left out.
    TraceLines {
        lines: Vec<String>,
        #[serde(default)]
        truncated: bool,
    },
    /// Answer to [`Request::LogLines`]: raw JSON lines, oldest first, capped; `more` when newer
    /// ones are left for the next pull.
    LogLines {
        lines: Vec<String>,
        #[serde(default)]
        more: bool,
    },
    /// On a subscription that asked for it (#2541): the satellite's computer woke from sleep or
    /// joined a network, so the main host looks at it again now instead of at its next poll.
    Rejoin {
        reason: crate::rejoin::Reason,
    },
    /// On a subscription: a worker of the satellite asks a question the main host must post.
    AskForward {
        id: u64,
        issue: String,
        block: String,
    },
    /// On a subscription: a worker of the satellite finished its branch. `bundle` is a git bundle
    /// (base64) of the commits beyond the base branch; the main host pushes them and opens the pull
    /// request with its own token.
    DeliverForward {
        id: u64,
        issue: String,
        branch: String,
        pr: bool,
        title: Option<String>,
        body: Option<String>,
        bundle: String,
        /// The satellite's `refs/remotes/origin/<branch>`: a branch the worker rebased replaces
        /// the forge's one only while that is still its head (#1565). Older satellites leave it
        /// out and such a delivery is refused as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaces: Option<String>,
        /// The worker asked for an approved replace (`--replace`, #1644); the main host checks
        /// the approval on the issue. Sent only when set.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replace: bool,
        /// The worker's answers to the review points (#1567); sent only when set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replies: Option<String>,
        /// The run of the worker that delivers (#2345): the main host takes the delivery only
        /// for the run its lease names ([`crate::orchestration::dispatch::lease::LeaseStore::delivery_fits`]).
        /// Older satellites and workers started without a run leave it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
    },
    /// Answer to [`Request::Deliver`]: what the main host did (token-free).
    Delivered {
        message: String,
    },
    /// The main host checks the assigned issue's lease before reading these references.
    ReadForward {
        id: u64,
        issue: String,
        refs: Vec<String>,
    },
    /// On a subscription: a worker of the satellite asks for its assigned context, which only
    /// the main host can read from the forge.
    ContextForward {
        id: u64,
        issue: String,
        /// The satellite saves the issue's files the main host sends along (#1459); older
        /// satellites leave it out and get the files only by name.
        #[serde(default)]
        files: bool,
    },
    /// On a subscription (#1816): a worker of the satellite closes its issue with `summary`
    /// ([`Request::Close`]), which only the main host can do on the forge.
    CloseForward {
        id: u64,
        issue: String,
        summary: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        already_delivered: bool,
    },
    /// The satellite verified the worktree against the commit in `CloseCheck`.
    CloseChecked {
        changed: bool,
    },
    /// On a subscription (#2073): a worker of the satellite proposes or disputes a memory entry
    /// ([`Request::Memory`]); the memory file is the main host's.
    MemoryForward {
        id: u64,
        issue: String,
        memory: crate::memory::learn::WorkerMemory,
    },
    /// On a subscription: a worker of the satellite proposes a follow-up issue
    /// ([`Request::FollowUp`]), which only the main host can create on the forge. Answered with
    /// [`Request::ForwardDone`].
    FollowUpForward {
        id: u64,
        issue: String,
        title: String,
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// The worker's estimate of the work (`s`, `m`, `l`, #2534); older workers send none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<String>,
        /// `--repo` (#2683): another repository Gitoodo manages with the same account, where the
        /// issue goes; none for the worker's own repository.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<String>,
    },
    /// On a subscription (#1012): a worker of the satellite splits its issue by `plan`
    /// ([`Request::Split`]). Answered with [`Request::ForwardDone`].
    SplitForward {
        id: u64,
        issue: String,
        plan: String,
    },
    /// On a subscription: a worker of the satellite records that its issue waits for `on`
    /// ([`Request::Blocked`]). Answered with [`Request::ForwardDone`].
    BlockedForward {
        id: u64,
        issue: String,
        on: Vec<String>,
        reason: String,
    },
    /// Answer to [`Request::Context`]: the assigned context as JSON text.
    Context {
        context: String,
    },
    /// On a subscription: a worker of the satellite asks for the local input `path` (as an
    /// issue names it) for its worktree `cwd` ([`Request::Input`]).
    InputForward {
        id: u64,
        issue: String,
        cwd: String,
        path: String,
    },
    /// On a subscription (#2083): a worker of the satellite asks for an approved test run of
    /// `commit` (a full id the satellite resolved in its worktree) with the repository's test
    /// account ([`Request::TestRun`]).
    TestRunForward {
        id: u64,
        issue: String,
        commit: String,
    },
    /// Answer to [`Request::HygieneScan`].
    HygieneFound {
        found: Vec<crate::hygiene::scan::Found>,
        #[serde(default)]
        errors: Vec<String>,
        /// Issue keys of the workers running on the satellite.
        #[serde(default)]
        running: Vec<String>,
        /// Large deleted files still held open after disk-pressure cleanup.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        unlinked_files: Vec<crate::hygiene::status::UnlinkedFile>,
    },
    /// Answer to [`Request::Tools`]: the names this machine has.
    Tools {
        found: Vec<String>,
    },
    /// Answer to the `Setup*` requests: what the satellite holds and does with the carried
    /// setup ([`crate::carry::TargetReport`]), never a value.
    SetupState(crate::carry::TargetReport),
    /// Answer to [`Request::FilesSync`] and the last [`Request::FilesBlob`] part: where each
    /// file stands there ([`crate::satellite_files::TargetReport`]), paths only.
    FilesState(crate::satellite_files::TargetReport),
    /// Answer to [`Request::HygieneApply`]: one line per failure.
    HygieneDone {
        #[serde(default)]
        errors: Vec<String>,
    },
    /// Answer to [`Request::HygieneBundle`]: the leftover's branch and its commits beyond the base
    /// branch as a base64 git bundle.
    HygieneBundled {
        found: crate::hygiene::scan::Found,
        branch: String,
        bundle: String,
    },
}

/// Ephemeral bearer capability. Never include its value in diagnostic output.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkerCapability(pub String);

impl std::fmt::Debug for WorkerCapability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WorkerCapability([redacted])")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkerAction {
    Context {},
    Read {
        refs: Vec<String>,
    },
    Ask {
        spec: String,
    },
    Push {},
    Pr {
        title: Option<String>,
        body: Option<String>,
        /// `--replace` (#1644); sent only when set.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replace: bool,
        /// `--replies` (#1567): the answers to the review points as JSON; sent only when set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replies: Option<String>,
    },
    /// Proposes a follow-up issue (spec 8.3); the dispatcher checks and creates it.
    FollowUp {
        title: String,
        body: String,
        #[serde(default)]
        label: Option<String>,
        /// The worker's estimate of the work (`s`, `m`, `l`, #2534); older workers send none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<String>,
        /// `--repo` (#2683): another repository Gitoodo manages with the same account, where the
        /// issue goes; none for the worker's own repository.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<String>,
    },
    /// Splits the worker's issue into parts (#1012): `plan` is the plan file's JSON text; the
    /// dispatcher checks it and creates the parts.
    Split {
        plan: String,
    },
    /// The worker's issue cannot go on before other issues land: `on` names them (`#12`,
    /// `repo#12`, `owner/repo#12`), `reason` says why. The dispatcher records the dependency on
    /// the issue and ends the run; the issue waits until they are closed.
    Blocked {
        on: Vec<String>,
        reason: String,
    },
    /// The worker's umbrella issue (#1816) is done: every child is closed and delivered what it
    /// asks. The dispatcher checks the children, posts `summary` and closes the issue.
    Close {
        summary: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        already_delivered: bool,
    },
    /// The resolver's outcome (`docs/orchestrator/resolver.md`): it got its stuck issue moving
    /// (`requeue`: the blocker passed, a normal worker goes on); `reason` says how. The
    /// dispatcher posts it as a note, puts the issue back into the queue and ends the run.
    Resolved {
        reason: String,
        #[serde(default)]
        requeue: bool,
        /// The base's commit that already does what the issue asks (#1574); absent from older
        /// versions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        obsolete: Option<String>,
    },
    /// The worker cannot do its issue on this machine without `tools`, commands missing here
    /// (`machine_tools`). The dispatcher ends the run, labels the issue `tool:<name>` and places
    /// it on a machine that has them. With `data` instead it lacks local files only the main host
    /// has: the issue goes there, with no `tool:` label. With `desktops` it needs test desktops
    /// its machine cannot reach; a worker on the main host reaches them all and is told so. With
    /// `resource` it waits for a shared resource someone else holds: the run ends, and the issue
    /// goes on from its branch after a pause ([`crate::resource_wait`]).
    Needs {
        #[serde(default)]
        tools: Vec<String>,
        #[serde(default)]
        reason: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        data: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        desktops: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource: Option<crate::resource_wait::ResourceNeed>,
    },
    /// The worker asks for a local input the main host has (`gitoodo worker input`): `path` as an
    /// issue would name it. The dispatcher copies it into the worker's worktree.
    Input {
        path: String,
    },
    /// The worker proposes a memory entry or reports one as wrong or outdated
    /// (`gitoodo worker remember|dispute`, #2073); the dispatcher writes it for the worker's
    /// issue and repository.
    Memory {
        memory: crate::memory::learn::WorkerMemory,
    },
    /// The worker asks for an approved test run of `commit` with the repository's test account
    /// (`gitoodo worker test-run`, #2083), or ends it (`stop`). Gitoodo builds and starts it;
    /// the worker never gets the token.
    TestRun {
        #[serde(default)]
        commit: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stop: bool,
    },
}

/// The fleet's last sleep observation and whether a wake round is queued or running.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostSleep {
    pub sleeping: bool,
    pub waking: bool,
    /// A saved Wake-on-LAN plan exists, so "Wake now" can send a packet.
    #[serde(default = "wakeable_default")]
    pub wakeable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wake_failed: bool,
}

fn wakeable_default() -> bool {
    true
}

/// Answer to [`Request::Status`]: the login's usage and what the dispatcher is doing with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatcherStatus {
    #[serde(default)]
    pub usage_agent: Option<crate::agent::AgentKind>,
    /// Sleep and requested wake state of each configured satellite, keyed by host name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub host_sleep: std::collections::BTreeMap<String, HostSleep>,
    #[serde(default)]
    pub providers: Vec<crate::orchestration::dispatch::pool::ProviderUsage>,
    pub usage: UsageStatus,
    /// Percentage from which no new worker starts (`dispatch.usage_threshold_percent`).
    pub threshold_percent: u8,
    /// At or above the threshold: no new workers, running ones continue.
    pub throttled: bool,
    /// Limit reached: locked until this time (unix seconds).
    pub locked_until: Option<i64>,
    pub workers: u32,
    pub max_workers: u32,
    /// Ready issues waiting for a slot, as of the last push round.
    pub queued: u32,
    /// Ready issues no host can take under their `os:`/`host:` labels (#565, #735); absent from
    /// older dispatchers.
    #[serde(default)]
    pub host_waits: u32,
    /// The worktree root's volume is below the disk guard (#771): no new local worker.
    #[serde(default)]
    pub disk_low: bool,
    /// The same waits counted by reason (`WaitReason::as_str`, #750); absent from older
    /// dispatchers.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub host_wait_reasons: std::collections::BTreeMap<String, u32>,
    /// `host:` names no machine here answers to, with the number of ready issues each pins
    /// (#750). The status window offers to make them names of this machine.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub unknown_hosts: std::collections::BTreeMap<String, u32>,
    /// Systems (`macos`, `linux`, `windows`) no worker machine runs, with the ready issues that
    /// need one (`no_platform` waits, e.g. `host:win` without a Windows machine). They wait
    /// calmly until such a machine is connected.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub missing_platforms: std::collections::BTreeMap<String, u32>,
    /// By reason (`offline`, `machine_paused`, `disk_low`, `build_budget`): the machines whose own state holds
    /// ready issues back, with the number of issues each holds (#1643), so the status names the
    /// machine. Absent while none does and from older dispatchers.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub host_wait_machines:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, u32>>,
    /// Of the `offline` machines in [`Self::host_wait_machines`]: why each was not reached
    /// (`ssh_failure::Cause`, #2569), so the status names the cause and its remedy. A machine
    /// whose waits carry no cause stays out; absent from older dispatchers.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub host_wait_offline_causes: std::collections::BTreeMap<String, String>,
    /// Of [`Self::host_wait_reasons`], by reason: the waits that became a lasting blockade
    /// (`host_wait::HostWait::escalated`, #2532), listed per issue in "Asked of me". Absent while
    /// none did and from older dispatchers.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub host_wait_escalated: std::collections::BTreeMap<String, u32>,
    /// Why `orchestration.json` cannot be used right now (file and position, M9): running work
    /// continues with the last valid configuration, no new work starts. Absent while it is fine
    /// and from older dispatchers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_problem: Option<String>,
    /// When the main loop last finished a round (unix seconds, #871): the dispatcher's sign of
    /// life, also while it has nothing to do. Absent from older dispatchers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_round: Option<i64>,
    /// Machines that take no new worker after a failed start (#982): kind, since when and the
    /// next retry. Empty while every machine starts workers, and from older dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machine_faults: Vec<crate::orchestration::dispatch::fault::MachineFault>,
    /// Worker machines whose build Gitoodo updates by itself, or could not (#1181): phase, what
    /// failed and the next attempt. Empty while every machine runs this build, and from older
    /// dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machine_updates: Vec<crate::satellite_update::MachineUpdate>,
    /// This machine's disk (#970): level, watched volumes and the workers paused for lack of
    /// space. Absent before the first reading and from older dispatchers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<crate::hygiene::disk::Report>,
    /// Satellites whose disk is low or critical (#970), or that offer suggestions or remove one
    /// the person confirmed (#1680), by name, as each reported it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub disk_hosts: std::collections::BTreeMap<String, crate::hygiene::disk::Report>,
    /// Coding agents installed but signed out (or whose login no longer works), per machine
    /// (`local` for this one, else the satellite's name), on the agent's own word: no worker of
    /// that agent starts there until someone signs in on that machine. Empty while every login
    /// works, and from older dispatchers.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub signed_out: std::collections::BTreeMap<String, Vec<crate::agent::AgentKind>>,
    /// What this computer can hand to worker machines whose own sign-in does not work (#1259),
    /// per transferable agent (Claude Code, Codex). Empty without worker machines and from
    /// older dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_offer: Vec<crate::agent::login_transfer::OfferState>,
    /// Worker machines whose workers use this computer's sign-in now, by agent (#1259).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub transferred: std::collections::BTreeMap<String, Vec<crate::agent::AgentKind>>,
    /// Worker machines that answer but whose every enabled agent is signed out with no sign-in
    /// of this computer to stand in (#1259): no worker starts there until someone acts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stranded: Vec<String>,
    /// This computer's account per agent, as its short tag (#1274).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<crate::agent::login_transfer::AccountTag>,
    /// Per worker machine the agents whose workers there use another account than this
    /// computer's, with that account's short tag (#1274).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub other_account:
        std::collections::BTreeMap<String, Vec<crate::agent::login_transfer::AccountTag>>,
    /// The resolver of stuck issues: on or off, the attempt running, how many wait, a disk hold
    /// and failures in a row. Absent before the first round and from older dispatchers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolver: Option<crate::step_status::StepStatus>,
    /// "Take my setup along" per worker machine that answered ([`crate::carry::HostStatus`]);
    /// empty from older dispatchers and while there are none.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub carry: std::collections::BTreeMap<String, crate::carry::HostStatus>,
    /// Machines removed from the list that have not yet confirmed the drop of this computer's
    /// setup and sign-ins (`carry::revoke`, #1416), names only; empty from older dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carry_leaving: Vec<String>,
    /// What each worker machine holds of the files chosen for the worker machines
    /// (`satellite_files`): paths, states and reasons only, never content; empty from older
    /// dispatchers and while nothing is chosen.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub files: std::collections::BTreeMap<String, crate::satellite_files::HostStatus>,
    /// The configured worker machines and whether each answered its last poll, names only: the
    /// start dialog waits for them (#1421). Empty without worker machines and from older
    /// dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<MachineReach>,
    /// Every machine workers run on, this computer first, with its running workers and its
    /// places, as of the last push round: the status bar's worker count. Empty before the first
    /// round and from older dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<MachinePlaces>,
    /// Machines whose workers run another model than the one chosen in the settings (their
    /// agent lacks it or refused it), with what they run instead. Empty while every machine
    /// runs the chosen one and from older dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machine_models: Vec<crate::agent::machine_model::MachineModel>,
    /// Each worker machine's usage windows per metered agent, as the machine reported them for
    /// its own sign-in (the limits popover). Empty without worker machines and from older
    /// dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machine_usage: Vec<MachineUsage>,
    /// Why the autopilot starts nothing at all: `halted` (everything stopped) or `no_autopilot`
    /// (no repository has its autopilot on). Absent while it may start workers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// Per repository, what is wrong with its branch settings (#2711): no target branch (no
    /// worker starts) or a set target or release branch the forge does not have. Message keys
    /// with values; the app translates them. Empty while all is well and from older dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branch_notices: Vec<crate::repo_branches::RepoNotices>,
    /// The dispatcher's own Full Disk Access (macOS direct build); absent elsewhere and from
    /// older dispatchers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_disk_access: Option<crate::full_disk_access::FullDiskAccess>,
}

/// One worker machine's usage of one agent with limits: names, percentages and times only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineUsage {
    /// Its name for people.
    pub name: String,
    pub agent: crate::agent::AgentKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<crate::orchestration::dispatch::usage::Window>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seven_day: Option<crate::orchestration::dispatch::usage::Window>,
    /// Paused at its limit there until then (unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_until: Option<i64>,
    /// When the machine last had values (unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
}

/// One machine's workers for the status bar: names and counts only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachinePlaces {
    /// Its name for people (this computer: its own name, not `local`).
    pub name: String,
    /// This computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// It answered its last poll (this computer always does).
    pub online: bool,
    /// It answers but takes no new worker: paused after a failed start or its disk runs low.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// Workers running there, with the starts under way.
    pub running: u32,
    /// Workers it may run at once: its cores, lowered to the user's maximum for it.
    pub places: u32,
}

/// A worker machine as the start dialog sees it (#1421).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineReach {
    pub name: String,
    /// Its last poll succeeded.
    pub online: bool,
}

/// Lines of an attach stream. Terminal bytes travel hex-encoded (they are not valid UTF-8 in
/// general and may be cut inside a character).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum Frame {
    /// Dispatcher to client: terminal output.
    Output { hex: String },
    /// Dispatcher to client: the worker ended; the stream closes.
    Exit { code: Option<u32> },
    /// Worker host to the dispatcher attaching to it, first: the worker has been silent that
    /// many milliseconds. The screen that follows redraws it and is no new output, so a
    /// dispatcher back from a restart keeps the hang watchdog's clock (#1058).
    Silent { ms: u64 },
    /// Client to dispatcher: keystrokes for the worker.
    Input { hex: String },
    /// Client to dispatcher: the viewer's terminal size; the worker's PTY follows it. Ignored
    /// from read-only viewers.
    Resize { cols: u16, rows: u16 },
    /// Client to dispatcher: switch this viewer between watching and typing.
    Mode { interactive: bool },
    /// Dispatcher to client: the worker terminal's size, first before the current screen (drawn
    /// for that size), then whenever an interactive viewer changes it. Read-only viewers draw at
    /// this size.
    Size { cols: u16, rows: u16 },
    /// Client to dispatcher: a file for the agent (a pasted image), in pieces of at most
    /// `INPUT_CHUNK` bytes. After the `last` piece the worker keeps the file and inserts the
    /// agent's attachment reference. `name` suggests the file name and its extension.
    File {
        name: String,
        hex: String,
        last: bool,
        /// A copy relayed to a satellite to paste as a plain path.
        #[serde(default)]
        dropped: bool,
    },
    /// Client to dispatcher: files dropped on the terminal, as paths on the viewer's machine
    /// (the dispatcher's). A worker on this machine gets image attachments and plain paths
    /// for other items; one on a satellite gets copies of the files, sent along as `File`.
    Paths { paths: Vec<String> },
}

/// Input bytes per `Frame::Input`: a frame stays far below the reader's line limit
/// (`service_rpc::MAX_REQUEST`, hex doubles the size). A larger paste went out as one line
/// over the limit, and the dispatcher closed the viewer's stream instead of typing it.
pub const INPUT_CHUNK: usize = 8 * 1024;

/// `bytes` as input frames of at most `INPUT_CHUNK` bytes each, in order. A cut may fall inside
/// a character: the terminal gets the bytes joined again.
pub fn input_frames(bytes: &[u8]) -> impl Iterator<Item = Frame> + '_ {
    bytes.chunks(INPUT_CHUNK).map(|chunk| Frame::Input {
        hex: encode_hex(chunk),
    })
}

/// The largest file a paste or a drop hands to an agent (a screenshot is far smaller).
pub const MAX_PASTE_FILE: usize = 32 * 1024 * 1024;

/// `bytes` as `File` frames named `name`, the last one marked (an empty file is one frame).
pub fn file_frames<'a>(
    name: &'a str,
    bytes: &'a [u8],
    dropped: bool,
) -> impl Iterator<Item = Frame> + 'a {
    let count = bytes.len().div_ceil(INPUT_CHUNK).max(1);
    (0..count).map(move |i| {
        let end = ((i + 1) * INPUT_CHUNK).min(bytes.len());
        Frame::File {
            name: name.to_owned(),
            hex: encode_hex(&bytes[i * INPUT_CHUNK..end]),
            last: i + 1 == count,
            dropped,
        }
    })
}

#[must_use]
pub fn encode_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[must_use]
pub fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

/// Socket file name of a satellite below its state folder.
pub const SATELLITE_SOCKET_NAME: &str = "satellite.sock";

/// Socket of this user's satellite service (a satellite host only); on Windows its named pipe.
///
/// # Errors
/// The state folder cannot be determined.
pub fn satellite_socket_path() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        crate::paths::account_name()
            .map(|user| PathBuf::from(satellite_pipe_name(&user)))
            .ok_or_else(|| "the account name cannot be read (USERNAME is not set)".to_owned())
    }
    #[cfg(not(windows))]
    {
        crate::paths::state_dir()
            .map(|d| crate::paths::unix_socket_in(&d, SATELLITE_SOCKET_NAME))
            .map_err(|e| e.to_string())
    }
}

/// Named pipe of `user`'s satellite service on Windows (`\\.\pipe\gitoodo-satellite-<user>`,
/// #958); anything but ASCII letters and digits in the name becomes `_`.
#[must_use]
pub fn satellite_pipe_name(user: &str) -> String {
    pipe_name(user).replace("gitoodo-dispatcher-", "gitoodo-satellite-")
}

/// Named pipe of `user`'s dispatcher on Windows (`\\.\pipe\gitoodo-dispatcher-<user>`); anything
/// but ASCII letters and digits in the name becomes `_`.
#[must_use]
pub fn pipe_name(user: &str) -> String {
    let safe: String = user
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!(r"\\.\pipe\gitoodo-dispatcher-{safe}")
}

/// Socket of this user's dispatcher: a socket file below the state folder, on Windows the
/// per-user named pipe.
///
/// # Errors
/// The state folder (Windows: the user name) cannot be determined.
pub fn socket_path() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        crate::paths::account_name()
            .map(|user| PathBuf::from(pipe_name(&user)))
            .ok_or_else(|| "the account name cannot be read (USERNAME is not set)".to_owned())
    }
    #[cfg(not(windows))]
    {
        crate::paths::state_dir()
            .map(|d| crate::paths::unix_socket_in(&d, SOCKET_NAME))
            .map_err(|e| e.to_string())
    }
}

/// The worker key an `attach` names (#2251): the key itself (`account/owner/repo#n`), or the one
/// key it ends with as whole segments (`owner/repo#n`, `repo#n`) or by number (`#n`, `n`). `None`
/// when no key or more than one fits.
#[must_use]
pub fn attach_key<'a>(wanted: &str, keys: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    let (sigil, number) = match wanted.as_bytes().first() {
        Some(b'#') => (Some('#'), &wanted[1..]),
        Some(b'!') => (Some('!'), &wanted[1..]),
        _ => (None, wanted),
    };
    let by_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    let mut found: Option<&str> = None;
    for key in keys {
        if key == wanted {
            return Some(key.to_owned());
        }
        let fits = key
            .strip_suffix(wanted)
            .is_some_and(|head| head.ends_with('/'))
            || (by_number
                && key.strip_suffix(number).is_some_and(|head| match sigil {
                    Some(s) => head.ends_with(s),
                    None => head.ends_with('#') || head.ends_with('!'),
                }));
        if fits {
            if found.is_some_and(|f| f != key) {
                return None;
            }
            found = Some(key);
        }
    }
    found.map(str::to_owned)
}

#[cfg(test)]
mod tests {
    #[test]
    fn remote_model_refusals_round_trip_and_older_exits_stay_compatible() {
        let old: super::ExitInfo = serde_json::from_value(serde_json::json!({
            "issue": "a/o/r#1", "code": 1
        }))
        .unwrap();
        assert!(!old.model_refused);
        let refused = super::ExitInfo {
            model_refused: true,
            ..old
        };
        let back: super::ExitInfo =
            serde_json::from_str(&serde_json::to_string(&refused).unwrap()).unwrap();
        assert_eq!(back, refused);
    }
    /// `gitoodo attach --host <machine> 2061` found no worker though one ran there (#2251): the
    /// short forms name the one worker they fit.
    #[test]
    fn an_attach_names_its_worker_by_a_short_key() {
        let keys = [
            "acc/silvio/gitoodo#2061",
            "acc/silvio/gitoodo#61",
            "acc/maik/app#7",
        ];
        let get = |wanted: &str| super::attach_key(wanted, keys);
        assert_eq!(
            get("acc/silvio/gitoodo#2061").as_deref(),
            Some("acc/silvio/gitoodo#2061")
        );
        assert_eq!(
            get("silvio/gitoodo#2061").as_deref(),
            Some("acc/silvio/gitoodo#2061")
        );
        assert_eq!(
            get("gitoodo#2061").as_deref(),
            Some("acc/silvio/gitoodo#2061")
        );
        assert_eq!(get("2061").as_deref(), Some("acc/silvio/gitoodo#2061"));
        assert_eq!(get("#61").as_deref(), Some("acc/silvio/gitoodo#61"));
        assert_eq!(get("1"), None);
        assert_eq!(get("odo#2061"), None);
        assert_eq!(get(""), None);
        assert_eq!(
            super::attach_key("7", ["a/o/r#7", "b/o/s#7"]),
            None,
            "two fit"
        );
        // Pull-request work keys (`!N`) are matched and distinguished from `#N`.
        let mixed = ["gl/org/app#7", "gl/org/app!7", "gl/org/app!42"];
        assert_eq!(
            super::attach_key("!7", mixed).as_deref(),
            Some("gl/org/app!7")
        );
        assert_eq!(
            super::attach_key("#7", mixed).as_deref(),
            Some("gl/org/app#7")
        );
        assert_eq!(super::attach_key("7", mixed), None, "both #7 and !7 fit");
        assert_eq!(
            super::attach_key("42", mixed).as_deref(),
            Some("gl/org/app!42")
        );
        assert_eq!(
            super::attach_key("org/app!7", mixed).as_deref(),
            Some("gl/org/app!7")
        );
    }

    use super::*;

    /// The protocol's shape, without comments and blank lines, from [`Request`] to the end of
    /// [`Reply`].
    fn protocol_shape() -> String {
        let source = include_str!("dispatcher_rpc.rs");
        let start = source.find("pub enum Request {").unwrap();
        let end = source.find("pub struct WorkerCapability").unwrap();
        source[start..end]
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// #1465: whoever changes a request or reply decides whether an older satellite can still
    /// serve it. If it cannot, raise [`PROTOCOL`]; either way, put the new fingerprint here.
    #[test]
    fn the_protocol_changes_only_with_its_number() {
        let fingerprint = crate::orchestration::dispatch::satellite::sha256_hex(
            format!("{PROTOCOL}\n{}", protocol_shape()).as_bytes(),
        );
        assert_eq!(
            fingerprint, "99b1a047b1a7e151ed7edeffa0b6a0db96e20b81417422456cfe3455ba4fc409",
            "the satellite protocol changed: raise PROTOCOL if an older satellite cannot serve \
             the change, then put this fingerprint into the test"
        );
    }

    /// #2541: a main host asks for rejoin notices on its subscription; a satellite of an older
    /// build read the request as a plain subscription, and an older main host's request still
    /// reads as one without notices.
    #[test]
    fn a_subscription_asks_for_rejoin_notices_only_when_it_wants_them() {
        #[derive(Deserialize)]
        #[serde(tag = "cmd", rename_all = "snake_case")]
        enum OlderRequest {
            Subscribe,
        }
        let asking = serde_json::to_string(&Request::Subscribe { rejoin: true }).unwrap();
        assert_eq!(asking, r#"{"cmd":"subscribe","rejoin":true}"#);
        assert!(matches!(
            serde_json::from_str::<OlderRequest>(&asking).unwrap(),
            OlderRequest::Subscribe
        ));
        let plain = serde_json::to_string(&Request::Subscribe { rejoin: false }).unwrap();
        assert_eq!(plain, r#"{"cmd":"subscribe"}"#);
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"cmd":"subscribe"}"#).unwrap(),
            Request::Subscribe { rejoin: false }
        );
        let notice = Reply::Rejoin {
            reason: crate::rejoin::Reason::Woke,
        };
        let json = serde_json::to_string(&notice).unwrap();
        assert_eq!(json, r#"{"reply":"rejoin","reason":"woke"}"#);
        assert_eq!(serde_json::from_str::<Reply>(&json).unwrap(), notice);
    }

    /// #1859: a satellite's report carries its runs' spend and its logins' billing; a main host
    /// of an older build ignores both (unknown fields), and a billing kind it does not know reads
    /// as unknown.
    #[test]
    fn a_report_carries_the_spend_and_billing_of_the_satellite() {
        use crate::agent::AgentKind;
        use crate::agent_spend::billing::{AgentBillingInfo, Billing};
        use crate::agent_spend::{RunSpend, Tokens};
        let report = Reply::Report {
            exits: Vec::new(),
            silent: Vec::new(),
            providers: Vec::new(),
            ts: None,
            disk: None,
            logins: Vec::new(),
            zone: None,
            spend: vec![SpendReport {
                owner: Some("mac-1a2b3c4d".into()),
                spend: RunSpend {
                    run: "run-1".into(),
                    agent: AgentKind::Codex,
                    from: 1,
                    at: 2,
                    tokens: vec![Tokens {
                        model: "gpt-6-astra".into(),
                        input: 10,
                        ..Tokens::default()
                    }],
                    cost_micros: None,
                    machine: None,
                    billing: Some(Billing::ApiKey),
                },
            }],
            billing: Some(vec![AgentBillingInfo {
                agent: AgentKind::Codex,
                detected: Billing::ApiKey,
            }]),
            agents: None,
        };
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains(r#""billing":"api_key""#), "{json}");
        assert!(!json.contains("machine"), "{json}");
        assert_eq!(serde_json::from_str::<Reply>(&json).unwrap(), report);
        let unknown: Reply = serde_json::from_str(
            r#"{"reply":"report","exits":[],"silent":[],
                "billing":[{"agent":"gemini","detected":"something_new"}]}"#,
        )
        .unwrap();
        let Reply::Report {
            billing: Some(billing),
            ..
        } = unknown
        else {
            panic!("no billing")
        };
        assert_eq!(billing[0].detected, Billing::Unknown);
    }

    /// A satellite reports what its agents offer; an older one reports nothing, and its
    /// workers run the agent's default.
    #[test]
    fn a_report_carries_what_the_agents_there_offer() {
        use crate::agent::AgentKind;
        use crate::agent::machine_model::AgentOffer;
        let json = r#"{"reply":"report","exits":[],"silent":[],
            "agents":[{"agent":"codex","version":"0.162.1","models":["gpt-6-astra"],
                       "recommended":"gpt-6-astra"},{"agent":"claude_code"}]}"#;
        let Reply::Report {
            agents: Some(agents),
            ..
        } = serde_json::from_str::<Reply>(json).unwrap()
        else {
            panic!("no agents")
        };
        assert_eq!(
            agents[0],
            AgentOffer {
                agent: AgentKind::Codex,
                version: Some("0.162.1".into()),
                models: Some(vec!["gpt-6-astra".into()]),
                recommended: Some("gpt-6-astra".into()),
            }
        );
        assert_eq!(
            (agents[1].version.as_ref(), agents[1].models.as_ref()),
            (None, None)
        );
    }

    /// A claim and a spawn name their main host; an older main host's claim (no owner) still
    /// reads. The id is stable per machine and state folder.
    #[test]
    fn claims_name_their_main_host_and_older_claims_still_read() {
        let old: Request = serde_json::from_str(r#"{"cmd":"claim","issues":["a/o/r#1"]}"#).unwrap();
        assert_eq!(
            old,
            Request::Claim {
                issues: vec!["a/o/r#1".into()],
                owner: None
            }
        );
        let new = Request::Claim {
            issues: Vec::new(),
            owner: Some("studio-1a2b3c4d".into()),
        };
        let json = serde_json::to_string(&new).unwrap();
        assert!(json.contains(r#""owner":"studio-1a2b3c4d""#), "{json}");
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), new);
        let path = std::path::Path::new;
        let id = main_host_id("studio", path("/state/a"));
        assert_eq!(id, main_host_id("studio", path("/state/a")));
        assert_ne!(id, main_host_id("studio", path("/state/b")));
        assert_ne!(id, main_host_id("laptop", path("/state/a")));
        assert!(id.starts_with("studio-") && id.len() == "studio-".len() + 8);
    }

    #[test]
    fn pipe_name_is_per_user_and_safe() {
        assert_eq!(pipe_name("Alex"), r"\\.\pipe\gitoodo-dispatcher-Alex");
        assert_eq!(
            pipe_name(r"DOM\a b\.."),
            r"\\.\pipe\gitoodo-dispatcher-DOM_a_b___"
        );
        // The satellite service has its own pipe (#958).
        assert_eq!(
            satellite_pipe_name("Alex"),
            r"\\.\pipe\gitoodo-satellite-Alex"
        );
    }

    #[test]
    fn hex_round_trips_and_rejects_garbage() {
        let bytes = [0u8, 255, 16, 0xe2, 0x82];
        assert_eq!(decode_hex(&encode_hex(&bytes)), Some(bytes.to_vec()));
        assert_eq!(decode_hex("abc"), None);
        assert_eq!(decode_hex("zz"), None);
    }

    #[test]
    fn requests_and_frames_are_tagged_json() {
        assert_eq!(
            serde_json::to_string(&Request::Park {
                issue: "a/o/n#1".into()
            })
            .unwrap(),
            r#"{"cmd":"park","issue":"a/o/n#1"}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Stop {
                issue: "a/o/n#1".into()
            })
            .unwrap(),
            r#"{"cmd":"stop","issue":"a/o/n#1"}"#
        );
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"cmd":"restart","issue":"a/o/n#1"}"#).unwrap(),
            Request::Restart {
                issue: "a/o/n#1".into()
            }
        );
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"cmd":"instruct","issue":"a/o/n#1","text":"go"}"#)
                .unwrap(),
            Request::Instruct {
                issue: "a/o/n#1".into(),
                text: "go".into()
            }
        );
        assert_eq!(
            serde_json::to_string(&Frame::Input { hex: "6869".into() }).unwrap(),
            r#"{"frame":"input","hex":"6869"}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Status).unwrap(),
            r#"{"cmd":"status"}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Recheck {
                agent: crate::agent::AgentKind::Codex
            })
            .unwrap(),
            r#"{"cmd":"recheck","agent":"codex"}"#
        );
        // A hook without usage (older client) still parses.
        let hook: Request =
            serde_json::from_str(r#"{"cmd":"hook","issue":"a/o/n#1","event":"stop"}"#).unwrap();
        assert!(matches!(
            hook,
            Request::Hook {
                usage: None,
                cost_micros: None,
                detail: None,
                ..
            }
        ));
        // Claude Code's session cost travels with the status line (#1713).
        let hook: Request = serde_json::from_str(
            r#"{"cmd":"hook","issue":"a/o/n#1","event":"status_line","cost_micros":1500}"#,
        )
        .unwrap();
        assert!(matches!(
            hook,
            Request::Hook {
                cost_micros: Some(1500),
                ..
            }
        ));
        // The hook's detail travels along; a request without it reads as before.
        let hook: Request = serde_json::from_str(
            r#"{"cmd":"hook","issue":"a/o/n#1","event":"stop","detail":{"background":["cargo test"],"message":"Done?"}}"#,
        )
        .unwrap();
        let Request::Hook {
            detail: Some(detail),
            ..
        } = hook
        else {
            panic!("no detail");
        };
        assert_eq!(detail.background, Some(vec!["cargo test".to_owned()]));
        assert_eq!(detail.message.as_deref(), Some("Done?"));
        let hook: Request = serde_json::from_str(
            r#"{"cmd":"hook","issue":"a/o/n#1","event":"session_start","detail":{"source":"resume"}}"#,
        )
        .unwrap();
        assert!(matches!(
            hook,
            Request::Hook {
                event: HookEvent::SessionStart,
                ..
            }
        ));
        assert_eq!(
            serde_json::to_string(&Frame::Resize {
                cols: 100,
                rows: 30
            })
            .unwrap(),
            r#"{"frame":"resize","cols":100,"rows":30}"#
        );
        assert_eq!(
            HookEvent::parse("stop-failure"),
            Some(HookEvent::StopFailure)
        );
        assert_eq!(HookEvent::parse("activity"), Some(HookEvent::Activity));
        for (word, event) in [
            ("tool-start", HookEvent::ToolStart),
            ("tool-end", HookEvent::ToolEnd),
            ("needs-you", HookEvent::NeedsYou),
            ("session-start", HookEvent::SessionStart),
            ("session-end", HookEvent::SessionEnd),
            ("subagent-start", HookEvent::SubagentStart),
            ("subagent-stop", HookEvent::SubagentStop),
        ] {
            assert_eq!(HookEvent::parse(word), Some(event), "{word}");
        }
        assert_eq!(
            serde_json::to_string(&HookEvent::Activity).unwrap(),
            r#""activity""#
        );
    }

    /// The live view (#306) is read-only by default; older clients omit the flag.
    #[test]
    fn attach_is_read_only_unless_it_asks_to_type() {
        let old: Request = serde_json::from_str(r#"{"cmd":"attach","issue":"a/o/n#1"}"#).unwrap();
        assert_eq!(
            old,
            Request::Attach {
                issue: "a/o/n#1".into(),
                interactive: false,
                sizing: false
            }
        );
        assert_eq!(
            serde_json::to_string(&old).unwrap(),
            r#"{"cmd":"attach","issue":"a/o/n#1"}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Attach {
                issue: "a/o/n#1".into(),
                interactive: true,
                sizing: false
            })
            .unwrap(),
            r#"{"cmd":"attach","issue":"a/o/n#1","interactive":true}"#
        );
        assert_eq!(
            serde_json::to_string(&Frame::Mode { interactive: true }).unwrap(),
            r#"{"frame":"mode","interactive":true}"#
        );
        assert_eq!(
            serde_json::from_str::<Frame>(r#"{"frame":"size","cols":120,"rows":40}"#).unwrap(),
            Frame::Size {
                cols: 120,
                rows: 40
            }
        );
    }

    #[test]
    fn a_confirmed_suggestion_for_a_satellite_round_trips() {
        let json = r#"{"cmd":"suggestion_remove","id":"build_elsewhere:1","scope":
            {"clone_root":"~/c","worktree_root":"~/w","branch_prefix":"gitoodo/","base_branch":"dev"}}"#;
        let Request::SuggestionRemove { scope, id } = serde_json::from_str(json).unwrap() else {
            panic!("not a suggestion removal");
        };
        assert_eq!(
            (id.as_str(), scope.worktree_root.as_str()),
            ("build_elsewhere:1", "~/w")
        );
        let request = Request::SuggestionRemove { scope, id };
        let line = serde_json::to_string(&request).unwrap();
        assert!(line.contains(r#""cmd":"suggestion_remove""#), "{line}");
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), request);
    }

    #[test]
    fn a_branch_update_for_a_satellite_round_trips() {
        use crate::orchestration::dispatch::merge::UpdateKind;
        use crate::orchestration::dispatch::update::UpdateOutcome;
        let request = Request::UpdateBranch {
            issue: "a/o/n#1".into(),
            cwd: "~/wt/n-1".into(),
            base: "dev".into(),
            branch: "gitoodo/1-x".into(),
            expected_head: "abc".into(),
            kind: UpdateKind::MergeBase,
            via_host: false,
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(
            json.contains(r#""cmd":"update_branch""#) && json.contains(r#""kind":"merge_base""#)
        );
        // Without `via_host` the line is the one older satellites know.
        assert!(!json.contains("via_host"));
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), request);
        for outcome in [
            UpdateOutcome::UpToDate,
            UpdateOutcome::Updated { head: "def".into() },
            UpdateOutcome::Conflict {
                files: vec!["a.txt".into()],
            },
        ] {
            let reply = Reply::BranchUpdated {
                outcome,
                bundle: None,
            };
            let json = serde_json::to_string(&reply).unwrap();
            assert_eq!(serde_json::from_str::<Reply>(&json).unwrap(), reply);
        }
    }

    #[test]
    fn a_remote_worker_names_its_agent_and_old_main_hosts_still_spawn() {
        let spawn = |agent| Request::Spawn {
            issue: "a/o/n#1".into(),
            worker: "gitoodo-1".into(),
            program: "codex".into(),
            args: vec!["exec".into()],
            cwd: "~/wt/n-1".into(),
            env: vec![],
            assignment: None,
            prepare: None,
            agent,
            run_id: None,
            sub_agents: None,
            owner: None,
            resume: None,
        };
        let codex = spawn(Some(crate::agent::AgentKind::Codex));
        let json = serde_json::to_string(&codex).unwrap();
        assert!(json.contains(r#""agent":"codex""#), "{json}");
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), codex);
        // Claude Code sends no agent, so an older satellite reads the request unchanged.
        let claude = serde_json::to_string(&spawn(None)).unwrap();
        assert!(!claude.contains("agent"), "{claude}");
        let old = r#"{"cmd":"spawn","issue":"a/o/n#1","worker":"gitoodo-1","program":"codex","args":["exec"],"cwd":"~/wt/n-1","env":[]}"#;
        assert_eq!(serde_json::from_str::<Request>(old).unwrap(), spawn(None));
    }

    #[test]
    fn the_run_id_travels_with_spawn_exit_and_report_and_old_peers_still_parse() {
        let spawn = Request::Spawn {
            issue: "a/o/n#1".into(),
            worker: "gitoodo-1".into(),
            program: "claude".into(),
            args: vec![],
            cwd: "~/wt/n-1".into(),
            env: vec![],
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some("r-7k2m9q4xzt".into()),
            sub_agents: Some(false),
            owner: None,
            resume: None,
        };
        let json = serde_json::to_string(&spawn).unwrap();
        assert!(json.contains(r#""run_id":"r-7k2m9q4xzt""#), "{json}");
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), spawn);
        // A fresh start sends no `resume`, so an older satellite reads it as before; a resume
        // travels, and one an older satellite ignores starts in the kept worktree.
        assert!(!json.contains("resume"), "{json}");
        let mut resumed = spawn.clone();
        if let Request::Spawn { resume, .. } = &mut resumed {
            *resume = Some(Resume {
                since: 1_800_000_000,
            });
        }
        let json = serde_json::to_string(&resumed).unwrap();
        assert!(json.contains(r#""resume":{"since":1800000000}"#), "{json}");
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), resumed);
        let old_exit: ExitInfo = serde_json::from_str(r#"{"issue":"a/o/n#1","code":0}"#).unwrap();
        assert_eq!((old_exit.run_id, old_exit.at), (None, None));
        let old_report: Reply =
            serde_json::from_str(r#"{"reply":"report","exits":[],"silent":[]}"#).unwrap();
        assert!(matches!(
            old_report,
            Reply::Report {
                ts: None,
                billing: None,
                agents: None,
                ..
            }
        ));
        if let Reply::Report { spend, .. } = &old_report {
            assert!(spend.is_empty(), "an older satellite reports no spend");
        }
        // A worker at its sign-in screen there: named for the main host, absent otherwise.
        let old: SilentInfo = serde_json::from_str(r#"{"issue":"a/o/n#1","secs":30}"#).unwrap();
        assert_eq!(old.prompt, None);
        let prompted = SilentInfo {
            prompt: Some(crate::stall::StallCause::LoginPrompt),
            ..old.clone()
        };
        let json = serde_json::to_string(&prompted).unwrap();
        assert!(json.contains(r#""prompt":"login_prompt""#), "{json}");
        assert!(!serde_json::to_string(&old).unwrap().contains("prompt"));
        let trace = Request::TraceLines {
            run_id: Some("r-7k2m9q4xzt".into()),
            issue: None,
        };
        let json = serde_json::to_string(&trace).unwrap();
        assert_eq!(json, r#"{"cmd":"trace_lines","run_id":"r-7k2m9q4xzt"}"#);
    }

    #[test]
    fn an_instruction_is_one_clean_line() {
        assert_eq!(
            instruction_line("  run the tests\nthen push\r\n").as_deref(),
            Some("run the tests then push")
        );
        assert_eq!(
            instruction_line("a\x1b[2Jb\x03c").as_deref(),
            Some("a[2Jbc")
        );
        assert_eq!(instruction_line(" \n\t "), None);
        assert_eq!(
            instruction_line(&"x".repeat(MAX_INSTRUCTION)).map(|l| l.len()),
            Some(MAX_INSTRUCTION)
        );
        assert_eq!(instruction_line(&"x".repeat(MAX_INSTRUCTION + 1)), None);
    }

    /// #1675: the cleanup settings and the held issues reach a satellite as optional fields.
    /// An older main host's scope still reads (no settings, nothing known held), an older
    /// satellite reads a newer scope as before (serde skips the unknown fields), and an item
    /// name one side does not know is dropped instead of failing the request.
    #[test]
    fn the_cleanup_scope_reads_both_ways() {
        use crate::autoclean::Item;
        use crate::autoclean::status::Settings;
        let old = r#"{"cmd":"hygiene_scan","scope":{"clone_root":"~/gitoodo/repos","worktree_root":"~/gitoodo/worktrees","branch_prefix":"gitoodo","base_branch":"main"}}"#;
        let Request::HygieneScan { scope } = serde_json::from_str(old).unwrap() else {
            panic!("a scan");
        };
        assert_eq!(scope.cleanup, None);
        assert_eq!(scope.held, None);

        let settings = Settings {
            disabled: false,
            exclude: vec!["/Users/me/keep".into()],
            off: vec![Item::GoCache, Item::NpmCache],
            remove_safe_worktrees: true,
            repo_build_when_short: true,
            session_build_idle_hours: None,
        };
        let new = HygieneScope {
            cleanup: Some(CleanupScope::of(&settings)),
            held: Some(vec!["a/o/r#1".into()]),
            ..scope.clone()
        };
        let text = serde_json::to_string(&Request::HygieneScan { scope: new.clone() }).unwrap();
        assert!(text.contains(r#""off":["go_cache","npm_cache"]"#), "{text}");
        // An older satellite: the same struct without the new fields.
        #[derive(Deserialize)]
        struct OldScope {
            worktree_root: String,
        }
        #[derive(Deserialize)]
        #[serde(tag = "cmd", rename_all = "snake_case")]
        enum OldRequest {
            HygieneScan { scope: OldScope },
        }
        let OldRequest::HygieneScan { scope: read } = serde_json::from_str(&text).unwrap();
        assert_eq!(read.worktree_root, "~/gitoodo/worktrees");
        // This satellite reads it back; a finished worktree never goes by itself there.
        let Request::HygieneScan { scope: back } = serde_json::from_str(&text).unwrap() else {
            panic!("a scan");
        };
        assert_eq!(back, new);
        let mine = back.cleanup.unwrap().settings();
        assert_eq!(mine.off, [Item::GoCache, Item::NpmCache]);
        assert_eq!(mine.exclude, [std::path::PathBuf::from("/Users/me/keep")]);
        assert!(!mine.remove_safe_worktrees);
        // An item from a newer main host is skipped; switched off as a whole stays off.
        let newer: CleanupScope =
            serde_json::from_str(r#"{"disabled":true,"off":["some_new_item","uv_cache"]}"#)
                .unwrap();
        let s = newer.settings();
        assert!(s.disabled);
        assert_eq!(s.off, [Item::UvCache]);
        // The default sends nothing beyond an empty object.
        assert_eq!(
            serde_json::to_string(&CleanupScope::of(&Settings::default())).unwrap(),
            "{}"
        );
    }
}
