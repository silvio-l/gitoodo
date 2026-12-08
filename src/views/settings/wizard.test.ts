import { describe, expect, it } from "vitest";
import type { AccountConfig, ScopeFeature, TokenCheck } from "../../core/types";
import {
  blockingScopes,
  canAdvance,
  checkPassed,
  hostLabel,
  hostRefused,
  hostValid,
  initialWizard,
  isTokenFilled,
  REQUIRED_SCOPES,
  missingScopeRows,
  reduceWizard,
  rightsConfirmed,
  stepMarks,
  tokenPageUrl,
  type WizardAction,
  type WizardState,
} from "./wizard";

const ACCOUNT: AccountConfig = {
  id: "acc-1",
  kind: "gitea",
  label: "Forgejo NAS",
  base_url: "http://nas.example:3000",
  login: "silvio",
};

/** The core's classification (`crates/core/src/forge/scopes.rs`) for the scopes the tests use. */
function feature(scope: string): ScopeFeature {
  if (scope === "write:repository") return "work";
  if (scope === "write:organization" || scope === "delete_repo") return "manage_repos";
  return /^read:|^repo$/.test(scope) ? "sync" : "answer";
}

function check(missing: string[] = []): TokenCheck {
  return {
    login: "silvio",
    display_name: null,
    avatar_url: null,
    missing_scopes: missing,
    missing: missing.map((scope) => ({
      scope,
      need: feature(scope) === "sync" ? "required" : "optional",
      feature: feature(scope),
    })),
  };
}

function run(state: WizardState, ...actions: WizardAction[]): WizardState {
  return actions.reduce(reduceWizard, state);
}

/** Wizard on step 3 with a valid Gitea host and an empty token field. */
function atPasteEmpty(): WizardState {
  return run(
    initialWizard(),
    { type: "baseUrl", baseUrl: "nas.example:3000/" },
    { type: "resolve" },
    { type: "resolved", baseUrl: "http://nas.example:3000" },
    { type: "confirm", confirmed: true },
    { type: "next" },
  );
}

/** Wizard on step 3 with a pasted token. */
function atPaste(): WizardState {
  return reduceWizard(atPasteEmpty(), { type: "token", filled: true });
}

describe("wizard steps", () => {
  it("starts on step 1 and blocks Next until an address is typed", () => {
    const start = initialWizard();
    expect(start.step).toBe(1);
    expect(canAdvance(start)).toBe(false);
    expect(reduceWizard(start, { type: "next" })).toBe(start);
    expect(canAdvance(reduceWizard(start, { type: "baseUrl", baseUrl: "  " }))).toBe(false);
    const typed = reduceWizard(start, { type: "baseUrl", baseUrl: "nas.example:3000" });
    expect(canAdvance(typed)).toBe(true);
  });

  it("refuses a malformed address on Next without a request and marks the field", () => {
    const typed = reduceWizard(initialWizard(), { type: "baseUrl", baseUrl: "ftp://nas.example" });
    expect(canAdvance(typed)).toBe(true);
    const refused = reduceWizard(typed, { type: "resolve" });
    expect(refused.busy).toBe(false);
    expect(refused.step).toBe(1);
    expect(refused.error).toBe("invalid_host");
    expect(hostRefused(refused)).toBe(true);
    const edited = reduceWizard(refused, { type: "baseUrl", baseUrl: "https://nas.example" });
    expect(edited.error).toBeNull();
    expect(hostRefused(edited)).toBe(false);
  });

  it("takes the base URL the core resolved when leaving step 1, never guessing a scheme", () => {
    const typed = reduceWizard(initialWizard(), { type: "baseUrl", baseUrl: "nas.example:3000/" });
    expect(reduceWizard(typed, { type: "next" })).toBe(typed);
    const busy = reduceWizard(typed, { type: "resolve" });
    expect(busy.busy).toBe(true);
    expect(busy.baseUrl).toBe("nas.example:3000/");
    const state = atPaste();
    expect(state.step).toBe(3);
    expect(state.baseUrl).toBe("http://nas.example:3000");
    expect(tokenPageUrl("gitea", state.baseUrl)).toBe(
      "http://nas.example:3000/user/settings/applications",
    );
  });

  it("stays on step 1 with the error kind when nothing is reachable", () => {
    const busy = run(
      initialWizard(),
      { type: "baseUrl", baseUrl: "down.example" },
      { type: "resolve" },
    );
    const failed = reduceWizard(busy, {
      type: "failed",
      error: { kind: "forge_unreachable", message: "" },
    });
    expect(failed.step).toBe(1);
    expect(failed.busy).toBe(false);
    expect(failed.error).toBe("forge_unreachable");
    expect(reduceWizard(failed, { type: "resolve" }).error).toBeNull();
  });

  it("presets the public host when the forge changes", () => {
    const github = reduceWizard(initialWizard(), { type: "kind", kind: "github" });
    expect(github.baseUrl).toBe("https://github.com");
    expect(canAdvance(github)).toBe(true);
    const gitlab = reduceWizard(github, { type: "kind", kind: "gitlab" });
    expect(gitlab.baseUrl).toBe("https://gitlab.com");
  });

  it("goes to success only after the account was added", () => {
    const busy = reduceWizard(atPaste(), { type: "submit" });
    expect(busy.busy).toBe(true);
    expect(canAdvance(busy)).toBe(false);
    const checked = reduceWizard(busy, { type: "checked", check: check() });
    expect(checked.step).toBe(3);
    expect(checked.busy).toBe(true);
    const done = reduceWizard(checked, {
      type: "added",
      added: { account: ACCOUNT, check: check() },
    });
    expect(done.step).toBe(4);
    expect(done.busy).toBe(false);
    expect(done.added).toEqual(ACCOUNT);
    expect(reduceWizard(done, { type: "back" })).toBe(done);
  });

  it("goes to the failed step 4 when scopes are missing, retry returns to step 2", () => {
    const failed = run(
      atPaste(),
      { type: "submit" },
      {
        type: "checked",
        check: check(["read:issue", "write:issue"]),
      },
    );
    expect(failed.step).toBe(4);
    expect(failed.added).toBeNull();
    expect(failed.missingScopes).toEqual(["read:issue", "write:issue"]);
    const retry = reduceWizard(failed, { type: "retry" });
    expect(retry.step).toBe(2);
    expect(retry.missingScopes).toEqual([]);
  });

  it("stays on step 3 with the error kind when the check fails", () => {
    const failed = run(
      atPaste(),
      { type: "submit" },
      { type: "failed", error: { kind: "token_rejected", message: "rejected" } },
    );
    expect(failed.step).toBe(3);
    expect(failed.busy).toBe(false);
    expect(failed.error).toBe("token_rejected");
    const again = reduceWizard(failed, { type: "submit" });
    expect(again.error).toBeNull();
    expect(again.busy).toBe(true);
  });

  it("keeps the wait a rate limit named until the next try (#337)", () => {
    const failed = run(
      atPaste(),
      { type: "submit" },
      {
        type: "failed",
        error: { kind: "rate_limited", message: "", retry_after_secs: 120 },
      },
    );
    expect(failed.step).toBe(3);
    expect(failed.error).toBe("rate_limited");
    expect(failed.errorWait).toBe(120);
    expect(reduceWizard(failed, { type: "submit" }).errorWait).toBeNull();
    const plain = run(
      atPaste(),
      { type: "submit" },
      { type: "failed", error: { kind: "rate_limited", message: "" } },
    );
    expect(plain.errorWait).toBeNull();
  });

  it("treats a 403 naming a scope as a missing scope", () => {
    const failed = run(
      atPaste(),
      { type: "submit" },
      {
        type: "failed",
        error: { kind: "token_forbidden", message: "forbidden", missing_scope: "read:issue" },
      },
    );
    expect(failed.step).toBe(4);
    expect(failed.missingScopes).toEqual(["read:issue"]);
  });

  it("always starts at the forge: replacing a stored token is the compact dialog's", () => {
    const start = initialWizard({ mode: "orchestrator" });
    expect(start.step).toBe(1);
    expect(start.mode).toBe("orchestrator");
    expect(start).not.toHaveProperty("replaces");
  });

  it("ignores results that arrive outside step 3", () => {
    const start = initialWizard();
    expect(reduceWizard(start, { type: "checked", check: check(["repo"]) })).toBe(start);
    expect(reduceWizard(start, { type: "submit" })).toBe(start);
  });
});

describe("confirming the token permissions (#732)", () => {
  /** Wizard on step 2 with a resolved Gitea host, starting in `mode`. */
  function atCreate(mode?: "questions" | "direct" | "orchestrator"): WizardState {
    return run(
      initialWizard({ mode }),
      { type: "baseUrl", baseUrl: "nas.example:3000" },
      { type: "resolve" },
      { type: "resolved", baseUrl: "http://nas.example:3000" },
    );
  }

  it("preselects the mode it was opened with, plain answering otherwise", () => {
    expect(atCreate("orchestrator").mode).toBe("orchestrator");
    expect(atCreate("direct").mode).toBe("direct");
    expect(atCreate().mode).toBe("questions");
  });

  it("holds Next on step 2 until the permissions are confirmed", () => {
    const create = atCreate("orchestrator");
    expect(create.step).toBe(2);
    expect(rightsConfirmed(create)).toBe(false);
    expect(canAdvance(create)).toBe(false);
    expect(reduceWizard(create, { type: "next" })).toBe(create);
    const confirmed = reduceWizard(create, { type: "confirm", confirmed: true });
    expect(canAdvance(confirmed)).toBe(true);
    expect(reduceWizard(confirmed, { type: "next" }).step).toBe(3);
    const unticked = reduceWizard(confirmed, { type: "confirm", confirmed: false });
    expect(canAdvance(unticked)).toBe(false);
  });

  it("resets the confirmation only for a mode that needs more", () => {
    const direct = run(atCreate("direct"), { type: "confirm", confirmed: true });
    const less = reduceWizard(direct, { type: "mode", mode: "questions" });
    expect(less.mode).toBe("questions");
    expect(rightsConfirmed(less)).toBe(true);
    // Back to the confirmed mode: still covered.
    expect(rightsConfirmed(reduceWizard(less, { type: "mode", mode: "direct" }))).toBe(true);
    const more = reduceWizard(less, { type: "mode", mode: "orchestrator" });
    expect(rightsConfirmed(more)).toBe(false);
    expect(more.confirmedFor).toBeNull();
    // Stepping down again does not bring the lost confirmation back.
    expect(rightsConfirmed(reduceWizard(more, { type: "mode", mode: "questions" }))).toBe(false);
  });

  it("asks again after a failed check and keeps it on the way back from step 3", () => {
    const paste = atPaste();
    const previous = reduceWizard(paste, { type: "back" });
    expect(previous.step).toBe(2);
    expect(rightsConfirmed(previous)).toBe(true);
    const failed = run(
      paste,
      { type: "submit" },
      { type: "checked", check: check(["read:issue"]) },
    );
    const retry = reduceWizard(failed, { type: "retry" });
    expect(retry.step).toBe(2);
    expect(rightsConfirmed(retry)).toBe(false);
  });

  it("choices outside step 2 change nothing", () => {
    const start = initialWizard();
    expect(reduceWizard(start, { type: "confirm", confirmed: true })).toBe(start);
    expect(reduceWizard(start, { type: "mode", mode: "direct" })).toBe(start);
  });
});

describe("progress bars", () => {
  it("marks done, current and open steps", () => {
    const state = run(
      initialWizard(),
      { type: "baseUrl", baseUrl: "nas.example" },
      { type: "resolve" },
      { type: "resolved", baseUrl: "https://nas.example" },
    );
    expect(stepMarks(state)).toEqual(["done", "current", "open", "open"]);
  });

  it("marks a failed check on step 3 with the error bar", () => {
    const failed = run(
      atPaste(),
      { type: "submit" },
      { type: "failed", error: { kind: "forge_unreachable", message: "down" } },
    );
    expect(stepMarks(failed)).toEqual(["done", "done", "failed", "open"]);
  });

  it("marks missing scopes as failed last step and success as all done", () => {
    const missing = run(
      atPaste(),
      { type: "submit" },
      {
        type: "checked",
        check: check(["repo"]),
      },
    );
    expect(stepMarks(missing)).toEqual(["done", "done", "done", "failed"]);
    const done = run(
      atPaste(),
      { type: "submit" },
      {
        type: "added",
        added: { account: ACCOUNT, check: check() },
      },
    );
    expect(stepMarks(done)).toEqual(["done", "done", "done", "done"]);
  });
});

describe("scope display", () => {
  it("shows one row per missing scope without blanks and duplicates", () => {
    expect(missingScopeRows([" read_api", "api", "", "api"])).toEqual(["read_api", "api"]);
    expect(missingScopeRows([])).toEqual([]);
  });
});

describe("hosts and token pages", () => {
  it("accepts only http(s) hosts", () => {
    expect(hostValid("")).toBe(false);
    expect(hostValid("ftp://nas.example")).toBe(false);
    expect(hostValid("http://192.168.1.20:3000")).toBe(true);
    expect(hostLabel("https://nas.example:3000/")).toBe("nas.example:3000");
  });

  it("links to the token page of each forge", () => {
    expect(tokenPageUrl("gitea", "https://nas.example/")).toBe(
      "https://nas.example/user/settings/applications",
    );
    expect(tokenPageUrl("github", "https://api.github.com")).toBe(
      "https://github.com/settings/tokens/new?scopes=repo,read:user&description=Gitoodo",
    );
    expect(tokenPageUrl("github", "https://ghe.example")).toMatch(
      /^https:\/\/ghe\.example\/settings\/tokens\/new\?/,
    );
    expect(tokenPageUrl("gitlab", "https://gitlab.com")).toBe(
      "https://gitlab.com/-/user_settings/personal_access_tokens?name=Gitoodo&scopes=api",
    );
  });
});

describe("empty token (wizard-token / wizard-check / wizard-error)", () => {
  it("treats whitespace-only input as empty", () => {
    expect(isTokenFilled("")).toBe(false);
    expect(isTokenFilled(" \t\n")).toBe(false);
    expect(isTokenFilled(" abc ")).toBe(true);
  });

  it("disables the check while the field is empty and raises no error", () => {
    const empty = atPasteEmpty();
    expect(canAdvance(empty)).toBe(false); // wizard-check disabled
    expect(reduceWizard(empty, { type: "submit" })).toBe(empty);
    expect(empty.error).toBeNull(); // wizard-error not rendered
    const typed = reduceWizard(empty, { type: "token", filled: isTokenFilled("  ") });
    expect(canAdvance(typed)).toBe(false);
  });

  it("enables the check once typed, disables it again when cleared", () => {
    const typed = reduceWizard(atPasteEmpty(), { type: "token", filled: true });
    expect(canAdvance(typed)).toBe(true);
    const cleared = reduceWizard(typed, { type: "token", filled: false });
    expect(canAdvance(cleared)).toBe(false);
  });

  it("shows an error only after a real check failure and keeps it across the next edit path", () => {
    const failed = run(
      atPaste(),
      { type: "submit" },
      { type: "failed", error: { kind: "token_rejected", message: "rejected" } },
    );
    expect(failed.error).toBe("token_rejected");
    expect(canAdvance(failed)).toBe(true);
    const back = reduceWizard(failed, { type: "back" });
    expect(back.tokenFilled).toBe(false);
  });
});

describe("what each mode cannot do without (#978)", () => {
  it("blocks on writing for working directly and the orchestrator, never on repo management", () => {
    const missing = check(["write:repository", "write:organization"]);
    expect(blockingScopes(missing, "questions")).toEqual([]);
    expect(checkPassed(missing, "questions")).toBe(true);
    expect(blockingScopes(missing, "direct")).toEqual(["write:repository"]);
    expect(blockingScopes(missing, "orchestrator")).toEqual(["write:repository"]);
    expect(checkPassed(check(["write:organization"]), "orchestrator")).toBe(true);
    expect(checkPassed(check(["delete_repo"]), "orchestrator")).toBe(true);
    expect(checkPassed(check(["read:issue"]), "questions")).toBe(false);
  });

  it("goes on to store the token when only optional scopes are missing", () => {
    const orchestrator: WizardState = { ...atPaste(), mode: "orchestrator" };
    const busy = reduceWizard(orchestrator, { type: "submit" });
    const optional = reduceWizard(busy, { type: "checked", check: check(["write:organization"]) });
    expect(optional).toBe(busy);
    const lacking = reduceWizard(busy, {
      type: "checked",
      check: check(["write:repository", "write:organization"]),
    });
    expect(lacking.step).toBe(4);
    expect(lacking.missingScopes).toEqual(["write:repository"]);
  });
});

describe("REQUIRED_SCOPES", () => {
  it("asks for no notification scopes since the Eingang is gone", () => {
    for (const scopes of Object.values(REQUIRED_SCOPES)) {
      expect(scopes.some((s) => s.includes("notification"))).toBe(false);
    }
  });
});
