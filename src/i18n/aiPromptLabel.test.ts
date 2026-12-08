// #1093: the question sheet's prompt button names its effect (copying), not a dialogue; the chat
// button ("Mit KI besprechen") keeps the conversation wording.
import { describe, expect, it } from "vitest";

import { detail } from "./detail";

describe("aiPrompt label", () => {
  it("says it copies", () => {
    expect(detail.de.aiPrompt).toContain("kopieren");
    expect(detail.en.aiPrompt.toLowerCase()).toContain("copy");
  });
});
