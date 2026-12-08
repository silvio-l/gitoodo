import { use, useEffect, useRef, useState, type ReactNode } from "react";
import { agentList } from "../../core/agent";
import { OrchestratorOnlyNote } from "./OrchestratorOnlyNote";
import { saveSettings, setAutostart } from "../../core/api";
import { stepWaitsForOrchestrator } from "../../core/aiModels";
import type {
  AgentKind,
  AiConfig,
  AiLanguage,
  AppMode,
  FirstWeekday,
  ForgeLanguage,
  Settings,
} from "../../core/types";
import {
  ENDONYMS,
  LANGS,
  formatPercent,
  formatWeekdayName,
  setLanguage,
  t,
  tp,
  type MessageKey,
} from "../../i18n";
import { useRouter } from "../../state/router";
import { useStartupErrorKinds } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { AdvancedSection } from "./AdvancedSection";
import { AgentBudgets } from "./AgentBudgets";
import { entryLink } from "./structure";
import { SAVED_SHOWN_MS, type SaveState } from "./autoSave";
import { SessionPrimerEditor } from "./SessionPrimerEditor";
import { TriageItem } from "./TriageItem";
import { useOpenSettings } from "./SettingsHint";
import { ACCENTS, setAppearance, type AccentChoice } from "../../ui/theme";
import { setTerminalScreenReader } from "../dashboard/terminalReader";
import { setFirstWeekday, weekStartDay } from "../../ui/weekStart";
import { TEXT_SIZES, textSizeOf } from "../../ui/textSize";
import { intervalChoices, intervalText } from "./model";
import { PageBackLabel, PageFooter } from "./pageFooter";
import { DEFAULT_INTERVAL_SECS } from "./reset";
import { isMacPlatform } from "./shortcut";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { ListRow } from "../../ui/ListRow";
import { SectionHeader } from "../../ui/SectionHeader";

const MAC = isMacPlatform(navigator.platform);

/** "System" in the current language, then every language in its own name and script. */
export function languageOptions(): { value: Settings["language"]; label: string; lang?: string }[] {
  return [
    { value: "system", label: t("settings.langSystem") },
    ...LANGS.map((value) => ({ value, label: ENDONYMS[value], lang: value })),
  ];
}

/**
 * The choices of "Language on the forge" (#980): the app language, the issue's language, then
 * every language in its own name, English first.
 */
export function forgeLanguageOptions(): { value: ForgeLanguage; label: string; lang?: string }[] {
  return [
    { value: "app", label: t("settings.aiLanguageApp") },
    { value: "issue", label: t("settings.aiLanguageIssue") },
    ...["en" as const, ...LANGS.filter((l) => l !== "en")].map((value) => ({
      value,
      label: ENDONYMS[value],
      lang: value,
    })),
  ];
}

/** The name of a "Language on the forge" choice. */
export function forgeLanguageLabel(value: ForgeLanguage): string {
  return forgeLanguageOptions().find((o) => o.value === value)?.label ?? value;
}

const THEMES: readonly { value: Settings["theme"]; label: MessageKey }[] = [
  { value: "system", label: "settings.themeSystem" },
  { value: "light", label: "settings.themeLight" },
  { value: "dark", label: "settings.themeDark" },
];

export function themeLabel(value: Settings["theme"]): string {
  const entry = THEMES.find((l) => l.value === value);
  return entry === undefined ? value : t(entry.label);
}

export function intervalLabel(seconds: number): string {
  const { key, count } = intervalText(seconds);
  return tp(key, count);
}

export function languageLabel(value: Settings["language"]): string {
  return value === "system" ? t("settings.langSystem") : ENDONYMS[value];
}

/** Plain row with value and chevron that opens a sub-page. */
export function SettingsRow({
  id,
  label,
  value,
  onOpen,
  current = false,
  subtitle = false,
}: {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly onOpen: () => void;
  /** The row whose page shows next to the list (#493). */
  readonly current?: boolean;
  /** The value always as a second line under the label, as the settings overview shows it. */
  readonly subtitle?: boolean;
}) {
  return (
    <li>
      <ListRow
        className={subtitle ? "list-row--stack" : "list-row--wrap"}
        label={label}
        value={value}
        valueTestId={`settings-${id}-value`}
        trailing="chevron"
        onClick={onOpen}
        aria-current={current ? "page" : undefined}
        data-testid={`settings-${id}`}
      />
    </li>
  );
}

/** Switch row: the checkbox carries `role="switch"` and the test id. */
export function Switch({
  testId,
  label,
  hint,
  checked,
  disabled,
  hideLabel = false,
  onChange,
}: {
  readonly testId: string;
  readonly label: string;
  /** Quiet line below the label, read as the switch's description. */
  readonly hint?: ReactNode;
  /** Keeps the label for screen readers only, where the row beside names the switch (#522). */
  readonly hideLabel?: boolean;
  readonly checked: boolean;
  readonly disabled: boolean;
  readonly onChange: (checked: boolean) => void;
}) {
  const hintId = `${testId}-hint`;
  return (
    <label className="settings-switch">
      <input
        type="checkbox"
        role="switch"
        checked={checked}
        aria-disabled={disabled}
        onClick={(event) => {
          if (disabled) event.preventDefault();
        }}
        onChange={(e) => {
          if (!disabled) onChange(e.target.checked);
        }}
        aria-describedby={hint === undefined ? undefined : hintId}
        data-testid={testId}
      />
      <span className="settings-switch__track" aria-hidden="true" />
      {hideLabel ? (
        <span className="visually-hidden">{label}</span>
      ) : hint === undefined ? (
        <span>{label}</span>
      ) : (
        <span className="list-row__text">
          <span className="list-row__label">{label}</span>
          <span className="settings-switch__hint" id={hintId}>
            {hint}
          </span>
        </span>
      )}
    </label>
  );
}

/** Sub-page frame: back button, focused heading, optional hint. */
export function Page({
  page,
  title,
  hint,
  backLabel,
  onBack,
  focusSelector,
  children,
}: {
  readonly page: string;
  /** Text, or a node such as a repository name that must not break inside (#1343). */
  readonly title: ReactNode;
  readonly hint?: string;
  /** Name of the page the back button returns to; the settings unless said otherwise (#84). */
  readonly backLabel?: string;
  /** Absent where the way back stays in view, as for a group next to the section list (#493). */
  readonly onBack?: (() => void) | undefined;
  readonly children: ReactNode;
  readonly focusSelector?: string | undefined;
}) {
  const pageRoot = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const footer = use(PageFooter);
  const inherited = use(PageBackLabel);
  useEffect(() => {
    const target =
      focusSelector === undefined
        ? null
        : pageRoot.current?.querySelector<HTMLElement>(focusSelector);
    if (target) {
      (target.closest("fieldset") ?? target).scrollIntoView({ block: "center" });
      target.focus({ preventScroll: true });
    } else heading.current?.focus();
  }, [focusSelector]);
  return (
    <div ref={pageRoot} className="settings-page" data-testid={`settings-${page}-page`}>
      {onBack !== undefined && (
        <button
          type="button"
          className="settings-back"
          onClick={onBack}
          data-testid={`settings-${page}-back`}
        >
          <Icon name="back" />
          {backLabel ?? inherited ?? t("settings.back")}
        </button>
      )}
      <h2
        className="settings-page__title"
        ref={heading}
        tabIndex={-1}
        data-testid="settings-page-title"
      >
        {title}
      </h2>
      {hint !== undefined && <p className="settings-page__hint">{hint}</p>}
      {children}
      {footer?.page === page && footer.node}
    </div>
  );
}

/**
 * A part of a page a deep link scrolls to: the poll interval, the trusted authors (#916), triage's
 * limit (#1471); `pair` opens the phone page with a pairing started (#1836); `disk`, `reserve` and
 * `repo-build` are parts of the storage page (#1809, `StorageSection`).
 */
export type FocusSection =
  | "interval"
  | "authors"
  | "workerAgents"
  | "triage"
  /** Triage's own rules for all repositories (from a repository's triage rules). */
  | "triage-rules"
  | "pair"
  | "disk"
  | "reserve"
  | "repo-build"
  /** One agent's monthly budget field (#2373, from "Raise the budget"). */
  | `budget:${AgentKind}`;

export interface PageProps {
  readonly focusSection?: FocusSection | undefined;
  readonly settings: Settings;
  readonly onSaved: (settings: Settings) => void;
  readonly onBack: () => void;
}

/** Start at login as a switch right in the overview (#87); errors show below it. */
export function AutostartRow({
  settings,
  onSaved,
}: {
  readonly settings: Settings;
  readonly onSaved: (settings: Settings) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const loginItems = useOpenSettings("login_items");
  // The system may switch the entry off behind the app's back (Login Items, startup apps); the
  // start notices it, so the row says so too instead of showing a plain "on" (#1218).
  const startKinds = useStartupErrorKinds();
  const [changed, setChanged] = useState(false);
  const startFailed = settings.autostart && !changed && startKinds.includes("autostart");
  const showFailed = failed || (startFailed && !busy);
  const toggle = () => {
    const enabled = !settings.autostart;
    setBusy(true);
    setFailed(false);
    setAutostart(enabled).then(
      () => {
        setBusy(false);
        setChanged(true);
        onSaved({ ...settings, autostart: enabled });
      },
      () => {
        setBusy(false);
        setFailed(true);
      },
    );
  };
  return (
    <li className="settings-toggle" data-testid="settings-autostart">
      <Switch
        testId="settings-autostart-switch"
        label={t("settings.autostart")}
        hint={t(MAC ? "settings.autostartHint" : "settings.autostartHintOther")}
        checked={settings.autostart}
        disabled={busy}
        onChange={toggle}
      />
      {showFailed && (
        <ErrorBar
          // Nothing was changed when the start found the entry off: the bar says why instead.
          message={t(failed ? "settings.autostartFailed" : "permissions.autostartDenied")}
          actionLabel={t("permissions.openSettings")}
          onAction={loginItems.open}
          testId="settings-autostart-error"
        />
      )}
      {failed && (
        <p className="settings-page__hint" data-testid="settings-autostart-denied">
          {t("permissions.autostartDenied")}
        </p>
      )}
      {loginItems.failed && (
        <ErrorBar message={t("permissions.openFailed")} testId="settings-autostart-open-error" />
      )}
      {settings.autostart && settings.docked !== true && (
        <AutostartHiddenSwitch settings={settings} onSaved={onSaved} />
      )}
    </li>
  );
}

/**
 * Start at login with only the tray icon (#1614); only beside start at login and the regular
 * window (the docked panel always starts at its icon). A start by hand always opens the window.
 */
function AutostartHiddenSwitch({
  settings,
  onSaved,
}: {
  readonly settings: Settings;
  readonly onSaved: (settings: Settings) => void;
}) {
  const { busy, failed, save, retry } = useSave(onSaved);
  return (
    <div className="settings-toggle__sub" data-testid="settings-autostart-hidden">
      <Switch
        testId="settings-autostart-hidden-switch"
        label={t(MAC ? "settings.autostartHidden" : "settings.autostartHiddenOther")}
        hint={t("settings.autostartHiddenHint")}
        checked={settings.autostart_hidden === true}
        disabled={busy}
        onChange={(on) => {
          save({ ...settings, autostart_hidden: on });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-autostart-hidden-error" />}
    </div>
  );
}

/** Segmented control; test ids `settings-<page>-<value>` on the segment, `-input` on its radio. */
export function Choices<V extends string | number>({
  page,
  name,
  options,
  current,
  disabled,
  onPick,
  pairs = false,
}: {
  readonly page: string;
  readonly name: string;
  readonly options: readonly { value: V; label: string; lang?: string }[];
  readonly current: V;
  readonly disabled: boolean;
  readonly onPick: (value: V) => void;
  /** Four options: two rows of two in the narrow window instead of three and a lone fourth. */
  readonly pairs?: boolean;
}) {
  // Segmented control (#87): native radios keep arrow keys and screen readers; the label is the segment.
  const segments = (
    <fieldset
      className={pairs ? "settings-segments settings-segments--pairs" : "settings-segments"}
      aria-disabled={disabled}
      onClickCapture={(event) => {
        if (disabled) event.preventDefault();
      }}
      onKeyDown={(event) => {
        if (
          disabled &&
          [" ", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key)
        ) {
          event.preventDefault();
        }
      }}
    >
      <legend className="visually-hidden">{name}</legend>
      {options.map((option) => (
        <label
          key={String(option.value)}
          className="settings-segment"
          data-testid={`settings-${page}-${String(option.value)}`}
        >
          <input
            className="visually-hidden"
            type="radio"
            name={`settings-${page}`}
            checked={option.value === current}
            aria-disabled={disabled}
            onChange={() => {
              if (!disabled) onPick(option.value);
            }}
            data-testid={`settings-${page}-${String(option.value)}-input`}
          />
          <span lang={option.lang}>{option.label}</span>
        </label>
      ))}
    </fieldset>
  );
  // Pairs measure their own place, not the window (#1380).
  return pairs ? <div className="settings-segments-frame">{segments}</div> : segments;
}

/** Saves one field of the settings; the core returns the normalized result. */
export function useSave(onSaved: (settings: Settings) => void) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  // The quiet "Saved" after each change (#935); it fades after a moment.
  const [saved, setSaved] = useState(0);
  useEffect(() => {
    if (saved === 0) return undefined;
    const timer = window.setTimeout(() => {
      setSaved(0);
    }, SAVED_SHOWN_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [saved]);
  // The last attempt and the control it came from, so "Try again" sends exactly the value that
  // failed and focus can go back to that control once it worked.
  const last = useRef<{
    next: Settings;
    after: ((saved: Settings) => void) | undefined;
    origin: HTMLElement | null;
  } | null>(null);
  const attempt = (
    next: Settings,
    after: ((saved: Settings) => void) | undefined,
    again: boolean,
  ) => {
    setBusy(true);
    // A retry keeps the bar, so its focused button stays put while the attempt runs.
    if (!again) setFailed(false);
    saveSettings(next).then(
      (stored) => {
        setBusy(false);
        setFailed(false);
        setSaved((n) => n + 1);
        onSaved(stored);
        after?.(stored);
        const origin = last.current?.origin;
        if (again && origin?.isConnected === true) origin.focus();
      },
      () => {
        setBusy(false);
        setFailed(true);
      },
    );
  };
  const save = (next: Settings, after?: (saved: Settings) => void) => {
    const active = document.activeElement;
    last.current = { next, after, origin: active instanceof HTMLElement ? active : null };
    attempt(next, after, false);
  };
  const retry = () => {
    if (last.current !== null) attempt(last.current.next, last.current.after, true);
  };
  const state: SaveState = failed ? "failed" : busy ? "saving" : saved > 0 ? "saved" : "idle";
  return { busy, failed, state, save, retry };
}

/** The settings could not be written; the page still shows the last stored value. */
export function SaveFailedBar({
  onRetry,
  testId,
}: {
  readonly onRetry: () => void;
  readonly testId: string;
}) {
  return (
    <ErrorBar
      message={t("settings.saveFailed")}
      actionLabel={t("settings.retry")}
      onAction={onRetry}
      testId={testId}
    />
  );
}

/** A titled part of a settings page that took over the settings of a merged page (#426). */
export function SubSection({
  id,
  title,
  hint,
  children,
}: {
  readonly id: string;
  readonly title: string;
  readonly hint?: string;
  readonly children: ReactNode;
}) {
  const testId = `settings-${id}-section`;
  return (
    <section
      className="settings-section settings-subsection"
      aria-labelledby={`${testId}-title`}
      data-testid={testId}
    >
      <SectionHeader title={title} id={`${testId}-title`} />
      {hint !== undefined && (
        <p className="settings-page__hint" id={`${testId}-hint`}>
          {hint}
        </p>
      )}
      {children}
    </section>
  );
}

/** Sync interval, shown on the views page since #426. */
export function IntervalSection({ settings, onSaved }: Omit<PageProps, "onBack">) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const current = settings.poll_interval_secs;
  const values = intervalChoices(current);
  return (
    <SubSection id="interval" title={t("settings.interval")} hint={t("settings.intervalHint")}>
      <Choices
        page="interval"
        name={t("settings.interval")}
        options={values.map((v) => ({ value: v, label: intervalLabel(v) }))}
        current={current}
        disabled={busy}
        onPick={(value) => {
          save({ ...settings, poll_interval_secs: value });
        }}
      />
      <Button
        variant="secondary"
        className="settings-reset-inline"
        busy={busy}
        disabled={current === DEFAULT_INTERVAL_SECS}
        onClick={() => {
          save({ ...settings, poll_interval_secs: DEFAULT_INTERVAL_SECS });
        }}
        data-testid="settings-interval-reset"
      >
        {t("settingsNav.intervalReset", { interval: intervalLabel(DEFAULT_INTERVAL_SECS) })}
      </Button>
      {failed && <SaveFailedBar onRetry={retry} testId="settings-interval-error" />}
    </SubSection>
  );
}

export function LanguagePage({ settings, onSaved, onBack }: PageProps) {
  const { busy, failed, save, retry } = useSave(onSaved);
  return (
    <Page
      page="language"
      title={t("settings.language")}
      hint={t("settings.languageHint")}
      onBack={onBack}
    >
      <Choices
        page="language"
        name={t("settings.language")}
        options={languageOptions()}
        current={settings.language}
        disabled={busy}
        onPick={(value) => {
          save({ ...settings, language: value }, (saved) => {
            // Texts are resolved during render: the whole window switches right away.
            setLanguage(saved.language);
          });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-language-error" />}
      <FirstWeekdaySection settings={settings} onSaved={onSaved} />
      <ForgeLanguageSection settings={settings} onSaved={onSaved} />
      <AiLanguageSection settings={settings} onSaved={onSaved} />
    </Page>
  );
}

const FIRST_WEEKDAYS: readonly FirstWeekday[] = ["auto", "monday", "saturday", "sunday"];

/**
 * The choices of "First day of the week" (#1679): "auto" names the day the system region gives,
 * e.g. "Automatisch (Montag)"; the fixed days carry their names in the shown language.
 */
function firstWeekdayOptions(): { value: FirstWeekday; label: string }[] {
  return FIRST_WEEKDAYS.map((value) => ({
    value,
    label:
      value === "auto"
        ? t("settings.firstWeekdayAuto", { day: formatWeekdayName(weekStartDay("auto")) })
        : formatWeekdayName(weekStartDay(value)),
  }));
}

/** Which day the weeks start on (#1679), on the language page next to the language. */
function FirstWeekdaySection({ settings, onSaved }: Omit<PageProps, "onBack">) {
  const { busy, failed, save, retry } = useSave(onSaved);
  return (
    <SubSection
      id="firstWeekday"
      title={t("settings.firstWeekday")}
      hint={t("settings.firstWeekdayHint")}
    >
      <Choices
        page="firstWeekday"
        name={t("settings.firstWeekday")}
        options={firstWeekdayOptions()}
        pairs
        current={settings.first_weekday ?? "auto"}
        disabled={busy}
        onPick={(value) => {
          save({ ...settings, first_weekday: value }, (saved) => {
            setFirstWeekday(saved.first_weekday);
          });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-firstWeekday-error" />}
    </SubSection>
  );
}

const ACCENT_LABELS: Readonly<Record<AccentChoice, MessageKey>> = {
  teal: "settings.accentTeal",
  blue: "settings.accentBlue",
  violet: "settings.accentViolet",
  green: "settings.accentGreen",
  orange: "settings.accentOrange",
  graphite: "settings.accentGraphite",
};

export function ThemePage({ settings, onSaved, onBack }: PageProps) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const accent = settings.accent ?? "teal";
  return (
    <Page page="theme" title={t("settings.theme")} hint={t("settings.themeHint")} onBack={onBack}>
      <Choices
        page="theme"
        name={t("settings.theme")}
        options={THEMES.map((l) => ({ value: l.value, label: t(l.label) }))}
        current={settings.theme}
        disabled={busy}
        onPick={(value) => {
          save({ ...settings, theme: value }, (saved) => {
            // The shell switched the native theme while saving; this pins the page right away.
            setAppearance(saved);
          });
        }}
      />
      <SubSection id="accent" title={t("settings.accent")} hint={t("settings.accentHint")}>
        <div
          className="settings-accents"
          role="radiogroup"
          aria-label={t("settings.accent")}
          data-testid="settings-accent-group"
        >
          {ACCENTS.map((value) => (
            <label key={value} className="settings-accent">
              <input
                type="radio"
                name="settings-accent"
                value={value}
                checked={accent === value}
                // Not `disabled`: a disabled radio loses focus while the arrow key's choice saves.
                aria-disabled={busy}
                onChange={() => {
                  if (!busy) save({ ...settings, accent: value }, setAppearance);
                }}
                data-testid={`settings-accent-${value}`}
              />
              <span className="settings-accent__swatch" data-swatch={value} aria-hidden="true">
                <Icon name="check" />
              </span>
              <span className="settings-accent__label">{t(ACCENT_LABELS[value])}</span>
            </label>
          ))}
        </div>
      </SubSection>
      <SubSection
        id="textSize"
        title={t("settings.textSize")}
        hint={t("settings.textSizeHint", { k: MAC ? "⌘" : "Ctrl+" })}
      >
        <Choices
          page="textSize"
          name={t("settings.textSize")}
          options={TEXT_SIZES.map((value) => ({ value, label: formatPercent(value) }))}
          current={textSizeOf(settings)}
          disabled={busy}
          onPick={(value) => {
            save({ ...settings, text_size: value });
          }}
        />
      </SubSection>
      <SubSection id="contrast" title={t("settings.contrast")}>
        <Switch
          testId="settings-high-contrast"
          label={t("settings.highContrast")}
          hint={t("settings.highContrastHint")}
          checked={settings.high_contrast === true}
          disabled={busy}
          onChange={(on) => {
            save({ ...settings, high_contrast: on }, setAppearance);
          }}
        />
      </SubSection>
      <SubSection id="motion" title={t("settings.motion")}>
        <Switch
          testId="settings-reduce-motion"
          label={t("settings.reduceMotion")}
          hint={t("settings.reduceMotionHint")}
          checked={settings.reduce_motion === true}
          disabled={busy}
          onChange={(on) => {
            save({ ...settings, reduce_motion: on }, setAppearance);
          }}
        />
      </SubSection>
      <SubSection id="terminalReader" title={t("settings.terminalSection")}>
        <Switch
          testId="settings-terminal-screen-reader"
          label={t("settings.terminalScreenReader")}
          hint={t("settings.terminalScreenReaderHint")}
          checked={settings.terminal_screen_reader === true}
          disabled={busy}
          onChange={(on) => {
            save({ ...settings, terminal_screen_reader: on }, (saved) => {
              setTerminalScreenReader(saved.terminal_screen_reader);
            });
          }}
        />
      </SubSection>
      {failed && <SaveFailedBar onRetry={retry} testId="settings-theme-error" />}
    </Page>
  );
}

const AI_DEFAULT: AiConfig = { language: "app", custom_language: "" };

const AI_LANGUAGES: readonly { value: AiLanguage; label: MessageKey }[] = [
  { value: "app", label: "settings.aiLanguageApp" },
  { value: "issue", label: "settings.aiLanguageIssue" },
  { value: "custom", label: "settings.aiLanguageCustom" },
];

/** Value of the settings row: the choice, or the free language itself. */
export function aiLanguageLabel(ai: AiConfig | undefined): string {
  const config = ai ?? AI_DEFAULT;
  if (config.language === "custom" && config.custom_language.trim() !== "") {
    return config.custom_language.trim();
  }
  const choice = AI_LANGUAGES.find((l) => l.value === config.language) ?? AI_LANGUAGES[0];
  return choice === undefined ? "" : t(choice.label);
}

/**
 * Which language Gitoodo writes in on the forge (#980): its questions and fixed lines, and what
 * the workers write there. A repository can override it in its rules.
 */
function ForgeLanguageSection({ settings, onSaved }: Omit<PageProps, "onBack">) {
  const { busy, failed, save, retry } = useSave(onSaved);
  return (
    <SubSection
      id="forgeLanguage"
      title={t("settings.forgeLanguage")}
      hint={t("settings.forgeLanguageHint")}
    >
      {/* Eight choices do not fit one row of segments: a list, as for the repository override. */}
      <select
        className="input"
        aria-labelledby="settings-forgeLanguage-section-title"
        aria-describedby="settings-forgeLanguage-section-hint"
        disabled={busy}
        value={settings.forge_language ?? "app"}
        onChange={(e) => {
          const picked = forgeLanguageOptions().find((o) => o.value === e.target.value);
          if (picked !== undefined) save({ ...settings, forge_language: picked.value });
        }}
        data-testid="settings-forgeLanguage-select"
      >
        {forgeLanguageOptions().map((option) => (
          <option key={option.value} value={option.value} lang={option.lang}>
            {option.label}
          </option>
        ))}
      </select>
      {failed && <SaveFailedBar onRetry={retry} testId="settings-forgeLanguage-error" />}
    </SubSection>
  );
}

/** Language of the prompts copied by "Clarify with AI" (#155), on the language page since #426. */
function AiLanguageSection({ settings, onSaved }: Omit<PageProps, "onBack">) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const ai = settings.ai ?? AI_DEFAULT;
  const [custom, setCustom] = useState(ai.custom_language);
  const commit = () => {
    const value = custom.trim();
    if (value !== ai.custom_language) save({ ...settings, ai: { ...ai, custom_language: value } });
  };
  return (
    <SubSection
      id="aiLanguage"
      title={t("settings.aiLanguage")}
      hint={t("settings.aiLanguageHint")}
    >
      <Choices
        page="aiLanguage"
        name={t("settings.aiLanguage")}
        options={AI_LANGUAGES.map((l) => ({ value: l.value, label: t(l.label) }))}
        current={ai.language}
        disabled={busy}
        onPick={(value) => {
          save({ ...settings, ai: { ...ai, language: value, custom_language: custom.trim() } });
        }}
      />
      {ai.language === "custom" && (
        <div className="settings-labels wizard-field">
          <label className="wizard-label" htmlFor="settings-aiLanguage-custom-name">
            {t("settings.aiLanguageCustomName")}
          </label>
          <Input
            id="settings-aiLanguage-custom-name"
            type="text"
            autoComplete="off"
            maxLength={40}
            value={custom}
            placeholder={t("settings.aiLanguageCustomPlaceholder")}
            // Read-only, not disabled, while saving: Enter must not drop focus to the page (#337).
            readOnly={busy}
            aria-describedby="settings-aiLanguage-custom-hint"
            onChange={(e) => {
              setCustom(e.target.value);
            }}
            onBlur={commit}
            onKeyDown={(e) => {
              if (e.key === "Enter") commit();
            }}
            data-testid="settings-aiLanguage-custom-name"
          />
          <span className="wizard-hint" id="settings-aiLanguage-custom-hint">
            {t("settings.aiLanguageCustomHint")}
          </span>
        </div>
      )}
      {failed && <SaveFailedBar onRetry={retry} testId="settings-aiLanguage-error" />}
    </SubSection>
  );
}

/** The settings row value of AI assist (#338). */
export function aiAssistLabel(ai: AiConfig | undefined): string {
  return ai?.agent_consent === true ? t("settings.on") : t("settings.off");
}

/** Segments for a few models; a list for a long catalogue, whose segments would wrap wide. */
export function ModelPick(props: {
  readonly page: string;
  readonly name: string;
  readonly options: readonly { value: string; label: string }[];
  readonly current: string;
  readonly disabled: boolean;
  readonly onPick: (value: string) => void;
}) {
  const { page, name, options, current, disabled, onPick } = props;
  if (options.length <= 4) return <Choices {...props} />;
  return (
    <select
      className="input settings-step__select"
      aria-label={name}
      disabled={disabled}
      value={current}
      onChange={(e) => {
        onPick(e.target.value);
      }}
      data-testid={`settings-${page}-select`}
    >
      {options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </select>
  );
}

/**
 * AI assist (#338): the consent for the chat with the user's own agent, the default of the chat
 * summary, and per step the agent (#425) and the model (#341). Turning the chat off revokes the
 * consent; the card asks again next time. A new agent applies from the next chat turn on.
 */
export function AiAssistPage({ settings, onSaved, onBack, focusSection }: PageProps) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const { openSettingsAt } = useRouter();
  const [store, setStore] = useState(false);
  useEffect(() => {
    let live = true;
    agentList().then(
      (list) => {
        if (live) setStore(list.store_build);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const ai = settings.ai ?? AI_DEFAULT;
  // Triage runs in the classifier, a service of orchestrator mode like the workers.
  const direct = stepWaitsForOrchestrator("orchestrator", settings.app_mode);
  return (
    <Page
      page="aiAssist"
      title={t("assist.settingsRow")}
      hint={t("assist.settingsHint")}
      onBack={onBack}
      focusSelector={
        focusSection === "triage"
          ? '[name="settings-aiAssist-triage-limit"]:checked'
          : focusSection === "triage-rules"
            ? '[data-testid="settings-aiAssist-triage-rules-text"]'
            : focusSection?.startsWith("budget:") === true
              ? `[data-testid="settings-aiAssist-budget-${focusSection.slice("budget:".length)}-input"]`
              : undefined
      }
    >
      {store && (
        <p className="settings-status" role="status" data-testid="settings-aiAssist-status">
          {t("assist.statusStore")}
        </p>
      )}
      {/* The agents and models of each role sit on the coding agents page (#2206). */}
      <div className="settings-hint" role="note" data-testid="settings-aiAssist-agents">
        <p className="settings-hint__text">{t("agentsPage.aiAssistAgents")}</p>
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="secondary"
            onClick={() => {
              openSettingsAt(entryLink("codingAgents"));
            }}
            data-testid="settings-aiAssist-agents-open"
          >
            {t("agentsPage.open")}
          </Button>
        </div>
      </div>
      <Card as="ul">
        <li className="settings-toggle">
          <Switch
            testId="settings-aiAssist-consent"
            label={t("assist.settingsConsent")}
            hint={t("assist.settingsConsentHint")}
            checked={ai.agent_consent === true && !store}
            disabled={busy || store}
            onChange={(checked) => {
              save({ ...settings, ai: { ...ai, agent_consent: checked } });
            }}
          />
        </li>
        <li className="settings-toggle">
          <Switch
            testId="settings-aiAssist-summary"
            label={t("assist.settingsSummary")}
            hint={t("assist.settingsSummaryHint")}
            checked={ai.append_summary !== false}
            disabled={busy || store}
            onChange={(checked) => {
              save({ ...settings, ai: { ...ai, append_summary: checked } });
            }}
          />
        </li>
      </Card>
      {!store && <AgentBudgets settings={settings} disabled={busy} save={save} />}
      <AdvancedSection
        testId="settings-aiAssist-advanced"
        defaultOpen={focusSection === "triage" || focusSection === "triage-rules"}
      >
        {direct && <OrchestratorOnlyNote testId="settings-aiAssist-orchestrator-only" />}
        <Card>
          <TriageItem
            ai={ai}
            disabled={busy}
            onChange={(next) => {
              save({ ...settings, ai: next });
            }}
          />
        </Card>
        <SessionPrimerEditor settings={settings} save={save} busy={busy} />
      </AdvancedSection>
      {failed && <SaveFailedBar onRetry={retry} testId="settings-aiAssist-error" />}
    </Page>
  );
}

const MODES: readonly AppMode[] = ["direct", "orchestrator"];

const MODE_LABEL: Readonly<Record<AppMode, MessageKey>> = {
  direct: "settings.modeDirect",
  orchestrator: "settings.modeOrchestrator",
};

const MODE_HINT: Readonly<Record<AppMode, MessageKey>> = {
  direct: "settings.modeDirectHint",
  orchestrator: "settings.modeOrchestratorHint",
};

/** The saved mode; files from before the setting existed mean direct mode. */
export function appModeLabel(settings: Settings): string {
  return t(MODE_LABEL[settings.app_mode ?? "direct"]);
}

/** Direct or orchestrator mode (#305), each with what it means for labels and services. */
export function ModePage({
  settings,
  onSaved,
  onBack,
  onSetup,
}: PageProps & {
  /** Opens the setup assistant (#276); offered while the orchestrator is the chosen mode. */
  readonly onSetup?: (() => void) | undefined;
}) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const current = settings.app_mode ?? "direct";
  return (
    <Page page="mode" title={t("settings.mode")} hint={t("settings.modeHint")} onBack={onBack}>
      <Choices
        page="mode"
        name={t("settings.mode")}
        options={MODES.map((value) => ({ value, label: t(MODE_LABEL[value]) }))}
        current={current}
        disabled={busy}
        onPick={(app_mode) => {
          save({ ...settings, app_mode });
        }}
      />
      <Card as="ul" data-testid="settings-mode-consequences">
        {MODES.map((mode) => (
          <li
            key={mode}
            className="repo-state"
            aria-current={mode === current ? "true" : undefined}
            data-testid={`settings-mode-consequence-${mode}`}
          >
            <span className="list-row__label">{t(MODE_LABEL[mode])}</span>
            <span className="settings-switch__hint">{t(MODE_HINT[mode])}</span>
          </li>
        ))}
      </Card>
      {current === "orchestrator" && onSetup !== undefined && (
        <div className="settings-mode-setup">
          <p className="settings-switch__hint">{t("setup.modeHint")}</p>
          <Button variant="primary" onClick={onSetup} data-testid="settings-mode-setup">
            {t("setup.modeSetup")}
          </Button>
        </div>
      )}
      {failed && <SaveFailedBar onRetry={retry} testId="settings-mode-error" />}
    </Page>
  );
}
