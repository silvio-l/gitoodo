import { describe, expect, it } from "vitest";
import { codeSpans } from "./inlineCode";

const spans = (text: string) => codeSpans(text).map(({ text, code }) => ({ text, code }));

describe("codeSpans", () => {
  it("shows a command in backticks as code", () => {
    expect(spans("Du prüfst im Worktree `git log --oneline -3` – fertig")).toEqual([
      { text: "Du prüfst im Worktree ", code: false },
      { text: "git log --oneline -3", code: true },
      { text: " – fertig", code: false },
    ]);
  });

  it("keeps a text without backticks as it is", () => {
    expect(spans("Worker macht weiter")).toEqual([{ text: "Worker macht weiter", code: false }]);
    expect(spans("")).toEqual([]);
  });

  it("leaves an unclosed backtick as plain text", () => {
    expect(spans("a ` b")).toEqual([{ text: "a ` b", code: false }]);
    expect(spans("``x` y")).toEqual([{ text: "``x` y", code: false }]);
  });

  it("closes a run only with a run of the same length", () => {
    expect(spans("``a ` b`` c")).toEqual([
      { text: "a ` b", code: true },
      { text: " c", code: false },
    ]);
    expect(spans("`` `x` ``")).toEqual([{ text: "`x`", code: true }]);
  });

  it("tells where each piece starts", () => {
    expect(codeSpans("ab `c` d").map((p) => p.start)).toEqual([0, 3, 6]);
  });

  it("keeps spans next to each other apart", () => {
    expect(spans("`a``b`")).toEqual([{ text: "a``b", code: true }]);
    expect(spans("`a` `b`")).toEqual([
      { text: "a", code: true },
      { text: " ", code: false },
      { text: "b", code: true },
    ]);
    expect(spans("`  `")).toEqual([{ text: "  ", code: true }]);
  });
});
