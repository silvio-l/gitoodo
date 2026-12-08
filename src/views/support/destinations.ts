// Default support destinations: the one source for the app (links.ts, where a distributor can
// override each at build time), the landing page (site/src/render.ts) and the files GitHub reads
// (.github/FUNDING.yml, README), which tests/support-links.test.ts checks against this list.

export const SUPPORT_DESTINATIONS = {
  paypal: "https://www.paypal.com/donate/?hosted_button_id=GY8ZQQGJB9XPY",
  kofi: "https://ko-fi.com/silviol",
  github: "https://github.com/sponsors/silvio-l",
  bmac: "https://buymeacoffee.com/silvio.lindstedt",
} as const;
