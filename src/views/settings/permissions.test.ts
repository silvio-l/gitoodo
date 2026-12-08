import { describe, expect, it } from "vitest";
import { localNetworkNote, notifyHint, skillAccess } from "./permissions";

describe("skillAccess", () => {
  it("asks for the folder only in the store build", () => {
    expect(skillAccess({ store: true, os: "macos" })).toBe("pick-folder");
    expect(skillAccess({ store: false, os: "macos" })).toBe("direct");
    expect(skillAccess({ store: false, os: "windows" })).toBe("direct");
  });

  it("writes directly until the build type is known", () => {
    expect(skillAccess(null)).toBe("direct");
  });
});

describe("localNetworkNote", () => {
  const base = { busy: false, waitedLong: false, errorKind: null, applies: true } as const;

  it("names the macOS prompt once a check of a local forge runs for a while", () => {
    expect(localNetworkNote({ ...base, busy: true, waitedLong: true })).toBe("waiting");
  });

  it("stays quiet during the first seconds of a check", () => {
    expect(localNetworkNote({ ...base, busy: true })).toBeNull();
  });

  it("points an unreachable local forge at the local-network permission", () => {
    expect(localNetworkNote({ ...base, errorKind: "forge_unreachable" })).toBe("blocked");
  });

  it("gives no note for other errors, an idle form or where it does not apply", () => {
    expect(localNetworkNote(base)).toBeNull();
    expect(localNetworkNote({ ...base, errorKind: "token_rejected" })).toBeNull();
    expect(localNetworkNote({ ...base, errorKind: "tls" })).toBeNull();
    expect(
      localNetworkNote({ ...base, applies: false, errorKind: "forge_unreachable" }),
    ).toBeNull();
    expect(localNetworkNote({ ...base, applies: false, busy: true, waitedLong: true })).toBeNull();
  });
});

describe("notifyHint", () => {
  it("names the denial only when the system reports it", () => {
    expect(notifyHint("denied")).toBe("denied");
    expect(notifyHint("granted")).toBe("general");
    expect(notifyHint("unknown")).toBe("general");
    expect(notifyHint("undecided")).toBe("undecided");
    expect(notifyHint(null)).toBe("general");
  });
});
