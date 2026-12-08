import { useEffect, useRef, useState } from "react";

import { Icon } from "../ui/Icon";
import { Lockup, LogoMark } from "../ui/Logo";
import { m } from "./texts";

const PAGES = [
  { title: "introPurpose", body: "introPurposeBody", icon: null },
  { title: "introNetwork", body: "introNetworkBody", icon: "terminal" },
  { title: "introPair", body: "scanSteps", icon: "camera" },
  { title: "notifyTitle", body: "notifyHint", icon: "bell" },
] as const;

export function Introduction({
  apple,
  replay,
  onAllow,
  onDone,
}: {
  readonly apple: boolean;
  readonly replay: boolean;
  readonly onAllow: () => Promise<void>;
  readonly onDone: (deferNotifications: boolean) => void;
}) {
  const [step, setStep] = useState(0);
  const [asking, setAsking] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const page = PAGES[step] ?? PAGES[0];
  const last = step === PAGES.length - 1;

  useEffect(() => {
    window.scrollTo(0, 0);
    heading.current?.focus({ preventScroll: true });
  }, [step]);

  async function allow() {
    setAsking(true);
    await onAllow();
    onDone(false);
  }

  return (
    <div className="m-app m-intro-shell">
      <header className="m-header m-intro-header" data-testid="mobile-intro-header">
        <Lockup height={22} label="Gitoodo" />
        <button
          type="button"
          data-testid="mobile-intro-skip"
          className="m-link"
          disabled={asking}
          onClick={() => {
            onDone(true);
          }}
        >
          {m("introSkip")}
        </button>
      </header>
      <main className="m-main m-intro" data-testid="mobile-introduction">
        <div
          className="m-intro-progress"
          role="progressbar"
          aria-label={m("introTitle")}
          aria-valuemin={0}
          aria-valuemax={PAGES.length}
          aria-valuenow={step + 1}
        >
          {PAGES.map(({ title }, index) => (
            <span key={title} data-current={index === step} />
          ))}
        </div>
        <div className="m-intro-content">
          <div className="m-intro-art">
            {page.icon === null ? <LogoMark size={80} /> : <Icon name={page.icon} />}
          </div>
          <h1 className="m-title" tabIndex={-1} ref={heading}>
            {m(page.title)}
          </h1>
          <p className="m-muted">{m(last && apple ? "notifyHintApple" : page.body)}</p>
        </div>
        <div className="m-intro-actions">
          <button
            type="button"
            data-testid="mobile-intro-next"
            className="m-button"
            disabled={asking}
            onClick={() => {
              if (last) void allow();
              else setStep(step + 1);
            }}
          >
            {m(last ? "notifyOn" : "introNext")}
          </button>
          {last ? (
            <button
              type="button"
              data-testid="mobile-intro-later"
              className="m-button m-quiet"
              disabled={asking}
              onClick={() => {
                onDone(true);
              }}
            >
              {m(replay ? "settingsClose" : "notifyLater")}
            </button>
          ) : null}
          {step > 0 ? (
            <button
              type="button"
              data-testid="mobile-intro-back"
              className="m-link"
              disabled={asking}
              onClick={() => {
                setStep(step - 1);
              }}
            >
              {m("introBack")}
            </button>
          ) : null}
        </div>
      </main>
    </div>
  );
}
