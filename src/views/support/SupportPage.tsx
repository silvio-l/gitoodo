import { useRef, useState } from "react";
import { openUrl } from "../../core/api";
import { t, type MessageKey } from "../../i18n";
import { useSupport } from "../../state/support";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Page } from "../settings/GeneralPages";
import bmacLogo from "../../assets/support/buymeacoffee.svg";
import githubLogo from "../../assets/support/github-sponsors.svg";
import kofiLogo from "../../assets/support/kofi.svg";
import paypalLogo from "../../assets/support/paypal.svg";
import { paymentLinksAllowed, supportWays, type PaymentWay } from "./logic";
import { supportLinks } from "./links";
import { useSupportChannel } from "./useSupportChannel";
import { Card } from "../../ui/Card";
import { ListRow } from "../../ui/ListRow";
import { SectionHeader } from "../../ui/SectionHeader";
import "./Support.css";

const WAY: Readonly<
  Record<
    PaymentWay,
    {
      readonly logo: string;
      readonly name: MessageKey;
      readonly rhythm: MessageKey;
      readonly label: MessageKey;
    }
  >
> = {
  paypal: {
    logo: paypalLogo,
    name: "support.paypal",
    rhythm: "support.paypalRhythm",
    label: "support.paypalLabel",
  },
  kofi: {
    logo: kofiLogo,
    name: "support.kofi",
    rhythm: "support.kofiRhythm",
    label: "support.kofiLabel",
  },
  github: {
    logo: githubLogo,
    name: "support.github",
    rhythm: "support.githubRhythm",
    label: "support.githubLabel",
  },
  bmac: {
    logo: bmacLogo,
    name: "support.bmac",
    rhythm: "support.bmacRhythm",
    label: "support.bmacLabel",
  },
};

type Problem = "open" | "copy" | null;

/** One payment service: brand tile, name, rhythm; opens the provider in the browser. */
function WayRow({
  way,
  onOpen,
}: {
  readonly way: PaymentWay;
  readonly onOpen: (way: PaymentWay) => void;
}) {
  const info = WAY[way];
  return (
    <li>
      <ListRow
        className="support-way"
        leading={
          <span className={`support-tile support-tile--${way}`} aria-hidden="true">
            <img src={info.logo} alt="" width="16" height="16" />
          </span>
        }
        label={t(info.name)}
        value={t(info.rhythm)}
        valueClassName="support-way__rhythm"
        trailing="external"
        aria-label={t(info.label)}
        title={t("support.opensBrowser")}
        onClick={() => {
          onOpen(way);
        }}
        data-testid={`support-${way}`}
      />
    </li>
  );
}

/** "Entwicklung unterstützen": payment ways where the channel allows them, star and share always. */
export function SupportPage({
  backLabel,
  onBack,
}: {
  /** Parent page: the settings, or the tab when opened from the ask or the footer (#84). */
  readonly backLabel: string;
  readonly onBack: () => void;
}) {
  const channel = useSupportChannel();
  const { linkOpened } = useSupport();
  // Guards double triggers without disabling the focused button (disabling drops focus to BODY, #1123).
  const busy = useRef(false);
  const [copied, setCopied] = useState(false);
  const [problem, setProblem] = useState<Problem>(null);

  const money = channel !== null && paymentLinksAllowed(channel);
  const ways = channel === null ? null : supportWays(channel, supportLinks);

  const run = (kind: Exclude<Problem, null>, action: () => Promise<void>) => {
    if (busy.current) return;
    setProblem(null);
    setCopied(false);
    busy.current = true;
    void Promise.resolve()
      .then(action)
      .catch(() => {
        setProblem(kind);
      })
      .finally(() => {
        busy.current = false;
      });
  };

  const openWay = (way: PaymentWay) => {
    run("open", async () => {
      await openUrl(supportLinks[way]);
      linkOpened();
    });
  };

  const missing =
    ways === null || ways.missing.length === 0
      ? null
      : ways.missing
          .map((way) => (way === "project" ? t("support.missingProject") : t(WAY[way].name)))
          .join(", ");

  return (
    <Page
      page="support"
      title={t("support.title")}
      {...(channel === null ? {} : { hint: t(money ? "support.intro" : "support.introFree") })}
      backLabel={backLabel}
      onBack={onBack}
    >
      {/* The skeleton is hidden from screen readers; this line says what it stands for (#337). */}
      <p className="visually-hidden" role="status">
        {ways === null ? t("support.loading") : ""}
      </p>
      {ways === null && (
        <Card aria-hidden="true" data-testid="support-loading">
          {[0, 1, 2].map((i) => (
            <div key={i} className="list-row list-row--skeleton">
              <span className="settings-skeleton" />
            </div>
          ))}
        </Card>
      )}
      {ways !== null && ways.primary.length + ways.more.length > 0 && (
        <section className="settings-section support-ways" data-testid="support-ways">
          <Card as="ul">
            {ways.primary.map((way) => (
              <WayRow key={way} way={way} onOpen={openWay} />
            ))}
          </Card>
          {ways.more.length > 0 && (
            <details className="support-more" data-testid="support-more">
              <summary className="support-more__summary" data-testid="support-more-toggle">
                <Icon name="chevron" />
                {t("support.more")}
              </summary>
              <Card as="ul">
                {ways.more.map((way) => (
                  <WayRow key={way} way={way} onOpen={openWay} />
                ))}
              </Card>
            </details>
          )}
          <p className="support-note">{t("support.amountHint")}</p>
        </section>
      )}
      {ways?.project === true && (
        <section
          className="settings-section"
          aria-labelledby="support-free-title"
          data-testid="support-free"
        >
          <SectionHeader
            title={t("support.freeTitle")}
            id="support-free-title"
            testId="support-free-title"
          />
          <Card as="ul">
            <li>
              <ListRow
                className="support-row"
                leading={<Icon name="star" />}
                label={t("support.star")}
                trailing="external"
                aria-label={t("support.starLabel")}
                title={t("support.opensBrowser")}
                onClick={() => {
                  run("open", () => openUrl(supportLinks.project));
                }}
                data-testid="support-star"
              />
            </li>
            <li>
              <ListRow
                className="support-row"
                leading={<Icon name="copy" />}
                label={t("support.share")}
                onClick={() => {
                  run("copy", async () => {
                    await navigator.clipboard.writeText(supportLinks.project);
                    setCopied(true);
                  });
                }}
                data-testid="support-share"
              />
            </li>
          </Card>
          <p className="support-note" role="status" data-testid="support-share-status">
            {copied ? t("support.copied") : ""}
          </p>
        </section>
      )}
      {missing !== null && (
        <p className="support-note" data-testid="support-missing">
          {t("support.missing", { ways: missing })}
        </p>
      )}
      {problem !== null && (
        <ErrorBar
          message={t(problem === "open" ? "support.openFailed" : "support.copyFailed")}
          testId="support-error"
        />
      )}
    </Page>
  );
}
