// Prompt automations in the browser demo (#351, #953).

import type { AutomationsReply } from "../../core/automationsApi";

/**
 * Automations: none by default, so the page shows its empty state. `?automations=replaced` (#953)
 * lists a daily view and a former "Tick" job that worked the queue, switched off and shown as
 * replaced by the autopilot.
 */
export function demoAutomations(): AutomationsReply {
  if (new URLSearchParams(globalThis.location.search).get("automations") !== "replaced") {
    return { outcome: "ok", config_error: null, jobs: [] };
  }
  const now = Math.floor(Date.now() / 1000);
  const base = {
    precheck: { kind: "wake_digest" },
    directory: "~",
    retrying: false,
    attempts: 0,
    failure: null,
    run_requested: false,
  } as const;
  return {
    outcome: "ok",
    config_error: null,
    jobs: [
      {
        ...base,
        job: {
          id: "daily",
          enabled: true,
          schedule: { kind: "daily", at: "08:00" },
          precheck: base.precheck,
          prompt: "Summarize what happened since yesterday and what is due today.",
          directory: "~",
        },
        last_run: now - 3 * 3600,
        next_run: now + 18 * 3600,
        last: {
          job: "daily",
          at: now - 3 * 3600,
          outcome: "succeeded",
          excerpt: "",
          notify: false,
        },
        replaced: false,
      },
      {
        ...base,
        job: {
          id: "tick",
          enabled: false,
          schedule: { kind: "interval", every_minutes: 10, window: null },
          precheck: base.precheck,
          prompt: "Look at the Gitoodo queue and handle what is due now. Ask when you are blocked.",
          directory: "~",
        },
        last_run: now - 2 * 86_400,
        next_run: null,
        last: null,
        replaced: true,
      },
    ],
  };
}
