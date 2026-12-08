import { describe, expect, it } from "vitest";
import type { AccountConfig, ImportPreview } from "../../core/types";
import {
  accountsWithoutToken,
  changedSettingKeys,
  exportFileName,
  previewIsEmpty,
  rejection,
} from "./transfer";

const rejected = (reason: string) => ({ kind: "import_rejected", message: "", reason });

const account = (id: string): AccountConfig => ({
  id,
  kind: "gitea",
  label: id,
  base_url: "https://forge.example",
  login: "me",
});

const preview = (over: Partial<ImportPreview> = {}): ImportPreview => ({
  source_version: 1,
  migrated: false,
  changed_settings: [],
  accounts_added: [],
  accounts_removed: [],
  accounts_without_token: [],
  ...over,
});

describe("rejection", () => {
  it("maps every reason of the core to a message", () => {
    expect(rejection(rejected("not_json"))).toBe("broken");
    expect(rejection(rejected("invalid_content"))).toBe("broken");
    expect(rejection(rejected("too_large"))).toBe("broken");
    expect(rejection(rejected("foreign_file"))).toBe("foreign");
    expect(rejection(rejected("newer_version"))).toBe("newer");
    expect(rejection(rejected("no_backup"))).toBe("no_backup");
    expect(rejection(rejected("io"))).toBe("io");
  });

  it("falls back for unknown reasons, other kinds and non-errors", () => {
    expect(rejection(rejected("something_new"))).toBe("failed");
    expect(rejection({ kind: "import_rejected", message: "" })).toBe("failed");
    expect(rejection({ kind: "keychain", message: "", reason: "io" })).toBe("failed");
    expect(rejection("boom")).toBe("failed");
    expect(rejection(null)).toBe("failed");
  });
});

describe("changedSettingKeys", () => {
  it("skips accounts, keeps order and folds unknown names into one entry", () => {
    expect(
      changedSettingKeys(["accounts", "theme", "language", "future_a", "future_b", "theme"]),
    ).toEqual(["settings.theme", "settings.language", "settings.transferOther"]);
  });

  it("knows every setting name the core reports", () => {
    const names = [
      "poll_interval_secs",
      "notifications",
      "language",
      "autostart",
      "global_shortcut",
      "views",
      "disabled_repos",
      "log_level",
      "theme",
      "list_prefs",
    ];
    const keys = changedSettingKeys(names);
    expect(keys).toHaveLength(names.length);
    expect(keys).not.toContain("settings.transferOther");
  });
});

describe("previewIsEmpty", () => {
  it("is empty only without changed settings and account changes", () => {
    expect(previewIsEmpty(preview())).toBe(true);
    expect(previewIsEmpty(preview({ changed_settings: ["accounts"] }))).toBe(true);
    expect(previewIsEmpty(preview({ changed_settings: ["theme"] }))).toBe(false);
    expect(previewIsEmpty(preview({ accounts_added: [account("a")] }))).toBe(false);
    expect(previewIsEmpty(preview({ accounts_removed: [account("a")] }))).toBe(false);
  });
});

describe("accountsWithoutToken", () => {
  it("returns the listed accounts in list order", () => {
    const list = [account("a"), account("b"), account("c")];
    expect(accountsWithoutToken(list, ["c", "a", "x"]).map((a) => a.id)).toEqual(["a", "c"]);
  });
});

describe("exportFileName", () => {
  it("dates the file in local time with padded month and day", () => {
    expect(exportFileName(new Date(2026, 0, 5, 23, 59))).toBe("gitoodo-settings-2026-01-05.json");
  });
});
