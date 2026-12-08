// This machine's name for `host:` labels and the labels that name no host (#750). Both work
// without `ssh`, so the page shows them in the store build too. The forge write (removing a
// label) runs in Rust (`crates/core/src/orchestration/host_labels.rs`) after a confirmation.

import { useCallback, useEffect, useRef, type SyntheticEvent } from "react";
import type { DesktopUse, LocalHost, UnknownHostLabel } from "../../core/hostsApi";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { SectionHeader } from "../../ui/SectionHeader";
import { normalizeHostName } from "../../core/hostName";
import { useDraft } from "../../state/drafts";
import { DesktopUseField, MaxWorkersField, ProblemNote, type Problem } from "./HostParts";
import { HostNameField, hostNameOk, labelHostProblem } from "./HostNameField";
import { hostSlug, localAliasList, localTitleKey } from "./hosts";

const ID = "settings-hosts-local";
/** Test-id prefix of this machine's row; the page focuses its "Rename" button after a rename. */
export const LOCAL_ROW_ID = ID;
const LABELS = "settings-hosts-labels";
/** The rename form's typed name is kept as a draft (#1386): it outlives a page switch. */
const RENAME_DRAFT = "settings-hosts-local-rename";

/** "This machine: studio" with its other names and a rename form. */
export function LocalHostRow({
  local,
  busy,
  problem,
  satellites = [],
  coresPerWorker,
  onRename,
  onRemoveAlias,
  onMaxWorkers,
  desktopTests = false,
  onDesktopUse,
}: {
  readonly local: LocalHost;
  /** Agent Desktop can run here (not the store build): offer the desktop use (#995). */
  readonly desktopTests?: boolean;
  /** Saves whether workers may use this machine's desktop (#995). */
  readonly onDesktopUse?: (use: DesktopUse) => void;
  /** `dispatch.cores_per_worker`, named by the automatic value's hint. */
  readonly coresPerWorker: number;
  /** Saves this machine's "workers at once" (#967); `null` = automatic. */
  readonly onMaxWorkers: (max: number | null) => void;
  /** Names of the other worker machines; this machine may not take one. */
  readonly satellites?: readonly string[];
  readonly busy: boolean;
  readonly problem: Problem | null;
  /** Resolves `true` once saved, so the form closes only then. */
  readonly onRename: (name: string) => Promise<boolean>;
  readonly onRemoveAlias: (alias: string) => void;
}) {
  // The open form and its typed name live in the draft store, not here (#1386).
  const unsaved = useCallback(
    (name: string) => (normalizeHostName(name) === local.name ? null : t("quit.draftHostName")),
    [local.name],
  );
  const [kept, setDraft] = useDraft<string>(RENAME_DRAFT, unsaved);
  const editing = kept !== null;
  const draft = kept ?? local.name;
  const title = t(localTitleKey());
  // Opening the form focuses its field, closing it the "Rename" button (#1336): either control
  // unmounts, and WebKit would drop the focus to the page, where Escape closes the settings.
  const toggled = useRef(false);
  useEffect(() => {
    if (!toggled.current) return;
    toggled.current = false;
    const target = editing ? `${ID}-field-input` : `${ID}-rename`;
    document.querySelector<HTMLElement>(`[data-testid="${target}"]`)?.focus();
  }, [editing]);
  const edit = (on: boolean) => {
    toggled.current = true;
    setDraft(on ? local.name : null);
  };
  // A removed name's button goes: the next name's, the previous one's, else "Rename".
  const afterAlias = useRef<string | null>(null);
  useEffect(() => {
    const target = afterAlias.current;
    if (target === null) return;
    afterAlias.current = null;
    // Only where the removed button's focus fell to the page; a failed removal keeps it.
    if (document.activeElement !== null && document.activeElement !== document.body) return;
    document.querySelector<HTMLElement>(`[data-testid="${target}"]`)?.focus();
  }, [local.aliases]);

  const submit = (event: SyntheticEvent) => {
    event.preventDefault();
    if (busy) return;
    const name = normalizeHostName(draft);
    if (name === local.name) {
      edit(false);
      return;
    }
    if (!hostNameOk(name, { satellites })) return;
    void onRename(name).then((saved) => {
      if (saved) edit(false);
    });
  };

  return (
    <section className="settings-section" aria-labelledby={`${ID}-title`} data-testid={ID}>
      <Card as="div">
        <div className="automation-row local-host">
          <div className="automation-row__head">
            <span className="list-row__text host-row__text local-host__text">
              <span className="list-row__label" id={`${ID}-title`} data-testid={`${ID}-name`}>
                {title}: <strong>{local.name}</strong>
              </span>
              <span className="settings-switch__hint" data-testid={`${ID}-hint`}>
                {t("hosts.localHint", { name: local.name })}
              </span>
            </span>
            {!editing && (
              <Button
                variant="secondary"
                aria-disabled={busy}
                onClick={() => {
                  if (busy) return;
                  edit(true);
                }}
                data-testid={`${ID}-rename`}
              >
                {t("hosts.localRename")}
              </Button>
            )}
          </div>
          <div className="local-host__aliases" data-testid={`${ID}-aliases`}>
            <span className="settings-switch__hint">
              {t("hosts.localAliases", { list: localAliasList(local.aliases) })}
            </span>
            {local.aliases.map((alias) => (
              <button
                key={alias}
                type="button"
                className="local-host__alias"
                aria-disabled={busy}
                aria-label={t("hosts.localAliasRemove", { alias })}
                title={t("hosts.localAliasRemove", { alias })}
                onClick={() => {
                  if (busy) return;
                  const rest = local.aliases.filter((a) => a !== alias);
                  const near = rest[Math.min(local.aliases.indexOf(alias), rest.length - 1)];
                  afterAlias.current =
                    near === undefined ? `${ID}-rename` : `${ID}-alias-${hostSlug(near)}-remove`;
                  onRemoveAlias(alias);
                }}
                data-testid={`${ID}-alias-${hostSlug(alias)}-remove`}
              >
                {alias} ×
              </button>
            ))}
          </div>
          <div className="host-fields">
            <MaxWorkersField
              testId={`${ID}-max-workers`}
              value={local.max_workers}
              auto={local.auto_workers}
              coresPerWorker={coresPerWorker}
              disabled={busy}
              onChange={onMaxWorkers}
            />
            {desktopTests && onDesktopUse !== undefined && (
              <DesktopUseField
                testId={`${ID}-desktop-use`}
                name={local.name}
                value={local.desktop_use}
                disabled={busy}
                onChange={onDesktopUse}
              />
            )}
          </div>
          {editing && (
            <form
              className="local-host__form"
              onSubmit={submit}
              onKeyDown={(event) => {
                // Escape closes the form, not the settings around it.
                if (event.key !== "Escape") return;
                event.stopPropagation();
                if (!busy) edit(false);
              }}
              data-testid={`${ID}-form`}
            >
              <HostNameField
                testId={`${ID}-field`}
                label={t("hosts.localNameField")}
                value={draft}
                taken={{ satellites }}
                disabled={false}
                readOnly={busy}
                showEmpty
                onChange={setDraft}
              />
              <div className="automation-actions">
                <Button
                  variant="secondary"
                  aria-disabled={busy}
                  onClick={() => {
                    if (!busy) edit(false);
                  }}
                  data-testid={`${ID}-cancel`}
                >
                  {t("hosts.cancel")}
                </Button>
                <Button
                  variant="primary"
                  type="submit"
                  aria-disabled={busy}
                  disabled={
                    !busy &&
                    normalizeHostName(draft) !== local.name &&
                    !hostNameOk(draft, { satellites })
                  }
                  data-testid={`${ID}-save`}
                >
                  {t("hosts.localSave")}
                </Button>
              </div>
            </form>
          )}
          {problem !== null && <ProblemNote problem={problem} testId={`${ID}-problem`} />}
        </div>
      </Card>
    </section>
  );
}

/**
 * The `host:` labels on the enabled repos that name no host, with counts and the three ways
 * out: set it up as a satellite, treat it as this machine, or remove it from the issues.
 */
export function UnknownLabels({
  labels,
  canAddSatellite,
  confirming,
  busy,
  problem,
  onAdd,
  onLocal,
  onAskRemove,
  onCancelRemove,
  onRemove,
}: {
  readonly labels: readonly UnknownHostLabel[];
  /** False in the store build, which cannot reach satellites. */
  readonly canAddSatellite: boolean;
  /** The label whose removal waits for confirmation. */
  readonly confirming: string | null;
  /** The label being changed right now. */
  readonly busy: string | null;
  readonly problem: { readonly label: string; readonly problem: Problem } | null;
  readonly onAdd: (label: UnknownHostLabel) => void;
  readonly onLocal: (label: UnknownHostLabel) => void;
  readonly onAskRemove: (label: UnknownHostLabel) => void;
  readonly onCancelRemove: () => void;
  readonly onRemove: (label: UnknownHostLabel) => void;
}) {
  if (labels.length === 0) return null;
  return (
    <section
      className="settings-section host-labels"
      aria-labelledby={`${LABELS}-title`}
      data-testid={LABELS}
    >
      <div className="host-labels__box">
        <SectionHeader title={t("hosts.labelsTitle")} id={`${LABELS}-title`} />
        <p className="automation-section-hint" data-testid={`${LABELS}-hint`}>
          {t("hosts.labelsHint")}
        </p>
        <ul className="host-labels__list">
          {labels.map((label) => {
            const testId = `${LABELS}-${hostSlug(label.host)}`;
            const working = busy === label.label;
            const noName = labelHostProblem(label.label, label.host);
            const disabled = busy !== null;
            return (
              <li key={label.label} className="host-labels__item" data-testid={testId}>
                <div className="host-labels__head">
                  <code className="host-labels__name" data-testid={`${testId}-label`}>
                    {label.label}
                  </code>
                  <span className="host-labels__count" data-testid={`${testId}-count`}>
                    {t("hosts.labelsIssues", { count: label.count })}
                  </span>
                  <span className="settings-switch__hint host-labels__repos">
                    {t("hosts.labelsRepos", { repos: label.repos.join(", ") })}
                  </span>
                </div>
                {noName !== null && (
                  <p className="settings-switch__hint" data-testid={`${testId}-no-name`}>
                    {noName}
                  </p>
                )}
                {confirming === label.label ? (
                  <div
                    className="account-confirm automation-confirm"
                    role="group"
                    data-testid={`${testId}-confirm`}
                  >
                    <span>
                      {t("hosts.labelConfirm", { label: label.label, count: label.count })}
                    </span>
                    <div className="account-confirm__actions">
                      <Button
                        variant="secondary"
                        busy={working}
                        onClick={onCancelRemove}
                        data-testid={`${testId}-confirm-cancel`}
                      >
                        {t("hosts.cancel")}
                      </Button>
                      <Button
                        variant="primary"
                        busy={working}
                        onClick={() => {
                          onRemove(label);
                        }}
                        data-testid={`${testId}-confirm-remove`}
                      >
                        {t("hosts.labelRemoveConfirm")}
                      </Button>
                    </div>
                  </div>
                ) : (
                  <div className="automation-actions">
                    {canAddSatellite && (
                      <Button
                        variant="secondary"
                        disabled={disabled || noName !== null}
                        onClick={() => {
                          onAdd(label);
                        }}
                        data-testid={`${testId}-add`}
                      >
                        {t("hosts.labelAdd")}
                      </Button>
                    )}
                    <Button
                      variant="secondary"
                      disabled={disabled || noName !== null}
                      onClick={() => {
                        onLocal(label);
                      }}
                      data-testid={`${testId}-local`}
                    >
                      {t("hosts.labelLocal")}
                    </Button>
                    <Button
                      variant="secondary"
                      disabled={disabled}
                      onClick={() => {
                        onAskRemove(label);
                      }}
                      data-testid={`${testId}-remove`}
                    >
                      {t("hosts.labelRemove")}
                    </Button>
                  </div>
                )}
                {problem?.label === label.label && (
                  <ProblemNote problem={problem.problem} testId={`${testId}-problem`} />
                )}
              </li>
            );
          })}
        </ul>
      </div>
    </section>
  );
}
