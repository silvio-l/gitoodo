// Satellite hosts (#357): the settings page lists, checks, adds, installs and removes them. All
// SSH work stays in Rust (`crates/core/src/satellite_host.rs`); this module only calls it.

import { invoke, invokeStream } from "../platform/platform";
import { reportInvokeError } from "./log";
import type { DesktopPermission } from "./api";
import type { DispatcherStatusReply } from "./types";

/** A reachable machine's system and load, as its service reported them. */
export interface MachineFacts {
  readonly os: string;
  readonly cores: number;
  readonly free_memory_mb: number;
  /** Workers running there now. */
  readonly workers: number;
  /** The Git commit its build was made from (#1435); absent from older services. */
  readonly commit?: string;
}

/** `ssh_failure::Cause`: why a machine was not reached (#2538). */
export type UnreachCause =
  | "name_unresolved"
  | "no_answer"
  | "ssh_closed"
  | "login_refused"
  | "host_key_changed"
  | "not_installed"
  | "satellite_failed"
  | "unknown";

/** `satellite_host::HostState`: one handshake result. */
export type HostState =
  | {
      readonly state: "online";
      readonly version: string;
      readonly os: string;
      readonly cores: number;
      readonly free_memory_mb: number;
      readonly workers: number;
      /** The Git commit its build was made from (#1435); absent from older services. */
      readonly commit?: string;
    }
  | {
      readonly state: "version_mismatch";
      readonly version: string;
      readonly message: string;
      /** The update is installed there; the service takes it up once its workers are done. */
      readonly updating?: boolean;
      /** What the older service there reported; absent when it could not say. */
      readonly facts?: MachineFacts;
    }
  | {
      readonly state: "unreachable";
      readonly message: string;
      /** Why it was not reached (#2538); absent from older apps and where ssh did not start. */
      readonly cause?: UnreachCause;
    }
  | { readonly state: "protocol"; readonly message: string }
  | { readonly state: "missing"; readonly message: string };

export type HostProbe =
  | HostState
  | { readonly state: "sleeping"; readonly wakeable?: boolean }
  | { readonly state: "waking" };

export interface HostEntry {
  readonly name: string;
  /**
   * Former names (#2549) open issues may still use as `host:` labels; a new name may not take
   * one. Absent from older apps.
   */
  readonly aliases?: readonly string[];
  readonly ssh: string;
  /** Stored ssh port; `null`/absent leaves it to the ssh config (absent from older apps). */
  readonly port?: number | null;
  /** The most workers it runs at once (#967); `null` = automatic by its cores. */
  readonly max_workers: number | null;
  /** Coding agents switched off for this machine (#957); every other ready agent may work. */
  readonly agents_off: readonly AgentId[];
  /** Agents for which it no longer uses this computer's sign-in (#1259); absent from older apps. */
  readonly login_transfer_off?: readonly AgentId[];
  /**
   * Whether it gets this computer's setup ("take my setup along"); `null`/absent = the default,
   * on for the same person's machines.
   */
  readonly carry?: boolean | null;
  /** Whether the carried setup wins over the machine's own. */
  readonly carry_prefer?: boolean;
  /** Carried credentials switched off for it, by id (names only, never a value). */
  readonly carry_off?: readonly string[];
  /** What the last check found about its coding agents; `null` before the first check. */
  readonly checked: AgentCheck | null;
  /** What the last setup (by hand or automatic) found about Agent Desktop there (#995). */
  readonly desktop: DesktopRecord | null;
  /** Whether workers may use its desktop for checks in native apps (#995). */
  readonly desktop_use: DesktopUse;
  /** The CI runner the user set it up as; `null`/absent while none (absent from older apps). */
  readonly ci_runner?: CiRunnerConfig | null;
  /** Worker machine or test machine (`config::HostRole`); absent from older apps = worker. */
  readonly role?: HostRole;
}

/**
 * `config::HostRole`: a worker machine runs AI workers; a test machine never does, whatever
 * agents are installed there, and keeps its desktop for desktop checks.
 */
export type HostRole = "worker" | "test";

/** Whether the machine is a test machine (never an AI worker). */
export function isTestMachine(host: Pick<HostEntry, "role">): boolean {
  return host.role === "test";
}

/**
 * `config::DesktopUse` (#995): whether workers may use a machine's desktop for checks in native
 * apps: never, once nobody used mouse or keyboard there for `idle_seconds`, or any time.
 */
export type DesktopUse =
  | { readonly mode: "off" }
  | { readonly mode: "when_idle"; readonly idle_seconds: number }
  | { readonly mode: "always" };

/** `desktop_rollout::HostRecord`: the last setup of Agent Desktop on one machine. */
export interface DesktopRecord {
  readonly version?: string;
  /** What is left to do there, one line per part; absent when everything works. */
  readonly error?: string;
  /** The open point is a permission the person there must approve. */
  readonly needs_permission?: boolean;
  /** The permissions still missing there (`accessibility`, `screen_recording`, …). */
  readonly missing?: readonly string[];
  /** Seconds since the Unix epoch. */
  readonly at: number;
}

/** `host_checks::Seen`: one check of a machine's coding agents (#957). */
export interface AgentCheck {
  readonly agents: readonly AgentReport[];
  /** Seconds since the Unix epoch. */
  readonly checked_at: number;
}

/** This machine as `host:` labels see it (#750); `local` always counts and is not listed. */
export interface LocalHost {
  readonly name: string;
  readonly aliases: readonly string[];
  /** `std::env::consts::OS`: `macos`, `windows`, `linux`, … */
  readonly os: string;
  /** The most workers it runs at once (#967); `null` = automatic. */
  readonly max_workers: number | null;
  /** What "automatic" means here: one worker per `cores_per_worker` of its cores. */
  readonly auto_workers: number;
  /** Whether workers may use its desktop for checks in native apps (#995). */
  readonly desktop_use: DesktopUse;
}

export interface HostsReply {
  /** `false` in the store build, which cannot run `ssh`. */
  readonly supported: boolean;
  readonly app_version: string;
  readonly hosts: readonly HostEntry[];
  readonly local: LocalHost;
  /** `dispatch.cores_per_worker`: a satellite's automatic maximum from its reported cores. */
  readonly cores_per_worker: number;
  /**
   * Machines removed from the list that still hold this computer's setup or sign-ins: they drop
   * them at their next contact (#1416).
   */
  readonly carry_leaving?: readonly CarryLeaving[];
}

/** `host_carry::CarryLeaving`: a removed machine whose drop is not confirmed yet. */
export interface CarryLeaving {
  readonly name: string;
  /** When it was removed, in seconds since the epoch. */
  readonly since: number;
}

/** `host_labels::UnknownHostLabel`: a `host:` label on open issues that names no host. */
export interface UnknownHostLabel {
  /** The whole label, e.g. `host:mac`. */
  readonly label: string;
  /** The host it names, e.g. `mac`. */
  readonly host: string;
  /** Open issues of the enabled repos that carry it. */
  readonly count: number;
  readonly repos: readonly string[];
}

/** `host_labels::Removal`: what a label removal changed. */
export interface LabelRemoval {
  readonly removed: number;
  /** `[issue, message]` per issue that kept the label. */
  readonly failed: readonly (readonly [string, string])[];
}

/** Renames this machine for `host:` labels; a satellite may not have the name. */
export function localHostRename(name: string): Promise<LocalHost> {
  return call<LocalHost>("local_host_rename", { name });
}

/** Lets `host:<alias>` mean this machine too. */
export function localHostAliasAdd(alias: string): Promise<LocalHost> {
  return call<LocalHost>("local_host_alias_add", { alias });
}

/** Drops an alias of this machine. */
export function localHostAliasRemove(alias: string): Promise<LocalHost> {
  return call<LocalHost>("local_host_alias_remove", { alias });
}

/** The id of this machine for [`hostMaxWorkersSet`]; no satellite may take it. */
export const LOCAL_HOST_ID = "local";

/**
 * Sets the most workers a machine runs at once (#967); `null` = automatic. `name` is a
 * satellite's name or [`LOCAL_HOST_ID`]. Resolves to the stored value.
 */
export function hostMaxWorkersSet(name: string, max: number | null): Promise<number | null> {
  return call<number | null>("host_max_workers_set", { name, max });
}

/**
 * Sets whether workers may use a machine's desktop for checks in native apps (#995). `name` is a
 * satellite's name or [`LOCAL_HOST_ID`]. Resolves to the stored value.
 */
export function hostDesktopUseSet(name: string, desktop: DesktopUse): Promise<DesktopUse> {
  return call<DesktopUse>("host_desktop_use_set", { name, desktop });
}

/** What `host_role_set` stored: the role and the desktop use (a new test machine gets "any time"). */
export interface RoleReply {
  readonly role: HostRole;
  readonly desktop_use: DesktopUse;
}

/** Makes a satellite a worker machine or a test machine; resolves to what was stored. */
export function hostRoleSet(name: string, role: HostRole): Promise<RoleReply> {
  return call<RoleReply>("host_role_set", { name, role });
}

/**
 * Switches coding agents off for a satellite (#957); every other agent that is ready there may
 * run workers. Resolves to the stored list.
 */
export function hostAgentsSet(name: string, off: readonly AgentId[]): Promise<AgentId[]> {
  return call<AgentId[]>("host_agents_set", { name, off });
}

/** Checks a saved machine's coding agents again and keeps the result (#957). */
export function hostAgentsCheck(name: string): Promise<AgentCheck> {
  return call<AgentCheck>("host_agents_check", { name });
}

/** `host:` labels on the enabled repos that name no host, most used first. */
export function hostLabelsScan(): Promise<UnknownHostLabel[]> {
  return call<UnknownHostLabel[]>("host_labels_scan");
}

/** Removes the label from every open issue of the enabled repos (a forge write, confirmed first). */
export function hostLabelRemove(label: string): Promise<LabelRemoval> {
  return call<LabelRemoval>("host_label_remove", { label });
}

/** The `reason` of a failed host command (`CmdError::Host`), or `null` for another error. */
export function hostErrorReason(err: unknown): string | null {
  if (typeof err !== "object" || err === null) return null;
  const { kind, reason } = err as { kind?: unknown; reason?: unknown };
  if (kind !== "host" || typeof reason !== "string") return null;
  return reason;
}

async function call<T = void>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await (args === undefined ? invoke<T>(command) : invoke<T>(command, args));
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/** The configured hosts, without contacting them. */
export function hostsList(): Promise<HostsReply> {
  return call<HostsReply>("hosts_list");
}

/** Connects once and reports the state; an offline host is a state, not an error. */
export function hostProbe(name: string): Promise<HostProbe> {
  return call<HostProbe>("host_probe", { name });
}

export function hostsWake(name: string): Promise<HostProbe> {
  return call<HostProbe>("hosts_wake", { name });
}

/** `remote_machine::KnownState`: how the offered host key compares with `known_hosts`. */
type KnownState = "known" | "unknown" | "changed";

/** The host key a machine offers on first contact (#429). */
export interface ScanReply {
  readonly algorithm: string;
  readonly fingerprint: string;
  readonly state: KnownState;
  /** The ssh config alias the machine is reached through, if any. */
  readonly alias: string | null;
  /** What that alias resolves to (`user@HostName`). */
  readonly resolved: string | null;
}

/** Asks the machine for its host key without signing in. */
export function remoteScan(host: string, port: number, user: string): Promise<ScanReply> {
  return call<ScanReply>("remote_scan", { host, port, user });
}

/** `remote_machine::KeyTest`: what a sign-in with the user's keys alone said. */
export type KeyTestResult = "works" | "denied" | "unreachable" | "timeout" | "host_key_changed";

export interface KeyTestReply {
  readonly result: KeyTestResult;
  /** `ssh`'s own line, for the technical details only. */
  readonly message: string;
}

/**
 * Tries the user's SSH keys once, without prompts and without saving anything; `fingerprint` is
 * the host key the user confirmed.
 */
export function remoteKeyTest(
  host: string,
  port: number,
  user: string,
  fingerprint: string,
): Promise<KeyTestReply> {
  return call<KeyTestReply>("remote_key_test", { host, port, user, fingerprint });
}

export type SignInMethod = "key" | "password_once" | "password_keep";
/** `remote_machine::Agent`; `acp` (#1821) runs on this computer only, never on a worker machine. */
export type AgentId = "claude" | "gemini" | "codex" | "antigravity" | "opencode" | "pi" | "acp";
export type MissingPiece = "unsupported_os" | "git" | "no_agent";
/** The shell the machine's ssh server runs commands in (#958). */
type RemoteShell = "posix" | "powershell" | "cmd";

/** What the assistant asks Rust to do; the password goes straight into the keychain there. */
export interface ConnectRequest {
  readonly name: string;
  readonly host: string;
  readonly port: number;
  readonly user: string;
  readonly fingerprint: string;
  readonly method: SignInMethod;
  readonly password: string | null;
  /** Worker machine or test machine; absent = worker (or the role of the same machine before). */
  readonly role?: HostRole;
}

/** One coding agent on the machine (#957). */
export interface AgentReport {
  readonly agent: AgentId;
  readonly installed: boolean;
  /** `expired`: the status reads signed in, but the agent says the login no longer works (#994). */
  readonly login: "yes" | "no" | "unknown" | "expired";
  /** First line of its `--version`, when it answered. */
  readonly version: string | null;
  /** Installed and not known to be signed out or expired: workers may run with it there. */
  readonly ready: boolean;
}

/** `remote_machine::Report`: what the machine has and what is still missing. */
export interface RemoteReport {
  readonly os: string;
  readonly shell: RemoteShell;
  /** Processor cores, when the machine told them. */
  readonly cores: number | null;
  readonly git: boolean;
  /** Every supported agent, ready or not. */
  readonly agents: readonly AgentReport[];
  readonly missing: readonly MissingPiece[];
}

/** Trusts the confirmed key, signs in, checks the machine and saves it. */
export function remoteConnect(request: ConnectRequest): Promise<RemoteReport> {
  return call<RemoteReport>("remote_connect", { request });
}

/** `remote_version::VersionReport`: which Gitoodo the machine has and where an update comes from. */
export interface VersionReport {
  readonly local: string;
  readonly remote: string | null;
  readonly status: "same" | "missing" | "other";
  readonly system: string;
  /** `this_build` copies this app's CLI, `release` downloads the matching build, `none` has none. */
  readonly source: "this_build" | "release" | "intel_mac" | "none";
  readonly triple: string | null;
  /** The same version, but another build than this app installs (a newer build of it). */
  readonly other_build: boolean;
}

/** Asks the machine which Gitoodo it has (#441); installs nothing. */
export function hostVersion(name: string): Promise<VersionReport> {
  return call<VersionReport>("host_version", { name });
}

/**
 * Installs or updates Gitoodo on the host: this build on the same system, otherwise the matching
 * release build (checksum-verified, #441). Reports the state afterwards.
 */
export function hostInstall(name: string): Promise<HostState> {
  return call<HostState>("host_install", { name });
}

/**
 * Agent Desktop's permissions on the machine (#995). With `request`, the machine opens its own
 * settings with a guide, so the person there can approve.
 */
export function hostDesktopPermissions(
  name: string,
  request: boolean,
): Promise<readonly DesktopPermission[]> {
  return call<readonly DesktopPermission[]>("host_desktop_permissions", { name, request });
}

/**
 * Renames a worker machine (#2551): its SSH target and every setting stay, and its former name
 * keeps working for `host:` labels while open issues carry it. Resolves to the stored name.
 */
export function hostRename(name: string, newName: string): Promise<string> {
  return call<string>("host_rename", { name, newName });
}

/**
 * Points a worker machine to another SSH target and port (#2550); its name stays. The new target
 * must answer with this build's version first. `port` `null` leaves it to the ssh config.
 */
export function hostTargetSet(name: string, ssh: string, port: number | null): Promise<HostState> {
  return call<HostState>("host_target_set", { name, ssh, port });
}

/** `host_labels::AliasLabel`: a former machine name open issues still carry as `host:` label. */
export interface AliasLabel {
  /** The whole label, e.g. `host:alt`. */
  readonly label: string;
  /** The former name, e.g. `alt`. */
  readonly alias: string;
  /** The machine's name now. */
  readonly host: string;
  readonly count: number;
  readonly repos: readonly string[];
}

/** Former names in use, most used first; one no open issue uses any more is dropped. */
export function hostAliasLabels(): Promise<AliasLabel[]> {
  return call<AliasLabel[]>("host_alias_labels");
}

/** Moves the open issues with a former name's label to the machine's name now (a forge write). */
export function hostAliasRelabel(label: string): Promise<LabelRemoval> {
  return call<LabelRemoval>("host_alias_relabel", { label });
}

/** Removes the host from the list; nothing changes on the host. */
export function hostRemove(name: string): Promise<void> {
  return call("host_remove", { name });
}

/** Where a suggested machine comes from (`discovery::Source`). */
export type DiscoverySource = "ssh_config" | "known_hosts" | "network";

/** `discovery::Suggestion`: one machine the assistant offers (#440); one per address and port. */
export interface Suggestion {
  readonly name: string;
  readonly label: string;
  /** The ssh config alias for a config entry (so `ssh` applies its block), else the address. */
  readonly host: string;
  /** Where it points: the alias's `HostName`, else the same as `host`. */
  readonly address: string;
  readonly port: number;
  readonly user: string | null;
  readonly identity_file: string | null;
  readonly sources: readonly DiscoverySource[];
  readonly connected_before: boolean;
}

/** Probes done of all probes of the running network search. */
export interface SearchProgress {
  readonly done: number;
  readonly total: number;
}

/** The machines `~/.ssh/config` and `known_hosts` know; touches no network. */
export function discoveryKnown(): Promise<Suggestion[]> {
  return call<Suggestion[]>("discovery_known");
}

/**
 * Searches the local subnet (at most a /24 per interface) for SSH machines; resolves to all
 * suggestions, the known ones included. A cancelled search resolves to what it found until then.
 */
export function discoverySearch(
  onProgress: (progress: SearchProgress) => void,
): Promise<Suggestion[]> {
  return invokeStream<Suggestion[], SearchProgress>(
    "discovery_search",
    {},
    "onProgress",
    onProgress,
  ).catch((err: unknown) => {
    reportInvokeError("discovery_search", err);
    throw err;
  });
}

/** Stops the running network search. */
export function discoveryCancel(): Promise<void> {
  return call("discovery_cancel");
}

/** Whether worker machine `name` uses this computer's sign-in of `agent`; returns the stored state. */
export function hostLoginTransferSet(name: string, agent: AgentId, on: boolean): Promise<boolean> {
  return call<boolean>("host_login_transfer_set", { name, agent, on });
}

/** `carry::SkipReason`: why something stays here or is not used there. */
export type CarrySkipReason =
  | "secret"
  | "binary"
  | "too_large"
  | "outside_home"
  | "unreadable"
  | "limit"
  | "agent_unsupported"
  | "not_loaded"
  | "ssh_key"
  | "interpreter"
  | "own_wins"
  | "too_long"
  | "sign_in_there"
  | "not_set";

export interface CarrySkipped {
  readonly item: string;
  readonly reason: CarrySkipReason;
  /** The missing interpreter or command (`interpreter`). */
  readonly missing?: string;
}

/** One credential the carried setup references, by name only. */
export interface CarryCredential {
  readonly id: string;
  readonly kind: "env" | "env_file" | "cli_login";
  /** The variable the worker gets. */
  readonly env: string;
  readonly file?: string;
  readonly program?: string;
}

/** `host_carry::CarryList`: what this computer carries to its worker machines. */
export interface CarryList {
  readonly files: readonly string[];
  readonly git_hooks: readonly string[];
  readonly agents: readonly AgentId[];
  readonly credentials: readonly CarryCredential[];
  readonly skipped: readonly CarrySkipped[];
  /** Programs each machine needs of its own, with how they came onto this computer. */
  readonly programs: readonly { readonly name: string; readonly hint?: string }[];
}

/** `carry::HostStatus`: what one machine does with the carried setup (the status). */
export interface CarryHostStatus {
  readonly on: boolean;
  readonly same_user: boolean;
  readonly in_sync: boolean;
  /** It still holds something of this computer's setup; left out when it holds nothing. */
  readonly held?: boolean;
  readonly prefer: boolean;
  /** The credentials it holds, by id; left out when there are none. */
  readonly credentials?: readonly string[];
  /** What it does not use, and why; left out when nothing is skipped. */
  readonly skipped?: readonly CarrySkipped[];
  /** Programs the carried setup calls that it lacks; left out when none are missing. */
  readonly missing?: readonly string[];
  /**
   * Credential variables the carried setup reads that this computer sets nowhere the dispatcher
   * finds them (#1413): they do not go along. Left out when there are none.
   */
  readonly unset?: readonly string[];
  readonly store?: string | null;
  readonly error?: string | null;
}

/** What this computer would carry, read now; no value is read. */
export function hostCarryList(): Promise<CarryList> {
  return call<CarryList>("host_carry_list");
}

/** The removed machines that still hold this computer's setup or sign-ins, read now. */
export function hostCarryLeaving(): Promise<readonly CarryLeaving[]> {
  return call<readonly CarryLeaving[]>("host_carry_leaving");
}

/** Switches "take my setup along" for one machine; it takes effect with a round started at once. */
export function hostCarrySet(
  name: string,
  on: boolean | null,
  prefer: boolean,
  off: readonly string[],
): Promise<void> {
  return call("host_carry_set", { name, on, prefer, off });
}

/** `satellite_files::Reason`: why a chosen file stays here, could not be placed or is in conflict. */
export type FilesReason =
  | "guarded"
  | "own_file"
  | "changed_there"
  | "not_a_file"
  | "outside_home"
  | "write_failed"
  | "damaged"
  | "too_large"
  | "over_limit"
  | "not_regular"
  | "link_loop"
  | "unreadable"
  | "transfer"
  | "other";

/** `satellite_files::offer::EntryKind`: what one chosen path is on this computer. */
type FilesEntryKind = "file" | "folder" | "missing" | "guarded" | "not_regular";

/** `satellite_files::offer::EntryReport`: one chosen path here; paths, counts and sizes only. */
export interface FilesEntry {
  /** As stored, `~/…`. */
  readonly path: string;
  readonly kind: FilesEntryKind;
  /** Files that go along. */
  readonly files: number;
  /** Their bytes. */
  readonly size: number;
  /** The path itself is a link: its target's content goes along. */
  readonly link: boolean;
  /** Links inside the folder whose targets' content goes along. */
  readonly links: number;
  /** Files inside that stay here, and why; left out when none. */
  readonly skipped?: readonly { readonly rel: string; readonly reason: FilesReason }[];
}

/** `host_files::FilesList`: the chosen files with the limits they keep. */
export interface FilesList {
  readonly entries: readonly FilesEntry[];
  readonly limits: {
    readonly entries: number;
    readonly file: number;
    readonly files: number;
    readonly total: number;
  };
}

/** `satellite_files::offer::Suggestion`: a path the agents' instructions name. */
export interface FilesSuggestion {
  readonly path: string;
  readonly folder: boolean;
  /** The instruction files and skills that name it, `~/…`. */
  readonly from: readonly string[];
}

/** `satellite_files::FileState`: one chosen file on one worker machine. */
export type FilesState = "synced" | "pending" | "failed" | "conflict";

/** `satellite_files::FileReport`. */
export interface FilesFileReport {
  /** Below the home folder, without `~/`. */
  readonly rel: string;
  readonly state: FilesState;
  readonly reason?: FilesReason | null;
}

/** `satellite_files::HostStatus`: what one machine holds of the chosen files (the status). */
export interface FilesHostStatus {
  /** It takes this computer's setup along, so it gets the files. */
  readonly on: boolean;
  /** When it last confirmed its files (seconds since the epoch). */
  readonly at?: number | null;
  readonly files?: readonly FilesFileReport[];
  /** Copies no longer in the list that were changed there and stay. */
  readonly kept?: readonly string[];
  readonly error?: string | null;
}

/** The chosen files as they are on this computer, read now (no content). */
export function hostFilesList(): Promise<FilesList> {
  return call<FilesList>("host_files_list");
}

/** Saves the chosen files (`~/…`); returns them as stored. The next round sends them. */
export function hostFilesSet(paths: readonly string[]): Promise<readonly string[]> {
  return call<readonly string[]>("host_files_set", { paths });
}

/** Paths the agents' instruction files and skills name that exist here and are not chosen. */
export function hostFilesSuggest(): Promise<readonly FilesSuggestion[]> {
  return call<readonly FilesSuggestion[]>("host_files_suggest");
}

/**
 * Dismisses the note that `paths` (below the home folder) were left in place on worker machine
 * `host`; the dispatcher passes it on at the machine's next check. The files stay as they are.
 */
export function hostFilesDismiss(host: string, paths: readonly string[]): Promise<void> {
  return call("host_files_dismiss", { host, paths });
}

/** Sends this computer's sign-ins to the worker machines that need one now. */
export function hostLoginTransferNow(): Promise<DispatcherStatusReply> {
  return call<DispatcherStatusReply>("host_login_transfer_now");
}

// A machine as CI runner of a repository or its owner (`crates/core/src/ci_runner`): preview,
// install only on explicit confirmation, status and removal. The forge token never reaches the
// app's frontend; the registration token travels from Rust to the machine over ssh.

/** The forge's official runner program. */
export type RunnerKind = "forgejo" | "gitea" | "github" | "gitlab";

/** Where the runner registers: one repository, or its owner (every repository of the owner). */
export type RunnerScope =
  | { readonly kind: "repo"; readonly full_name: string }
  | { readonly kind: "owner"; readonly owner: string };

/** `ci_runner::CiRunnerConfig`: what the machine's entry keeps; never a token. */
export interface CiRunnerConfig {
  readonly account: string;
  readonly runner: RunnerKind;
  readonly scope: RunnerScope;
  readonly name: string;
  readonly labels: readonly string[];
  readonly version: string;
  readonly forge_id?: number | null;
}

type CiServiceKind = "launch_agent" | "systemd_user" | "scheduled_task";

/** `ci_runner::CiRunnerPlan`: everything the user sees before anything is installed. */
export interface CiRunnerPlan {
  readonly host: string;
  readonly account: string;
  readonly runner: RunnerKind;
  readonly program: string;
  readonly version: string;
  readonly download_url: string;
  readonly release_page: string;
  readonly checksum_url: string;
  readonly sha256: string;
  readonly system: string;
  readonly user: string;
  readonly install_dir: string;
  readonly service: CiServiceKind;
  readonly service_name: string;
  readonly service_file: string;
  readonly linger: boolean | null;
  readonly scope: RunnerScope;
  readonly forge_url: string;
  readonly runner_name: string;
  readonly labels: readonly string[];
  readonly run_untagged: boolean;
  readonly existing: CiRunnerConfig | null;
}

/** `ci_runner::Installed`. */
export interface CiRunnerInstalled {
  readonly config: CiRunnerConfig;
  readonly linger: boolean | null;
  readonly registered: boolean;
}

/** `ci_runner::CiRunnerStatus`. */
export interface CiRunnerStatus {
  readonly config: CiRunnerConfig;
  readonly program: string;
  readonly install_dir: string;
  readonly version: string;
  readonly registered: boolean;
  readonly service: "running" | "stopped" | "missing";
  readonly linger: boolean | null;
  readonly online: boolean | null;
}

/** The preview; changes nothing on the machine or at the forge. */
export function hostCiRunnerPlan(
  name: string,
  account: string,
  scope: RunnerScope,
): Promise<CiRunnerPlan> {
  return call<CiRunnerPlan>("host_ci_runner_plan", { name, account, scope });
}

/** Installs what the preview showed; `sha256` is the preview's checksum (a changed plan fails). */
export function hostCiRunnerInstall(
  name: string,
  account: string,
  scope: RunnerScope,
  sha256: string,
): Promise<CiRunnerInstalled> {
  return call<CiRunnerInstalled>("host_ci_runner_install", { name, account, scope, sha256 });
}

/** The runner's state on the machine and at the forge. */
export function hostCiRunnerStatus(name: string): Promise<CiRunnerStatus> {
  return call<CiRunnerStatus>("host_ci_runner_status", { name });
}

/** Stops the service, deletes the files and unregisters the runner at the forge. */
export function hostCiRunnerRemove(name: string): Promise<void> {
  return call("host_ci_runner_remove", { name });
}
