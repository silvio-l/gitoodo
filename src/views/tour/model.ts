// Introduction tour ("Einstiegstour"): a short, skippable coach-mark walk over the main navigation,
// offered once after the onboarding and restartable from the help center. Pure, so steps, offer
// rule and placement are tested without the UI (model.test.ts).

import type { TourState } from "../../core/types";
import type { MessageKey } from "../../i18n";
import type { HelpTopicId } from "../help/topics";

export interface TourStep {
  readonly id: string;
  /**
   * `data-testid` of the element the step highlights; `null` for a step in the middle of the
   * window. A target missing in the current layout (no sidebar in the narrow panel) shows the
   * step in the middle too, so no step is ever lost.
   */
  readonly target: string | null;
  readonly title: MessageKey;
  readonly text: MessageKey;
  /** The help topic that says more; every step has one. */
  readonly topic: HelpTopicId;
  /** Only in orchestrator mode, where the element exists (the chat tab). */
  readonly orchestratorOnly?: boolean;
  /**
   * The text in direct mode, where `text` would name what only the orchestrator has (the chat,
   * the autopilot switch, sessions and workers).
   */
  readonly directText?: MessageKey;
}

/** All steps in tour order: what each place is for, then the recommended daily flow. */
export const TOUR_STEPS: readonly TourStep[] = [
  {
    id: "welcome",
    target: null,
    title: "tour.welcomeTitle",
    text: "tour.welcomeText",
    directText: "tour.welcomeTextDirect",
    topic: "intro",
  },
  {
    // The start page leads the navigation; the wordmark in the header leads there too.
    id: "home",
    target: "shell-tab-home",
    title: "overview.title",
    text: "tour.homeText",
    topic: "overview",
  },
  {
    id: "board",
    target: "shell-tab-dashboard",
    title: "shell.tabDashboard",
    text: "tour.boardText",
    directText: "tour.boardTextDirect",
    topic: "board",
  },
  {
    id: "questions",
    target: "shell-tab-questions",
    title: "shell.tabQuestions",
    text: "tour.questionsText",
    topic: "questions",
  },
  {
    id: "chat",
    target: "shell-tab-chat",
    title: "shell.tabChat",
    text: "tour.chatText",
    topic: "chat",
    orchestratorOnly: true,
  },
  {
    id: "repos",
    target: "sidebar",
    title: "overview.side",
    text: "tour.reposText",
    directText: "tour.reposTextDirect",
    topic: "repos",
  },
  {
    id: "status",
    target: "shell-status",
    title: "health.title",
    text: "tour.statusText",
    topic: "status",
  },
  {
    id: "settings",
    target: "shell-settings",
    title: "shell.settings",
    text: "tour.settingsText",
    topic: "settings",
  },
  {
    id: "daily",
    target: "help-button",
    title: "tour.dailyTitle",
    text: "tour.dailyText",
    directText: "tour.dailyTextDirect",
    topic: "daily",
  },
];

/**
 * The steps of this mode: direct mode has no chat tab, so its step is left out, and the others
 * show their direct-mode text where they have one.
 */
export function tourSteps(orchestrator: boolean): readonly TourStep[] {
  if (orchestrator) return TOUR_STEPS;
  return TOUR_STEPS.filter((step) => step.orchestratorOnly !== true).map((step) =>
    step.directText === undefined ? step : { ...step, text: step.directText },
  );
}

/** Index after `index`, or `null` once the last step is done. */
export function nextStep(index: number, count: number): number | null {
  return index + 1 < count ? index + 1 : null;
}

/** Index before `index`; the first step stays. */
export function previousStep(index: number): number {
  return Math.max(0, index - 1);
}

/**
 * Stored tour state once an onboarding run has finished: a full run (not the account-only run after
 * all accounts were removed) marks the tour as to be offered, unless it was seen already.
 */
export function tourAfterOnboarding(
  current: TourState | null | undefined,
  fullRun: boolean,
): TourState | null {
  if (current === "seen") return "seen";
  return fullRun ? "pending" : (current ?? null);
}

/**
 * Whether the pending tour starts now: only over a main view (the setup assistant after an
 * orchestrator onboarding comes first, the tour follows when it is left) and with no dialog open.
 */
export function shouldOffer(
  tour: TourState | null | undefined,
  onPage: boolean,
  dialogOpen: boolean,
): boolean {
  return tour === "pending" && !onPage && !dialogOpen;
}

export interface Rect {
  readonly top: number;
  readonly left: number;
  readonly width: number;
  readonly height: number;
}

export interface Size {
  readonly width: number;
  readonly height: number;
}

export type Side = "below" | "above" | "end" | "start" | "center";

/** Gap between the highlighted element and the bubble, and the bubble's distance to the edges. */
const GAP = 12;
const EDGE = 8;

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), Math.max(min, max));
}

/**
 * Where the bubble goes next to `target`: the first side in `order` where it fits whole inside the
 * window, centred on the target along that side and kept off the edges. `end` and `start` follow the
 * writing direction. Without a target, or when no side fits, it sits in the middle.
 */
export function placeBubble(
  target: Rect | null,
  bubble: Size,
  view: Size,
  rtl: boolean,
  order: readonly Exclude<Side, "center">[] = ["below", "end", "above", "start"],
): { readonly side: Side; readonly top: number; readonly left: number } {
  const middle = {
    side: "center" as const,
    top: Math.max(EDGE, (view.height - bubble.height) / 2),
    left: Math.max(EDGE, (view.width - bubble.width) / 2),
  };
  if (target === null) return middle;
  const centredLeft = clamp(
    target.left + target.width / 2 - bubble.width / 2,
    EDGE,
    view.width - bubble.width - EDGE,
  );
  const centredTop = clamp(
    target.top + target.height / 2 - bubble.height / 2,
    EDGE,
    view.height - bubble.height - EDGE,
  );
  const right = target.left + target.width + GAP;
  const left = target.left - GAP - bubble.width;
  for (const side of order) {
    const physical =
      side === "end"
        ? rtl
          ? "left"
          : "right"
        : side === "start"
          ? rtl
            ? "right"
            : "left"
          : side;
    if (physical === "below") {
      const top = target.top + target.height + GAP;
      if (top + bubble.height <= view.height - EDGE) return { side, top, left: centredLeft };
    } else if (physical === "above") {
      const top = target.top - GAP - bubble.height;
      if (top >= EDGE) return { side, top, left: centredLeft };
    } else if (physical === "right") {
      if (right + bubble.width <= view.width - EDGE) return { side, top: centredTop, left: right };
    } else if (left >= EDGE) {
      return { side, top: centredTop, left };
    }
  }
  return middle;
}
