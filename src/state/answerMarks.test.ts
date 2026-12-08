import { beforeEach, describe, expect, it } from "vitest";
import type { AnswerEvent } from "../core/types";
import { setLanguage } from "../i18n";
import {
  alreadyAnsweredBy,
  alreadyAnsweredText,
  answerNotice,
  applyAnswerEvent,
  markKey,
  type Marks,
} from "./answerMarks";

const phone = { via: "phone", name: "Phone · Browser" } as const;

function event(state: AnswerEvent["state"], at: string | null): AnswerEvent {
  return { account: "a", repo: "o/r", number: 7, state, at, by: phone };
}

beforeEach(() => {
  setLanguage("en");
});

describe("applyAnswerEvent", () => {
  it("hides a phone's answer at once and keeps the posted time", () => {
    const sending = applyAnswerEvent(new Map(), event("sending", "2026-11-23T10:00:00Z"));
    expect(sending.get(markKey("a", "o/r", 7))).toBe(Date.parse("2026-11-23T10:00:00Z"));
    const answered = applyAnswerEvent(sending, event("answered", "2026-11-23T10:00:02Z"));
    expect(answered.get(markKey("a", "o/r", 7))).toBe(Date.parse("2026-11-23T10:00:02Z"));
  });

  it("brings the question back on every client when the post failed", () => {
    const sending = applyAnswerEvent(new Map(), event("sending", "2026-11-23T10:00:00Z"));
    const failed = applyAnswerEvent(sending, event("failed", null));
    expect(failed.has(markKey("a", "o/r", 7))).toBe(false);
  });

  it("keeps an earlier answer the core put back after a failed post", () => {
    const earlier: Marks = new Map([[markKey("a", "o/r", 7), 1]]);
    const back = applyAnswerEvent(earlier, event("failed", "1970-01-01T00:00:00.001Z"));
    expect(back.get(markKey("a", "o/r", 7))).toBe(1);
    expect(back).toBe(earlier);
  });

  it("leaves other items alone", () => {
    const other: Marks = new Map([[markKey("a", "o/r", 8), 5]]);
    const next = applyAnswerEvent(other, event("failed", null));
    expect(next).toBe(other);
  });
});

describe("answerNotice", () => {
  it("names the phone for its answers and failures only", () => {
    expect(answerNotice(event("answered", "2026-11-23T10:00:00Z"))).toBe(
      "Answered on Phone · Browser",
    );
    expect(answerNotice(event("failed", null))).toContain("Phone · Browser");
    expect(answerNotice(event("sending", "2026-11-23T10:00:00Z"))).toBeNull();
    expect(
      answerNotice({ ...event("answered", "2026-11-23T10:00:00Z"), by: { via: "computer" } }),
    ).toBeNull();
  });
});

describe("item actions from the phone (#1876)", () => {
  it("say what the phone did and hide the item like an answer", () => {
    const closed: AnswerEvent = { ...event("answered", "2026-11-23T10:00:00Z"), action: "close" };
    expect(answerNotice(closed)).toBe("Closed on Phone · Browser");
    expect(answerNotice({ ...closed, action: "done" })).toBe("Done on Phone · Browser");
    expect(answerNotice({ ...closed, action: "hand_back" })).toContain("orchestrator");
    expect(applyAnswerEvent(new Map(), closed).has(markKey("a", "o/r", 7))).toBe(true);
  });
});

describe("already answered", () => {
  it("reads where the first answer came from out of the core's error", () => {
    expect(
      alreadyAnsweredBy({
        kind: "already_answered",
        message: "",
        reason: "phone",
        device: "Phone · Browser",
      }),
    ).toEqual(phone);
    expect(alreadyAnsweredBy({ kind: "already_answered", message: "", reason: "forge" })).toEqual({
      via: "forge",
    });
    expect(alreadyAnsweredBy({ kind: "already_answered", message: "" })).toEqual({
      via: "computer",
    });
    expect(alreadyAnsweredBy({ kind: "forge_unreachable", message: "" })).toBeNull();
    expect(alreadyAnsweredBy("boom")).toBeNull();
  });

  it("says so in the user's language", () => {
    expect(alreadyAnsweredText(phone)).toBe("Already answered on Phone · Browser");
    expect(alreadyAnsweredText({ via: "forge" })).toContain("already in the issue");
    setLanguage("de");
    expect(alreadyAnsweredText({ via: "computer" })).toBe(
      "Schon beantwortet – in Gitoodo auf diesem Rechner",
    );
  });
});
