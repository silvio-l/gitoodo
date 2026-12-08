// Machine names for `host:` labels (#750): the app's twin of `host_name_problem` in
// crates/core/src/orchestration/config.rs, which stays the source of truth. Both run the case
// table in tests/host-names.contract.json, so the rule cannot drift. The app checks a name while
// it is typed; the backend checks again when it is saved.

/** Longest name: `host:` plus 32 stays within the 50 characters forges allow for a label. */
export const HOST_NAME_MAX = 32;
export const RESERVED_HOST_NAME = "local";
export const HOST_LABEL_PREFIX = "host:";

/** Why a name is refused; the codes are the backend's (`HostNameProblem::code`). */
export type HostNameProblem =
  | { readonly code: "empty" }
  | { readonly code: "invalid_char"; readonly chars: readonly string[] }
  | { readonly code: "uppercase"; readonly chars: readonly string[] }
  | { readonly code: "edge_dash" }
  | { readonly code: "too_long"; readonly length: number }
  | { readonly code: "reserved" };

/** A name that is fine on its own but already belongs to a machine. */
type HostNameClash = { readonly code: "duplicate" } | { readonly code: "this_machine" };

export type HostNameCheck = HostNameProblem | HostNameClash;

function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** The first problem of a name, in the backend's order; `null` when it is fine. */
export function hostNameProblem(name: string): HostNameProblem | null {
  if (name === "") return { code: "empty" };
  const invalid: string[] = [];
  const upper: string[] = [];
  for (const c of name) {
    if (/^[a-z0-9-]$/.test(c)) continue;
    const list = /^[A-Z]$/.test(c) ? upper : invalid;
    if (!list.includes(c)) list.push(c);
  }
  if (invalid.length > 0) return { code: "invalid_char", chars: invalid };
  if (upper.length > 0) return { code: "uppercase", chars: upper };
  if (name.startsWith("-") || name.endsWith("-")) return { code: "edge_dash" };
  const length = utf8Length(name);
  if (length > HOST_NAME_MAX) return { code: "too_long", length };
  if (name === RESERVED_HOST_NAME) return { code: "reserved" };
  return null;
}

/** ASCII upper case letters to lower case, nothing else (as Rust's `to_ascii_lowercase`). */
export function lowerAscii(text: string): string {
  return text.replace(/[A-Z]/g, (c) => c.toLowerCase());
}

/** A typed name as the backend stores it: trimmed and lower-cased (`normalize_host_name`). */
export function normalizeHostName(raw: string): string {
  return lowerAscii(raw.trim());
}

/** The names a new name must not take, compared without case. */
export interface TakenNames {
  /** Other worker machines (backend reason `duplicate`). */
  readonly satellites?: readonly string[];
  /** This machine's name and aliases (backend reason `local_name`). */
  readonly thisMachine?: readonly string[];
}

/** Checks a typed name as it would be stored, including clashes with known machines. */
export function checkHostName(raw: string, taken: TakenNames = {}): HostNameCheck | null {
  const name = normalizeHostName(raw);
  const problem = hostNameProblem(name);
  if (problem !== null) return problem;
  const has = (list: readonly string[] | undefined) =>
    (list ?? []).some((other) => normalizeHostName(other) === name);
  if (has(taken.satellites)) return { code: "duplicate" };
  if (has(taken.thisMachine)) return { code: "this_machine" };
  return null;
}

/** Letters that do not fold to ASCII by dropping their accent. */
const FOLD: Readonly<Record<string, string>> = {
  ä: "ae",
  ö: "oe",
  ü: "ue",
  Ä: "ae",
  Ö: "oe",
  Ü: "ue",
  ß: "ss",
  ẞ: "ss",
  æ: "ae",
  Æ: "ae",
  œ: "oe",
  Œ: "oe",
  ø: "o",
  Ø: "o",
  ł: "l",
  Ł: "l",
  đ: "d",
  Đ: "d",
  þ: "th",
  Þ: "th",
};

const IPV4 = /^\d{1,3}(\.\d{1,3}){3}$/;

/** Whether a host is an IP address (v4, or v6 with at least two colons). */
function isAddress(host: string): boolean {
  return IPV4.test(host) || /^[0-9a-f:.%]*:[0-9a-f:.%]*:[0-9a-f:.%]*$/i.test(host);
}

/** The bare host of what a user may paste: no scheme, user, brackets, port or path. */
export function bareHost(raw: string): string {
  let text = raw.trim().replace(/^[a-z][a-z0-9+.-]*:\/\//i, "");
  text = text.replace(/[/?#].*$/, "");
  const at = text.lastIndexOf("@");
  if (at >= 0) text = text.slice(at + 1);
  const bracket = /^\[([^\]]*)\](?::\d*)?$/.exec(text);
  if (bracket !== null) return bracket[1] ?? "";
  // One colon is a port; more are an IPv6 address.
  if (text.split(":").length === 2) text = text.slice(0, text.indexOf(":"));
  return text;
}

/**
 * A valid machine name from a host name, address or typed name, or `""` when none follows:
 * the first DNS label, umlauts transliterated (ä → ae, ß → ss), other accents dropped, lower
 * case, every other run of characters one dash, at most 32 characters cut at a dash where
 * possible. An IP address gives no name: a number says nothing about the machine.
 */
export function suggestHostName(raw: string): string {
  const host = bareHost(raw);
  if (host === "" || isAddress(host)) return "";
  const first = host.split(".")[0] ?? "";
  const folded = first
    .replace(/[äöüÄÖÜßẞæÆœŒøØłŁđĐþÞ]/g, (c) => FOLD[c] ?? c)
    .normalize("NFD")
    .replace(/\p{M}+/gu, "");
  let name = lowerAscii(folded)
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  if (name.length > HOST_NAME_MAX) {
    const head = name.slice(0, HOST_NAME_MAX + 1);
    const cut = head.lastIndexOf("-");
    name = (cut > 0 ? head.slice(0, cut) : name.slice(0, HOST_NAME_MAX)).replace(/-+$/, "");
  }
  return hostNameProblem(name) === null ? name : "";
}

/** What an address field may hold, split into its parts (pasted `ssh://user@host:port`). */
export interface AddressParts {
  readonly host: string;
  readonly user: string | null;
  readonly port: string | null;
}

/** Splits a pasted address; `user` and `port` are `null` when the text has none. */
export function splitAddress(raw: string): AddressParts {
  let text = raw.trim().replace(/^ssh:\/\//i, "");
  text = text.replace(/\/.*$/, "");
  let user: string | null = null;
  const at = text.lastIndexOf("@");
  if (at >= 0) {
    user = text.slice(0, at);
    text = text.slice(at + 1);
  }
  let port: string | null = null;
  const bracket = /^\[([^\]]*)\](?::(\d+))?$/.exec(text);
  if (bracket !== null) {
    text = bracket[1] ?? "";
    port = bracket[2] ?? null;
  } else if (/^[^:]+:\d+$/.test(text)) {
    port = text.slice(text.indexOf(":") + 1);
    text = text.slice(0, text.indexOf(":"));
  }
  return { host: text, user: user === "" ? null : user, port };
}

/** Why an address or SSH user cannot go to `ssh` (`safe_word` in remote_machine.rs). */
export type TargetProblem =
  | { readonly code: "empty" }
  | { readonly code: "spaces" }
  | { readonly code: "leading_dash" }
  | { readonly code: "too_long" }
  | { readonly code: "invalid_char"; readonly chars: readonly string[] };

function wordProblem(raw: string, extra: string): TargetProblem | null {
  const value = raw.trim();
  if (value === "") return { code: "empty" };
  if (/\s/.test(value)) return { code: "spaces" };
  if (value.startsWith("-")) return { code: "leading_dash" };
  const invalid: string[] = [];
  for (const c of value) {
    if (/^[A-Za-z0-9._-]$/.test(c) || extra.includes(c)) continue;
    if (!invalid.includes(c)) invalid.push(c);
  }
  if (invalid.length > 0) return { code: "invalid_char", chars: invalid };
  if (value.length > 253) return { code: "too_long" };
  return null;
}

/** The address as `ssh` gets it: a name or IP address (IPv6 with colons). */
export function addressProblem(raw: string): TargetProblem | null {
  return wordProblem(raw, ":");
}

/** The SSH user: letters, digits, dots, dashes and underscores. */
export function userProblem(raw: string): TargetProblem | null {
  return wordProblem(raw, "");
}

/** The port as a number, or `null` when it is not 1..65535. */
export function parsePort(text: string): number | null {
  if (!/^\d{1,5}$/.test(text.trim())) return null;
  const port = Number(text.trim());
  return port >= 1 && port <= 65535 ? port : null;
}

/** Brand name of the system in an `os:` label (#919); anything else as written. */
export function systemName(os: string): string {
  switch (os.trim().toLowerCase()) {
    case "macos":
    case "mac":
    case "darwin":
      return "macOS";
    case "windows":
    case "win":
      return "Windows";
    case "linux":
      return "Linux";
    default:
      return os;
  }
}
