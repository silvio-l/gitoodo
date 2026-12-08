import { useRef, type KeyboardEvent } from "react";
import { CounterPill } from "./CounterPill";
import { Icon, type IconName } from "./Icon";
import "./Tabs.css";

export interface TabItem<Id extends string> {
  readonly id: Id;
  readonly label: string;
  /** Magenta counter; `null` = still loading (empty pill), `undefined` = no counter. */
  readonly count?: number | null;
  readonly testId: string;
  /** Shown beside the label where the list stands vertically (rail, sidebar); decorative. */
  readonly icon?: IconName;
}

/**
 * Index the key moves to from `index`, wrapping at both ends; `null` for other keys.
 * Right-to-left the row is mirrored, so Left moves on and Right moves back, as the eye
 * reads it (#1216); Up and Down keep the list order.
 */
export function tabTarget(key: string, index: number, last: number, rtl: boolean): number | null {
  const forward = key === (rtl ? "ArrowLeft" : "ArrowRight") || key === "ArrowDown";
  const back = key === (rtl ? "ArrowRight" : "ArrowLeft") || key === "ArrowUp";
  if (forward) return index === last ? 0 : index + 1;
  if (back) return index === 0 ? last : index - 1;
  if (key === "Home") return 0;
  if (key === "End") return last;
  return null;
}

/**
 * WAI-ARIA tab list with automatic activation: arrow keys, Home and End move and select.
 * The selected tab carries the teal tray underline. `selected` may be `null` (detail, settings).
 * Vertical lists (rail, sidebar) take the same keys: both arrow pairs move in every orientation,
 * so keyboard use is identical in every size class.
 */
export function Tabs<Id extends string>({
  items,
  selected,
  onSelect,
  label,
  panelId,
  testId,
  orientation = "horizontal",
}: {
  readonly items: readonly TabItem<Id>[];
  readonly selected: Id | null;
  readonly onSelect: (id: Id) => void;
  readonly label: string;
  readonly panelId: string;
  readonly testId: string;
  readonly orientation?: "horizontal" | "vertical";
}) {
  const refs = useRef(new Map<Id, HTMLButtonElement>());
  const focusable = selected ?? items[0]?.id;

  function onKeyDown(event: KeyboardEvent, index: number) {
    const target = tabTarget(
      event.key,
      index,
      items.length - 1,
      document.documentElement.dir === "rtl",
    );
    const item = target === null ? undefined : items[target];
    if (item === undefined) return;
    event.preventDefault();
    onSelect(item.id);
    refs.current.get(item.id)?.focus();
  }

  return (
    <div
      className={`tabs tabs--${orientation}`}
      role="tablist"
      aria-label={label}
      aria-orientation={orientation}
      data-testid={testId}
    >
      {items.map((item, index) => {
        const isSelected = item.id === selected;
        return (
          <button
            key={item.id}
            ref={(node) => {
              if (node === null) refs.current.delete(item.id);
              else refs.current.set(item.id, node);
            }}
            type="button"
            role="tab"
            id={`tab-${item.id}`}
            className={`tabs__tab${isSelected ? " tabs__tab--selected" : ""}`}
            aria-selected={isSelected}
            aria-controls={isSelected ? panelId : undefined}
            tabIndex={item.id === focusable ? 0 : -1}
            onClick={() => {
              onSelect(item.id);
            }}
            onKeyDown={(event) => {
              onKeyDown(event, index);
            }}
            data-testid={item.testId}
          >
            {item.icon !== undefined && (
              <span className="tabs__icon">
                <Icon name={item.icon} />
              </span>
            )}
            <span className="tabs__label">{item.label}</span>
            {item.count !== undefined && <CounterPill count={item.count} />}
          </button>
        );
      })}
    </div>
  );
}
