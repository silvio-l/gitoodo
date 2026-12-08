// Token rights per mode (#567): the one permissions block the token wizard shows for a chosen mode
// (#732), and the check of one repo that names a missing right with a guided fix before a step fails.

import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { openUrl, repoRightsCheck, tokenRightsRequired } from "../../core/api";
import type { AccountConfig, ForgeKind, RightNeed, RightsCheck } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { onTokenReplaced, openReplaceToken } from "../../state/replaceToken";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { RIGHT_KEYS, rightsFix, rightsModeOf, scopeTerm, type WizardMode } from "./rights";
import { scopeId } from "./model";
import { blockGaps, onlyGaps, ROLE_REASON, ROLE_TERM, rowKey, tokenBlock } from "./tokenBlock";
import { tokenPageUrl } from "./wizard";

const FORGE_NAME: Record<ForgeKind, MessageKey> = {
  gitea: "settings.forgeGitea",
  github: "settings.forgeGithub",
  gitlab: "settings.forgeGitlab",
};

type NeedsLoad =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly needs: readonly RightNeed[] };

/** The rights `mode` needs on `kind`, from the core; plain answering needs none (#567). */
export function useRightNeeds(kind: ForgeKind, mode: WizardMode): NeedsLoad {
  const rightsMode = rightsModeOf(mode);
  // Keyed by forge and mode, so a new choice reads as loading without a reset in the effect.
  const key = `${kind}/${rightsMode ?? "none"}`;
  const [loaded, setLoaded] = useState<{ readonly key: string; readonly load: NeedsLoad } | null>(
    null,
  );
  useEffect(() => {
    if (rightsMode === null) return;
    let live = true;
    const key = `${kind}/${rightsMode}`;
    tokenRightsRequired(kind, rightsMode).then(
      (needs) => {
        if (live) setLoaded({ key, load: { state: "ready", needs } });
      },
      () => {
        if (live) setLoaded({ key, load: { state: "failed" } });
      },
    );
    return () => {
      live = false;
    };
  }, [kind, rightsMode]);
  if (rightsMode === null) return { state: "ready", needs: [] };
  return loaded !== null && loaded.key === key ? loaded.load : { state: "loading" };
}

function Reasons({ reasons }: { readonly reasons: readonly MessageKey[] }) {
  return <span className="rights-item__why">{reasons.map((r) => t(r)).join(" · ")}</span>;
}

/**
 * Token wizard (#732): every permission the token needs for the chosen mode on `kind`, as one
 * list per kind of token, plus the repository role. Rows the forge reported missing are marked;
 * `onlyMissing` shows just those (the page after a failed check).
 */
export function RightsBlock({
  kind,
  load,
  title,
  missing = [],
  onlyMissing = false,
  testId,
}: {
  readonly kind: ForgeKind;
  readonly load: NeedsLoad;
  /** Text above the list; it names the block for screen readers. */
  readonly title: string;
  /** Scopes the forge reported missing (renewal, failed check). */
  readonly missing?: readonly string[];
  readonly onlyMissing?: boolean;
  readonly testId: string;
}) {
  const titleId = `${testId}-title`;
  const full = load.state === "ready" ? tokenBlock(kind, load.needs) : null;
  const gaps = full === null ? null : blockGaps(full, missing);
  const block = full !== null && gaps !== null && onlyMissing ? onlyGaps(full, gaps) : full;
  return (
    <section
      className="rights rights-block"
      aria-labelledby={titleId}
      aria-busy={load.state === "loading"}
      data-testid={testId}
    >
      <p className="wizard-text rights-block__title" id={titleId}>
        {title}
      </p>
      {load.state === "loading" && (
        <p className="wizard-hint" role="status" data-testid={`${testId}-loading`}>
          {t("rights.listLoading")}
        </p>
      )}
      {load.state === "failed" && (
        <ErrorBar message={t("rights.listFailed")} testId={`${testId}-error`} />
      )}
      {block !== null &&
        gaps !== null &&
        block.sets.map((set, i) => (
          <div className="rights-block__set" key={set.id} data-testid={`${testId}-${set.id}`}>
            {i > 0 && (
              <p className="rights-block__or" aria-hidden="true">
                {t("rights.or")}
              </p>
            )}
            {set.title !== undefined && <p className="wizard-permissions__title">{t(set.title)}</p>}
            {set.hint !== undefined && !onlyMissing && <p className="wizard-hint">{t(set.hint)}</p>}
            <ul className="rights__list">
              {set.rows.map((row) => {
                const lacking = gaps.rows.has(rowKey(set.id, row));
                return (
                  <li
                    key={row.id}
                    className={lacking ? "rights-item rights-item--missing" : "rights-item"}
                    data-missing={lacking || undefined}
                    data-testid={`${testId}-${scopeId(rowKey(set.id, row))}`}
                  >
                    <span className="rights-item__head">
                      <code className="rights-item__scope">{row.term}</code>
                      {lacking && (
                        <span className="rights-item__flag">{t("rights.rowMissing")}</span>
                      )}
                    </span>
                    <Reasons reasons={row.reasons} />
                  </li>
                );
              })}
              {!onlyMissing && (
                <li
                  className="rights-item rights-item--rest"
                  data-testid={`${testId}-${set.id}-rest`}
                >
                  {set.rest === "noAccess" ? (
                    <span className="rights-item__head">
                      <span>{t("rights.restLabel")}</span>
                      <code className="rights-item__scope">No access</code>
                    </span>
                  ) : (
                    <span>{t("rights.restUnticked")}</span>
                  )}
                </li>
              )}
            </ul>
          </div>
        ))}
      {gaps !== null && gaps.unmatched.length > 0 && (
        <ul className="rights__list" data-testid={`${testId}-unmatched`}>
          {gaps.unmatched.map((scope) => (
            <li key={scope} className="rights-item rights-item--missing" data-missing>
              <span className="rights-item__head">
                <code className="rights-item__scope">{scope}</code>
                <span className="rights-item__flag">{t("rights.rowMissing")}</span>
              </span>
            </li>
          ))}
        </ul>
      )}
      {block !== null && !onlyMissing && (
        <ul className="rights__list" data-testid={`${testId}-role`}>
          <li className="rights-item" data-role={block.role}>
            <span className="rights-item__head">
              <span>{t("rights.roleLabel")}</span>
              <code className="rights-item__scope">{ROLE_TERM[kind][block.role]}</code>
            </span>
            <span className="rights-item__why">
              {t(ROLE_REASON[block.role])} {t("rights.roleNote")}
            </span>
          </li>
        </ul>
      )}
    </section>
  );
}

type CheckLoad =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly check: RightsCheck };

/** What a caller learns from the check: still running, complete, missing rights, or unknown. */
export type RightsState = "loading" | "complete" | "missing" | "failed";

/**
 * Checks the orchestrator rights of `account` on `repo` and names what is missing with the fix:
 * the scopes to tick in a new token, the role to ask for, then "check again". A failed check does
 * not block; it only says so.
 */
export function RightsCheckPanel({
  account,
  repo,
  onState,
  testId,
}: {
  readonly account: AccountConfig;
  readonly repo: string;
  /** Reports each new state, so a step can wait for missing rights before it runs. */
  readonly onState?: ((state: RightsState) => void) | undefined;
  readonly testId: string;
}) {
  const [load, setLoad] = useState<CheckLoad>({ state: "loading" });
  const [openFailed, setOpenFailed] = useState(false);
  const generation = useRef(0);
  const request = useCallback(
    (ticket: number) => {
      repoRightsCheck(account.id, repo, "orchestrator").then(
        (check) => {
          if (ticket !== generation.current) return;
          setLoad({ state: "ready", check });
        },
        () => {
          if (ticket !== generation.current) return;
          setLoad({ state: "failed" });
        },
      );
    },
    [account.id, repo],
  );

  const recheck = () => {
    setLoad({ state: "loading" });
    request(++generation.current);
  };

  useEffect(() => {
    const gen = generation;
    request(++gen.current);
    return () => {
      gen.current++;
    };
  }, [request]);

  // A replaced token is judged at once, without "check again".
  const onReplaced = useEffectEvent((replaced: string) => {
    if (replaced === account.id) recheck();
  });
  useEffect(() => onTokenReplaced(onReplaced), []);

  // The parent learns each state, so a step can hold back until the rights are known.
  const state: RightsState =
    load.state === "ready"
      ? load.check.missing.length === 0
        ? "complete"
        : "missing"
      : load.state;
  const report = useEffectEvent((next: RightsState) => {
    onState?.(next);
  });
  useEffect(() => {
    report(state);
  }, [state]);

  const id = `${testId}-rights`;
  const titleId = `${id}-title`;
  const missing = load.state === "ready" ? load.check.missing : [];
  const fix = rightsFix(missing);
  const recheckButton = (
    <Button
      variant="secondary"
      className="rights-check__recheck"
      onClick={recheck}
      busy={load.state === "loading"}
      data-testid={`${id}-recheck`}
    >
      <Icon name="sync" />
      {t("rights.recheck")}
    </Button>
  );

  return (
    <section
      className="rights-check"
      data-state={state}
      aria-labelledby={titleId}
      aria-busy={load.state === "loading"}
      data-testid={id}
    >
      <p className="rights-check__title" id={titleId}>
        {t("rights.checkTitle")}
      </p>
      {load.state === "loading" && (
        <p className="rights-check__text" role="status" data-testid={`${id}-loading`}>
          {t("rights.checking", { repo })}
        </p>
      )}
      {load.state === "failed" && (
        <>
          <p className="rights-check__text" role="status" data-testid={`${id}-failed`}>
            {t("rights.failed")}
          </p>
          {recheckButton}
        </>
      )}
      {load.state === "ready" && missing.length === 0 && (
        <p
          className="rights-check__text rights-check__text--complete"
          role="status"
          data-testid={`${id}-complete`}
        >
          <Icon name="check" />
          {t("rights.complete", { repo })}
        </p>
      )}
      {load.state === "ready" && missing.length > 0 && (
        <>
          <p className="rights-check__text" role="status" data-testid={`${id}-missing-text`}>
            {t("rights.missingText", { repo })}
          </p>
          <ul className="rights__list" data-testid={`${id}-missing`}>
            {missing.map((need) => (
              <li
                key={need.right}
                className="rights-item rights-item--missing"
                data-testid={`${id}-missing-${need.right}`}
              >
                <span className="rights-item__text">{t(RIGHT_KEYS[need.right])}</span>
              </li>
            ))}
          </ul>
          <div className="rights-fix" data-testid={`${id}-fix`}>
            <p className="wizard-permissions__title">{t("rights.fixTitle")}</p>
            <ol className="rights-fix__steps">
              {fix.scopes.length > 0 && (
                <li>
                  {t("rights.fixScopes", { forge: t(FORGE_NAME[account.kind]) })}
                  <span className="rights-fix__scopes">
                    {fix.scopes.map((scope) => (
                      <code key={scope} className="rights-item__scope">
                        {scopeTerm(account.kind, scope)}
                      </code>
                    ))}
                  </span>
                </li>
              )}
              {fix.role !== null && (
                <li>
                  {t("rights.fixRole", {
                    login: account.login,
                    repo,
                    role: t(fix.role === "admin" ? "rights.roleNameAdmin" : "rights.roleNameWrite"),
                  })}
                </li>
              )}
              <li>{t("rights.fixAgain")}</li>
            </ol>
            <div className="rights-fix__actions">
              <Button
                variant="secondary"
                onClick={() => {
                  setOpenFailed(false);
                  openUrl(tokenPageUrl(account.kind, account.base_url)).catch(() => {
                    setOpenFailed(true);
                  });
                }}
                data-testid={`${id}-open-token-page`}
              >
                {t("rights.openTokenPage")}
                <Icon name="external" />
              </Button>
              <Button
                variant="secondary"
                onClick={() => {
                  openReplaceToken({ account, mode: "orchestrator" });
                }}
                data-testid={`${id}-renew`}
              >
                {t("rights.renew")}
              </Button>
              {recheckButton}
            </div>
            {openFailed && (
              <ErrorBar message={t("readiness.openFailed")} testId={`${id}-open-error`} />
            )}
          </div>
        </>
      )}
    </section>
  );
}
