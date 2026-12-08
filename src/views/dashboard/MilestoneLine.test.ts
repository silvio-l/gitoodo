import { readFileSync } from "node:fs";
import { createElement, isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";

import { setLanguage } from "../../i18n";
import { MilestoneLineView, milestoneFailure, type MilestoneRead } from "./MilestoneLine";

afterEach(() => {
  setLanguage("en");
});

const failed = (kind: string): MilestoneRead => ({
  state: "failed",
  cause: milestoneFailure({ kind, message: "raw server text" }),
});

function view(read: MilestoneRead, onRetry: () => void = () => undefined): ReactElement {
  return createElement(MilestoneLineView, {
    read,
    onRetry,
    repo: "acme/app",
    testId: "release-milestone-1",
  });
}

/** The buttons of a rendered line, found by walking the element tree. */
function buttons(node: ReactNode): ReactElement<{ onClick?: () => void }>[] {
  if (Array.isArray(node)) return node.flatMap(buttons);
  if (!isValidElement(node)) return [];
  const el = node as ReactElement<{ children?: ReactNode; onClick?: () => void }>;
  if (typeof el.type === "function") {
    return buttons((el.type as (p: unknown) => ReactNode)(el.props));
  }
  return el.type === "button" ? [el] : buttons(el.props.children);
}

describe("milestone line after a failed read (#1104)", () => {
  it("names the cause in words, never the raw core text", () => {
    setLanguage("de");
    const html = renderToStaticMarkup(view(failed("token_forbidden")));
    expect(html).toContain("Release nicht lesbar: kein Zugriff");
    expect(html).not.toContain("raw server text");
    expect(renderToStaticMarkup(view(failed("forge_unreachable")))).toContain(
      "Server nicht erreichbar",
    );
    expect(renderToStaticMarkup(view(failed("not_found")))).toContain("Repository nicht gefunden");
  });

  it("maps every kind it knows and falls back for the rest", () => {
    expect(milestoneFailure({ kind: "token_rejected" })).toBe("dashboard.milestoneFailedAccess");
    expect(milestoneFailure({ kind: "tls" })).toBe("dashboard.milestoneFailedNetwork");
    expect(milestoneFailure({ kind: "rate_limited" })).toBe("dashboard.milestoneFailedRateLimited");
    expect(milestoneFailure({ kind: "server_error" })).toBe("dashboard.milestoneFailedServer");
    expect(milestoneFailure({ kind: "unknown_account" })).toBe("dashboard.milestoneFailedAccount");
    expect(milestoneFailure({ kind: "forge_failure" })).toBe("dashboard.milestoneFailedOther");
    expect(milestoneFailure(new Error("boom"))).toBe("dashboard.milestoneFailedOther");
  });

  it("offers a retry button that reads the milestone again", () => {
    setLanguage("de");
    let retried = 0;
    const read = failed("forge_unreachable");
    const html = renderToStaticMarkup(view(read));
    expect(html).toContain('data-testid="release-milestone-1-retry"');
    expect(html).toContain("Erneut versuchen");
    expect(html).toContain('aria-label="Erneut versuchen: Release von acme/app"');
    const [retry] = buttons(view(read, () => (retried += 1)));
    retry?.props.onClick?.();
    expect(retried).toBe(1);
  });

  it("shows no retry while the line reads or has read", () => {
    expect(renderToStaticMarkup(view({ state: "loading" }))).not.toContain("-retry");
    const ready: MilestoneRead = {
      state: "ready",
      milestone: { title: "v1.2", due: null, open: 1, ambiguous: false },
    };
    expect(renderToStaticMarkup(view(ready))).not.toContain("-retry");
  });

  it("wraps the failure in the release row instead of cutting it short", () => {
    const css = readFileSync(new URL("./ReleaseView.css", import.meta.url), "utf8");
    const rule =
      /\.release-row__head \.milestone-line\[data-state="failed"\] > span \{([^}]*)\}/u.exec(
        css,
      )?.[1];
    expect(rule).toContain("white-space: normal");
    expect(rule).toContain("overflow: visible");
  });
});
