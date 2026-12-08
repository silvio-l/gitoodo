import { describe, expect, it } from "vitest";
import {
  buildAnswer,
  isAnswered,
  markerAnswerId,
  parseAnswer,
  parsePlainAnswer,
} from "./answer.ts";
import { parseQuestions } from "./parse.ts";
import type { AnswerEntry, QuestionBlock } from "./types.ts";

const open = (id: string, version = 2) =>
  `<!-- gitoodo:questions v${String(version)} id="${id}" kind="worker" -->`;
const close = "<!-- /gitoodo:questions -->";
const wrap = (id: string, inner: string) => `${open(id)}\n${inner}\n${close}`;

const full = wrap(
  "all",
  [
    "@silvio **Silvio** (Antwort z. B. `1b` oder `1 yes`)",
    "Context one",
    "Context two",
    "Deadline: 2026-11-20",
    "1. Pick one?",
    "   a) Alpha – because",
    "   b) Beta",
    "   Recommendation: b",
    "2. Several? (multiple)",
    "   a) A",
    "   b) B",
    "   c) C – extra - dash",
    "   Recommendation: a, c – reason",
    "",
    "3. Name? (text)",
  ].join("\n"),
);

function onlyBlock(body: string): QuestionBlock {
  const [block, ...rest] = parseQuestions(body);
  if (block === undefined || rest.length > 0) throw new Error("expected exactly one block");
  return block;
}

describe("parseQuestions", () => {
  it("parses all four kinds with header, context, deadline and recommendations", () => {
    const block = onlyBlock(`Intro text\n\n${full}\n\nOutro`);
    expect(block).toMatchObject({
      id: "all",
      mention: "silvio",
      addressee: "Silvio",
      context: ["Context one", "Context two"],
      deadline: "2026-11-20",
    });
    expect(block.questions.map((q) => [q.number, q.kind, q.recommended])).toEqual([
      [1, "single", ["b"]],
      [2, "multiple", ["a", "c"]],
      [3, "text", []],
    ]);
    const first = block.questions[0];
    expect(
      first?.kind === "single" && first.options.map((o) => [o.key, o.label, o.consequence]),
    ).toEqual([
      ["a", "Alpha", "because"],
      ["b", "Beta", undefined],
    ]);
  });

  it("works without header and normalises CRLF", () => {
    const block = onlyBlock(wrap("x", "1. Ok? (yes/no)").replace(/\n/g, "\r\n"));
    expect(block.mention).toBeUndefined();
    expect(block.questions).toHaveLength(1);
  });

  it("finds several blocks and keeps the first of a duplicate id", () => {
    const body = [
      wrap("one", "1. A? (yes/no)"),
      "text",
      wrap("two", "1. B? (text)"),
      wrap("one", "1. C? (text)"),
    ].join("\n");
    const blocks = parseQuestions(body);
    expect(blocks.map((b) => b.id)).toEqual(["one", "two"]);
    expect(blocks[0]?.questions[0]?.text).toBe("A?");
  });

  it("ignores blocks in code fences", () => {
    expect(parseQuestions(`\`\`\`\n${wrap("q", "1. A? (yes/no)")}\n\`\`\``)).toEqual([]);
  });

  it("keeps a mixed-marker line inside the code fence", () => {
    const body = ["~~~", "~~~`", wrap("example", "1. A? (text)"), "~~~"].join("\n");
    expect(parseQuestions(body)).toEqual([]);
  });

  it("skips an unclosed block but still finds a later valid one", () => {
    const body = `${open("broken")}\n1. A? (yes/no)\n\n${wrap("good", "1. B? (yes/no)")}`;
    expect(parseQuestions(body).map((b) => b.id)).toEqual(["good"]);
  });

  it.each([
    ["wrong version", `${open("a", 1)}\n1. A? (yes/no)\n${close}`],
    ["missing id", `<!-- gitoodo:questions v2 kind="worker" -->\n1. A? (yes/no)\n${close}`],
    ["bad id", `<!-- gitoodo:questions v2 id="a b" kind="worker" -->\n1. A? (yes/no)\n${close}`],
    ["no question", wrap("a", "@x **X**\nJust text")],
    ["one option", wrap("a", "1. A?\n   a) Only")],
    ["five options", wrap("a", "1. A?\n   a) 1\n   b) 2\n   c) 3\n   d) 4\n   e) 5")],
    ["option gap", wrap("a", "1. A?\n   a) One\n   c) Three")],
    ["unknown recommendation", wrap("a", "1. A?\n   a) One\n   b) Two\n   Recommendation: c")],
    ["options on yes/no", wrap("a", "1. A? (yes/no)\n   a) One\n   b) Two")],
    ["yes/no recommends option", wrap("a", "1. A? (yes/no)\n   Recommendation: a")],
    ["empty body", ""],
  ])("treats %s as plain text", (_name, body) => {
    expect(parseQuestions(body)).toEqual([]);
  });

  it("treats an unclosed outer marker as plain text and keeps the inner block", () => {
    const body = `${open("a")}\n${wrap("b", "1. A? (yes/no)")}`;
    expect(parseQuestions(body).map((b) => b.id)).toEqual(["b"]);
  });

  it("does not let one invalid block hide another", () => {
    const body = `${wrap("bad", "1. A?\n   a) Only")}\n${wrap("good", "1. B? (yes/no)")}`;
    expect(parseQuestions(body).map((b) => b.id)).toEqual(["good"]);
  });
});

describe("tolerant reading", () => {
  it.each([
    ["missing options", "1. Missing options?", 1, 0],
    ["several for single", "1. Several?\na) A\nb) B\nRecommendation: a,b", 1, 0],
    ["recommendation twice", "1. Twice?\na) A\nb) B\nRecommendation: a\nRecommendation: b", 1, 0],
    ["stray line", "1. Stray? (yes/no)\nextra", 1, 0],
    ["numbering gap", "1. A? (text)\n3. B? (text)", 1, 0],
    [
      "five questions",
      "1. A? (text)\n2. B? (text)\n3. C? (text)\n4. D? (text)\n5. E? (text)",
      5,
      0,
    ],
    ["four context lines", "a\nb\nc\nd\n1. A? (text)", 1, 3],
    ["two deadlines", "Deadline: 2026-01-01\nDeadline: 2026-01-02\n1. A? (text)", 1, 0],
  ])("reads a marked block with %s", (_name, inner, questions, context) => {
    const block = onlyBlock(wrap("slip", inner));
    expect(block.origin).toBe("tolerant");
    expect(block.questions).toHaveLength(questions);
    expect(block.context).toHaveLength(context);
  });

  it("marks exact blocks as strict", () => {
    expect(onlyBlock(full).origin).toBe("strict");
  });

  it("finds unmarked question lists with a stable valid id", () => {
    const text = "1. Which one?\n   a) X\n   b) Y\n   Recommendation: a\n";
    const block = onlyBlock(text);
    expect(block.origin).toBe("unmarked");
    expect(block.id).toMatch(/^[A-Za-z0-9._-]{1,64}$/);
    expect(onlyBlock(`Hi\n\n${text}\nBye`).id).toBe(block.id);
    expect(onlyBlock("1)  WHICH  one?\n  A. x\n  B. y").id).toBe(block.id);
  });

  it.each(["1. A?\n2. B?", "1. Plain item\n2. Another", "> 1. A?\n>    a) x\n>    b) y"])(
    "does not take %j for a question list",
    (text) => {
      expect(parseQuestions(text)).toEqual([]);
    },
  );

  it("never turns a broken marked block into an unmarked card", () => {
    const broken = `${open("z", 1)}\n1. A?\n   a) x\n   b) y\n${close}`;
    expect(parseQuestions(broken)).toEqual([]);
  });

  it("reads plain replies and refuses what does not fit", () => {
    const block = onlyBlock(full);
    expect(parsePlainAnswer("1c", block)).toBeUndefined();
    expect(parsePlainAnswer('1b, 2: ac. 3 "x"', block)?.map((e) => e.number)).toEqual([1, 2, 3]);
    expect(parsePlainAnswer("> 1b\n2a", block)?.map((e) => e.number)).toEqual([2]);
    expect(parsePlainAnswer('1b\n<!-- gitoodo:answer v2 id="all" -->', block)).toBeUndefined();
    expect(parsePlainAnswer("sounds good", block)).toBeUndefined();
    expect(markerAnswerId('<!-- gitoodo:answer v2 id="x" -->\n1b')).toBe("x");
    expect(markerAnswerId("1b")).toBeUndefined();
  });
});

describe("answers", () => {
  const block = onlyBlock(full);
  const entries: AnswerEntry[] = [
    { number: 3, value: { kind: "text", text: 'Say "hi"\nline two' } },
    { number: 1, value: { kind: "choice", keys: ["b"] } },
    { number: 2, value: { kind: "choice", keys: ["c", "a"] } },
  ];
  const yesNo = onlyBlock(wrap("yn", "1. Go? (yes/no)"));

  it("round-trips every kind, sorted, with free text", () => {
    const built = buildAnswer(block, entries, "  Thanks.\n");
    if (!built.ok) throw new Error(built.error);
    expect(built.body).toBe(
      '<!-- gitoodo:answer v2 id="all" -->\n1b 2ac 3 "Say \\"hi\\"\\nline two"\n\nThanks.',
    );
    const parsed = parseAnswer(built.body);
    expect(parsed?.blockId).toBe("all");
    expect(parsed?.freeText).toBe("Thanks.");
    expect(parsed?.entries.map((e) => e.number)).toEqual([1, 2, 3]);
    expect(parsed?.entries[1]?.value).toEqual({ kind: "choice", keys: ["a", "c"] });
    expect(parsed?.entries[2]?.value).toEqual({ kind: "text", text: 'Say "hi"\nline two' });
  });

  it("round-trips an own answer to a choice and refuses it elsewhere (#1200)", () => {
    const built = buildAnswer(block, [
      { number: 1, value: { kind: "other", text: '  Only "Gamma"  ' } },
    ]);
    expect(built).toEqual({
      ok: true,
      body: '<!-- gitoodo:answer v2 id="all" -->\n1 other "Only \\"Gamma\\""',
    });
    if (!built.ok) throw new Error(built.error);
    expect(parseAnswer(built.body)?.entries).toEqual([
      { number: 1, value: { kind: "other", text: 'Only "Gamma"' } },
    ]);
    expect(buildAnswer(block, [{ number: 3, value: { kind: "other", text: "x" } }]).ok).toBe(false);
    expect(buildAnswer(block, [{ number: 1, value: { kind: "other", text: " " } }]).ok).toBe(false);
    expect(parseAnswer('<!-- gitoodo:answer v2 id="x" -->\n1 ANDERS "y" 2a')?.entries).toEqual([
      { number: 1, value: { kind: "other", text: "y" } },
      { number: 2, value: { kind: "choice", keys: ["a"] } },
    ]);
    for (const line of ["1 other", '1other "x"', '1 other "open']) {
      expect(parseAnswer(`<!-- gitoodo:answer v2 id="x" -->\n${line}`)).toBeUndefined();
    }
  });

  it("allows partial answers without free text", () => {
    const built = buildAnswer(block, [{ number: 2, value: { kind: "choice", keys: ["b"] } }]);
    expect(built).toEqual({ ok: true, body: '<!-- gitoodo:answer v2 id="all" -->\n2b' });
  });

  it("accepts several keys for a single choice and writes them sorted", () => {
    const built = buildAnswer(block, [{ number: 1, value: { kind: "choice", keys: ["b", "a"] } }]);
    expect(built).toEqual({ ok: true, body: '<!-- gitoodo:answer v2 id="all" -->\n1ab' });
    if (!built.ok) throw new Error(built.error);
    expect(parseAnswer(built.body)?.entries[0]?.value).toEqual({
      kind: "choice",
      keys: ["a", "b"],
    });
  });

  it("rejects a repeated key on a single choice", () => {
    const bad: AnswerEntry[] = [{ number: 1, value: { kind: "choice", keys: ["a", "a"] } }];
    expect(buildAnswer(block, bad).ok).toBe(false);
  });

  it("round-trips a yes/no answer", () => {
    const built = buildAnswer(yesNo, [{ number: 1, value: { kind: "yesno", value: "no" } }]);
    if (!built.ok) throw new Error(built.error);
    expect(built.body).toBe('<!-- gitoodo:answer v2 id="yn" -->\n1 no');
    expect(parseAnswer(built.body)?.entries[0]?.value).toEqual({ kind: "yesno", value: "no" });
  });

  it.each<[string, AnswerEntry[]]>([
    ["no entries", []],
    ["unknown question", [{ number: 9, value: { kind: "yesno", value: "yes" } }]],
    [
      "duplicate question",
      [
        { number: 1, value: { kind: "choice", keys: ["a"] } },
        { number: 1, value: { kind: "choice", keys: ["b"] } },
      ],
    ],
    ["wrong kind", [{ number: 1, value: { kind: "yesno", value: "yes" } }]],
    ["unknown key", [{ number: 2, value: { kind: "choice", keys: ["d"] } }]],
    ["empty multiple", [{ number: 2, value: { kind: "choice", keys: [] } }]],
    ["blank text", [{ number: 3, value: { kind: "text", text: "  " } }]],
  ])("rejects %s", (_name, bad) => {
    expect(buildAnswer(block, bad).ok).toBe(false);
  });

  it("parses typed answers case-insensitively", () => {
    const parsed = parseAnswer('<!-- gitoodo:answer v2 id="x" -->\n1B 2 JA');
    expect(parsed?.entries.map((e) => e.value)).toEqual([
      { kind: "choice", keys: ["b"] },
      { kind: "yesno", value: "yes" },
    ]);
  });

  it.each([
    ["no marker", "1b 2 yes"],
    ["wrong version", '<!-- gitoodo:answer v1 id="x" -->\n1b'],
    ["empty answer line", '<!-- gitoodo:answer v2 id="x" -->\n\nfree'],
    ["garbage token", '<!-- gitoodo:answer v2 id="x" -->\n1b nonsense'],
    ["trailing letters", '<!-- gitoodo:answer v2 id="x" -->\n1bx'],
    ["duplicate number", '<!-- gitoodo:answer v2 id="x" -->\n1a 1b'],
    ["duplicate key", '<!-- gitoodo:answer v2 id="x" -->\n1aa'],
    ["broken quote", '<!-- gitoodo:answer v2 id="x" -->\n1 "open'],
    ["quoted in fence", '```\n<!-- gitoodo:answer v2 id="x" -->\n1b\n```'],
  ])("does not treat %s as an answer", (_name, comment) => {
    expect(parseAnswer(comment)).toBeUndefined();
  });

  it("detects answered blocks by id among the comments", () => {
    const comments = [
      "Looks good, will think about it.",
      '<!-- gitoodo:answer v2 id="other" -->\n1a',
      '<!-- gitoodo:answer v2 id="all" -->\n1a',
    ];
    expect(isAnswered("all", comments)).toBe(true);
    expect(isAnswered("missing", comments)).toBe(false);
    expect(isAnswered("all", comments.slice(0, 2))).toBe(false);
    expect(isAnswered("all", [])).toBe(false);
  });
});
