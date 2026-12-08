// Editing a worker machine's name and SSH target (#2551): what a save changes and what the
// fields say before anything is sent. The backend checks again (`host_rename`,
// `host_target_set` in src-tauri/src/hosts.rs).

import type { TakenNames } from "../../core/hostName";
import { normalizeHostName } from "../../core/hostName";
import type { HostEntry, HostState, LocalHost } from "../../core/hostsApi";

/** The fields of the edit form as typed. */
export interface EditFields {
  readonly name: string;
  readonly ssh: string;
  /** The port as typed; empty leaves it to the ssh config. */
  readonly port: string;
}

/** The form's fields for a machine as it is stored. */
export function editFieldsOf(host: HostEntry): EditFields {
  return {
    name: host.name,
    ssh: host.ssh,
    port: host.port == null ? "" : String(host.port),
  };
}

/** Why a typed target cannot be saved (the backend's `validate_ssh_target`), or `null`. */
export type TargetProblem = "empty" | "spaces" | "dash" | "password" | "too_long";

export function targetProblem(raw: string): TargetProblem | null {
  const target = raw.trim();
  if (target === "") return "empty";
  if (target.length > 255) return "too_long";
  if (/[\s\p{Cc}]/u.test(target)) return "spaces";
  if (target.startsWith("-")) return "dash";
  if (target.includes("@") && (target.split("@")[0] ?? "").includes(":")) return "password";
  return null;
}

/** The typed port: `null` for empty, `undefined` when it is no port (1-65535). */
export function portOf(raw: string): number | null | undefined {
  const text = raw.trim();
  if (text === "") return null;
  if (!/^\d{1,5}$/.test(text)) return undefined;
  const port = Number(text);
  return port >= 1 && port <= 65_535 ? port : undefined;
}

/** What a save does: the new name and/or the new target; `null` parts stay. */
export interface EditPlan {
  readonly name: string | null;
  readonly target: { readonly ssh: string; readonly port: number | null } | null;
}

/**
 * What saving `fields` changes about `host`; `null` while a field is not valid. A plan with
 * neither part changes nothing (the form just closes).
 */
export function editPlan(host: HostEntry, fields: EditFields): EditPlan | null {
  const port = portOf(fields.port);
  if (port === undefined || targetProblem(fields.ssh) !== null) return null;
  const name = normalizeHostName(fields.name);
  const ssh = fields.ssh.trim();
  const targetChanged = ssh !== host.ssh || port !== (host.port ?? null);
  return {
    name: name === host.name ? null : name,
    target: targetChanged ? { ssh, port } : null,
  };
}

/**
 * The names `host`'s new name may not take: every other machine's name and former names, and
 * this machine's names. Its own former names are fine (renaming back).
 */
export function takenFor(
  host: HostEntry,
  hosts: readonly HostEntry[],
  local: LocalHost | null,
): TakenNames {
  const satellites = hosts
    .filter((h) => h.name !== host.name)
    .flatMap((h) => [h.name, ...(h.aliases ?? [])]);
  const thisMachine = local === null ? [] : [local.name, ...local.aliases, "local"];
  return { satellites, thisMachine };
}

/** Moves the entry of `from` in a per-machine record to `to` (the page's state after a rename). */
export function renameKey<T>(
  record: Readonly<Record<string, T>>,
  from: string,
  to: string,
): Readonly<Record<string, T>> {
  if (!Object.hasOwn(record, from)) return record;
  const { [from]: moved, ...rest } = record;
  return moved === undefined ? rest : { ...rest, [to]: moved };
}

/** The calls a save makes; the page passes `hostTargetSet` and `hostRename`. */
export interface EditCalls {
  readonly target: (name: string, ssh: string, port: number | null) => Promise<HostState>;
  readonly rename: (name: string, newName: string) => Promise<string>;
}

/** What a save did: the step that failed (with its error), else the machine's name now. */
export type EditOutcome =
  | {
      readonly ok: true;
      readonly name: string;
      readonly renamed: boolean;
      readonly state: HostState | null;
    }
  | {
      readonly ok: false;
      readonly step: "target" | "rename";
      readonly error: unknown;
      /** The target was saved before the rename failed. */
      readonly state: HostState | null;
    };

/**
 * Runs a save of `name`: the target first (checked on the machine, it may fail and then nothing
 * changes), then the name. A failed rename leaves the saved target as it is.
 */
export async function runEdit(
  name: string,
  plan: EditPlan,
  calls: EditCalls,
): Promise<EditOutcome> {
  let state: HostState | null = null;
  if (plan.target !== null) {
    try {
      state = await calls.target(name, plan.target.ssh, plan.target.port);
    } catch (error: unknown) {
      return { ok: false, step: "target", error, state: null };
    }
  }
  if (plan.name === null) return { ok: true, name, renamed: false, state };
  try {
    const stored = await calls.rename(name, plan.name);
    return { ok: true, name: stored, renamed: stored !== name, state };
  } catch (error: unknown) {
    return { ok: false, step: "rename", error, state };
  }
}
