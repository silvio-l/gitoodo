import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { FullDiskStatus, NotificationPermission } from "../../core/api";
import { t } from "../../i18n";
import { createFullDiskHint, fullDiskHintDue } from "./fullDiskHintState";
import { FullDiskHintCard } from "./FullDiskHint";

const missing: FullDiskStatus = {
  supported: true,
  app: "missing",
  classifier: "granted",
  dispatcher: "granted",
  needed: true,
};

function setup(status: FullDiskStatus = missing, allowed: NotificationPermission = "granted") {
  const values = new Map<string, string>();
  const deps = {
    storage: () => ({
      getItem: (key: string) => values.get(key) ?? null,
      setItem: (key: string, value: string) => {
        values.set(key, value);
      },
    }),
    status: vi.fn(() => Promise.resolve(status)),
    permission: vi.fn(() => Promise.resolve(allowed)),
    notify: vi.fn(() => Promise.resolve()),
  };
  return { deps, hint: createFullDiskHint(deps) };
}

describe("Full Disk Access hint", () => {
  it("is due for a missing access of the app or a service, only when needed", () => {
    expect(fullDiskHintDue(missing)).toBe(true);
    expect(fullDiskHintDue({ ...missing, app: "granted", dispatcher: "missing" })).toBe(true);
    expect(fullDiskHintDue({ ...missing, app: "granted", classifier: "missing" })).toBe(true);
    expect(fullDiskHintDue({ ...missing, needed: false })).toBe(false);
    expect(fullDiskHintDue({ ...missing, app: "unknown", classifier: null })).toBe(false);
  });

  it("shows nothing without need, off macOS or in the App Store build", async () => {
    for (const status of [
      { ...missing, needed: false },
      // What the core reports off macOS and in the store build.
      { supported: false, app: null, classifier: null, dispatcher: null, needed: false },
    ]) {
      const { deps, hint } = setup(status);
      await hint.refresh();
      expect(hint.shown()).toBe(false);
      expect(deps.notify).not.toHaveBeenCalled();
    }
  });

  it("notifies once ever while the card stays", async () => {
    const { deps, hint } = setup();
    await Promise.all([hint.refresh(), hint.refresh()]);
    await hint.refresh();
    const restarted = createFullDiskHint(deps);
    await restarted.refresh();
    expect(hint.shown()).toBe(true);
    expect(restarted.shown()).toBe(true);
    expect(deps.notify).toHaveBeenCalledTimes(1);
  });

  it("keeps the notification until notifications are allowed", async () => {
    const { deps, hint } = setup(missing, "undecided");
    await hint.refresh();
    expect(deps.notify).not.toHaveBeenCalled();
    deps.permission.mockResolvedValue("granted");
    await hint.refresh();
    expect(deps.notify).toHaveBeenCalledTimes(1);
  });

  it("stays away after Don't ask again, also after a restart", async () => {
    const { deps, hint } = setup(missing, "undecided");
    await hint.refresh();
    const seen = vi.fn();
    hint.subscribe(seen);
    hint.dismiss();
    expect(seen).toHaveBeenCalledOnce();
    expect(hint.shown()).toBe(false);
    deps.permission.mockResolvedValue("granted");
    const restarted = createFullDiskHint(deps);
    await restarted.refresh();
    expect(restarted.shown()).toBe(false);
    expect(deps.notify).not.toHaveBeenCalled();
  });

  it("keeps both answers for the session when the storage is blocked", async () => {
    const { deps } = setup();
    const hint = createFullDiskHint({
      ...deps,
      storage: () => {
        throw new Error("blocked");
      },
    });
    await hint.refresh();
    await hint.refresh();
    expect(deps.notify).toHaveBeenCalledTimes(1);
    hint.dismiss();
    await hint.refresh();
    expect(hint.shown()).toBe(false);
  });

  it("offers one action and Don't ask again", () => {
    const html = renderToStaticMarkup(
      createElement(FullDiskHintCard, {
        onShow: () => undefined,
        onDismiss: () => undefined,
      }),
    );
    expect(html.match(/<button/g)).toHaveLength(2);
    expect(html).toContain(t("permissions.diskHintShow"));
    expect(html).toContain(t("permissions.diskHintDismiss"));
  });
});
