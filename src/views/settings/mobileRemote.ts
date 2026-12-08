// Settings → Phone → On the go (#2127): what the switch's status line says.

import type { MobileStatus } from "../../core/mobileApi";
import { t } from "../../i18n";

/** What the link to the relay does right now, in words; nothing while switched off. */
export function remoteStateText(status: MobileStatus): string | null {
  const remote = status.remote;
  if (!remote.enabled) return null;
  switch (remote.state) {
    case "connected":
      return t("mobile.remoteConnected");
    case "connecting":
      return t("mobile.remoteConnecting");
    case "offline":
      return t("mobile.remoteOffline");
    case "off":
      return status.devices.length === 0 ? t("mobile.remoteWaiting") : t("mobile.remoteConnecting");
  }
}
