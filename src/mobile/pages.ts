// The phone app's pages and its navigation (#2060): the questions always, the others only on a
// desktop that offers them (their version from `sync` is not `null`). Pure, so the order and
// the fallback are tested without the app.

import type { TextKey } from "./texts";

export type Page = "questions" | "overview" | "releases" | "repos" | "status";

/** The versions `sync` named for the pages beyond the questions; `null` for one not offered. */
export type PageVersions = Readonly<Record<Exclude<Page, "questions">, string | null>>;

/** The navigation's order: what waits for you, the overview, then the details. */
const ORDER: readonly Page[] = ["questions", "overview", "releases", "repos", "status"];

/** The tab bar's labels: short, so five fit side by side in every language. */
export const PAGE_LABEL: Readonly<Record<Page, TextKey>> = {
  questions: "tabQuestions",
  overview: "overview",
  releases: "releases",
  repos: "tabRepositories",
  status: "status",
};

/** The pages' test ids, kept from before the overview (`mobile-nav-repositories`). */
export const PAGE_TESTID: Readonly<Record<Page, string>> = {
  questions: "questions",
  overview: "overview",
  releases: "releases",
  repos: "repositories",
  status: "status",
};

/** Whether the desktop offers `page`. */
export function pageOffered(page: Page, versions: PageVersions): boolean {
  return page === "questions" || versions[page] !== null;
}

/** The pages the navigation lists, in its order. */
export function navPages(versions: PageVersions): readonly Page[] {
  return ORDER.filter((page) => pageOffered(page, versions));
}
