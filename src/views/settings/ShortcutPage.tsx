import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { resumeShortcut, setShortcut, suggestedShortcut, suspendShortcut } from "../../core/api";
import { LOCALES, lang, t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { setSingleKeyShortcuts } from "../../ui/shortcuts";
import { Page, SaveFailedBar, SubSection, Switch, useSave, type PageProps } from "./GeneralPages";
import { toCmdError } from "./model";
import {
  displayTokens,
  formatShortcut,
  isMacPlatform,
  parseAccelerator,
  recordKey,
  sameShortcut,
  type KeyLabels,
  type KeyPress,
  type Modifiers,
  type RejectReason,
} from "./shortcut";
import { shortcutSuspension } from "./suspension";
import { useForgetShortcutErrors, useStartupErrorKinds } from "../../state/sync";
import { Button } from "../../ui/Button";

const MAC = isMacPlatform(navigator.platform);

/**
 * Test access build only (#220): UI automation key presses do not reach the recorder, so
 * these buttons deliver a key press to the same handler while it records.
 */
const TEST_ACCESS = import.meta.env["VITE_TEST_ACCESS"] === "1";
const TEST_PRESSES: readonly { id: string; label: string; press: KeyPress }[] = [
  {
    id: "press-alt-meta-j",
    label: MAC ? "Test key ⌥⌘J" : "Test key Alt+Win+J",
    press: { code: "KeyJ", ctrl: false, alt: true, shift: false, meta: true },
  },
  {
    id: "press-escape",
    label: "Test key Esc",
    press: { code: "Escape", ctrl: false, alt: false, shift: false, meta: false },
  },
];

const NO_MODS: Modifiers = { ctrl: false, alt: false, shift: false, meta: false };

function keyLabels(): KeyLabels {
  return {
    ctrl: t("settings.keyCtrl"),
    alt: t("settings.keyAlt"),
    shift: t("settings.keyShift"),
    meta: t("settings.keyMeta"),
    space: t("settings.keySpace"),
    delete: t("settings.keyDelete"),
  };
}

/** The shortcut as the platform writes it: `⇧⌘G` on macOS, `Strg+Umschalt+G` elsewhere. */
export function shortcutText(accelerator: string | null): string {
  return accelerator === null ? t("settings.off") : formatShortcut(accelerator, MAC, keyLabels());
}

/** Key caps for an accelerator; null when the stored string cannot be parsed. */
function capsFor(accelerator: string): string[] | null {
  const combo = parseAccelerator(accelerator, MAC);
  return combo === null ? null : displayTokens(combo.mods, combo.code, MAC, keyLabels());
}

/**
 * A stored shortcut as the platform writes it; one that cannot be parsed (an imported or edited
 * settings file, #1380) as stored.
 */
export function storedShortcutText(accelerator: string): string {
  return parseAccelerator(accelerator, MAC) === null ? accelerator : shortcutText(accelerator);
}

/** "⌘, ⌥ or ⌃" / "Ctrl, Alt or Win" joined as a disjunction in the current language. */
function requiredModifiers(): string {
  const names = MAC
    ? ["⌘", "⌥", "⌃"]
    : [t("settings.keyCtrl"), t("settings.keyAlt"), t("settings.keyMeta")];
  return new Intl.ListFormat(LOCALES[lang], { type: "disjunction" }).format(names);
}

interface Problem {
  readonly key: MessageKey;
  readonly shortcut?: string;
}

function rejection(reason: RejectReason, pressed: string): Problem {
  if (reason === "needs_modifier") return { key: "settings.shortcutNeedsModifier" };
  if (reason === "unsupported_key") return { key: "settings.shortcutUnsupported" };
  return { key: "settings.shortcutReserved", shortcut: pressed };
}

function backendProblem(kind: string, accelerator: string | null): Problem {
  if (kind === "invalid_shortcut") return { key: "settings.shortcutInvalid" };
  if (kind === "shortcut_conflict" && accelerator !== null) {
    return { key: "settings.shortcutConflict", shortcut: shortcutText(accelerator) };
  }
  return { key: "settings.saveFailed" };
}

/** What the start found wrong with the stored shortcut (#1380); `null` when nothing. */
function storedProblem(startKinds: readonly string[], accelerator: string): Problem | null {
  const shortcut = storedShortcutText(accelerator);
  if (startKinds.includes("invalid_shortcut"))
    return { key: "settings.shortcutStoredInvalid", shortcut };
  if (startKinds.includes("shortcut_conflict"))
    return { key: "settings.shortcutConflict", shortcut };
  return null;
}

function pressOf(event: KeyboardEvent): KeyPress {
  return {
    code: event.code,
    ctrl: event.ctrlKey,
    alt: event.altKey,
    shift: event.shiftKey,
    meta: event.metaKey,
  };
}

function Caps({ tokens }: { readonly tokens: readonly string[] }) {
  return (
    <span className="shortcut-caps" dir="ltr">
      {tokens.map((token, i) => (
        <kbd key={`${String(i)}-${token}`} className="shortcut-cap">
          {token}
        </kbd>
      ))}
    </span>
  );
}

type Status = "saved" | "removed" | null;

/**
 * Switches off the plain keys that act beyond the focused control (#1045, WCAG 2.1.4): ?, the
 * digits, / and R/O/K in the question detail. The keys of the focused list stay.
 */
function SingleKeysSection({ settings, onSaved }: Omit<PageProps, "onBack">) {
  const { busy, failed, save, retry } = useSave(onSaved);
  return (
    <SubSection id="singleKeys" title={t("settings.appKeys")}>
      <Switch
        testId="settings-single-keys"
        label={t("settings.singleKeys")}
        hint={t("settings.singleKeysHint")}
        checked={settings.single_key_shortcuts !== false}
        disabled={busy}
        onChange={(on) => {
          save({ ...settings, single_key_shortcuts: on }, (saved) => {
            setSingleKeyShortcuts(saved.single_key_shortcuts);
          });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-single-keys-error" />}
    </SubSection>
  );
}

export function ShortcutPage({ settings, onSaved, onBack }: PageProps) {
  const current = settings.global_shortcut;
  // The start could not register the stored shortcut (#1380): the page says so until it changes.
  const startKinds = useStartupErrorKinds();
  const forgetStartErrors = useForgetShortcutErrors();
  const [recording, setRecording] = useState(false);
  const [held, setHeld] = useState<Modifiers>(NO_MODS);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [status, setStatus] = useState<Status>(null);
  const [fallback, setFallback] = useState<string | null>(null);
  const recorder = useRef<HTMLButtonElement>(null);
  // Set while a save runs: afterwards focus goes back to the recorder if it fell to the page.
  const refocus = useRef(false);
  // Error kind when the shortcut could not be restored after recording (taken meanwhile).
  const [resumeError, setResumeError] = useState<string | null>(null);
  // While recording, the global shortcut is released so pressing it reaches the recorder.
  const [suspension] = useState(() =>
    shortcutSuspension({ suspend: suspendShortcut, resume: resumeShortcut }, (err) => {
      setResumeError(toCmdError(err).kind);
    }),
  );

  useEffect(
    () => () => {
      suspension.release();
    },
    [suspension],
  );

  useEffect(() => {
    let live = true;
    suggestedShortcut().then(
      (accelerator) => {
        if (live) setFallback(accelerator);
      },
      () => {
        // Without the default the reset button simply stays disabled.
      },
    );
    return () => {
      live = false;
    };
  }, []);

  const stop = () => {
    suspension.release();
    setRecording(false);
    setHeld(NO_MODS);
  };

  useEffect(() => {
    if (busy || !refocus.current) return;
    refocus.current = false;
    // "Standard" and "Remove" disable themselves after use; never leave focus on the page (#337).
    const active = document.activeElement;
    if (active === null || active === document.body || active.matches(":disabled")) {
      recorder.current?.focus();
    }
  }, [busy]);

  const apply = (accelerator: string | null) => {
    refocus.current = true;
    setBusy(true);
    setProblem(null);
    setResumeError(null);
    setStatus(null);
    setShortcut(accelerator).then(
      () => {
        setBusy(false);
        setStatus(accelerator === null ? "removed" : "saved");
        forgetStartErrors();
        onSaved({ ...settings, global_shortcut: accelerator });
      },
      (err: unknown) => {
        setBusy(false);
        setProblem(backendProblem(toCmdError(err).kind, accelerator));
      },
    );
  };

  /** Handles one key press while recording; true when the press was consumed by the recorder. */
  const handlePress = (press: KeyPress): boolean => {
    const step = recordKey(press, MAC);
    if (step.kind === "pass") {
      stop();
      return false;
    }
    if (step.kind === "pending") {
      setHeld(step.mods);
      return true;
    }
    stop();
    if (step.kind === "cancel") return true;
    if (step.kind === "rejected") {
      const pressed = displayTokens(press, press.code, MAC, keyLabels()).join(MAC ? "" : "+");
      setProblem(rejection(step.reason, pressed));
      return true;
    }
    if (sameShortcut(step.accelerator, current, MAC)) {
      setProblem(null);
      return true;
    }
    apply(step.accelerator);
    return true;
  };

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (!recording) return;
    if (handlePress(pressOf(event))) {
      event.preventDefault();
      event.stopPropagation();
    }
  };

  const onKeyUp = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (!recording) return;
    event.preventDefault();
    setHeld({
      ctrl: event.ctrlKey,
      alt: event.altKey,
      shift: event.shiftKey,
      meta: event.metaKey,
    });
  };

  const heldTokens = displayTokens(held, null, MAC, keyLabels());
  const currentCaps = current === null ? null : capsFor(current);
  const currentText = shortcutText(current);
  const isDefault = fallback !== null && sameShortcut(current, fallback, MAC);

  let face;
  if (recording && heldTokens.length > 0) face = <Caps tokens={heldTokens} />;
  else if (recording) {
    face = <span className="shortcut-recorder__prompt">{t("settings.shortcutRecording")}</span>;
  } else if (currentCaps !== null) face = <Caps tokens={currentCaps} />;
  else if (current !== null) face = <span dir="ltr">{current}</span>;
  else face = <span className="shortcut-recorder__empty">{t("settings.shortcutEmpty")}</span>;

  const startProblem = current === null ? null : storedProblem(startKinds, current);
  const shown =
    problem ?? (resumeError === null ? startProblem : backendProblem(resumeError, current));

  const statusText =
    status === "saved" && current !== null
      ? t("settings.shortcutSaved", { shortcut: currentText })
      : status === "removed"
        ? t("settings.shortcutRemoved")
        : "";

  return (
    <Page
      page="shortcut"
      title={t("settings.shortcut")}
      hint={t("settings.shortcutHint")}
      onBack={onBack}
    >
      <div className="shortcut-row">
        <button
          type="button"
          className="shortcut-recorder"
          data-recording={recording ? "true" : undefined}
          aria-label={`${t("settings.shortcutRecorder")}: ${
            recording
              ? t("settings.shortcutRecording")
              : current === null
                ? t("settings.shortcutEmpty")
                : currentText
          }`}
          aria-describedby="settings-shortcut-cancel"
          // Not `disabled`: the recorder keeps focus while the recorded shortcut saves (#337).
          aria-disabled={busy}
          ref={recorder}
          onClick={() => {
            if (recording || busy) return;
            setProblem(null);
            setResumeError(null);
            setStatus(null);
            suspension.hold();
            setRecording(true);
          }}
          onKeyDown={onKeyDown}
          onKeyUp={onKeyUp}
          onBlur={stop}
          data-testid="settings-shortcut-recorder"
        >
          {face}
        </button>
        <Button
          variant="secondary"
          busy={busy}
          disabled={fallback === null || isDefault}
          title={
            fallback === null
              ? undefined
              : t("settings.shortcutResetHint", { shortcut: shortcutText(fallback) })
          }
          onClick={() => {
            if (fallback !== null) apply(fallback);
          }}
          data-testid="settings-shortcut-reset"
        >
          {t("settings.shortcutReset")}
        </Button>
        <Button
          variant="secondary"
          busy={busy}
          disabled={current === null}
          onClick={() => {
            apply(null);
          }}
          data-testid="settings-shortcut-remove"
        >
          {t("settings.shortcutRemove")}
        </Button>
      </div>
      {TEST_ACCESS && (
        <div className="shortcut-row">
          {TEST_PRESSES.map((press) => (
            <Button
              key={press.id}
              variant="secondary"
              disabled={!recording}
              // Mouse down keeps the focus on the recorder; a click would blur (= stop) it first.
              onMouseDown={(event) => {
                event.preventDefault();
              }}
              onClick={() => {
                handlePress(press.press);
              }}
              data-testid={`settings-shortcut-test-${press.id}`}
            >
              {press.label}
            </Button>
          ))}
        </div>
      )}
      <p
        id="settings-shortcut-cancel"
        className="shortcut-cancel"
        hidden={!recording}
        data-testid="settings-shortcut-cancel-hint"
      >
        {t("settings.shortcutCancelHint")}
      </p>
      {shown !== null && (
        <div className="shortcut-problem">
          <ErrorBar
            message={t(
              shown.key,
              shown.shortcut === undefined
                ? { modifiers: requiredModifiers() }
                : { shortcut: shown.shortcut },
            )}
            testId="settings-shortcut-error"
          />
        </div>
      )}
      <p className="settings-status" role="status" data-testid="settings-shortcut-status">
        {statusText}
      </p>
      <SingleKeysSection settings={settings} onSaved={onSaved} />
    </Page>
  );
}
