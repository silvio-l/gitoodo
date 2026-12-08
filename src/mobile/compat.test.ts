import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { MobileError, type MobileItem } from "./client";
import { failureText, sections } from "./model";
import {
  MIN_PEER,
  VERSION,
  capabilitiesOf,
  implied,
  negotiate,
  newerPeer,
  protocolOf,
} from "./protocol";

// The phone's side of the compatibility window (docs/mobile.md, "Compatibility"): the recorded
// calls and replies of every served version (crates/mobile-protocol/compat/v<N>.json), which the
// desktop's tests (crates/core/src/mobile/compat_tests.rs) check from the other side.

interface Fixture {
  readonly version: number;
  readonly calls: readonly { readonly op: string }[];
  readonly replies: Readonly<Record<string, unknown>>;
  readonly refusals: readonly { readonly error: string; readonly data?: unknown }[];
}

const compatRs = readFileSync("crates/mobile-protocol/src/compat.rs", "utf8");
const constant = (name: string): number =>
  Number(new RegExp(`pub const ${name}: u8 = (\\d+);`).exec(compatRs)?.[1]);
const fixture = (version: number): Fixture =>
  JSON.parse(
    readFileSync(`crates/mobile-protocol/compat/v${String(version)}.json`, "utf8"),
  ) as Fixture;
const served = Array.from({ length: VERSION - MIN_PEER + 1 }, (_, i) => MIN_PEER + i);

describe("compatibility with desktops of other versions", () => {
  it("speaks the same window as the Rust side", () => {
    expect(VERSION).toBe(constant("VERSION"));
    expect(MIN_PEER).toBe(constant("MIN_PEER"));
    for (const version of served) expect(fixture(version).version).toBe(version);
  });

  it("meets a desktop inside the window and names the side to update outside it", () => {
    for (const version of served) expect(negotiate(version)).toBe(version);
    expect(negotiate(MIN_PEER - 1)).toBe("desktop_outdated");
    expect(negotiate(VERSION + 1)).toBe("outdated");
    expect(negotiate(VERSION + 1, VERSION + 1)).toBe("outdated");
    expect(negotiate(VERSION + 2, MIN_PEER)).toBe(VERSION);
  });

  it.each(served)("reads the replies of a version-%i desktop", (version) => {
    const { replies, refusals } = fixture(version);
    for (const name of ["sync", "sync_unchanged"]) {
      // A desktop before the window lists no capabilities: its version implies them.
      expect(capabilitiesOf(replies[name], version)).toEqual(implied(version));
      expect(newerPeer(replies[name])).toBe(false);
    }
    const items = (replies["sync"] as { items: readonly MobileItem[] }).items;
    const list = sections(items);
    expect(list.questions.length + list.approvals.length + list.others.length).toBe(items.length);
    // Every recorded refusal has a text.
    for (const refusal of refusals) {
      expect(failureText(new MobileError(refusal.error, refusal.data))).not.toBeNull();
    }
  });

  it("calls only what a desktop of each version offers", () => {
    const opsOf = (version: number) => new Set(fixture(version).calls.map((call) => call.op));
    const base = opsOf(MIN_PEER);
    for (const version of served) {
      const caps = implied(version);
      for (const op of opsOf(version)) {
        const viaCap =
          (caps.includes("item_actions") && ["close", "finish", "tick", "snooze"].includes(op)) ||
          (caps.includes("orchestrator") && ["repos", "sessions", "autopilot"].includes(op));
        expect(base.has(op) || viaCap, `v${String(version)} ${op}`).toBe(true);
      }
    }
  });

  it("tolerates what a newer desktop adds", () => {
    const reply = {
      version: "v9",
      items: [],
      protocol: { version: VERSION + 2, min: MIN_PEER, build: "x" },
      caps: ["item_actions", "teleport", "orchestrator"],
      weather: "fine",
    };
    expect(capabilitiesOf(reply, VERSION)).toEqual(["item_actions", "orchestrator"]);
    // The snoozed list is listed or absent, never implied by a version (#2118).
    expect(capabilitiesOf({ caps: ["snoozed"] }, VERSION)).toEqual(["snoozed"]);
    expect(implied(VERSION)).not.toContain("snoozed");
    expect(newerPeer(reply)).toBe(true);
    expect(protocolOf(reply)).toEqual({ version: VERSION + 2, min: MIN_PEER });
    expect(protocolOf({ protocol: "x" })).toBeNull();
    // A newer desktop that dropped a capability: the phone hides it.
    expect(capabilitiesOf({ caps: ["orchestrator"] }, VERSION)).toEqual(["orchestrator"]);
  });
});
