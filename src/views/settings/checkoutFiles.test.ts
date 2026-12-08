import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { CheckoutFilesSurvey, RepoOptions } from "../../core/api";
import { LANGS, tIn } from "../../i18n";
import { handlers } from "../../platform/browser";
import { NATIVE_TEXT_MAX_CHARS } from "../../shell/nativeTexts";
import { CheckoutFilesSection } from "./CheckoutFilesSection";
import {
  FETCH_WORDS,
  MAX_CHECKOUT_FILES,
  addProposals,
  addTyped,
  fetchOnly,
  isMissing,
  normalTarget,
  openProposals,
  removeAt,
  targetLabel,
} from "./checkoutFiles";
import { REPO_SECTION_OPTIONS } from "./structure";

const env = { source: "~/code/app/.env", target: ".env" };
const admin = { source: "~/.config/app/checkout/admin.env", target: "admin.env", link: true };
const keys = { source: "~/code/app/android/key.properties", target: "android/key.properties" };

const problemOf = (source: string, target = "", files = [env]) => {
  const added = addTyped(files, source, target);
  return "problem" in added ? added.problem : null;
};

describe("checkout files, typed", () => {
  it("adds a source with its target cleaned like the core, empty for the repository root", () => {
    expect(addTyped([env], " ~/keys/release.jks ", "./android/app/")).toEqual({
      files: [env, { source: "~/keys/release.jks", target: "android/app" }],
    });
    expect(addTyped([], "/etc/app/secrets/", "")).toEqual({
      files: [{ source: "/etc/app/secrets", target: "" }],
    });
    expect(addTyped([], "C:\\keys\\app.env", ".")).toEqual({
      files: [{ source: "C:\\keys\\app.env", target: "" }],
    });
  });

  it("names why an entry cannot be added", () => {
    for (const bad of ["", ".env", "code/app/.env", "$HOME/.env", "~user/.env"]) {
      expect(problemOf(bad)).toMatchObject({ kind: "source" });
    }
    expect(problemOf("~/code/../.env")).toEqual({ kind: "parent", path: "~/code/../.env" });
    expect(problemOf("~/a.env", "../outside")).toEqual({ kind: "parent", path: "../outside" });
    for (const bad of ["/etc", "~/x", "C:/x", "$HOME"]) {
      expect(problemOf("~/a.env", bad)).toMatchObject({ kind: "target" });
    }
    expect(problemOf("~/code/app/.env", "./.env/")).toEqual({
      kind: "twice",
      path: "~/code/app/.env",
    });
    const full = Array.from({ length: MAX_CHECKOUT_FILES }, (_, i) => ({
      source: `~/f${String(i)}`,
      target: "",
    }));
    expect(problemOf("~/one-more", "", full)).toEqual({ kind: "many" });
  });
});

describe("checkout files proposed by the working copy", () => {
  it("leaves out what is set up already, by target or by source", () => {
    expect(
      openProposals([env], [{ ...env, link: false }, admin, { ...keys, link: false }]),
    ).toEqual([admin, { ...keys, link: false }]);
    expect(openProposals([{ source: admin.source, target: "other" }], [admin])).toEqual([]);
    expect(openProposals([{ source: "~/x", target: "./admin.env" }], [admin])).toEqual([]);
  });

  it("adds confirmed proposals after the configured ones, without their link flag", () => {
    expect(addProposals([env], [admin, { ...keys, link: false }, { ...env, link: false }])).toEqual(
      [env, { source: admin.source, target: admin.target }, keys],
    );
    const full = Array.from({ length: MAX_CHECKOUT_FILES }, (_, i) => ({
      source: `~/f${String(i)}`,
      target: `f${String(i)}`,
    }));
    expect(addProposals(full, [admin])).toHaveLength(MAX_CHECKOUT_FILES);
  });

  it("removes one entry and marks sources missing on this computer", () => {
    expect(removeAt([env, keys], 0)).toEqual([keys]);
    expect(isMissing(env, ["~/code/app/.env"])).toBe(true);
    expect(isMissing({ source: "~/keys/", target: "" }, ["~/keys"])).toBe(true);
    expect(isMissing(keys, ["~/code/app/.env"])).toBe(false);
  });

  it("shows an empty target as the repository root", () => {
    expect(targetLabel("", "repository root")).toBe("repository root");
    expect(targetLabel("./", "repository root")).toBe("repository root");
    expect(targetLabel("android/", "repository root")).toBe("android");
    expect(normalTarget(" ././a/b// ")).toBe("a/b");
  });
});

describe("the checkout files section", () => {
  const survey: CheckoutFilesSurvey = {
    proposals: [{ ...env, link: false }, admin, { ...keys, link: false }],
    missing: ["/Volumes/keys/release"],
    copy: true,
  };
  const render = (files: readonly { source: string; target: string }[]) =>
    renderToStaticMarkup(
      createElement(CheckoutFilesSection, {
        testId: "w",
        files,
        survey,
        onChange: () => undefined,
      }),
    );

  it("shows paths only, the missing warning, the link note and the open proposals", () => {
    const html = render([env, { source: "/Volumes/keys/release", target: "" }]);
    expect(html).toContain("~/code/app/.env");
    expect(html).toContain("repository root");
    expect(html.match(/data-testid="w-checkout-item"/g)).toHaveLength(2);
    expect(html.match(/data-testid="w-checkout-missing"/g)).toHaveLength(1);
    expect(html.match(/data-testid="w-checkout-proposal"/g)).toHaveLength(2);
    expect(html.match(/data-testid="w-checkout-link"/g)).toHaveLength(1);
    expect(html).toContain('data-testid="w-checkout-add-all"');
    expect(html).toContain('data-testid="w-checkout-form"');
  });

  it("says none without entries and offers no Add all for a single proposal", () => {
    const html = renderToStaticMarkup(
      createElement(CheckoutFilesSection, {
        testId: "w",
        files: [],
        survey: { proposals: [admin], missing: [], copy: true },
        onChange: () => undefined,
      }),
    );
    expect(html).toContain('data-testid="w-checkout-none"');
    expect(html).not.toContain("w-checkout-add-all");
  });
});

describe("checkout files in the browser demo", () => {
  const call = (command: string, args: Record<string, unknown>) => {
    const handler = handlers[command];
    if (handler === undefined) throw new Error(`no demo handler for ${command}`);
    return handler(args);
  };

  it("round-trips the list, refuses what the core refuses and proposes the rest", () => {
    const repo = { account: "acc", repo: "o/checkout-app" };
    expect((call("repo_options", repo) as RepoOptions).checkout_files).toEqual([]);
    const before = call("repo_checkout_files_survey", repo) as CheckoutFilesSurvey;
    expect(before.proposals.map((p) => p.target)).toEqual([
      ".env",
      "admin.env",
      "android/key.properties",
    ]);
    expect(before.proposals.find((p) => p.link)?.target).toBe("admin.env");
    const stored = call("set_repo_checkout_files", {
      ...repo,
      files: [{ source: "~/code/checkout-app/.env", target: "./.env" }],
    }) as RepoOptions;
    expect(stored.checkout_files).toEqual([{ source: "~/code/checkout-app/.env", target: ".env" }]);
    const after = call("repo_checkout_files_survey", repo) as CheckoutFilesSurvey;
    expect(after.proposals.map((p) => p.target)).toEqual(["admin.env", "android/key.properties"]);
    expect(after.missing).toEqual([]);
    for (const bad of [
      { source: ".env", target: "" },
      { source: "~/a", target: "../x" },
    ]) {
      expect(() => call("set_repo_checkout_files", { ...repo, files: [bad] })).toThrow();
    }
    call("set_repo_checkout_files", { ...repo, files: [{ source: "/gone/x.env", target: "" }] });
    expect((call("repo_checkout_files_survey", repo) as CheckoutFilesSurvey).missing).toEqual([
      "/gone/x.env",
    ]);
  });
});

describe("checkout files texts", () => {
  it("are found by the settings search in the Workers section", () => {
    expect(REPO_SECTION_OPTIONS.workers).toContain("repoDetail.checkoutFilesLabel");
  });

  it("have their own label and placeholders in every language", () => {
    const labels = new Set<string>();
    for (const language of LANGS) {
      labels.add(tIn(language, "repoDetail.checkoutFilesLabel"));
      expect(tIn(language, "repoDetail.checkoutFilesHint")).toContain(".env");
      expect(tIn(language, "repoDetail.checkoutFilesRemoveFor")).toContain("{path}");
      expect(tIn(language, "repoDetail.checkoutFilesErrorMany")).toContain("{max}");
      const tool = tIn(language, "native.controlAlertHostWaitTool");
      for (const slot of ["{number}", "{repo}", "{host}", "tool:"]) expect(tool).toContain(slot);
      const body = tIn(language, "native.controlAlertCheckoutMissingBody");
      for (const slot of ["{repo}", "{files}"]) expect(body).toContain(slot);
      for (const text of [tool, body, tIn(language, "native.controlAlertCheckoutMissing")]) {
        expect(text.length).toBeLessThan(NATIVE_TEXT_MAX_CHARS);
      }
    }
    expect(labels.size).toBe(LANGS.length);
  });
});

describe("fetch-only commands", () => {
  it("uses the core's word list", () => {
    const rust = readFileSync(
      fileURLToPath(new URL("../../../crates/core/src/checkout_files.rs", import.meta.url)),
      "utf8",
    );
    const list = /const FETCH_WORDS: \[&str; \d+\] = \[([^\]]*)\]/.exec(rust)?.[1] ?? "";
    expect([...list.matchAll(/"([^"]+)"/g)].map((m) => m[1])).toEqual([...FETCH_WORDS]);
  });

  it("finds a fetch in the command's name, in any case", () => {
    expect(fetchOnly("checkout-secrets")).toBe(true);
    expect(fetchOnly("Load-DotEnv")).toBe(true);
    expect(fetchOnly("get-credentials")).toBe(true);
    expect(fetchOnly("flutter")).toBe(false);
    expect(fetchOnly("pod")).toBe(false);
  });
});
