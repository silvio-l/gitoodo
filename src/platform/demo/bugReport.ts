// The browser demo's stand-ins for the bug report commands (#1852): the issue body in English
// (the core writes it in the forge language) and "Sort with AI" as plain pattern matching, since
// the demo has no AI. Like the core, the sorting takes only what the text says.

import type { BugReport, SortedBugReport } from "../../core/api";

const SEVERITY: Readonly<Record<string, string>> = {
  crash: "crash or data loss",
  broken: "does not work, no workaround",
  annoying: "works with a workaround",
  cosmetic: "cosmetic",
};

/** The body the core would write in English, empty sections left out. */
/** The one e-mail address in a reporter field, as the core's `address_in` finds it. */
function mailAddress(reporter: string): string | null {
  const found = reporter
    .split(/\s+/)
    .map((w) => w.replace(/^[<(["']+|[>)\]"',;:.]+$/g, "").replace(/^mailto:/i, ""))
    .filter((w) => /^[^\s@]+@[^\s@]+\.[a-z]{2,}$/i.test(w));
  return found.length === 1 ? (found[0] ?? null) : null;
}

export function demoBugBody(bug: BugReport): string {
  const env = [
    ["Frequency", bug.frequency ?? ""],
    ["Severity", bug.severity === null ? "" : (SEVERITY[bug.severity] ?? "")],
  ]
    .filter(([, v]) => (v ?? "").trim() !== "")
    .map(([k, v]) => `- ${k ?? ""}: ${v ?? ""}`)
    .join("\n");
  const external = bug.external;
  const source =
    external === null
      ? ""
      : [
          external.reporter.trim() === ""
            ? "Reported externally."
            : `Reported externally by ${external.reporter.trim().replace(/^@/, "")}.`,
          /^https?:\/\/\S+$/.test(external.url.trim()) ? `Extern: ${external.url.trim()}` : "",
          mailAddress(external.reporter) === null
            ? ""
            : `Extern: mailto:${mailAddress(external.reporter) ?? ""}`,
        ]
          .filter((l) => l !== "")
          .join("\n");
  return [
    ["What happened", bug.happened],
    ["Environment", env],
    ["Logs", bug.logs.trim() === "" ? "" : "```text\n" + bug.logs.trim() + "\n```"],
    ["Source", source],
    ["Original report", bug.original],
  ]
    .filter(([, text]) => (text ?? "").trim() !== "")
    .map(([heading, text]) => `## ${heading ?? ""}\n\n${(text ?? "").trim()}`)
    .join("\n\n");
}

const LOG_LINE = /\[(?:INFO|WARN|WARNING|ERROR|DEBUG)\]|^\d{4}-\d{2}-\d{2}T\d{2}:/;

/** The demo's "Sort with AI": log lines are logs, the rest (steps included) what happened. */
export function demoSortBugReport(text: string): SortedBugReport {
  const lines = text.split("\n");
  const logs = lines.filter((l) => LOG_LINE.test(l)).map((l) => l.trim());
  const prose = lines
    .filter((l) => !LOG_LINE.test(l) && l.trim() !== "")
    .map((l) => l.trim())
    .filter((l) => !l.includes("created an issue") && !/^\(.+#\d+\)$/.test(l));
  const notice = /(\S+)\s+created an issue\s*\(([\w.-]+)\/([\w.-]+)#(\d+)\)/.exec(
    text.replace(/\s+/g, " "),
  );
  const link = /https?:\/\/\S+/.exec(text)?.[0] ?? "";
  return {
    happened: prose.join("\n"),
    frequency: /every time|always|immer|jedes Mal/i.test(text) ? "always" : null,
    severity: /crash|data loss|Absturz|Datenverlust/i.test(text) ? "crash" : null,
    reporter: notice?.[1] ?? "",
    url:
      link !== ""
        ? link
        : notice === null
          ? ""
          : `https://github.com/${notice[2] ?? ""}/${notice[3] ?? ""}/issues/${notice[4] ?? ""}`,
    logs: logs.join("\n"),
  };
}
