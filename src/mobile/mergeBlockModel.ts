// The phone's cards of merges held back (#3032): the same cards, causes and buttons as the
// desktop's "Asked of me" (src/views/questions/mergeBlockModel.ts), in the same words. Pure logic.

import type { MessageKey } from "../i18n";
import {
  canRetry,
  causeLine,
  fineLines,
  hintLine,
  linksSetting,
  messageLine,
  promiseActions,
  promiseLines,
  pullUrl,
  retryTexts,
  triedLine,
  waitingBlocks,
  type Line,
} from "../views/questions/mergeBlockModel";
import type { MergeBlockAction, PhoneMergeBlock } from "./client";
import { mergeText, type MergeBlockTextKey } from "./texts";

/** The cards of a sync reply; none from a desktop that does not offer them. */
export function mergeBlockCards(
  cards: readonly PhoneMergeBlock[] | undefined,
  offered: boolean,
): readonly PhoneMergeBlock[] {
  return offered ? waitingBlocks(cards ?? []) : [];
}

/** A stable key of one card. */
export function cardKey(card: PhoneMergeBlock): string {
  return `${card.account}|${card.repo}|${String(card.pull)}`;
}

/** The desktop's key (`mergeBlocks.rerun`) as the phone's table holds it (`rerun`). */
function textKey(key: MessageKey): MergeBlockTextKey {
  return key.replace(/^mergeBlocks\./, "") as MergeBlockTextKey;
}

/** One line of a card in the phone's language. */
export function lineText(line: Line): string {
  return mergeText(textKey(line.key), line.vars);
}

/** What holds the merge: the cause, the promises, what was tried and the forge's answer. */
export function cardLines(card: PhoneMergeBlock): readonly Line[] {
  const tried = triedLine(card);
  const said = messageLine(card);
  return [
    causeLine(card),
    ...promiseLines(card),
    ...(tried === null ? [] : [tried]),
    ...fineLines(card),
    ...(said === null ? [] : [said]),
    hintLine(card),
  ];
}

/** One button of a card and the note once the request is on its way. */
export interface CardAction {
  readonly action: MergeBlockAction;
  readonly label: string;
  readonly requested: string;
}

/**
 * The card's buttons, as the desktop's: "Run the check" and "Merge anyway" for a merge held for
 * promises (once the card knows its head), "Try again" or "Start the check again" where nothing in
 * the settings was found wrong. "Allow the merge account" stays on the desktop, which needs the
 * person's own account with admin rights.
 */
export function cardActions(card: PhoneMergeBlock): readonly CardAction[] {
  if (promiseActions(card)) {
    return [
      {
        action: "rerun",
        label: mergeText("promiseRerun"),
        requested: mergeText("promiseRequested"),
      },
      {
        action: "waive",
        label: mergeText("promiseWaive"),
        requested: mergeText("promiseRequested"),
      },
    ];
  }
  if (!canRetry(card)) return [];
  const texts = retryTexts(card);
  return [
    {
      action: "retry",
      label: mergeText(textKey(texts.label)),
      requested: mergeText(textKey(texts.requested)),
    },
  ];
}

/** The pull request and, where a setting is at fault, that setting on the forge. */
export function cardLinks(card: PhoneMergeBlock): {
  readonly pull: string | null;
  readonly setting: string | null;
} {
  const setting = card.block.settings_url;
  return {
    pull: pullUrl(card),
    setting: linksSetting(card) && setting !== "" ? setting : null,
  };
}
