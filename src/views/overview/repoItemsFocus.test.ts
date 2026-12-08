import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync(new URL("./RepoView.css", import.meta.url), "utf8");
const list = readFileSync(new URL("./RepoItemList.tsx", import.meta.url), "utf8");
const view = readFileSync(new URL("./RepoView.tsx", import.meta.url), "utf8");

describe("repo items row focus ring", () => {
  it("sits inside the row so the clipped list does not cut it off", () => {
    const rule = /\.repo-items__row:focus-visible\s*\{([^}]*)\}/.exec(css);
    expect(rule).not.toBeNull();
    expect(rule?.[1]).toMatch(/outline-offset:\s*-2px/);
  });
});

describe("repo page layout and accessibility (#2410)", () => {
  it("renders HostWaitReason outside the row button so no button nests inside a button", () => {
    const rowStart = list.indexOf("className={`repo-items__row");
    const rowEnd = list.indexOf("</button>", rowStart);
    const waitAt = list.indexOf("<HostWaitReason", rowStart);
    expect(rowStart).toBeGreaterThan(-1);
    expect(rowEnd).toBeGreaterThan(rowStart);
    expect(waitAt).toBeGreaterThan(rowEnd);
  });

  it("defaults the repo page to work-order sort without the side queue column", () => {
    expect(view).toContain('useState<SortKey>("queue")');
    expect(view).toContain("showQueue={false}");
  });
});
