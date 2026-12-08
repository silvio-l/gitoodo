// The one build configuration for public destinations (#203). A distributor sets or clears each
// value at build time (`VITE_*`); an empty value means "not configured" and the entry that needs
// it is hidden. Only verified destinations get a default here.

import { SITE_URL } from "../question/specUrl";

function env(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value.trim() : fallback;
}

/** Project page; used by the support page, the privacy link and "recommend". */
export const projectUrl = env(
  import.meta.env["VITE_PROJECT_URL"],
  "https://github.com/silvio-l/gitoodo",
);

/** Public website (About page); distributors may point it at their own page. */
export const websiteUrl = env(import.meta.env["VITE_WEBSITE_URL"], SITE_URL);

/**
 * Mail relay that delivers feedback (#206); empty hides "Send feedback". The relay holds the
 * mailbox and every secret, the app only knows this public URL. Distributors set their own or
 * clear it.
 */
export const feedbackRelayUrl = env(
  import.meta.env["VITE_FEEDBACK_RELAY_URL"],
  "https://relay.silvio-und-maik.de",
);

/**
 * Public sender id the relay maps to the team's mailbox (not a secret). Release builds send as
 * `gitoodo` (subject `[Gitoodo]`); dev servers and test-access builds as `gitoodo-test`
 * (`[TEST][Gitoodo]`), so test sends are recognisable in the mailbox. The website's own
 * `gitoodo-web*` senders are never used by the app (the Rust side refuses them too).
 */
export function defaultFeedbackSender(dev: boolean, testAccess: boolean): string {
  return dev || testAccess ? "gitoodo-test" : "gitoodo";
}

export const feedbackSender = env(
  import.meta.env["VITE_FEEDBACK_SENDER"],
  defaultFeedbackSender(import.meta.env.DEV, import.meta.env["VITE_TEST_ACCESS"] === "1"),
);

/** Help menu destinations and flags. */
export interface HelpConfig {
  /** The repo is published (licence and verified public repo); off until then. */
  readonly publicRepo: boolean;
  readonly projectUrl: string;
  readonly docsUrl: string;
  readonly changelogUrl: string;
}

export const helpConfig: HelpConfig = {
  publicRepo: env(import.meta.env["VITE_REPO_PUBLIC"]) === "1",
  projectUrl,
  docsUrl: env(import.meta.env["VITE_DOCS_URL"], `${SITE_URL}docs/`),
  changelogUrl: env(import.meta.env["VITE_CHANGELOG_URL"]),
};
