// "Add remote machine" assistant (#429): machine, host key, sign-in, Gitoodo version (#441),
// result. Every SSH step runs in Rust (`crates/core/src/remote_machine.rs`,
// `remote_version.rs`); a password goes from the input straight to the keychain there and is
// never kept here after a successful connection.

import { useEffect, useRef, useState, type SyntheticEvent } from "react";
import {
  hostInstall,
  hostMaxWorkersSet,
  hostVersion,
  remoteConnect,
  remoteKeyTest,
  remoteScan,
  type AgentId,
  type HostEntry,
  type HostRole,
  type KeyTestReply,
  type MissingPiece,
  type RemoteReport,
  type ScanReply,
  type SignInMethod,
  type Suggestion,
  type VersionReport,
} from "../../core/hostsApi";
import {
  addressProblem,
  normalizeHostName,
  parsePort,
  suggestHostName,
  userProblem,
  type TargetProblem,
} from "../../core/hostName";
import { t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Switch } from "./GeneralPages";
import {
  AgentStatusList,
  Field,
  MaxWorkersField,
  ProblemNote,
  agentName,
  type Problem,
} from "./HostParts";
import { charList, HostNameField, hostNameFix, hostNameOk } from "./HostNameField";
import {
  addressOffer,
  configAlias,
  keyTestView,
  withAddress,
  withAddressName,
  withTypedName,
  type MachineFields,
} from "./machineForm";
import { autoWorkers, failureOf, stateCause, stateMessage, stateReason } from "./hosts";
import { MachineSuggestions, useDiscovery } from "./MachineSuggestions";
import { DesktopChecklist } from "./DesktopControl";
import { Button } from "../../ui/Button";
import { systemName } from "../../core/hostName";
import { Card } from "../../ui/Card";
import { EmptyState } from "../../ui/EmptyState";
import { SectionHeader } from "../../ui/SectionHeader";

const ID = "settings-hosts-add";

/** `KEY_TEST_TIMEOUT_SECONDS` in remote_machine.rs. */
const KEY_TEST_SECONDS = 5;

type Step = "machine" | "hostkey" | "signin" | "gitoodo" | "result";

const STEPS: readonly Step[] = ["machine", "hostkey", "signin", "gitoodo", "result"];
/** Numbered steps: the result is the outcome, not a step, so label and dots count only these. */
const WORKING_STEPS = STEPS.filter((s) => s !== "result");

const STEP_TITLES: Readonly<Record<Step, MessageKey>> = {
  machine: "hosts.stepMachine",
  hostkey: "hosts.stepHostKey",
  signin: "hosts.stepSignIn",
  gitoodo: "hosts.stepVersion",
  result: "hosts.stepResult",
};

/** The translated sentence for an address or user problem. */
function targetMessage(problem: TargetProblem, field: "host" | "user"): string {
  switch (problem.code) {
    case "empty":
      return t("hosts.targetEmpty");
    case "spaces":
      return t("hosts.targetSpaces");
    case "leading_dash":
      return t("hosts.targetLeadingDash");
    case "too_long":
      return t("hosts.targetTooLong");
    case "invalid_char":
      return t(field === "host" ? "hosts.hostInvalidChar" : "hosts.userInvalidChar", {
        chars: charList(problem.chars),
      });
  }
}

/** Backend reasons that mean the name, and those that mean address or user. */
const NAME_REASONS = new Set(["invalid_name", "duplicate", "local_name"]);

/** The next step for one missing piece. */
function missingText(piece: MissingPiece, report: RemoteReport): string {
  switch (piece) {
    case "unsupported_os":
      return t("hosts.missingOs");
    case "git":
      return t("hosts.missingGit");
    case "no_agent":
      return t("hosts.missingNoAgent", {
        agents: report.agents.map((a) => agentName(a.agent)).join(" / "),
      });
  }
}

export function RemoteAssistant({
  hosts,
  onAdded,
  onSaved,
  titled = true,
  initialName = "",
  wantedOs,
  localNames = [],
  coresPerWorker,
  onOpenWorkerAgents,
}: {
  /** The machines Gitoodo already has; their suggestions carry an "already added" badge. */
  readonly hosts: readonly HostEntry[];
  readonly onAdded: (name: string) => void;
  /** A setting of the saved machine changed in the last step, so the machine list can follow. */
  readonly onSaved?: (name: string, patch: Partial<HostEntry>) => void;
  /** False when a disclosure around it already shows the title; it then only names the section. */
  readonly titled?: boolean;
  /** Name to start with, e.g. from an unknown `host:` label (#750); remount to change it. */
  readonly initialName?: string;
  /** The system an issue waits for (`os:` value, #919), named above the first step. */
  readonly wantedOs?: string | undefined;
  /** This machine's name and aliases; a new machine may not take one. */
  readonly localNames?: readonly string[];
  /** Cores per automatic worker (`dispatch`), for "workers at once" in the last step. */
  readonly coresPerWorker: number;
  /** Opens Coding agents -> Workers where agents are switched on or off (#2505). */
  readonly onOpenWorkerAgents?: () => void;
}) {
  const [step, setStep] = useState<Step>("machine");
  const [name, setName] = useState(() => normalizeHostName(initialName));
  /** Whether the user typed the name; until then it follows the address. */
  const [nameEdited, setNameEdited] = useState(initialName !== "");
  /** Whether the user tried to go on, so empty fields are flagged too. */
  const [tried, setTried] = useState(false);
  const [splitNote, setSplitNote] = useState(false);
  const [host, setHost] = useState("");
  const [port, setPort] = useState("22");
  const [user, setUser] = useState("");
  const [scan, setScan] = useState<ScanReply | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const [usePassword, setUsePassword] = useState(false);
  const [password, setPassword] = useState("");
  const [keepPassword, setKeepPassword] = useState(false);
  /** The key test for the sign-in step: running, its reply, or not started. */
  const [keyTest, setKeyTest] = useState<KeyTestReply | "checking" | null>(null);
  /** Counts key tests, so a late reply of an earlier one is ignored. */
  const keyTestRun = useRef(0);
  /** Whether the user picked the method; the key test then leaves it alone. */
  const methodPicked = useRef(false);
  const [report, setReport] = useState<RemoteReport | null>(null);
  /** What the machine is for: a worker machine, or a test machine that never runs an agent. */
  const [role, setRole] = useState<HostRole>("worker");
  /** Agents switched off for the saved machine (#957); all ready ones work by default. */
  const [agentsOff, setAgentsOff] = useState<readonly AgentId[]>([]);
  /** "Workers at once" of the saved machine (#967); `null` = automatic. */
  const [maxWorkers, setMaxWorkers] = useState<number | null>(null);
  /** A setting of the last step is being saved. */
  const [saving, setSaving] = useState(false);
  const [savedName, setSavedName] = useState("");
  const [version, setVersion] = useState<VersionReport | null>(null);
  /** What the result shows for Gitoodo: the version on the machine, or "skipped". */
  const [gitoodo, setGitoodo] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [portWrong, setPortWrong] = useState(false);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const hostRef = useRef<HTMLInputElement>(null);
  const userRef = useRef<HTMLInputElement>(null);
  const portRef = useRef<HTMLInputElement>(null);
  /** A field to focus instead of the heading after the next step change. */
  const focusAfter = useRef<"name" | "host" | null>(null);
  const passwordRef = useRef<HTMLInputElement>(null);
  const firstRender = useRef(true);
  const discovery = useDiscovery();

  // Moves focus to the new step's heading so keyboard and screen reader users follow along.
  useEffect(() => {
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    const wanted = focusAfter.current;
    focusAfter.current = null;
    const field = wanted === "name" ? nameRef.current : wanted === "host" ? hostRef.current : null;
    if (field !== null) {
      field.focus();
      field.select();
      return;
    }
    headingRef.current?.focus();
  }, [step]);

  const go = (next: Step) => {
    setProblem(null);
    setStep(next);
  };

  const reset = () => {
    setName("");
    setNameEdited(false);
    setTried(false);
    setSplitNote(false);
    setHost("");
    setPort("22");
    setUser("");
    setScan(null);
    setConfirmed(false);
    setUsePassword(false);
    setPassword("");
    setKeepPassword(false);
    keyTestRun.current += 1;
    setKeyTest(null);
    setReport(null);
    setRole("worker");
    setAgentsOff([]);
    setMaxWorkers(null);
    setVersion(null);
    setGitoodo(null);
    go("machine");
  };

  /** Asks the saved machine for its Gitoodo; the same version needs no step of its own. */
  const checkVersion = (machine: string) => {
    setBusy(true);
    setProblem(null);
    setVersion(null);
    hostVersion(machine).then(
      (reply) => {
        setBusy(false);
        if (reply.status === "same") {
          setGitoodo(reply.remote ?? reply.local);
          go("result");
          return;
        }
        setVersion(reply);
      },
      (err: unknown) => {
        setBusy(false);
        setProblem(failureOf(err));
      },
    );
  };

  const onInstall = () => {
    if (busy || version === null) return;
    setBusy(true);
    setProblem(null);
    hostInstall(savedName).then(
      (state) => {
        setBusy(false);
        if (state.state === "online") {
          setGitoodo(state.version);
          go("result");
          return;
        }
        setProblem({
          reason: stateReason(state),
          message: stateMessage(state) ?? "",
          cause: stateCause(state),
        });
      },
      (err: unknown) => {
        setBusy(false);
        setProblem(failureOf(err));
      },
    );
  };

  /** Sets "workers at once" for the saved machine; saved at once. */
  const onMaxWorkers = (max: number | null) => {
    setSaving(true);
    setProblem(null);
    hostMaxWorkersSet(savedName, max).then(
      (stored) => {
        setSaving(false);
        setMaxWorkers(stored);
        onSaved?.(savedName, { max_workers: stored });
      },
      (err: unknown) => {
        setSaving(false);
        setProblem(failureOf(err));
      },
    );
  };

  const onSkip = () => {
    setGitoodo(t("hosts.versionSkipped"));
    go("result");
  };

  const targetWrong = problem?.reason === "invalid_target";
  const taken = { satellites: hosts.map((h) => h.name), thisMachine: localNames };
  const hostProblem = addressProblem(host);
  const userIssue = userProblem(user);
  const portNumber = parsePort(port);
  /** How the machine is reached, for the unreachable hint's check command (#1335). */
  const reach = {
    target: user.trim() === "" ? host.trim() : `${user.trim()}@${host.trim()}`,
    port: portNumber,
  };
  const nameOk = hostNameOk(name, taken);
  const fields: MachineFields = { name, nameEdited, host, user, port, split: splitNote };
  /** Takes over a new state of the machine fields. */
  const setFields = (next: MachineFields) => {
    setName(next.name);
    setNameEdited(next.nameEdited);
    setHost(next.host);
    setUser(next.user);
    if (next.port !== port) setPortWrong(false);
    setPort(next.port);
    setSplitNote(next.split);
  };
  const offerAddress = addressOffer(fields, taken, hostNameFix(name, taken));

  const changeHost = (next: string, withPort: boolean) => {
    setFields(withAddress(fields, next, withPort));
    if (targetWrong) setProblem(null);
  };
  const authWrong = problem?.reason === "auth_failed";

  /** Fills the machine fields from a suggestion and hands the name field to the user. */
  const onPick = (s: Suggestion) => {
    const picked = normalizeHostName(s.name);
    setName(hostNameOk(picked, taken) ? picked : (hostNameFix(picked, taken) ?? ""));
    setNameEdited(s.name !== suggestHostName(s.host));
    setHost(s.host);
    setPort(String(s.port));
    setUser(s.user ?? "");
    setPortWrong(false);
    setProblem(null);
    nameRef.current?.focus();
    nameRef.current?.select();
  };

  /** Tries the user's keys (no prompt, nothing saved) and preselects the sign-in method. */
  const startKeyTest = (reply: ScanReply) => {
    const number = parsePort(port);
    if (number === null) return;
    keyTestRun.current += 1;
    const run = keyTestRun.current;
    methodPicked.current = false;
    setKeyTest("checking");
    remoteKeyTest(host.trim(), number, user.trim(), reply.fingerprint).then(
      (result) => {
        if (run !== keyTestRun.current) return;
        setKeyTest(result);
        const method = keyTestView(result.result).method;
        if (method !== null && !methodPicked.current) setUsePassword(method === "password");
      },
      (err: unknown) => {
        if (run !== keyTestRun.current) return;
        setKeyTest({ result: "unreachable", message: failureOf(err).message });
      },
    );
  };

  const onScan = (event: SyntheticEvent) => {
    event.preventDefault();
    if (busy) return;
    setTried(true);
    const number = parsePort(port);
    if (!nameOk) {
      nameRef.current?.focus();
      return;
    }
    if (hostProblem !== null) {
      hostRef.current?.focus();
      return;
    }
    if (number === null) {
      setPortWrong(true);
      portRef.current?.focus();
      return;
    }
    if (userIssue !== null) {
      userRef.current?.focus();
      return;
    }
    setBusy(true);
    setProblem(null);
    remoteScan(host.trim(), number, user.trim()).then(
      (reply) => {
        setBusy(false);
        setScan(reply);
        keyTestRun.current += 1;
        setKeyTest(null);
        setConfirmed(reply.state === "known");
        go("hostkey");
      },
      (err: unknown) => {
        setBusy(false);
        setProblem(failureOf(err));
      },
    );
  };

  const onConnect = (event: SyntheticEvent) => {
    event.preventDefault();
    const number = parsePort(port);
    if (busy || scan === null || number === null) return;
    const method: SignInMethod = !usePassword
      ? "key"
      : keepPassword
        ? "password_keep"
        : "password_once";
    const machine = normalizeHostName(name);
    setBusy(true);
    setProblem(null);
    remoteConnect({
      name: machine,
      host: host.trim(),
      port: number,
      user: user.trim(),
      fingerprint: scan.fingerprint,
      method,
      password: usePassword ? password : null,
      role,
    }).then(
      (reply) => {
        setBusy(false);
        setPassword("");
        setReport(reply);
        // The same machine added again keeps its settings (Rust keeps them as well).
        const earlier = hosts.find((h) => h.name === machine);
        setAgentsOff(earlier?.agents_off ?? []);
        setMaxWorkers(earlier?.max_workers ?? null);
        setSavedName(machine);
        onAdded(machine);
        go("gitoodo");
        checkVersion(machine);
      },
      (err: unknown) => {
        const failure = failureOf(err);
        setBusy(false);
        // A refused name or address goes back to the step where it is typed, focused there.
        if (failure.reason !== null && NAME_REASONS.has(failure.reason)) {
          focusAfter.current = "name";
          go("machine");
        } else if (failure.reason === "invalid_target") {
          focusAfter.current = "host";
          go("machine");
        }
        setProblem(failure);
        if (failure.reason === "auth_failed" && usePassword) passwordRef.current?.focus();
      },
    );
  };

  const index = STEPS.indexOf(step) + 1;
  const atResult = step === "result";
  const keyChanged = scan?.state === "changed";
  const machineReady = nameOk && hostProblem === null && userIssue === null && portNumber !== null;
  const alias = configAlias(discovery.list, host, portNumber, user);
  const keyTestReply = keyTest !== null && keyTest !== "checking" ? keyTest : null;
  const keyTestShown = keyTestReply === null ? null : keyTestView(keyTestReply.result);

  return (
    <section className="settings-section" aria-labelledby={`${ID}-title`} data-testid={ID}>
      <SectionHeader title={t("hosts.addTitle")} id={`${ID}-title`} hidden={!titled} />
      <p className="automation-section-hint">{t("hosts.addHint")}</p>
      <Card className="remote-assistant" data-testid={`${ID}-assistant`}>
        <div className="remote-assistant__progress" data-testid={`${ID}-progress`}>
          {!atResult && (
            <span className="remote-assistant__count" data-testid={`${ID}-step-count`}>
              {t("hosts.stepLabel", { step: index })}
            </span>
          )}
          <ol className="remote-assistant__steps" aria-hidden="true">
            {WORKING_STEPS.map((s, i) => (
              <li
                key={s}
                className={`remote-assistant__dot${i < index || atResult ? " remote-assistant__dot--done" : ""}`}
              />
            ))}
          </ol>
        </div>
        <h4
          className="remote-assistant__title"
          ref={headingRef}
          tabIndex={-1}
          data-testid={`${ID}-step-title`}
          data-step={step}
        >
          {t(STEP_TITLES[step])}
        </h4>

        {step === "machine" && (
          <form
            className="dispatcher-form automation-form host-form"
            noValidate
            onSubmit={onScan}
            aria-busy={busy}
            data-testid={`${ID}-machine`}
          >
            <fieldset className="settings-choices" disabled={busy} data-testid={`${ID}-role`}>
              <legend className="wizard-label">{t("hosts.roleChoiceTitle")}</legend>
              <MethodChoice
                testId={`${ID}-role-worker`}
                group="role"
                label={t("hosts.roleWorkerChoice")}
                hint={t("hosts.roleWorkerChoiceHint")}
                checked={role === "worker"}
                onPick={() => {
                  setRole("worker");
                }}
              />
              <MethodChoice
                testId={`${ID}-role-test`}
                group="role"
                label={t("hosts.roleTestChoice")}
                hint={t("hosts.roleTestChoiceHint")}
                checked={role === "test"}
                onPick={() => {
                  setRole("test");
                }}
              />
            </fieldset>
            {wantedOs !== undefined && wantedOs !== "" && (
              <p className="remote-assistant__text" data-testid={`${ID}-wanted-os`}>
                {t("needs.wantedSystem", { system: systemName(wantedOs) })}
              </p>
            )}
            <Field
              testId={`${ID}-host`}
              label={t("hosts.hostLabel")}
              hint={
                hostProblem !== null && (host !== "" || tried)
                  ? targetMessage(hostProblem, "host")
                  : t("hosts.hostHint")
              }
              value={host}
              invalid={targetWrong || (hostProblem !== null && (host !== "" || tried))}
              disabled={false}
              readOnly={busy}
              inputRef={hostRef}
              onChange={(next) => {
                changeHost(next, next.length - host.length > 1);
              }}
              onBlur={() => {
                changeHost(host, true);
              }}
            />
            <p
              className="wizard-hint host-name-field__note"
              aria-live="polite"
              data-testid={`${ID}-alias`}
              data-alias={alias?.alias ?? ""}
            >
              {alias !== null
                ? t("hosts.aliasNote", { alias: alias.alias, target: alias.target })
                : ""}
            </p>
            <HostNameField
              testId={`${ID}-name`}
              label={t("hosts.nameLabel")}
              hint={t("hosts.nameHint")}
              value={name}
              taken={taken}
              disabled={false}
              readOnly={busy}
              inputRef={nameRef}
              showEmpty={tried}
              onChange={(next) => {
                setFields(withTypedName(fields, next));
                if (problem !== null && NAME_REASONS.has(problem.reason ?? "")) setProblem(null);
              }}
            />
            {offerAddress !== null && (
              <Button
                variant="secondary"
                className="host-name-field__fix"
                busy={busy}
                onClick={() => {
                  setFields(withAddressName(fields));
                }}
                data-testid={`${ID}-name-from-address`}
              >
                {t("hosts.nameTakeSuggestion", { name: offerAddress })}
              </Button>
            )}
            <div className="remote-assistant__pair">
              <Field
                testId={`${ID}-port`}
                label={t("hosts.portLabel")}
                hint={
                  portWrong || (port !== "" && portNumber === null)
                    ? t("hosts.portInvalid")
                    : t("hosts.portHint")
                }
                value={port}
                invalid={portWrong || (port !== "" && portNumber === null)}
                disabled={false}
                readOnly={busy}
                inputRef={portRef}
                inputMode="numeric"
                onChange={(next) => {
                  setPort(next);
                  setPortWrong(false);
                }}
              />
              <Field
                testId={`${ID}-user`}
                label={t("hosts.userLabel")}
                hint={
                  userIssue !== null && (user !== "" || tried)
                    ? targetMessage(userIssue, "user")
                    : t("hosts.userHint")
                }
                value={user}
                invalid={targetWrong || (userIssue !== null && (user !== "" || tried))}
                disabled={false}
                readOnly={busy}
                inputRef={userRef}
                autoComplete="username"
                onChange={(next) => {
                  setUser(next);
                  if (targetWrong) setProblem(null);
                }}
              />
            </div>
            <p
              className="wizard-hint host-name-field__note"
              aria-live="polite"
              data-testid={`${ID}-split`}
            >
              {splitNote ? t("hosts.addressSplit") : ""}
            </p>
            {/* After the fields, so the keyboard reaches them first however many machines the
                SSH files know (#1340); the list itself is one Tab stop. */}
            <MachineSuggestions
              id={ID}
              discovery={discovery}
              hosts={hosts}
              disabled={busy}
              onPick={onPick}
            />
            {busy && (
              <EmptyState role="status" data-testid={`${ID}-scanning`}>
                {t("hosts.scanning", { host: host.trim() })}
              </EmptyState>
            )}
            {problem !== null && (
              <ProblemNote problem={problem} testId={`${ID}-problem`} reach={reach} />
            )}
            <div className="wizard-actions">
              <Button
                type="submit"
                variant="primary"
                // Not `disabled` while the machine is looked up: focus must stay here (#1336).
                aria-disabled={busy}
                disabled={!busy && !machineReady}
                data-testid={`${ID}-scan`}
              >
                {t("hosts.next")}
              </Button>
            </div>
          </form>
        )}

        {step === "hostkey" && scan !== null && (
          <div className="dispatcher-form automation-form host-form" data-testid={`${ID}-hostkey`}>
            {keyChanged ? (
              <>
                <ErrorBar message={t("hosts.errHostKeyChanged")} testId={`${ID}-hostkey-changed`} />
                <p className="remote-assistant__text" data-testid={`${ID}-hostkey-changed-text`}>
                  {t("hosts.keyChanged", { host: host.trim() })}
                </p>
              </>
            ) : (
              <p className="remote-assistant__text" data-testid={`${ID}-hostkey-text`}>
                {scan.state === "known"
                  ? t("hosts.keyKnown")
                  : t("hosts.keyNew", { host: host.trim() })}
              </p>
            )}
            {scan.alias !== null && (
              <p className="wizard-hint" data-testid={`${ID}-hostkey-alias`}>
                {t("hosts.aliasNote", { alias: scan.alias, target: scan.resolved ?? "" })}
              </p>
            )}
            <dl
              className="automation-meta remote-assistant__key"
              data-testid={`${ID}-hostkey-facts`}
            >
              <div className="automation-meta__item" data-testid={`${ID}-hostkey-algorithm`}>
                <dt>{t("hosts.keyAlgorithm")}</dt>
                <dd>{scan.algorithm}</dd>
              </div>
              <div className="automation-meta__item" data-testid={`${ID}-hostkey-fingerprint`}>
                <dt>{t("hosts.keyFingerprint")}</dt>
                <dd className="remote-assistant__fingerprint">{scan.fingerprint}</dd>
              </div>
            </dl>
            {scan.state === "unknown" && (
              <Switch
                testId={`${ID}-hostkey-confirm`}
                label={t("hosts.keyConfirm")}
                checked={confirmed}
                disabled={false}
                onChange={setConfirmed}
              />
            )}
            <div className="wizard-actions">
              <Button
                variant="secondary"
                onClick={() => {
                  go("machine");
                }}
                data-testid={`${ID}-hostkey-back`}
              >
                {t("hosts.back")}
              </Button>
              {!keyChanged && (
                <Button
                  variant="primary"
                  disabled={!confirmed}
                  onClick={() => {
                    if (keyTest === null) startKeyTest(scan);
                    go("signin");
                  }}
                  data-testid={`${ID}-hostkey-next`}
                >
                  {t("hosts.next")}
                </Button>
              )}
            </div>
          </div>
        )}

        {step === "signin" && (
          <form
            className="dispatcher-form automation-form host-form"
            noValidate
            onSubmit={onConnect}
            aria-busy={busy}
            data-testid={`${ID}-signin`}
          >
            {keyTest !== null && (
              <div
                className="remote-assistant__key-test"
                role="status"
                data-testid={`${ID}-key-test`}
                data-result={keyTestReply?.result ?? "checking"}
              >
                <p
                  className={`wizard-hint${keyTestShown?.problem === true ? " wizard-hint--problem" : ""}`}
                  data-testid={`${ID}-key-test-text`}
                >
                  {keyTestShown === null
                    ? t("hosts.keyTesting")
                    : t(keyTestShown.text, { seconds: KEY_TEST_SECONDS })}
                </p>
                {keyTestReply !== null && keyTestReply.message !== "" && (
                  <details className="automation-excerpt" data-testid={`${ID}-key-test-details`}>
                    <summary data-testid={`${ID}-key-test-toggle`}>{t("hosts.details")}</summary>
                    <pre tabIndex={0} data-testid={`${ID}-key-test-message`}>
                      {keyTestReply.message}
                    </pre>
                  </details>
                )}
              </div>
            )}
            <fieldset className="settings-choices" disabled={busy} data-testid={`${ID}-method`}>
              <legend className="wizard-label">{t("hosts.signInTitle")}</legend>
              <MethodChoice
                testId={`${ID}-method-key`}
                group="method"
                label={t("hosts.methodKey")}
                hint={t("hosts.methodKeyHint")}
                checked={!usePassword}
                onPick={() => {
                  methodPicked.current = true;
                  setUsePassword(false);
                  if (authWrong) setProblem(null);
                }}
              />
              <MethodChoice
                testId={`${ID}-method-password`}
                group="method"
                label={t("hosts.methodPassword")}
                hint={t("hosts.methodPasswordHint")}
                checked={usePassword}
                onPick={() => {
                  methodPicked.current = true;
                  setUsePassword(true);
                  if (authWrong) setProblem(null);
                }}
              />
            </fieldset>
            {usePassword && (
              <>
                <Field
                  testId={`${ID}-password`}
                  label={t("hosts.passwordLabel")}
                  value={password}
                  invalid={authWrong}
                  disabled={false}
                  readOnly={busy}
                  inputRef={passwordRef}
                  type="password"
                  autoComplete="current-password"
                  onChange={(next) => {
                    setPassword(next);
                    if (authWrong) setProblem(null);
                  }}
                />
                <Switch
                  testId={`${ID}-keep-password`}
                  label={t("hosts.keepPassword")}
                  hint={t("hosts.keepPasswordHint")}
                  checked={keepPassword}
                  disabled={busy}
                  onChange={setKeepPassword}
                />
              </>
            )}
            {busy && (
              <EmptyState role="status" data-testid={`${ID}-connecting`}>
                {t("hosts.connecting", { host: host.trim() })}
              </EmptyState>
            )}
            {problem !== null && (
              <ProblemNote problem={problem} testId={`${ID}-problem`} reach={reach} />
            )}
            <div className="wizard-actions">
              <Button
                variant="secondary"
                aria-disabled={busy}
                onClick={() => {
                  if (!busy) go("hostkey");
                }}
                data-testid={`${ID}-signin-back`}
              >
                {t("hosts.back")}
              </Button>
              <Button
                type="submit"
                variant="primary"
                aria-disabled={busy}
                disabled={!busy && usePassword && password === ""}
                data-testid={`${ID}-connect`}
              >
                {t("hosts.connect")}
              </Button>
            </div>
          </form>
        )}

        {step === "gitoodo" && (
          <div
            className="dispatcher-form automation-form host-form"
            aria-busy={busy}
            data-testid={`${ID}-version`}
            data-status={version?.status ?? "checking"}
          >
            {version === null && busy && (
              <EmptyState role="status" data-testid={`${ID}-version-checking`}>
                {t("hosts.versionChecking", { name: savedName })}
              </EmptyState>
            )}
            {version !== null && (
              <>
                <p className="remote-assistant__text" data-testid={`${ID}-version-text`}>
                  {version.status === "missing"
                    ? t("hosts.versionMissing", { name: savedName })
                    : version.other_build
                      ? t("hosts.versionOtherBuild", { name: savedName })
                      : t("hosts.versionOther", { name: savedName })}
                </p>
                <dl className="automation-meta" data-testid={`${ID}-version-facts`}>
                  {/* Two equal version numbers would say nothing about another build. */}
                  {!version.other_build && (
                    <>
                      <div className="automation-meta__item" data-testid={`${ID}-version-local`}>
                        <dt>{t("hosts.factThisApp")}</dt>
                        <dd>{version.local}</dd>
                      </div>
                      <div className="automation-meta__item" data-testid={`${ID}-version-remote`}>
                        <dt>{t("hosts.factOnMachine")}</dt>
                        <dd>{version.remote ?? t("hosts.valueMissing")}</dd>
                      </div>
                    </>
                  )}
                  <div className="automation-meta__item" data-testid={`${ID}-version-system`}>
                    <dt>{t("hosts.factSystem")}</dt>
                    <dd>{version.system}</dd>
                  </div>
                </dl>
                <p
                  className="automation-section-hint"
                  data-testid={`${ID}-version-source`}
                  data-source={version.source}
                >
                  {t(SOURCE_TEXTS[version.source], {
                    name: savedName,
                    system: version.system,
                    version: version.local,
                  })}
                </p>
              </>
            )}
            {version !== null && busy && (
              <EmptyState role="status" data-testid={`${ID}-version-installing`}>
                {t("hosts.versionInstalling", { version: version.local, name: savedName })}
              </EmptyState>
            )}
            {problem !== null && (
              <ProblemNote
                problem={problem}
                testId={`${ID}-version-problem`}
                host={savedName}
                reach={reach}
              />
            )}
            {(version !== null || problem !== null) && (
              <div className="wizard-actions">
                <Button
                  variant="secondary"
                  aria-disabled={busy}
                  onClick={() => {
                    if (!busy) onSkip();
                  }}
                  data-testid={`${ID}-version-skip`}
                >
                  {version !== null && !installable(version)
                    ? t("hosts.next")
                    : t("hosts.versionSkip")}
                </Button>
                {version === null ? (
                  <Button
                    variant="primary"
                    aria-disabled={busy}
                    onClick={() => {
                      if (busy) return;
                      // The buttons give way to "checking …" until the answer is in: the step's
                      // heading keeps the focus meanwhile (#1336).
                      headingRef.current?.focus();
                      checkVersion(savedName);
                    }}
                    data-testid={`${ID}-version-retry`}
                  >
                    {t("hosts.versionRetry")}
                  </Button>
                ) : (
                  installable(version) && (
                    <Button
                      variant="primary"
                      aria-disabled={busy}
                      onClick={onInstall}
                      data-testid={`${ID}-version-install`}
                    >
                      {version.status === "missing"
                        ? t("hosts.versionInstall")
                        : t("hosts.versionUpdate")}
                    </Button>
                  )
                )}
              </div>
            )}
          </div>
        )}

        {step === "result" && report !== null && (
          <div className="dispatcher-form automation-form host-form" data-testid={`${ID}-result`}>
            <p className="remote-assistant__text" data-testid={`${ID}-result-summary`}>
              {report.missing.length > 0
                ? t("hosts.resultMissing", { name: savedName })
                : role === "test"
                  ? t("hosts.resultTestReady", { name: savedName })
                  : t("hosts.resultReady", { name: savedName })}
            </p>
            {role === "test" && (
              <p className="automation-section-hint" data-testid={`${ID}-result-test`}>
                {t("hosts.roleTestNote")}
              </p>
            )}
            {report.missing.length > 0 && (
              <ul className="remote-assistant__missing" data-testid={`${ID}-result-missing`}>
                {report.missing.map((piece) => (
                  <li key={piece} data-testid={`${ID}-result-missing-${piece}`}>
                    {missingText(piece, report)}
                  </li>
                ))}
              </ul>
            )}
            <dl className="automation-meta" data-testid={`${ID}-result-facts`}>
              <div className="automation-meta__item" data-testid={`${ID}-result-system`}>
                <dt>{t("hosts.factSystem")}</dt>
                <dd>
                  <bdi>{report.os}</bdi>
                </dd>
              </div>
              <div className="automation-meta__item" data-testid={`${ID}-result-git`}>
                <dt>git</dt>
                <dd>{report.git ? t("hosts.valueFound") : t("hosts.valueMissing")}</dd>
              </div>
              {gitoodo !== null && (
                <div className="automation-meta__item" data-testid={`${ID}-result-gitoodo`}>
                  <dt>Gitoodo</dt>
                  <dd>
                    <bdi>{gitoodo}</bdi>
                  </dd>
                </div>
              )}
            </dl>
            {role === "worker" && (
              <>
                <AgentStatusList
                  testId={`${ID}-result-agent`}
                  agents={report.agents}
                  off={agentsOff}
                  hint={t("hosts.agentsHint")}
                  titleClassName="wizard-label"
                  {...(onOpenWorkerAgents === undefined ? {} : { onOpenWorkerAgents })}
                />
                <MaxWorkersField
                  testId={`${ID}-result-max-workers`}
                  value={maxWorkers}
                  auto={autoWorkers(report.cores, coresPerWorker)}
                  coresPerWorker={coresPerWorker}
                  disabled={saving}
                  onChange={onMaxWorkers}
                />
              </>
            )}
            <DesktopChecklist
              system={report.os}
              name={savedName}
              testId={`${ID}-result-desktop-checklist`}
            />
            {problem !== null && (
              <ProblemNote problem={problem} testId={`${ID}-result-problem`} host={savedName} />
            )}
            <div className="wizard-actions">
              <Button variant="secondary" onClick={reset} data-testid={`${ID}-another`}>
                {t("hosts.addAnother")}
              </Button>
            </div>
          </div>
        )}
      </Card>
    </section>
  );
}

/** Where an install or update of Gitoodo comes from, or why there is none. */
const SOURCE_TEXTS: Readonly<Record<VersionReport["source"], MessageKey>> = {
  this_build: "hosts.versionFromThisBuild",
  release: "hosts.versionFromRelease",
  intel_mac: "hosts.versionIntelMac",
  none: "hosts.versionNoBuild",
};

/** Whether Gitoodo can be installed there (Intel Macs and unknown systems get no build). */
function installable(version: VersionReport): boolean {
  return version.source === "this_build" || version.source === "release";
}

function MethodChoice({
  testId,
  group,
  label,
  hint,
  checked,
  onPick,
}: {
  readonly testId: string;
  /** The radio group: the machine's role or the sign-in method. */
  readonly group: "role" | "method";
  readonly label: string;
  readonly hint: string;
  readonly checked: boolean;
  readonly onPick: () => void;
}) {
  return (
    <label className="settings-choice remote-assistant__choice" data-testid={testId}>
      <input
        type="radio"
        name={`${ID}-${group}`}
        checked={checked}
        onChange={onPick}
        aria-describedby={`${testId}-hint`}
        data-testid={`${testId}-input`}
      />
      <span className="remote-assistant__choice-text">
        <span>{label}</span>
        <span className="wizard-hint" id={`${testId}-hint`}>
          {hint}
        </span>
      </span>
    </label>
  );
}
