// The way to the phone access from the top bar and the status bar (#1836): what the two entries
// show and what a click does, from the same status the settings page reads (`get_mobile_status`).

import type { MobileStatus } from "../../core/mobileApi";
import { t } from "../../i18n";

/**
 * - `hidden`: the status is not in yet or could not be read; the entries stay away rather than
 *   lead to a page that cannot load.
 * - `pair`: no phone paired; a click opens the phone page and starts the pairing (the QR code).
 * - `paired`: `count` phones paired; a click opens the phone page with its list and its "Pair
 *   another phone", without starting a pairing.
 */
export type PhoneEntry =
  | { readonly kind: "hidden" }
  | { readonly kind: "pair" }
  | { readonly kind: "paired"; readonly count: number };

/** `null`: not read yet; `"failed"`: the command failed (no phone access in this build). */
export function phoneEntry(status: MobileStatus | "failed" | null): PhoneEntry {
  if (status === null || status === "failed") return { kind: "hidden" };
  const count = status.devices.length;
  return count === 0 ? { kind: "pair" } : { kind: "paired", count };
}

/** What the two entries say: `short` beside the status bar's icon, `name` as name and tooltip. */
export function phoneEntryTexts(entry: PhoneEntry): { short: string; name: string } | null {
  switch (entry.kind) {
    case "hidden":
      return null;
    case "pair":
      return { short: t("mobile.pair"), name: t("mobile.pair") };
    case "paired":
      return {
        short: t("mobile.rowOn", { count: entry.count }),
        name: t("mobile.entryOpen", { count: entry.count }),
      };
  }
}

/** The settings page a click opens: the phone page, with the pairing started while none is paired. */
export function phoneEntryTarget(entry: PhoneEntry): "mobile-pair" | "mobile" | null {
  if (entry.kind === "hidden") return null;
  return entry.kind === "pair" ? "mobile-pair" : "mobile";
}
