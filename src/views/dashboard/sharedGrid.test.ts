// One grid for the person's own sessions and the workers (#2726): the own tiles lead the same
// list, and exactly the first one is the grid's tab stop.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { WorkerDashboard } from "./WorkerDashboard";

describe("shared session grid (#2726)", () => {
  it("puts the own sessions into the workers' grid, before the worker list answered", () => {
    const tile = (id: string) => ({
      id,
      render: (tabbable: boolean) => createElement("li", null, `${id}:${String(tabbable)}`),
    });
    const html = renderToStaticMarkup(
      createElement(WorkerDashboard, {
        repos: [],
        now: 0,
        scope: { account: "acc", repo: "o/r" },
        own: { tiles: [tile("own:a"), tile("own:b")], extra: null },
      }),
    );
    expect(html).toMatch(/<ul class="wdash__grid"[^>]*><li>own:a:true<\/li><li>own:b:false<\/li>/);
    expect(html.match(/<ul/g)).toHaveLength(1);
  });
});
