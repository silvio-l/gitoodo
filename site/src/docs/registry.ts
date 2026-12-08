// Which pages the web docs have (#745), in reading order, and where each one comes from. The user
// pages follow the app's help topics (src/views/help/topics.ts, one page per topic at the slug of
// `TOPIC_PAGES`) plus the pages written for the web (getting started, FAQ, privacy and the guides,
// one per search intent); the developer pages are a curated list of the
// repository's Markdown documents. Every public file below docs/ is either published here or
// excluded with a reason; docs.test.ts fails on a document that is neither, so a new one needs a
// decision.

import type { Lang } from "../../../src/i18n/define";
import { docsPagePath, TOPIC_PAGES } from "../../../src/views/help/docsLink";
import type { HelpTopicId } from "../../../src/views/help/topics";
import type { DevGroup, DocsCopy } from "./copy";
import { GUIDES, type GuidePage } from "./guides";

export type UserGroup = keyof DocsCopy["groups"];

export { GUIDES } from "./guides";

/**
 * A page written for the web docs: site/docs/pages/<lang>/<name>.md, a guide below `guides/`
 * (English always exists).
 */
export type WrittenPage = "getting-started" | "faq" | "privacy" | GuidePage;

/** Path of a written page's Markdown below site/docs/pages/<lang>/, without ".md". */
export function writtenFile(name: WrittenPage): string {
  return (GUIDES as readonly string[]).includes(name) ? `guides/${name}` : name;
}

type UserSource =
  | { readonly kind: "topic"; readonly topic: HelpTopicId }
  | { readonly kind: "written"; readonly name: WrittenPage };

export interface UserPage {
  readonly slug: string;
  readonly group: UserGroup;
  readonly source: UserSource;
  /** Capture below site/shots (`<lang>-<theme>-<shot>.png`) shown under the title. */
  readonly shot?: string;
}

function topic(id: HelpTopicId, group: UserGroup, shot?: string): UserPage {
  const page = { slug: TOPIC_PAGES[id], group, source: { kind: "topic", topic: id } } as const;
  return shot === undefined ? page : { ...page, shot };
}

function written(name: WrittenPage, group: UserGroup, shot?: string): UserPage {
  const page = { slug: name, group, source: { kind: "written", name } } as const;
  return shot === undefined ? page : { ...page, shot };
}

/** User pages in reading order: the orchestrator first, the direct mode inside "Get started". */
export const USER_PAGES: readonly UserPage[] = [
  topic("intro", "start", "wide-06-workers"),
  written("getting-started", "start"),
  written("self-hosted-forges", "guides", "wide-02-dashboard"),
  written("github-issues-to-pull-requests", "guides", "wide-06-workers"),
  written("safe-auto-merge", "guides", "wide-04-answer-ready"),
  written("parallel-coding-agents", "guides", "wide-15-overview"),
  written("switch-from-another-agent-app", "guides", "wide-01-questions"),
  topic("daily", "daily"),
  topic("overview", "daily"),
  topic("waiting", "daily", "wide-01-questions"),
  topic("questions", "daily", "wide-03-question-card"),
  topic("board", "daily", "wide-02-dashboard"),
  topic("chat", "daily", "wide-05-chat"),
  topic("repos", "daily"),
  topic("labels", "orchestrator"),
  topic("merge", "orchestrator"),
  topic("releases", "orchestrator", "wide-16-release"),
  topic("services", "orchestrator"),
  topic("settings", "reference"),
  topic("status", "reference"),
  topic("troubleshooting", "reference"),
  written("faq", "reference"),
  written("privacy", "reference"),
];

export const USER_GROUPS: readonly UserGroup[] = [
  "start",
  "guides",
  "daily",
  "orchestrator",
  "reference",
];

/** Where a developer page comes from: a repository file, or generated (the CLI reference). */
type DevSource = { readonly kind: "file"; readonly path: string } | { readonly kind: "cli" };

export interface DevPage {
  readonly slug: string;
  readonly group: DevGroup;
  readonly source: DevSource;
}

function file(slug: string, group: DevGroup, path: string): DevPage {
  return { slug, group, source: { kind: "file", path } };
}

/** Developer pages in reading order (English only). */
export const DEV_PAGES: readonly DevPage[] = [
  file("architecture", "Start here", "site/docs/dev/architecture.md"),
  file("building", "Start here", "site/docs/dev/building.md"),
  file("releasing", "Start here", "docs/release.md"),
  file("question-format", "Interfaces", "docs/question-format.md"),
  { slug: "cli", group: "Interfaces", source: { kind: "cli" } },
  file("daemon", "Interfaces", "docs/daemon.md"),
  file("phone-access", "Interfaces", "docs/mobile.md"),
  file("forge-tokens", "Interfaces", "docs/token-permissions.md"),
  file("states", "Orchestrator", "docs/states.md"),
  file("all-repos", "Orchestrator", "docs/all-repos.md"),
  file("orchestrator-spec", "Orchestrator", "docs/orchestrator/spec.md"),
  file("orchestrator-setup", "Orchestrator", "docs/orchestrator/setup.md"),
  file("dispatcher", "Orchestrator", "docs/orchestrator/dispatcher.md"),
  file("queue-order", "Orchestrator", "docs/orchestrator/queue-order.md"),
  file("pr-review", "Orchestrator", "docs/orchestrator/pr-review.md"),
  file("approvals", "Orchestrator", "docs/orchestrator/approvals.md"),
  file("promises", "Orchestrator", "docs/orchestrator/promises.md"),
  file("branch-rules", "Orchestrator", "docs/orchestrator/branch-rules.md"),
  file("security", "Orchestrator", "docs/security.md"),
  file("satellites", "Orchestrator", "docs/orchestrator/satellites.md"),
  file("keychains", "Orchestrator", "docs/orchestrator/keychains.md"),
  file("local-inputs", "Orchestrator", "docs/orchestrator/inputs.md"),
  file("resolver", "Orchestrator", "docs/orchestrator/resolver.md"),
  file("triage", "Orchestrator", "docs/orchestrator/triage.md"),
  file("repo-hygiene", "Orchestrator", "docs/orchestrator/hygiene.md"),
  file("storage-cleanup", "Orchestrator", "docs/orchestrator/storage-cleanup.md"),
  file("orchestrator-chat", "Orchestrator", "docs/orchestrator/chat.md"),
  file("release-planning", "Orchestrator", "docs/orchestrator/release.md"),
  file("status-model", "App internals", "docs/status-model.md"),
  file("counters", "App internals", "docs/counters.md"),
  file("startup", "App internals", "docs/startup.md"),
  file("logging", "App internals", "docs/logging.md"),
  file("localisation", "App internals", "docs/localisation.md"),
  file("settings-backup", "App internals", "docs/settings-backup.md"),
  file("symlinks", "App internals", "docs/symlinks.md"),
  file("window-frame", "App internals", "docs/window-frame.md"),
  file("system-permissions", "App internals", "docs/permissions.md"),
  file("test-access", "App internals", "docs/test-access.md"),
  file("privacy-policy", "Privacy and data", "docs/privacy.md"),
  file("network-inventory", "Privacy and data", "docs/privacy-network-inventory.md"),
  file("chat-notification", "Privacy and data", "docs/chat-notification.md"),
  file("support", "Privacy and data", "docs/support.md"),
];

/**
 * Documents below docs/ that are part of the repository but not published on the site, by path or
 * folder prefix, with the reason. Internal planning, research and audit material is not in the
 * public repository at all; docs.test.ts tells it apart through the export's list of public paths.
 */
export const EXCLUDED_DOCS: Readonly<Record<string, string>> = {
  "docs/e2e-forge.md": "developer note in the repository: end-to-end test against a real forge",
  "docs/agents.md": "developer note in the repository: agent detection",
  "docs/agent-session.md": "developer note in the repository: agent sessions",
  "docs/ai-assist.md": "developer note in the repository: AI help for answers",
  "docs/codex-workers.md": "developer note in the repository: Codex as worker",
  "docs/files.md": "developer note in the repository: files of a repository, browsing and editing",
  "docs/memory.md": "developer note in the repository: memory store across repositories",
  "docs/metrics.md": "developer note in the repository: loop metrics",
  "docs/new-task.md": "developer note in the repository: new-task dialog, files and editor",
  "docs/prompts.md": "developer note in the repository: prompt library, import and export",
  "docs/robustness.md": "developer note in the repository: per-repo failure isolation",
  "docs/self-improvement.md":
    "developer note in the repository: research and plan for a continuous improvement loop",
  "docs/token-efficiency.md": "developer note in the repository: worker token use, measurements",
  "docs/verification.md": "developer note in the repository: lease protocol model check",
  "docs/orchestrator/automations.md": "developer note in the repository: prompt automations",
  "docs/orchestrator/readiness.md": "developer note in the repository: repo readiness checks",
  "docs/orchestrator/repo-setup.md": "developer note in the repository: repository setup",
};

/** Repository paths of every published Markdown document, for the link rewriting. */
export function publishedFiles(): Map<string, DevPage> {
  const map = new Map<string, DevPage>();
  for (const page of DEV_PAGES) {
    if (page.source.kind === "file") map.set(page.source.path, page);
  }
  return map;
}

/** Output folder of the docs below the site root. */
const DOCS_DIR = "docs/";

/** Folder (below the site root) of the docs home of a language. */
export function homePath(lang: Lang): string {
  return `${DOCS_DIR}${lang === "en" ? "" : `${lang}/`}`;
}

/** Folder of a user page in a language. */
export function userPath(lang: Lang, slug: string): string {
  return `${DOCS_DIR}${docsPagePath(lang, slug)}`;
}

/** Folder of the developer docs' start page. */
export const DEV_HOME = `${DOCS_DIR}dev/`;

/** Folder of a developer page. */
export function devPath(slug: string): string {
  return `${DEV_HOME}${slug}/`;
}

/**
 * Relative link from one folder to another path, both below the site root ("docs/de/board/" to
 * "docs/dev/cli/" gives "../../dev/cli/"). A target that is the folder itself gives "./".
 */
export function relative(from: string, to: string): string {
  const a = from.split("/").filter(Boolean);
  const b = to.split("/");
  let i = 0;
  while (i < a.length && i < b.length - 1 && a[i] === b[i]) i += 1;
  const up = "../".repeat(a.length - i);
  const rest = b.slice(i).join("/");
  return up + rest || "./";
}
