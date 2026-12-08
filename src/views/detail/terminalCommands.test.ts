import { describe, expect, it } from "vitest";
import { parseQuestions } from "../../question/parse";
import { optionCommands } from "./terminalCommands";

const BLOCK = `<!-- gitoodo:questions v2 id="q1" kind="worker" -->
@me **Me**
The build fails on this machine.
1. How do I go on?
   a) Run \`npm ci\` first – takes a minute
   b) Leave it – the check runs on the forge with \`npm run check\`
   c) Clear the cache – \`npm ci\` again afterwards
   Recommendation: a
2. Ship it? (yes/no)
<!-- /gitoodo:questions -->`;

describe("optionCommands (#1645)", () => {
  it("offers the options' commands in backticks, each once and in order", () => {
    const [block] = parseQuestions(BLOCK);
    expect(optionCommands(block)).toEqual(["npm ci", "npm run check"]);
  });

  it("offers nothing without a block or without backticks", () => {
    expect(optionCommands(undefined)).toEqual([]);
    const [plain] = parseQuestions(BLOCK.replaceAll("`", ""));
    expect(optionCommands(plain)).toEqual([]);
  });
});
