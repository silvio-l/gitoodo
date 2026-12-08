// Worker machines use this computer's agent sign-ins (#1259, Gemini CLI's since #1408, Antigravity's
// since #2207): whether
// each can be handed on (automatically), and per machine and agent the action that goes with
// its state. No token reaches this view; it only sees states.

import type { ReactNode } from "react";
import type { AgentId } from "../../core/hostsApi";
import type { DispatcherStatus, LoginUnavailable } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { SectionHeader } from "../../ui/SectionHeader";
import { KIND_OF, loginRow, offerOf } from "./hosts";

const PAGE = "settings-hosts";

/** Why this computer has nothing to hand on, in the person's words. */
const WHY: Readonly<Record<LoginUnavailable, MessageKey>> = {
  no_login: "hosts.loginWhyNoLogin",
  api_key: "hosts.loginWhyApiKey",
  expires_soon: "hosts.loginWhyExpiresSoon",
  keyring: "hosts.loginWhyKeyring",
  unsupported: "hosts.loginWhyNoLogin",
  keychain: "hosts.loginWhyKeychain",
};

/** An agent's own words where they differ. */
const WHY_AGENT: Readonly<Partial<Record<AgentId, Partial<Record<LoginUnavailable, MessageKey>>>>> =
  {
    claude: {
      no_login: "hosts.claudeWhyNoLogin",
      expires_soon: "hosts.claudeWhyEnded",
    },
    antigravity: {
      no_login: "hosts.antigravityWhyNoLogin",
    },
    gemini: {
      no_login: "hosts.geminiWhyNoLogin",
      keyring: "hosts.geminiWhyKeyring",
    },
  };

/** Why this computer has nothing of `agent` to hand on. */
function why(agent: AgentId, unavailable: LoginUnavailable): MessageKey {
  return WHY_AGENT[agent]?.[unavailable] ?? WHY[unavailable];
}

/**
 * The agents whose sign-in this computer hands on; OpenCode and Pi keep theirs on each machine
 * (#1821), the ACP agent runs here only.
 */
type TransferAgent = Extract<AgentId, "claude" | "codex" | "antigravity" | "gemini">;

/** The agents whose sign-in is handed on, in the order of the card. */
const TRANSFER_AGENTS: readonly TransferAgent[] = ["claude", "codex", "antigravity", "gemini"];

/** The name of a handed-on agent. */
const TRANSFER_NAME: Readonly<Record<TransferAgent, string>> = {
  claude: "Claude Code",
  codex: "Codex",
  antigravity: "Antigravity",
  gemini: "Gemini CLI",
};

/** What the card says when this computer hands `agent`'s sign-in on. */
const READY: Readonly<Record<TransferAgent, MessageKey>> = {
  claude: "hosts.claudeLoginReady",
  codex: "hosts.codexLoginReady",
  antigravity: "hosts.antigravityLoginReady",
  gemini: "hosts.geminiLoginReady",
};

/** One line of the card: the agent and its state. */
function Row({
  testId,
  name,
  state,
}: {
  readonly testId: string;
  readonly name: string;
  readonly state: ReactNode;
}) {
  return (
    <li className="automation-row" data-testid={testId}>
      <div className="automation-row__head">
        <span className="list-row__text">
          <span className="list-row__label">{name}</span>
          <span className="settings-switch__hint" data-testid={`${testId}-state`}>
            {state}
          </span>
        </span>
      </div>
    </li>
  );
}

/**
 * What worker machines get of this computer's sign-ins: whether Claude Code's, Codex's,
 * Antigravity's and Gemini CLI's can be handed on now (automatically, kept fresh), or why not (#1259, #1408).
 */
export function WorkerLoginCard({
  status,
}: {
  readonly status: DispatcherStatus | null | undefined;
}) {
  const state = (agent: TransferAgent) => {
    const offer = offerOf(status, KIND_OF[agent]);
    if (offer === null) return t("hosts.loginUnknown");
    if (offer === "ready") return t(READY[agent]);
    return t(why(agent, offer));
  };
  return (
    <section
      className="settings-section"
      aria-labelledby={`${PAGE}-logins-title`}
      data-testid={`${PAGE}-logins`}
    >
      <SectionHeader title={t("hosts.loginsTitle")} id={`${PAGE}-logins-title`} />
      <p className="automation-section-hint">{t("hosts.loginsHint")}</p>
      <Card as="ul">
        {TRANSFER_AGENTS.map((agent) => (
          <Row
            key={agent}
            testId={`${PAGE}-${agent}-login`}
            name={TRANSFER_NAME[agent]}
            state={state(agent)}
          />
        ))}
      </Card>
    </section>
  );
}

/**
 * Per agent on worker machine `host`, the state line and action of this computer's sign-in:
 * in use (take back), can be sent (send now), taken back (send again), or why this computer
 * has nothing to hand on; with another account there than
 * this computer's, its short tag (#1274).
 */
export function hostLogins(
  status: DispatcherStatus | null | undefined,
  host: string,
  transferOff: readonly AgentId[],
  busy: boolean,
  testId: string,
  act: (agent: AgentId, on: boolean) => void,
): Partial<Record<AgentId, { readonly hint?: ReactNode; readonly action?: ReactNode }>> {
  const out: Partial<Record<AgentId, { readonly hint?: ReactNode; readonly action?: ReactNode }>> =
    {};
  for (const agent of TRANSFER_AGENTS) {
    const row = loginRow(status, host, agent, transferOff);
    if (row === null) continue;
    const name = TRANSFER_NAME[agent];
    const tag: string | undefined = (row as { readonly tag?: string }).tag;
    const other = tag === undefined ? undefined : t("hosts.loginOtherAccountOwn", { tag });
    const button = (label: MessageKey, aria: MessageKey, onClick: () => void, primary = true) => (
      <Button
        variant={primary ? "primary" : "secondary"}
        busy={busy}
        aria-label={t(aria, { agent: name, name: host })}
        onClick={onClick}
        data-testid={`${testId}-${agent}-${row.kind}`}
      >
        {t(label)}
      </Button>
    );
    switch (row.kind) {
      case "used":
        out[agent] = {
          hint: t("hosts.loginUsed"),
          action: button(
            "hosts.loginStop",
            "hosts.loginStopLabel",
            () => {
              act(agent, false);
            },
            false,
          ),
        };
        break;
      case "other":
        out[agent] = {
          hint: t("hosts.loginOtherAccount", { tag: row.tag }),
        };
        break;
      case "send":
      case "off":
        out[agent] = {
          ...(other === undefined ? {} : { hint: other }),
          action: button("hosts.loginTransfer", "hosts.loginTransferLabel", () => {
            act(agent, true);
          }),
        };
        break;
      case "unavailable":
        out[agent] = {
          ...(other === undefined ? {} : { hint: other }),
          action: <span className="settings-switch__hint">{t(why(agent, row.why))}</span>,
        };
        break;
    }
  }
  return out;
}
