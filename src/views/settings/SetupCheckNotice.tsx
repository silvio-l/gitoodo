// The setup check (#942): when a repo is added or its autopilot is switched on, its base branch
// rule is read in the background. What would hold the autopilot back shows here, with the same
// actions as the card in "Fragen an mich" ("Allow the merge account", the forge setting, the
// guide). The switch itself is never held up; the items also stay in the repo's checklist.

import { useEffect, useRef, useState } from "react";
import {
  onRepoSwitchedOn,
  openUrl,
  repoReadiness,
  repoReadinessFix,
  type ReadinessItem,
  type ReadinessItemId,
} from "../../core/api";
import { helpConfig } from "../../core/buildConfig";
import type { AccountConfig } from "../../core/types";
import { t } from "../../i18n";
import { useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { guideUrl } from "../questions/mergeBlockModel";
import { fixLabel, reasonText } from "./Readiness";
import { settingsUrl, type ReadinessRow } from "./readinessModel";
import { setupProblems } from "./setupCheckModel";
import "./SetupCheckNotice.css";

interface Notice {
  readonly account: AccountConfig;
  readonly repo: string;
  readonly rows: readonly ReadinessRow[];
  readonly busy: ReadinessItemId | null;
  readonly failed: ReadinessItemId | null;
  /** A fix made the last item fit. */
  readonly done: boolean;
}

const keyOf = (account: string, repo: string) => `${account}/${repo}`;
const noticeKey = (n: Notice) => keyOf(n.account.id, n.repo);

function open(url: string) {
  void openUrl(url).catch(() => undefined);
}

function problems(account: AccountConfig, repo: string, items: readonly ReadinessItem[]) {
  return setupProblems(items, account.kind, account.base_url, repo);
}

/** The notices of the last switches; mounted once in the app. Nothing while every rule fits. */
export function SetupCheckNotice() {
  const { accounts } = useSync();
  const latest = useRef(accounts);
  useEffect(() => {
    latest.current = accounts;
  });
  const [notices, setNotices] = useState<readonly Notice[]>([]);

  useEffect(
    () =>
      onRepoSwitchedOn((account, repo) => {
        const config = latest.current.find((a) => a.id === account);
        if (config === undefined) return;
        // Unreadable rules or a forge that does not answer show nothing (#942).
        repoReadiness(account, repo).then(
          (items) => {
            const rows = problems(config, repo, items);
            setNotices((list) => {
              const rest = list.filter((n) => noticeKey(n) !== keyOf(account, repo));
              if (rows.length === 0) return rest;
              return [
                ...rest,
                { account: config, repo, rows, busy: null, failed: null, done: false },
              ];
            });
          },
          () => undefined,
        );
      }),
    [],
  );

  const patch = (target: Notice, change: (n: Notice) => Partial<Notice>) => {
    setNotices((list) =>
      list.map((n) => (noticeKey(n) === noticeKey(target) ? { ...n, ...change(n) } : n)),
    );
  };

  const fix = (notice: Notice, id: ReadinessItemId) => {
    patch(notice, () => ({ busy: id, failed: null }));
    repoReadinessFix(notice.account.id, notice.repo, id).then(
      (items) => {
        const rows = problems(notice.account, notice.repo, items);
        patch(notice, () => ({ rows, busy: null, done: rows.length === 0 }));
      },
      () => {
        patch(notice, () => ({ busy: null, failed: id }));
      },
    );
  };

  const dismiss = (notice: Notice) => {
    setNotices((list) => list.filter((n) => noticeKey(n) !== noticeKey(notice)));
  };

  return (
    <div className="setup-check-region" aria-live="polite">
      {notices.map((notice) => {
        const id = `setup-check-${noticeKey(notice)}`.replace(/[^\w-]/g, "-");
        return (
          <section
            key={noticeKey(notice)}
            className="setup-check"
            aria-labelledby={`${id}-title`}
            data-testid="setup-check"
            data-repo={notice.repo}
          >
            <div className="setup-check__head">
              <p className="setup-check__title" id={`${id}-title`}>
                {t("readiness.setupTitle", { repo: notice.repo })}
              </p>
              <button
                type="button"
                className="icon-button"
                aria-label={t("readiness.setupClose")}
                title={t("readiness.setupClose")}
                onClick={() => {
                  dismiss(notice);
                }}
                data-testid="setup-check-close"
              >
                <Icon name="close" />
              </button>
            </div>
            {notice.done && (
              <p className="setup-check__done" role="status" data-testid="setup-check-done">
                {t("readiness.setupDone")}
              </p>
            )}
            {notice.rows.length > 0 && (
              <ul className="setup-check__list">
                {notice.rows.map((row) => (
                  <li
                    key={row.id}
                    className="setup-check__item"
                    data-testid={`setup-check-${row.id}`}
                  >
                    <p>{reasonText(row)}</p>
                    {notice.failed === row.id && (
                      <ErrorBar
                        message={t("mergeBlocks.failed")}
                        testId={`setup-check-error-${row.id}`}
                      />
                    )}
                    <div className="setup-check__actions">
                      {row.action.kind === "fix" && notice.failed !== row.id && (
                        <Button
                          variant="primary"
                          busy={notice.busy !== null}
                          onClick={() => {
                            fix(notice, row.id);
                          }}
                          data-testid={`setup-check-fix-${row.id}`}
                        >
                          {notice.busy === row.id ? t("readiness.fixing") : fixLabel(row.id)}
                        </Button>
                      )}
                      <Button
                        variant="secondary"
                        onClick={() => {
                          open(
                            settingsUrl(
                              notice.account.kind,
                              notice.account.base_url,
                              notice.repo,
                              row.id,
                            ),
                          );
                        }}
                        data-testid={`setup-check-open-${row.id}`}
                      >
                        {t("mergeBlocks.openSetting")}
                      </Button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
            {!notice.done && (
              <div className="setup-check__foot">
                <p className="setup-check__hint">{t("readiness.setupHint")}</p>
                <button
                  type="button"
                  className="readiness-item__link"
                  onClick={() => {
                    open(guideUrl(helpConfig.docsUrl));
                  }}
                  data-testid="setup-check-guide"
                >
                  {t("mergeBlocks.guide")}
                  <Icon name="external" />
                </button>
              </div>
            )}
          </section>
        );
      })}
    </div>
  );
}
