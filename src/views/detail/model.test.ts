import { describe, expect, it } from "vitest";
import { setLanguage } from "../../i18n";
import { buildAnswer } from "../../question/answer";
import { parseQuestions } from "../../question/parse";
import type { QuestionBlock } from "../../question/types";
import {
  answerChips,
  unansweredNumbers,
  chipWord,
  answerEntries,
  applyRecommendations,
  chosenCount,
  isExplaining,
  isOther,
  keepFirstOption,
  setExplain,
  setOther,
  setText,
  setYesNo,
  toCoreAnswers,
  toggleOption,
  type Selection,
} from "./model";

const BODY = [
  '<!-- gitoodo:questions v2 id="card" kind="worker" -->',
  "@silvio **Silvio**",
  "1. Pick one?",
  "   a) Alpha",
  "   b) Beta",
  "   Recommendation: b",
  "2. Ship it? (yes/no)",
  "   Recommendation: yes",
  "3. Several? (multiple)",
  "   a) A",
  "   b) B",
  "   c) C",
  "   Recommendation: c, a",
  "<!-- /gitoodo:questions -->",
].join("\n");

const TEXT_BODY = [
  '<!-- gitoodo:questions v2 id="t" kind="worker" -->',
  "1. Pick one?",
  "   a) Alpha",
  "   b) Beta",
  "2. Name? (text)",
  "<!-- /gitoodo:questions -->",
].join("\n");

function block(body: string): QuestionBlock {
  const [first] = parseQuestions(body);
  if (first === undefined) throw new Error("fixture does not parse");
  return first;
}

function question(b: QuestionBlock, number: number) {
  const q = b.questions.find((x) => x.number === number);
  if (q === undefined) throw new Error(`no question ${String(number)}`);
  return q;
}

describe("applyRecommendations", () => {
  it("fills every recommended answer, multiple keys sorted", () => {
    const card = block(BODY);
    const selection = applyRecommendations(card, {});
    expect(answerChips(answerEntries(card, selection))).toEqual(["1b", "2 yes", "3ac"]);
  });

  it("overwrites recommended questions but keeps answers without a recommendation", () => {
    const card = block(TEXT_BODY);
    let selection: Selection = toggleOption(question(card, 1), {}, "a");
    selection = setText(question(card, 2), selection, "Gitoodo");
    expect(applyRecommendations(card, selection)).toEqual(selection);

    const withRec = block(BODY);
    const own = toggleOption(question(withRec, 1), {}, "a");
    expect(applyRecommendations(withRec, own)[1]).toEqual({ kind: "choice", keys: ["b"] });
  });
});

describe("selection changes", () => {
  it("single replaces, multiple toggles and drops an empty choice", () => {
    const card = block(BODY);
    let s = toggleOption(question(card, 1), {}, "a");
    s = toggleOption(question(card, 1), s, "b");
    expect(s[1]).toEqual({ kind: "choice", keys: ["b"] });
    s = toggleOption(question(card, 3), s, "c");
    s = toggleOption(question(card, 3), s, "a");
    expect(s[3]).toEqual({ kind: "choice", keys: ["a", "c"] });
    s = toggleOption(question(card, 3), s, "a");
    s = toggleOption(question(card, 3), s, "c");
    expect(s[3]).toBeUndefined();
  });

  it("adding on a single choice toggles keys and the answer lists them sorted", () => {
    const card = block(BODY);
    const q = question(card, 1);
    let s = toggleOption(q, {}, "b");
    s = toggleOption(q, s, "a", true);
    expect(chosenCount(q, s)).toBe(2);
    expect(answerChips(answerEntries(card, s))).toEqual(["1ab"]);
    expect(toCoreAnswers(answerEntries(card, s))).toEqual([
      { kind: "choice", number: 1, keys: ["a", "b"] },
    ]);
    expect(keepFirstOption(q, s)[1]).toEqual({ kind: "choice", keys: ["b"] });
    expect(toggleOption(q, s, "a")[1]).toEqual({ kind: "choice", keys: ["a"] });
    s = toggleOption(q, s, "b", true);
    s = toggleOption(q, s, "a", true);
    expect(s[1]).toBeUndefined();
  });

  it("blank text counts as unanswered", () => {
    const card = block(TEXT_BODY);
    expect(setText(question(card, 2), { 2: { kind: "text", text: "x" } }, "  ")[2]).toBeUndefined();
  });
});

describe("answerChips", () => {
  it("lists answers in question order and shortens long text", () => {
    const card = block(TEXT_BODY);
    let s = setText(question(card, 2), {}, "  a rather long\nanswer text  ");
    s = toggleOption(question(card, 1), s, "b");
    expect(answerChips(answerEntries(card, s))).toEqual(["1b", '2 "a rather long…"']);
  });

  it("ignores values that do not fit the question kind", () => {
    const card = block(BODY);
    const s: Selection = { 1: { kind: "yesno", value: "yes" }, 9: { kind: "text", text: "x" } };
    expect(answerEntries(card, s)).toEqual([]);
  });
});

describe("toCoreAnswers", () => {
  it("maps to the answer_question payload", () => {
    const card = block(BODY);
    let s = applyRecommendations(card, {});
    s = setYesNo(question(card, 2), s, "no");
    expect(toCoreAnswers(answerEntries(card, s))).toEqual([
      { kind: "choice", number: 1, keys: ["b"] },
      { kind: "yesno", number: 2, yes: false },
      { kind: "choice", number: 3, keys: ["a", "c"] },
    ]);
  });
});

describe("explanation requests", () => {
  it("send any question back next to the other answers and the note", () => {
    const card = block(TEXT_BODY);
    let s = setExplain(question(card, 1), {}, true, "  Was heißt Beta?  ");
    s = setText(question(card, 2), s, "Gitoodo");
    const entries = answerEntries(card, s);
    expect(answerChips(entries)).toEqual(["1 explain", '2 "Gitoodo"']);
    expect(toCoreAnswers(entries)).toEqual([
      { kind: "explain", number: 1, note: "Was heißt Beta?" },
      { kind: "text", number: 2, text: "Gitoodo" },
    ]);
    const built = buildAnswer(card, entries, "Danke");
    expect(built).toEqual({
      ok: true,
      body: '<!-- gitoodo:answer v2 id="t" -->\n1 explain "Was heißt Beta?" 2 "Gitoodo"\n\nDanke',
    });
  });

  it("leave out an empty note and replace or give way to an answer", () => {
    const card = block(BODY);
    const yesno = question(card, 2);
    let s = setYesNo(yesno, {}, "yes");
    s = setExplain(yesno, s, true);
    expect(isExplaining(yesno, s)).toBe(true);
    expect(toCoreAnswers(answerEntries(card, s))).toEqual([{ kind: "explain", number: 2 }]);
    s = setYesNo(yesno, s, "no");
    expect(isExplaining(yesno, s)).toBe(false);
    s = toggleOption(question(card, 3), setExplain(question(card, 3), s, true), "b");
    expect(answerChips(answerEntries(card, s))).toEqual(["2 no", "3b"]);
    expect(setExplain(yesno, s, false)[2]).toBeUndefined();
  });
});

describe("own answers (#1200)", () => {
  it("answer a choice with own text instead of the options", () => {
    const card = block(BODY);
    const single = question(card, 1);
    const several = question(card, 3);
    let s = toggleOption(single, {}, "a");
    s = setOther(single, s, true);
    expect(isOther(single, s)).toBe(true);
    // An empty own answer keeps the field open but is not sent.
    expect(answerEntries(card, s)).toEqual([]);
    s = setOther(single, s, true, "  Gamma, please  ");
    s = setOther(several, toggleOption(several, s, "b"), true, "None of them");
    const entries = answerEntries(card, s);
    expect(answerChips(entries)).toEqual(["1 other", "3 other"]);
    expect(toCoreAnswers(entries)).toEqual([
      { kind: "other", number: 1, text: "Gamma, please" },
      { kind: "other", number: 3, text: "None of them" },
    ]);
    const built = buildAnswer(card, entries, "");
    expect(built.ok && built.body.split("\n")[1]).toBe(
      '1 other "Gamma, please" 3 other "None of them"',
    );
    setLanguage("de");
    expect(answerChips(entries, chipWord)).toEqual(["1 eigene Antwort", "3 eigene Antwort"]);
    setLanguage("system");
  });

  it("give way to an option and never apply to yes/no", () => {
    const card = block(BODY);
    const single = question(card, 1);
    let s = setOther(single, {}, true, "x");
    s = toggleOption(single, s, "b");
    expect(isOther(single, s)).toBe(false);
    expect(answerChips(answerEntries(card, s))).toEqual(["1b"]);
    expect(setOther(question(card, 2), s, true, "x")).toBe(s);
    expect(setOther(single, setOther(single, s, true, "x"), false)[1]).toBeUndefined();
  });
});

describe("chip words", () => {
  it("read in the app language while the answer line keeps its tokens", () => {
    const card = block(BODY);
    let s = setYesNo(question(card, 2), {}, "yes");
    s = setExplain(question(card, 3), s, true);
    const entries = answerEntries(card, s);
    setLanguage("de");
    expect(answerChips(entries, chipWord)).toEqual(["2 Ja", "3 erklären"]);
    setLanguage("es");
    expect(answerChips(entries, chipWord)).toEqual(["2 Sí", "3 explicar"]);
    setLanguage("system");
    const built = buildAnswer(card, entries, "");
    expect(built.ok && built.body.split("\n")[1]).toBe("2 yes 3 explain");
  });
});

describe("unansweredNumbers", () => {
  it("names the questions without an answer (#1314)", () => {
    const card = block(BODY);
    const all = applyRecommendations(card, {});
    expect(unansweredNumbers(card, answerEntries(card, all))).toEqual([]);
    const { 1: first } = all;
    const partial = first === undefined ? {} : { 1: first };
    expect(unansweredNumbers(card, answerEntries(card, partial))).toEqual([2, 3]);
  });
});
