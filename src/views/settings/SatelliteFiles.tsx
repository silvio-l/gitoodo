// "Files for worker machines" in Settings → Worker and test machines: files and folders from the home
// folder that go to the same place on every worker machine that takes this computer's setup
// along. One list for all machines (the machine's "Take my setup along" switch decides whether
// it gets them); nothing is preselected, suggestions wait for the user's "Add". Paths, sizes and
// states only: no content ever reaches the app.

import { useEffect, useState, type SyntheticEvent } from "react";
import {
  hostFilesDismiss,
  hostFilesList,
  hostFilesSet,
  hostFilesSuggest,
  type FilesEntry,
  type FilesHostStatus,
  type FilesList,
  type FilesSuggestion,
} from "../../core/hostsApi";
import type { DispatcherStatus } from "../../core/types";
import { formatAge, formatBinaryBytes, formatDateTime, t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Chip } from "../../ui/Chip";
import { Input } from "../../ui/Input";
import { SectionHeader } from "../../ui/SectionHeader";
import { fieldDescribedBy } from "../../ui/field";
import { useNow } from "../../state/sync";
import { failureOf } from "./hosts";
import {
  MAX_FILES_ENTRIES,
  addTyped,
  attention,
  machineSummary,
  machines,
  openSuggestions,
  reasonKey,
  removePath,
  stateKey,
  withoutDismissed,
  type TypedProblem,
} from "./satelliteFilesModel";

const ID = "settings-hosts-files";
const EXAMPLE = "~/.config/tool/settings.toml";

type Load<T> =
  | { readonly phase: "loading" }
  | { readonly phase: "failed" }
  | { readonly phase: "ready"; readonly value: T };

type Suggest =
  | { readonly phase: "closed" }
  | { readonly phase: "loading" }
  | { readonly phase: "failed" }
  | { readonly phase: "ready"; readonly list: readonly FilesSuggestion[] };

function problemText(problem: TypedProblem): string {
  switch (problem.kind) {
    case "home":
      return t("satelliteFiles.errorHome");
    case "unusable":
      return t("satelliteFiles.errorUnusable");
    case "ssh":
      return t("satelliteFiles.errorSsh");
    case "twice":
      return t("satelliteFiles.errorTwice");
    case "many":
      return t("satelliteFiles.errorMany", { max: MAX_FILES_ENTRIES });
  }
}

/** What one chosen path is here: kind, count and size. */
function entryLine(entry: FilesEntry): string {
  switch (entry.kind) {
    case "file":
      return t("satelliteFiles.entryFile", { size: formatBinaryBytes(entry.size) });
    case "folder":
      return tp("satelliteFiles.entryFolder", entry.files, { size: formatBinaryBytes(entry.size) });
    case "missing":
      return t("satelliteFiles.entryMissing");
    case "guarded":
      return t("satelliteFiles.entryGuarded");
    case "not_regular":
      return t("satelliteFiles.entryNotRegular");
  }
}

function EntryRow({
  entry,
  disabled,
  onRemove,
}: {
  readonly entry: FilesEntry;
  readonly disabled: boolean;
  readonly onRemove: () => void;
}) {
  const skipped = entry.skipped ?? [];
  const problem =
    entry.kind === "missing" || entry.kind === "guarded" || entry.kind === "not_regular";
  return (
    <li className="satellite-files__item" data-testid={`${ID}-item`}>
      <div className="satellite-files__text">
        <code className="satellite-files__path" dir="ltr">
          {entry.path}
        </code>
        <span
          className={`settings-switch__hint${problem ? " wizard-hint--problem" : ""}`}
          data-testid={`${ID}-kind`}
        >
          {entryLine(entry)}
        </span>
        {entry.link && (
          <span className="settings-switch__hint" data-testid={`${ID}-link`}>
            {t("satelliteFiles.linkSelf")}
          </span>
        )}
        {entry.links > 0 && (
          <span className="settings-switch__hint" data-testid={`${ID}-links`}>
            {tp("satelliteFiles.linksInside", entry.links)}
          </span>
        )}
        {skipped.length > 0 && (
          <details className="satellite-files__skipped" data-testid={`${ID}-skipped`}>
            <summary className="settings-switch__hint" data-testid={`${ID}-skipped-toggle`}>
              {tp("satelliteFiles.staysHere", skipped.length)}
            </summary>
            <ul className="satellite-files__paths">
              {skipped.map((s) => (
                <li key={s.rel} className="settings-switch__hint">
                  <code dir="ltr">~/{s.rel}</code> · {t(reasonKey(s.reason))}
                </li>
              ))}
            </ul>
          </details>
        )}
      </div>
      <Button
        variant="secondary"
        aria-disabled={disabled}
        aria-label={t("satelliteFiles.removeFor", { path: entry.path })}
        onClick={() => {
          if (!disabled) onRemove();
        }}
        data-testid={`${ID}-remove`}
      >
        {t("satelliteFiles.remove")}
      </Button>
    </li>
  );
}

/** One machine: when it was checked, its counts per state, and the files that need a look. */
function MachineRow({
  name,
  status,
  now,
  failure,
  onDismiss,
}: {
  readonly name: string;
  readonly status: FilesHostStatus;
  readonly now: number;
  /** Why dismissing the note on copies left in place failed, if it did. */
  readonly failure: string | null;
  readonly onDismiss: (host: string, paths: readonly string[]) => void;
}) {
  const summary = machineSummary(status);
  const look = attention(status);
  const kept = status.kept ?? [];
  const testId = `${ID}-machine-${name}`;
  return (
    <li className="satellite-files__machine" data-testid={testId}>
      <div className="satellite-files__machine-head">
        <span className="list-row__label">{name}</span>
        {summary.kind === "off" && (
          <span className="settings-switch__hint">{t("satelliteFiles.machineOff")}</span>
        )}
        {summary.kind === "waiting" && (
          <span className="settings-switch__hint">{t("satelliteFiles.machineWaiting")}</span>
        )}
        {summary.kind === "error" && (
          <span
            className="settings-switch__hint wizard-hint--problem"
            data-testid={`${testId}-error`}
          >
            {t("satelliteFiles.machineError")}
          </span>
        )}
        {summary.kind === "checked" && (
          <span
            className="settings-switch__hint"
            title={formatDateTime(summary.at * 1000)}
            data-testid={`${testId}-at`}
          >
            {t("satelliteFiles.machineChecked", {
              when: formatAge(Math.max(0, now - summary.at * 1000)),
            })}
          </span>
        )}
      </div>
      {summary.kind === "checked" && (
        <div className="satellite-files__chips" data-testid={`${testId}-counts`}>
          {summary.counts.synced > 0 && (
            <Chip tone="selected">
              {t("satelliteFiles.countSynced", { count: summary.counts.synced })}
            </Chip>
          )}
          {summary.counts.pending > 0 && (
            <Chip tone="outline">
              {t("satelliteFiles.countPending", { count: summary.counts.pending })}
            </Chip>
          )}
          {summary.counts.failed > 0 && (
            <Chip tone="error">
              {t("satelliteFiles.countFailed", { count: summary.counts.failed })}
            </Chip>
          )}
          {summary.counts.conflict > 0 && (
            <Chip tone="waiting">
              {t("satelliteFiles.countConflict", { count: summary.counts.conflict })}
            </Chip>
          )}
        </div>
      )}
      {look.length > 0 && (
        <details className="satellite-files__skipped" data-testid={`${testId}-files`}>
          <summary className="settings-switch__hint" data-testid={`${testId}-files-toggle`}>
            {t("satelliteFiles.details")}
          </summary>
          <ul className="satellite-files__paths">
            {look.map((file) => (
              <li key={file.rel} className="settings-switch__hint" data-testid={`${testId}-file`}>
                <code dir="ltr">~/{file.rel}</code> · {t(stateKey(file.state))}
                {file.reason !== undefined && file.reason !== null && (
                  <> · {t(reasonKey(file.reason))}</>
                )}
              </li>
            ))}
          </ul>
        </details>
      )}
      {kept.length > 0 && (
        <div className="satellite-files__kept" data-testid={`${testId}-kept`}>
          <p className="settings-switch__hint">
            {t("satelliteFiles.kept", { paths: kept.map((rel) => `~/${rel}`).join(", ") })}
          </p>
          <Button
            variant="secondary"
            aria-label={t("satelliteFiles.keptDismissFor", { machine: name })}
            onClick={() => {
              onDismiss(name, kept);
            }}
            data-testid={`${testId}-kept-dismiss`}
          >
            {t("satelliteFiles.keptDismiss")}
          </Button>
        </div>
      )}
      {failure !== null && (
        <p
          className="settings-switch__hint wizard-hint--problem"
          role="alert"
          data-testid={`${testId}-dismiss-failed`}
        >
          {failure}
        </p>
      )}
    </li>
  );
}

/** The section as it shows; `SatelliteFiles` loads and saves. */
export function SatelliteFilesView({
  list,
  statuses,
  suggest,
  typed,
  error,
  notice,
  busy,
  now,
  onTyped,
  onSave,
  onProblem,
  onSuggest,
  dismissFailed = null,
  onDismiss = () => undefined,
}: {
  readonly list: Load<FilesList>;
  readonly statuses: Readonly<Record<string, FilesHostStatus>> | undefined;
  readonly suggest: Suggest;
  readonly typed: string;
  readonly error: string | null;
  readonly notice: string | null;
  readonly busy: boolean;
  readonly now: number;
  readonly onTyped: (value: string) => void;
  /** The whole list to store; `clear` empties the form once it is saved (a typed path). */
  readonly onSave: (paths: readonly string[], clear: boolean) => void;
  /** Why the typed path cannot be added. */
  readonly onProblem: (text: string) => void;
  readonly onSuggest: () => void;
  /** The machine whose note on copies left in place could not be dismissed, and why. */
  readonly dismissFailed?: { readonly host: string; readonly text: string } | null;
  /** "Dismiss" on the note that copies were left in place on `host`. */
  readonly onDismiss?: (host: string, paths: readonly string[]) => void;
}) {
  const paths = list.phase === "ready" ? list.value.entries.map((e) => e.path) : [];
  const shown = machines(statuses);
  const open = suggest.phase === "ready" ? openSuggestions(paths, suggest.list) : [];
  const limits = list.phase === "ready" ? list.value.limits : null;
  const submit = (event: SyntheticEvent) => {
    event.preventDefault();
    if (busy || list.phase !== "ready") return;
    const added = addTyped(paths, typed);
    if ("problem" in added) {
      onProblem(problemText(added.problem));
      return;
    }
    onSave(added.list, true);
  };
  return (
    <section
      className="settings-section satellite-files"
      aria-labelledby={`${ID}-title`}
      data-testid={ID}
    >
      <SectionHeader title={t("satelliteFiles.title")} id={`${ID}-title`} />
      <p className="automation-section-hint" id={`${ID}-hint`}>
        {t("satelliteFiles.hint")}
      </p>
      {limits !== null && (
        <p className="automation-section-hint" data-testid={`${ID}-limits`}>
          {t("satelliteFiles.limits", {
            files: limits.files,
            file: formatBinaryBytes(limits.file),
            total: formatBinaryBytes(limits.total),
          })}
        </p>
      )}
      <Card className="satellite-files__card">
        {list.phase === "loading" && (
          <p className="settings-switch__hint">{t("satelliteFiles.loading")}</p>
        )}
        {list.phase === "failed" && (
          <p className="settings-switch__hint wizard-hint--problem">
            {t("satelliteFiles.loadFailed")}
          </p>
        )}
        {list.phase === "ready" &&
          (list.value.entries.length === 0 ? (
            <p className="settings-switch__hint" data-testid={`${ID}-none`}>
              {t("satelliteFiles.none")}
            </p>
          ) : (
            <ul className="satellite-files__list" data-testid={`${ID}-list`}>
              {list.value.entries.map((entry) => (
                <EntryRow
                  key={entry.path}
                  entry={entry}
                  disabled={busy}
                  onRemove={() => {
                    onSave(removePath(paths, entry.path), false);
                  }}
                />
              ))}
            </ul>
          ))}
        <form className="satellite-files__form" onSubmit={submit} data-testid={`${ID}-form`}>
          <label className="satellite-files__field">
            <span className="wizard-hint">{t("satelliteFiles.pathLabel")}</span>
            <Input
              mono
              type="text"
              dir="ltr"
              autoComplete="off"
              autoCapitalize="off"
              spellCheck={false}
              value={typed}
              placeholder={t("satelliteFiles.placeholder", { example: EXAMPLE })}
              aria-invalid={error === null ? undefined : true}
              aria-describedby={fieldDescribedBy(
                `${ID}-hint`,
                error === null ? undefined : `${ID}-error`,
              )}
              onChange={(e) => {
                onTyped(e.target.value);
              }}
              data-testid={`${ID}-input`}
            />
          </label>
          <Button
            variant="secondary"
            type="submit"
            aria-disabled={busy || list.phase !== "ready"}
            data-testid={`${ID}-add`}
          >
            {t("satelliteFiles.add")}
          </Button>
        </form>
        {error !== null && (
          <span
            className="wizard-hint wizard-hint--problem list-field__message"
            id={`${ID}-error`}
            role="alert"
            data-testid={`${ID}-error`}
          >
            {error}
          </span>
        )}
        {notice !== null && (
          <span className="settings-switch__hint" role="status" data-testid={`${ID}-notice`}>
            {notice}
          </span>
        )}
        <div className="satellite-files__suggest">
          <Button
            variant="secondary"
            aria-disabled={suggest.phase === "loading"}
            onClick={() => {
              if (suggest.phase !== "loading") onSuggest();
            }}
            data-testid={`${ID}-suggest`}
          >
            {t("satelliteFiles.suggest")}
          </Button>
          {suggest.phase === "loading" && (
            <span className="settings-switch__hint">{t("satelliteFiles.loading")}</span>
          )}
          {suggest.phase === "failed" && (
            <span className="settings-switch__hint wizard-hint--problem">
              {t("satelliteFiles.loadFailed")}
            </span>
          )}
        </div>
        {suggest.phase === "ready" && (
          <div className="satellite-files__suggestions" data-testid={`${ID}-suggestions`}>
            <span className="settings-switch__hint">
              {open.length === 0
                ? t("satelliteFiles.suggestNone")
                : t("satelliteFiles.suggestHint")}
            </span>
            {open.length > 0 && (
              <ul className="satellite-files__list">
                {open.map((s) => (
                  <li
                    key={s.path}
                    className="satellite-files__item"
                    data-testid={`${ID}-suggestion`}
                  >
                    <div className="satellite-files__text">
                      <code className="satellite-files__path" dir="ltr">
                        {s.path}
                      </code>
                      <span className="settings-switch__hint">
                        {t("satelliteFiles.suggestFrom", { files: s.from.join(", ") })}
                      </span>
                    </div>
                    <Button
                      variant="secondary"
                      aria-disabled={busy}
                      aria-label={t("satelliteFiles.suggestAddFor", { path: s.path })}
                      onClick={() => {
                        if (!busy && list.phase === "ready") onSave([...paths, s.path], false);
                      }}
                      data-testid={`${ID}-suggestion-add`}
                    >
                      {t("satelliteFiles.add")}
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </Card>
      {shown.length > 0 && (
        <>
          <h4 className="satellite-files__subtitle">{t("satelliteFiles.machinesTitle")}</h4>
          <Card as="ul" className="satellite-files__machines" data-testid={`${ID}-machines`}>
            {shown.map(([name, status]) => (
              <MachineRow
                key={name}
                name={name}
                status={status}
                now={now}
                failure={dismissFailed?.host === name ? dismissFailed.text : null}
                onDismiss={onDismiss}
              />
            ))}
          </Card>
        </>
      )}
    </section>
  );
}

function saveError(err: unknown): string {
  const failure = failureOf(err);
  if (failure.reason === "files_guarded") return t("satelliteFiles.entryGuarded");
  if (failure.reason === "files_invalid") return t("satelliteFiles.errorUnusable");
  return t("satelliteFiles.saveFailed", { reason: failure.message });
}

/** The section with its loading and saving. */
export function SatelliteFiles({
  status,
}: {
  readonly status: DispatcherStatus | null | undefined;
}) {
  const [list, setList] = useState<Load<FilesList>>({ phase: "loading" });
  const [suggest, setSuggest] = useState<Suggest>({ phase: "closed" });
  const [typed, setTyped] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [reload, setReload] = useState(0);
  const [dismissed, setDismissed] = useState<Readonly<Record<string, readonly string[]>>>({});
  const [dismissFailed, setDismissFailed] = useState<{
    readonly host: string;
    readonly text: string;
  } | null>(null);
  const now = useNow(60_000);
  useEffect(() => {
    let live = true;
    hostFilesList().then(
      (value) => {
        if (live) setList({ phase: "ready", value });
      },
      () => {
        if (live) setList({ phase: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [reload]);
  const save = (paths: readonly string[], clear: boolean) => {
    setBusy(true);
    setError(null);
    setNotice(null);
    hostFilesSet(paths)
      .then(
        () => {
          if (clear) setTyped("");
          setNotice(t("satelliteFiles.saved"));
          setReload((n) => n + 1);
        },
        (err: unknown) => {
          setError(saveError(err));
        },
      )
      .finally(() => {
        setBusy(false);
      });
  };
  const loadSuggestions = () => {
    setSuggest({ phase: "loading" });
    hostFilesSuggest().then(
      (found) => {
        setSuggest({ phase: "ready", list: found });
      },
      () => {
        setSuggest({ phase: "failed" });
      },
    );
  };
  const dismiss = (host: string, paths: readonly string[]) => {
    setDismissFailed(null);
    setDismissed((was) => ({ ...was, [host]: [...(was[host] ?? []), ...paths] }));
    hostFilesDismiss(host, paths).catch((err: unknown) => {
      setDismissed((was) => ({
        ...was,
        [host]: (was[host] ?? []).filter((rel) => !paths.includes(rel)),
      }));
      setDismissFailed({
        host,
        text: t("satelliteFiles.dismissFailed", { reason: failureOf(err).message }),
      });
    });
  };
  return (
    <SatelliteFilesView
      list={list}
      statuses={withoutDismissed(status?.files, dismissed)}
      suggest={suggest}
      typed={typed}
      error={error}
      notice={notice}
      busy={busy}
      now={now}
      onTyped={(value) => {
        setTyped(value);
        setError(null);
      }}
      onSave={save}
      onProblem={setError}
      onSuggest={loadSuggestions}
      dismissFailed={dismissFailed}
      onDismiss={dismiss}
    />
  );
}
