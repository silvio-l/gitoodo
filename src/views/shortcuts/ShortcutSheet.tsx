import { searchInputProps } from "../../ui/searchInput";
import {
  createContext,
  Fragment,
  use,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { getSettings, saveSettings } from "../../core/api";
import type { Settings } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import {
  isTypingTarget,
  matchShortcut,
  setSingleKeyShortcuts,
  type ShortcutGroup,
} from "../../ui/shortcuts";
import { useSingleKeys } from "../../ui/useSingleKeys";
import { guessMac, loadVariant } from "../help/variant";
import { APP_TOGGLE, filterSheet, shortcutSheet, type SheetRowId, type SheetText } from "./model";
import "../settings/Settings.css";
import "./ShortcutSheet.css";

const GROUP_TEXT = {
  general: "shortcuts.groupGeneral",
  tabs: "shortcuts.groupTabs",
  lists: "shortcuts.groupLists",
  sidebar: "shortcuts.groupSidebar",
  search: "shortcuts.groupSearch",
  question: "shortcuts.groupQuestion",
  session: "shortcuts.groupSession",
} as const satisfies Readonly<Record<ShortcutGroup, MessageKey>>;

const ROW_TEXT = {
  [APP_TOGGLE]: "shortcuts.appToggle",
  "help.sheet": "shortcuts.helpSheet",
  "help.menu": "shortcuts.helpMenu",
  "palette.open": "shortcuts.paletteOpen",
  "window.detach": "shortcuts.windowDetach",
  "agent.session": "shortcuts.agentSession",
  "halt.toggle": "shortcuts.haltToggle",
  "settings.open": "shortcuts.settingsOpen",
  "settings.back": "shortcuts.settingsBack",
  "text.larger": "shortcuts.textLarger",
  "text.smaller": "shortcuts.textSmaller",
  "text.reset": "shortcuts.textReset",
  "tab.home": "shortcuts.tabHome",
  "tab.dashboard": "shortcuts.tabDashboard",
  "tab.questions": "shortcuts.tabQuestions",
  "tab.chat": "shortcuts.tabChat",
  "board.back": "shortcuts.boardBack",
  "board.forward": "shortcuts.boardForward",
  "list.next": "shortcuts.listNext",
  "list.prev": "shortcuts.listPrev",
  "grid.right": "shortcuts.gridRight",
  "grid.left": "shortcuts.gridLeft",
  "list.first": "shortcuts.listFirst",
  "list.last": "shortcuts.listLast",
  "priority.raise": "shortcuts.priorityRaise",
  "priority.lower": "shortcuts.priorityLower",
  "sidebar.favorite": "shortcuts.sidebarFavorite",
  "sidebar.move": "shortcuts.sidebarMove",
  "sidebar.rename": "shortcuts.sidebarRename",
  "sidebar.expandLevel": "shortcuts.sidebarExpandLevel",
  "search.focus": "shortcuts.searchFocus",
  "search.clear": "shortcuts.searchClear",
  "detail.reply": "shortcuts.detailReply",
  "detail.send": "shortcuts.detailSend",
  "detail.open": "shortcuts.detailOpen",
  "detail.copyPrompt": "shortcuts.detailCopyPrompt",
  "detail.back": "shortcuts.detailBack",
  "terminal.leave": "shortcuts.terminalLeave",
  "terminal.back": "shortcuts.terminalBack",
  "terminal.maximize": "shortcuts.terminalMaximize",
} as const satisfies Readonly<Record<SheetRowId, MessageKey>>;

function sheetText(): SheetText {
  return {
    group: (group) => t(GROUP_TEXT[group]),
    row: (id) => t(ROW_TEXT[id]),
    keys: {
      ctrl: t("settings.keyCtrl"),
      alt: t("settings.keyAlt"),
      shift: t("settings.keyShift"),
      meta: t("settings.keyMeta"),
      space: t("settings.keySpace"),
      delete: t("settings.keyDelete"),
      enter: t("shortcuts.keyEnter"),
      escape: t("shortcuts.keyEscape"),
      home: t("shortcuts.keyHome"),
      end: t("shortcuts.keyEnd"),
    },
  };
}

interface ShortcutSheetApi {
  /** Opens the sheet; focus returns to the element that had it once the dialog has closed. */
  readonly open: () => void;
}

const SheetContext = createContext<ShortcutSheetApi | null>(null);

export function useShortcutSheet(): ShortcutSheetApi {
  const sheet = use(SheetContext);
  if (sheet === null) throw new Error("useShortcutSheet outside ShortcutSheetProvider");
  return sheet;
}

/** What the sheet shows besides the registry: read from the settings on every open. */
interface SheetMode {
  readonly mac: boolean;
  readonly orchestrator: boolean;
  readonly globalShortcut: string | null;
  /** The stored settings, so the sheet's switch can save one field; null when they failed. */
  readonly settings: Settings | null;
}

/**
 * Keyboard shortcut sheet (#204), rendered once for the whole app. Opens from the help menu and
 * with "?" when no text field has focus and no other dialog is open.
 */
export function ShortcutSheetProvider({ children }: { readonly children: ReactNode }) {
  const [mode, setMode] = useState<SheetMode | null>(null);
  const opening = useRef(false);

  const open = useCallback(() => {
    if (opening.current) return;
    opening.current = true;
    const settings = getSettings().catch(() => null);
    void Promise.all([loadVariant(), settings]).then(([variant, loaded]) => {
      opening.current = false;
      setMode({
        mac: variant.mac,
        orchestrator: loaded?.app_mode === "orchestrator",
        globalShortcut: loaded?.global_shortcut ?? null,
        settings: loaded,
      });
    });
  }, []);

  const close = useCallback(() => {
    setMode(null);
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || document.querySelector("dialog[open]") !== null) return;
      const typing = isTypingTarget(event.target);
      if (matchShortcut(event, "sheet", { mac: guessMac, typing }) === null) return;
      event.preventDefault();
      open();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const value = useMemo<ShortcutSheetApi>(() => ({ open }), [open]);
  return (
    <SheetContext value={value}>
      {children}
      {mode !== null && <ShortcutSheet mode={mode} onClose={close} />}
    </SheetContext>
  );
}

function ShortcutSheet({
  mode,
  onClose,
}: {
  readonly mode: SheetMode;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const ids = useId();

  const singleKeys = useSingleKeys();
  const [stored, setStored] = useState(mode.settings);
  const [saving, setSaving] = useState(false);
  const [saveFailed, setSaveFailed] = useState(false);
  const groups = useMemo(
    () => shortcutSheet({ ...mode, singleKeys, text: sheetText() }),
    [mode, singleKeys],
  );
  const shown = filterSheet(groups, query);

  // The switch of the settings (#1045) right here, where the keys it turns off are listed.
  const toggleSingleKeys = (on: boolean) => {
    if (stored === null || saving) return;
    setSaving(true);
    setSaveFailed(false);
    saveSettings({ ...stored, single_key_shortcuts: on }).then(
      (saved) => {
        setSaving(false);
        setStored(saved);
        setSingleKeyShortcuts(saved.single_key_shortcuts);
      },
      () => {
        setSaving(false);
        setSaveFailed(true);
      },
    );
  };

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const closeModal = showModalWithOpener(node);
    field.current?.focus();
    return closeModal;
  }, []);

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDialogElement>) => {
    if (event.key === "Escape") {
      // Handled here, so the views behind the sheet do not also act on it.
      event.preventDefault();
      event.stopPropagation();
      onClose();
      return;
    }
    // Tab wraps inside the dialog through showModalWithOpener.
  };

  const or = t("shortcuts.or");
  return (
    <dialog
      ref={dialog}
      className="shortcuts"
      aria-labelledby={`${ids}-title`}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      data-testid="shortcuts-sheet"
    >
      <header
        className="shortcuts__header"
        data-tauri-drag-region="deep"
        data-testid="shortcuts-header"
      >
        <h2 className="shortcuts__title" id={`${ids}-title`} data-testid="shortcuts-title">
          {t("shortcuts.title")}
        </h2>
        <button
          type="button"
          className="shortcuts__close"
          aria-label={t("shortcuts.close")}
          title={t("shortcuts.close")}
          onClick={onClose}
          data-testid="shortcuts-close"
        >
          <Icon name="close" />
        </button>
      </header>

      <div className="shortcuts__search">
        <input
          ref={field}
          type="search"
          {...searchInputProps}
          className="shortcuts__input"
          value={query}
          placeholder={t("shortcuts.searchPlaceholder")}
          aria-label={t("shortcuts.searchLabel")}
          aria-controls={`${ids}-list`}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => {
            setQuery(event.target.value);
          }}
          data-testid="shortcuts-search"
        />
      </div>

      {stored !== null && (
        <div className="shortcuts__setting" data-testid="shortcuts-single-keys-row">
          <label className="settings-switch">
            <input
              type="checkbox"
              role="switch"
              checked={singleKeys}
              aria-disabled={saving}
              aria-describedby={`${ids}-single-keys-hint`}
              onChange={(event) => {
                toggleSingleKeys(event.target.checked);
              }}
              data-testid="shortcuts-single-keys"
            />
            <span className="settings-switch__track" aria-hidden="true" />
            <span className="list-row__text">
              <span className="list-row__label">{t("settings.singleKeys")}</span>
              <span className="settings-switch__hint" id={`${ids}-single-keys-hint`}>
                {t("settings.singleKeysHint")}
              </span>
            </span>
          </label>
          {saveFailed && (
            <ErrorBar message={t("settings.saveFailed")} testId="shortcuts-single-keys-error" />
          )}
        </div>
      )}

      {/* Mounted for the sheet's whole life: WebKit does not announce a status region that is
          inserted together with its text, so the empty result was silent for VoiceOver (#1217). */}
      <span
        className="visually-hidden"
        role="status"
        aria-live="polite"
        data-testid="shortcuts-status"
      >
        {shown.length === 0 ? t("shortcuts.empty", { query: query.trim() }) : ""}
      </span>

      {/* WebKit does not put a scroll container in the Tab order, and the list holds no controls:
          without its own tab stop, groups below the fold were out of reach of the keyboard (#1044).
          Focused, the list scrolls with the arrow keys, PageUp/PageDown, Home/End and Space. */}
      <div
        className="shortcuts__body"
        id={`${ids}-list`}
        role="region"
        aria-label={t("shortcuts.listLabel")}
        tabIndex={0}
        data-testid="shortcuts-list"
      >
        {shown.length === 0 ? (
          <p className="shortcuts__empty" data-testid="shortcuts-empty">
            {t("shortcuts.empty", { query: query.trim() })}
          </p>
        ) : (
          shown.map((group) => (
            <section
              key={group.id}
              className="shortcuts__group"
              aria-labelledby={`${ids}-${group.id}`}
              data-testid={`shortcuts-group-${group.id}`}
            >
              <h3 className="shortcuts__group-title" id={`${ids}-${group.id}`}>
                {group.title}
              </h3>
              <dl className="shortcuts__rows">
                {group.rows.map((row) => (
                  <div
                    key={row.id}
                    className="shortcuts__row"
                    data-testid={`shortcuts-row-${row.id.replace(".", "-")}`}
                  >
                    <dt className="shortcuts__label">{row.label}</dt>
                    <dd className="shortcuts__keys">
                      {row.combos.map((caps, index) => (
                        <Fragment key={caps.join("+")}>
                          {index > 0 && <span className="shortcuts__or">{or}</span>}
                          <span className="shortcuts__caps">
                            {caps.map((cap) => (
                              <kbd key={cap} className="shortcuts__cap">
                                {cap}
                              </kbd>
                            ))}
                          </span>
                        </Fragment>
                      ))}
                    </dd>
                  </div>
                ))}
              </dl>
            </section>
          ))
        )}
      </div>
    </dialog>
  );
}
