// The settings search finds every page by the words on it (#1337): its visible field, switch and
// section labels, the task it serves and everyday synonyms, in the shown language and in English.

import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { tIn, type MessageKey } from "../../i18n";
import { defaultSettings } from "../../platform/demo/data";
import { findSettings, settingsSearchSource } from "./SettingsGroups";
import {
  ENTRY_LABELS,
  GROUP_TITLES,
  LAYOUT,
  SETTINGS_GROUPS,
  entryShown,
  groupOf,
  searchSettings,
  searchTerms,
  type SettingsEntry,
} from "./structure";

type Lang = Parameters<typeof tIn>[0];

/** Every entry as the settings search lists it; the worker account only in orchestrator mode. */
function items(lang: Lang, orchestrator: boolean) {
  const translate = (key: MessageKey) => tIn(lang, key);
  const english = (key: MessageKey) => tIn("en", key);
  return SETTINGS_GROUPS.flatMap((group) => [...LAYOUT[group].common, ...LAYOUT[group].advanced])
    .filter((id) => entryShown(id, orchestrator ? "orchestrator" : "direct", "macos"))
    .map((id) => ({
      id,
      label: translate(ENTRY_LABELS[id]),
      group: translate(GROUP_TITLES[groupOf(id)]),
      keywords: searchTerms(id, translate, english),
    }));
}

function find(query: string, lang: Lang = "de", orchestrator = true): SettingsEntry[] {
  return searchSettings(query, items(lang, orchestrator)).map((hit) => hit.id);
}

describe("permissions search by build", () => {
  it("finds macOS permissions in both builds, with Full Disk Access only in the direct build", () => {
    const settings = defaultSettings();
    const direct = settingsSearchSource(settings, { build: { os: "macos", store: false } });
    const store = settingsSearchSource(settings, { build: { os: "macos", store: true } });
    const windows = settingsSearchSource(settings, { build: { os: "windows", store: false } });
    const ids = (query: string, source: typeof direct) =>
      findSettings(query, source).entries.map(({ id }) => id);
    expect(ids("local network", direct)).toContain("permissions");
    expect(ids("local network", store)).toContain("permissions");
    expect(ids("local network", windows)).not.toContain("permissions");
    expect(ids("full disk access", direct)).toContain("permissions");
    expect(ids("full disk access", store)).not.toContain("permissions");
  });
});

describe("words from the pages find their page (#1337)", () => {
  it.each([
    ["de", "Festplattenvollzugriff"],
    ["en", "full disk access"],
    ["es", "acceso total al disco"],
    ["ar", "الوصول الكامل إلى القرص"],
    ["hi", "पूर्ण डिस्क ऐक्सेस"],
    ["zh-Hans", "完全磁盘访问权限"],
  ] as const)("finds Full Disk Access in %s", (lang, query) => {
    expect(find(query, lang)).toContain("permissions");
    expect(find("full disk access", lang)).toContain("permissions");
  });

  it.each(["Netzwerk", "Mitteilungen", "Bedienungshilfen", "Datenschutz"])(
    "finds the permissions overview by %s",
    (query) => {
      expect(find(query)).toContain("permissions");
    },
  );

  it.each<[string, SettingsEntry]>([
    ["Host", "hosts"],
    ["Hosts", "hosts"],
    ["Remote", "hosts"],
    ["Satellit", "hosts"],
    ["Maschine", "hosts"],
    ["Rechnername", "hosts"],
    ["SSH", "hosts"],
    ["KI-Chat", "aiAssist"],
    ["Kontext", "aiAssist"],
    ["Vorlage", "aiAssist"],
    ["Dienste", "mode"],
    ["pausieren", "repos"],
    ["aktivieren", "repos"],
    ["Autopilot", "repos"],
    ["Klon", "dispatcher"],
    ["klonen", "dispatcher"],
    ["Branch", "dispatcher"],
    ["Basis-Branch", "dispatcher"],
    ["Nutzungsgrenze", "dispatcher"],
    ["Zeitplan", "automations"],
    ["Orchestrator-Konto", "worker"],
    ["Worker-Konto", "worker"],
    ["Forgejo", "accounts"],
    ["GitHub", "accounts"],
    ["GitLab", "accounts"],
  ])("%s → %s", (query, page) => {
    expect(find(query)[0]).toBe(page);
  });

  it.each(["de", "en"] as const)("finds both model settings pages in %s", (lang) => {
    expect(find(lang === "de" ? "Modell" : "model", lang)).toEqual(
      expect.arrayContaining(["codingAgents", "aiAssist"]),
    );
  });

  it("lists the worker machines for Server, which the sync interval names too", () => {
    expect(find("Server")).toContain("hosts");
    expect(find("server", "en")).toContain("hosts");
  });

  it("finds the accounts page by forge kinds in direct mode, without the worker section", () => {
    expect(find("Forgejo", "de", false)[0]).toBe("accounts");
    expect(find("Worker-Konto", "de", false)).not.toContain("worker");
  });

  it.each<[string, SettingsEntry]>([
    ["host", "hosts"],
    ["remote", "hosts"],
    ["machine name", "hosts"],
    ["pause", "repos"],
    ["clone", "dispatcher"],
    ["base branch", "dispatcher"],
    ["usage limit", "dispatcher"],
    ["schedule", "automations"],
  ])("%s → %s in English", (query, page) => {
    expect(find(query, "en")[0]).toBe(page);
  });
});

// --- Labels read from the pages' sources -------------------------------------------------------

const VIEWS = join(dirname(fileURLToPath(import.meta.url)), "..");

/** Where each page starts: its file below `src/views` and its component. */
const PAGE_ROOTS: Readonly<Partial<Record<SettingsEntry, readonly [string, string]>>> = {
  repos: ["settings/SectionPages.tsx", "ReposPage"],
  views: ["settings/SectionPages.tsx", "ViewsPage"],
  permissions: ["settings/PermissionsPage.tsx", "PermissionsContent"],
  notifications: ["settings/SectionPages.tsx", "NotificationsPage"],
  chat: ["settings/SectionPages.tsx", "ChatPage"],
  mobile: ["settings/MobilePage.tsx", "MobilePage"],
  skill: ["settings/SkillPage.tsx", "SkillPage"],
  language: ["settings/GeneralPages.tsx", "LanguagePage"],
  codingAgents: ["settings/AgentsPage.tsx", "AgentsPage"],
  aiAssist: ["settings/GeneralPages.tsx", "AiAssistPage"],
  prompts: ["prompts/PromptsPage.tsx", "PromptsPage"],
  memory: ["memory/MemoryPage.tsx", "MemoryPage"],
  theme: ["settings/GeneralPages.tsx", "ThemePage"],
  shortcut: ["settings/ShortcutPage.tsx", "ShortcutPage"],
  mode: ["settings/GeneralPages.tsx", "ModePage"],
  leitstand: ["settings/LeitstandPage.tsx", "LeitstandPage"],
  dispatcher: ["settings/DispatcherPage.tsx", "DispatcherPage"],
  automations: ["settings/AutomationsPage.tsx", "AutomationsPage"],
  hosts: ["settings/HostsPage.tsx", "HostsPage"],
  storage: ["settings/StoragePage.tsx", "StoragePage"],
  accounts: ["settings/AccountsSection.tsx", "AccountsSection"],
  worker: ["workerAccount/WorkerAccountSection.tsx", "WorkerAccountSection"],
};

/** Components whose `label` or `title` names a setting: switches, fields and section headings. */
const LABELLED =
  /<(Page|Section|SubSection|SectionHeader|PermissionSection|Group|Switch|Field|TextField|TextInput|Input|NumberField|LimitInput|PickField|ListField|DaysField|NameInput|HostNameField)\b(?:[^<>]|=>)*?\b(?:label|title)=\{t\("([\w.]+)"/gu;

/** Top-level components of the settings folders by name; names defined twice are left out. */
function components(): Map<string, string> {
  const found = new Map<string, string | null>();
  for (const dir of ["settings", "prompts", "memory", "workerAccount"]) {
    for (const file of readdirSync(join(VIEWS, dir))) {
      if (!file.endsWith(".tsx")) continue;
      const source = readFileSync(join(VIEWS, dir, file), "utf8");
      const starts = [
        ...source.matchAll(/^(?:export )?(?:function ([A-Z]\w*)|const ([A-Z]\w*)\s*=)/gmu),
      ];
      starts.forEach((start, index) => {
        const name = start[1] ?? start[2] ?? "";
        const body = source.slice(start.index, starts[index + 1]?.index ?? source.length);
        found.set(name, found.has(name) ? null : body);
      });
    }
  }
  return new Map([...found].filter((entry): entry is [string, string] => entry[1] !== null));
}

/** The labelled settings a page shows: its component and every component it renders. */
function pageLabels(root: string, all: Map<string, string>): Set<string> {
  const seen = new Set<string>();
  const keys = new Set<string>();
  const todo = [root];
  for (let name = todo.pop(); name !== undefined; name = todo.pop()) {
    const body = all.get(name);
    if (body === undefined || seen.has(name)) continue;
    seen.add(name);
    for (const use of body.matchAll(/<([A-Z]\w*)[\s/>]/gu)) todo.push(use[1] ?? "");
    for (const label of body.matchAll(LABELLED)) keys.add(label[2] ?? "");
  }
  return keys;
}

describe("every labelled setting finds its page (#1337)", () => {
  const all = components();
  for (const [page, [, root]] of Object.entries(PAGE_ROOTS) as [
    SettingsEntry,
    [string, string],
  ][]) {
    const keys = [...pageLabels(root, all)];
    it(`${page}: ${String(keys.length)} labels`, () => {
      const missing = keys.flatMap((key) =>
        (["de", "en"] as const)
          // A label's placeholder ("{agent}") is no word anyone types.
          .map((lang) => [lang, tIn(lang, key as MessageKey).replace(/\{\w+\}/gu, " ")] as const)
          .filter(([lang, text]) => !find(text, lang).includes(page))
          .map(([lang, text]) => `${key} (${lang}): ${text}`),
      );
      expect(missing).toEqual([]);
    });
  }
});
