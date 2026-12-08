// The support destinations the app opens. The defaults live in ./destinations (shared with the
// landing page and GitHub's FUNDING.yml); a distributor can replace or clear each one at build time
// (`VITE_SUPPORT_*_URL`; empty = missing, the page then hides that way and names it).

import { projectUrl } from "../../core/buildConfig";
import { SUPPORT_DESTINATIONS as D } from "./destinations";
import type { SupportLinks } from "./logic";

function env(value: unknown, fallback: string): string {
  return typeof value === "string" ? value.trim() : fallback;
}

export const supportLinks: SupportLinks = {
  paypal: env(import.meta.env["VITE_SUPPORT_PAYPAL_URL"], D.paypal),
  kofi: env(import.meta.env["VITE_SUPPORT_KOFI_URL"], D.kofi),
  github: env(import.meta.env["VITE_SUPPORT_GITHUB_URL"], D.github),
  bmac: env(import.meta.env["VITE_SUPPORT_BMAC_URL"], D.bmac),
  project: projectUrl,
};
