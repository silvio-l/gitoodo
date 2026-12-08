import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { HOST_ERROR_MESSAGE_ID, WizardHostField } from "./WizardHostField";
import {
  TOKEN_ERROR_MESSAGE_ID,
  initialWizard,
  reduceWizard,
  tokenDescribedBy,
  tokenRefused,
  type WizardAction,
  type WizardState,
} from "./wizard";

function run(state: WizardState, ...actions: WizardAction[]): WizardState {
  return actions.reduce(reduceWizard, state);
}

/** Attributes of the element with `data-testid="<testId>"` in the rendered field. */
function attrsOf(state: WizardState, testId: string): Map<string, string> {
  const html = renderToStaticMarkup(
    createElement(WizardHostField, { state, onChange: () => undefined }),
  );
  const tag = new RegExp(`<[a-z]+\\s[^>]*data-testid="${testId}"[^>]*>`).exec(html)?.[0];
  if (tag === undefined) throw new Error(`no element with data-testid="${testId}"`);
  return new Map([...tag.matchAll(/([a-z-]+)="([^"]*)"/g)].map((m) => [m[1] ?? "", m[2] ?? ""]));
}

function failedNext(baseUrl: string, kind: string): WizardState {
  return run(
    initialWizard(),
    { type: "baseUrl", baseUrl },
    { type: "resolve" },
    { type: "failed", error: { kind, message: "" } },
  );
}

describe("wizard address field (#337)", () => {
  it("marks a refused address, links its error and clears both on the next edit", () => {
    const refused = failedNext("nas.example", "unsupported_url");
    const marked = attrsOf(refused, "wizard-host");
    expect(marked.get("aria-invalid")).toBe("true");
    expect(marked.get("aria-describedby")?.split(" ")).toEqual([
      "wizard-host-hint",
      HOST_ERROR_MESSAGE_ID,
    ]);

    const edited = reduceWizard(refused, { type: "baseUrl", baseUrl: "nas.example:3000" });
    expect(edited.error).toBeNull();
    const clean = attrsOf(edited, "wizard-host");
    expect(clean.get("aria-invalid")).toBe("false");
    expect(clean.get("aria-describedby")).toBe("wizard-host-hint");
  });

  it("leaves the field unmarked for errors that are not about the address", () => {
    for (const kind of ["forge_unreachable", "tls", "failed"]) {
      const attrs = attrsOf(failedNext("down.example", kind), "wizard-host");
      expect(attrs.get("aria-invalid")).toBe("false");
      expect(attrs.get("aria-describedby")).toBe("wizard-host-hint");
    }
  });
});

describe("wizard token field (#337)", () => {
  const checked = (kind: string): WizardState =>
    run(
      { ...initialWizard(), step: 3, tokenFilled: true },
      { type: "submit" },
      { type: "failed", error: { kind, message: "" } },
    );

  it("marks only errors caused by the token and links their message", () => {
    for (const kind of ["empty_token", "token_rejected", "token_forbidden"]) {
      const state = checked(kind);
      expect(tokenRefused(state)).toBe(true);
      expect(tokenDescribedBy(state)?.split(" ")).toEqual([
        "wizard-token-hint",
        TOKEN_ERROR_MESSAGE_ID,
      ]);
    }
  });

  it("leaves the field unmarked for network, server and storage errors", () => {
    for (const kind of ["forge_unreachable", "tls", "server_error", "keychain", "failed"]) {
      const state = checked(kind);
      expect(tokenRefused(state)).toBe(false);
      expect(tokenDescribedBy(state)).toBe("wizard-token-hint");
    }
  });

  it("clears a stale token error on the next edit", () => {
    const edited = reduceWizard(checked("token_rejected"), { type: "token", filled: true });
    expect(edited.error).toBeNull();
    expect(tokenRefused(edited)).toBe(false);
    expect(tokenDescribedBy(edited)).toBe("wizard-token-hint");
  });
});
