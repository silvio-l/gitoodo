// "Restore defaults" per settings page (#337): which stored fields belong to a page and how a
// reset copies them from the factory settings. Accounts, tokens and the chat webhook (keychain)
// are never part of a page reset; neither is data the user entered per repo (agent sessions)
// or a consent the user gave once.
import type { AiConfig, Settings } from "../../core/types";
import type { DetailPage } from "./structure";

type AiField =
  | "language"
  | "custom_language"
  | "append_summary"
  | "models"
  | "agents"
  | "fallbacks"
  | "worker_model_rules";

export type ResetField =
  | "poll_interval_secs"
  | "notifications"
  | "reminder"
  | "language"
  | "first_weekday"
  | "theme"
  | "accent"
  | "high_contrast"
  | "reduce_motion"
  | "terminal_screen_reader"
  | "text_size"
  | "views"
  | "disabled_repos"
  | "chat"
  | "status_mapping"
  | "stale"
  | "app_mode"
  | `ai.${AiField}`;

/**
 * Stored fields per page. Pages without an entry have nothing to restore here: the shortcut page
 * has its own "Default" button, and dispatcher, automations and hosts keep their configuration
 * outside the settings file, and storage holds no settings.
 */
const SECTION_FIELDS: Readonly<Partial<Record<DetailPage, readonly ResetField[]>>> = {
  repos: ["disabled_repos"],
  views: ["views", "poll_interval_secs"],
  notifications: ["notifications", "reminder"],
  chat: ["chat"],
  language: ["language", "first_weekday", "ai.language", "ai.custom_language"],
  codingAgents: ["ai.models", "ai.agents", "ai.fallbacks", "ai.worker_model_rules"],
  aiAssist: ["ai.append_summary"],
  theme: [
    "theme",
    "accent",
    "high_contrast",
    "reduce_motion",
    "terminal_screen_reader",
    "text_size",
  ],
  mode: ["app_mode"],
  leitstand: ["status_mapping", "stale"],
};

/** Default poll interval in seconds (`DEFAULT_POLL_SECS` in crates/core). */
export const DEFAULT_INTERVAL_SECS = 60;

export function resetFields(page: DetailPage): readonly ResetField[] {
  return SECTION_FIELDS[page] ?? [];
}

const NO_AI: AiConfig = { language: "app", custom_language: "" };

function aiOf(settings: Settings): AiConfig {
  return settings.ai ?? NO_AI;
}

function read(settings: Settings, field: ResetField): unknown {
  switch (field) {
    case "ai.language":
      return aiOf(settings).language;
    case "ai.custom_language":
      return aiOf(settings).custom_language;
    case "ai.append_summary":
      return aiOf(settings).append_summary;
    case "ai.models":
      return aiOf(settings).models;
    case "ai.agents":
      return aiOf(settings).agents;
    case "ai.worker_model_rules":
      return aiOf(settings).worker_model_rules;
    case "ai.fallbacks":
      return aiOf(settings).fallbacks;
    default:
      return settings[field];
  }
}

/** `target` with `key` set to `value`; an absent (undefined) value leaves the key out. */
function withKey<T extends object, K extends keyof T>(
  target: T,
  key: K,
  value: T[K] | undefined,
): T {
  const rest = Object.fromEntries(Object.entries(target).filter(([name]) => name !== key)) as T;
  return value === undefined ? rest : { ...rest, [key]: value };
}

function copy(settings: Settings, defaults: Settings, field: ResetField): Settings {
  const ai = aiOf(settings);
  const factory = aiOf(defaults);
  switch (field) {
    case "ai.language":
      return { ...settings, ai: { ...ai, language: factory.language } };
    case "ai.custom_language":
      return { ...settings, ai: { ...ai, custom_language: factory.custom_language } };
    case "ai.append_summary":
      return { ...settings, ai: withKey(ai, "append_summary", factory.append_summary) };
    case "ai.models":
      return { ...settings, ai: withKey(ai, "models", factory.models) };
    case "ai.agents":
      return { ...settings, ai: withKey(ai, "agents", factory.agents) };
    case "ai.worker_model_rules":
      return { ...settings, ai: withKey(ai, "worker_model_rules", factory.worker_model_rules) };
    case "ai.fallbacks":
      return { ...settings, ai: withKey(ai, "fallbacks", factory.fallbacks) };
    case "poll_interval_secs":
      return { ...settings, poll_interval_secs: defaults.poll_interval_secs };
    case "notifications":
      return { ...settings, notifications: defaults.notifications };
    case "reminder":
      return { ...settings, reminder: defaults.reminder };
    case "language":
      return { ...settings, language: defaults.language };
    case "first_weekday":
      return withKey(settings, "first_weekday", defaults.first_weekday);
    case "theme":
      return { ...settings, theme: defaults.theme };
    case "accent":
      return withKey(settings, "accent", defaults.accent);
    case "high_contrast":
      return withKey(settings, "high_contrast", defaults.high_contrast);
    case "reduce_motion":
      return withKey(settings, "reduce_motion", defaults.reduce_motion);
    case "terminal_screen_reader":
      return withKey(settings, "terminal_screen_reader", defaults.terminal_screen_reader);
    case "text_size":
      return withKey(settings, "text_size", defaults.text_size);
    case "views":
      return { ...settings, views: defaults.views };
    case "disabled_repos":
      return { ...settings, disabled_repos: defaults.disabled_repos };
    case "chat":
      return { ...settings, chat: defaults.chat };
    case "status_mapping":
      return withKey(settings, "status_mapping", defaults.status_mapping);
    case "stale":
      return withKey(settings, "stale", defaults.stale);
    case "app_mode":
      return withKey(settings, "app_mode", defaults.app_mode);
  }
}

/** JSON with sorted object keys, so equal values compare equal whatever their key order. */
function canonical(value: unknown): string {
  return JSON.stringify(value, (_key, v: unknown) =>
    v !== null && typeof v === "object" && !Array.isArray(v)
      ? Object.fromEntries(
          Object.entries(v as Record<string, unknown>).sort(([a], [b]) => a.localeCompare(b)),
        )
      : v,
  );
}

/** Settings with the fields of `page` taken from `defaults`; every other field stays as it is. */
export function resetSection(settings: Settings, defaults: Settings, page: DetailPage): Settings {
  return resetFields(page).reduce((next, field) => copy(next, defaults, field), settings);
}

/** Whether the page already shows its defaults (or has nothing to restore). */
export function isSectionDefault(
  settings: Settings,
  defaults: Settings,
  page: DetailPage,
): boolean {
  return resetFields(page).every(
    (field) => canonical(read(settings, field)) === canonical(read(defaults, field)),
  );
}
