// "Zusammenfassung kopieren" of the release plan (#712): the plan as Markdown for a chat, a PR or
// release notes. Pure, so the exact text is pinned by a snapshot test. Only what the plan shows
// publicly leaves the app: repository name, progress, items with their state and the cleaned
// issue URL. No account, no token host, no worker name; the Gitoodo link only when asked for.

import { shareableUrl } from "../../core/share";
import type { ReleaseItemState } from "../../core/types";
import type { ReleaseRepoView } from "./release";

/** The texts of the summary in the UI language. */
export interface ReleaseSummaryTexts {
  readonly title: string;
  readonly state: Readonly<Record<ReleaseItemState, string>>;
  readonly progress: (done: number, total: number) => string;
  /** Text of the optional Gitoodo link. */
  readonly via: string;
}

/** One line of text: no line breaks, no Markdown that could turn into a link or a heading. */
function inline(text: string): string {
  return text
    .replace(/\s+/g, " ")
    .trim()
    .replace(/([\\`*_[\]<>|])/g, "\\$1");
}

/** Whether the summary has anything to copy. */
export function hasReleaseSummary(repos: readonly ReleaseRepoView[]): boolean {
  return repos.some((repo) => repo.items.length > 0);
}

/**
 * The plan as Markdown: a heading, then per repository with release work its progress and its
 * items in the plan's order, finished ones checked. `link` is the Gitoodo project link to append,
 * `null` for none (the default).
 */
export function formatReleaseSummary(
  repos: readonly ReleaseRepoView[],
  texts: ReleaseSummaryTexts,
  link: string | null,
): string {
  const lines: string[] = [`## ${inline(texts.title)}`];
  for (const repo of repos) {
    if (repo.items.length === 0) continue;
    const { done, total, percent } = repo.progress;
    lines.push(
      "",
      `### ${inline(repo.fullName)}`,
      "",
      `${inline(texts.progress(done, total))} (${String(percent)} %)`,
      "",
    );
    for (const item of repo.items) {
      const finished = item.state === "merged" || item.state === "closed";
      const url = shareableUrl(item.html_url);
      const parts = [
        `- [${finished ? "x" : " "}] #${String(item.number)} ${inline(item.title)}`,
        inline(texts.state[item.state]),
      ];
      if (url !== null) parts.push(url);
      lines.push(parts.join(" · "));
    }
  }
  const project = link === null ? null : shareableUrl(link);
  if (project !== null) lines.push("", `${inline(texts.via)}: ${project}`);
  return `${lines.join("\n")}\n`;
}
