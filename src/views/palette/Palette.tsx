import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { getSettings } from "../../core/api";
import type { Settings } from "../../core/types";
import { t, tp, type MessageKey } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { searchInputProps } from "../../ui/searchInput";
import { isTypingTarget, matchShortcut } from "../../ui/shortcuts";
import { announceRepoNote, switchRepoWork } from "../../state/repoWork";
import { useBuildInfo } from "../../state/useBuildInfo";
import { useRouter, type TabView } from "../../state/router";
import { useSync } from "../../state/sync";
import { guessMac } from "../help/variant";
import { findSettings, settingsSearchSource } from "../settings/SettingsGroups";
import { entryLink } from "../settings/structure";
import { tabLabel } from "../shell/tabLabel";
import { useShortcutSheet } from "../shortcuts/ShortcutSheet";
import { useWorkspace } from "../sidebar/workspace";
import {
  flatHits,
  paletteEntries,
  paletteIndex,
  searchPalette,
  stepActive,
  type PaletteEntry,
  type PaletteGroup,
  type PaletteTarget,
  type PaletteText,
} from "./model";
import "./Palette.css";

const GROUP_TITLES: Readonly<Record<PaletteGroup, () => string>> = {
  repos: () => t("picker.groupRepos"),
  sessions: () => t("palette.groupSessions"),
  items: () => t("repoItems.listTitle"),
  questions: () => tabLabel("questions"),
  settings: () => t("settings.title"),
  actions: () => t("palette.groupActions"),
};

const VIEW_TEXT: Readonly<Record<TabView, MessageKey>> = {
  home: "shortcuts.tabHome",
  dashboard: "shortcuts.tabDashboard",
  questions: "shortcuts.tabQuestions",
  chat: "shortcuts.tabChat",
};

function paletteText(): PaletteText {
  return {
    session: (number, title) =>
      title === ""
        ? t("palette.sessionBare", { number: String(number) })
        : t("palette.session", { number: String(number), title }),
    issue: t("repoItems.kindIssue"),
    pull: t("repoItems.kindPull"),
    question: t("palette.question"),
    newTask: (repo) => t("palette.newTask", { repo }),
    pause: (repo) => t("palette.pause", { repo }),
    resume: (repo) => t("palette.resume", { repo }),
    autopilotWords: t("palette.autopilotWords"),
    view: (tab) => t(VIEW_TEXT[tab]),
    openSettings: t("shortcuts.settingsOpen"),
    shortcuts: t("palette.showShortcuts"),
    appAction: t("palette.appAction"),
  };
}

/** A test id part from an entry id: repo keys hold slashes, issue keys a "#". */
function idPart(id: string): string {
  return id.toLowerCase().replace(/[^a-z0-9]+/g, "-");
}

/**
 * Jump palette (#1570), rendered once for the whole app: ⌘K (macOS) or Ctrl+K opens it from
 * every view, in the window and in the popover. It replaces no view; it is the way to anything
 * that would otherwise need a place of its own on screen.
 */
export function PaletteProvider({ children }: { readonly children: ReactNode }) {
  // `undefined`: closed; `null`: open, settings not read (yet).
  const [settings, setSettings] = useState<Settings | null | undefined>(undefined);
  const shown = settings !== undefined;
  const router = useRouter();
  const sheet = useShortcutSheet();

  const close = useCallback(() => {
    setSettings(undefined);
  }, []);

  const open = useCallback(() => {
    // Opens at once; the settings (mode, settings hits) follow a moment later.
    setSettings(null);
    getSettings().then(
      (loaded) => {
        setSettings((current) => (current === undefined ? current : loaded));
      },
      () => undefined,
    );
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const typing = isTypingTarget(event.target);
      if (matchShortcut(event, "palette", { mac: guessMac, typing }) === null) return;
      // The same chord closes it again; over another dialog it does nothing.
      const own = document.querySelector("dialog.palette[open]") !== null;
      if (!own && document.querySelector("dialog[open]") !== null) return;
      event.preventDefault();
      if (own) close();
      else open();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [open, close]);

  const run = (target: PaletteTarget) => {
    close();
    switch (target.kind) {
      case "repo":
        router.openRepo(target.key);
        return;
      case "session":
        router.openRepoAt(target.key, { kind: "session", number: target.number });
        return;
      case "item":
        router.openRepo(target.key, target.number);
        return;
      case "question":
        router.openDetail({ account: target.account, repo: target.repo, number: target.number });
        return;
      case "settings":
        router.openSettingsAt(target.page);
        return;
      case "repoSettings":
        router.openRepoSettings(target.account, target.repo, target.section);
        return;
      case "support":
        router.openSupport();
        return;
      case "newTask":
        router.openRepoAt(target.key, { kind: "newTask" });
        return;
      case "autopilot":
        // The app-wide toast confirms the switch; a failure says so there too.
        switchRepoWork(target.account, target.repo, target.state).catch(() => {
          announceRepoNote(t("overview.workFailed", { name: target.repo }));
        });
        return;
      case "view":
        router.showTab(target.tab);
        return;
      case "openSettings":
        router.openSettings();
        return;
      case "shortcuts":
        sheet.open();
        return;
    }
  };

  return (
    <>
      {children}
      {shown && <Palette settings={settings} onRun={run} onClose={close} />}
    </>
  );
}

function Palette({
  settings,
  onRun,
  onClose,
}: {
  readonly settings: Settings | null;
  readonly onRun: (target: PaletteTarget) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const ids = useId();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const workspace = useWorkspace();
  const build = useBuildInfo();
  const { snapshots } = useSync();
  const orchestrator = settings?.app_mode === "orchestrator";

  // Built once per open (and when the data changes while it shows): a keystroke only compares.
  const index = useMemo(
    () =>
      paletteIndex(
        paletteEntries(
          {
            repos: workspace.repos,
            accountLabels: workspace.accountLabels,
            snapshots,
            readModel: workspace.readModel,
            running: workspace.workers.seen.keys(),
            orchestrator,
          },
          paletteText(),
        ),
      ),
    [
      workspace.repos,
      workspace.accountLabels,
      workspace.readModel,
      workspace.workers,
      snapshots,
      orchestrator,
    ],
  );
  // The same settings hits as the settings' own search (#1570).
  const settingsSource = useMemo(
    () =>
      settings === null
        ? null
        : settingsSearchSource(settings, {
            build,
            repos: workspace.repos.map((repo) => ({ account: repo.account, repo: repo.fullName })),
          }),
    [settings, workspace.repos, build],
  );
  const sections = useMemo(() => {
    const found = settingsSource === null ? null : findSettings(query, settingsSource);
    const settingsHits: PaletteEntry[] =
      found === null
        ? []
        : [
            ...found.entries.map((hit): PaletteEntry => ({
              id: `setting-${hit.id}`,
              group: "settings",
              label: hit.label,
              detail: hit.group,
              target: { kind: "settings", page: entryLink(hit.id, hit.section) },
            })),
            ...found.repos.map((hit): PaletteEntry => ({
              id: `repo-setting-${hit.account}/${hit.repo}/${hit.section}`,
              group: "settings",
              label: hit.label,
              detail: hit.group,
              target: {
                kind: "repoSettings",
                account: hit.account,
                repo: hit.repo,
                section: hit.section,
              },
            })),
            ...(found.support
              ? [
                  {
                    id: "support",
                    group: "settings",
                    label: t("support.entry"),
                    detail: t("support.entryHint"),
                    target: { kind: "support" },
                  } satisfies PaletteEntry,
                ]
              : []),
          ];
    return searchPalette(index, query, settingsHits);
  }, [index, settingsSource, query]);
  const hits = useMemo(() => flatHits(sections), [sections]);
  const current = hits.length === 0 ? -1 : Math.min(active, hits.length - 1);
  const optionId = (at: number) => `${ids}-option-${String(at)}`;

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const closeModal = showModalWithOpener(node);
    field.current?.focus();
    return closeModal;
  }, []);

  // The chosen option stays in view while the arrow keys move through a long list.
  useEffect(() => {
    if (current < 0) return;
    document.getElementById(`${ids}-option-${String(current)}`)?.scrollIntoView({
      block: "nearest",
    });
  }, [current, ids]);

  const choose = (at: number) => {
    const hit = hits[at];
    if (hit !== undefined) onRun(hit.target);
  };

  const onDialogKey = (event: ReactKeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    // Handled here, so the views behind the palette do not also act on it.
    event.preventDefault();
    event.stopPropagation();
    onClose();
  };

  const onFieldKey = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Enter") {
      event.preventDefault();
      choose(current);
      return;
    }
    if (["ArrowDown", "ArrowUp", "PageDown", "PageUp"].includes(event.key)) {
      event.preventDefault();
      setActive(stepActive(current, hits.length, event.key));
    }
  };

  const searching = query.trim() !== "";
  const status = searching
    ? hits.length === 0
      ? t("palette.empty", { query: query.trim() })
      : tp("palette.count", hits.length)
    : tp("palette.suggestions", hits.length);

  // Where each group's options start in the flat list the arrow keys walk.
  const starts = sections.map((_, i) =>
    sections.slice(0, i).reduce((sum, section) => sum + section.hits.length, 0),
  );
  return (
    <dialog
      ref={dialog}
      className="palette"
      aria-labelledby={`${ids}-title`}
      onKeyDown={onDialogKey}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      data-testid="palette"
    >
      <header
        className="palette__header"
        data-tauri-drag-region="deep"
        data-testid="palette-header"
      >
        <h2 className="palette__title" id={`${ids}-title`} data-testid="palette-title">
          {t("palette.title")}
        </h2>
        <button
          type="button"
          className="palette__close"
          aria-label={t("palette.close")}
          title={t("palette.close")}
          onClick={onClose}
          data-testid="palette-close"
        >
          <Icon name="close" />
        </button>
      </header>

      <div className="palette__search">
        <span className="palette__search-icon" aria-hidden="true">
          <Icon name="search" />
        </span>
        <input
          ref={field}
          type="text"
          role="combobox"
          {...searchInputProps}
          className="palette__input"
          value={query}
          placeholder={t("palette.placeholder")}
          aria-label={t("palette.fieldLabel")}
          aria-expanded={hits.length > 0}
          aria-controls={`${ids}-list`}
          aria-autocomplete="list"
          aria-activedescendant={current < 0 ? undefined : optionId(current)}
          aria-describedby={`${ids}-keys`}
          onChange={(event) => {
            setQuery(event.target.value);
            setActive(0);
          }}
          onKeyDown={onFieldKey}
          data-testid="palette-field"
        />
      </div>

      {/* Mounted for the palette's whole life: WebKit does not announce a status region that is
          inserted together with its text (#1217). */}
      <span
        className="visually-hidden"
        role="status"
        aria-live="polite"
        data-testid="palette-status"
      >
        {status}
      </span>

      <div
        className="palette__list"
        id={`${ids}-list`}
        role="listbox"
        aria-label={t("palette.listLabel")}
        data-testid="palette-list"
      >
        {sections.map((section, group) => (
          <div
            key={section.group}
            className="palette__group"
            role="group"
            aria-labelledby={`${ids}-${section.group}`}
            data-testid={`palette-group-${section.group}`}
          >
            <div
              className="palette__group-title"
              id={`${ids}-${section.group}`}
              role="presentation"
            >
              {GROUP_TITLES[section.group]()}
            </div>
            {section.hits.map((hit, i) => {
              const mine = (starts[group] ?? 0) + i;
              return (
                <div
                  key={hit.id}
                  id={optionId(mine)}
                  className="palette__option"
                  role="option"
                  aria-selected={mine === current}
                  // The focus stays in the field; a click only chooses.
                  onMouseDown={(event) => {
                    event.preventDefault();
                  }}
                  onMouseMove={() => {
                    if (mine !== current) setActive(mine);
                  }}
                  onClick={() => {
                    choose(mine);
                  }}
                  data-testid={`palette-option-${idPart(hit.id)}`}
                >
                  <span className="palette__label">{hit.label}</span>
                  <span className="palette__detail">{hit.detail}</span>
                </div>
              );
            })}
            {section.more > 0 && (
              <div className="palette__more" role="presentation">
                {tp("palette.more", section.more)}
              </div>
            )}
          </div>
        ))}
        {searching && hits.length === 0 && (
          <p className="palette__empty" data-testid="palette-empty">
            {status}
          </p>
        )}
      </div>

      <p className="palette__keys" id={`${ids}-keys`} data-testid="palette-keys">
        {t("palette.keys")}
      </p>
    </dialog>
  );
}
