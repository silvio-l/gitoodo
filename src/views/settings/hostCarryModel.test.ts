import { describe, expect, it } from "vitest";
import type { CarryHostStatus, HostEntry } from "../../core/hostsApi";
import { carryLeaving, carryNotice, carryOn, toggledOff } from "./hostCarryModel";

const host = (carry?: boolean | null): HostEntry => ({
  name: "mini",
  ssh: "u@mini",
  max_workers: null,
  agents_off: [],
  checked: null,
  desktop: null,
  desktop_use: { mode: "off" },
  ...(carry === undefined ? {} : { carry }),
});

const status = (patch: Partial<CarryHostStatus> = {}): CarryHostStatus => ({
  on: true,
  same_user: true,
  in_sync: true,
  prefer: false,
  credentials: [],
  skipped: [],
  missing: [],
  ...patch,
});

describe("take my setup along", () => {
  it("is on by default for the same person's machines only", () => {
    expect(carryOn(host(), status())).toBe(true);
    expect(carryOn(host(), status({ same_user: false }))).toBe(false);
    expect(carryOn(host(), undefined)).toBe(false);
    expect(carryOn(host(true), status({ same_user: false }))).toBe(true);
    expect(carryOn(host(false), status())).toBe(false);
  });

  it("shows nothing when all is fine and one line when something blocks", () => {
    expect(carryNotice(host(), status())).toBeNull();
    expect(carryNotice(host(false), status({ error: "x" }))).toBeNull();
    expect(carryNotice(host(), status({ error: "unreachable" }))).toEqual({ kind: "failed" });
    expect(
      carryNotice(
        host(),
        status({
          missing: ["pnpm"],
          skipped: [{ item: ".git-hooks/pre-push", reason: "interpreter", missing: "bash" }],
        }),
      ),
    ).toEqual({ kind: "missing", programs: ["bash", "pnpm"] });
  });

  it("names the credentials this computer sets nowhere instead of leaving them out (#1413)", () => {
    expect(carryNotice(host(), status({ unset: ["FORGE_TOKEN", "A_TOKEN"] }))).toEqual({
      kind: "unset",
      names: ["A_TOKEN", "FORGE_TOKEN"],
    });
    // A failure or a missing program comes first; off, nothing shows.
    expect(carryNotice(host(), status({ unset: ["A_TOKEN"], error: "x" }))).toEqual({
      kind: "failed",
    });
    expect(carryNotice(host(), status({ unset: ["A_TOKEN"], missing: ["pnpm"] }))).toEqual({
      kind: "missing",
      programs: ["pnpm"],
    });
    expect(carryNotice(host(false), status({ unset: ["A_TOKEN"] }))).toBeNull();
  });

  it("takes a status the way the core sends it, with empty lists left out (blank window, 20.11.)", () => {
    // `crates/core/src/carry` skips empty lists when it serializes; a machine with nothing skipped
    // sends neither `skipped` nor `missing`, which made the settings throw and the window go blank.
    const wire = { on: true, same_user: true, in_sync: true, prefer: false } as CarryHostStatus;
    expect(carryNotice(host(), wire)).toBeNull();
    expect(carryNotice(host(), { ...wire, missing: ["pnpm"] })).toEqual({
      kind: "missing",
      programs: ["pnpm"],
    });
  });

  it("switches single credentials off by id", () => {
    expect(toggledOff([], "GH_TOKEN", false)).toEqual(["GH_TOKEN"]);
    expect(toggledOff(["A", "GH_TOKEN"], "GH_TOKEN", true)).toEqual(["A"]);
  });

  it("says what a switched-off machine still holds goes at its next contact (#1416)", () => {
    // Switched off while unreachable: its last answer says it still holds the setup.
    expect(carryLeaving(host(false), status({ held: true }))).toEqual({ kind: "all" });
    // Its next answer confirms the drop.
    expect(carryLeaving(host(false), status({ held: false }))).toBeNull();
    expect(carryLeaving(host(false), undefined)).toBeNull();
    expect(carryLeaving(host(true), status({ held: true }))).toBeNull();
    // One credential switched off: it goes, the rest stays.
    const some = { ...host(true), carry_off: ["FORGE_TOKEN"] };
    expect(carryLeaving(some, status({ held: true, credentials: ["FORGE_TOKEN", "B"] }))).toEqual({
      kind: "credentials",
      ids: ["FORGE_TOKEN"],
    });
    expect(carryLeaving(some, status({ held: true, credentials: ["B"] }))).toBeNull();
  });
});
