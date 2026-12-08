// The working copy of one repository (#430, #592): where it is, its own path and the clone, in
// the repository's settings (#926); and the central clone folder, shared by all repositories.
// Every read and write goes through Tauri commands; the frontend holds no token and no network.

import { useEffect, useId, useState } from "react";
import {
  chooseFolder,
  dispatcherSettings,
  saveDispatcherSettings,
  setupCloneRepo,
  setupLocalCopy,
  setupSetLocalPath,
  type ActiveRepo,
  type CloneState,
  type CopySource,
  type DispatcherForm,
} from "../../core/api";
import { t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { useFocusRescue } from "../../ui/focusRescue";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";
import { Input } from "../../ui/Input";
import { useTextCommit } from "./SaveStatus";

const ID = "settings-repo-detail";

const SOURCE: Record<CopySource, MessageKey> = {
  override: "repoDetail.sourceOverride",
  found: "repoDetail.sourceFound",
  clone_root: "repoDetail.sourceCloneRoot",
};

/** What the working copy folder holds, as one line. */
export function cloneText(clone: CloneState): string {
  switch (clone.state) {
    case "missing":
      return t("setup.cloneMissing");
    case "ready":
      return t("setup.cloneReady");
    case "foreign":
      return t("setup.cloneForeign", { remote: clone.remote });
    case "no_origin":
      return t("setup.cloneNoOrigin");
    case "not_repo":
      return t("setup.cloneNotRepo");
  }
}

/** Why a chosen working copy was refused (#592); `null` for any other failure. */
export function refusedPath(err: unknown): MessageKey | null {
  if (typeof err !== "object" || err === null || !("reason" in err)) return null;
  switch (err.reason) {
    case "path_foreign":
      return "repoDetail.pathForeign";
    case "path_no_origin":
      return "repoDetail.pathNoOrigin";
    case "path_not_repo":
      return "repoDetail.pathNotRepo";
    default:
      return null;
  }
}

type Copy =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly copy: ActiveRepo };

/**
 * The working copy: where it is, where that comes from, its own path and, if missing, a clone.
 * The setup assistant lists the copies of all repos of its run instead (`LocalCopies`, #590).
 * A typed path saves on leaving the field or on Return (#935), not while typing: half a path is
 * no copy, and the refusal would show before the path is complete.
 */
export function LocalCopy({
  account,
  repo,
  testId = ID,
  onChanged,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId?: string;
  readonly onChanged?: () => void;
}) {
  const [copy, setCopy] = useState<Copy>({ state: "loading" });
  const [attempt, setAttempt] = useState(0);
  const [working, setWorking] = useState(false);
  const [problem, setProblem] = useState<MessageKey | null>(null);
  const inputId = useId();
  // Retry, clone and remove can take away the pressed button; focus then goes to the path field,
  // or back to the retry button if loading failed again (#337).
  const arm = useFocusRescue(copy, () =>
    document.querySelector<HTMLElement>(
      `[data-testid="${testId}-path-input"], [data-testid="${testId}-local-error-action"]`,
    ),
  );

  useEffect(() => {
    let live = true;
    setupLocalCopy(account, repo).then(
      (next) => {
        if (live) setCopy({ state: "ready", copy: next });
      },
      () => {
        if (live) setCopy({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, attempt]);

  const stored = copy.state === "ready" ? (copy.copy.local_path ?? "") : "";
  const field = useTextCommit({
    stored,
    delay: null,
    onCommit: (text) => {
      const wanted = text.trim();
      if (wanted === stored) return "unchanged";
      run(setupSetLocalPath(account, repo, wanted === "" ? null : wanted), "repoDetail.pathFailed");
      return "saved";
    },
  });
  const reload = () => {
    arm();
    field.reset();
    setAttempt((n) => n + 1);
  };
  const changed = () => {
    reload();
    onChanged?.();
  };

  const run = (action: Promise<void>, failure: MessageKey) => {
    arm();
    setWorking(true);
    setProblem(null);
    action.then(
      () => {
        setWorking(false);
        changed();
      },
      (err: unknown) => {
        setWorking(false);
        setProblem(refusedPath(err) ?? failure);
      },
    );
  };

  if (copy.state === "loading") {
    return (
      <EmptyState role="status" data-testid={`${testId}-local-loading`}>
        {t("repoDetail.localLoading")}
      </EmptyState>
    );
  }
  if (copy.state === "failed") {
    return (
      <ErrorBar
        message={t("repoDetail.localFailed")}
        actionLabel={t("projectSetup.retry")}
        onAction={reload}
        testId={`${testId}-local-error`}
      />
    );
  }

  const current = copy.copy;
  // Pick the folder in Finder/Explorer and use it right away: a clone of this repo is taken, an
  // empty or new folder is offered for cloning, anything else is refused with the reason (#592).
  const pick = () => {
    chooseFolder(
      t("repoDetail.chooseTitle"),
      t("repoDetail.chooseMessage", { repo }),
      t("repoDetail.choosePrompt"),
      current.local_path ?? current.clone_path,
    ).then(
      (chosen) => {
        if (chosen !== null) run(setupSetLocalPath(account, repo, chosen), "repoDetail.pathFailed");
      },
      () => {
        setProblem("repoDetail.chooseFailed");
      },
    );
  };
  const clone = () => {
    arm();
    setWorking(true);
    setProblem(null);
    setupCloneRepo(account, repo).then(
      () => {
        setWorking(false);
        changed();
      },
      (err: unknown) => {
        setWorking(false);
        // The core clones only repos Gitoodo is active for; anything else is a failed clone.
        const notActive =
          typeof err === "object" && err !== null && "kind" in err && err.kind === "not_found";
        setProblem(notActive ? "repoDetail.cloneNeedsActive" : "setup.cloneFailed");
      },
    );
  };

  return (
    <Card as="ul" aria-busy={working}>
      <li className="repo-detail__copy" data-testid={`${testId}-local-copy`}>
        <span className="repo-detail__path" dir="ltr" title={current.clone_path}>
          {current.clone_path}
        </span>
        <span className="settings-switch__hint" data-testid={`${testId}-local-source`}>
          {t(SOURCE[current.copy_source])}
          {" · "}
          <span data-testid={`${testId}-local-state`}>{cloneText(current.clone)}</span>
        </span>
        {current.clone.state === "missing" && (
          <div className="wizard-actions wizard-actions--start">
            <span className="settings-switch__hint" data-testid={`${testId}-clone-target`}>
              {t("repoDetail.cloneTarget")}
            </span>
            <Button
              variant="primary"
              onClick={clone}
              busy={working}
              aria-busy={working}
              data-testid={`${testId}-clone`}
            >
              {working ? t("setup.working") : t("setup.cloneCreate")}
            </Button>
          </div>
        )}
      </li>
      <li className="settings-labels wizard-field" data-testid={`${testId}-path`}>
        <label className="wizard-label" htmlFor={inputId}>
          {t("repoDetail.pathLabel")}
        </label>
        <Input
          id={inputId}
          type="text"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          value={field.value}
          readOnly={working}
          aria-describedby={`${inputId}-hint`}
          onChange={(e) => {
            setProblem(null);
            field.onChange(e.target.value);
          }}
          onBlur={field.onBlur}
          onKeyDown={field.onKeyDown}
          data-testid={`${testId}-path-input`}
        />
        <span className="wizard-hint" id={`${inputId}-hint`}>
          {t("repoDetail.pathHint")}
        </span>
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="secondary"
            onClick={pick}
            busy={working}
            data-testid={`${testId}-path-choose`}
          >
            {t("repoDetail.choose")}
          </Button>
          {current.local_path !== null && (
            <Button
              variant="secondary"
              onClick={() => {
                field.reset();
                run(setupSetLocalPath(account, repo, null), "repoDetail.pathFailed");
              }}
              disabled={working}
              data-testid={`${testId}-path-clear`}
            >
              {t("repoDetail.pathClear")}
            </Button>
          )}
        </div>
      </li>
      {problem !== null && (
        <li>
          <ErrorBar message={t(problem, { repo })} testId={`${testId}-local-problem`} />
        </li>
      )}
    </Card>
  );
}

/**
 * The central clone folder (#592): where "Clone" puts every repo as `<owner>/<repo>` and where
 * existing clones are found. One setting for all repos, changed with the folder picker.
 */
export function CloneRoot({
  testId,
  disabled,
  onChanged,
}: {
  readonly testId: string;
  readonly disabled: boolean;
  readonly onChanged: () => void;
}) {
  const [form, setForm] = useState<DispatcherForm | null>(null);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    dispatcherSettings().then(
      (s) => {
        if (live) setForm(s.form);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  if (form === null) return null;
  const change = () => {
    chooseFolder(
      t("repoDetail.cloneRootTitle"),
      t("repoDetail.cloneRootMessage"),
      t("repoDetail.choosePrompt"),
      form.clone_root,
    ).then(
      (chosen) => {
        if (chosen === null) return;
        setSaving(true);
        setFailed(false);
        saveDispatcherSettings({ ...form, clone_root: chosen }).then(
          (reply) => {
            setSaving(false);
            if (reply.outcome === "saved") {
              setForm(reply.settings.form);
              onChanged();
            } else {
              setFailed(true);
            }
          },
          () => {
            setSaving(false);
            setFailed(true);
          },
        );
      },
      () => {
        setFailed(true);
      },
    );
  };
  return (
    <li className="repo-detail__copy" data-testid={`${testId}-clone-root`}>
      <span className="wizard-label">{t("repoDetail.cloneRootLabel")}</span>
      <span className="repo-detail__path" dir="ltr" data-testid={`${testId}-clone-root-path`}>
        {form.clone_root}
      </span>
      <span className="settings-switch__hint">{t("repoDetail.cloneRootHint")}</span>
      <div className="wizard-actions wizard-actions--start">
        <Button
          variant="secondary"
          onClick={change}
          busy={saving}
          disabled={disabled}
          aria-busy={saving}
          data-testid={`${testId}-clone-root-change`}
        >
          {t("repoDetail.cloneRootChange")}
        </Button>
      </div>
      {failed && (
        <ErrorBar
          message={t("repoDetail.cloneRootFailed")}
          testId={`${testId}-clone-root-failed`}
        />
      )}
    </li>
  );
}
