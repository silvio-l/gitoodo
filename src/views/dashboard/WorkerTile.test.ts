// "Release zuordnen …" on the small worker tile (#1439): a quiet flag outside the tile's button,
// out of the grid's single tab stop, and only where the release choice applies.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { ReleaseAssignContext, type AssignOffer, type ReleaseAssign } from "./ReleaseAssign";
import type { WorkerTileModel } from "./workerGrid";
import { previewText, tileElapsed, WorkerTile } from "./WorkerTile";

const TILE: WorkerTileModel = {
  key: "acc/o/r#7",
  label: "o/r #7",
  repo: "o/r",
  number: 7,
  title: "Fix the crash",
  host: "local",
  startedAt: null,
  agent: null,
  state: "working",
  kind: "worker",
  restarts: 0,
  held: false,
  networkLost: false,
  limitedUntil: null,
  signalAt: null,
  toolSince: null,
  fromTerminal: false,
};

function render(
  offer: AssignOffer,
  tile: WorkerTileModel = TILE,
): { html: string; asked: string[] } {
  const asked: string[] = [];
  const value: ReleaseAssign = {
    offer: (ref) => {
      asked.push(`${ref.account}/${ref.repo}#${String(ref.number)}`);
      return offer;
    },
    member: () => false,
    open: () => undefined,
  };
  const html = renderToStaticMarkup(
    createElement(
      ReleaseAssignContext,
      { value },
      createElement(WorkerTile, {
        tile,
        now: 0,
        tabbable: true,
        onOpen: () => undefined,
      }),
    ),
  );
  return { html, asked };
}

function flag(html: string): string | null {
  return /<button[^>]*data-testid="workers-release-acc-o-r-7"[^>]*>/.exec(html)?.[0] ?? null;
}

describe("the worker tile's release flag", () => {
  it("offers the choice for the tile's issue, quietly and outside the tile's button", () => {
    const { html, asked } = render("choose");
    expect(asked).toContain("acc/o/r#7");
    const button = flag(html);
    expect(button).not.toBeNull();
    expect(button).toContain('aria-haspopup="dialog"');
    expect(button).toContain('tabindex="-1"');
    expect(button).not.toContain("release-assign--always");
    // Shown on hover or focus of the tile, which hosts it.
    expect(html).toMatch(/<li class="wtile priority-host /);
    // Not nested in the tile's open button.
    const open = html.indexOf('data-testid="workers-open-acc-o-r-7"');
    const openEnd = html.indexOf("</button>", open);
    expect(html.indexOf('data-testid="workers-release-acc-o-r-7"')).toBeGreaterThan(openEnd);
  });

  it("shows a p0 issue's fixed release without a choice", () => {
    const button = flag(render("fixed").html);
    expect(button).toContain('aria-disabled="true"');
    expect(button).not.toContain("aria-haspopup");
  });

  it("stays away where planning is off or the key names no issue", () => {
    expect(flag(render("none").html)).toBeNull();
    const { html, asked } = render("choose", { ...TILE, key: "automation" });
    expect(asked).toEqual([]);
    expect(html).not.toContain("workers-release-");
  });
});

// A run stopped at its usage limit waits for the reset: no running time beside "Paused until"
// that would read as work going on (a resolver showed "running for 45min" at its limit notice).
describe("running time at the usage limit", () => {
  const now = 10_000_000;
  const started = { ...TILE, startedAt: now - 45 * 60_000 };

  it("shows how long a working run has been going", () => {
    expect(tileElapsed(started, now)).not.toBeNull();
  });

  it("leaves it out while the run waits for its usage limit", () => {
    expect(tileElapsed({ ...started, state: "limit", limitedUntil: now + 3_600_000 }, now)).toBe(
      null,
    );
  });
});

describe("previewText (#1106)", () => {
  it("says nothing about output for a tile that was never on screen", () => {
    expect(previewText([], false)).toBe("");
  });
  it("reports no output only once the preview ran", () => {
    expect(previewText([], true)).not.toBe("");
  });
  it("keeps the last lines", () => {
    expect(previewText(["a", "b"], true)).toContain("a / b");
  });
});

describe("worker model choice", () => {
  it("shows the remote agent's actual model, matching table rows and fallback", () => {
    const { html } = render("none", {
      ...TILE,
      agent: "antigravity",
      host: "satellite",
      modelChoice: {
        model: "actual-model",
        rule: { kind: "table", properties: ["size_l", "ui"] },
        fallback: { requested: "retired-model", reason: "unknown_or_unavailable_model" },
      },
    });
    const line = /data-testid="workers-model-acc-o-r-7">([^<]+)</.exec(html)?.[1];
    for (const value of ["actual-model", "size:l", "area:ui", "retired-model"]) {
      expect(line).toContain(value);
    }
    expect(line).not.toContain("unknown_or_unavailable_model");
    expect(/aria-label="([^"]+)"/.exec(html)?.[1]).toContain(line);
  });

  it("does not claim an ACP agent with unreported model uses its default", () => {
    const { html } = render("none", {
      ...TILE,
      agent: "acp",
      modelChoice: { model: null, rule: { kind: "default" } },
    });
    expect(html).not.toContain(t("workers.modelAgentDefault"));
    expect(html).toContain(t("workers.modelUnknown"));
  });

  it("keeps an explicit model label and omits metadata absent from older dispatchers", () => {
    const { html } = render("none", {
      ...TILE,
      modelChoice: { model: "resolved-model", rule: { kind: "label", label: "model:alias" } },
    });
    expect(html).toContain("model:alias");
    expect(render("none").html).not.toContain("workers-model-");
  });
});

describe("lost local network (#2682)", () => {
  it("says on the tile that macOS may wait for Allow", () => {
    const { html } = render("none", { ...TILE, networkLost: true });
    expect(html).toContain("workers-wait-acc-o-r-7");
    expect(html).toContain("Local Network");
  });
  it("says nothing while the network is there", () => {
    const { html } = render("none");
    expect(html).not.toContain("workers-wait-acc-o-r-7");
  });
});
