// The status page in short for a paired phone (#2115): the same lines, states, reasons and key
// figures as the page in the window, worded in every language of the phone, so the phone says
// exactly what the desktop says. Only read: the steps that fix a problem stay in the window, the
// phone says in one sentence what to do at the computer. `DesktopStatus` in
// crates/core/src/mobile/status.rs reads it; `usePhoneStatus` sends it. Pure, so it is tested
// without the app.

import type { ServiceProcess } from "../../core/api";
import type { DispatcherStatus } from "../../core/types";
import { formatCount, inLanguage, LANGS, t, tp, type Lang } from "../../i18n";
import type { DayTotals } from "./history";
import type { Health, HealthState } from "./model";
import { statusRows, statusSummary, type StatusRow, type Summary } from "./page";
import { ACTION_TEXT, noteText, ROW_NAMES, STATE_TEXT, summaryText } from "./pageTexts";
import { lastErrorText, subjectText } from "./partTexts";

interface RowTexts {
  readonly name: string;
  readonly state: string;
  readonly reason?: string;
  readonly todo?: string;
}

interface FigureTexts {
  readonly label: string;
  readonly value: string;
  readonly hint: string;
}

interface StatusTexts {
  readonly summary: string;
  readonly rows: Readonly<Record<string, RowTexts>>;
  readonly figures: Readonly<Record<string, FigureTexts>>;
}

/** `DesktopStatus` in crates/core/src/mobile/status.rs. */
export interface PhoneStatus {
  /** Epoch ms of the read the page shows; `null` before the first one finished. */
  readonly read_at: number | null;
  readonly summary: Summary["kind"];
  /** How many parts need the person. */
  readonly count: number;
  readonly rows: readonly {
    readonly id: string;
    readonly state: HealthState;
    readonly restarting: boolean;
  }[];
  readonly figures: readonly { readonly id: string; readonly value: number }[];
  readonly texts: Readonly<Record<Lang, StatusTexts>>;
}

/** What the page is built from: what the window's status page reads. */
export interface PhoneStatusInput {
  readonly health: Health;
  readonly services: readonly ServiceProcess[] | null;
  readonly orchestrator: boolean | null;
  readonly dispatcher: DispatcherStatus | null;
  /** The services' last day; `null` while no service wrote a record. */
  readonly day: { readonly classifier: DayTotals; readonly dispatcher: DayTotals } | null;
  readonly readAt: number | null;
  readonly accounts: readonly {
    readonly id: string;
    readonly label: string;
    readonly base_url: string;
  }[];
}

/**
 * A line's words in the current language: its name and state, why it does not run as the
 * window's line says it, and with a problem what to do at the computer. A step's last activity is
 * left out: it names an age that changes with every read, the phone shows its state.
 */
function rowTexts(row: StatusRow, accounts: PhoneStatusInput["accounts"]): RowTexts {
  const name = t(ROW_NAMES[row.id]);
  const state = t(row.restarting ? "quit.stateRestarting" : STATE_TEXT[row.state]);
  if (row.servicesStopped) return { name, state, reason: t("health.servicesStopped") };
  const part = row.part;
  const error = part?.lastError ?? null;
  if (error !== null) {
    const subject = error.subject === null ? "" : ` (${subjectText(error.subject, accounts)})`;
    return {
      name,
      state,
      reason: `${lastErrorText(error)}${subject}`,
      todo: t("health.phoneTodo", { action: t(ACTION_TEXT[error.action.kind]) }),
    };
  }
  const note = part?.note ?? null;
  if (note !== null && note.kind !== "step_activity")
    return { name, state, reason: noteText(note) };
  return { name, state };
}

/** The key figures the window's page shows that the desktop knows, in the current language. */
function figures(input: PhoneStatusInput): { id: string; value: number; texts: FigureTexts }[] {
  const { orchestrator, dispatcher, day } = input;
  const list: { id: string; value: number; texts: FigureTexts }[] = [];
  if (orchestrator === true && dispatcher !== null) {
    list.push({
      id: "workers",
      value: dispatcher.workers,
      texts: {
        label: t("health.figureWorkers"),
        value: `${formatCount(dispatcher.workers)} ${t("health.figureWorkersOf", {
          max: formatCount(dispatcher.max_workers),
        })}`,
        hint:
          dispatcher.queued > 0
            ? tp("health.figureQueue", dispatcher.queued)
            : t("health.figureQueueEmpty"),
      },
    });
  }
  if (orchestrator === true && day !== null) {
    list.push({
      id: "starts",
      value: day.dispatcher.starts,
      texts: {
        label: t("health.figureStarts"),
        value: formatCount(day.dispatcher.starts),
        hint:
          day.dispatcher.refused > 0
            ? tp("health.figureRefused", day.dispatcher.refused)
            : t("health.figureRefusedNone"),
      },
    });
  }
  if (day !== null) {
    const errors = day.classifier.errors + day.dispatcher.errors;
    list.push({
      id: "errors",
      value: errors,
      texts: {
        label: t("health.figureErrors"),
        value: formatCount(errors),
        hint: t("health.figureErrorsHint"),
      },
    });
  }
  return list;
}

/** The page for the phone, worded in every language of the phone. */
export function phoneStatus(input: PhoneStatusInput): PhoneStatus {
  const rows = statusRows(input.health, input.services, input.orchestrator);
  const summary = statusSummary(input.health, rows);
  const texts = Object.fromEntries(
    LANGS.map((language) =>
      inLanguage(language, () => {
        const shown = figures(input);
        return [
          language,
          {
            summary: summaryText(summary),
            rows: Object.fromEntries(rows.map((row) => [row.id, rowTexts(row, input.accounts)])),
            figures: Object.fromEntries(shown.map((figure) => [figure.id, figure.texts])),
          },
        ];
      }),
    ),
  ) as Record<Lang, StatusTexts>;
  return {
    read_at: input.readAt,
    summary: summary.kind,
    count: summary.kind === "needs" ? summary.count : 0,
    rows: rows.map((row) => ({ id: row.id, state: row.state, restarting: row.restarting })),
    figures: figures(input).map(({ id, value }) => ({ id, value })),
    texts,
  };
}

/** What a change of the page is: everything but the time of its read. */
export function phoneStatusKey(status: PhoneStatus): string {
  return JSON.stringify({ ...status, read_at: null });
}
