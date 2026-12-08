// "Hilfe & Feedback" (#203): which entries the menu shows for this build. Pure, so the rules per
// build kind, public-repo flag and configured URLs are tested without the UI.

import type { HelpConfig } from "../../core/buildConfig";
import type { NativeHelpMenu } from "../../core/types";
import type { MessageKey } from "../../i18n";

/** Fixed contact links (issue #203); everything else comes from the build configuration. */
export const CONTACT = {
  github: "https://github.com/silvio-l",
  x: "https://x.com/silviolindstedt",
} as const;

/** Slices that exist in this version; an entry appears only once its slice is built (#203). */
export interface Slices {
  /** Keyboard shortcut overview. */
  readonly shortcuts: boolean;
  /** Feedback dialog, delivered through the relay (#206, docs/privacy.md). */
  readonly feedback: boolean;
  /** Update check of direct builds (#209); runs on the About page. */
  readonly updates: boolean;
}

export const SLICES: Slices = { shortcuts: true, feedback: true, updates: true };

type HelpAction =
  "center" | "shortcuts" | "feedback" | "onboarding" | "tour" | "updates" | "about" | "restart";

type HelpLink = "docs" | "changelog" | "contactGithub" | "contactX" | "repo" | "reportBug";

export type HelpEntry =
  | { readonly kind: "action"; readonly id: HelpAction }
  | { readonly kind: "link"; readonly id: HelpLink; readonly url: string };

type HelpGroupId = "start" | "learn" | "contact" | "update" | "app";

export interface HelpGroup {
  readonly id: HelpGroupId;
  readonly entries: readonly HelpEntry[];
}

export interface HelpInput {
  /** Sandboxed store build (Mac App Store, Microsoft Store): never an own update check. */
  readonly store: boolean;
  readonly config: HelpConfig;
  readonly slices: Slices;
}

function link(id: HelpLink, url: string): HelpEntry[] {
  return url === "" ? [] : [{ kind: "link", id, url }];
}

function action(id: HelpAction, shown: boolean): HelpEntry[] {
  return shown ? [{ kind: "action", id }] : [];
}

/** Bug report draft on the public repo; empty when there is no project page. */
function bugUrl(projectUrl: string): string {
  return projectUrl === "" ? "" : `${projectUrl.replace(/\/+$/, "")}/issues/new`;
}

/** Groups in menu order; empty groups are left out, so no double separators appear. */
export function helpMenu({ store, config, slices }: HelpInput): HelpGroup[] {
  const repo = config.publicRepo ? config.projectUrl : "";
  const groups: HelpGroup[] = [
    { id: "start", entries: [...action("center", true), ...action("shortcuts", slices.shortcuts)] },
    {
      id: "learn",
      entries: [
        ...action("feedback", slices.feedback),
        ...action("onboarding", true),
        ...action("tour", true),
        ...link("docs", config.docsUrl),
        ...link("changelog", config.changelogUrl),
      ],
    },
    {
      id: "contact",
      entries: [
        ...link("contactGithub", CONTACT.github),
        ...link("contactX", CONTACT.x),
        ...link("repo", repo),
        ...link("reportBug", bugUrl(repo)),
      ],
    },
    {
      id: "update",
      entries: [...action("updates", slices.updates && !store)],
    },
    // "Über Gitoodo": also here, where Windows has no app menu to carry it.
    { id: "app", entries: [...action("about", true), ...action("restart", true)] },
  ];
  return groups.filter((group) => group.entries.length > 0);
}

/** Label of every entry; one table for the "?" menu, the native Help menu and the settings (#212). */
export const HELP_LABELS = {
  center: "guide.title",
  shortcuts: "help.shortcuts",
  feedback: "help.feedback",
  onboarding: "help.onboarding",
  tour: "guide.tourStart",
  updates: "help.updates",
  about: "about.title",
  restart: "help.restart",
  docs: "help.docs",
  changelog: "help.changelog",
  contactGithub: "help.contactGithub",
  contactX: "help.contactX",
  repo: "help.repo",
  reportBug: "help.reportBug",
} as const satisfies Readonly<Record<HelpEntry["id"], MessageKey>>;

/** Marker of entries that open in the browser, where no icon can show it (native menu, #202). */
export const EXTERNAL_MARK = " ↗";

/** The menu groups as the native Help menu draws them; links carry the external marker. */
export function nativeHelpMenu(
  title: string,
  groups: readonly HelpGroup[],
  label: (id: HelpEntry["id"]) => string,
): NativeHelpMenu {
  return {
    title,
    groups: groups.map((group) =>
      group.entries.map((entry) => ({
        id: entry.id,
        label: entry.kind === "link" ? `${label(entry.id)}${EXTERNAL_MARK}` : label(entry.id),
      })),
    ),
  };
}

/** The entry a native menu click names; `undefined` for an id the menu no longer shows. */
export function entryById(groups: readonly HelpGroup[], id: string): HelpEntry | undefined {
  return groups.flatMap((group) => group.entries).find((entry) => entry.id === id);
}

/** Next focused index for an arrow, Home or End key; wraps around; `null` for other keys. */
export function moveFocus(key: string, index: number, count: number): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return (index + 1) % count;
    case "ArrowUp":
      return (index - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}
