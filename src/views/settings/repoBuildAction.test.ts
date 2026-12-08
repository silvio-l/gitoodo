import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { LANGS, tIn } from "../../i18n";
import type { RepoJob } from "../../core/types";
import { RepoBuildAction } from "./StoragePage";
import { repoPhase, type RepoPhase } from "./storage";

const GB = 1_000_000_000;
const items = [{ path: "/Users/demo/dev/shop/target", item: "B1", bytes: 24 * GB }];
const ID = "settings-storage-repo-build";

function render(phase: RepoPhase, list = items): string {
  return renderToStaticMarkup(
    createElement(RepoBuildAction, {
      items: list,
      bytes: list.reduce((sum, i) => sum + i.bytes, 0),
      phase,
      onConfirm: () => undefined,
      testId: ID,
    }),
  );
}

/** The `<button>` with the action's test id, or "" when there is none. */
function button(html: string): string {
  return new RegExp(`<button[^>]*data-testid="${ID}"[^>]*>`).exec(html)?.[0] ?? "";
}

describe("Settings › Storage: removing the repositories' build output now", () => {
  it("offers the removal while nothing is asked", () => {
    const html = render({ kind: "idle" });
    expect(button(html)).not.toContain("disabled");
    expect(html).toContain(`${ID}-hint`);
    expect(html).not.toContain('role="status"');
  });

  it("says it waits, then what went so far, and a second click finds it running already", () => {
    for (const phase of [{ kind: "queued" }, { kind: "running", freed: 3 * GB }] as const) {
      const html = render(phase);
      expect(button(html), phase.kind).toContain("disabled");
      expect(html).toContain(`${ID}-${phase.kind}`);
      expect(html).not.toContain(`${ID}-hint`);
    }
    expect(render({ kind: "running", freed: 3 * GB })).toMatch(/3(\.0)? GB/);
    // Even with nothing left to list, the running removal stays on the page.
    expect(button(render({ kind: "running", freed: 24 * GB }, []))).toContain("disabled");
  });

  it("says what it freed once done, and offers what is left", () => {
    const done = render({ kind: "done", freed: 142 * GB }, []);
    expect(done).toContain(`${ID}-done`);
    expect(done).toMatch(/142 GB/);
    expect(button(done)).toBe("");
    expect(button(render({ kind: "done", freed: 1 * GB }))).not.toContain("disabled");
    expect(render({ kind: "idle" }, [])).toBe("");
  });

  it("follows the service, and the page's own click until the service has it", () => {
    const now = 10_000;
    const job = (j: RepoJob) => repoPhase(j, null, now);
    expect(job({ state: "idle" })).toEqual({ kind: "idle" });
    expect(job({ state: "queued", at: now })).toEqual({ kind: "queued" });
    expect(job({ state: "running", since: now, freed: 5 })).toEqual({ kind: "running", freed: 5 });
    expect(job({ state: "done", at: now, freed: 9 })).toEqual({ kind: "done", freed: 9 });
    // Clicked a moment ago: waiting, also when the service still reports the last removal.
    expect(repoPhase({ state: "idle" }, now - 1, now)).toEqual({ kind: "queued" });
    expect(repoPhase(undefined, now - 1, now)).toEqual({ kind: "queued" });
    expect(repoPhase({ state: "done", at: now - 100, freed: 9 }, now - 1, now)).toEqual({
      kind: "queued",
    });
    // The removal that followed the click ended: done.
    expect(repoPhase({ state: "done", at: now, freed: 9 }, now - 30, now)).toEqual({
      kind: "done",
      freed: 9,
    });
    // A service that never answered: the page does not wait forever.
    expect(repoPhase({ state: "idle" }, now - 900, now)).toEqual({ kind: "idle" });
  });

  it("has its words in every language", () => {
    for (const lang of LANGS) {
      for (const key of [
        "storage.repoBuildRunning",
        "storage.repoBuildDone",
        "storage.repoBuildAlready",
      ] as const) {
        expect(tIn(lang, key), `${lang} ${key}`).not.toBe(key);
      }
      expect(tIn(lang, "storage.repoBuildRunning"), lang).toContain("{size}");
      expect(tIn(lang, "storage.repoBuildDone"), lang).toContain("{size}");
    }
  });
});
