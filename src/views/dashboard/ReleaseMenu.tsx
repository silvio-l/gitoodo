// The menus at the end of a release node (#1499, release tree): "▷" chooses what the autopilot
// works on in the repository (#1442: the next release, one release, or all issues), "…" holds
// what the release offers: issues added, "Release abschließen", the release session,
// "Bearbeiten …", "Datum verschieben" when it is overdue, "Schließen …", "Release entfernen …".
// Every node of the tree carries both at the same place, so the actions line up.

import {
  useEffect,
  useId,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import type { PlannedRelease, ReleaseFocus, ReleaseFocusChoice } from "../../core/types";
import { t } from "../../i18n";
import { Icon, type IconName } from "../../ui/Icon";
import { WorkingMark } from "../../ui/WorkingMark";
import { moveFocus } from "../help/model";
import { dueState } from "./releaseChip";
import { focusOptions, focusValue } from "./releaseFocus";
import "./ReleaseMenu.css";

/** One action of a menu. */
export interface MenuEntry {
  readonly key: string;
  readonly label: string;
  /** An icon before the label (the repository view's "More", #2368). */
  readonly icon?: IconName | undefined;
  readonly action: () => void;
}

/** A radio group at the end of a menu: the autopilot's choice. */
interface MenuChoice {
  readonly heading: string;
  readonly options: readonly { readonly value: string; readonly label: string }[];
  readonly current: string;
  readonly onChoose: (value: string) => void;
}

function menuItems(root: HTMLElement | null): HTMLElement[] {
  return [...(root?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? [])];
}

/** The menu's widest size in px (`max-inline-size` in ReleaseMenu.css). */
const MENU_WIDTH = 360;

/**
 * Where the menu opens: under the button, from its start edge, or from its end edge when it would
 * not fit; above it near the window's bottom.
 */
function placeOf(button: HTMLElement): CSSProperties {
  const rect = button.getBoundingClientRect();
  const rtl = getComputedStyle(button).direction === "rtl";
  const below = window.innerHeight - rect.bottom > 280;
  const vertical = below ? { top: rect.bottom + 4 } : { bottom: window.innerHeight - rect.top + 4 };
  const fromStart = rtl ? rect.right >= MENU_WIDTH : window.innerWidth - rect.left >= MENU_WIDTH;
  const left = { left: rect.left };
  const right = { right: window.innerWidth - rect.right };
  const horizontal = rtl ? (fromStart ? right : left) : fromStart ? left : right;
  return { ...vertical, ...horizontal };
}

/** A button that opens a menu of `entries` and, below them, an optional choice. */
export function MenuButton({
  entries,
  choice,
  testId,
  buttonClass,
  buttonLabel,
  buttonTitle,
  pressed,
  children,
}: {
  readonly entries: readonly MenuEntry[];
  readonly choice?: MenuChoice | undefined;
  readonly testId: string;
  readonly buttonClass: string;
  readonly buttonLabel: string;
  readonly buttonTitle?: string | undefined;
  /** Marks the button (the release the autopilot works on). */
  readonly pressed?: boolean | undefined;
  /** What the button shows. */
  readonly children: ReactNode;
}) {
  const menuId = useId();
  const [open, setOpen] = useState(false);
  const [place, setPlace] = useState<CSSProperties>({});
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return undefined;
    menuItems(menu.current)[0]?.focus();
    const onPointer = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (menu.current?.contains(target) === true || button.current?.contains(target) === true) {
        return;
      }
      setOpen(false);
    };
    const onResize = () => {
      setOpen(false);
    };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("pointerdown", onPointer);
      window.removeEventListener("resize", onResize);
    };
  }, [open]);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) button.current?.focus();
  };

  const onMenuKey = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    // The tree around it must not also move or toggle.
    event.stopPropagation();
    if (event.key === "Escape") {
      event.preventDefault();
      close(true);
      return;
    }
    if (event.key === "Tab") {
      close(false);
      return;
    }
    const list = menuItems(menu.current);
    const index = list.findIndex((item) => item === document.activeElement);
    const next = moveFocus(event.key, index, list.length);
    if (next === null) return;
    event.preventDefault();
    list[next]?.focus();
  };

  return (
    <span className="release-menu">
      <button
        ref={button}
        type="button"
        className={buttonClass}
        aria-label={buttonLabel}
        title={buttonTitle}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        data-pressed={pressed === true ? "true" : undefined}
        onClick={() => {
          if (!open && button.current !== null) setPlace(placeOf(button.current));
          setOpen((was) => !was);
        }}
        onKeyDown={(event) => {
          if (event.key !== "ArrowDown" || open) return;
          event.preventDefault();
          event.stopPropagation();
          if (button.current !== null) setPlace(placeOf(button.current));
          setOpen(true);
        }}
        data-testid={testId}
      >
        {children}
      </button>
      {open && (
        <div
          ref={menu}
          id={menuId}
          role="menu"
          aria-label={buttonLabel}
          className="release-menu__list"
          style={place}
          onKeyDown={onMenuKey}
          data-testid={`${testId}-menu`}
        >
          {entries.map((entry) => (
            <button
              key={entry.key}
              type="button"
              role="menuitem"
              tabIndex={-1}
              className="release-menu__item"
              onClick={() => {
                close(true);
                entry.action();
              }}
              data-testid={`${testId}-${entry.key}`}
            >
              {entry.icon !== undefined && (
                <span className="release-menu__icon" aria-hidden="true">
                  <Icon name={entry.icon} />
                </span>
              )}
              {entry.label}
            </button>
          ))}
          {choice !== undefined && (
            <>
              {entries.length > 0 && <div className="release-menu__sep" role="separator" />}
              <div role="group" aria-labelledby={`${menuId}-choice`}>
                <div className="release-menu__heading" id={`${menuId}-choice`}>
                  {choice.heading}
                </div>
                {choice.options.map((o) => (
                  <button
                    key={o.value}
                    type="button"
                    role="menuitemradio"
                    aria-checked={o.value === choice.current}
                    tabIndex={-1}
                    className="release-menu__item release-menu__radio"
                    onClick={() => {
                      close(true);
                      choice.onChoose(o.value);
                    }}
                    data-testid={`${testId}-${o.value.replace(":", "-")}`}
                  >
                    <span className="release-menu__check" aria-hidden="true">
                      {o.value === choice.current && <Icon name="check" />}
                    </span>
                    <bdi>{o.label}</bdi>
                  </button>
                ))}
              </div>
            </>
          )}
        </div>
      )}
    </span>
  );
}

/**
 * "▷": what the autopilot works on in the repository, the same choice on every node of it. Marked
 * on the node it works on; turning while a choice is saved (#1512).
 */
export function FocusMenu({
  releases,
  focus,
  here,
  saving,
  onFocus,
  label,
  testId,
}: {
  /** The repo's open releases, next first: the autopilot's choices. */
  readonly releases: readonly PlannedRelease[];
  readonly focus: ReleaseFocus | undefined;
  /** The autopilot works on this node. */
  readonly here: boolean;
  readonly saving: boolean;
  /** The choice with its text; the view stores it and shows it at once (#1512). */
  readonly onFocus: (choice: ReleaseFocusChoice, label: string) => void;
  readonly label: string;
  readonly testId: string;
}) {
  const current: ReleaseFocusChoice = focus?.choice ?? { kind: "next" };
  const options = focusOptions(releases, current);
  const value = focusValue(current);
  return (
    <MenuButton
      entries={[]}
      choice={{
        heading: t("releaseMenu.autopilot"),
        options,
        current: value,
        onChoose: (chosen) => {
          const option = options.find((o) => o.value === chosen);
          if (option === undefined || chosen === value) return;
          onFocus(option.choice, option.label);
        },
      }}
      testId={testId}
      buttonClass="release-row__icon-button release-focus-button"
      buttonLabel={label}
      buttonTitle={here ? t("releaseMenu.autopilotHere") : t("releaseFocus.hint")}
      pressed={here}
    >
      {saving ? <WorkingMark /> : <Icon name="play" />}
    </MenuButton>
  );
}

/** What a release's "…" runs; the panel opens the dialogs. */
export interface ReleaseMenuActions {
  readonly onAdd: () => void;
  readonly onComplete: () => void;
  readonly onSession: () => void;
  readonly onEdit: (moveDate: boolean) => void;
  readonly onClose: () => void;
  readonly onRemove: () => void;
}

/**
 * The entries of a release's "…": issues in, "Release abschließen" and its session first, then the
 * release itself; "Datum verschieben" once its date has passed. `session` is `false` while one
 * runs, which the row shows on its own.
 */
export function releaseEntries(
  release: Pick<PlannedRelease, "due">,
  actions: ReleaseMenuActions,
  now: Date,
  session: boolean,
): readonly MenuEntry[] {
  const overdue = dueState(release.due, now).kind === "overdue";
  return [
    { key: "add", label: t("releasePlan.add"), action: actions.onAdd },
    { key: "complete", label: t("releaseRun.complete"), action: actions.onComplete },
    ...(session
      ? [{ key: "session", label: t("releaseRun.session"), action: actions.onSession }]
      : []),
    ...(overdue
      ? [
          {
            key: "move",
            label: t("releaseMenu.moveDate"),
            action: () => {
              actions.onEdit(true);
            },
          },
        ]
      : []),
    {
      key: "edit",
      label: t("releaseMenu.edit"),
      action: () => {
        actions.onEdit(false);
      },
    },
    { key: "close", label: t("releaseMenu.close"), action: actions.onClose },
    { key: "remove", label: t("releaseRemove.action"), action: actions.onRemove },
  ];
}

/** "…" at the end of a node: the entries it is given. */
export function MoreMenu({
  entries,
  label,
  title,
  testId,
}: {
  readonly entries: readonly MenuEntry[];
  readonly label: string;
  /** The tooltip; a release says where it is stored. */
  readonly title?: string | undefined;
  readonly testId: string;
}) {
  return (
    <MenuButton
      entries={entries}
      testId={testId}
      buttonClass="release-row__icon-button"
      buttonLabel={label}
      buttonTitle={title}
    >
      <Icon name="more" />
    </MenuButton>
  );
}
