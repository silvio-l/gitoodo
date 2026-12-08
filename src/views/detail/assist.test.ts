import { describe, expect, it } from "vitest";
import type { ChatEvent } from "../../core/types";
import type { Question } from "../../question/types";
import {
  CHAT_STARTED,
  answerLineToValue,
  assistMode,
  assistQuestion,
  chatContext,
  FREE_COMMENT_NUMBER,
  chatReducer,
  composeExtra,
  lastAssistantText,
  stripDraft,
  type ChatAction,
} from "./assist";

const AVAILABLE = { state: "available", kind: "gemini", version: null } as const;

const turnDone = (is_error: boolean): ChatEvent =>
  ({
    type: "turn_done",
    session_id: null,
    is_error,
    result: "",
    usage: { input_tokens: 0, output_tokens: 0 },
    cost_usd: null,
  }) as unknown as ChatEvent;

const run = (actions: readonly ChatAction[]) => actions.reduce(chatReducer, CHAT_STARTED);
const text = (value: string): ChatAction => ({
  type: "event",
  event: { type: "text", text: value },
});

const CHOICE: Question = {
  number: 2,
  text: "Pick one?",
  kind: "single",
  recommended: [],
  options: [
    { key: "a", label: "Alpha", consequence: undefined },
    { key: "b", label: "Beta", consequence: undefined },
  ],
};
const YESNO: Question = { number: 3, text: "Ship?", kind: "yesno", recommended: [] };
const TEXT: Question = { number: 4, text: "Name?", kind: "text", recommended: [] };

describe("assistMode", () => {
  it("maps the agent status and the consent", () => {
    expect(assistMode(null, true)).toBe("checking");
    expect(assistMode({ state: "unavailable_in_store" }, true)).toBe("store");
    expect(assistMode({ state: "not_installed", kind: "codex" }, true)).toBe("not_installed");
    expect(assistMode({ state: "not_logged_in", kind: "gemini" }, true)).toBe("not_logged_in");
    expect(assistMode(AVAILABLE, false)).toBe("consent_needed");
    expect(assistMode(AVAILABLE, true)).toBe("ready");
  });
});

describe("chatReducer", () => {
  it("joins the blocks of one reply and closes the turn", () => {
    const state = run([text("Hi"), text("More"), { type: "event", event: turnDone(false) }]);
    expect(state.messages).toEqual([{ role: "assistant", text: "Hi\n\nMore" }]);
    expect(state.streaming).toBe(false);
    expect(lastAssistantText(state)).toBe("Hi\n\nMore");
  });

  it("starts a new reply after a user message and flags failures and the end", () => {
    const state = run([
      text("Q?"),
      { type: "event", event: turnDone(false) },
      { type: "user", text: "Why?" },
      text("Because"),
      { type: "event", event: turnDone(true) },
      { type: "event", event: { type: "other", kind: "x" } },
      { type: "event", event: { type: "ended", code: 0 } },
    ]);
    expect(state.messages.map((m) => m.role)).toEqual(["assistant", "user", "assistant"]);
    expect(state).toMatchObject({ streaming: false, failed: true, ended: true });
    expect(run([{ type: "user", text: "x" }, { type: "send_failed" }])).toMatchObject({
      streaming: false,
      failed: true,
    });
  });
});

describe("stripDraft", () => {
  it("removes complete and half-written draft blocks", () => {
    const draft = "<!-- gitoodo:draft -->\n2b\n\nWhy\n<!-- /gitoodo:draft -->";
    expect(stripDraft(`Take b.\n\n${draft}`)).toBe("Take b.");
    expect(stripDraft("Take b.\n<!-- gitoodo:draft -->\n2b")).toBe("Take b.");
  });
});

describe("answerLineToValue", () => {
  it("reads the line for its own question and kind only", () => {
    expect(answerLineToValue(CHOICE, "2b")).toEqual({ kind: "choice", keys: ["b"] });
    expect(answerLineToValue(CHOICE, "2z")).toBeUndefined();
    expect(answerLineToValue(CHOICE, "1b")).toBeUndefined();
    expect(answerLineToValue(YESNO, "3 ja")).toEqual({ kind: "yesno", value: "yes" });
    expect(answerLineToValue(YESNO, "3b")).toBeUndefined();
    expect(answerLineToValue(TEXT, '4 "Gitoodo"')).toEqual({ kind: "text", text: "Gitoodo" });
    expect(answerLineToValue(TEXT, '4 explain "unclear"')).toEqual({
      kind: "explain",
      note: "unclear",
    });
    expect(answerLineToValue(TEXT, "nonsense")).toBeUndefined();
  });
});

describe("composeExtra", () => {
  it("folds the summaries into the note only when wanted", () => {
    expect(composeExtra("  ", [], true, "S")).toBeNull();
    expect(composeExtra("Note", ["Sum"], false, "S")).toBe("Note");
    expect(composeExtra("", ["Sum", " "], true, "S")).toBe(
      "<details>\n<summary>S</summary>\n\nSum\n\n</details>",
    );
    expect(composeExtra("Note", ["A", "B"], true, "S")).toBe(
      "Note\n\n<details>\n<summary>S</summary>\n\nA\n\nB\n\n</details>",
    );
  });
});

describe("free-comment assist", () => {
  it("carries issue and comment context and unwraps the text draft before posting", () => {
    const question = assistQuestion(FREE_COMMENT_NUMBER, undefined, {
      body: "Deploy the preview?",
      comments: [
        {
          id: 1,
          html_url: "https://forge.example/acme/repo/issues/1#comment-1",
          author: "reviewer",
          body: "Only after backup.",
          created_at: "2026-11-14T10:00:00Z",
        },
      ],
    });
    expect(question?.kind).toBe("text");
    expect(question?.text).toContain("Deploy the preview?");
    expect(question?.text).toContain("reviewer:\nOnly after backup.");
    if (question === undefined) throw new Error("Missing free-comment context");
    const draft = answerLineToValue(question, '1 "First **back up**.\\nThen deploy."');
    expect(draft).toEqual({ kind: "text", text: "First **back up**.\nThen deploy." });
    if (draft?.kind !== "text") throw new Error("Missing text draft");
    expect(composeExtra(draft.text, ["Backup agreed."], false, "Summary")).toBe(draft.text);
    expect(composeExtra(draft.text, ["Backup agreed."], true, "Summary")).toBe(
      `${draft.text}\n\n<details>\n<summary>Summary</summary>\n\nBackup agreed.\n\n</details>`,
    );
    expect(assistQuestion(2, undefined, { body: "", comments: [] })).toBeUndefined();
  });
});

describe("chatContext", () => {
  const entry = { repo: "acme/app", number: 7, title: "Pick a store" };
  const block = { questions: [CHOICE, YESNO] } as unknown as Parameters<typeof chatContext>[1];

  it("names repository, issue and the discussed question for the large view", () => {
    expect(chatContext(2, block, entry)).toEqual({
      repo: "acme/app",
      issue: "#7 Pick a store",
      question: CHOICE,
    });
  });

  it("has no question for a free comment and nothing without an open chat", () => {
    expect(chatContext(FREE_COMMENT_NUMBER, undefined, entry)?.question).toBeUndefined();
    expect(chatContext(null, block, entry)).toBeNull();
    expect(chatContext(9, block, entry)).toBeNull();
  });
});
