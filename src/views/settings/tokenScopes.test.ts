import { describe, expect, it } from "vitest";
import type { AccountPermissions } from "../../core/types";
import {
  dismissHint,
  featureAllowed,
  missingScopeNames,
  pendingHints,
  scopeGaps,
} from "./tokenScopes";

const GITHUB: AccountPermissions = {
  account: "gh",
  missing: [{ scope: "repo", need: "required", feature: "sync" }],
  blocks_sync: true,
};

const ORG: AccountPermissions = {
  account: "org",
  missing: [
    { scope: "write:repository", need: "optional", feature: "work" },
    { scope: "write:organization", need: "optional", feature: "manage_repos" },
  ],
  blocks_sync: false,
};

const FORGEJO: AccountPermissions = {
  account: "fj",
  missing: [{ scope: "write:issue", need: "optional", feature: "answer" }],
  blocks_sync: false,
};

const MIXED: AccountPermissions = {
  account: "mx",
  missing: [
    { scope: "write:issue", need: "optional", feature: "answer" },
    { scope: "read:issue", need: "required", feature: "sync" },
  ],
  blocks_sync: true,
};

const GITLAB: AccountPermissions = {
  account: "gl",
  missing: [{ scope: "api", need: "optional", feature: "answer" }],
  blocks_sync: false,
};

describe("scopeGaps", () => {
  it("splits required from optional scopes and flags blocked sync", () => {
    expect(scopeGaps(MIXED)).toEqual({
      required: ["read:issue"],
      optional: ["write:issue"],
      manage: [],
      blocksSync: true,
    });
    expect(scopeGaps(FORGEJO)).toEqual({
      required: [],
      optional: ["write:issue"],
      manage: [],
      blocksSync: false,
    });
  });

  it("keeps the scopes for creating and deleting repos on their own line (#978)", () => {
    expect(scopeGaps(ORG)).toEqual({
      required: [],
      optional: ["write:repository"],
      manage: ["write:organization"],
      blocksSync: false,
    });
    expect(missingScopeNames(ORG)).toEqual(["write:repository", "write:organization"]);
  });

  it("is null without a gap", () => {
    expect(scopeGaps(undefined)).toBeNull();
    expect(scopeGaps({ account: "x", missing: [], blocks_sync: false })).toBeNull();
  });

  it("names required scopes first for the renew wizard", () => {
    expect(missingScopeNames(MIXED)).toEqual(["read:issue", "write:issue"]);
    expect(missingScopeNames(undefined)).toEqual([]);
  });
});

describe("featureAllowed", () => {
  it("switches off only the feature of an optional gap", () => {
    expect(featureAllowed(FORGEJO, "answer")).toBe(false);
    expect(featureAllowed(FORGEJO, "sync")).toBe(true);
    expect(featureAllowed(GITLAB, "answer")).toBe(false);
    expect(featureAllowed(GITLAB, "sync")).toBe(true);
  });

  it("switches off everything when sync is blocked, nothing for unknown accounts", () => {
    expect(featureAllowed(GITHUB, "answer")).toBe(false);
    expect(featureAllowed(undefined, "answer")).toBe(true);
  });
});

describe("hints", () => {
  it("shows each gap once and again when the gap changes", () => {
    const list = [GITHUB, FORGEJO];
    const dismissed = dismissHint([], FORGEJO, list);
    expect(pendingHints(list, dismissed).map((p) => p.account)).toEqual(["gh"]);
    const wider: AccountPermissions = {
      ...FORGEJO,
      missing: [...FORGEJO.missing, ...GITLAB.missing],
    };
    expect(pendingHints([wider], dismissed).map((p) => p.account)).toEqual(["fj"]);
  });

  it("raises no hint for a gap of only the repo management scopes (#978)", () => {
    const manageOnly: AccountPermissions = {
      account: "org",
      missing: [{ scope: "write:organization", need: "optional", feature: "manage_repos" }],
      blocks_sync: false,
    };
    expect(pendingHints([manageOnly], [])).toEqual([]);
    expect(pendingHints([ORG], []).map((p) => p.account)).toEqual(["org"]);
  });

  it("forgets dismissed keys of gaps that are gone", () => {
    const dismissed = dismissHint(["old:repo"], FORGEJO, [FORGEJO]);
    expect(dismissed).toEqual([`fj:write:issue`]);
  });
});
