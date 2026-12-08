// The house rules of a repository in the browser demo (#2137): the demo repositories keep none
// on their default branch, so the settings show Gitoodo's suggestion from the reported checks.
// The preview reads the text the way `crates/core/src/pr_care.rs` does, for the headings
// Gitoodo writes; a proposal answers like the pull request the app would open.

import type { HouseRules, HouseRulesView } from "../../core/api";
import type { CommandArgs } from "../platform";

const CHECKS = [
  "ci / lint (pull_request)",
  "ci / test (pull_request)",
  "e2e / browser (pull_request)",
];

function suggestion(): string {
  return [
    "# PR care",
    "",
    "House rules Gitoodo follows when it looks after pull requests. Read from the default branch only.",
    "",
    "## Checks that count",
    ...CHECKS.map((c) => `- ${c}`),
    "",
    "## Flaky checks",
    "- e2e / browser (pull_request)",
    "",
    "## Generated files",
    "- `package-lock.json`: `npm install`",
    "",
    "## Human review comments",
    "handle",
    "",
    "## Base branch updates",
    "on conflict",
    "",
    "## Notes",
    "",
  ].join("\n");
}

type Section = "counted" | "flaky" | "generated" | "comments" | "base" | "notes" | null;

function sectionOf(heading: string): Section {
  const h = heading.toLowerCase();
  if (h.includes("flaky") || h.includes("wackel")) return "flaky";
  if (h.includes("that count") || h.includes("counted") || h.includes("zählen")) return "counted";
  if (h.includes("generated") || h.includes("generiert")) return "generated";
  if (h.includes("comment") || h.includes("kommentar")) return "comments";
  if (h.includes("base branch") || h.includes("basis-branch")) return "base";
  if (h.includes("note") || h.includes("hinweis")) return "notes";
  return null;
}

const unquote = (text: string) =>
  text
    .trim()
    .replace(/^`(.*)`$/u, "$1")
    .trim();

/** The demo's reading of `text`; see `pr_care::parse`. */
export function demoParseHouseRules(text: string): HouseRules {
  const counted: string[] = [];
  const flaky: string[] = [];
  const generated: { path: string; command: string }[] = [];
  const problems: string[] = [];
  const notes: string[] = [];
  let comments: HouseRules["comments"] = "handle";
  let base: HouseRules["base_update"] = "on_conflict";
  let section: Section = null;
  for (const line of text.split("\n")) {
    const trimmed = line.trim();
    if (trimmed.startsWith("#")) {
      const heading = trimmed.replace(/^#+/u, "").trim();
      section = sectionOf(heading);
      if (section === null && heading.toLowerCase() !== "pr care") notes.push(line);
      continue;
    }
    const item = trimmed.replace(/^[-*+] /u, "").trim();
    if (section === null || section === "notes") {
      if (notes.length > 0 || item !== "") notes.push(line);
      continue;
    }
    if (item === "" || item.startsWith("<!--")) continue;
    const value = unquote(item).toLowerCase();
    if (section === "counted") counted.push(unquote(item));
    else if (section === "flaky") flaky.push(unquote(item));
    else if (section === "generated") {
      const [path = "", command = ""] = item.split(/`?: `?|\s->\s|\s→\s/u);
      generated.push({
        path: unquote(path.replace(/^`/u, "")),
        command: unquote(command.replace(/`$/u, "")),
      });
    } else if (section === "comments") {
      if (value.includes("author") || value.includes("überlass")) comments = "leave_to_author";
      else if (value.startsWith("handle") || value.startsWith("bearbeiten")) comments = "handle";
      else problems.push(item);
    } else if (value.startsWith("always") || value.startsWith("immer")) base = "always";
    else if (value.startsWith("never") || value.startsWith("nie")) base = "never";
    else if (value.includes("conflict") || value.includes("konflikt")) base = "on_conflict";
    else problems.push(item);
  }
  return {
    counted,
    flaky,
    generated,
    comments,
    base_update: base,
    notes: notes.join("\n").trim(),
    problems,
  };
}

export const houseRulesHandlers: Readonly<Record<string, (args: CommandArgs) => unknown>> = {
  house_rules: (): HouseRulesView => {
    const text = suggestion();
    return {
      branch: "main",
      found: null,
      rules: demoParseHouseRules(text),
      checks: CHECKS,
      suggestion: text,
    };
  },
  house_rules_preview: (args: CommandArgs): HouseRules =>
    demoParseHouseRules(typeof args["text"] === "string" ? args["text"] : ""),
  propose_house_rules: (args: CommandArgs) => {
    const repo = typeof args["repo"] === "string" ? args["repo"] : "demo/repo";
    return {
      number: 42,
      url: `https://forge.demo.test/${repo}/pulls/42`,
      branch: "gitoodo/pr-care-1",
    };
  },
};
