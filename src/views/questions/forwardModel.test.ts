import { describe, expect, it } from "vitest";
import type { QuestionEntry } from "../../core/types";
import type { BlockKind, QuestionBlock } from "../../question/types";
import {
  canForward,
  cleanLogin,
  forwardErrorKey,
  forwardableCount,
  isPerson,
  isSystemLogin,
  noteProblem,
  offered,
} from "./forwardModel";

function block(kind: BlockKind, mention: string | undefined): QuestionBlock {
  return {
    version: 2,
    id: `${kind}-${mention ?? "none"}`,
    kind,
    origin: "strict",
    mention,
    addressee: undefined,
    context: [],
    deadline: undefined,
    questions: [],
  };
}

function entry(blocks: readonly QuestionBlock[]): QuestionEntry {
  return {
    repo: "o/r",
    number: 1,
    title: "t",
    url: "https://forge.test/o/r/issues/1",
    last_commenter: "bot",
    waiting_since: "2026-11-16T10:00:00Z",
    blocks,
    kind: "issue",
    body: "",
    comments: [],
  };
}

describe("forward dialog model", () => {
  it("offers forwarding only for worker cards addressed to me", () => {
    const e = entry([
      block("worker", "Silvio"),
      block("approval", "silvio"),
      block("worker", "maik"),
      block("worker", undefined),
    ]);
    expect(forwardableCount(e, "silvio")).toBe(1);
    expect(forwardableCount(e, "eva")).toBe(0);
    expect(forwardableCount(e, undefined)).toBe(0);
  });

  it("cleans logins like the core", () => {
    expect(cleanLogin(" @maik ")).toBe("maik");
    expect(cleanLogin("first.last")).toBe("first.last");
    for (const bad of ["", "@", "two words", "-flag", "a,b", "<x>", "a*", "a\u0007b"]) {
      expect(cleanLogin(bad)).toBeNull();
    }
  });

  it("never offers the asking person", () => {
    expect(offered(["maik", "Silvio", "eva"], "silvio")).toEqual(["maik", "eva"]);
  });

  it("offers only people: no worker, own or system account (#943)", () => {
    const list = [
      "maik",
      "gitoodo-worker",
      "Old-Agent",
      "Ghost",
      "forgejo-actions",
      "gitea-actions",
      "helper[bot]",
      "project_7_bot_ab",
      "ghostwriter",
      "silvio-work",
    ];
    expect(offered(list, "silvio", ["Gitoodo-Worker", "old-agent", "silvio-work"])).toEqual([
      "maik",
      "ghostwriter",
    ]);
    expect(isPerson("eva", undefined, [])).toBe(true);
    expect(isSystemLogin("@Ghost")).toBe(true);
    expect(isSystemLogin("group_bot")).toBe(false);
  });

  it("needs a login other than mine and a note that names the sender", () => {
    expect(noteProblem("Forwarded by {from}")).toBeNull();
    expect(noteProblem(" ")).toBe("questions.forwardNoteEmpty");
    expect(noteProblem("Forwarded")).toBe("questions.forwardNoteFrom");
    expect(canForward("@maik", "by {from}", "silvio", false)).toBe(true);
    expect(canForward("maik", "by {from}", "silvio", true)).toBe(false);
    expect(canForward("SILVIO", "by {from}", "silvio", false)).toBe(false);
    expect(canForward("two words", "by {from}", "silvio", false)).toBe(false);
    expect(canForward("maik", "by me", "silvio", false)).toBe(false);
  });

  it("explains refusals without the raw core text", () => {
    expect(forwardErrorKey({ kind: "forward", reason: "cap", message: "x" })).toBe(
      "questions.forwardErrorCap",
    );
    expect(forwardErrorKey({ kind: "forward", reason: "not_trusted", message: "x" })).toBe(
      "questions.forwardErrorTrust",
    );
    expect(forwardErrorKey({ kind: "forward", reason: "new", message: "x" })).toBe(
      "questions.forwardErrorFailed",
    );
    expect(forwardErrorKey({ kind: "forge_unreachable", message: "x" })).toBe(
      "detail.errorUnreachable",
    );
    expect(forwardErrorKey(new Error("boom"))).toBe("questions.forwardErrorFailed");
  });
});

describe("shown note (#1070)", () => {
  it("puts the login in for the token and back", async () => {
    const { showNote, hideNote } = await import("./forwardModel");
    expect(showNote("Weitergeleitet von {from}", "silvio")).toBe("Weitergeleitet von silvio");
    expect(hideNote("Weitergeleitet von silvio", "silvio")).toBe("Weitergeleitet von {from}");
  });
});
