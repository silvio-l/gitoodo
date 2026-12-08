import { describe, expect, it } from "vitest";
import type { SelfUpdateState, UpdateRefusal } from "../../core/api";
import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import { noticeOf, phaseBusy, phaseLine, refusalKey } from "./model";

const settings = (extra: Partial<Settings>): Settings => extra as Settings;
const idle: SelfUpdateState = { supported: true, phase: { kind: "idle" } };

describe("in-app update (#1569)", () => {
  it("words every refusal and says nothing changed where nothing was installed", () => {
    const reasons: UpdateRefusal[] = [
      "location",
      "noPackage",
      "offline",
      "download",
      "checksum",
      "archive",
      "signature",
      "gatekeeper",
      "version",
      "install",
    ];
    for (const reason of reasons) {
      expect(t(refusalKey(reason))).not.toBe(refusalKey(reason));
    }
    expect(t(refusalKey("signature"))).toContain("Nothing was changed");
    expect(t(refusalKey("checksum"))).toContain("Nothing was changed");
  });

  it("is busy while it downloads or installs", () => {
    expect(phaseBusy({ kind: "preparing", version: "1.2.0" })).toBe(true);
    expect(phaseBusy({ kind: "installing", version: "1.2.0" })).toBe(true);
    expect(phaseBusy({ kind: "ready", version: "1.2.0" })).toBe(false);
    expect(phaseBusy({ kind: "failed", reason: "download" })).toBe(false);
    expect(phaseLine({ kind: "idle" })).toBeNull();
    expect(phaseLine({ kind: "ready", version: "1.2.0" })).toEqual({
      key: "selfUpdate.ready",
      version: "1.2.0",
    });
  });

  it("explains the automatic update once, only where the app updates itself", () => {
    expect(noticeOf(idle, settings({}))).toEqual({ kind: "explain" });
    expect(noticeOf(idle, settings({ auto_update_explained: true }))).toBeNull();
    expect(noticeOf({ ...idle, supported: false }, settings({}))).toBeNull();
    expect(noticeOf(null, settings({}))).toBeNull();
    expect(noticeOf(idle, null)).toBeNull();
  });

  it("names a prepared update once the explanation was closed", () => {
    const ready: SelfUpdateState = { supported: true, phase: { kind: "ready", version: "1.3.0" } };
    expect(noticeOf(ready, settings({ auto_update_explained: true }))).toEqual({
      kind: "ready",
      version: "1.3.0",
    });
    expect(noticeOf(ready, settings({}))).toEqual({ kind: "explain" });
  });
});
