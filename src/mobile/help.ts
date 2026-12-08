// The phone app's help (#2116): what the app does and does not, the terms, the gestures, pairing
// and notifications, in the phone's language. Texts live in src/i18n/mobileHelp.ts; a label of
// the app inside a text is a `{name}` placeholder filled from the app's own key, so a renamed
// label never goes stale here, and what the desktop's guide already says the same way comes from
// there (src/i18n/guide.ts). Pure, so the sections are tested without the UI (help.test.ts).

import type { Lang } from "../i18n/define";
import { guide, guideAr, guideEs, guideHi, guideZhHans } from "../i18n/guide";
import {
  mobileHelp,
  mobileHelpAr,
  mobileHelpEs,
  mobileHelpHi,
  mobileHelpZhHans,
} from "../i18n/mobileHelp";
import { lang, m, type TextKey } from "./texts";

type HelpTexts = (typeof mobileHelp)["en"];
export type HelpKey = keyof HelpTexts;

const TABLES: Readonly<Record<Lang, HelpTexts>> = {
  de: mobileHelp.de,
  en: mobileHelp.en,
  "zh-Hans": mobileHelpZhHans,
  hi: mobileHelpHi,
  es: mobileHelpEs,
  ar: mobileHelpAr,
};

type GuideKey = "introLead" | "introLedger";

const GUIDE: Readonly<Record<Lang, Readonly<Record<GuideKey, string>>>> = {
  de: guide.de,
  en: guide.en,
  "zh-Hans": guideZhHans,
  hi: guideHi,
  es: guideEs,
  ar: guideAr,
};

/** How each language quotes a label of the app inside running text. */
const QUOTES: Readonly<Record<Lang, readonly [string, string]>> = {
  de: ["„", "“"],
  en: ["“", "”"],
  "zh-Hans": ["“", "”"],
  hi: ["“", "”"],
  es: ["«", "»"],
  ar: ["«", "»"],
};

/**
 * `key` in the phone's language; `{name}` filled with the app's label `ui[name]` (quoted, as the
 * label stands on the screen) or with `vars`.
 */
export function h(
  key: HelpKey,
  ui: Readonly<Record<string, TextKey>> = {},
  vars: Readonly<Record<string, string | number>> = {},
): string {
  return TABLES[lang][key].replace(/\{(\w+)\}/g, (whole, name: string) => {
    const label = ui[name];
    if (label !== undefined) return `${QUOTES[lang][0]}${m(label)}${QUOTES[lang][1]}`;
    const value = vars[name];
    return value === undefined ? whole : String(value);
  });
}

/** One entry of the help: a paragraph, or a term with what it means. */
type HelpLine =
  | { readonly kind: "p"; readonly text: string }
  | { readonly kind: "term"; readonly term: string; readonly text: string };

export interface HelpSection {
  readonly id: "what" | "terms" | "gestures" | "pair" | "notify" | "feedback";
  readonly title: string;
  readonly lines: readonly HelpLine[];
}

/**
 * Where the help shows: the app or the page, iOS (suspended in the background) or not, and
 * whether the paired desktop takes feedback (its `feedback` capability).
 */
export interface HelpEnv {
  readonly app: boolean;
  readonly apple: boolean;
  readonly feedback: boolean;
}

const p = (text: string): HelpLine => ({ kind: "p", text });
const term = (label: string, text: string): HelpLine => ({ kind: "term", term: label, text });

export function helpSections(env: HelpEnv): readonly HelpSection[] {
  const sections: HelpSection[] = [
    {
      id: "what",
      title: h("whatTitle"),
      lines: [
        p(GUIDE[lang].introLead),
        p(GUIDE[lang].introLedger),
        p(h("can")),
        p(h("cannot")),
        p(h("network")),
      ],
    },
    {
      id: "terms",
      title: h("termsTitle"),
      lines: [
        term(h("termQuestion"), h("termQuestionText")),
        term(h("termTask"), h("termTaskText", { done: "taskDone", handBack: "taskHandBack" })),
        term(h("termApproval"), h("termApprovalText")),
        term(m("later"), h("termLaterText")),
        term(h("termAutopilot"), h("termAutopilotText", { repositories: "repositories" })),
      ],
    },
    {
      id: "gestures",
      title: h("gesturesTitle"),
      lines: [p(h("gestureTap")), p(h("gesturePull")), p(h("gestureBack")), p(h("gestureMenu"))],
    },
    {
      id: "pair",
      title: h("pairTitle"),
      lines: [
        // The same steps the pairing screen shows.
        p(m(env.app ? "scanSteps" : "unpairedSteps")),
        p(h("pairOnce")),
        p(h("unpairText", { unpair: "unpair", remove: "remove" })),
      ],
    },
    {
      id: "notify",
      title: h("notifyTitle"),
      lines: env.app
        ? [
            p(h("notifyApp", { row: "notifyRow", on: "notifyOn" })),
            // What the notification card on the list says.
            p(m(env.apple ? "notifyHintApple" : "notifyHint")),
            p(h("notifyDeniedText", { open: "openSettings" })),
          ]
        : [p(h("notifyWeb"))],
    },
  ];
  if (env.feedback) {
    sections.push({
      id: "feedback",
      title: h("feedbackTitle"),
      lines: [p(h("feedbackText", { feedback: "feedback" }))],
    });
  }
  return sections;
}
