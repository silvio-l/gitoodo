import js from "@eslint/js";
import comments from "@eslint-community/eslint-plugin-eslint-comments/configs";
import reactHooks from "eslint-plugin-react-hooks";
import reactX from "eslint-plugin-react-x";
import { defineConfig } from "eslint/config";
import globals from "globals";
import tseslint from "typescript-eslint";

export default defineConfig(
  {
    ignores: [
      "dist",
      "site/dist",
      "site/video-src",
      // Capture tools with programs from outside the repo (puppeteer-core, cwebp), like site/video-src/capture.mjs.
      "scripts/site-shots.mjs",
      "scripts/site-shots-webp.mjs",
      "scripts/og-image.mjs",
      "scripts/start-shots.mjs",
      "scripts/mobile-viewport.mjs",
      // Windows matrix probe (#1162): drives the test app's WebView over its DevTools port.
      "scripts/windows-matrix.mjs",
      "scripts/windows-matrix-extended.mjs",
      // Licence list of the phone app: runs cargo, vite and Gradle from outside the page's code.
      "scripts/mobile-licenses.mjs",
      "target",
      "src-tauri",
      "src-mobile",
      "dist-mobile",
      "crates",
      "node_modules",
      "internal-notes",
      // Agent worktrees (whole copies of the repo) are linted in their own checkout.
      ".claude",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.strictTypeChecked,
  ...tseslint.configs.stylisticTypeChecked,
  comments.recommended,
  reactHooks.configs.flat["recommended-latest"],
  {
    languageOptions: {
      globals: { ...globals.browser },
      parserOptions: {
        // Two separate programs (app and tooling configs) instead of project references,
        // because referenced projects may not use noEmit.
        project: ["./tsconfig.json", "./tsconfig.node.json"],
        tsconfigRootDir: import.meta.dirname,
      },
    },
    rules: {
      "@eslint-community/eslint-comments/require-description": "error",
      "@typescript-eslint/restrict-template-expressions": ["error", { allowNumber: true }],
    },
  },
  {
    // The platform interface is the only door to the host (#490); only the Tauri adapter imports it.
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/platform/tauri.ts", "src/**/*.test.ts"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          patterns: [
            {
              group: ["@tauri-apps/*"],
              message: "Use src/platform/platform.ts; only src/platform/tauri.ts talks to Tauri.",
            },
          ],
        },
      ],
    },
  },
  {
    // Reply and message types are declared by the caller, as in Tauri's own `invoke`.
    files: ["src/platform/**/*.ts"],
    rules: { "@typescript-eslint/no-unnecessary-type-parameters": "off" },
  },
  { files: ["src/**/*.tsx"], ...reactX.configs["recommended-typescript"] },
  { files: ["*.config.{js,ts}"], languageOptions: { globals: { ...globals.node } } },
);
