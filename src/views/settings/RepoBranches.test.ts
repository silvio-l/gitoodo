import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import { repoBranches, setRepoBranches, type RepoBranches } from "../../core/api";
import { LANGS, setLanguage, t, tIn } from "../../i18n";
import { browserPlatform } from "../../platform/browser";
import { setPlatform } from "../../platform/platform";
import { repoBranchNotices } from "../overview/BranchNotice";
import { BranchFields, branchCommit } from "./RepoBranches";

beforeEach(() => {
  setLanguage("en");
});

function render(saved: RepoBranches): string {
  return renderToStaticMarkup(
    createElement(BranchFields, { saved, testId: "b", onSave: () => undefined }),
  );
}

const AUTO: RepoBranches = {
  integration: null,
  release: null,
  detected: "main",
  target_missing: null,
  release_missing: null,
};

describe("target and release branch per repository (#2715)", () => {
  it("shows both fields as automatic, with the detected branch, and no way back", () => {
    const html = render(AUTO);
    expect(html).toContain('placeholder="Automatic: main"');
    expect(html).toContain('placeholder="Automatic: none"');
    expect(html).toContain('data-testid="b-integration-input"');
    expect(html).toContain('data-testid="b-release-input"');
    expect(html).not.toContain("b-integration-auto");
    expect(html).not.toContain("b-release-auto");
  });

  it("shows a set branch in its field and offers to go back to automatic", () => {
    const html = render({
      integration: "develop",
      release: "release",
      detected: "main",
      target_missing: null,
      release_missing: null,
    });
    expect(html).toContain('value="develop"');
    expect(html).toContain('value="release"');
    expect(html).toContain('data-testid="b-integration-auto"');
    expect(html).toContain('data-testid="b-release-auto"');
  });

  it("says when a set branch is missing on the forge and what is used instead", () => {
    const html = render({
      integration: "old",
      release: "rel",
      detected: "main",
      target_missing: "old",
      release_missing: "rel",
    });
    expect(html).toContain('data-testid="b-integration-missing"');
    expect(html).toContain("The set target branch “old” is missing on the forge; “main” is used.");
    expect(html).toContain('data-testid="b-release-missing"');
    expect(html).toContain(
      "The set release branch “rel” is missing on the forge. Release sessions use “main”.",
    );
    expect(render(AUTO)).not.toContain("-missing");
  });

  it("names no branch while the forge's default is unknown", () => {
    expect(render({ ...AUTO, detected: null })).toContain('placeholder="Automatic"');
    const missingWithoutDefault = render({
      integration: "old",
      release: null,
      detected: null,
      target_missing: "old",
      release_missing: null,
    });
    expect(missingWithoutDefault).toContain(
      t("repoSettings.branchNoTargetSet", { configured: "old" }),
    );
  });

  it("reports missing branches on the repository even before the dispatcher tries to start a worker", () => {
    expect(repoBranchNotices({ ...AUTO, detected: null })).toEqual([
      { key: "branchNoTarget", values: {} },
    ]);
    expect(
      repoBranchNotices({
        integration: "old",
        release: "rel",
        detected: null,
        target_missing: "old",
        release_missing: "rel",
      }),
    ).toEqual([
      { key: "branchNoTargetSet", values: { configured: "old" } },
      { key: "releaseMissing", values: { branch: "rel" } },
    ]);
  });

  it("keeps the dispatcher's notice when the live branch check fails", () => {
    expect(repoBranchNotices({ ...AUTO, detected: null, branch_check_failed: true })).toBeNull();
  });

  it("turns typed text into a setting, a blank field into automatic", () => {
    expect(branchCommit(null, " develop ")).toEqual({ value: "develop" });
    expect(branchCommit("develop", "")).toEqual({ value: null });
    expect(branchCommit("develop", "  ")).toEqual({ value: null });
    expect(branchCommit("develop", "develop")).toBeNull();
    expect(branchCommit(null, "")).toBeNull();
  });

  it("goes automatic, then set, then back to automatic through the commands", async () => {
    setPlatform(browserPlatform);
    const read = () => repoBranches("fj", "me/app");
    expect(await read()).toEqual(AUTO);
    await setRepoBranches("fj", "me/app", "develop", "release");
    expect(await read()).toEqual({
      integration: "develop",
      release: "release",
      detected: "main",
      target_missing: null,
      release_missing: null,
    });
    await setRepoBranches("fj", "me/app", null, "release");
    expect(await read()).toEqual({
      integration: null,
      release: "release",
      detected: "main",
      target_missing: null,
      release_missing: null,
    });
    await setRepoBranches("fj", "me/app", null, null);
    expect(await read()).toEqual(AUTO);
  });

  it("has the texts in all six languages", () => {
    for (const lang of LANGS) {
      for (const key of [
        "repoSettings.targetLabel",
        "repoSettings.releaseLabel",
        "repoSettings.targetHint",
        "repoSettings.releaseHint",
        "repoSettings.branchInvalid",
        "repoSettings.targetMissing",
        "repoSettings.releaseMissing",
        "repoSettings.releaseMissingUsed",
        "repoSettings.branchNoTarget",
        "repoSettings.branchNoTargetSet",
        "repoSettings.branchForge",
      ] as const) {
        expect(tIn(lang, key).trim(), `${lang} ${key}`).not.toBe("");
      }
      expect(tIn(lang, "repoSettings.targetAuto")).toContain("{branch}");
    }
    expect(t("repoSettings.targetLabel")).toBe("Target branch");
  });
});
