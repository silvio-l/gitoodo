import { readFileSync } from "node:fs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { LANGS, setLanguage, t } from "../../i18n";
import { CHAT_INITIAL, reduceChat, type ChatEntry } from "./chat";
import { KNOWN_TOOLS, ToolRow, toolLabel } from "./ChatTool";

/** The tools the core allows the chat (`CHAT_TOOLS` in the session). */
function coreTools(): string[] {
  const source = readFileSync(
    new URL("../../../crates/core/src/orchestrator_chat/session.rs", import.meta.url),
    "utf8",
  );
  const list = /pub const CHAT_TOOLS: \[&str; \d+\] = \[([^\]]*)\]/.exec(source)?.[1] ?? "";
  const names = [...list.matchAll(/"([a-z_]+)"/g)].map((m) => m[1] ?? "");
  // The proposal tool is named by its constant.
  return list.includes("PROPOSE_TOOL") ? [...names, "forge_propose_change"] : names;
}

/** The tool entry the reducer makes of one call and its result. */
function entry(name: string, input: unknown, result: string | null): ChatEntry {
  let state = reduceChat(CHAT_INITIAL, { type: "tool_use", id: "t1", name, input });
  if (result !== null) {
    state = reduceChat(state, { type: "tool_result", id: "t1", text: result, is_error: false });
  }
  const tool = state.entries[0];
  if (tool?.kind !== "tool") throw new Error("no tool entry");
  return tool;
}

function render(tool: ChatEntry): string {
  if (tool.kind !== "tool") throw new Error("no tool entry");
  return renderToStaticMarkup(createElement(ToolRow, { entry: tool }));
}

/** The text of the collapsed row: the summary without its markup. */
function collapsed(html: string): string {
  const summary = /<summary[^>]*>(.*)<\/summary>/s.exec(html)?.[1] ?? "";
  return summary
    .replace(/<[^>]+>/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

afterEach(() => {
  setLanguage("en");
});

describe("chat tool rows (#1302)", () => {
  it("names every tool of the core in every language", () => {
    expect([...KNOWN_TOOLS].sort()).toEqual(coreTools().sort());
    for (const language of LANGS) {
      setLanguage(language);
      const other = toolLabel("something_new");
      for (const tool of KNOWN_TOOLS) {
        expect(toolLabel(tool)).not.toBe(other);
        expect(toolLabel(tool)).not.toMatch(/[a-z]+_[a-z]+/);
      }
    }
  });

  it("says in German what the tool does, without its identifier, arguments or result", () => {
    setLanguage("de");
    const html = render(
      entry("mcp__gitoodo__ledger_list_items", { readiness: "in-progress" }, "3 items"),
    );
    expect(collapsed(html)).toBe("Liest offene Issues fertig");
    expect(collapsed(html)).not.toMatch(/ledger_list_items|readiness|in-progress|3 items/);
  });

  it("names the item a proposal is about, not its body", () => {
    setLanguage("de");
    const html = render(
      entry(
        "mcp__gitoodo__forge_propose_change",
        { change: "comment", key: "acct/o/r#12", body: "Bitte prüfen" },
        "proposed",
      ),
    );
    expect(collapsed(html)).toBe(
      `${t("dashboard.chatToolPropose")} o/r #12 ${t("dashboard.chatToolDone")}`,
    );
  });

  it("keeps the raw call behind the toggle", () => {
    setLanguage("de");
    const html = render(
      entry("mcp__gitoodo__ledger_list_items", { readiness: "in-progress" }, "3 items"),
    );
    const raw = html.slice(html.indexOf("</summary>"));
    expect(raw).toContain("<code>ledger_list_items</code>");
    expect(raw).toContain(">readiness: in-progress</code>");
    expect(raw).toContain("3 items");
  });

  it("says that an unknown tool runs, and names it only in the details", () => {
    setLanguage("de");
    const html = render(entry("Read", null, null));
    expect(collapsed(html)).toBe(
      `${t("dashboard.chatToolOther")} ${t("dashboard.chatToolRunning")}`,
    );
    expect(html).toContain("<code>Read</code>");
  });
});
