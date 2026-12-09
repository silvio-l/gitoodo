// The phone web app (#1687): pairs from the QR code's address, lists "Fragen an mich" and
// answers a question card or comments on an item without one. Like the desktop's cards it can
// close an issue, put an item off until later and finish a task (#1876). Everything it sends and receives
// goes through the encrypted calls in ./client. The native app (#1894) shows the same screens; it
// pairs by camera and calls through Rust, which ./platform hides from them.

import {
  Suspense,
  createContext,
  lazy,
  useCallback,
  use,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";

import type { ChecklistItem } from "../core/types";
import type { Question, QuestionBlock } from "../question/types";
import { snoozeUntil, type SnoozePreset } from "../state/snooze";
import { Lockup } from "../ui/Logo";
import {
  MobileError,
  appDeviceName,
  closeItem,
  deviceName,
  finishItem,
  sendAnswer,
  sendComment,
  snoozeItem,
  unsnoozeItem,
  syncQuestions,
  actOnMergeBlock,
  decideMemory,
  tickItem,
  type MemoryDecided,
  type MergeBlockAction,
  type PhoneMergeBlock,
  type MemoryDecision,
  type MobileItem,
  type PhoneMemoryCard,
  type PhoneMemoryEntry,
  type SnoozedItem,
  type Session,
} from "./client";
import { chime, keepArrivalSound, readArrivalSound } from "./feedback";
import { MemoryCards } from "./MemoryCards";
import { MergeBlockCards } from "./MergeBlockCards";
import { cardKey, mergeBlockCards } from "./mergeBlockModel";
import { memoryCards } from "./memoryModel";
import { PullHint, usePullToRefresh } from "./pull";
import { Repositories } from "./Repositories";
import { repositoryVersion } from "./repositoryModel";
import { Overview } from "./Overview";
import { Releases } from "./Releases";
import { overviewVersion, releasesVersion } from "./releaseModel";
import { Status } from "./Status";
import { statusVersion } from "./statusModel";
import { navPages, pageOffered, type Page } from "./pages";
import { TabBar, showTabBar, useTabSwitch } from "./TabBar";
import { Licences } from "./Licences";
import { Introduction } from "./Introduction";
import { rememberIntroduction, shouldShowIntroduction } from "./introductionModel";
import { Explanation, ItemContext, phoneHost, useItemHistory } from "./ItemHistory";
import { explanationFor, toDoFor } from "./historyModel";
import { readNotificationChoice, useNotifications, type NotifyState } from "./notify";
import type { HelpEnv } from "./help";
import type { OpenTarget, Platform } from "./platform";
import {
  alreadyAnswered,
  arrivalSounds,
  failureText,
  installWay,
  newerText,
  pairCodeText,
  pick,
  sections,
  snoozedSorted,
  stillListed,
  taskText,
  toAnswers,
  versionScreen,
  waitingCount,
  type Draft,
  type Drafts,
  type PairEntry,
  type Sections,
} from "./model";
import { VERSION, capabilitiesOf, implied, newerPeer, type Capability } from "./protocol";
import type { Route } from "./route";
import { SITE_URL } from "../question/specUrl";
import { formatDate, formatSpan, formatTime, lang, m, taskLine, type TextKey } from "./texts";

/**
 * How often the open page asks the desktop whether the list changed (#1873). The check sends
 * only the list's version back while nothing changed, so an answer given on the computer shows
 * here within a few seconds.
 */
const CHECK_MS = 3_000;

/** How long "Answer sent." and the other confirmations stay above the list. */
const NOTICE_MS = 4_000;
/** A notice with Undo stays longer, so it can be read and reached (WCAG 2.2.1). */
const UNDO_NOTICE_MS = 10_000;

const PlatformContext = createContext<Platform | null>(null);

// Help and feedback (#2116) bring their own texts: separate chunks, loaded when opened.
const Help = lazy(() => import("./HelpView"));
const Feedback = lazy(() => import("./FeedbackView"));

function usePlatform(): Platform {
  const platform = use(PlatformContext);
  if (platform === null) throw new Error("MobileApp provides the platform");
  return platform;
}

function asError(err: unknown): MobileError {
  return err instanceof MobileError ? err : new MobileError("malformed");
}

function Failure({
  error,
  action = null,
  entry = null,
}: {
  readonly error: MobileError | null;
  readonly action?: "close" | null;
  /** Where the page pairs: words a pairing code it could not use for that entry (#2218). */
  readonly entry?: PairEntry | null;
}) {
  const app = usePlatform().kind === "app";
  const key =
    (entry === null ? null : pairCodeText(error, entry)) ?? failureText(error, action, app);
  if (key === null || error === null) return null;
  return (
    <div className="m-failure" role="alert">
      <p>{m(key, { reason: error.category })}</p>
      {key === "outdated" ? (
        <button
          data-testid="mobile-reload"
          type="button"
          className="m-button m-quiet m-start"
          onClick={() => {
            location.reload();
          }}
        >
          {m("reload")}
        </button>
      ) : null}
    </div>
  );
}

/**
 * In place of the list when the two ends have no protocol version in common (docs/mobile.md,
 * "Compatibility"): which side to update, and a new try once it is.
 */
function Incompatible({
  error,
  onRetry,
}: {
  readonly error: MobileError;
  readonly onRetry: () => void;
}) {
  const app = usePlatform().kind === "app";
  const screen = versionScreen(error, app);
  if (screen === null) return null;
  return (
    <main className="m-main m-incompatible" data-testid="mobile-incompatible">
      <h1 className="m-title">{m(screen.title)}</h1>
      <p>{m(screen.text)}</p>
      <button
        data-testid="mobile-incompatible-retry"
        type="button"
        className="m-button m-start"
        onClick={onRetry}
      >
        {m("tryAgain")}
      </button>
    </main>
  );
}

/**
 * Over the list when the desktop speaks a newer protocol: this build keeps working, a newer one
 * is available. The page reloads to the desktop's own; the app names its store update.
 */
function NewerBanner({
  text,
  onDismiss,
}: {
  readonly text: TextKey;
  readonly onDismiss: () => void;
}) {
  const web = usePlatform().kind === "web";
  return (
    <div className="m-notice m-banner" role="status" data-testid="mobile-newer">
      <p>{m(text)}</p>
      <div className="m-actions">
        {web ? (
          <button
            data-testid="mobile-newer-reload"
            type="button"
            className="m-button m-quiet"
            onClick={() => {
              location.reload();
            }}
          >
            {m("reload")}
          </button>
        ) : null}
        <button
          data-testid="mobile-newer-dismiss"
          type="button"
          className="m-button m-quiet"
          onClick={onDismiss}
        >
          {m("dismiss")}
        </button>
      </div>
    </div>
  );
}

/**
 * The wordmark, the connection in one line (connected, or not reachable: never both at once) and
 * the settings.
 */
function Header({
  host,
  reachable,
  relay,
  onSettings,
  onHelp,
}: {
  readonly host: string | null;
  readonly reachable: boolean;
  /** The last call went through the relay: said quietly after the host. */
  readonly relay: boolean;
  readonly onSettings: (() => void) | null;
  /** Before pairing, where the settings are not offered yet (#2116). */
  readonly onHelp: (() => void) | null;
}) {
  return (
    <header className="m-header" data-testid="mobile-header">
      <Lockup height={22} label="Gitoodo" />
      <div className="m-header-end">
        {host === null ? null : (
          <span className="m-host" data-testid="mobile-host">
            <span className={reachable ? "m-dot m-dot-on" : "m-dot m-dot-off"} aria-hidden="true" />
            {/* One flex item, so the route follows the host with a plain space, not the gap. */}
            <span>
              {m(reachable ? "connectedTo" : "hostOffline", { host })}
              {reachable && relay ? (
                <span className="m-route" data-testid="mobile-route">
                  {" "}
                  · {m("viaRelay")}
                </span>
              ) : null}
            </span>
          </span>
        )}
        {onHelp === null ? null : (
          <button
            type="button"
            className="m-icon-button"
            data-testid="mobile-help-open"
            aria-label={m("help")}
            onClick={onHelp}
          >
            <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
              <circle cx="12" cy="12" r="9.5" fill="none" stroke="currentColor" strokeWidth="2" />
              <path
                d="M9.2 9.3a2.9 2.9 0 0 1 5.6 1c0 1.9-2.8 2.4-2.8 4.2"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
              />
              <circle cx="12" cy="17.6" r="1.25" />
            </svg>
          </button>
        )}
        {onSettings === null ? null : (
          <button
            type="button"
            className="m-icon-button"
            data-testid="mobile-settings"
            aria-label={m("settings")}
            onClick={onSettings}
          >
            <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
              <circle cx="5" cy="12" r="2" />
              <circle cx="12" cy="12" r="2" />
              <circle cx="19" cy="12" r="2" />
            </svg>
          </button>
        )}
      </div>
    </header>
  );
}

const IMPRINT = {
  de: "https://www.silvio-und-maik.de/impressum/",
  other: "https://www.silvio-und-maik.de/en/impressum/",
} as const;

/** The website's privacy policy in the phone's language, at its section on this app. */
function privacyUrl(): string {
  return `${SITE_URL}${lang === "en" ? "" : `${lang}/`}privacy/#phone-app`;
}

/** While a part of the sheet loads its chunk (help, feedback). */
function SheetLoading() {
  return (
    <div className="m-skeleton" role="status" aria-label={m("loading")}>
      <div className="m-skeleton-row" aria-hidden="true">
        <span />
        <span />
      </div>
    </div>
  );
}

/** A sheet over the screen: closes on its backdrop and with Escape. */
function Sheet({
  titleId,
  testId,
  onClose,
  children,
}: {
  readonly titleId: string;
  readonly testId: string;
  readonly onClose: () => void;
  readonly children: ReactNode;
}) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose]);
  return (
    <div className="m-sheet-backdrop" onClick={onClose}>
      <div
        className="m-sheet"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-testid={testId}
        onClick={(event) => {
          event.stopPropagation();
        }}
      >
        {children}
      </div>
    </div>
  );
}

/** What the help says about where it runs (#2116). */
function useHelpEnv(caps: readonly Capability[]): HelpEnv {
  const platform = usePlatform();
  return {
    app: platform.kind === "app",
    apple: platform.notifications?.apple ?? false,
    feedback: caps.includes("feedback"),
  };
}

/** The help on its own, before a phone is paired (#2116). */
function HelpSheet({ onClose }: { readonly onClose: () => void }) {
  const titleId = useId();
  const env = useHelpEnv([]);
  return (
    <Sheet titleId={titleId} testId="mobile-help-sheet" onClose={onClose}>
      <Suspense fallback={<SheetLoading />}>
        <Help titleId={titleId} env={env} onBack={onClose} />
      </Suspense>
    </Sheet>
  );
}

type SettingsView = "settings" | "licences" | "help" | "feedback";

/**
 * The settings as a sheet over the list: notifications, the sound for new questions (#2113), help
 * and feedback (#2116), privacy policy and legal notice, the version, and unpairing with a second
 * step (it cannot be undone from the phone).
 */
function Settings({
  session,
  caps,
  reachable,
  notify,
  sound,
  onSound,
  onUnpair,
  onIntroduction,
  onClose,
}: {
  readonly session: Session;
  readonly caps: readonly Capability[];
  /** As the header says it: the sheet never claims a connection the header denies. */
  readonly reachable: boolean;
  readonly notify: ReturnType<typeof useNotifications>;
  /** "Sound for new questions" while the app is in the front (#2113). */
  readonly sound: boolean;
  readonly onSound: (on: boolean) => void;
  readonly onUnpair: () => void;
  readonly onIntroduction: (() => void) | null;
  readonly onClose: () => void;
}) {
  const platform = usePlatform();
  const host = session.host;
  const [confirm, setConfirm] = useState(false);
  const [view, setView] = useState<SettingsView>("settings");
  const [version, setVersion] = useState<string | null>(null);
  const titleId = useId();
  const soundId = useId();
  const close = useRef<HTMLButtonElement>(null);
  const env = useHelpEnv(caps);
  const toSettings = useCallback(() => {
    setView("settings");
  }, []);
  useEffect(() => {
    void platform.version().then(setVersion);
  }, [platform]);
  // The sheet opens with "Done" focused, and back from a part of it as well.
  useEffect(() => {
    if (view === "settings") close.current?.focus();
  }, [view]);
  return (
    <Sheet titleId={titleId} testId="mobile-settings-sheet" onClose={onClose}>
      {view === "licences" ? (
        <Licences titleId={titleId} onBack={toSettings} />
      ) : view === "help" ? (
        <Suspense fallback={<SheetLoading />}>
          <Help titleId={titleId} env={env} onBack={toSettings} />
        </Suspense>
      ) : view === "feedback" ? (
        <Suspense fallback={<SheetLoading />}>
          <Feedback titleId={titleId} session={session} platform={platform} onBack={toSettings} />
        </Suspense>
      ) : (
        <>
          <div className="m-bar">
            <h2 className="m-subtitle" id={titleId}>
              {m("settings")}
            </h2>
            <button
              ref={close}
              type="button"
              className="m-button m-quiet"
              data-testid="mobile-settings-close"
              onClick={onClose}
            >
              {m("settingsClose")}
            </button>
          </div>
          <p className="m-muted m-small">
            {m(reachable ? "connectedTo" : "hostOffline", { host })}
          </p>
          {platform.notifications === null ? null : (
            <div className="m-setting">
              <span>{m("notifyRow")}</span>
              {notify.state === "on" ? (
                <button
                  type="button"
                  className="m-button m-quiet"
                  data-testid="mobile-notify-off"
                  onClick={() => {
                    void notify.turnOff();
                  }}
                >
                  {m("notifyOff")}
                </button>
              ) : notify.state === "denied" ? (
                <button
                  data-testid="mobile-notify-system"
                  type="button"
                  className="m-button m-quiet"
                  onClick={() => {
                    void platform.openSettings();
                  }}
                >
                  {m("openSettings")}
                </button>
              ) : (
                <button
                  type="button"
                  className="m-button"
                  data-testid="mobile-notify-on-settings"
                  onClick={() => {
                    void notify.turnOn();
                  }}
                >
                  {m("notifyOn")}
                </button>
              )}
            </div>
          )}
          <div className="m-setting">
            <span id={soundId}>{m("soundRow")}</span>
            <button
              type="button"
              role="switch"
              aria-labelledby={soundId}
              aria-checked={sound}
              className="m-button m-quiet m-switch"
              data-testid="mobile-sound"
              onClick={() => {
                onSound(!sound);
              }}
            >
              <span className="m-switch-track" aria-hidden="true" />
            </button>
          </div>
          <div className="m-actions">
            <button
              type="button"
              className="m-button m-quiet"
              data-testid="mobile-help"
              onClick={() => {
                setView("help");
              }}
            >
              {m("help")}
            </button>
            {env.feedback ? (
              <button
                type="button"
                className="m-button m-quiet"
                data-testid="mobile-feedback-open"
                onClick={() => {
                  setView("feedback");
                }}
              >
                {m("feedback")}
              </button>
            ) : null}
          </div>
          <div className="m-links">
            {onIntroduction === null ? null : <IntroductionLink onOpen={onIntroduction} />}
            <button
              data-testid="mobile-privacy"
              type="button"
              className="m-link"
              onClick={() => {
                platform.openLink(privacyUrl());
              }}
            >
              {m("privacy")}
            </button>
            <button
              data-testid="mobile-imprint"
              type="button"
              className="m-link"
              onClick={() => {
                platform.openLink(lang === "de" ? IMPRINT.de : IMPRINT.other);
              }}
            >
              {m("imprint")}
            </button>
            <button
              data-testid="mobile-licences"
              type="button"
              className="m-link"
              onClick={() => {
                setView("licences");
              }}
            >
              {m("licences")}
            </button>
          </div>
          {version === null ? null : <p className="m-muted m-small">{m("version", { version })}</p>}
          <div className="m-danger-zone">
            {confirm ? (
              <>
                <p className="m-muted">{m("unpairHint")}</p>
                <div className="m-actions">
                  <button
                    type="button"
                    className="m-button m-danger"
                    data-testid="mobile-unpair-confirm"
                    onClick={onUnpair}
                  >
                    {m("unpairConfirm")}
                  </button>
                  <button
                    data-testid="mobile-unpair-cancel"
                    type="button"
                    className="m-button m-quiet"
                    onClick={() => {
                      setConfirm(false);
                    }}
                  >
                    {m("cancel")}
                  </button>
                </div>
              </>
            ) : (
              <button
                type="button"
                className="m-button m-quiet m-danger-text"
                data-testid="mobile-unpair"
                onClick={() => {
                  setConfirm(true);
                }}
              >
                {m("unpair")}
              </button>
            )}
          </div>
        </>
      )}
    </Sheet>
  );
}

function IntroductionLink({ onOpen }: { readonly onOpen: () => void }) {
  return (
    <button type="button" className="m-link" data-testid="mobile-intro-help" onClick={onOpen}>
      {m("introHelp")}
    </button>
  );
}

interface PairProps {
  readonly onIntroduction: () => void;
  readonly onPaired: (session: Session) => void;
  readonly reason: MobileError | null;
}

/** How long pairing runs before the app explains iOS's "Local Network" question. */
const NETWORK_HINT_MS = 2_500;

/** Pairing runs; in the app, after a moment, why it may wait for the system's question. */
function Pairing() {
  const app = usePlatform().kind === "app";
  const [hint, setHint] = useState(false);
  useEffect(() => {
    if (!app) return undefined;
    const timer = window.setTimeout(() => {
      setHint(true);
    }, NETWORK_HINT_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [app]);
  return (
    <div className="m-pairing" role="status" data-testid="mobile-pairing">
      <span className="m-spinner" aria-hidden="true" />
      <p className="m-muted">{m("pairing")}</p>
      {hint ? <p className="m-hint">{m("pairingNetwork")}</p> : null}
    </div>
  );
}

/** Just paired: a moment that says so, with the chime and a tap in the hand. */
function Welcome({ host, onDone }: { readonly host: string; readonly onDone: () => void }) {
  useEffect(() => {
    const timer = window.setTimeout(onDone, 2_200);
    return () => {
      window.clearTimeout(timer);
    };
  }, [onDone]);
  return (
    <main className="m-main m-welcome" data-testid="mobile-welcome">
      <button
        data-testid="mobile-welcome-continue"
        type="button"
        className="m-welcome-body"
        onClick={onDone}
      >
        <svg className="m-check" viewBox="0 0 52 52" aria-hidden="true">
          <circle className="m-check-ring" cx="26" cy="26" r="24" />
          <path className="m-check-mark" d="M15 27l7.5 7.5L37.5 19" />
        </svg>
        <span className="m-title" role="status">
          {m("pairedTitle")}
        </span>
        <span className="m-muted">{m("pairedWith", { host })}</span>
      </button>
    </main>
  );
}

/** Offers notifications under the list: once, with what they are for, before the system asks. */
function NotifyCard({
  state,
  apple,
  onOn,
  onLater,
}: {
  readonly state: NotifyState;
  readonly apple: boolean;
  readonly onOn: () => void;
  readonly onLater: () => void;
}) {
  if (state === "denied") {
    return (
      <p className="m-hint" data-testid="mobile-notify-denied">
        {m("notifyDenied")}
      </p>
    );
  }
  if (state !== "ask") return null;
  return (
    <section className="m-card m-notify" data-testid="mobile-notify">
      <h2 className="m-subtitle">{m("notifyTitle")}</h2>
      <p className="m-muted">{m(apple ? "notifyHintApple" : "notifyHint")}</p>
      <div className="m-actions">
        <button type="button" className="m-button" data-testid="mobile-notify-on" onClick={onOn}>
          {m("notifyOn")}
        </button>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-notify-later"
          onClick={onLater}
        >
          {m("notifyLater")}
        </button>
      </div>
    </section>
  );
}

/** Not paired (yet): the page pairs from its address, the app by camera. */
function Unpaired(props: PairProps) {
  return usePlatform().kind === "app" ? (
    <PairByCamera {...props} />
  ) : (
    <PairFromAddress {...props} />
  );
}

function PairAddressForm({
  typed,
  onChange,
  onPair,
  problem = null,
}: {
  readonly typed: string;
  readonly onChange: (value: string) => void;
  readonly onPair: (address: string) => void;
  /** Why the address last entered did not pair, shown right at the field (#2218). */
  readonly problem?: TextKey | null;
}) {
  const inputId = useId();
  const problemId = useId();
  return (
    <form
      className="m-stack"
      onSubmit={(e) => {
        e.preventDefault();
        if (typed.trim() !== "") onPair(typed.trim());
      }}
    >
      <label className="m-small" htmlFor={inputId}>
        {m("codeLabel")}
      </label>
      <input
        id={inputId}
        data-testid="mobile-code-input"
        className="m-input"
        type="url"
        inputMode="url"
        autoCapitalize="none"
        autoCorrect="off"
        spellCheck={false}
        aria-invalid={problem === null ? undefined : true}
        aria-describedby={problem === null ? undefined : problemId}
        value={typed}
        onChange={(e) => {
          onChange(e.target.value);
        }}
      />
      {problem === null ? null : (
        <p
          id={problemId}
          className="m-failure m-field-problem"
          role="alert"
          data-testid="mobile-code-problem"
        >
          {m(problem)}
        </p>
      )}
      <button
        data-testid="mobile-code-pair"
        type="submit"
        className="m-button"
        disabled={typed.trim() === ""}
      >
        {m("codePair")}
      </button>
    </form>
  );
}

/** The page: pairs from the address's `#pair=` or explains how to get one. */
function PairFromAddress({ onPaired, reason }: PairProps) {
  const platform = usePlatform();
  const [error, setError] = useState<MobileError | null>(reason);
  const [typed, setTyped] = useState("");
  const [code] = useState(() => (location.hash.startsWith("#pair=") ? location.hash : null));
  const [busy, setBusy] = useState(code !== null);
  const started = useRef(false);
  const standalone = runsStandalone();
  // In the home-screen web app a code it could not use is explained at the field (#2218).
  const fieldProblem = standalone ? pairCodeText(error, "field") : null;

  const pairWith = useCallback(
    (address: string) => {
      platform.pair(address, deviceName(navigator.userAgent)).then(onPaired, (err: unknown) => {
        setBusy(false);
        setError(asError(err));
      });
    },
    [onPaired, platform],
  );

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    // The fragment holds the one-time pairing secret: off the address bar and history at once.
    if (location.hash !== "") history.replaceState(null, "", location.pathname);
    if (code !== null) pairWith(code);
  }, [code, pairWith]);

  return (
    <main className="m-main" data-testid="mobile-unpaired">
      <h1 className="m-title">{m("unpairedTitle")}</h1>
      {busy ? (
        <Pairing />
      ) : (
        <>
          <Failure error={fieldProblem === null ? error : null} entry="tab" />
          {standalone ? (
            <>
              <p>{m("standalonePairSteps")}</p>
              <PairAddressForm
                typed={typed}
                problem={fieldProblem}
                onChange={setTyped}
                onPair={(address) => {
                  setBusy(true);
                  setError(null);
                  pairWith(address);
                }}
              />
            </>
          ) : (
            <p>{m("unpairedSteps")}</p>
          )}
        </>
      )}
    </main>
  );
}

/**
 * The native app (#1894): scans the desktop's QR code with the camera, which shows behind the
 * transparent page while the overlay offers to cancel. Without a camera or its permission, the
 * address below the QR code can be typed or pasted instead.
 */
function PairByCamera({ onPaired, reason, onIntroduction }: PairProps) {
  const platform = usePlatform();
  const [error, setError] = useState<MobileError | null>(reason);
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [denied, setDenied] = useState(false);
  const [typed, setTyped] = useState("");
  const [typing, setTyping] = useState(false);

  useEffect(() => {
    // The camera runs behind the page: everything but the overlay goes see-through.
    document.documentElement.classList.toggle("m-scanning", scanning);
  }, [scanning]);

  const pairWith = (code: string) => {
    setBusy(true);
    setError(null);
    platform.pair(code, appDeviceName(navigator.userAgent)).then(onPaired, (err: unknown) => {
      setBusy(false);
      setError(asError(err));
    });
  };
  const scan = () => {
    setError(null);
    setDenied(false);
    // The overlay shows only once the camera runs, not behind the system's permission question.
    void platform
      .scan(() => {
        setScanning(true);
      })
      .then((result) => {
        setScanning(false);
        if (result.kind === "code") pairWith(result.text);
        else if (result.kind === "denied") setDenied(true);
        else if (result.kind === "unavailable") {
          setTyping(true);
          setError(new MobileError("camera"));
        }
      });
  };

  if (scanning) {
    return (
      <div className="m-scan" data-testid="mobile-scan">
        <div className="m-scan-frame" aria-hidden="true" />
        <p className="m-scan-hint">{m("scanHint")}</p>
        <button
          data-testid="mobile-scan-cancel"
          type="button"
          className="m-button"
          onClick={() => {
            void platform.cancelScan();
          }}
        >
          {m("cancel")}
        </button>
      </div>
    );
  }
  return (
    <main className="m-main" data-testid="mobile-unpaired">
      <h1 className="m-title">{m("unpairedTitle")}</h1>
      {busy ? (
        <Pairing />
      ) : (
        <>
          <Failure error={error} />
          {error?.category === "local_network" ? (
            <button
              data-testid="mobile-network-settings"
              type="button"
              className="m-button m-quiet m-start"
              onClick={() => {
                void platform.openSettings();
              }}
            >
              {m("openSettings")}
            </button>
          ) : null}
          {denied ? (
            <div className="m-failure" role="alert" data-testid="mobile-camera-denied">
              <p>{m("cameraDenied")}</p>
              <button
                data-testid="mobile-camera-settings"
                type="button"
                className="m-button m-quiet m-start"
                onClick={() => {
                  void platform.openSettings();
                }}
              >
                {m("openSettings")}
              </button>
            </div>
          ) : null}
          <p>{m("scanSteps")}</p>
          <button
            data-testid="mobile-scan-button"
            type="button"
            className="m-button"
            onClick={scan}
          >
            {m("scanButton")}
          </button>
          <details
            className="m-section"
            data-testid="mobile-code"
            open={typing}
            onToggle={(e) => {
              setTyping(e.currentTarget.open);
            }}
          >
            <summary className="m-section-head" data-testid="mobile-code-toggle">
              {m("codeTitle")}
            </summary>
            <PairAddressForm typed={typed} onChange={setTyped} onPair={pairWith} />
          </details>
          <IntroductionLink onOpen={onIntroduction} />
        </>
      )}
    </main>
  );
}

function waitingText(item: MobileItem, now = new Date()): string {
  const since = new Date(item.waiting_since);
  const span = formatSpan(since, now);
  return span === null ? m("waiting", { date: formatDate(since) }) : m("waitingFor", { span });
}

function Rows({
  items,
  onOpen,
  fresh,
}: {
  readonly items: readonly MobileItem[];
  readonly onOpen: (item: MobileItem) => void;
  /** Items that arrived while the list was open (`itemKey`). */
  readonly fresh: ReadonlySet<string>;
}) {
  return (
    <ul className="m-list">
      {items.map((item) => (
        <li key={`${item.account}/${item.repo}#${String(item.number)}`}>
          <button
            data-testid={`mobile-item-${String(item.number)}`}
            type="button"
            className={fresh.has(itemKey(item)) ? "m-row m-row-fresh" : "m-row"}
            onClick={() => {
              onOpen(item);
            }}
          >
            <span className="m-row-repo">
              {item.repo}#{item.number}
              {fresh.has(itemKey(item)) ? <span className="m-badge">{m("newBadge")}</span> : null}
            </span>
            <span className="m-row-title">{item.title}</span>
            <span className="m-row-meta">{waitingText(item)}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

/** The snoozed questions with their wake-up time and the way to bring one back now (#2118). */
function SnoozedRows({
  items,
  onWake,
  busy,
}: {
  readonly items: readonly SnoozedItem[];
  readonly onWake: (item: SnoozedItem) => void;
  readonly busy: boolean;
}) {
  return (
    <ul className="m-list">
      {items.map((item) => (
        <li key={`${item.account}/${item.repo}#${String(item.number)}`}>
          <div className="m-row" data-testid={`mobile-snoozed-${String(item.number)}`}>
            <span className="m-row-repo">
              {item.repo}#{item.number}
            </span>
            <span className="m-row-title">{item.title}</span>
            <span className="m-row-meta">
              {m("snoozedUntil", { time: formatDate(new Date(item.until * 1000)) })}
            </span>
            <button
              type="button"
              className="m-button m-quiet"
              data-testid={`mobile-wake-${String(item.number)}`}
              aria-label={m("snoozedWakeOf", { title: item.title })}
              disabled={busy}
              onClick={() => {
                onWake(item);
              }}
            >
              {m("snoozedWake")}
            </button>
          </div>
        </li>
      ))}
    </ul>
  );
}

/** One item of the list across accounts. */
function itemKey(item: MobileItem): string {
  return `${item.account}/${item.repo}#${String(item.number)}`;
}

/** The browser's deferred install prompt (Chromium only, not in the DOM typings). */
interface InstallPrompt extends Event {
  prompt: () => Promise<void>;
  readonly userChoice: Promise<{ readonly outcome: "accepted" | "dismissed" }>;
}

function runsStandalone(): boolean {
  const ios = (navigator as Navigator & { readonly standalone?: boolean }).standalone === true;
  return ios || matchMedia("(display-mode: standalone)").matches;
}

/** Offers to put the web app on the home screen (#1855); gone once it runs from there. */
function InstallCard() {
  const [prompt, setPrompt] = useState<InstallPrompt | null>(null);
  const [standalone, setStandalone] = useState(runsStandalone);
  useEffect(() => {
    const offered = (event: Event) => {
      event.preventDefault();
      setPrompt(event as InstallPrompt);
    };
    const installed = () => {
      setPrompt(null);
      setStandalone(true);
    };
    addEventListener("beforeinstallprompt", offered);
    addEventListener("appinstalled", installed);
    return () => {
      removeEventListener("beforeinstallprompt", offered);
      removeEventListener("appinstalled", installed);
    };
  }, []);
  const way = installWay({
    standalone,
    canPrompt: prompt !== null,
    userAgent: navigator.userAgent,
    touchPoints: navigator.maxTouchPoints,
  });
  if (way === "installed") return null;
  const steps = { ios: "installIos", android: "installAndroid", other: "installOther" } as const;
  return (
    <section className="m-install" data-testid="mobile-install">
      <h2 className="m-install-title">{m("installTitle")}</h2>
      <p className="m-muted m-small">{m("installText")}</p>
      {way === "prompt" ? (
        <button
          type="button"
          className="m-button"
          data-testid="mobile-install-button"
          onClick={() => {
            if (prompt === null) return;
            void prompt.prompt();
            void prompt.userChoice.finally(() => {
              setPrompt(null);
            });
          }}
        >
          {m("installButton")}
        </button>
      ) : (
        <p className="m-small" data-testid="mobile-install-steps">
          {m(steps[way])}
        </p>
      )}
    </section>
  );
}

function List({
  list,
  updated,
  error,
  loading,
  onOpen,
  onRefresh,
  notice,
  fresh,
  extra,
  banner,
  snoozed,
  onWake,
  waking,
  memory,
  deciding,
  onDecide,
  held,
  holding,
  onHold,
  onUndo,
}: {
  /** The cards of merges held back (#3032); empty from a desktop that does not list them. */
  readonly held: readonly PhoneMergeBlock[];
  readonly holding: string | null;
  readonly onHold: (card: PhoneMergeBlock, action: MergeBlockAction, requested: string) => void;
  /** The "Remember?" cards (#2236); empty from a desktop that does not list them. */
  readonly memory: readonly PhoneMemoryCard[];
  readonly deciding: number | null;
  readonly onDecide: (
    entries: readonly PhoneMemoryEntry[],
    decision: MemoryDecision,
    text: string | null,
  ) => void;
  /** Undoes the removal the notice reports; `null` when the notice has nothing to undo. */
  readonly onUndo: (() => void) | null;
  /** What "Later" hides; empty from a desktop that does not list it (#2118). */
  readonly snoozed: readonly SnoozedItem[];
  readonly onWake: (item: SnoozedItem) => void;
  readonly waking: boolean;
  /** Over the list: that a newer version of the app or the page is available. */
  readonly banner: ReactNode;
  readonly list: Sections | null;
  readonly updated: Date | null;
  readonly error: MobileError | null;
  readonly loading: boolean;
  readonly onOpen: (item: MobileItem) => void;
  readonly onRefresh: () => void;
  readonly notice: string | null;
  readonly fresh: ReadonlySet<string>;
  /** Shown above the list's end: the notifications card. */
  readonly extra: ReactNode;
}) {
  // The installed app is on the home screen already (#1894).
  const platform = usePlatform();
  const web = platform.kind === "web";
  const pull = usePullToRefresh(onRefresh, platform);
  return (
    <main className="m-main" data-testid="mobile-list">
      <PullHint pull={pull} loading={loading} />
      <div className="m-bar">
        <h1 className="m-title">{m("appTitle")}</h1>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-refresh"
          onClick={onRefresh}
          disabled={loading}
        >
          {m("refresh")}
        </button>
      </div>
      {banner}
      {notice === null ? null : (
        <div className="m-notice m-notice-row" role="status" data-testid="mobile-notice">
          <span>{notice}</span>
          {onUndo === null ? null : (
            <button
              type="button"
              className="m-button m-quiet"
              onClick={onUndo}
              data-testid="mobile-notice-undo"
            >
              {m("memoryUndo")}
            </button>
          )}
        </div>
      )}
      <Failure error={error} />
      {list === null ? (
        // A failed first read says why above; "Loading" would never end.
        error === null ? (
          <div className="m-skeleton" role="status" aria-label={m("loading")}>
            {[0, 1, 2].map((row) => (
              <div key={row} className="m-skeleton-row" aria-hidden="true">
                <span />
                <span />
              </div>
            ))}
          </div>
        ) : null
      ) : (
        <>
          {waitingCount(list) + memory.length + held.length === 0 ? (
            <p className="m-empty">{m("empty")}</p>
          ) : null}
          {list.questions.length === 0 ? null : (
            <Rows items={list.questions} onOpen={onOpen} fresh={fresh} />
          )}
          <MergeBlockCards cards={held} busy={holding} onAct={onHold} />
          <MemoryCards cards={memory} busy={deciding} onDecide={onDecide} />
          {list.approvals.length === 0 ? null : (
            <details className="m-section" data-testid="mobile-approvals">
              <summary className="m-section-head" data-testid="mobile-approvals-toggle">
                {m("approvals", { count: list.approvals.length })}
              </summary>
              <Rows items={list.approvals} onOpen={onOpen} fresh={fresh} />
            </details>
          )}
          {list.others.length === 0 ? null : (
            <details className="m-section" data-testid="mobile-others">
              <summary className="m-section-head" data-testid="mobile-others-toggle">
                {m("others", { count: list.others.length })}
              </summary>
              <p className="m-muted m-small">{m("othersNote")}</p>
              <Rows items={list.others} onOpen={onOpen} fresh={fresh} />
            </details>
          )}
          {snoozed.length === 0 ? null : (
            <details className="m-section" data-testid="mobile-snoozed">
              <summary className="m-section-head" data-testid="mobile-snoozed-toggle">
                {m("snoozedSection", { count: snoozed.length })}
              </summary>
              <p className="m-muted m-small">{m("snoozedNote")}</p>
              <SnoozedRows items={snoozed} onWake={onWake} busy={waking} />
            </details>
          )}
        </>
      )}
      {updated === null ? null : (
        <p className="m-muted m-small">{m("updatedAt", { time: formatTime(updated) })}</p>
      )}
      {extra}
      {web ? <InstallCard /> : null}
    </main>
  );
}

function QuestionField({
  question,
  draft,
  onChange,
}: {
  readonly question: Question;
  readonly draft: Draft | undefined;
  readonly onChange: (draft: Draft | undefined) => void;
}) {
  const explaining = draft?.kind === "explain";
  const name = `q${String(question.number)}`;
  const recommended = (key: string) =>
    question.recommended.includes(key) ? <span className="m-badge">{m("recommended")}</span> : null;
  let control: React.ReactNode = null;
  if (!explaining) {
    if (question.kind === "single" || question.kind === "multiple") {
      const keys = draft?.kind === "choice" ? draft.keys : [];
      control = (
        <div className="m-options">
          {question.options.map((option) => (
            <label key={option.key} className="m-option">
              <input
                data-testid={`mobile-q${String(question.number)}-${option.key}`}
                type={question.kind === "single" ? "radio" : "checkbox"}
                name={name}
                checked={keys.includes(option.key)}
                onChange={() => {
                  onChange(pick(question, draft, option.key));
                }}
              />
              <span>
                <span className="m-option-label">
                  {option.key}) {option.label}
                </span>
                {recommended(option.key)}
                {option.consequence === undefined ? null : (
                  <span className="m-option-consequence">{option.consequence}</span>
                )}
              </span>
            </label>
          ))}
          <label className="m-option m-other">
            <input
              data-testid={`mobile-q${String(question.number)}-other`}
              type={question.kind === "single" ? "radio" : "checkbox"}
              name={name}
              checked={draft?.kind === "other"}
              onChange={(e) => {
                onChange(
                  e.target.checked || question.kind === "single"
                    ? { kind: "other", text: draft?.kind === "other" ? draft.text : "" }
                    : undefined,
                );
              }}
            />
            <span className="m-option-label">{m("other")}</span>
          </label>
          {draft?.kind === "other" ? (
            <textarea
              data-testid={`mobile-q${String(question.number)}-other-text`}
              className="m-input"
              rows={2}
              aria-label={m("otherText")}
              placeholder={m("otherText")}
              dir="auto"
              value={draft.text}
              onChange={(e) => {
                onChange({ kind: "other", text: e.target.value });
              }}
            />
          ) : null}
        </div>
      );
    } else if (question.kind === "yesno") {
      const yes = draft?.kind === "yesno" ? draft.yes : null;
      control = (
        <div className="m-options m-yesno">
          {([true, false] as const).map((value) => (
            <label key={String(value)} className="m-option">
              <input
                data-testid={`mobile-q${String(question.number)}-${String(value)}`}
                type="radio"
                name={name}
                checked={yes === value}
                onChange={() => {
                  onChange({ kind: "yesno", yes: value });
                }}
              />
              <span className="m-option-label">{value ? m("yes") : m("no")}</span>
              {recommended(value ? "yes" : "no")}
            </label>
          ))}
        </div>
      );
    } else {
      control = (
        <textarea
          data-testid={`mobile-q${String(question.number)}-text`}
          className="m-input"
          rows={3}
          aria-label={m("answerText")}
          placeholder={m("answerText")}
          value={draft?.kind === "text" ? draft.text : ""}
          onChange={(e) => {
            onChange({ kind: "text", text: e.target.value });
          }}
        />
      );
    }
  }
  return (
    <fieldset className="m-question">
      <legend className="m-question-text">
        {question.number}. {question.text}
      </legend>
      {control}
      <label className="m-option m-explain">
        <input
          data-testid={`mobile-q${String(question.number)}-explain`}
          type="checkbox"
          checked={explaining}
          onChange={(e) => {
            onChange(e.target.checked ? { kind: "explain", note: "" } : undefined);
          }}
        />
        <span>{m("explain")}</span>
      </label>
      {draft?.kind === "explain" ? (
        <input
          data-testid={`mobile-q${String(question.number)}-explain-note`}
          className="m-input"
          aria-label={m("explainNote")}
          placeholder={m("explainNote")}
          value={draft.note}
          onChange={(e) => {
            onChange({ kind: "explain", note: e.target.value });
          }}
        />
      ) : null}
    </fieldset>
  );
}

function Card({
  block,
  explanation,
  busy,
  onSend,
}: {
  readonly block: QuestionBlock;
  /** The writer's text around the block (#949), as the desktop's card shows it. */
  readonly explanation: ReactNode;
  readonly busy: boolean;
  readonly onSend: (block: QuestionBlock, drafts: Drafts, note: string) => void;
}) {
  const [drafts, setDrafts] = useState<Drafts>({});
  const [note, setNote] = useState("");
  const [missing, setMissing] = useState(false);
  return (
    <form
      className="m-card"
      onSubmit={(e) => {
        e.preventDefault();
        if (toAnswers(block, drafts).length === 0) {
          setMissing(true);
          return;
        }
        onSend(block, drafts, note);
      }}
    >
      {block.context.map((line) => (
        <p key={line} className="m-context">
          {line}
        </p>
      ))}
      {explanation}
      {block.deadline === undefined ? null : (
        <p className="m-muted">{m("deadline", { date: block.deadline })}</p>
      )}
      {block.questions.map((question) => (
        <QuestionField
          key={question.number}
          question={question}
          draft={drafts[question.number]}
          onChange={(draft) => {
            setMissing(false);
            setDrafts((all) => ({ ...all, [question.number]: draft }));
          }}
        />
      ))}
      <textarea
        data-testid="mobile-note"
        className="m-input"
        rows={2}
        aria-label={m("note")}
        placeholder={m("note")}
        value={note}
        onChange={(e) => {
          setNote(e.target.value);
        }}
      />
      {missing ? (
        <p className="m-failure" role="alert">
          {m("needOne")}
        </p>
      ) : null}
      <button data-testid="mobile-send" type="submit" className="m-button" disabled={busy}>
        {busy ? m("sending") : m("send")}
      </button>
    </form>
  );
}

function CommentForm({
  busy,
  onSend,
}: {
  readonly busy: boolean;
  readonly onSend: (body: string) => void;
}) {
  const [body, setBody] = useState("");
  return (
    <form
      className="m-card"
      onSubmit={(e) => {
        e.preventDefault();
        if (body.trim() !== "") onSend(body.trim());
      }}
    >
      <p className="m-muted">{m("noCard")}</p>
      <textarea
        data-testid="mobile-comment"
        className="m-input"
        rows={4}
        aria-label={m("comment")}
        placeholder={m("comment")}
        value={body}
        onChange={(e) => {
          setBody(e.target.value);
        }}
      />
      <button
        data-testid="mobile-comment-send"
        type="submit"
        className="m-button"
        disabled={busy || body.trim() === ""}
      >
        {busy ? m("sending") : m("commentSend")}
      </button>
    </form>
  );
}

const LATER: readonly { readonly preset: SnoozePreset; readonly label: TextKey }[] = [
  { preset: "hour", label: "laterHour" },
  { preset: "tomorrow", label: "laterTomorrow" },
  { preset: "week", label: "laterWeek" },
];

/**
 * The actions on the whole item, as on the desktop's card (#1876): put it off until later, or
 * close the issue with an optional reason after a short confirmation.
 */
function ItemActions({
  busy,
  onSnooze,
  onClose,
}: {
  readonly busy: boolean;
  readonly onSnooze: (until: number) => void;
  readonly onClose: (reason: string) => void;
}) {
  const [closing, setClosing] = useState(false);
  const [reason, setReason] = useState("");
  const laterId = useId();
  const reasonId = useId();
  return (
    <section className="m-card" data-testid="mobile-item-actions">
      <h2 className="m-subtitle">{m("itemActions")}</h2>
      <p className="m-muted" id={laterId}>
        {m("later")}
      </p>
      <div className="m-later" role="group" aria-labelledby={laterId}>
        {LATER.map(({ preset, label }) => (
          <button
            key={preset}
            data-testid={`mobile-later-${preset}`}
            type="button"
            className="m-button m-quiet"
            disabled={busy}
            onClick={() => {
              onSnooze(snoozeUntil(preset, new Date()));
            }}
          >
            {m(label)}
          </button>
        ))}
      </div>
      {closing ? (
        <form
          className="m-close"
          data-testid="mobile-close-panel"
          onSubmit={(e) => {
            e.preventDefault();
            onClose(reason);
          }}
        >
          <p className="m-muted m-small">{m("closeHint")}</p>
          <label className="m-label" htmlFor={reasonId}>
            {m("closeReason")}
          </label>
          <textarea
            id={reasonId}
            data-testid="mobile-close-reason"
            className="m-input"
            rows={3}
            value={reason}
            onChange={(e) => {
              setReason(e.target.value);
            }}
          />
          <div className="m-actions">
            <button
              data-testid="mobile-close-confirm"
              type="submit"
              className="m-button"
              disabled={busy}
            >
              {busy ? m("sending") : m("closeConfirm")}
            </button>
            <button
              data-testid="mobile-close-cancel"
              type="button"
              className="m-button m-quiet"
              disabled={busy}
              onClick={() => {
                setClosing(false);
              }}
            >
              {m("cancel")}
            </button>
          </div>
        </form>
      ) : (
        <button
          data-testid="mobile-close"
          type="button"
          className="m-button m-quiet m-start"
          disabled={busy}
          onClick={() => {
            setClosing(true);
          }}
        >
          {m("closeItem")}
        </button>
      )}
    </section>
  );
}

/**
 * A task's own actions, as on the desktop's task card (#1876): tick its checklist, then mark it
 * done (optionally closing the issue) or hand it back to the orchestrator with a note.
 */
function TaskActions({
  item,
  session,
  toDo,
  busy,
  onFinish,
  onLost,
}: {
  readonly item: MobileItem;
  /** What the task asks the human to do, as the desktop's task card names it (#949). */
  readonly toDo: ReactNode;
  readonly session: Session;
  readonly busy: boolean;
  readonly onFinish: (how: "done" | "hand_back", note: string, close: boolean) => void;
  readonly onLost: (error: MobileError) => void;
}) {
  const [rows, setRows] = useState<readonly ChecklistItem[]>(item.checklist ?? []);
  const [ticking, setTicking] = useState<number | null>(null);
  const [tickFailed, setTickFailed] = useState(false);
  const [note, setNote] = useState("");
  const [closeToo, setCloseToo] = useState(false);
  const tick = (row: ChecklistItem, checked: boolean) => {
    setTicking(row.index);
    setTickFailed(false);
    tickItem(session, item, row, checked).then(
      (saved) => {
        setRows(saved);
        setTicking(null);
      },
      (err: unknown) => {
        setTicking(null);
        const failure = asError(err);
        if (failure.category === "unpaired") onLost(failure);
        else setTickFailed(true);
      },
    );
  };
  return (
    <section className="m-card" data-testid="mobile-task">
      {toDo}
      {rows.length === 0 ? null : (
        <fieldset className="m-options">
          <legend className="m-subtitle">{m("checklist")}</legend>
          {rows.map((row) => (
            <label key={row.index} className="m-option">
              <input
                data-testid={`mobile-task-item-${String(row.index)}`}
                type="checkbox"
                checked={row.checked}
                disabled={busy || ticking !== null}
                onChange={(e) => {
                  tick(row, e.target.checked);
                }}
              />
              <span className="m-option-label">{row.text}</span>
            </label>
          ))}
        </fieldset>
      )}
      {tickFailed ? (
        <p className="m-failure" role="alert">
          {m("tickFailed")}
        </p>
      ) : null}
      <textarea
        data-testid="mobile-task-note"
        className="m-input"
        rows={3}
        aria-label={m("taskNote")}
        placeholder={m("taskNote")}
        value={note}
        onChange={(e) => {
          setNote(e.target.value);
        }}
      />
      <label className="m-option">
        <input
          data-testid="mobile-task-close"
          type="checkbox"
          checked={closeToo}
          disabled={busy}
          onChange={(e) => {
            setCloseToo(e.target.checked);
          }}
        />
        <span className="m-option-label">{m("taskCloseToo")}</span>
      </label>
      <div className="m-stack">
        <button
          data-testid="mobile-task-done"
          type="button"
          className="m-button"
          disabled={busy}
          onClick={() => {
            onFinish("done", note, closeToo);
          }}
        >
          {m("taskDone")}
        </button>
        <button
          data-testid="mobile-task-hand-back"
          type="button"
          className="m-button m-quiet"
          disabled={busy}
          onClick={() => {
            onFinish("hand_back", note, false);
          }}
        >
          {m("taskHandBack")}
        </button>
      </div>
    </section>
  );
}

function Detail({
  item,
  session,
  caps,
  gone,
  onBack,
  onDone,
  onLost,
}: {
  readonly item: MobileItem;
  readonly session: Session;
  /** What the desktop offers; an older one without the item actions shows only answers and comments. */
  readonly caps: readonly Capability[];
  /** The desktop no longer lists it: answered elsewhere or changed (#1873). */
  readonly gone: boolean;
  readonly onBack: () => void;
  readonly onDone: (notice: string) => void;
  readonly onLost: (error: MobileError) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<MobileError | null>(null);
  // Which action failed, so a refused close names its reason (#1876).
  const [failedAction, setFailedAction] = useState<"close" | null>(null);
  const run = (send: Promise<unknown>, notice: string, action: "close" | null = null) => {
    setBusy(true);
    setError(null);
    setFailedAction(action);
    send.then(
      () => {
        onDone(notice);
      },
      (err: unknown) => {
        const failure = asError(err);
        setBusy(false);
        // Answered first on the computer, another phone or the forge (#1873): back to the list,
        // which no longer has it, with a note that says where.
        const already = alreadyAnswered(failure, session.host);
        if (already !== null) onDone(m(already.key, already.vars));
        else if (failure.category === "unpaired") onLost(failure);
        else setError(failure);
      },
    );
  };
  const platform = usePlatform();
  const host = useMemo(
    () =>
      phoneHost((url) => {
        platform.openLink(url);
      }),
    [platform],
  );
  const context = useItemHistory(session, item, caps, onLost);
  const toDo = item.blocks.length === 0 ? toDoFor(item, context.history) : null;
  const actions = caps.includes("item_actions");
  return (
    <main className="m-main" data-testid="mobile-detail">
      <button data-testid="mobile-back" type="button" className="m-link" onClick={onBack}>
        ‹ {m("back")}
      </button>
      <p className="m-row-repo">
        {item.repo}#{item.number}
      </p>
      <h1 className="m-title">{item.title}</h1>
      {gone ? (
        <p className="m-notice" role="status" data-testid="mobile-gone">
          {m("answeredElsewhere")}
        </p>
      ) : null}
      <p className="m-muted m-small">
        {waitingText(item)} ·{" "}
        <a
          data-testid="mobile-open-forge"
          className="m-inline-link"
          href={item.url}
          target="_blank"
          rel="noreferrer noopener"
        >
          {m("openForge")}
        </a>
      </p>
      <ItemContext state={context} host={host} />
      {item.blocks.length === 0 ? (
        <>
          {actions ? (
            <TaskActions
              item={item}
              session={session}
              toDo={
                toDo === null ? null : (
                  <div className="m-todo" data-testid="mobile-task-todo">
                    <p className="m-subtitle">{m("toDo")}</p>
                    <Explanation text={toDo} host={host} testId="mobile-task-todo-text" />
                  </div>
                )
              }
              busy={busy || gone}
              onFinish={(how, note, close) => {
                run(
                  finishItem(
                    session,
                    item,
                    how === "done" ? { done: { close } } : "hand_back",
                    taskText(how, note, taskLine),
                  ),
                  how === "done" ? m("taskDoneSent") : m("taskHandedBack"),
                );
              }}
              onLost={onLost}
            />
          ) : null}
          <CommentForm
            busy={busy || gone}
            onSend={(body) => {
              run(sendComment(session, item, body), m("commentSent"));
            }}
          />
        </>
      ) : (
        item.blocks.map((block) => (
          <Card
            key={block.id}
            block={block}
            explanation={(() => {
              const text = explanationFor(item, context.history, block.id);
              return text === null ? null : (
                <Explanation text={text} host={host} testId={`mobile-explanation-${block.id}`} />
              );
            })()}
            busy={busy || gone}
            onSend={(b, drafts, note) => {
              run(sendAnswer(session, item, b.id, toAnswers(b, drafts), note), m("sent"));
            }}
          />
        ))
      )}
      {actions ? (
        <ItemActions
          busy={busy || gone}
          onSnooze={(until) => {
            run(
              snoozeItem(session, item, until),
              m("snoozed", { time: formatDate(new Date(until * 1000)) }),
            );
          }}
          onClose={(reason) => {
            run(closeItem(session, item, reason), m("closed"), "close");
          }}
        />
      ) : null}
      <Failure error={error} action={failedAction} />
    </main>
  );
}

/** The phone's screens on `platform`, starting with the pairing it kept (`initial`). */
export function MobileApp({
  platform,
  initial,
}: {
  readonly platform: Platform;
  readonly initial: Session | null;
}) {
  return (
    <PlatformContext value={platform}>
      <Screens platform={platform} initial={initial} />
    </PlatformContext>
  );
}

function Screens({
  platform,
  initial,
}: {
  readonly platform: Platform;
  readonly initial: Session | null;
}) {
  const [session, setSession] = useState<Session | null>(initial);
  const [lost, setLost] = useState<MobileError | null>(null);
  const [items, setItems] = useState<readonly MobileItem[] | null>(null);
  const list = useMemo(() => (items === null ? null : sections(items)), [items]);
  // The "Remember?" cards (#2236): they count with the questions, but never notify.
  const [memory, setMemory] = useState<readonly PhoneMemoryCard[]>([]);
  const [deciding, setDeciding] = useState<number | null>(null);
  // The cards of merges held back (#3032): they count with the questions, never notify here.
  const [held, setHeld] = useState<readonly PhoneMergeBlock[]>([]);
  const [holding, setHolding] = useState<string | null>(null);
  // The entries the notice's Undo brings back after a removal (#2236).
  const [undoable, setUndoable] = useState<readonly PhoneMemoryEntry[] | null>(null);
  // The count in the tab and the app switcher, like the desktop's badge (#1839), and on the app
  // icon (#2092). Before the first list arrives nothing is known: the icon keeps its number.
  const count = list === null ? 0 : waitingCount(list) + memory.length + held.length;
  useEffect(() => {
    document.title = count > 0 ? `(${String(count)}) Gitoodo` : "Gitoodo";
  }, [count]);
  const listReady = list !== null;
  useEffect(() => {
    if (!listReady) return;
    platform.badge(count, {
      channel: m("badgeChannel"),
      channelHint: m("badgeChannelHint"),
      title: m("notifyChannel"),
      text: m("badgeText", { count }),
    });
  }, [platform, listReady, count]);
  const [updated, setUpdated] = useState<Date | null>(null);
  const [error, setError] = useState<MobileError | null>(null);
  const [loading, setLoading] = useState(false);
  // What "Later" hides, from a desktop that lists it (#2118); never counted.
  const [snoozed, setSnoozed] = useState<readonly SnoozedItem[]>([]);
  const [waking, setWaking] = useState(false);
  const [open, setOpen] = useState<MobileItem | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  // Just paired: the welcome moment shows before the list.
  const [welcome, setWelcome] = useState<string | null>(null);
  // Items that came in after the list was first read: marked "New" until opened.
  const [fresh, setFresh] = useState<ReadonlySet<string>>(() => new Set());
  const known = useRef<ReadonlySet<string> | null>(null);
  // What the desktop offers and whether it speaks a newer protocol (docs/mobile.md,
  // "Compatibility"); until the first sync says otherwise, what this build's version implies.
  const [caps, setCaps] = useState<readonly Capability[]>(() => implied(VERSION));
  const [repoVersion, setRepoVersion] = useState<string | null>(null);
  // The status page (#2115), the releases and the overview (#2060), on a desktop that offers them.
  const [statusRevision, setStatusRevision] = useState<string | null>(null);
  const [releasesRevision, setReleasesRevision] = useState<string | null>(null);
  const [overviewRevision, setOverviewRevision] = useState<string | null>(null);
  const [page, setPage] = useState<Page>("questions");
  const selectPage = useTabSwitch(page, setPage);
  const [newer, setNewer] = useState(false);
  // The way the calls take to the desktop (docs/mobile.md, "Choosing the path").
  const [route, setRoute] = useState<Route>("local");
  const [newerDismissed, setNewerDismissed] = useState(false);
  // A tapped notification's item, until the list has it.
  const wanted = useRef<OpenTarget | null>(null);
  const notify = useNotifications(platform.notifications, session !== null);
  const native = platform.kind === "app";
  const [intro, setIntro] = useState<"first" | "help" | null>(() =>
    shouldShowIntroduction(native, initial !== null, readNotificationChoice() !== null, window)
      ? "first"
      : null,
  );
  useEffect(() => {
    if (native) rememberIntroduction(window);
  }, [native]);
  // "Sound for new questions" (#2113); the ref is read by the list's checks, which outlive a
  // render.
  const [sound, setSound] = useState(readArrivalSound);
  const soundOn = useRef(sound);
  const switchSound = useCallback((on: boolean) => {
    keepArrivalSound(on);
    soundOn.current = on;
    setSound(on);
  }, []);
  // The app left the front since the last list: what came in meanwhile rang as a notification
  // (or waits quietly by choice), so the list back in the front only marks it "New".
  const away = useRef(false);
  useEffect(() => {
    const onHidden = () => {
      if (document.visibilityState !== "visible") away.current = true;
    };
    document.addEventListener("visibilitychange", onHidden);
    return () => {
      document.removeEventListener("visibilitychange", onHidden);
    };
  }, []);
  const [settings, setSettings] = useState(false);
  // The help before pairing (#2116); once paired it sits in the settings.
  const [help, setHelp] = useState(false);
  const openIntroduction = () => {
    setSettings(false);
    setHelp(false);
    setIntro("help");
  };
  const openHelp = useCallback(() => {
    setHelp(true);
  }, []);
  const closeHelp = useCallback(() => {
    setHelp(false);
  }, []);
  const openSettings = useCallback(() => {
    setSettings(true);
  }, []);
  const closeSettings = useCallback(() => {
    setSettings(false);
  }, []);

  // An open item or the settings are a step in the history, so the system's back (Android's
  // button and gesture, a browser's back) closes them instead of leaving the app.
  const layered = open !== null || settings || help || intro === "help";
  useEffect(() => {
    const ours = (history.state as { readonly m?: string } | null)?.m === "layer";
    if (layered && !ours) history.pushState({ m: "layer" }, "");
    // Closed in the app: the step it added goes too.
    if (!layered && ours) history.back();
  }, [layered]);
  useEffect(() => {
    const onBack = () => {
      setSettings(false);
      setIntro((current) => (current === "help" ? null : current));
      setHelp(false);
      setOpen(null);
    };
    window.addEventListener("popstate", onBack);
    return () => {
      window.removeEventListener("popstate", onBack);
    };
  }, []);
  // Where the list stood when an item opened: "back" returns there, not to the top (#1839).
  const listScroll = useRef(0);
  useEffect(() => {
    if (intro !== null) return;
    if (open === null) window.scrollTo(0, listScroll.current);
    else window.scrollTo(0, 0);
  }, [open, intro]);

  const unpairHere = useCallback(
    (reason: MobileError | null) => {
      void platform.forget();
      setSession(null);
      setPage("questions");
      setRepoVersion(null);
      setStatusRevision(null);
      setReleasesRevision(null);
      setOverviewRevision(null);
      setItems(null);
      setSnoozed([]);
      setMemory([]);
      setHeld([]);
      setOpen(null);
      setLost(reason);
      known.current = null;
      setFresh(new Set());
    },
    [platform],
  );

  // The version of the list shown; the desktop sends the list again only when it changed.
  const version = useRef<string | null>(null);
  // One check at a time: a slow desktop never piles up requests.
  const checking = useRef(false);
  // A full read asked for while a check runs (after an answer, "Refresh"): runs right after it.
  const again = useRef(false);
  // Counts the phone's own changes to the list; a check that started before one is stale and
  // would bring an answered item back for a moment.
  const generation = useRef(0);

  // Sets state only once the desktop answered, so the effect below may start it.
  const load = useCallback(
    (full = false) => {
      if (session === null) return;
      if (checking.current) {
        if (full) again.current = true;
        return;
      }
      const check = (since: string | null, quiet = false) => {
        checking.current = true;
        const started = generation.current;
        // Read when the check starts: one started in the front decides by what it brings. A
        // check run again keeps what its first run read.
        const wasAway = quiet || away.current || document.visibilityState !== "visible";
        if (document.visibilityState === "visible") away.current = false;
        syncQuestions(session, since).then(
          (synced) => {
            checking.current = false;
            if (again.current || started !== generation.current) {
              again.current = false;
              check(null, wasAway);
              return;
            }
            version.current = synced.version;
            // The native app's Rust client fills both in for a desktop before the window; the
            // page comes from its desktop and speaks its version.
            const offered = capabilitiesOf(synced, VERSION);
            setCaps(offered);
            setMemory(memoryCards(synced.memory, offered.includes("memory")));
            setHeld(mergeBlockCards(synced.merge_blocks, offered.includes("merge_blocks")));
            const revision = repositoryVersion(synced);
            setRepoVersion(revision);
            const status = statusVersion(synced);
            setStatusRevision(status);
            const releases = releasesVersion(synced);
            setReleasesRevision(releases);
            const overview = overviewVersion(synced);
            setOverviewRevision(overview);
            // A page the desktop no longer offers goes back to the questions.
            setPage((shown) =>
              pageOffered(shown, { repos: revision, status, releases, overview })
                ? shown
                : "questions",
            );
            setNewer(newerPeer(synced));
            setSnoozed(snoozedSorted(synced.snoozed));
            void session.route().then(setRoute);
            if (synced.items !== undefined) {
              const next = synced.items;
              const before = known.current;
              if (before !== null) {
                const arrived = next.map(itemKey).filter((key) => !before.has(key));
                if (arrived.length > 0) setFresh((marked) => new Set([...marked, ...arrived]));
              }
              // In the front a new question sounds once per check (#2113), however many came.
              if (
                arrivalSounds({
                  before,
                  next,
                  key: itemKey,
                  sound: soundOn.current,
                  away: wasAway,
                })
              ) {
                platform.arrived();
              }
              known.current = new Set(next.map(itemKey));
              setItems(next);
            }
            setUpdated(new Date());
            setError(null);
            setLoading(false);
          },
          (err: unknown) => {
            checking.current = false;
            // Nothing listed: the next check still knows the app was away.
            if (wasAway) away.current = true;
            if (again.current) {
              again.current = false;
              check(null, wasAway);
              return;
            }
            const failure = asError(err);
            setLoading(false);
            if (failure.category === "unpaired") unpairHere(failure);
            else setError(failure);
          },
        );
      };
      check(full ? null : version.current);
    },
    [session, unpairHere, platform],
  );

  // A confirmation is a moment, not a state: it goes after a few seconds, one with Undo later.
  const withUndo = undoable !== null;
  useEffect(() => {
    if (notice === null) return undefined;
    const timer = window.setTimeout(
      () => {
        setNotice(null);
        setUndoable(null);
      },
      withUndo ? UNDO_NOTICE_MS : NOTICE_MS,
    );
    return () => {
      window.clearTimeout(timer);
    };
  }, [notice, withUndo]);

  const refresh = useCallback(() => {
    setLoading(true);
    load(true);
  }, [load]);

  // A "Remember?" decision (#2236), as the desktop's card makes it; the reply holds the cards.
  // Ticked entries go one after the other and stop at the first refusal.
  const decide = useCallback(
    (entries: readonly PhoneMemoryEntry[], decision: MemoryDecision, text: string | null) => {
      const [first] = entries;
      if (session === null || first === undefined) return;
      setDeciding(first.id);
      setUndoable(null);
      generation.current += 1;
      const run = async (): Promise<MemoryDecided> => {
        let reply: MemoryDecided = { cards: [], refused: null };
        for (const entry of entries) {
          reply = await decideMemory(session, entry.id, decision, text);
          if (reply.refused !== null) break;
        }
        return reply;
      };
      run().then(
        (reply) => {
          setDeciding(null);
          setMemory(reply.cards);
          if (reply.refused !== null) {
            setNotice(m(reply.refused.code === "decided" ? "memoryDecided" : "memoryRefused"));
            return;
          }
          platform.feel("success");
          if (decision === "remove") {
            setUndoable(entries);
            setNotice(m("memoryRemoved"));
          } else if (decision === "restore") setNotice(m("memoryRestored"));
          else {
            setNotice(m(entries.length > 1 ? "memoryRememberedSelected" : "memoryRemembered"));
          }
        },
        (err: unknown) => {
          setDeciding(null);
          const failure = asError(err);
          if (failure.category === "unpaired") unpairHere(failure);
          else setError(failure);
        },
      );
    },
    [session, platform, unpairHere],
  );

  // "Run the check", "Merge anyway" or "Try again" on a held merge (#3032), as the desktop's card
  // makes it; the reply holds the cards afterwards.
  const hold = useCallback(
    (card: PhoneMergeBlock, action: MergeBlockAction, requested: string) => {
      if (session === null) return;
      setHolding(cardKey(card));
      generation.current += 1;
      actOnMergeBlock(session, card, action).then(
        (cards) => {
          setHolding(null);
          setHeld(mergeBlockCards(cards, true));
          platform.feel("success");
          setNotice(requested);
        },
        (err: unknown) => {
          setHolding(null);
          const failure = asError(err);
          if (failure.category === "unpaired") unpairHere(failure);
          else setError(failure);
        },
      );
    },
    [session, platform, unpairHere],
  );

  // Brings a snoozed question back at once, as the desktop's "Show again" (#2118).
  const wake = useCallback(
    (item: SnoozedItem) => {
      if (session === null) return;
      setWaking(true);
      generation.current += 1;
      unsnoozeItem(session, item).then(
        () => {
          setWaking(false);
          platform.feel("success");
          setSnoozed((shown) => shown.filter((other) => !stillListed([item], other)));
          setNotice(m("wokenBack"));
          refresh();
        },
        (err: unknown) => {
          setWaking(false);
          const failure = asError(err);
          if (failure.category === "unpaired") unpairHere(failure);
          else setError(failure);
        },
      );
    },
    [session, platform, refresh, unpairHere],
  );

  useEffect(() => {
    if (session === null) return undefined;
    version.current = null;
    load(true);
    const onVisible = () => {
      if (document.visibilityState === "visible") load();
    };
    const timer = window.setInterval(onVisible, CHECK_MS);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [session, load]);

  const onPaired = useCallback(
    (paired: Session) => {
      platform.feel("success");
      chime();
      setLost(null);
      setWelcome(paired.host);
      setSession(paired);
    },
    [platform],
  );
  const endWelcome = useCallback(() => {
    setWelcome(null);
  }, []);

  const openItem = useCallback((item: MobileItem) => {
    setNotice(null);
    listScroll.current = window.scrollY;
    setFresh((marked) => {
      if (!marked.has(itemKey(item))) return marked;
      const rest = new Set(marked);
      rest.delete(itemKey(item));
      return rest;
    });
    setOpen(item);
  }, []);

  // A tapped notification opens its item, once the list has it (at once when it already does).
  useEffect(() => {
    const target = wanted.current;
    if (target === null || items === null) return;
    wanted.current = null;
    const item = items.find(
      (other) =>
        other.account === target.account &&
        other.repo === target.repo &&
        other.number === target.number,
    );
    if (item !== undefined) {
      setWelcome(null);
      openItem(item);
    }
  }, [items, openItem]);

  useEffect(() => {
    const notifications = platform.notifications;
    if (notifications === null || session === null) return undefined;
    let live = true;
    const want = (target: OpenTarget | null) => {
      if (!live || target === null) return;
      wanted.current = target;
      load(true);
    };
    // Tapped while the app was closed: the app starts and asks once.
    const take = () => {
      if (document.visibilityState === "visible") {
        notifications.takeOpen().then(want, () => undefined);
      }
    };
    take();
    document.addEventListener("visibilitychange", take);
    const stop = notifications.onOpen(want);
    return () => {
      live = false;
      document.removeEventListener("visibilitychange", take);
      void stop.then((unlisten) => {
        unlisten();
      });
    };
  }, [platform, session, load]);

  if (intro !== null) {
    return (
      <Introduction
        apple={platform.notifications?.apple ?? false}
        replay={intro === "help"}
        onAllow={notify.turnOn}
        onDone={(deferNotifications) => {
          if (intro === "first" && deferNotifications) notify.later();
          setIntro(null);
        }}
      />
    );
  }

  const pages = navPages({
    repos: repoVersion,
    status: statusRevision,
    releases: releasesRevision,
    overview: overviewRevision,
  });
  const tabs = showTabBar({
    paired: session !== null,
    covered:
      welcome !== null ||
      open !== null ||
      settings ||
      versionScreen(error, platform.kind === "app") !== null,
    pages,
  });

  return (
    <div className={tabs ? "m-app m-tabbed" : "m-app"}>
      <Header
        host={session?.host ?? null}
        reachable={error?.category !== "network"}
        relay={route === "relay"}
        onSettings={session === null || welcome !== null ? null : openSettings}
        onHelp={session === null ? openHelp : null}
      />
      {tabs ? (
        <TabBar
          pages={pages}
          current={page}
          waiting={count}
          onSelect={(next) => {
            if (native && next !== page) platform.feel("tap");
            selectPage(next);
          }}
        />
      ) : null}
      {settings && session !== null ? (
        <Settings
          session={session}
          caps={caps}
          reachable={error?.category !== "network"}
          notify={notify}
          sound={sound}
          onSound={switchSound}
          onUnpair={() => {
            setSettings(false);
            unpairHere(null);
          }}
          onIntroduction={native ? openIntroduction : null}
          onClose={closeSettings}
        />
      ) : null}
      {help && session === null ? <HelpSheet onClose={closeHelp} /> : null}
      {session === null ? (
        <Unpaired onPaired={onPaired} reason={lost} onIntroduction={openIntroduction} />
      ) : welcome !== null ? (
        <Welcome host={welcome} onDone={endWelcome} />
      ) : error !== null && versionScreen(error, platform.kind === "app") !== null ? (
        <Incompatible error={error} onRetry={refresh} />
      ) : open !== null ? (
        <Detail
          key={itemKey(open)}
          item={items?.find((item) => itemKey(item) === itemKey(open)) ?? open}
          session={session}
          caps={caps}
          gone={items !== null && !stillListed(items, open)}
          onBack={() => {
            setOpen(null);
          }}
          onLost={unpairHere}
          onDone={(text) => {
            // Answered, commented, closed, finished or put off: the desktop no longer lists it,
            // so it leaves here at once instead of with the next check (#1873).
            const done = open;
            platform.feel("success");
            generation.current += 1;
            setItems((shown) =>
              shown === null ? shown : shown.filter((other) => !stillListed([done], other)),
            );
            // The notice stands at the top of the list.
            listScroll.current = 0;
            setNotice(text);
            setPage("questions");
            setOpen(null);
            refresh();
          }}
        />
      ) : page === "status" && statusRevision !== null ? (
        <Status session={session} revision={statusRevision} platform={platform} />
      ) : page === "releases" && releasesRevision !== null ? (
        <Releases session={session} revision={releasesRevision} platform={platform} />
      ) : page === "overview" && overviewRevision !== null ? (
        <Overview
          session={session}
          revision={overviewRevision}
          platform={platform}
          list={list}
          onOpen={openItem}
          onQuestions={() => {
            selectPage("questions");
          }}
          onStatus={
            statusRevision === null
              ? null
              : () => {
                  selectPage("status");
                }
          }
          onReleases={() => {
            selectPage("releases");
          }}
        />
      ) : page === "repos" && repoVersion !== null ? (
        // The page shows its own read's failure, as the other pages do (#2193).
        <Repositories
          session={session}
          revision={repoVersion}
          platform={platform}
          onChange={refresh}
        />
      ) : (
        <List
          banner={(() => {
            const text = newerText(newer, newerDismissed, platform.kind === "app");
            return text === null ? null : (
              <NewerBanner
                text={text}
                onDismiss={() => {
                  setNewerDismissed(true);
                }}
              />
            );
          })()}
          list={list}
          updated={updated}
          error={error}
          loading={loading}
          notice={notice}
          fresh={fresh}
          extra={
            <NotifyCard
              state={notify.state}
              apple={platform.notifications?.apple ?? false}
              onOn={() => {
                void notify.turnOn();
              }}
              onLater={notify.later}
            />
          }
          onOpen={openItem}
          onRefresh={refresh}
          snoozed={caps.includes("snoozed") ? snoozed : []}
          waking={waking}
          onWake={wake}
          memory={memory}
          deciding={deciding}
          onDecide={decide}
          held={held}
          holding={holding}
          onHold={hold}
          onUndo={
            undoable === null
              ? null
              : () => {
                  const back = undoable;
                  setNotice(null);
                  decide(back, "restore", null);
                }
          }
        />
      )}
    </div>
  );
}
