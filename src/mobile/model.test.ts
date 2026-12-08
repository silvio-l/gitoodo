import { describe, expect, it } from "vitest";

import type { Question, QuestionBlock } from "../question/types";
import { mobile } from "../i18n/mobile";
import { MobileError, deviceName } from "./client";
import type { MobileItem, SnoozedItem } from "./client";
import {
  alreadyAnswered,
  arrivalSounds,
  arrivedWaiting,
  failureText,
  installWay,
  newerText,
  pairCodeText,
  pick,
  sections,
  snoozedSorted,
  stillListed,
  taskText,
  toAnswers,
  versionScreen,
  waitingCount,
} from "./model";

const options = [
  { key: "a", label: "A", consequence: undefined },
  { key: "b", label: "B", consequence: undefined },
] as const;
const single: Question = { number: 1, kind: "single", text: "One?", recommended: [], options };
const multiple: Question = { number: 2, kind: "multiple", text: "Many?", recommended: [], options };
const yesno: Question = { number: 3, kind: "yesno", text: "Yes?", recommended: ["yes"] };
const text: Question = { number: 4, kind: "text", text: "Why?", recommended: [] };

const block: QuestionBlock = {
  version: 2,
  id: "b1",
  kind: "worker",
  origin: "strict",
  mention: undefined,
  addressee: undefined,
  context: [],
  deadline: undefined,
  questions: [single, multiple, yesno, text],
};

describe("phone answer form", () => {
  it("replaces a single choice and toggles a multiple one", () => {
    expect(pick(single, pick(single, undefined, "a"), "b")).toEqual({
      kind: "choice",
      keys: ["b"],
    });
    const both = pick(multiple, pick(multiple, undefined, "b"), "a");
    expect(both).toEqual({ kind: "choice", keys: ["a", "b"] });
    expect(pick(multiple, both, "a")).toEqual({ kind: "choice", keys: ["b"] });
  });

  it("sends only what was filled in, in question order", () => {
    expect(
      toAnswers(block, {
        4: { kind: "text", text: "  because  " },
        1: { kind: "choice", keys: ["a"] },
        2: { kind: "choice", keys: [] },
        3: { kind: "explain", note: " " },
      }),
    ).toEqual([
      { kind: "choice", number: 1, keys: ["a"] },
      { kind: "explain", number: 3 },
      { kind: "text", number: 4, text: "because" },
    ]);
    expect(toAnswers(block, { 3: { kind: "yesno", yes: false } })).toEqual([
      { kind: "yesno", number: 3, yes: false },
    ]);
    expect(toAnswers(block, { 4: { kind: "text", text: "" } })).toEqual([]);
    expect(
      toAnswers(block, {
        1: { kind: "other", text: "  mine  " },
        2: { kind: "other", text: " " },
        3: { kind: "other", text: "not for yes/no" },
      }),
    ).toEqual([{ kind: "other", number: 1, text: "mine" }]);
  });

  it("explains every failure", () => {
    expect(failureText(null)).toBeNull();
    expect(failureText(new MobileError("network"))).toBe("offline");
    expect(failureText(new MobileError("unpaired"))).toBe("lost");
    expect(failureText(new MobileError("clock"))).toBe("clock");
    expect(failureText(new MobileError("pairing"))).toBe("pairUsed");
    expect(failureText(new MobileError("forge_unreachable"))).toBe("failed");
    expect(failureText(new MobileError("code"))).toBe("notACode");
    expect(failureText(new MobileError("camera"))).toBe("cameraMissing");
    expect(failureText(new MobileError("keychain"))).toBe("failKeychain");
  });

  it("words a pairing code it could not use for where the page pairs", () => {
    // At the field it asks for the full address below a new QR code, in the tab it only names
    // the cause because the one scan instruction follows (#2218).
    expect(pairCodeText(new MobileError("code"), "field")).toBe("fieldNotACode");
    expect(pairCodeText(new MobileError("expired"), "field")).toBe("fieldExpired");
    expect(pairCodeText(new MobileError("pairing"), "field")).toBe("fieldUsed");
    expect(pairCodeText(new MobileError("code"), "tab")).toBe("tabNotACode");
    expect(pairCodeText(new MobileError("expired"), "tab")).toBe("tabExpired");
    expect(pairCodeText(new MobileError("pairing"), "tab")).toBe("tabUsed");
    expect(pairCodeText(new MobileError("network"), "field")).toBeNull();
    expect(pairCodeText(null, "tab")).toBeNull();
  });

  it("keeps the pairing texts to one instruction each (#2218)", () => {
    for (const key of ["tabNotACode", "tabExpired", "tabUsed"] as const) {
      // The tab's single scan instruction follows: the cause names no way of its own.
      expect(mobile.de[key]).not.toMatch(/→|scanne|QR/u);
      expect(mobile.en[key]).not.toMatch(/→|scan|QR/iu);
    }
    for (const key of ["fieldNotACode", "fieldExpired", "fieldUsed"] as const) {
      // The field asks for the full address below a new QR code, the same way in every case.
      expect(mobile.en[key]).toMatch(/full address .* new QR code/u);
      expect(mobile.de[key].endsWith(mobile.de.fieldUsed.slice(mobile.de.tabUsed.length))).toBe(
        true,
      );
      expect(mobile.de[key]).not.toMatch(/→|scanne/u);
    }
  });

  it("names the side to update when the versions have nothing in common", () => {
    // The page reloads the desktop's own; the app comes from its store (#1894).
    expect(failureText(new MobileError("outdated"))).toBe("outdated");
    expect(failureText(new MobileError("outdated"), null, true)).toBe("outdatedApp");
    expect(failureText(new MobileError("desktop_outdated"), null, true)).toBe("desktopOutdated");
    expect(failureText(new MobileError("desktop_outdated"))).toBe("desktopOutdated");
    // An op an older desktop does not know fails alone.
    expect(failureText(new MobileError("unsupported"), "close")).toBe("unsupported");
  });

  it("shows a full screen only where updating is the way out", () => {
    expect(versionScreen(new MobileError("outdated"), true)).toEqual({
      title: "outdatedTitle",
      text: "outdatedApp",
    });
    // The page reloads instead.
    expect(versionScreen(new MobileError("outdated"), false)).toBeNull();
    for (const app of [true, false]) {
      expect(versionScreen(new MobileError("desktop_outdated"), app)).toEqual({
        title: "desktopOutdatedTitle",
        text: "desktopOutdated",
      });
    }
    expect(versionScreen(new MobileError("network"), true)).toBeNull();
    expect(versionScreen(null, true)).toBeNull();
  });

  it("offers a newer version in a banner until it is dismissed", () => {
    expect(newerText(true, false, true)).toBe("newerApp");
    expect(newerText(true, false, false)).toBe("newerPage");
    expect(newerText(true, true, true)).toBeNull();
    expect(newerText(false, false, true)).toBeNull();
  });

  it("names the phone by system and browser", () => {
    expect(
      deviceName(
        "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1",
      ),
    ).toBe("iPhone · Safari");
    expect(
      deviceName(
        "Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Mobile Safari/537.36",
      ),
    ).toBe("Android · Chrome");
    expect(deviceName("")).toBe("Phone");
  });
});

const item = (number: number, since: string, place?: MobileItem["place"]): MobileItem =>
  ({
    account: "acc",
    repo: "o/r",
    number,
    title: `#${String(number)}`,
    waiting_since: since,
    blocks: [],
    comments: [],
    ...(place === undefined ? {} : { place }),
  }) as unknown as MobileItem;

describe("phone list sections (#1839)", () => {
  it("splits like the desktop list and puts the newest wait first", () => {
    const list = sections([
      item(1, "2026-11-01T10:00:00Z", "question"),
      item(2, "2026-11-03T10:00:00Z", "question"),
      item(3, "2026-11-02T10:00:00Z", "approval"),
      item(4, "2026-11-02T10:00:00Z", "other"),
      item(5, "2026-11-02T10:00:00Z"),
    ]);
    expect(list.questions.map((i) => i.number)).toEqual([2, 5, 1]);
    expect(list.approvals.map((i) => i.number)).toEqual([3]);
    expect(list.others.map((i) => i.number)).toEqual([4]);
  });

  it("counts what waits, never the repos without the autopilot", () => {
    const list = sections([
      item(1, "2026-11-01T10:00:00Z", "question"),
      item(3, "2026-11-02T10:00:00Z", "approval"),
      item(4, "2026-11-02T10:00:00Z", "other"),
    ]);
    expect(waitingCount(list)).toBe(2);
  });

  it("keeps an item of a place a newer desktop added among the others", () => {
    const list = sections([item(6, "2026-11-02T10:00:00Z", "later" as MobileItem["place"])]);
    expect(list.others.map((i) => i.number)).toEqual([6]);
    expect(waitingCount(list)).toBe(0);
  });

  it("chimes in the front only for arrived items that wait for the user (#1898)", () => {
    const key = (i: MobileItem) => String(i.number);
    const items = [
      item(1, "2026-11-01T10:00:00Z", "question"),
      item(2, "2026-11-01T10:00:00Z", "approval"),
      item(3, "2026-11-01T10:00:00Z", "other"),
      item(4, "2026-11-01T10:00:00Z"),
    ];
    expect(arrivedWaiting(items, ["2", "3", "4"], key)).toEqual(["2", "4"]);
    expect(arrivedWaiting(items, ["3"], key)).toEqual([]);
  });
});

describe("arrivalSounds (#2113)", () => {
  const key = (i: MobileItem) => String(i.number);
  const listed = [item(1, "2026-11-01T10:00:00Z", "question")];
  const base = { next: listed, key, sound: true, away: false };

  it("stays quiet for the first list after the start or pairing", () => {
    expect(arrivalSounds({ ...base, before: null })).toBe(false);
  });

  it("stays quiet when nothing new arrived (a pull to refresh, a check)", () => {
    expect(arrivalSounds({ ...base, before: new Set(["1"]) })).toBe(false);
    expect(arrivalSounds({ ...base, next: [], before: new Set(["1"]) })).toBe(false);
  });

  it("sounds when a question or approval arrives that was not listed", () => {
    expect(arrivalSounds({ ...base, before: new Set() })).toBe(true);
    const approval = [...listed, item(2, "2026-11-01T11:00:00Z", "approval")];
    expect(arrivalSounds({ ...base, next: approval, before: new Set(["1"]) })).toBe(true);
  });

  it("stays quiet for an item folded away among the other repositories", () => {
    const other = [...listed, item(3, "2026-11-01T11:00:00Z", "other")];
    expect(arrivalSounds({ ...base, next: other, before: new Set(["1"]) })).toBe(false);
  });

  it("stays quiet with the setting off or after a time in the background", () => {
    expect(arrivalSounds({ ...base, before: new Set(), sound: false })).toBe(false);
    expect(arrivalSounds({ ...base, before: new Set(), away: true })).toBe(false);
  });
});

describe("installWay", () => {
  const iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Safari/604.1";
  const ipad = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Safari/605.1.15";
  const android = "Mozilla/5.0 (Linux; Android 15; Pixel 9) Chrome/131.0 Mobile Safari/537.36";
  const base = { standalone: false, canPrompt: false, touchPoints: 5 };

  it("offers the matching way for each phone and hides once installed", () => {
    expect(installWay({ ...base, standalone: true, userAgent: iphone })).toBe("installed");
    expect(installWay({ ...base, canPrompt: true, userAgent: android })).toBe("prompt");
    expect(installWay({ ...base, userAgent: iphone })).toBe("ios");
    expect(installWay({ ...base, userAgent: ipad })).toBe("ios");
    expect(installWay({ ...base, touchPoints: 0, userAgent: ipad })).toBe("other");
    expect(installWay({ ...base, userAgent: android })).toBe("android");
  });
});

describe("already answered (#1873)", () => {
  it("names where the first answer came from", () => {
    const phone = new MobileError("already_answered", {
      by: { via: "phone", name: "Phone · Browser" },
    });
    expect(alreadyAnswered(phone, "Desk")).toEqual({
      key: "alreadyAnsweredDevice",
      vars: { device: "Phone · Browser" },
    });
    const desk = new MobileError("already_answered", { by: { via: "computer" } });
    expect(alreadyAnswered(desk, "Desk")).toEqual({
      key: "alreadyAnsweredHost",
      vars: { host: "Desk" },
    });
    const forge = new MobileError("already_answered", { by: { via: "forge" } });
    expect(alreadyAnswered(forge, "Desk")?.key).toBe("alreadyAnsweredForge");
    // Without data (never sent today) it still says so, naming the computer.
    expect(alreadyAnswered(new MobileError("already_answered"), "Desk")?.key).toBe(
      "alreadyAnsweredHost",
    );
    expect(alreadyAnswered(new MobileError("forge_unreachable"), "Desk")).toBeNull();
  });

  it("tells an item that left the list apart from one still waiting", () => {
    const a = { account: "a", repo: "o/r", number: 1 } as MobileItem;
    const b = { account: "a", repo: "o/r", number: 2 } as MobileItem;
    const other = { account: "b", repo: "o/r", number: 1 } as MobileItem;
    expect(stillListed([a, b], a)).toBe(true);
    expect(stillListed([b, other], a)).toBe(false);
  });
});

describe("item actions (#1876)", () => {
  const line = (key: string) => `<${key}>`;

  it("writes the task comment like the desktop's task card", () => {
    expect(taskText("done", "  ", line)).toEqual({ lead: "<noteDone>", note: null, label: null });
    expect(taskText("done", " tested ", line)).toEqual({
      lead: "<noteDone>",
      note: "tested",
      label: "<remark>",
    });
    expect(taskText("hand_back", "", line)).toEqual({
      lead: "<noteHandBack>",
      note: null,
      label: null,
    });
    expect(taskText("hand_back", "use the other table", line)).toEqual({
      lead: "<noteHandBackWith>",
      note: "use the other table",
      label: "<instruction>",
    });
  });

  it("names why a close was refused and asks an old page to reload", () => {
    expect(failureText(new MobileError("close_blocked"), "close")).toBe("closeBlocked");
    expect(failureText(new MobileError("token_forbidden"), "close")).toBe("closeForbidden");
    expect(failureText(new MobileError("token_forbidden"))).toBe("failed");
    expect(failureText(new MobileError("forge_unreachable"), "close")).toBe("failed");
    expect(failureText(new MobileError("outdated"))).toBe("outdated");
  });
});

describe("snoozedSorted (#2118)", () => {
  const snoozedItem = (number: number, until: number): SnoozedItem =>
    ({
      account: "acc",
      repo: "o/r",
      number,
      title: `#${String(number)}`,
      waiting_since: "2026-11-24T10:00:00Z",
      blocks: [],
      comments: [],
      until,
    }) as unknown as SnoozedItem;

  it("puts the question that wakes first at the top", () => {
    const sorted = snoozedSorted([snoozedItem(1, 300), snoozedItem(2, 100), snoozedItem(3, 200)]);
    expect(sorted.map((s) => s.number)).toEqual([2, 3, 1]);
  });

  it("is empty from a desktop that sends none, and never counts as waiting", () => {
    expect(snoozedSorted(undefined)).toEqual([]);
    // The list's sections never hold a snoozed item, so the count and the app icon's badge
    // (`waitingCount`) leave them out.
    expect(waitingCount(sections([snoozedItem(1, 100)].slice(1)))).toBe(0);
  });
});
