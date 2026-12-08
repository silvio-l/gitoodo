import type { TabView } from "../../state/router";

// The start page (`home`, "Overview") leads the list as an entry of its own; the wordmark in the
// header only leads there as a second way. "All repositories" (#880) is the board tab.
const DIRECT_TABS: readonly TabView[] = ["home", "dashboard", "questions"];
const ORCHESTRATOR_TABS: readonly TabView[] = ["home", "dashboard", "questions", "chat"];

/**
 * The tabs the navigation lists, in order; the chat only in orchestrator mode (#379). Stable
 * arrays per mode.
 */
export function visibleTabs(orchestrator: boolean): readonly TabView[] {
  return orchestrator ? ORCHESTRATOR_TABS : DIRECT_TABS;
}

/**
 * The tab to show for `tab` once the mode is known: the start page is always there, a hidden tab
 * (the chat after switching to direct mode) falls back to it. `null` while the mode is unknown:
 * nothing moves yet.
 */
export function reachableTab(tab: TabView, orchestrator: boolean | null): TabView | null {
  if (orchestrator === null) return null;
  return visibleTabs(orchestrator).includes(tab) ? tab : "home";
}
