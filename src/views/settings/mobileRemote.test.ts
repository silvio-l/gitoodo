import { afterEach, describe, expect, it } from "vitest";
import type { MobileStatus, RemoteView } from "../../core/mobileApi";
import { LANGS, setLanguage, t } from "../../i18n";
import { remoteStateText } from "./mobileRemote";

function status(remote: Partial<RemoteView>, devices = 1): MobileStatus {
  return {
    running: devices > 0,
    port: devices > 0 ? 47823 : null,
    urls: [],
    devices: Array.from({ length: devices }, (_, i) => ({
      id: `phone-${String(i)}`,
      name: "iPhone",
      paired_at: 1_790_000_000,
      last_seen: 0,
      push: null,
      push_enabled: true,
      push_preview: true,
    })),
    pairing: null,
    push_relay: null,
    default_relay: "https://push.gitoodo.com",
    remote: {
      enabled: true,
      relay: null,
      default_relay: "https://relay.gitoodo.com",
      state: "off",
      ...remote,
    },
  };
}

afterEach(() => {
  setLanguage("de");
});

describe("access on the go (#2127)", () => {
  it("names what the link does, and nothing while switched off", () => {
    expect(remoteStateText(status({ state: "connected" }))).toBe(t("mobile.remoteConnected"));
    expect(remoteStateText(status({ state: "connecting" }))).toBe(t("mobile.remoteConnecting"));
    expect(remoteStateText(status({ state: "offline" }))).toBe(t("mobile.remoteOffline"));
    expect(remoteStateText(status({ state: "off" }, 0))).toBe(t("mobile.remoteWaiting"));
    expect(remoteStateText(status({ enabled: false, state: "off" }))).toBeNull();
  });

  it("has its texts in every language of the app", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const key of [
        "mobile.remoteTitle",
        "mobile.remoteSwitch",
        "mobile.remoteSwitchHint",
        "mobile.remoteNoteOn",
        "mobile.remoteNoteOff",
        "mobile.remoteRelayHint",
        "mobile.remoteRelayLabel",
      ] as const) {
        expect(t(key), `${lang} ${key}`).not.toBe("");
        expect(t(key), `${lang} ${key}`).not.toContain("mobile.");
      }
    }
  });
});
