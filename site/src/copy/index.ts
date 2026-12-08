// The landing page copy of every language, for the pages (pages.ts) and the docs frame
// (docs/layout.ts, which reuses the header's language and theme switch).

import type { Lang } from "../../../src/i18n/define";
import { ar } from "./ar";
import { de } from "./de";
import { en } from "./en";
import { es } from "./es";
import { hi } from "./hi";
import type { SiteCopy } from "./types";
import { zhHans } from "./zh-Hans";

export const SITE_COPY: Readonly<Record<Lang, SiteCopy>> = {
  de,
  en,
  es,
  hi,
  ar,
  "zh-Hans": zhHans,
};
