import { createElement, type ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { t } from "../../i18n";
import { PermissionsContent, watchPermissionRefresh } from "./PermissionsPage";

const props = {
  store: false,
  disk: {
    supported: true,
    app: "granted",
    classifier: "missing",
    dispatcher: null,
    needed: true,
  },
  notifications: "undecided",
  accessibility: { name: "accessibility", state: "granted" },
  onBack: () => undefined,
  onNotificationAnswer: () => undefined,
} as const satisfies ComponentProps<typeof PermissionsContent>;

function render(overrides: Partial<ComponentProps<typeof PermissionsContent>> = {}) {
  return renderToStaticMarkup(createElement(PermissionsContent, { ...props, ...overrides }));
}

describe("macOS permissions overview", () => {
  it("shows each process result, including a service that did not report", () => {
    const html = render();
    expect(html).toContain('data-testid="full-disk-access-app">' + t("skills.permGranted"));
    expect(html).toContain('data-testid="full-disk-access-classifier">' + t("skills.permMissing"));
    expect(html).toContain(
      'data-testid="full-disk-access-dispatcher">' + t("permissions.unavailable"),
    );
    expect(html).toContain('data-testid="full-disk-access-open"');
  });

  it("distinguishes an inconclusive probe from missing access", () => {
    const html = render({ disk: { ...props.disk, app: "unknown" } });
    expect(html).toContain('data-testid="full-disk-access-app">' + t("permissions.unknown"));
    const failed = render({ disk: null });
    expect(failed).toContain('data-testid="full-disk-access-app">' + t("permissions.unknown"));
  });

  it("omits Full Disk Access in the App Store build and when unsupported", () => {
    expect(render({ store: true })).not.toContain("full-disk-access");
    expect(render({ disk: { ...props.disk, supported: false } })).not.toContain("full-disk-access");
    expect(render({ store: true })).toContain('data-testid="local-network-open"');
  });

  it("uses the available notification and accessibility states", () => {
    expect(render()).toContain('data-testid="notifications-allow"');
    expect(render()).toContain('data-testid="accessibility-status">' + t("skills.permGranted"));
    expect(render({ accessibility: { name: "accessibility", state: "not_determined" } })).toContain(
      'data-testid="accessibility-status">' + t("skills.permMissing"),
    );
    expect(render({ accessibility: { name: "accessibility", state: "unknown" } })).toContain(
      'data-testid="accessibility-status">' + t("permissions.unknown"),
    );
    const html = render({ notifications: "denied", accessibility: null });
    expect(html).toContain('data-testid="notifications-status">' + t("skills.permMissing"));
    expect(html).not.toContain('data-testid="accessibility-status"');
  });

  it("re-checks automatically on window focus and when returning to visible", () => {
    vi.useFakeTimers();
    try {
      let hidden = false;
      let focusListener: (() => void) | undefined;
      let visibilityListener: (() => void) | undefined;
      const checks: (() => boolean)[] = [];
      const stop = watchPermissionRefresh(
        {
          isHidden: () => hidden,
          onFocus: (listener) => {
            focusListener = listener;
            return () => {
              focusListener = undefined;
            };
          },
          onVisibility: (listener) => {
            visibilityListener = listener;
            return () => {
              visibilityListener = undefined;
            };
          },
        },
        (isCurrent) => {
          checks.push(isCurrent);
        },
      );
      vi.advanceTimersByTime(50);
      expect(checks).toHaveLength(1);
      expect(checks[0]?.()).toBe(true);

      // Simultaneous focus + visibilitychange on returning from System Settings coalesce into one check.
      focusListener?.();
      visibilityListener?.();
      vi.advanceTimersByTime(50);
      expect(checks).toHaveLength(2);
      expect(checks[0]?.()).toBe(false);
      expect(checks[1]?.()).toBe(true);

      // Hidden tab transitions do not trigger an unnecessary probe.
      hidden = true;
      visibilityListener?.();
      vi.advanceTimersByTime(50);
      expect(checks).toHaveLength(2);

      stop();
      expect(checks[1]?.()).toBe(false);
      expect(focusListener).toBeUndefined();
      expect(visibilityListener).toBeUndefined();
    } finally {
      vi.useRealTimers();
    }
  });
});
