// The promises of a repository in the browser demo (#2349): two promises on the default branch,
// one last green on an older commit whose paths changed since, one green on the current head.

import type { PromisesView } from "../../core/api";
import type { CommandArgs } from "../platform";

const DAY = 86_400;

export const promisesHandlers: Readonly<Record<string, (args: CommandArgs) => unknown>> = {
  repo_promises: (): PromisesView => {
    const now = Math.floor(Date.now() / 1000);
    return {
      branch: "main",
      path: ".gitoodo/promises.md",
      found: true,
      merge: "hold",
      promises: [
        {
          text: "Tokens never reach the logs or the frontend.",
          check: "cargo test -p core secrets",
          paths: ["crates/core/src/secrets/**", "crates/core/src/logging.rs"],
          standing: "current",
          green: { commit: "4f2a9c1e7b3d", at: now - 2 * DAY, pull: 118 },
        },
        {
          text: "Every visible text exists in all six languages.",
          check: "npm run test -- i18n",
          paths: ["src/i18n/**"],
          standing: "stale",
          green: { commit: "9be04d27a1c5", at: now - 9 * DAY, pull: 97 },
          changed: ["src/i18n/locales/es.ts", "src/i18n/settings.ts"],
        },
      ],
      problems: [],
    };
  },
};
