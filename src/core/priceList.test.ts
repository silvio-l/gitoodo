import { describe, expect, it } from "vitest";
import { priceModel, priceOf, tokensCost } from "./priceList";

const NOV = new Date(2026, 10, 23, 12).getTime();
const JAN = new Date(2027, 0, 5, 12).getTime();

describe("price list (#1713)", () => {
  it("knows the agents' models and nothing else", () => {
    expect(priceOf("claude-opus-5-5", 0, NOV)).toMatchObject({ input: 4, output: 20 });
    expect(priceOf("gpt-6-astra", 0, NOV)).toMatchObject({ input: 10, cacheRead: 1, output: 50 });
    expect(priceOf("gemini-3.1-pro-preview", 0, NOV)).toMatchObject({ input: 2, output: 12 });
    // Unknown: no price at all, never a neighbour's.
    expect(priceOf("claude-opus-9", 0, NOV)).toBeNull();
    expect(priceOf("gpt-7", 0, NOV)).toBeNull();
    expect(tokensCost({ model: "mystery", input: 1_000_000, output: 0 }, NOV)).toBeNull();
  });

  it("reads model ids as the agents write them", () => {
    expect(priceModel("claude-haiku-4-5-20251001")).toBe("claude-haiku-4-5");
    expect(priceModel("Claude-Opus-5-5[1m]")).toBe("claude-opus-5-5");
    expect(priceModel("models/gemini-3.1-pro-preview")).toBe("gemini-3.1-pro-preview");
    expect(priceOf("claude-haiku-4-5-20251001", 0, NOV)).toMatchObject({ input: 1 });
  });

  it("prices cache reads and writes apart from input", () => {
    // Opus 5.5: input 4, 5-minute write 5, 1-hour write 8, read 0.20, output 20 $ per million.
    const cost = tokensCost(
      {
        model: "claude-opus-5-5",
        input: 1_000_000,
        output: 1_000_000,
        cache_read: 10_000_000,
        cache_write: 1_000_000,
        cache_write_long: 1_000_000,
      },
      NOV,
    );
    expect(cost).toBeCloseTo(4 + 20 + 2 + 5 + 8, 6);
    // Codex: cached input at its own price.
    expect(
      tokensCost({ model: "gpt-6.1-sol", input: 1_000_000, output: 0, cache_read: 1_000_000 }, NOV),
    ).toBeCloseTo(2.1, 6);
  });

  it("takes the price of the prompt size", () => {
    expect(priceOf("claude-haiku-5-5", 0, NOV)?.input).toBe(0.1);
    expect(priceOf("claude-haiku-5-5", 100_000, NOV)?.input).toBe(0.5);
    expect(priceOf("gemini-3.1-pro-preview", 100_000, NOV)?.input).toBe(2);
    expect(priceOf("gemini-3.1-pro-preview", 200_000, NOV)?.input).toBe(4);
    // OpenAI above 272K tokens: not in the table, so unknown.
    expect(priceOf("gpt-6-astra", 200_000, NOV)?.input).toBe(10);
    expect(priceOf("gpt-6-astra", 272_000, NOV)).toBeNull();
  });

  it("follows prices that change on a date", () => {
    expect(priceOf("gemini-3.8-flash", 0, NOV)?.input).toBe(0.75);
    expect(priceOf("gemini-3.8-flash", 0, JAN)?.input).toBe(1.5);
    // The promotional price ends; what follows was not published.
    expect(priceOf("gpt-5.6-sol", 0, NOV)?.input).toBe(4);
    expect(priceOf("gpt-5.6-sol", 0, JAN)).toBeNull();
    // gemini-2.5-pro runs on gemini-3.8-flash from December.
    expect(priceOf("gemini-2.5-pro", 0, NOV)?.input).toBe(1.25);
    expect(priceOf("gemini-2.5-pro", 0, new Date(2026, 11, 2).getTime())?.input).toBe(0.75);
  });
});
