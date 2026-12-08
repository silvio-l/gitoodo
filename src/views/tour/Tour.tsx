import {
  createContext,
  use,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { getSettings, saveSettings } from "../../core/api";
import { track } from "../../core/usage";
import { t, useLanguage } from "../../i18n";
import { isPageView, useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { showModalWithOpener } from "../../ui/modalDialog";
import { useHelpCenter } from "../help/HelpCenter";
import {
  nextStep,
  placeBubble,
  previousStep,
  shouldOffer,
  tourSteps,
  type Rect,
  type Side,
  type TourStep,
} from "./model";
import "./Tour.css";

interface TourApi {
  /** Starts the tour at its first step, over the current main view. */
  readonly start: () => void;
}

const TourContext = createContext<TourApi | null>(null);

export function useTour(): TourApi {
  const api = use(TourContext);
  if (api === null) throw new Error("useTour outside TourProvider");
  return api;
}

/** Stores that the tour was shown, so it is offered only once. */
function markSeen(): void {
  getSettings()
    .then(async (settings) => {
      if (settings.tour !== "seen") await saveSettings({ ...settings, tour: "seen" });
    })
    .catch(() => {
      // Logged by the api layer; at worst the tour is offered once more.
    });
}

/**
 * Introduction tour ("Einstiegstour"), rendered once for the whole app. It starts by itself once
 * after a full onboarding (settings `tour: "pending"`), as soon as a main view shows and no dialog is
 * open, and again from the help center.
 */
export function TourProvider({ children }: { readonly children: ReactNode }) {
  const router = useRouter();
  const help = useHelpCenter();
  const onPage = isPageView(router.view);
  const [steps, setSteps] = useState<readonly TourStep[] | null>(null);
  const [pending, setPending] = useState(false);
  const starting = useRef(false);
  const { showTab, tab } = router;
  const leavePage = useRef<(() => void) | null>(null);
  useEffect(() => {
    leavePage.current = onPage
      ? () => {
          showTab(tab);
        }
      : null;
  }, [onPage, showTab, tab]);

  const start = useCallback(() => {
    if (starting.current) return;
    starting.current = true;
    // The steps point at the main navigation: a page (settings, repo) gives way to its tab.
    leavePage.current?.();
    markSeen();
    void getSettings()
      .catch(() => null)
      .then((settings) => {
        starting.current = false;
        setSteps(tourSteps(settings?.app_mode === "orchestrator"));
        track({ type: "tour", action: "started" });
      });
  }, []);

  useEffect(() => {
    help.bindTour(start);
    return () => {
      help.bindTour(null);
    };
  }, [help, start]);

  // Read once: the app mounts right after the onboarding has stored the pending tour.
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live && settings.tour === "pending") setPending(true);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  // Offered over a main view in a visible window; a page or an open dialog makes it wait.
  useEffect(() => {
    if (!pending || onPage) return;
    let timer = 0;
    const check = () => {
      const dialogOpen = document.querySelector("dialog[open]") !== null;
      if (shouldOffer("pending", onPage, dialogOpen) && document.visibilityState === "visible") {
        setPending(false);
        start();
      } else {
        timer = window.setTimeout(check, 1000);
      }
    };
    timer = window.setTimeout(check, 0);
    return () => {
      window.clearTimeout(timer);
    };
  }, [pending, onPage, start]);

  // Every way out except the last step's button counts as skipped.
  const close = useCallback((finished = false) => {
    track({ type: "tour", action: finished ? "finished" : "skipped" });
    setSteps(null);
  }, []);

  const value = useMemo<TourApi>(() => ({ start }), [start]);
  return (
    <TourContext value={value}>
      {children}
      {steps !== null && <Tour steps={steps} onClose={close} />}
    </TourContext>
  );
}

/** The highlighted element of a step, if it is shown in this layout. */
function targetOf(step: TourStep | undefined, dialog: HTMLElement | null): HTMLElement | null {
  if (step?.target == null) return null;
  const found = [...document.querySelectorAll<HTMLElement>(`[data-testid="${step.target}"]`)].find(
    (element) => dialog?.contains(element) !== true && element.getClientRects().length > 0,
  );
  return found ?? null;
}

function rectOf(element: HTMLElement): Rect {
  const box = element.getBoundingClientRect();
  return { top: box.top, left: box.left, width: box.width, height: box.height };
}

interface Layout {
  readonly spot: Rect | null;
  readonly side: Side;
  readonly top: number;
  readonly left: number;
}

/** Room around the highlighted element inside the spotlight. */
const PAD = 4;

function Tour({
  steps,
  onClose,
}: {
  readonly steps: readonly TourStep[];
  readonly onClose: (finished?: boolean) => void;
}) {
  useLanguage();
  const dialog = useRef<HTMLDialogElement>(null);
  const bubble = useRef<HTMLDivElement>(null);
  const primary = useRef<HTMLButtonElement>(null);
  const ids = useId();
  const [index, setIndex] = useState(0);
  const [layout, setLayout] = useState<Layout | null>(null);
  const step = steps[index];
  const last = nextStep(index, steps.length) === null;

  // Opened before the placement below: a closed dialog measures its bubble as 0 x 0, which put the
  // centred first step half outside the window.
  useLayoutEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  // Spotlight and bubble follow the step's element, also when the window changes size.
  useLayoutEffect(() => {
    const place = () => {
      const box = bubble.current;
      if (box === null) return;
      const target = targetOf(step, dialog.current);
      const spot = target === null ? null : rectOf(target);
      const padded =
        spot === null
          ? null
          : {
              top: spot.top - PAD,
              left: spot.left - PAD,
              width: spot.width + 2 * PAD,
              height: spot.height + 2 * PAD,
            };
      const placed = placeBubble(
        padded,
        { width: box.offsetWidth, height: box.offsetHeight },
        { width: window.innerWidth, height: window.innerHeight },
        document.documentElement.dir === "rtl",
      );
      setLayout({ spot: padded, ...placed });
    };
    place();
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("resize", place);
    };
  }, [step]);

  // Each step puts focus on its main button, so Enter walks through the tour.
  useEffect(() => {
    primary.current?.focus();
  }, [index]);

  const forward = () => {
    const next = nextStep(index, steps.length);
    if (next === null) onClose(true);
    else setIndex(next);
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDialogElement>) => {
    if (event.key === "Escape") {
      // Escape skips the tour; handled here, so the views behind do not also act on it.
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }
  };

  if (step === undefined) return null;
  return (
    <dialog
      ref={dialog}
      className="tour"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-text`}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      data-testid="tour"
    >
      {layout?.spot != null ? (
        <div
          className="tour__spot"
          aria-hidden="true"
          style={{
            top: layout.spot.top,
            left: layout.spot.left,
            width: layout.spot.width,
            height: layout.spot.height,
          }}
          data-testid="tour-spot"
        />
      ) : (
        <div className="tour__shade" aria-hidden="true" />
      )}
      <div
        ref={bubble}
        className="tour__bubble"
        data-side={layout?.side ?? "center"}
        style={{
          top: layout?.top ?? 0,
          left: layout?.left ?? 0,
          visibility: layout === null ? "hidden" : undefined,
        }}
        data-testid={`tour-step-${step.id}`}
      >
        <p className="tour__progress" data-testid="tour-progress">
          {t("tour.progress", { step: index + 1, total: steps.length })}
        </p>
        <h2 className="tour__title" id={`${ids}-title`}>
          {t(step.title)}
        </h2>
        <p className="tour__text" id={`${ids}-text`}>
          {t(step.text)}
        </p>
        <div className="tour__actions">
          {!last && (
            <button
              type="button"
              className="tour__skip"
              onClick={() => {
                onClose();
              }}
              data-testid="tour-skip"
            >
              {t("tour.skip")}
            </button>
          )}
          <span className="tour__spacer" />
          {index > 0 && (
            <Button
              variant="secondary"
              onClick={() => {
                setIndex(previousStep(index));
              }}
              data-testid="tour-back"
            >
              {t("tour.back")}
            </Button>
          )}
          <Button ref={primary} variant="primary" onClick={forward} data-testid="tour-next">
            {t(index === 0 ? "tour.start" : last ? "tour.done" : "tour.next")}
          </Button>
        </div>
      </div>
    </dialog>
  );
}
