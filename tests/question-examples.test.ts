import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { parseAnswer, parsePlainAnswer } from "../src/question/answer.ts";
import { parseQuestions } from "../src/question/parse.ts";

// Drift guard: every example in the spec and in the agent skill must be understood by the parser.
const SPEC = "docs/question-format.md";
const SKILL = "skill/gitoodo-questions/SKILL.md";
const AGENTS = "skill/agents-section.md";
// Shared with the Rust drift test; example inputs remain exclusively in the format document.
const EXPECTED: unknown = JSON.parse(
  readFileSync(new URL("./question-examples.expected.json", import.meta.url), "utf8"),
);
const REPLIES = JSON.parse(
  readFileSync(new URL("./question-replies.expected.json", import.meta.url), "utf8"),
) as { id: string; reply: string; entries: unknown }[];
const FENCE = /^```text(?: (example|answer|invalid))?\n([^]*?)^```/gm;

function examples(file: string, kind: string): string[] {
  const text = readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
  return [...text.matchAll(FENCE)].filter((m) => m[1] === kind).map((m) => m[2] ?? "");
}

describe.each([SPEC, SKILL, AGENTS])("examples in %s", (file) => {
  it("question examples parse to exactly one block", () => {
    for (const body of examples(file, "example")) expect(parseQuestions(body)).toHaveLength(1);
  });

  it("answer examples parse", () => {
    for (const body of examples(file, "answer")) expect(parseAnswer(body)).toBeDefined();
  });

  it("invalid examples stay plain text", () => {
    for (const body of examples(file, "invalid")) expect(parseQuestions(body)).toEqual([]);
  });
});

describe("example coverage", () => {
  it("matches the same complete results as the Rust parser", () => {
    expect(JSON.parse(JSON.stringify(examples(SPEC, "example").map(parseQuestions)))).toEqual(
      EXPECTED,
    );
  });

  it("reads plain replies exactly like the Rust parser", () => {
    const blocks = examples(SPEC, "example").flatMap(parseQuestions);
    expect(REPLIES.length).toBeGreaterThanOrEqual(20);
    for (const { id, reply, entries } of REPLIES) {
      const block = blocks.find((b) => b.id === id);
      if (block === undefined) throw new Error(`unknown block ${id}`);
      const actual = parsePlainAnswer(reply, block)?.map(({ number, value }) => {
        if (value.kind === "choice") return { number, choice: value.keys.join("") };
        if (value.kind === "yesno") return { number, yesno: value.value };
        if (value.kind === "explain") return { number, explain: value.note };
        if (value.kind === "other") return { number, other: value.text };
        return { number, text: value.text };
      });
      expect(actual ?? null, `${id}: ${JSON.stringify(reply)}`).toEqual(entries);
    }
  });

  it("the spec carries at least three valid, two answer and three invalid examples", () => {
    expect(examples(SPEC, "example").length).toBeGreaterThanOrEqual(3);
    expect(examples(SPEC, "answer").length).toBeGreaterThanOrEqual(2);
    expect(examples(SPEC, "invalid").length).toBeGreaterThanOrEqual(3);
  });

  it("the skill carries a question and an answer example", () => {
    expect(examples(SKILL, "example").length).toBeGreaterThanOrEqual(1);
    expect(examples(SKILL, "answer").length).toBeGreaterThanOrEqual(1);
  });

  it("the spec examples cover all four question kinds", () => {
    const kinds = new Set(
      examples(SPEC, "example")
        .flatMap(parseQuestions)
        .flatMap((block) => block.questions.map((question) => question.kind)),
    );
    expect([...kinds].sort()).toEqual(["multiple", "single", "text", "yesno"]);
  });

  it("answers in the spec match the ids of the spec question examples", () => {
    const ids = new Set(
      examples(SPEC, "example")
        .flatMap(parseQuestions)
        .map((block) => block.id),
    );
    for (const body of examples(SPEC, "answer"))
      expect(ids.has(parseAnswer(body)?.blockId ?? "")).toBe(true);
  });
});

describe("AGENTS.md section", () => {
  const read = (file: string) => readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
  const body = (text: string) => text.replace(/^---\n[^]*?\n---\n/, "").replace(/^#+ /gm, "");

  it("carries the same rules and examples as the skill", () => {
    expect(body(read(AGENTS)).trim()).toBe(body(read(SKILL)).trim());
  });

  it("names the marker lines of the format document", () => {
    for (const marker of ['<!-- gitoodo:questions v2 id="', "<!-- /gitoodo:questions -->"]) {
      expect(read(SPEC)).toContain(marker);
      expect(read(AGENTS)).toContain(marker);
    }
  });
});
