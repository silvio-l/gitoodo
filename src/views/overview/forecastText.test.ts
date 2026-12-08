import { afterAll, beforeAll, describe, expect, it } from "vitest";

import type { AgentBudget } from "../../core/apiBudget";
import { formatSoon, setLanguage } from "../../i18n";
import { onMachines } from "./budgetText";
import type { ForecastAgent } from "./dashboardModel";
import {
  around,
  figureText,
  forecastFigure,
  forecastSentence,
  forecastShort,
  leadFigure,
  leadNote,
  usedText,
} from "./forecastText";

const HOUR = 3_600_000;
/** The text with the narrow and no-break spaces of number formats as plain spaces. */
const plain = (text: string) => text.replace(/[\u00a0\u202f]/g, " ");
const NOW = Date.UTC(2026, 10, 23, 14);

let zone: string | undefined;
beforeAll(() => {
  zone = process.env["TZ"];
  process.env["TZ"] = "Europe/Berlin";
});
afterAll(() => {
  if (zone === undefined) delete process.env["TZ"];
  else process.env["TZ"] = zone;
  setLanguage("en");
});

/** 41 % used in the 29 hours since the week started: at that pace used up in 41.7 hours. */
const pace = 41 / (29 * HOUR);
const claudeOut: ForecastAgent = {
  agent: "claude_code",
  name: "Claude Code",
  window: "seven_day",
  forecast: { kind: "out", at: NOW + (59 / 41) * 29 * HOUR, resetsAt: NOW + 139 * HOUR },
  basis: { percent: 41, startedAt: NOW - 29 * HOUR, pace, blended: false },
};
const claudeEnough: ForecastAgent = {
  ...claudeOut,
  forecast: { kind: "enough", resetsAt: NOW + 139 * HOUR },
  basis: { percent: 21, startedAt: NOW - 29 * HOUR, pace: 21 / (29 * HOUR), blended: true },
};
/** Codex at its weekly limit, paused for 23.6 hours. */
const codexEmpty: ForecastAgent = {
  agent: "codex",
  name: "Codex",
  window: "seven_day",
  forecast: { kind: "out", at: NOW, resetsAt: NOW + 23.6 * HOUR },
  basis: { percent: 100, startedAt: NOW - 144.4 * HOUR, pace: 0, blended: false },
  freeAt: NOW + 23.6 * HOUR,
};

describe("label, words and figure read as one phrase (#1874)", () => {
  it("Kontingent reicht noch … before the reset, bis zum Reset … otherwise", () => {
    setLanguage("de");
    expect(leadFigure(claudeOut, NOW)).toEqual({ before: "noch", value: "1 T 17 Std.", after: "" });
    expect(leadFigure(claudeEnough, NOW)).toEqual({
      before: "bis zum Reset",
      value: "5 T 19 Std.",
      after: "",
    });
    // The line below names the moment it runs out, then the reset.
    const outAt = formatSoon(claudeOut.forecast.kind === "out" ? claudeOut.forecast.at : 0, NOW);
    const reset = formatSoon(NOW + 139 * HOUR, NOW);
    expect(leadNote(claudeOut, NOW)).toBe(`aufgebraucht ${outAt} · Reset ${reset}`);
    expect(leadNote(claudeEnough, NOW)).toBe(`Reset ${reset}`);
    setLanguage("en");
    // "Quota lasts 1d 17h": no words needed.
    expect(leadFigure(claudeOut, NOW)).toEqual({ before: "", value: "1d 17h", after: "" });
    expect(figureText(leadFigure(claudeEnough, NOW))).toBe("to the reset 5d 19h");
    setLanguage("es");
    expect(figureText(leadFigure(claudeOut, NOW))).toBe("para 1 d 17 h");
  });

  it("other agents on the line stand on their own", () => {
    setLanguage("de");
    expect(forecastShort(claudeOut, NOW)).toBe("aufgebraucht in 1 T 17 Std.");
    expect(figureText(forecastFigure(claudeEnough, NOW))).toBe("bis zum Reset in 5 T 19 Std.");
    setLanguage("en");
    expect(figureText(forecastFigure(claudeOut, NOW))).toBe("used up in 1d 17h");
  });

  it("an agent at its limit is used up, on the line with when it is free again", () => {
    setLanguage("de");
    expect(figureText(leadFigure(codexEmpty, NOW))).toBe("aufgebraucht");
    const free = formatSoon(NOW + 23.6 * HOUR, NOW);
    expect(forecastShort(codexEmpty, NOW)).toBe(`aufgebraucht · frei ${free}`);
    expect(leadNote(codexEmpty, NOW)).toBe(`frei ${free}`);
  });

  it("keeps each language's order around the time, without stray isolates", () => {
    setLanguage("zh-Hans");
    expect(leadFigure(claudeOut, NOW)).toMatchObject({ before: "还剩", after: "" });
    expect(forecastFigure(claudeOut, NOW)).toMatchObject({ before: "", after: "后用完" });
    setLanguage("hi");
    expect(leadFigure(claudeOut, NOW)).toMatchObject({ before: "", after: "और" });
    setLanguage("ar");
    const ar = around("kpi.forecastLeadEnough", "x");
    expect(ar.before).toBe("حتى إعادة الضبط");
    expect(ar.after).toBe("");
    expect(ar.before).not.toMatch(/[\u2066-\u2069]/);
  });
});

describe("the sentence on hover is checkable (#1874)", () => {
  it("gives percent used, time since the window started, pace and time to the reset", () => {
    setLanguage("de");
    const sentence = plain(forecastSentence(claudeOut, NOW));
    expect(sentence).toContain(
      "Claude Code, Wochenlimit: 41 % in 1 T 5 Std. verbraucht (1,41 % pro Std.); bei diesem Tempo aufgebraucht in 1 T 17 Std.",
    );
    expect(sentence).toContain(
      `Reset in 5 T 19 Std. (${plain(formatSoon(NOW + 139 * HOUR, NOW))})`,
    );
    // The figures add up: the 59 % left at 1.41 % an hour last the 41.7 hours shown.
    expect(59 / (pace * HOUR)).toBeCloseTo(41.7, 1);
    setLanguage("en");
    expect(forecastSentence(claudeEnough, NOW)).toContain(
      "Claude Code, weekly limit: 21% used in 1d 5h (0.72% per hour, weighted with earlier weeks); at this pace it lasts to the reset in 5d 19h",
    );
    expect(forecastSentence(codexEmpty, NOW)).toBe(
      `Codex, weekly limit: used up, free again in 23h 36m (${formatSoon(NOW + 23.6 * HOUR, NOW)})`,
    );
    expect(usedText(undefined, NOW)).toBe("unknown");
  });

  it("keeps the budget's own texts for an agent on an API key", () => {
    setLanguage("en");
    const budget: AgentBudget = {
      agent: "gemini",
      here: true,
      machines: [],
      unreported: [],
      spent: { usd: 20, estimated: true, unpriced: [], runs: 4 },
      budgetUsd: 50,
      forecast: { kind: "enough", resetsAt: NOW + 7 * 24 * HOUR },
    };
    const gemini: ForecastAgent = {
      agent: "gemini",
      name: "Gemini CLI",
      window: "budget",
      forecast: { kind: "enough", resetsAt: NOW + 7 * 24 * HOUR },
      budget,
    };
    expect(figureText(forecastFigure(gemini, NOW))).toBe("lasts");
    // Leading, it reads on from the label: "Quota lasts to the month's end 7d".
    expect(figureText(leadFigure(gemini, NOW))).toBe("to the month’s end 7d");
    const out = { ...gemini, forecast: { kind: "out" as const, at: NOW + 50 * HOUR, resetsAt: 1 } };
    expect(figureText(leadFigure(out, NOW))).toBe("2d 2h");
    expect(forecastSentence(gemini, NOW)).toBe(
      "Gemini CLI: budget lasts (≈ $20.00 estimated of $50.00)",
    );
    expect(leadNote(gemini, NOW)).toBeNull();
    expect(leadNote(out, NOW)).toBe(`used up ${formatSoon(NOW + 50 * HOUR, NOW)}`);
  });
});

describe("a budget only worker machines spend from (#1859)", () => {
  const budget: AgentBudget = {
    agent: "claude_code",
    here: false,
    machines: ["ubu"],
    unreported: [],
    spent: { usd: 12.1, estimated: false, unpriced: [], runs: 11 },
    budgetUsd: 30,
    forecast: null,
  };

  it("names the machines in front of the short figure", () => {
    setLanguage("en");
    expect(onMachines(budget, "lasts")).toBe("ubu: lasts");
    setLanguage("zh-Hans");
    expect(onMachines(budget, "够用")).toBe("ubu：够用");
  });

  it("leaves budgets spent here and rows without a budget as they are", () => {
    setLanguage("en");
    expect(onMachines({ ...budget, here: true }, "lasts")).toBe("lasts");
    expect(onMachines(undefined, "lasts")).toBe("lasts");
  });
});
