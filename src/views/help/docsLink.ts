// Where each help topic lives in the web documentation (#745). The site build renders one page per
// topic at these slugs (site/src/docs), and the help center's "Ausführliche Doku" link opens the same
// address in the browser through the app's opener; the frontend itself makes no network call.
// site/src/docs/docs.test.ts fails when a topic or one of its sections has no page or anchor.

import type { Lang } from "../../i18n/define";
import type { HelpTopicId } from "./topics";

/** Page slug of each help topic below the docs root. */
export const TOPIC_PAGES: Readonly<Record<HelpTopicId, string>> = {
  intro: "introduction",
  daily: "daily-use",
  overview: "overview",
  waiting: "needs-you",
  questions: "questions",
  board: "board",
  chat: "chat",
  repos: "repositories",
  status: "status",
  labels: "labels",
  services: "services",
  merge: "merge-and-release",
  releases: "releases",
  settings: "settings",
  troubleshooting: "troubleshooting",
};

/** Path of a user docs page below the docs root; English pages sit at the root, like the site. */
export function docsPagePath(lang: Lang, slug: string): string {
  return `${lang === "en" ? "" : `${lang}/`}${slug}/`;
}

/**
 * Address of the docs page for a help target in the app language, with the section as anchor
 * (the page gives each topic section its help id). Empty when the build has no docs address.
 */
export function docsUrl(
  base: string,
  lang: Lang,
  target: { readonly topic: HelpTopicId; readonly section?: string | undefined },
): string {
  if (base === "") return "";
  const root = base.endsWith("/") ? base : `${base}/`;
  const anchor = target.section === undefined ? "" : `#${target.section}`;
  return `${root}${docsPagePath(lang, TOPIC_PAGES[target.topic])}${anchor}`;
}
