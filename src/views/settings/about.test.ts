import { afterEach, describe, expect, it, vi } from "vitest";

afterEach(() => {
  vi.unstubAllEnvs();
  vi.resetModules();
});

describe("distributor destinations", () => {
  it("opens the privacy policy on the website", async () => {
    vi.stubEnv("VITE_WEBSITE_URL", "https://site.example/");
    const { privacyUrl } = await import("./about");
    expect(privacyUrl).toBe("https://site.example/docs/dev/privacy-policy/");
  });

  it("falls back to the policy in the project without a website", async () => {
    const { defaultPrivacyUrl } = await import("./about");
    expect(defaultPrivacyUrl("", "https://project.example/app/")).toBe(
      "https://project.example/app/blob/main/docs/privacy.md",
    );
    expect(defaultPrivacyUrl("", "")).toBe("");
  });

  it("uses a distributor's own privacy page", async () => {
    vi.stubEnv("VITE_PRIVACY_URL", "https://dist.example/privacy");
    const { privacyUrl } = await import("./about");
    expect(privacyUrl).toBe("https://dist.example/privacy");
  });
});

describe("About page links", () => {
  it("points the licence at the project's LICENSE", async () => {
    const { licenseUrl } = await import("./about");
    expect(licenseUrl("https://project.example/app/")).toBe(
      "https://project.example/app/blob/main/LICENSE",
    );
    expect(licenseUrl("")).toBe("");
  });

  it("uses a distributor's own website", async () => {
    vi.stubEnv("VITE_WEBSITE_URL", "https://dist.example/");
    const { websiteUrl } = await import("../../core/buildConfig");
    expect(websiteUrl).toBe("https://dist.example/");
  });
});

describe("update check gating", () => {
  it("is offered only in a known direct build", async () => {
    const { updateCheckVisible } = await import("./about");
    expect(updateCheckVisible(null)).toBe(false);
    expect(updateCheckVisible({ store: true })).toBe(false);
    expect(updateCheckVisible({ store: false })).toBe(true);
  });

  it("maps outcomes to messages", async () => {
    const { updateMessageKey } = await import("./about");
    expect(updateMessageKey("upToDate")).toBe("settings.updateUpToDate");
    expect(updateMessageKey("offline")).toBe("settings.updateOffline");
    expect(updateMessageKey("failed")).toBe("settings.updateFailed");
  });
});

describe("store review button (#712)", () => {
  it("shows only where the build reports a store with an ID", async () => {
    const { storeReviewLabel } = await import("./about");
    expect(storeReviewLabel(null)).toBeNull();
    expect(storeReviewLabel({})).toBeNull();
    expect(storeReviewLabel({ review_store: null })).toBeNull();
    expect(storeReviewLabel({ review_store: "apple" })).toBe("settings.rateAppStore");
    expect(storeReviewLabel({ review_store: "microsoft" })).toBe("settings.rateMicrosoftStore");
  });
});

describe("update check from the help menu (#202)", () => {
  it("runs a request made before the About page opens once it listens", async () => {
    const { listenUpdateCheck, requestUpdateCheck } = await import("./about");
    let runs = 0;
    requestUpdateCheck();
    const stop = listenUpdateCheck(() => {
      runs += 1;
    });
    expect(runs).toBe(1);
    requestUpdateCheck();
    expect(runs).toBe(2);
    stop();
    requestUpdateCheck();
    expect(runs).toBe(2);
    const again = listenUpdateCheck(() => {
      runs += 1;
    });
    expect(runs).toBe(3);
    again();
  });
});
