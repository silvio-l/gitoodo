// Usage-limit warnings on the notifications page (#759): on/off, the thresholds per window
// (globally, or per agent when several agents report limits), and where to warn.

import { useEffect, useRef, useState } from "react";
import { agentViews, thresholdsValid } from "../../core/agentUsage";
import { AGENT_NAME } from "../../core/aiModels";
import { dispatcherStatus } from "../../core/api";
import type { AgentKind, LimitThresholds, LimitWarnings, Settings } from "../../core/types";
import { formatPercent, t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { SectionHeader } from "../../ui/SectionHeader";
import { Switch } from "./GeneralPages";
import "./LimitWarningsCard.css";

const PAGE = "settings-limits";
const MAX = 4;

/** The defaults of `WarningConfig` in crates/core/src/usage_warnings.rs. */
const LIMIT_DEFAULTS: LimitWarnings = {
  enabled: true,
  thresholds: { five_hour: [80, 95], seven_day: [80, 95] },
  per_agent: {},
  in_app: true,
  system: true,
};

type WindowKey = keyof LimitThresholds;

/** The threshold texts as typed; numbers only once all parse. */
function parse(texts: readonly string[]): number[] | null {
  const values = texts.map((text) => (/^\s*\d{1,3}\s*$/.test(text) ? Number(text) : Number.NaN));
  return thresholdsValid(values) ? [...values].sort((a, b) => a - b) : null;
}

/** One typed value; `id` keeps React's identity while values repeat on the way. */
interface Field {
  readonly id: number;
  readonly text: string;
}

let nextField = 0;

function field(text: string): Field {
  nextField += 1;
  return { id: nextField, text };
}

/**
 * Fields for stored `values`; a value that is still in `prev` keeps its id, so the element that
 * has the keyboard focus stays mounted when a save comes back sorted (#1323).
 */
function toFields(values: readonly number[], prev: readonly Field[] = []): Field[] {
  const free = [...prev];
  return values.map((v) => {
    const text = String(v);
    const at = free.findIndex((f) => f.text.trim() === text);
    if (at < 0) return field(text);
    const [kept] = free.splice(at, 1);
    return kept === undefined ? field(text) : { id: kept.id, text };
  });
}

/** Where the focus goes once the row has rendered: a field's input or remove button, or Add. */
type FocusTarget = { readonly id: number; readonly part: "input" | "remove" } | "add";

function ThresholdRow({
  testId,
  label,
  values,
  disabled,
  onSave,
}: {
  testId: string;
  label: string;
  values: readonly number[];
  disabled: boolean;
  onSave: (values: number[]) => void;
}) {
  const stored = values.join(",");
  const [fields, setFields] = useState<Field[]>(() => toFields(values));
  // A save from elsewhere (restore, another window) replaces the draft.
  const [seen, setSeen] = useState(stored);
  if (seen !== stored) {
    setSeen(stored);
    setFields(toFields(values, fields));
  }
  // Controls stay focusable while a save runs (`aria-disabled`, #1323); a removed field hands
  // the focus to its neighbour, so the keyboard never drops to the document.
  const box = useRef<HTMLDivElement>(null);
  const focus = useRef<FocusTarget | null>(null);
  useEffect(() => {
    const target = focus.current;
    if (target === null) return;
    focus.current = null;
    const selector =
      target === "add"
        ? `[data-testid="${testId}-add"]`
        : `[data-field="${String(target.id)}"][data-part="${target.part}"]`;
    box.current?.querySelector<HTMLElement>(selector)?.focus();
  });
  const parsed = parse(fields.map((f) => f.text));
  const invalid = parsed === null;
  const commit = (next: readonly Field[]) => {
    const value = parse(next.map((f) => f.text));
    if (value !== null && value.join(",") !== stored) onSave(value);
  };
  const errorId = `${testId}-error`;
  return (
    <div className="limit-thresholds" ref={box} data-testid={testId}>
      <span className="list-row__label">{label}</span>
      <div className="limit-thresholds__values">
        {fields.map(({ id, text }, index) => (
          <span key={id} className="limit-thresholds__value">
            <Input
              className="leitstand-days__input limit-thresholds__input"
              type="text"
              inputMode="numeric"
              autoComplete="off"
              aria-label={t("limits.thresholdLabel", { index: index + 1 })}
              aria-invalid={invalid}
              aria-describedby={invalid ? errorId : undefined}
              value={text}
              readOnly={disabled}
              aria-disabled={disabled || undefined}
              onChange={(e) => {
                setFields(fields.map((f) => (f.id === id ? { id, text: e.target.value } : f)));
              }}
              onBlur={() => {
                commit(fields);
              }}
              data-field={id}
              data-part="input"
              data-testid={`${testId}-${String(index)}`}
            />
            <span className="leitstand-days__unit" aria-hidden="true">
              %
            </span>
            <button
              type="button"
              className="icon-button"
              aria-label={t("limits.thresholdRemove", { percent: text })}
              title={t("limits.thresholdRemove", { percent: text })}
              aria-disabled={disabled || undefined}
              onClick={() => {
                if (disabled) return;
                const neighbour = fields[index + 1] ?? fields[index - 1];
                const next = fields.filter((f) => f.id !== id);
                setFields(next);
                focus.current =
                  neighbour === undefined ? "add" : { id: neighbour.id, part: "remove" };
                commit(next);
              }}
              data-field={id}
              data-part="remove"
              data-testid={`${testId}-${String(index)}-remove`}
            >
              <Icon name="close" />
            </button>
          </span>
        ))}
        {fields.length < MAX && (
          <Button
            variant="secondary"
            aria-disabled={disabled || undefined}
            onClick={() => {
              if (disabled) return;
              const highest = Math.max(0, ...(parsed ?? []));
              const added = field(String(Math.min(100, highest + 5)));
              const next = [...fields, added];
              setFields(next);
              // The new value is the one to adjust; Add itself may go at the maximum.
              focus.current = { id: added.id, part: "input" };
              commit(next);
            }}
            data-testid={`${testId}-add`}
          >
            <Icon name="plus" />
            {t("limits.thresholdAdd")}
          </Button>
        )}
      </div>
      {invalid && (
        <p className="leitstand-days__error" id={errorId} role="alert" data-testid={errorId}>
          {t("limits.thresholdInvalid")}
        </p>
      )}
    </div>
  );
}

function Thresholds({
  testId,
  thresholds,
  disabled,
  onSave,
}: {
  testId: string;
  thresholds: LimitThresholds;
  disabled: boolean;
  onSave: (next: LimitThresholds) => void;
}) {
  const row = (key: WindowKey, label: string) => (
    <li>
      <ThresholdRow
        testId={`${testId}-${key === "five_hour" ? "five-hour" : "week"}`}
        label={label}
        values={thresholds[key]}
        disabled={disabled}
        onSave={(values) => {
          onSave({ ...thresholds, [key]: values });
        }}
      />
    </li>
  );
  return (
    <>
      {row("five_hour", t("limits.thresholdsFiveHour"))}
      {row("seven_day", t("limits.thresholdsWeek"))}
    </>
  );
}

interface Reporting {
  readonly agents: readonly AgentKind[];
  /** Agents taking part that report no limits at all (Gemini CLI): named, never left out. */
  readonly silent: readonly AgentKind[];
  readonly pause: number | null;
}

/**
 * The agents that report limits now, those that report none, and the dispatcher's own pause
 * threshold, read once; own thresholds per agent only make sense with two or more.
 */
function useReporting(): Reporting {
  const [state, setState] = useState<Reporting>({ agents: [], silent: [], pause: null });
  useEffect(() => {
    let live = true;
    dispatcherStatus()
      .then((reply) => {
        if (!live) return;
        const views = agentViews(reply, Date.now());
        const agents = views.filter((a) => !a.empty).map((a) => a.id);
        const silent = views.filter((a) => a.reason?.kind === "unsupported").map((a) => a.id);
        setState({ agents, silent, pause: reply.status?.threshold_percent ?? null });
      })
      .catch(() => {
        // Logged by the api layer; without a dispatcher the thresholds stay global.
      });
    return () => {
      live = false;
    };
  }, []);
  return state;
}

export function LimitWarningsCard({
  settings,
  busy,
  save,
}: {
  readonly settings: Settings;
  readonly busy: boolean;
  readonly save: (next: Settings) => void;
}) {
  const config = settings.limit_warnings ?? LIMIT_DEFAULTS;
  const { agents, silent, pause } = useReporting();
  const perAgentIds = Object.keys(config.per_agent) as AgentKind[];
  const several = agents.length >= 2 || perAgentIds.length > 0;
  const perAgent = perAgentIds.length > 0;
  const update = (next: Partial<LimitWarnings>) => {
    save({ ...settings, limit_warnings: { ...config, ...next } });
  };
  const off = !config.enabled;
  const listed = [...new Set([...agents, ...perAgentIds])];
  return (
    <section className="settings-section" aria-labelledby={`${PAGE}-title`} data-testid={PAGE}>
      <SectionHeader title={t("limits.settingsTitle")} id={`${PAGE}-title`} />
      <Card as="ul">
        <li>
          <Switch
            testId={`${PAGE}-enabled`}
            label={t("limits.warnEnabled")}
            hint={t("limits.warnEnabledHint")}
            checked={config.enabled}
            disabled={busy}
            onChange={(enabled) => {
              update({ enabled });
            }}
          />
        </li>
        {!perAgent && (
          <Thresholds
            testId={`${PAGE}-global`}
            thresholds={config.thresholds}
            disabled={busy || off}
            onSave={(thresholds) => {
              update({ thresholds });
            }}
          />
        )}
        {several && (
          <li>
            <Switch
              testId={`${PAGE}-per-agent`}
              label={t("limits.perAgent")}
              hint={t("limits.perAgentHint")}
              checked={perAgent}
              disabled={busy || off}
              onChange={(on) => {
                update({
                  per_agent: on
                    ? Object.fromEntries(listed.map((id) => [id, config.thresholds]))
                    : {},
                });
              }}
            />
          </li>
        )}
        {perAgent &&
          listed.map((id) => (
            <li key={id} className="limit-agent" data-testid={`${PAGE}-agent-${id}`}>
              <span className="limit-agent__name">{AGENT_NAME[id]}</span>
              <ul className="limit-agent__rows">
                <Thresholds
                  testId={`${PAGE}-${id}`}
                  thresholds={config.per_agent[id] ?? config.thresholds}
                  disabled={busy || off}
                  onSave={(thresholds) => {
                    update({ per_agent: { ...config.per_agent, [id]: thresholds } });
                  }}
                />
              </ul>
            </li>
          ))}
        <li>
          <Switch
            testId={`${PAGE}-in-app`}
            label={t("limits.whereInApp")}
            hint={t("limits.whereInAppHint")}
            checked={config.in_app}
            disabled={busy || off}
            onChange={(in_app) => {
              update({ in_app });
            }}
          />
        </li>
        <li>
          <Switch
            testId={`${PAGE}-system`}
            label={t("limits.whereSystem")}
            hint={t("limits.whereSystemHint")}
            checked={config.system}
            disabled={busy || off}
            onChange={(system) => {
              update({ system });
            }}
          />
        </li>
      </Card>
      {silent.map((id) => (
        <p key={id} className="settings-status" data-testid={`${PAGE}-silent-${id}`}>
          {t("limits.noLimitsNote", { agent: AGENT_NAME[id] })}
        </p>
      ))}
      {pause !== null && (
        <p className="settings-status" data-testid={`${PAGE}-dispatcher`}>
          {t("limits.dispatcherNote", { threshold: formatPercent(pause) })}
        </p>
      )}
    </section>
  );
}
