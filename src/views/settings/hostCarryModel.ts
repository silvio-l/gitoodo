// "Take my setup along" per worker machine: whether it is on, and the one line the card shows
// when something blocks. Everything else waits in the list on demand.

import type { CarryHostStatus, CarrySkipReason, HostEntry } from "../../core/hostsApi";
import type { MessageKey } from "../../i18n";

/**
 * Whether the machine gets this computer's setup: the user's choice, else the default (on for
 * the same person's machines, as the machine's answer says; off while it has not answered).
 */
export function carryOn(host: HostEntry, status: CarryHostStatus | undefined): boolean {
  return host.carry ?? status?.same_user ?? false;
}

/**
 * Days without contact after which a worker machine drops this computer's setup by itself
 * (`carry::lifetime::EXPIRY_DAYS` in `crates/core`).
 */
export const CARRY_EXPIRY_DAYS = 7;

/** The one blocking line for the card, or `null` when all is fine (or carrying is off). */
export type CarryNotice =
  | { readonly kind: "failed" }
  | { readonly kind: "missing"; readonly programs: readonly string[] }
  | { readonly kind: "unset"; readonly names: readonly string[] };

export function carryNotice(
  host: HostEntry,
  status: CarryHostStatus | undefined,
): CarryNotice | null {
  if (status === undefined || !carryOn(host, status)) return null;
  if (status.error !== undefined && status.error !== null) return { kind: "failed" };
  const programs = [
    ...(status.missing ?? []),
    ...(status.skipped ?? []).flatMap((s) =>
      s.reason === "interpreter" && s.missing !== undefined ? [s.missing] : [],
    ),
  ];
  const unique = [...new Set(programs)].sort();
  if (unique.length > 0) return { kind: "missing", programs: unique };
  // Credentials the scripts read that this computer sets nowhere the dispatcher finds them
  // (a service lacks what only the shell profile exports, #1413).
  const names = [...new Set(status.unset ?? [])].sort();
  return names.length > 0 ? { kind: "unset", names } : null;
}

/**
 * What the machine still holds although it was switched off (#1416): everything, when carrying is
 * off for it, or the credentials switched off for it, by id. It goes at the machine's next
 * contact; until then the card says so. `null` when nothing waits.
 */
export type CarryLeaving =
  { readonly kind: "all" } | { readonly kind: "credentials"; readonly ids: readonly string[] };

export function carryLeaving(
  host: HostEntry,
  status: CarryHostStatus | undefined,
): CarryLeaving | null {
  if (status === undefined) return null;
  if (!carryOn(host, status)) return status.held === true ? { kind: "all" } : null;
  const off = host.carry_off ?? [];
  const ids = (status.credentials ?? []).filter((id) => off.includes(id));
  return ids.length > 0 ? { kind: "credentials", ids } : null;
}

/** The text key of a reason something is not carried or not used there. */
export function carrySkipKey(reason: CarrySkipReason): MessageKey {
  const keys: Readonly<Record<CarrySkipReason, MessageKey>> = {
    secret: "hosts.carryWhySecret",
    binary: "hosts.carryWhyBinary",
    too_large: "hosts.carryWhyTooLarge",
    outside_home: "hosts.carryWhyOutsideHome",
    unreadable: "hosts.carryWhyUnreadable",
    limit: "hosts.carryWhyLimit",
    agent_unsupported: "hosts.carryWhyAgentUnsupported",
    not_loaded: "hosts.carryWhyNotLoaded",
    ssh_key: "hosts.carryWhySshKey",
    interpreter: "hosts.carryWhyInterpreter",
    own_wins: "hosts.carryWhyOwnWins",
    too_long: "hosts.carryWhyTooLong",
    sign_in_there: "hosts.carryWhySignInThere",
    not_set: "hosts.carryWhyNotSet",
  };
  return keys[reason];
}

/** The credentials switched off after flipping `id`. */
export function toggledOff(off: readonly string[], id: string, on: boolean): string[] {
  const rest = off.filter((o) => o !== id);
  return on ? rest : [...rest, id].sort();
}
