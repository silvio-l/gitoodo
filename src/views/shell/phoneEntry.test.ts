import { afterEach, describe, expect, it } from "vitest";
import type { MobileStatus, PairedDevice } from "../../core/mobileApi";
import { LANGS, setLanguage } from "../../i18n";
import { phoneEntry, phoneEntryTarget, phoneEntryTexts } from "./phoneEntry";

function device(id: string): PairedDevice {
  return {
    id,
    name: id,
    paired_at: 1_790_000_000,
    last_seen: 0,
    push: null,
    push_enabled: true,
    push_preview: true,
  };
}

function status(devices: number, pairing = false): MobileStatus {
  return {
    running: devices > 0 || pairing,
    port: devices > 0 || pairing ? 47823 : null,
    urls: [],
    devices: Array.from({ length: devices }, (_, i) => device(`phone-${String(i)}`)),
    pairing: pairing ? { url: "http://192.168.1.2:47823/#p", qr: "<svg/>", expires_at: 1 } : null,
    push_relay: null,
    default_relay: "https://push.gitoodo.com",
    remote: {
      enabled: true,
      relay: null,
      default_relay: "https://relay.gitoodo.com",
      state: devices > 0 ? "connected" : "off",
    },
  };
}

afterEach(() => {
  setLanguage("de");
});

describe("phone entry (#1836)", () => {
  it("stays hidden until the status is in and where it cannot be read", () => {
    for (const state of [null, "failed"] as const) {
      const entry = phoneEntry(state);
      expect(entry).toEqual({ kind: "hidden" });
      expect(phoneEntryTexts(entry)).toBeNull();
      expect(phoneEntryTarget(entry)).toBeNull();
    }
  });

  it("pairs a phone while none is paired, also while a pairing is open", () => {
    setLanguage("de");
    for (const state of [status(0), status(0, true)]) {
      const entry = phoneEntry(state);
      expect(entry).toEqual({ kind: "pair" });
      expect(phoneEntryTarget(entry)).toBe("mobile-pair");
      expect(phoneEntryTexts(entry)).toEqual({
        short: "Smartphone koppeln",
        name: "Smartphone koppeln",
      });
    }
  });

  it("opens the phone page without a new pairing once one phone is paired", () => {
    setLanguage("de");
    const entry = phoneEntry(status(1));
    expect(entry).toEqual({ kind: "paired", count: 1 });
    expect(phoneEntryTarget(entry)).toBe("mobile");
    expect(phoneEntryTexts(entry)).toEqual({
      short: "Gekoppelt: 1",
      name: "Smartphone-Zugang öffnen (gekoppelt: 1)",
    });
  });

  it("counts several paired phones", () => {
    setLanguage("en");
    const entry = phoneEntry(status(3, true));
    expect(entry).toEqual({ kind: "paired", count: 3 });
    expect(phoneEntryTarget(entry)).toBe("mobile");
    expect(phoneEntryTexts(entry)).toEqual({
      short: "Paired: 3",
      name: "Open phone access (paired: 3)",
    });
  });

  it("names both states in every language", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const entry of [phoneEntry(status(0)), phoneEntry(status(2))]) {
        const texts = phoneEntryTexts(entry);
        expect(texts?.short.trim()).not.toBe("");
        expect(texts?.name).not.toMatch(/^mobile\.|\{count\}/);
      }
    }
  });
});
