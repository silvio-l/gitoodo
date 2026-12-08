// "Zurückgestellt" (#1065): the snoozed questions stay findable at the end of "Fragen an mich",
// folded behind one quiet line, each with its wake-up time and "Wieder anzeigen".

import { useMemo, useRef, useState } from "react";
import type { SnapshotEvent } from "../../core/types";
import { formatSoon, t } from "../../i18n";
import { useAnswered } from "../../state/answered";
import { unsnoozeQuestionOf } from "../../shell/trayActions";
import { Icon } from "../../ui/Icon";
import { focusWhenShown } from "./snoozeFocus";
import { snoozedItems } from "./snoozed";

export function SnoozedList({
  snapshots,
  now,
}: {
  readonly snapshots: readonly SnapshotEvent[];
  readonly now: number;
}) {
  const items = useMemo(() => snoozedItems(snapshots, now), [snapshots, now]);
  const [open, setOpen] = useState(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const { notify } = useAnswered();
  if (items.length === 0) return null;
  return (
    <section
      className="questions-others questions-snoozed"
      aria-label={t("questions.snoozedTitle")}
      data-testid="questions-snoozed"
    >
      <button
        ref={toggle}
        type="button"
        className="questions-others__toggle"
        aria-expanded={open}
        aria-controls="questions-snoozed-list"
        onClick={() => {
          setOpen((v) => !v);
        }}
        data-testid="questions-snoozed-toggle"
      >
        <Icon name="chevron" />
        {open ? t("questions.snoozedHide") : t("questions.snoozedShow", { count: items.length })}
      </button>
      {open && (
        <ul ref={list} className="questions-snoozed__list" id="questions-snoozed-list">
          {items.map(({ account, entry }) => {
            const id = `${account}-${entry.repo}-${String(entry.number)}`;
            const time = formatSoon(entry.until * 1000, now);
            return (
              <li
                key={id}
                className="questions-snoozed__row"
                data-testid={`questions-snoozed-row-${id}`}
              >
                <span className="questions-snoozed__text">
                  <span className="questions-snoozed__title" dir="auto">
                    {entry.title}
                  </span>
                  <span className="questions-snoozed__meta">
                    {entry.repo} #{entry.number} · {t("questions.snoozedUntil", { time })}
                  </span>
                </span>
                <button
                  type="button"
                  className="questions-snoozed__wake"
                  aria-label={t("questions.snoozedWakeOf", { title: entry.title })}
                  onClick={(event) => {
                    // The row leaves this list: the focus goes on to the next "Wieder anzeigen".
                    // The last one takes the whole section with it, so the focus follows the
                    // question back into the list instead of falling to the document.
                    const buttons = [
                      ...(list.current?.querySelectorAll<HTMLButtonElement>(
                        ".questions-snoozed__wake",
                      ) ?? []),
                    ];
                    const index = buttons.indexOf(event.currentTarget);
                    const next = buttons[index + 1] ?? buttons[index - 1];
                    (next ?? toggle.current)?.focus();
                    unsnoozeQuestionOf(account, entry).then(
                      () => {
                        notify(t("questions.unsnoozed"));
                        if (next === undefined) {
                          focusWhenShown(() =>
                            document.querySelector<HTMLElement>(
                              `[data-testid="questions-row-${id}"]`,
                            ),
                          );
                        }
                      },
                      () => {
                        notify(t("questions.unsnoozeFailed"));
                      },
                    );
                  }}
                  data-testid={`questions-snoozed-wake-${id}`}
                >
                  {t("questions.snoozedWake")}
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
