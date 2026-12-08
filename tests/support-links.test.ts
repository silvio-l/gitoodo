import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { SUPPORT_DESTINATIONS } from "../src/views/support/destinations.ts";

// No drift between the support addresses of the app (src/views/support/destinations.ts) and the
// places outside it that cannot import them: GitHub's Sponsor button and the README. The landing
// page imports the file itself.

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

/** Flat `key: value` pairs and `custom:` list items of FUNDING.yml (no YAML library needed). */
function funding(text: string): { keys: Map<string, string>; custom: string[] } {
  const keys = new Map<string, string>();
  const custom: string[] = [];
  for (const line of text.split("\n")) {
    const item = /^\s+-\s+(\S+)\s*$/.exec(line);
    if (item?.[1] !== undefined) custom.push(item[1]);
    const pair = /^([a-z_]+):\s*(\S+)\s*$/.exec(line);
    if (pair?.[1] !== undefined && pair[2] !== undefined) keys.set(pair[1], pair[2]);
  }
  return { keys, custom };
}

describe("support addresses outside the app", () => {
  it("FUNDING.yml offers exactly the app's ways", () => {
    const { keys, custom } = funding(read(".github/FUNDING.yml"));
    const urls = [
      `https://github.com/sponsors/${keys.get("github") ?? ""}`,
      `https://ko-fi.com/${keys.get("ko_fi") ?? ""}`,
      `https://buymeacoffee.com/${keys.get("buy_me_a_coffee") ?? ""}`,
      ...custom,
    ];
    expect(new Set(urls)).toEqual(new Set(Object.values(SUPPORT_DESTINATIONS)));
  });

  it("the README links each of the app's ways", () => {
    const readme = read("README.md");
    for (const url of Object.values(SUPPORT_DESTINATIONS)) expect(readme).toContain(`(${url})`);
  });
});
