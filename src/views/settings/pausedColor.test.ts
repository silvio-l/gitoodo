// A paused repo is not waiting for the user (#1344): magenta (--color-waiting) means only
// "waiting for you", so the paused state in the repo list must not use it.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";

it("paused repo state does not use the waiting colour", () => {
  const css = readFileSync(
    fileURLToPath(new URL("./Settings.css", import.meta.url)),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const at = css.indexOf(".repo-list__state--paused {");
  expect(at).toBeGreaterThan(-1);
  const body = css.slice(css.indexOf("{", at), css.indexOf("}", at));
  expect(body).not.toContain("--color-waiting");
});
