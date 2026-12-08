// The system prompt for notifications appears only in context, on a click (#91, #1215): the
// "Allow notifications" buttons of the onboarding and of the notifications page ask; every other
// view only reads the state, so opening the notifications page never shows the prompt by itself,
// and the core never asks at start or before a post (`notify.rs`, `notify_macos.rs`).
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const root = fileURLToPath(new URL("../../..", import.meta.url));

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

describe("notification prompt", () => {
  it("is asked for only by the two allow buttons", () => {
    const callers = sources(join(root, "src"))
      .filter((path) => /[^\w]notificationPermission\(\)\s*\./.test(readFileSync(path, "utf8")))
      .map((path) => relative(root, path).split("\\").join("/"));
    expect(callers.sort()).toEqual([
      "src/views/onboarding/OnboardingView.tsx",
      "src/views/settings/NotifyAllow.tsx",
    ]);
  });

  it("is only read on the notifications page", () => {
    const page = readFileSync(join(root, "src/views/settings/SectionPages.tsx"), "utf8");
    expect(page).toContain("notificationStatus()");
    expect(page).not.toContain("notificationPermission");
  });

  it("is never requested by the core on its own", () => {
    const lib = readFileSync(join(root, "src-tauri/src/lib.rs"), "utf8");
    expect(lib).not.toMatch(/notify::prepare|request_authorization/);
    // One request in `authorize`, one caller of it: `permission()`, behind the buttons' command.
    const macos = readFileSync(join(root, "src-tauri/src/notify_macos.rs"), "utf8");
    expect(macos.match(/requestAuthorizationWithOptions/g)).toHaveLength(1);
    expect(macos.match(/(?<!fn )\bauthorize\(/g)).toHaveLength(1);
  });
});
