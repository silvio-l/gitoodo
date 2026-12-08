import type { KnipConfig } from "knip";

// Entry points come from Knip's Vite and Vitest plugins (index.html, *.test.ts).
const config: KnipConfig = {
  entry: [
    "site/src/client.ts",
    "site/src/pages.ts",
    "site/src/docs/client.ts",
    "site/src/docs/entry.ts",
    "site/src/system/system.ts",
    "site/src/system/hero.ts",
  ],
  project: ["src/**/*.{ts,tsx}", "tests/**/*.ts", "site/**/*.ts"],
};

export default config;
