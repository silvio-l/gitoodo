import {
  Fragment,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { setHelpMenu, subscribe } from "../../core/api";
import type { NativeHelpMenu } from "../../core/types";
import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { isTypingTarget, matchShortcut, SHORTCUTS } from "../../ui/shortcuts";
import { entryById, HELP_LABELS, moveFocus, nativeHelpMenu, type HelpEntry } from "./model";
import { useHelp } from "./useHelp";
import "./HelpMenu.css";

function menuItems(root: HTMLElement | null): HTMLElement[] {
  return [...(root?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
}

/**
 * "Hilfe & Feedback" (#203): the "?" button at the footer's trailing end opens a menu above it;
 * Cmd-? (macOS) and F1 (Windows) open it from anywhere in the window. Full keyboard operation:
 * arrows, Home/End, Enter, Escape returns focus to the button. Always mounted, so it also keeps
 * the native macOS Help menu in step with the same entries and runs its clicks (#212).
 */
export function HelpMenu() {
  const [open, setOpen] = useState(false);
  const [failed, setFailed] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const { groups, mac, activate: run } = useHelp();

  const runEntry = (entry: HelpEntry) => {
    void run(entry).then((opened) => {
      setFailed(!opened);
    });
  };

  // The native Help menu shows the same groups in the UI language; pushed only on a change.
  // This plain-character shortcut remains scoped to the webview, so typing is unaffected.
  const sheetHint = SHORTCUTS["help.sheet"].chords.map(({ key }) => key).join(" / ");
  const native = JSON.stringify(
    nativeHelpMenu(t("help.menuTitle"), groups, (id) =>
      id === "shortcuts" ? `${t(HELP_LABELS[id])} (${sheetHint})` : t(HELP_LABELS[id]),
    ),
  );
  useEffect(() => {
    setHelpMenu(JSON.parse(native) as NativeHelpMenu).catch(() => undefined);
  }, [native]);

  // A click in the native Help menu names the entry; the current groups decide what it runs.
  const latest = useRef({ groups, run: runEntry });
  useEffect(() => {
    latest.current = { groups, run: runEntry };
  });
  useEffect(
    () =>
      subscribe("help-menu", (id) => {
        const entry = entryById(latest.current.groups, id);
        if (entry) latest.current.run(entry);
      }),
    [],
  );

  // Cmd-? / F1 toggle the menu from anywhere, also while typing (neither types a character).
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const typing = isTypingTarget(event.target);
      if (matchShortcut(event, "help", { mac, typing }) === null) return;
      event.preventDefault();
      setOpen((wasOpen) => !wasOpen);
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [mac]);

  // The menu opens towards the inline start from the button at the footer's end. Where the footer
  // wrapped the button to the start of a second line, it ran out of the window and most entries
  // were unreadable (#1161); then it opens towards the end instead.
  // A resize can wrap the footer while the menu is open, so it is placed again then.
  useLayoutEffect(() => {
    const el = menu.current;
    if (!open || el === null) return;
    const place = () => {
      delete el.dataset["align"];
      const box = el.getBoundingClientRect();
      if (box.left < 0 || box.right > window.innerWidth) el.dataset["align"] = "start";
    };
    place();
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("resize", place);
    };
  }, [open]);

  // Focus the first entry on open; a click outside closes.
  useEffect(() => {
    if (!open) return;
    menuItems(menu.current)[0]?.focus();
    const onPointer = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (menu.current?.contains(target) === true || button.current?.contains(target) === true) {
        return;
      }
      setOpen(false);
    };
    window.addEventListener("pointerdown", onPointer);
    return () => {
      window.removeEventListener("pointerdown", onPointer);
    };
  }, [open]);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) button.current?.focus();
  };

  const activate = (entry: HelpEntry) => {
    close(true);
    runEntry(entry);
  };

  const onMenuKey = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      // Handled here, so the shell does not also leave the settings page.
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

  const title = t("help.title");
  return (
    <div className="help">
      <button
        ref={button}
        type="button"
        className="help__button"
        aria-label={title}
        title={title}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? "help-menu" : undefined}
        onClick={() => {
          setFailed(false);
          setOpen((wasOpen) => !wasOpen);
        }}
        data-testid="help-button"
      >
        <Icon name="help" />
      </button>
      {failed && !open && (
        <span className="help__failed" role="status" data-testid="help-failed">
          {t("help.failed")}
        </span>
      )}
      {open && (
        <div
          ref={menu}
          id="help-menu"
          className="help__menu"
          role="menu"
          aria-label={title}
          tabIndex={-1}
          onKeyDown={onMenuKey}
          data-testid="help-menu"
        >
          {groups.map((group, index) => (
            <Fragment key={group.id}>
              {index > 0 && <div className="help__separator" role="separator" />}
              <div
                className="help__group"
                role="group"
                aria-label={group.id === "contact" ? t("help.groupContact") : undefined}
                data-testid={`help-group-${group.id}`}
              >
                {group.id === "contact" && (
                  <div className="help__heading" aria-hidden="true">
                    {t("help.groupContact")}
                  </div>
                )}
                {group.entries.map((entry) => (
                  <button
                    key={entry.id}
                    type="button"
                    className="help__item"
                    role="menuitem"
                    tabIndex={-1}
                    title={entry.kind === "link" ? t("help.opensBrowser") : undefined}
                    onClick={() => {
                      activate(entry);
                    }}
                    data-testid={`help-item-${entry.id}`}
                  >
                    <span className="help__label">{t(HELP_LABELS[entry.id])}</span>
                    {entry.kind === "link" && (
                      <span className="help__external">
                        <Icon name="external" />
                        <span className="visually-hidden">{t("help.opensBrowser")}</span>
                      </span>
                    )}
                  </button>
                ))}
              </div>
            </Fragment>
          ))}
        </div>
      )}
    </div>
  );
}
