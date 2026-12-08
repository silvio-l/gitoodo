// The machine step of the "add worker machine" assistant as pure state changes (#750), so the
// address-to-name sync and the paste splitting are testable without a DOM.

import {
  checkHostName,
  normalizeHostName,
  splitAddress,
  suggestHostName,
  type TakenNames,
} from "../../core/hostName";
import type { KeyTestResult, Suggestion } from "../../core/hostsApi";
import type { MessageKey } from "../../i18n";

export interface MachineFields {
  readonly name: string;
  /** Whether the user typed the name; until then it follows the address. */
  readonly nameEdited: boolean;
  readonly host: string;
  readonly user: string;
  readonly port: string;
  /** Whether user or port were just taken out of a pasted address. */
  readonly split: boolean;
}

/**
 * The address as typed. A pasted `ssh://user@host:port` or `user@host` fills user (and port);
 * `host:port` moves the port only with `withPort` (on leaving the field or pasting), so typing
 * `host:2` does not jump. The name follows the address until the user typed one.
 */
export function withAddress(f: MachineFields, next: string, withPort: boolean): MachineFields {
  let host = next;
  let { user, port, split } = f;
  const parts = splitAddress(next);
  const prefixed = /^ssh:\/\//i.test(next.trim()) || next.includes("@");
  if (prefixed || (withPort && parts.port !== null)) {
    host = parts.host;
    if (parts.user !== null) user = parts.user;
    if (parts.port !== null) port = parts.port;
    split = parts.user !== null || parts.port !== null;
  }
  return { ...f, host, user, port, split, name: f.nameEdited ? f.name : suggestHostName(host) };
}

/** The name as the user typed it; it stops following the address unless it is the same. */
export function withTypedName(f: MachineFields, next: string): MachineFields {
  return { ...f, name: next, nameEdited: next === "" || next !== suggestHostName(f.host) };
}

/** Back to the name the address suggests. */
export function withAddressName(f: MachineFields): MachineFields {
  return { ...f, name: suggestHostName(f.host), nameEdited: false };
}

/**
 * The name the address suggests, offered as "use suggestion" once the user typed a different
 * name; `null` when there is nothing better to offer (or `fixed` already offers it).
 */
export function addressOffer(
  f: MachineFields,
  taken: TakenNames,
  fixed: string | null,
): string | null {
  const offer = suggestHostName(f.host);
  if (!f.nameEdited || offer === "" || offer === normalizeHostName(f.name) || offer === fixed) {
    return null;
  }
  return checkHostName(offer, taken) === null ? offer : null;
}

/** An ssh config `Host` entry the typed machine goes through, as the backend picks it. */
export interface AliasMatch {
  readonly alias: string;
  /** Where it points: `user@HostName`. */
  readonly target: string;
}

/**
 * The ssh config alias for the typed machine, the twin of `find_alias` in remote_machine.rs:
 * the alias itself (any case), else its `HostName` on the same port with the same user (or an
 * alias without one). `null` when the config names none of it.
 */
export function configAlias(
  list: readonly Suggestion[] | null,
  host: string,
  port: number | null,
  user: string,
): AliasMatch | null {
  const typed = host.trim().toLowerCase();
  if (list === null || typed === "") return null;
  const aliases = list.filter((s) => s.sources.includes("ssh_config"));
  const same = (a: string) => a.toLowerCase() === typed;
  const hit =
    aliases.find((s) => same(s.host)) ??
    aliases.find(
      (s) =>
        s.host.toLowerCase() !== s.address.toLowerCase() &&
        same(s.address) &&
        s.port === (port ?? 22) &&
        (s.user === null || s.user === user.trim()),
    );
  if (hit === undefined) return null;
  const who = hit.user ?? user.trim();
  return { alias: hit.host, target: `${who === "" ? "" : `${who}@`}${hit.address}` };
}

/** What the key test means for the sign-in step. */
export interface KeyTestView {
  readonly text: MessageKey;
  /** The method to preselect: the key when it works, the password when it is refused. */
  readonly method: "key" | "password" | null;
  readonly problem: boolean;
}

const KEY_TEST_VIEWS: Readonly<Record<KeyTestResult, KeyTestView>> = {
  works: { text: "hosts.keyWorks", method: "key", problem: false },
  denied: { text: "hosts.keyDenied", method: "password", problem: false },
  unreachable: { text: "hosts.keyUnreachable", method: null, problem: true },
  timeout: { text: "hosts.keyTimeout", method: null, problem: true },
  host_key_changed: { text: "hosts.keyHostKeyChanged", method: null, problem: true },
};

export function keyTestView(result: KeyTestResult): KeyTestView {
  return KEY_TEST_VIEWS[result];
}
