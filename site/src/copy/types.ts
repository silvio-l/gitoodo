// Shape of one language of the landing page copy. Every language file must fill every key, so a
// missing translation is a compile error. Product strings that also exist in the app (card
// buttons, "Recommended", "Send" …) are not here: the renderer takes them from src/i18n.
//
// Every claim is true for the shipped app (site/TASTE.md); nothing is announced ahead of the code.

import type { StatusTexts } from "../contact";

interface Titled {
  readonly title: string;
  readonly text: string;
}

interface Faq {
  readonly q: string;
  readonly a: string;
}

/** Tabs of the product showcase under the hero; "orchestrate" plays the product video. */
export type ShowcaseId =
  "orchestrate" | "overview" | "chat" | "board" | "release" | "questions" | "steer";

/** Cards of the bento grid; the renderer puts a capture on top where one exists. */
export type MoreId =
  | "agents"
  | "forward"
  | "merge"
  | "setup"
  | "accounts"
  | "memory"
  | "intake"
  | "hosts"
  | "automations"
  | "reviews"
  | "phone"
  | "halt";

interface MoreItem {
  readonly id: MoreId;
  readonly title: string;
  readonly text: string;
  /** Alt text of the capture; cards without a capture leave it out. */
  readonly alt?: string;
}

/** One row of the comparison; an empty cell means "no". */
interface VersusRow {
  readonly label: string;
  readonly self: string;
  readonly tracker: string;
}

export interface SiteCopy {
  readonly meta: { readonly title: string; readonly description: string };
  readonly nav: {
    readonly label: string;
    readonly skip: string;
    readonly menu: string;
    readonly how: string;
    readonly features: string;
    readonly faq: string;
    /** Header button that jumps to the download section. */
    readonly download: string;
    /** Theme switch: the three choices and its name ("{current}", "{next}" filled in). */
    readonly theme: {
      readonly system: string;
      readonly light: string;
      readonly dark: string;
      readonly switch: string;
    };
  };
  /**
   * Download-first call to action: the installer for the visitor's system from site/releases.json,
   * a quiet link to every download and the source, and the one-line install for the terminal.
   */
  readonly cta: {
    readonly mac: string;
    readonly windows: string;
    /** Quiet link to the release page with every installer. */
    readonly other: string;
    /** Quiet text link to the repository. */
    readonly github: string;
    /** Price, licence and systems; one calm line under the buttons. */
    readonly note: string;
    /** Under each download button: `{version}` and `{size}` of its installer. */
    readonly meta: string;
    /**
     * Under the Windows download while its installer is unsigned: SmartScreen warns, and how to go
     * on (the button names of the Windows dialog in the page language).
     */
    readonly unsigned: string;
    /**
     * Under the Windows download when it is the MSIX: Settings → Apps removes only the app, a
     * background service, settings and tokens stay (#1351); the uninstall line removes them.
     */
    readonly windowsRemove: string;
    readonly share: string;
    readonly shareSubject: string;
    readonly shareText: string;
    /** The one-line install for the terminal (scripts/install.sh, scripts/install.ps1). */
    readonly install: {
      readonly title: string;
      /** Name of the system switch above the command. */
      readonly tabs: string;
      readonly mac: string;
      readonly windows: string;
      readonly copy: string;
      /** Announced and shown after a successful copy. */
      readonly copied: string;
      readonly copyFailed: string;
      /** Link to the install section of the docs. */
      readonly what: string;
      /** What the script verifies, one short sentence. */
      readonly checks: string;
      /**
       * The Windows tab while the installer is unsigned (install.ps1 refuses it): the command
       * follows with the signed installer, until then the setup download.
       */
      readonly windowsUnsigned: string;
    };
  };
  readonly hero: {
    readonly eyebrow: string;
    readonly headline: string;
    readonly sub: string;
    readonly worksWithLabel: string;
    /** Qualifier after "GitLab" in the works-with strip. */
    readonly videoLabel: string;
    readonly videoPlay: string;
    readonly videoPause: string;
  };
  readonly showcase: {
    readonly label: string;
    readonly tabs: readonly {
      readonly id: ShowcaseId;
      readonly tab: string;
      readonly alt: string;
      readonly caption: string;
    }[];
  };
  readonly stage: {
    readonly label: string;
    readonly release: string;
    readonly steps: readonly [Titled, Titled, Titled, Titled, Titled, Titled];
  };
  readonly features: {
    readonly title: string;
    readonly intro: string;
  };
  readonly idea: {
    readonly title: string;
    readonly text: string;
    readonly commands: string;
    readonly plan: string;
    readonly shotAlt: string;
  };
  readonly forge: {
    readonly title: string;
    readonly text: string;
    /** Release planning: the next release goes first, completing it tags and drafts the release. */
    readonly releases: string;
    readonly labels: string;
    readonly shotAlt: string;
  };
  readonly flow: {
    readonly title: string;
    readonly text: string;
    readonly steps: readonly [string, string, string, string, string];
    readonly shotAlt: string;
  };
  readonly questions: {
    readonly title: string;
    readonly text: string;
    readonly details: string;
    readonly shotAlt: string;
  };
  /** Steering, shown in the workers row under the flow steps. */
  readonly steer: {
    readonly text: string;
    readonly usage: string;
    readonly terminal: string;
  };
  readonly more: {
    readonly title: string;
    readonly intro: string;
    readonly items: readonly MoreItem[];
  };
  readonly versus: {
    readonly title: string;
    readonly intro: string;
    /** Header of the first column. */
    readonly feature: string;
    readonly self: string;
    readonly tracker: string;
    /** Screen-reader text of the check and the dash. */
    readonly yes: string;
    readonly no: string;
    readonly rows: readonly VersusRow[];
  };
  /** Link text to the app's privacy document (footer and the website's privacy page). */
  readonly privacy: { readonly appLink: string };
  /** The contact launcher, its greeting and the panel (site/src/contact.ts). */
  readonly contact: {
    /** Accessible name of the round launcher. */
    readonly launcher: string;
    readonly greetingTitle: string;
    readonly greetingText: string;
    /** Who writes the greeting (the two people of the GbR). */
    readonly greetingFrom: string;
    readonly greetingDismiss: string;
    readonly title: string;
    readonly intro: string;
    readonly close: string;
    readonly category: string;
    readonly categories: {
      readonly problem: string;
      readonly idea: string;
      readonly other: string;
    };
    readonly message: string;
    readonly messageHint: string;
    readonly email: string;
    readonly emailHint: string;
    /** Sentence before the privacy link under the form. */
    readonly privacy: string;
    readonly privacyLink: string;
    readonly send: string;
    readonly again: string;
    /** Shown without JavaScript, before the mail address. */
    readonly noScript: string;
    /** Lead-in of the mail address when the relay cannot be reached. */
    readonly mailFallback: string;
    readonly status: StatusTexts;
  };
  /** The website's privacy page (privacy/index.html in every language). */
  readonly legal: {
    readonly title: string;
    readonly description: string;
    readonly back: string;
    readonly intro: string;
    readonly controllerTitle: string;
    readonly controllerText: string;
    readonly hostingTitle: string;
    readonly hostingText: string;
    readonly releasesTitle: string;
    readonly releasesText: string;
    readonly analyticsTitle: string;
    /** What is measured, including the events and Core Web Vitals. */
    readonly analyticsWhat: string;
    /** Where: the self-hosted server in Germany, no third parties. */
    readonly analyticsWhere: string;
    /** No cookies, no consent needed, legal basis. */
    readonly analyticsCookies: string;
    readonly analyticsRetention: string;
    /** Lead-in of the opt-out field (right to object). */
    readonly analyticsOptOut: string;
    /** Shown when the opt-out field cannot load (script blocked). */
    readonly analyticsOptOutFallback: string;
    readonly storageTitle: string;
    readonly storageText: string;
    /** The contact form: what it sends, the path relay → mail, the relay's log. */
    readonly contactTitle: string;
    readonly contactText: string;
    readonly contactPath: string;
    readonly appTitle: string;
    readonly appText: string;
    /**
     * The native phone app (`de.gitoodo.app.mobile`, docs/privacy.md "Phone app"); the section's
     * anchor `#phone-app` is the privacy URL the app stores link to. One string per paragraph.
     */
    readonly phoneTitle: string;
    readonly phoneText: readonly string[];
    readonly rightsTitle: string;
    readonly rightsText: string;
    readonly imprint: string;
    readonly updated: string;
  };
  readonly faq: {
    readonly title: string;
    readonly items: readonly Faq[];
  };
  readonly final: {
    readonly title: string;
    readonly sub: string;
    /** Caption of the build commands. */
    /** Above the installers' sizes and checksums; `{version}` is replaced. */
    readonly version: string;
    /** Summary of the developers' fallback: building from source. */
    readonly installLabel: string;
    /** Prerequisites and where the build lands; backticks mark code. */
    readonly installNote: string;
    readonly installLink: string;
  };
  /**
   * The pre-launch build (`--prelaunch`, docs/release.md "Pre-launch site"): no release and no
   * public source yet, so the download section says so and offers the contact form instead.
   */
  readonly soon: {
    /** Header button and footer link to the download section, instead of `nav.download`. */
    readonly nav: string;
    /** Small label above the download section's title. */
    readonly badge: string;
    readonly title: string;
    /** Not released yet, what comes with the release, how to hear about it. */
    readonly text: string;
    /** Button that opens the contact form with `message` filled in. */
    readonly notify: string;
    /** Prefilled message of the contact form (and the mail fallback's subject). */
    readonly message: string;
    /** Calm line under the hero's button, instead of `cta.note`. */
    readonly note: string;
  };
  /**
   * One-time hint on the English root page for a visitor whose browser prefers this language
   * (never a redirect): the sentence and the close button's name, in this language; the link
   * reads the language's endonym.
   */
  readonly languageHint: { readonly text: string; readonly dismiss: string };
  readonly footer: {
    /** One line under the lockup. */
    readonly tagline: string;
    readonly product: string;
    /** Column title of the documentation links. */
    readonly docs: string;
    readonly community: string;
    readonly legal: string;
    readonly changelog: string;
    readonly issues: string;
    /** GitHub Discussions, shown only if site/community.json lists them. */
    readonly discussions: string;
    /** Link to the documentation below docs/. */
    readonly guide: string;
    readonly spec: string;
    readonly skill: string;
    readonly imprint: string;
    readonly privacy: string;
    readonly contact: string;
    readonly license: string;
    /**
     * Trademark note of the forge marks in the system graphic, with the Forgejo logo's credit;
     * `{license}` becomes the link to CC BY-SA 4.0.
     */
    readonly trademarks: string;
    readonly language: string;
    /** Short label of the support link in the community column (the app's entry is longer). */
    readonly support: string;
  };
}
