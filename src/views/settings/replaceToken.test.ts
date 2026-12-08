import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { AccountConfig, Replacement, TokenCheck } from "../../core/types";
import { ReplaceTokenBody } from "./ReplaceTokenDialog";
import {
  canSave,
  canSaveAnyway,
  INITIAL_REPLACE,
  markedScopes,
  reduceReplace,
  REPLACE_PROBLEM_ID,
  tokenProblem,
  type ReplaceAction,
  type ReplaceState,
} from "./replaceToken";

const ACCOUNT: AccountConfig = {
  id: "fj",
  kind: "gitea",
  label: "Forgejo at home",
  base_url: "https://nas.example",
  login: "alex",
};

function check(missing: string[] = []): TokenCheck {
  return {
    login: "alex",
    display_name: null,
    avatar_url: null,
    missing_scopes: missing,
    missing: missing.map((scope) => ({ scope, need: "optional", feature: "answer" })),
  };
}

function run(...actions: ReplaceAction[]): ReplaceState {
  return actions.reduce(reduceReplace, INITIAL_REPLACE);
}

const PASTED: ReplaceAction = { type: "input", value: "  pasted-value \n" };

function answered(result: Replacement): ReplaceState {
  return run(PASTED, { type: "submit" }, { type: "result", result });
}

function render(state: ReplaceState, adminScope = false): string {
  return renderToStaticMarkup(
    createElement(ReplaceTokenBody, {
      account: ACCOUNT,
      mode: "orchestrator",
      adminScope,
      state,
      titleId: "rt",
      onInput: () => undefined,
      onReveal: () => undefined,
      onSave: () => undefined,
      onClose: () => undefined,
    }),
  );
}

/** Attributes of the element with `data-testid="<testId>"`. */
function attrs(html: string, testId: string): Map<string, string> {
  const tag = new RegExp(`<[a-z]+\\s[^>]*data-testid="${testId}"[^>]*>`).exec(html)?.[0];
  if (tag === undefined) throw new Error(`no element with data-testid="${testId}"`);
  return new Map([...tag.matchAll(/([a-z-]+)="([^"]*)"/g)].map((m) => [m[1] ?? "", m[2] ?? ""]));
}

describe("replace token state", () => {
  it("saves only something besides whitespace", () => {
    expect(canSave(INITIAL_REPLACE)).toBe(false);
    const blank = run({ type: "input", value: " \n\t" });
    expect(canSave(blank)).toBe(false);
    expect(reduceReplace(blank, { type: "submit" })).toBe(blank);
    expect(canSave(run(PASTED))).toBe(true);
  });

  it("runs one check at a time and ignores input meanwhile", () => {
    const busy = run(PASTED, { type: "submit" });
    expect(busy.phase.kind).toBe("busy");
    expect(canSave(busy)).toBe(false);
    expect(reduceReplace(busy, { type: "submit" })).toBe(busy);
    expect(reduceReplace(busy, { type: "input", value: "x" })).toBe(busy);
  });

  it("maps every reply of the core", () => {
    const other = answered({ state: "other_user", login: "sam", expected: "alex" });
    expect(other.phase).toEqual({ kind: "other_user", login: "sam", expected: "alex" });
    expect(tokenProblem(other.phase)).toBe(true);

    const refused = answered({ state: "refused", check: check(["read:issue"]) });
    expect(refused.phase).toEqual({ kind: "refused", missing: ["read:issue"] });
    expect(canSaveAnyway(refused)).toBe(false);
    expect(canSave(refused)).toBe(false);

    const missing = answered({ state: "missing_scopes", check: check(["write:issue"]) });
    expect(canSaveAnyway(missing)).toBe(true);
    expect(markedScopes(missing.phase)).toEqual(["write:issue"]);
    expect(tokenProblem(missing.phase)).toBe(false);
  });

  it("keeps the field for a retry after a failure, clears it once saved", () => {
    const failed = run(
      PASTED,
      { type: "submit" },
      {
        type: "failed",
        error: { kind: "forge_unreachable", message: "" },
      },
    );
    expect(failed.phase).toEqual({ kind: "error", error: "forge_unreachable" });
    expect(canSave(failed)).toBe(true);

    const revealed = run(
      PASTED,
      { type: "reveal" },
      { type: "submit" },
      {
        type: "result",
        result: { state: "saved", account: ACCOUNT, check: check() },
      },
    );
    expect(revealed).toEqual({
      filled: false,
      revealed: false,
      phase: { kind: "saved", login: "alex", missing: [] },
    });
    expect(reduceReplace(revealed, { type: "input", value: "x" })).toBe(revealed);
  });

  it("a new paste drops the last verdict", () => {
    const other = answered({ state: "other_user", login: "sam", expected: "alex" });
    expect(reduceReplace(other, { type: "input", value: "next" }).phase.kind).toBe("edit");
  });

  it("ignores late replies outside a check", () => {
    const result: Replacement = { state: "saved", account: ACCOUNT, check: check() };
    expect(reduceReplace(INITIAL_REPLACE, { type: "result", result })).toBe(INITIAL_REPLACE);
  });
});

describe("replace token dialog", () => {
  it("masks the token, shows it on request, and never renders a value", () => {
    const masked = attrs(render(run(PASTED)), "replace-token-input");
    expect(masked.get("type")).toBe("password");
    expect(masked.has("value")).toBe(false);
    const shown = render(run(PASTED, { type: "reveal" }));
    expect(attrs(shown, "replace-token-input").get("type")).toBe("text");
    expect(attrs(shown, "replace-token-reveal").get("aria-pressed")).toBe("true");
  });

  it("disables Save until something is pasted and while checking", () => {
    expect(attrs(render(INITIAL_REPLACE), "replace-token-save").has("disabled")).toBe(true);
    expect(attrs(render(run(PASTED)), "replace-token-save").has("disabled")).toBe(false);
    const busy = render(run(PASTED, { type: "submit" }));
    expect(attrs(busy, "replace-token-save").get("aria-busy")).toBe("true");
    // Busy, not disabled: the buttons keep the focus while the check runs (#1599).
    expect(attrs(busy, "replace-token-cancel").get("aria-disabled")).toBe("true");
    expect(attrs(busy, "replace-token-cancel").has("disabled")).toBe(false);
  });

  it("links the create page and lists the permissions", () => {
    const html = render(run(PASTED), true);
    expect(html).toContain('data-testid="replace-token-create"');
    expect(html).toContain('data-testid="replace-token-rights"');
    expect(html).toContain('data-testid="replace-token-admin-scope"');
    // Collapsed while nothing is missing.
    expect(attrs(html, "replace-token-scopes").has("open")).toBe(false);
  });

  it("names another user and marks the field", () => {
    const html = render(answered({ state: "other_user", login: "sam", expected: "alex" }));
    expect(html).toContain('data-testid="replace-token-other-user"');
    expect(html).toContain("sam");
    const field = attrs(html, "replace-token-input");
    expect(field.get("aria-invalid")).toBe("true");
    expect(field.get("aria-describedby")?.split(" ")).toContain(REPLACE_PROBLEM_ID);
  });

  it("reports a network error without the token and keeps Save", () => {
    const html = render(
      run(
        PASTED,
        { type: "submit" },
        { type: "failed", error: { kind: "forge_unreachable", message: "" } },
      ),
    );
    expect(html).toContain('data-testid="replace-token-error"');
    expect(html).not.toContain("pasted-value");
    expect(attrs(html, "replace-token-save").has("disabled")).toBe(false);
  });

  it("offers Save anyway for missing answer or work scopes, with the list open", () => {
    const html = render(answered({ state: "missing_scopes", check: check(["write:issue"]) }));
    expect(html).toContain('data-testid="replace-token-missing"');
    expect(html).toContain('data-testid="replace-token-save-anyway"');
    expect(html).not.toContain('data-testid="replace-token-save"');
    expect(attrs(html, "replace-token-scopes").has("open")).toBe(true);
  });

  it("refuses a token without the sync scopes, without Save anyway", () => {
    const html = render(answered({ state: "refused", check: check(["read:issue"]) }));
    expect(html).toContain('data-testid="replace-token-refused"');
    expect(html).not.toContain("save-anyway");
  });

  it("says Saved without a field once stored", () => {
    const html = render(answered({ state: "saved", account: ACCOUNT, check: check() }));
    expect(html).toContain('data-testid="replace-token-saved"');
    expect(html).toContain('data-testid="replace-token-done"');
    expect(html).not.toContain('data-testid="replace-token-input"');
    expect(html).not.toContain("replace-token-saved-missing");
  });
});
