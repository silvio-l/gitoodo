import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// Contract (issue #235): the elements a worker uses to drive the installed store preview (the
// checks of #222: #160 skill install, #83 shortcut, #135 repo switches, #85 calm dashboard,
// #71 share, multi-select) keep their stable `<screen>-<element>` test id. `needle` is the id as
// written in the source (a template literal for ids with a dynamic part). Renaming or dropping
// one fails here; `docs/test-access.md` lists the same ids.
const REQUIRED: readonly (readonly [file: string, needle: string])[] = [
  // Popover landmark and navigation
  ["src/views/shell/Shell.tsx", 'data-testid="shell-root"'],
  ["src/views/shell/Shell.tsx", 'data-testid="shell-panel"'],
  ["src/views/shell/Shell.tsx", 'testId="shell-tabs"'],
  ["src/views/shell/Shell.tsx", 'testId: "shell-tab-home"'],
  ["src/views/shell/Shell.tsx", 'testId: "shell-tab-questions"'],
  ["src/views/shell/Shell.tsx", 'testId: "shell-tab-dashboard"'],
  ["src/views/shell/Shell.tsx", 'testId: "shell-tab-chat"'],
  ["src/views/dashboard/ChatView.tsx", 'data-testid="chat-panel"'],
  ["src/ui/Header.tsx", 'data-testid="shell-settings"'],
  ["src/ui/Header.tsx", 'data-testid="shell-sync"'],
  ["src/ui/Header.tsx", '"shell-detach"'],
  ["src/ui/Header.tsx", '"shell-attach"'],
  // #71 share and copy, mark as read
  ["src/views/questions/QuestionsView.tsx", "data-testid={`questions-row-${id}`}"],
  ["src/views/questions/QuestionsView.tsx", 'testIdBase={["questions", id]}'],
  ["src/ui/ShareActions.tsx", "data-testid={`${screen}-copy-${id}`}"],
  ["src/ui/ShareActions.tsx", "data-testid={`${screen}-share-${id}`}"],
  // #135 repo switches and multi-select (filter groups of questions and dashboard)
  ["src/ui/FilterBar.tsx", "data-testid={`${p}-toggle`}"],
  ["src/ui/FilterBar.tsx", "data-testid={`${prefix}-repos`}"],
  ["src/ui/FilterBar.tsx", "testId={`${prefix}-repos-${repoId(option.repo)}`}"],
  ["src/ui/FilterBar.tsx", "testId={`${p}-accounts-${idPart(account.value)}`}"],
  ["src/ui/FilterBar.tsx", "data-testid={`${p}-reset-all`}"],
  // #85 calm dashboard
  [
    "src/views/dashboard/DashboardView.tsx",
    "data-testid={`dashboard-row-${row.account}-${row.repo}`}",
  ],
  ["src/views/dashboard/DashboardView.tsx", 'data-testid="dashboard-quiet-toggle"'],
  ["src/views/dashboard/DashboardView.tsx", 'data-testid="dashboard-quiet-rows"'],
  [
    "src/views/dashboard/DashboardView.tsx",
    "data-testid={`dashboard-asks-${row.account}-${row.repo}`}",
  ],
  // #83 shortcut recording
  ["src/views/settings/ShortcutPage.tsx", 'data-testid="settings-shortcut-recorder"'],
  // #160 skill state, #995 automatic rollout and Agent Desktop
  ["src/views/settings/SkillPage.tsx", 'data-testid="settings-skill-refresh"'],
  ["src/views/settings/SkillPage.tsx", 'data-testid="settings-agents-copy"'],
  ["src/views/settings/SkillPage.tsx", "data-testid={`settings-skill-${name}-status`}"],
  ["src/views/settings/DesktopControl.tsx", 'data-testid="settings-desktop-action"'],
  ["src/views/settings/DesktopControl.tsx", "data-testid={`${testId}-button`}"],
  // #76 rating request of the store builds (switch, permanent decline)
  ["src/views/settings/RatingRow.tsx", 'testId="settings-rating-switch"'],
  ["src/views/settings/RatingRow.tsx", 'data-testid="settings-rating-decline"'],
  ["src/views/settings/RatingRow.tsx", 'data-testid="settings-rating-confirm-yes"'],
  ["src/views/settings/RatingRow.tsx", 'data-testid="settings-rating-cancel"'],
  ["src/views/settings/RatingRow.tsx", 'data-testid="settings-rating-declined"'],
];

describe("popover test ids needed for UI automation", () => {
  it.each(REQUIRED)("%s keeps %s", (file, needle) => {
    const source = readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
    expect(source).toContain(needle);
  });
});
