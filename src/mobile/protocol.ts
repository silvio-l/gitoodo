// Compatibility between the phone and a desktop of another build (docs/mobile.md,
// "Compatibility"); the same rules as crates/mobile-protocol/src/compat.rs. The page comes from
// the desktop it talks to, so it differs only when it is still open from before an update; the
// native app from a store differs for a while after every release.

/**
 * The protocol version this build speaks: 2 since the phone's item actions (#1876), 3 since the
 * orchestrator ops (#1895). `VERSION` in crates/mobile-protocol/src/compat.rs.
 */
export const VERSION = 3;

/** The oldest desktop version this build still talks to; `MIN_PEER` in compat.rs. */
export const MIN_PEER = 1;

/** A feature beyond the ops every version knows; the phone shows it only when the desktop lists it. */
export type Capability =
  | "item_actions"
  | "orchestrator"
  | "snoozed"
  | "status"
  | "releases"
  | "history"
  | "feedback"
  | "memory"
  | "merge_blocks";

/** The capabilities this build knows, with the version each arrived in. */
const CAPABILITIES: readonly (readonly [Capability, number])[] = [
  ["item_actions", 2],
  ["orchestrator", 3],
];

/**
 * Capabilities a desktop only has when it lists them, whatever its version (`LISTED_ONLY` in
 * compat.rs): the snoozed list and `unsnooze` (#2118), the status page (#2115), the releases and
 * the overview (#2060), the detail page's whole history (#2114), and feedback (#2116), which also
 * needs a build with a feedback relay, so only the desktop knows, the "Remember?" cards
 * (#2236) and the cards of merges held back (#3032).
 */
const LISTED_ONLY: readonly Capability[] = [
  "snoozed",
  "status",
  "releases",
  "history",
  "feedback",
  "memory",
  "merge_blocks",
];

/** The range a desktop speaks, as it names it in `sync` and in a version refusal. */
export interface Protocol {
  readonly version: number;
  readonly min: number;
}

/**
 * The version to talk in with a desktop that speaks `peer` and, when it says so, as low as
 * `peerMin`: `outdated` when the desktop no longer serves this build, `desktop_outdated` when
 * the desktop is too old for it.
 */
export function negotiate(
  peer: number,
  peerMin?: number,
): number | "outdated" | "desktop_outdated" {
  if (peer < MIN_PEER) return "desktop_outdated";
  if (peer <= VERSION) return peer;
  return (peerMin ?? peer) <= VERSION ? VERSION : "outdated";
}

/** What a desktop of `version` offers when it lists no capabilities (one before the window). */
export function implied(version: number): Capability[] {
  return CAPABILITIES.filter(([, since]) => since <= version).map(([cap]) => cap);
}

/** The range in `value` (a sync reply or a refusal's data), if it carries a valid one. */
export function protocolOf(value: unknown): Protocol | null {
  const protocol = (value as { protocol?: unknown } | null)?.protocol;
  if (typeof protocol !== "object" || protocol === null) return null;
  const { version, min } = protocol as Record<string, unknown>;
  return typeof version === "number" && typeof min === "number" ? { version, min } : null;
}

/**
 * The capabilities to go by in a sync reply: the listed ones this build knows (a newer desktop's
 * unknown ones are left out), or those the version `spoken` implies when the desktop lists none.
 */
export function capabilitiesOf(reply: unknown, spoken: number): Capability[] {
  const caps = (reply as { caps?: unknown } | null)?.caps;
  if (!Array.isArray(caps)) return implied(spoken);
  const known = new Set<unknown>([...CAPABILITIES.map(([cap]) => cap), ...LISTED_ONLY]);
  return caps.filter((cap): cap is Capability => known.has(cap));
}

/** Whether the desktop speaks a newer version than this build: a newer build is available. */
export function newerPeer(reply: unknown): boolean {
  return (protocolOf(reply)?.version ?? 0) > VERSION;
}
