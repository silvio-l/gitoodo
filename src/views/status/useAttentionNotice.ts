// Posts a system notification when something new needs the user (#885); see attentionNotice.ts.

import { useEffect, useRef } from "react";
import { notifyAttention } from "../../core/api";
import { t } from "../../i18n";
import { newAttention } from "./attentionNotice";
import type { Health } from "./model";
import { COMPONENT_NAMES, lastErrorText } from "./partTexts";

export function useAttentionNotice(health: Health, loaded: boolean): void {
  const seen = useRef<ReadonlySet<string>>(new Set());
  useEffect(() => {
    if (!loaded) return;
    const { fresh, open } = newAttention(health, seen.current);
    seen.current = open;
    for (const part of fresh) {
      if (part.lastError === null) continue;
      // The disk warning posts its own notification, with the space to free (#970).
      if (part.lastError.problem === "disk_low" || part.lastError.problem === "disk_critical") {
        continue;
      }
      const body = `${t(COMPONENT_NAMES[part.id])}: ${lastErrorText(part.lastError)}`;
      // A click opens the status page, where the part says what to do.
      notifyAttention(t("health.attentionNotifyTitle"), body, { kind: "status" }).catch(() => {
        // Without notifications the hint at the repo still shows it.
      });
    }
  }, [health, loaded]);
}
