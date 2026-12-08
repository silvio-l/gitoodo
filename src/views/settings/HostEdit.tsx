// Name and SSH target of a worker machine, editable apart from each other (#2551). The pencil
// next to the name opens a small form; a new name keeps the target, a new target keeps the
// name. A new target is checked on the machine first (it must answer with this build), so a
// typo never leaves a machine that cannot be reached. Former names that open issues still carry
// as `host:` labels get a calm note with the offer to move the labels (`AliasLabelNote`).

import { useEffect, useRef, useState, type SyntheticEvent } from "react";
import type { AliasLabel, HostEntry, LocalHost } from "../../core/hostsApi";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { HostNameField, hostNameOk } from "./HostNameField";
import { ProblemNote, type Problem } from "./HostParts";
import {
  editFieldsOf,
  editPlan,
  portOf,
  takenFor,
  targetProblem,
  type EditFields,
  type EditPlan,
  type TargetProblem,
} from "./hostEditModel";

const TARGET_MESSAGES: Readonly<Record<TargetProblem, () => string>> = {
  empty: () => t("hosts.editTargetEmpty"),
  spaces: () => t("hosts.editTargetSpaces"),
  dash: () => t("hosts.editTargetDash"),
  password: () => t("hosts.editTargetPassword"),
  too_long: () => t("hosts.editTargetTooLong"),
};

/**
 * The edit form. `onSave` runs the plan and resolves to the problem that stopped it, or `null`
 * once everything is saved; the page then closes the form and focuses the row under its new
 * name. Escape and "Cancel" close it unchanged (`onClose`).
 */
export function HostEditForm({
  host,
  hosts,
  local,
  testId,
  onSave,
  onClose,
}: {
  readonly host: HostEntry;
  readonly hosts: readonly HostEntry[];
  readonly local: LocalHost | null;
  readonly testId: string;
  readonly onSave: (plan: EditPlan) => Promise<Problem | null>;
  readonly onClose: () => void;
}) {
  const [fields, setFields] = useState<EditFields>(() => editFieldsOf(host));
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const first = useRef<HTMLInputElement | null>(null);
  useEffect(() => {
    first.current?.focus();
  }, []);
  const taken = takenFor(host, hosts, local);
  const nameOk = fields.name.trim() === host.name || hostNameOk(fields.name, taken);
  const target = targetProblem(fields.ssh);
  const port = portOf(fields.port);
  const plan = nameOk ? editPlan(host, fields) : null;

  const submit = (event: SyntheticEvent) => {
    event.preventDefault();
    if (busy || plan === null) return;
    if (plan.name === null && plan.target === null) {
      onClose();
      return;
    }
    setBusy(true);
    setProblem(null);
    void onSave(plan).then((stopped) => {
      if (stopped === null) return;
      setBusy(false);
      setProblem(stopped);
    });
  };

  const change = (patch: Partial<EditFields>) => {
    setFields((f) => ({ ...f, ...patch }));
    setProblem(null);
  };

  return (
    <form
      className="local-host__form host-edit"
      onSubmit={submit}
      aria-label={t("hosts.editLabel", { name: host.name })}
      aria-busy={busy}
      onKeyDown={(event) => {
        // Escape closes the form, not the settings around it.
        if (event.key !== "Escape") return;
        event.stopPropagation();
        if (!busy) onClose();
      }}
      data-testid={`${testId}-edit`}
    >
      <HostNameField
        testId={`${testId}-edit-name`}
        label={t("hosts.editName")}
        hint={t("hosts.editNameHint")}
        value={fields.name}
        taken={taken}
        disabled={false}
        readOnly={busy}
        inputRef={first}
        showEmpty
        onChange={(name) => {
          change({ name });
        }}
      />
      <div className="host-edit__target">
        <div className="settings-labels wizard-field host-edit__ssh">
          <label className="wizard-label" htmlFor={`${testId}-edit-ssh-input`}>
            {t("hosts.editTarget")}
          </label>
          <Input
            id={`${testId}-edit-ssh-input`}
            type="text"
            mono
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            value={fields.ssh}
            readOnly={busy}
            aria-invalid={target !== null}
            aria-describedby={`${testId}-edit-ssh-hint`}
            onChange={(e) => {
              change({ ssh: e.target.value });
            }}
            data-testid={`${testId}-edit-ssh-input`}
          />
          <span
            className={`wizard-hint${target === null ? "" : " wizard-hint--problem"}`}
            id={`${testId}-edit-ssh-hint`}
            data-testid={`${testId}-edit-ssh-hint`}
          >
            {target === null ? t("hosts.editTargetHint") : TARGET_MESSAGES[target]()}
          </span>
        </div>
        <div className="settings-labels wizard-field host-edit__port">
          <label className="wizard-label" htmlFor={`${testId}-edit-port-input`}>
            {t("hosts.portLabel")}
          </label>
          <Input
            id={`${testId}-edit-port-input`}
            type="text"
            inputMode="numeric"
            autoComplete="off"
            placeholder="22"
            value={fields.port}
            readOnly={busy}
            aria-invalid={port === undefined}
            aria-describedby={port === undefined ? `${testId}-edit-port-hint` : undefined}
            onChange={(e) => {
              change({ port: e.target.value });
            }}
            data-testid={`${testId}-edit-port-input`}
          />
          {port === undefined && (
            <span
              className="wizard-hint wizard-hint--problem"
              id={`${testId}-edit-port-hint`}
              data-testid={`${testId}-edit-port-hint`}
            >
              {t("hosts.editPortInvalid")}
            </span>
          )}
        </div>
      </div>
      {busy && (
        <p
          className="automation-section-hint host-row__progress"
          role="status"
          data-testid={`${testId}-edit-saving`}
        >
          {plan?.target == null
            ? t("hosts.editSaving")
            : t("hosts.editChecking", { target: plan.target.ssh })}
        </p>
      )}
      {problem !== null && (
        <ProblemNote
          problem={problem}
          testId={`${testId}-edit-problem`}
          {...(plan?.target == null
            ? {}
            : { reach: { target: plan.target.ssh, port: plan.target.port } })}
        />
      )}
      <div className="automation-actions">
        <Button
          variant="secondary"
          aria-disabled={busy}
          onClick={() => {
            if (!busy) onClose();
          }}
          data-testid={`${testId}-edit-cancel`}
        >
          {t("hosts.cancel")}
        </Button>
        <Button
          variant="primary"
          type="submit"
          aria-disabled={busy}
          disabled={!busy && plan === null}
          data-testid={`${testId}-edit-save`}
        >
          {t("hosts.localSave")}
        </Button>
      </div>
    </form>
  );
}

/**
 * Open issues still name this machine by a former name: they keep running here, nothing to do.
 * The button moves their labels to the name now; the former name goes once no issue uses it.
 */
export function AliasLabelNote({
  alias,
  testId,
  busy,
  problem,
  onRelabel,
}: {
  readonly alias: AliasLabel;
  readonly testId: string;
  readonly busy: boolean;
  readonly problem: Problem | null;
  readonly onRelabel: () => void;
}) {
  return (
    <div className="host-alias" role="status" data-testid={testId}>
      <p className="settings-switch__hint" data-testid={`${testId}-text`}>
        {t("hosts.aliasInUse", {
          count: alias.count,
          label: alias.label,
          name: alias.host,
        })}
      </p>
      <div className="automation-actions">
        <Button
          variant="secondary"
          aria-disabled={busy}
          title={alias.repos.join(", ")}
          onClick={() => {
            if (!busy) onRelabel();
          }}
          data-testid={`${testId}-relabel`}
        >
          {busy
            ? t("hosts.aliasRelabelling")
            : t("hosts.aliasRelabel", { label: `host:${alias.host}` })}
        </Button>
      </div>
      {problem !== null && <ProblemNote problem={problem} testId={`${testId}-problem`} />}
    </div>
  );
}
