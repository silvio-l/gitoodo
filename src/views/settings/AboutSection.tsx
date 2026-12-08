import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  buildVariant,
  checkForUpdates,
  openStoreReview,
  openUrl,
  ratingStatus,
  type RatingStatus,
  type UpdateOutcome,
} from "../../core/api";
import {
  builtAt,
  channelOf,
  detailsText,
  formatBuildTime,
  fullCommit,
  isDevBuild,
  osName,
  shortCommit,
  STORE_NAMES,
} from "../../core/buildIdentity";
import { projectUrl, websiteUrl } from "../../core/buildConfig";
import type { BuildIdentity } from "../../core/types";
import { lang, LOCALES, t } from "../../i18n";
import { useBuildIdentity } from "../../state/buildIdentity";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Lockup } from "../../ui/Logo";
import { useFeedback } from "../feedback/FeedbackDialog";
import { AutoUpdateSwitch } from "../update/AutoUpdateSwitch";
import { phaseBusy, phaseLine } from "../update/model";
import { useSelfUpdate } from "../../state/selfUpdate";
import {
  licenseUrl,
  privacyUrl,
  listenUpdateCheck,
  updateCheckVisible,
  updateMessageKey,
} from "./about";
import { StoreReviewButton } from "./StoreReviewButton";
import "./About.css";

type Copied = "link" | "details" | "commit" | null;

function variantText(info: BuildIdentity): string {
  const channel = channelOf(info);
  const name =
    channel === "direct"
      ? t("about.variantDirect")
      : channel === "store"
        ? t("about.variantStore")
        : STORE_NAMES[channel];
  return info.test_access === true ? `${name}, ${t("about.testAccess")}` : name;
}

function systemText(info: BuildIdentity): string {
  const name = osName(info) ?? t("about.unknown");
  return info.arch === undefined || info.arch === "" ? name : `${name} (${info.arch})`;
}

/** One row of the facts list: label, value, optional action at the trailing end. */
function Fact({
  id,
  label,
  children,
  action,
}: {
  readonly id: string;
  readonly label: string;
  readonly children: ReactNode;
  readonly action?: ReactNode;
}) {
  return (
    <div className="about__fact" data-testid={`about-${id}`}>
      <dt className="about__label">{label}</dt>
      <dd className="about__value">
        <span className="about__text">{children}</span>
        {action}
      </dd>
    </div>
  );
}

/** A link out of the app: opens in the browser, says so to screen readers. */
function ExternalLink({
  id,
  label,
  url,
  onOpen,
}: {
  readonly id: string;
  readonly label: string;
  readonly url: string;
  readonly onOpen: (url: string) => void;
}) {
  if (url === "") return null;
  return (
    <a
      className="about__link"
      href={url}
      title={t("help.opensBrowser")}
      onClick={(event) => {
        event.preventDefault();
        onOpen(url);
      }}
      data-testid={`about-link-${id}`}
    >
      {label}
      <Icon name="external" />
      <span className="visually-hidden">{`(${t("help.opensBrowser")})`}</span>
    </a>
  );
}

/**
 * "Über Gitoodo": the lockup and what Gitoodo is, then this build (version, commit, build time in
 * the user's zone, variant, system, licence) with "Details kopieren" for bug reports, then the
 * links, feedback, rate and share, and the update check of direct builds. Opened from the status
 * bar version, the app menu, the help menu and the settings.
 */
export function AboutSection() {
  const build = useBuildIdentity();
  const info = build === "failed" ? null : build;
  const { openSupport } = useRouter();
  const [failed, setFailed] = useState(false);
  const [copied, setCopied] = useState<Copied>(null);
  const [busy, setBusy] = useState(false);
  const [showUpdate, setShowUpdate] = useState(false);
  const [checking, setChecking] = useState(false);
  const [update, setUpdate] = useState<UpdateOutcome | null>(null);
  const feedback = useFeedback();
  // The direct macOS build installs the update itself (#1569); elsewhere "Download" stays.
  const self = useSelfUpdate();
  const canInstall = self.state?.supported === true;
  const phase = self.state?.phase ?? { kind: "idle" };
  const updating = phaseBusy(phase);
  const phaseText = phaseLine(phase);
  // Store builds with a store ID offer "rate in the store" (#712); unknown means no button.
  const [rating, setRating] = useState<RatingStatus | null>(null);
  useEffect(() => {
    ratingStatus().then(setRating, () => {
      setRating(null);
    });
  }, []);
  const check = () => {
    setChecking(true);
    setUpdate(null);
    checkForUpdates()
      .then(setUpdate, () => {
        setUpdate({ kind: "failed" });
      })
      .finally(() => {
        setChecking(false);
      });
  };
  // Bumped by a help menu request: the update row scrolls into view (below the fold otherwise).
  const [reveal, setReveal] = useState(0);
  const updateRow = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (reveal > 0) updateRow.current?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [reveal, showUpdate]);
  useEffect(() => {
    let live = true;
    let stop: (() => void) | null = null;
    buildVariant().then(
      (variant) => {
        if (!live) return;
        const visible = updateCheckVisible(variant);
        setShowUpdate(visible);
        // "Nach Updates suchen" in the help menu checks here at once and shows the result (#202).
        if (visible)
          stop = listenUpdateCheck(() => {
            setReveal((count) => count + 1);
            check();
          });
      },
      () => {
        if (live) setShowUpdate(false);
      },
    );
    return () => {
      live = false;
      stop?.();
    };
  }, []);

  const run = (action: () => Promise<void>) => {
    setFailed(false);
    setCopied(null);
    setBusy(true);
    void Promise.resolve()
      .then(action)
      .catch(() => {
        setFailed(true);
      })
      .finally(() => {
        setBusy(false);
      });
  };
  const copy = (text: string, what: Exclude<Copied, null>) => {
    run(async () => {
      await navigator.clipboard.writeText(text);
      setCopied(what);
    });
  };
  const open = (url: string) => {
    run(() => openUrl(url));
  };

  const unknown = t("about.unknown");
  const date = info === null ? null : builtAt(info);
  const commit = info === null ? null : fullCommit(info);
  const dev = info !== null && isDevBuild(info);

  return (
    <section className="about" aria-labelledby="about-title" data-testid="settings-about">
      {/* The page above shows the same title; this one only names the section. */}
      <h2 className="visually-hidden" id="about-title" aria-hidden="true">
        {t("about.title")}
      </h2>
      <div className="about__hero">
        <span className="about__lockup" data-testid="about-logo">
          <Lockup height={40} label="Gitoodo" />
        </span>
        <p className="about__tagline">{t("about.tagline")}</p>
      </div>

      <h3 className="about__heading">{t("about.detailsTitle")}</h3>
      <Card className="about__card">
        <dl className="about__facts">
          <Fact id="version" label={t("about.version")}>
            <bdi>{info?.version ?? "…"}</bdi>
          </Fact>
          <Fact
            id="commit"
            label={t("about.commit")}
            action={
              commit !== null && (
                <button
                  type="button"
                  className="about__icon-button"
                  aria-label={t("about.copyCommit")}
                  title={t("about.copyCommit")}
                  disabled={busy}
                  onClick={() => {
                    copy(commit, "commit");
                  }}
                  data-testid="about-copy-commit"
                >
                  <Icon name="copy" />
                </button>
              )
            }
          >
            {info === null ? (
              "…"
            ) : commit === null ? (
              unknown
            ) : (
              <code className="about__code" title={commit}>
                {shortCommit(info)}
              </code>
            )}
          </Fact>
          <Fact id="built" label={t("about.builtAt")}>
            {info === null ? (
              "…"
            ) : date === null ? (
              unknown
            ) : (
              <time dateTime={date.toISOString()} title={date.toISOString()}>
                {formatBuildTime(date, LOCALES[lang])}
              </time>
            )}
          </Fact>
          <Fact id="variant" label={t("about.variant")}>
            {info === null ? "…" : variantText(info)}
          </Fact>
          <Fact id="system" label={t("about.system")}>
            {info === null ? "…" : <bdi>{systemText(info)}</bdi>}
          </Fact>
          <Fact id="license" label={t("about.license")}>
            {licenseUrl(projectUrl) === "" ? (
              t("about.licenseMit")
            ) : (
              <ExternalLink
                id="license"
                label={t("about.licenseMit")}
                url={licenseUrl(projectUrl)}
                onOpen={open}
              />
            )}
          </Fact>
        </dl>
        {dev && (
          <p className="about__dev" data-testid="about-dev-build">
            <Icon name="flag" />
            {t("about.devBuild")}
          </p>
        )}
        <div className="about__copy">
          <Button
            variant="secondary"
            busy={busy}
            disabled={info === null}
            data-testid="about-copy-details"
            aria-describedby="about-copy-hint"
            onClick={() => {
              if (info !== null) copy(detailsText(info), "details");
            }}
          >
            <Icon name="copy" />
            {t("about.copyDetails")}
          </Button>
          <span className="about__hint" id="about-copy-hint">
            {t("about.copyDetailsHint")}
          </span>
        </div>
      </Card>

      <h3 className="about__heading">{t("about.linksTitle")}</h3>
      <Card className="about__card">
        <ul className="about__links">
          <li>
            <ExternalLink id="website" label={t("about.website")} url={websiteUrl} onOpen={open} />
          </li>
          <li>
            <ExternalLink id="source" label={t("about.source")} url={projectUrl} onOpen={open} />
          </li>
          <li>
            <ExternalLink id="privacy" label={t("about.privacy")} url={privacyUrl} onOpen={open} />
          </li>
        </ul>
        <p className="about__hint" data-testid="settings-feedback-hint">
          {t("settings.feedbackHint")}
        </p>
        <div className="about__actions">
          {feedback.available && (
            <Button variant="secondary" data-testid="settings-feedback" onClick={feedback.open}>
              {t("settings.feedback")}
            </Button>
          )}
          <Button variant="secondary" data-testid="about-support" onClick={openSupport}>
            <Icon name="heart" />
            {t("about.support")}
          </Button>
          <Button
            variant="secondary"
            busy={busy}
            data-testid="settings-recommend"
            onClick={() => {
              copy(projectUrl, "link");
            }}
          >
            {t("settings.recommend")}
          </Button>
          <StoreReviewButton
            status={rating}
            disabled={busy}
            onClick={() => {
              run(openStoreReview);
            }}
          />
        </div>
        {showUpdate && (
          <div className="about__actions" ref={updateRow}>
            <Button
              variant="secondary"
              busy={checking || updating}
              data-testid="settings-update-check"
              onClick={check}
            >
              {checking ? t("settings.updateChecking") : t("settings.updateCheck")}
            </Button>
            {phase.kind === "ready" ? (
              <Button
                variant="primary"
                data-testid="settings-update-restart"
                onClick={self.install}
              >
                {t("selfUpdate.restart")}
              </Button>
            ) : (
              update?.kind === "available" &&
              canInstall && (
                <Button
                  variant="primary"
                  busy={updating}
                  data-testid="settings-update-install"
                  onClick={self.install}
                >
                  {t("selfUpdate.now")}
                </Button>
              )
            )}
            {update?.kind === "available" && (!canInstall || phase.kind === "failed") && (
              <Button
                variant="secondary"
                data-testid="settings-update-download"
                onClick={() => {
                  open(update.url);
                }}
              >
                {t("settings.updateDownload")}
              </Button>
            )}
          </div>
        )}
        {showUpdate && (
          <p role="status" className="about__status" data-testid="settings-update-status">
            {phaseText !== null
              ? t(
                  phaseText.key,
                  phaseText.version === undefined ? undefined : { version: phaseText.version },
                )
              : update === null
                ? ""
                : update.kind === "available"
                  ? t("settings.updateAvailable", { version: update.version })
                  : t(updateMessageKey(update.kind))}
          </p>
        )}
        {showUpdate && canInstall && <AutoUpdateSwitch />}
      </Card>
      {/* One live region for every copy action, outside the cards so it is never clipped. */}
      <p role="status" className="about__status" data-testid="about-copy-status">
        {copied === "details" && t("about.copied")}
        {copied === "commit" && t("about.commitCopied")}
        {copied === "link" && t("settings.linkCopied")}
      </p>
      {(failed || build === "failed") && (
        <ErrorBar message={t("settings.aboutFailed")} testId="settings-about-error" />
      )}
    </section>
  );
}
