import { expect, it } from "vitest";
import type { MobileItem } from "./client";
import { sections } from "./model";
import { navPages, pageOffered } from "./pages";
import { capabilitiesOf, implied, VERSION } from "./protocol";
import {
  bar,
  finished,
  overviewVersion,
  percent,
  questionsInShort,
  releaseName,
  releasesVersion,
  rowNotes,
  rowPart,
  rowTone,
  type ReleaseRow,
} from "./releaseModel";

it("shows the releases and the overview only on a desktop that lists them", () => {
  const sync = {
    version: "questions",
    caps: ["orchestrator", "status", "releases"],
    releases: "r1",
    overview: "o1",
  };
  expect(releasesVersion(sync)).toBe("r1");
  expect(overviewVersion(sync)).toBe("o1");
  expect(releasesVersion({ ...sync, caps: ["orchestrator", "status"] })).toBeNull();
  expect(overviewVersion({ ...sync, caps: ["orchestrator", "status"] })).toBeNull();
  // Direct mode: listed, but no version, so no page.
  expect(releasesVersion({ version: "q", caps: ["releases"] })).toBeNull();
  // A desktop before the window lists nothing: its version never implies them.
  expect(implied(VERSION)).not.toContain("releases");
  expect(releasesVersion({ version: "q", releases: "r1" })).toBeNull();
  expect(capabilitiesOf({ caps: ["releases", "teleport"] }, VERSION)).toEqual(["releases"]);
});

it("lists the pages the desktop offers in the navigation's order", () => {
  const none = { repos: null, status: null, releases: null, overview: null };
  expect(navPages(none)).toEqual(["questions"]);
  expect(navPages({ repos: "a", status: "b", releases: "c", overview: "d" })).toEqual([
    "questions",
    "overview",
    "releases",
    "repos",
    "status",
  ]);
  expect(navPages({ ...none, status: "b" })).toEqual(["questions", "status"]);
  // A page the desktop stops offering is left; the questions always stay.
  expect(pageOffered("releases", none)).toBe(false);
  expect(pageOffered("questions", none)).toBe(true);
});

it("fills the bar done, in progress, waiting and open, and counts whole percent", () => {
  const progress = { done: 3, working: 1, waiting: 0, open: 4, total: 8 };
  expect(bar(progress)).toEqual([
    { part: "done", share: 3 / 8 },
    { part: "working", share: 1 / 8 },
    { part: "open", share: 4 / 8 },
  ]);
  expect(percent(progress)).toBe(38);
  const empty = { done: 0, working: 0, waiting: 0, open: 0, total: 0 };
  expect(bar(empty)).toEqual([]);
  expect(percent(empty)).toBe(0);
});

it("names what an issue waits for and blockers planned elsewhere", () => {
  const row: ReleaseRow = {
    number: 3,
    title: "Export",
    state: "open",
    waits_for: [6, 9],
    elsewhere: [{ number: 6, release: "v1.3.0" }, { number: 9 }],
  };
  expect(rowNotes(row)).toEqual([
    { key: "releaseWaitsFor", vars: { numbers: "#6, #9" } },
    { key: "releaseBlockedLater", vars: { number: "#6", release: "v1.3.0" } },
    { key: "releaseBlockedNone", vars: { numbers: "#9" } },
  ]);
  // A finished issue waits for nothing any more.
  expect(rowNotes({ ...row, state: "merged" })).toEqual([]);
  // A dependency the release only shows says where it belongs.
  expect(rowNotes({ number: 5, title: "x", state: "open", outside: true, via: 3 })).toEqual([
    { key: "releaseOutside", vars: { number: "#3" } },
  ]);
  expect(
    rowNotes({ number: 5, title: "x", state: "closed", outside: true, via: 3, repo: "o/other" }),
  ).toEqual([{ key: "releaseOtherRepo", vars: { repo: "o/other", number: "#3" } }]);
  expect(rowNotes({ number: 5, title: "x", state: "open", outside: true })).toEqual([
    { key: "releaseOutsideAlone", vars: {} },
  ]);
});

it("colours what waits for you magenta and work teal, never red", () => {
  expect(rowTone("waiting")).toBe("you");
  for (const state of ["working", "open", "merged", "closed"] as const) {
    expect(rowTone(state)).toBe("quiet");
  }
  expect(rowPart("waiting")).toBe("waiting");
  expect(rowPart("working")).toBe("working");
  expect(rowPart("open")).toBe("open");
  expect(rowPart("merged")).toBe("done");
  expect(rowPart("closed")).toBe("done");
  expect(finished("merged") && finished("closed")).toBe(true);
  expect(finished("open")).toBe(false);
});

it("names a release by its version, else as the next one", () => {
  expect(releaseName({ title: "v1.2.0" })).toEqual({
    key: "releaseVersion",
    vars: { version: "v1.2.0" },
  });
  expect(releaseName({})).toEqual({ key: "releaseNext", vars: {} });
});

it("sums up the questions as the list counts them, newest first", () => {
  const item = (number: number, since: string, place?: string): MobileItem =>
    ({
      account: "a",
      repo: "o/r",
      number,
      title: `Q${String(number)}`,
      waiting_since: since,
      ...(place === undefined ? {} : { place }),
    }) as unknown as MobileItem;
  const list = sections([
    item(1, "2026-11-20T10:00:00Z"),
    item(2, "2026-11-24T10:00:00Z", "approval"),
    item(3, "2026-11-22T10:00:00Z"),
    item(4, "2026-11-25T10:00:00Z", "other"),
    item(5, "2026-11-21T10:00:00Z"),
  ]);
  const short = questionsInShort(list);
  expect(short?.count).toBe(4);
  expect(short?.newest.map((i) => i.number)).toEqual([2, 3, 5]);
  expect(questionsInShort(null)).toBeNull();
});
