/// <reference types="vitest/config" />
import process from "node:process";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

const host = process.env.TAURI_DEV_HOST;
// Only the project root's own .claude/ is ignored; a .claude higher up the path (agent worktree) must not match.
const rootClaudeDir = `${fileURLToPath(new URL(".", import.meta.url)).replace(/[\\/]+$/, "")}/.claude`;
const isRootClaudePath = (path: string): boolean => {
  const normalized = path.replaceAll("\\", "/");
  return normalized === rootClaudeDir || normalized.startsWith(`${rootClaudeDir}/`);
};

// Check every emitted chunk, including lazy imports from the shared phone screens.
const nativeClientOnly: Plugin = {
  name: "native-client-only",
  generateBundle(_, bundle) {
    for (const file of Object.values(bundle)) {
      if (file.type !== "chunk") continue;
      for (const id of Object.keys(file.modules)) {
        if (
          /\/(?:@noble\/|src\/mobile\/(?:webClient|webPlatform|crypto)\.ts$)/u.test(
            id.replaceAll("\\", "/"),
          )
        ) {
          this.error(`Browser module in native phone bundle: ${id} (${file.fileName})`);
        }
      }
    }
  },
};

// Tauri expects a fixed port and must see Rust errors, so the screen is not cleared.
// `--mode mobile-app` builds only the phone page into dist-mobile/, which the native phone app
// (src-mobile, docs/mobile.md "Native app") embeds without the desktop window's code.
export default defineConfig(({ mode }) => ({
  plugins: [react(), mode === "mobile-app" && nativeClientOnly],
  define: {
    "import.meta.env.VITE_TEST_PERFORMANCE": JSON.stringify(
      process.env.VITE_TEST_ACCESS === "1" && process.env.VITE_TEST_PERFORMANCE === "1" ? "1" : "0",
    ),
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host ?? false,
    ...(host === undefined ? {} : { ws: { protocol: "ws", host, port: 1421 } }),
    watch: {
      // Agent worktrees under the root's .claude/ contain their own index.html/tsconfig and would trigger reloads.
      ignored: ["**/src-tauri/**", "**/crates/**", "**/target/**", isRootClaudePath],
    },
  },
  optimizeDeps: { entries: ["index.html"] },
  build: {
    target: "es2022",
    // The phone web app (#1687) is a second page of the same build; the desktop's phone access
    // serves it from the app's embedded files (src-tauri/src/mobile.rs).
    ...(mode === "mobile-app"
      ? { outDir: "dist-mobile", rolldownOptions: { input: { mobile: "mobile.html" } } }
      : {
          rolldownOptions: {
            input: { main: "index.html", mobile: "mobile.html" } as Record<string, string>,
          },
        }),
  },
  test: {
    environment: "node",
    include: ["src/**/*.test.ts", "tests/**/*.test.ts", "site/**/*.test.ts"],
    setupFiles: ["./tests/setup.ts"],
  },
}));
