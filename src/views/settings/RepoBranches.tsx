// The repository's own target and release branch (#2715, part of #2708), in its settings under
// "Merging": two optional fields, shown as "Automatic: <detected>" until the person types a
// branch. A branch saves on leaving the field or on Return; "Automatic" empties it again.
// The core decides what automatic is (`gitoodo_core::repo_branches`); the frontend only shows it.

import { useEffect, useId, useState } from "react";
import { repoBranches, setRepoBranches, type RepoBranches } from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Input } from "../../ui/Input";
import { SaveStatus, useInstantSave, useTextCommit } from "./SaveStatus";

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly saved: RepoBranches };

type Which = "integration" | "release";

/**
 * What typing `text` into one field changes: `{ value }` with the new setting (null is automatic,
 * a blank field is automatic), or null when it equals the stored one.
 */
export function branchCommit(
  stored: string | null,
  text: string,
): { readonly value: string | null } | null {
  const wanted = text.trim();
  if (wanted === (stored ?? "")) return null;
  return { value: wanted === "" ? null : wanted };
}

function BranchField({
  which,
  testId,
  stored,
  placeholder,
  hint,
  label,
  missing,
  onSave,
}: {
  readonly which: Which;
  /** The notice that the set branch is missing on the forge, if it is. */
  readonly missing: string | null;
  readonly testId: string;
  readonly stored: string | null;
  readonly placeholder: string;
  readonly hint: string;
  readonly label: string;
  readonly onSave: (which: Which, value: string | null) => void;
}) {
  const inputId = useId();
  const field = useTextCommit({
    stored: stored ?? "",
    delay: null,
    onCommit: (text) => {
      const next = branchCommit(stored, text);
      if (next === null) return "unchanged";
      onSave(which, next.value);
      return "saved";
    },
  });
  return (
    <div className="settings-labels wizard-field" data-testid={`${testId}-${which}`}>
      <label className="wizard-label" htmlFor={inputId}>
        {label}
      </label>
      <div className="repo-settings__row">
        <Input
          id={inputId}
          type="text"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          value={field.value}
          placeholder={placeholder}
          aria-describedby={`${inputId}-hint`}
          onChange={(e) => {
            field.onChange(e.target.value);
          }}
          onBlur={field.onBlur}
          onKeyDown={field.onKeyDown}
          data-testid={`${testId}-${which}-input`}
        />
        {stored !== null && (
          <Button
            variant="secondary"
            onClick={() => {
              field.reset();
              onSave(which, null);
            }}
            aria-label={t("repoSettings.useAutomaticFor", { setting: label })}
            data-testid={`${testId}-${which}-auto`}
          >
            {t("repoSettings.useAutomatic")}
          </Button>
        )}
      </div>
      {missing !== null && (
        <span className="wizard-hint" role="status" data-testid={`${testId}-${which}-missing`}>
          {missing}
        </span>
      )}
      <span className="wizard-hint" id={`${inputId}-hint`}>
        {hint}
      </span>
    </div>
  );
}

/** The two fields; "Automatic: <detected>" shows while none is set. */
export function BranchFields({
  saved,
  testId,
  onSave,
}: {
  readonly saved: RepoBranches;
  readonly testId: string;
  readonly onSave: (which: Which, value: string | null) => void;
}) {
  const used = (saved.target_missing === null ? saved.integration : null) ?? saved.detected;
  const target =
    saved.detected === null
      ? t("repoSettings.targetAutoUnknown")
      : t("repoSettings.targetAuto", { branch: saved.detected });
  return (
    <>
      <BranchField
        which="integration"
        testId={testId}
        stored={saved.integration}
        placeholder={target}
        label={t("repoSettings.targetLabel")}
        hint={t("repoSettings.targetHint")}
        missing={
          saved.target_missing === null
            ? null
            : saved.detected === null
              ? t("repoSettings.branchNoTargetSet", { configured: saved.target_missing })
              : t("repoSettings.targetMissing", {
                  branch: saved.target_missing,
                  used: saved.detected,
                })
        }
        onSave={onSave}
      />
      <BranchField
        which="release"
        testId={testId}
        stored={saved.release}
        placeholder={t("repoSettings.releaseAuto")}
        label={t("repoSettings.releaseLabel")}
        hint={t("repoSettings.releaseHint")}
        missing={
          saved.release_missing === null
            ? null
            : used === null
              ? t("repoSettings.releaseMissing", { branch: saved.release_missing })
              : t("repoSettings.releaseMissingUsed", { branch: saved.release_missing, used })
        }
        onSave={onSave}
      />
    </>
  );
}

/** Target and release branch of one repository. */
export function RepoBranchesPanel({
  account,
  repo,
  testId,
  onIntegrationSaved,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
  readonly onIntegrationSaved: () => void;
}) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [round, setRound] = useState(0);
  const [invalid, setInvalid] = useState(false);
  const save = useInstantSave();
  useEffect(() => {
    let live = true;
    repoBranches(account, repo).then(
      (saved) => {
        if (live) setLoaded({ state: "ready", saved });
      },
      () => {
        if (live) setLoaded({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  if (loaded.state === "loading")
    return (
      <p className="settings-status" role="status" data-testid={`${testId}-loading`}>
        {t("repoSettings.loading")}
      </p>
    );
  if (loaded.state === "failed")
    return (
      <ErrorBar
        message={t("settings.loadFailed")}
        actionLabel={t("settings.retry")}
        onAction={() => {
          setLoaded({ state: "loading" });
          setRound((n) => n + 1);
        }}
        testId={`${testId}-load-error`}
      />
    );

  const saved = loaded.saved;
  const onSave = (which: Which, value: string | null) => {
    const before = saved;
    const next = { ...saved, [which]: value };
    setInvalid(false);
    setLoaded({ state: "ready", saved: next });
    save.run("branches", () =>
      setRepoBranches(account, repo, next.integration, next.release).then(
        (stored) => {
          setLoaded({ state: "ready", saved: { ...next, ...stored } });
          setRound((n) => n + 1);
          if (stored.integration !== before.integration) onIntegrationSaved();
        },
        (err: unknown) => {
          // The fields show what is stored; a refused name says so, any other failure can retry.
          setLoaded({ state: "ready", saved: before });
          if (
            typeof err === "object" &&
            err !== null &&
            "kind" in err &&
            err.kind === "invalid_answer"
          ) {
            setInvalid(true);
            return;
          }
          throw err;
        },
      ),
    );
  };
  return (
    <div className="repo-settings__branches" data-testid={testId}>
      <BranchFields saved={saved} testId={testId} onSave={onSave} />
      {invalid && (
        <ErrorBar message={t("repoSettings.branchInvalid")} testId={`${testId}-invalid`} />
      )}
      <SaveStatus
        state={save.state}
        onRetry={save.retry}
        testId={testId}
        message={t("repoSettings.branchesFailed")}
      />
    </div>
  );
}
