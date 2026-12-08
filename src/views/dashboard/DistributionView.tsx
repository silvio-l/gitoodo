// Distribution subpage of "All repos" (#2364): lists every repository with autopilot switched on,
// with a three-step precedence toggle (High / Normal / Low) and an immediate live share preview
// calculated from active weights and available total slots. Changes save immediately without a
// Save button.

import { useMemo, useState } from "react";
import { repoKey } from "../../core/repoGroups";
import type { RepoWeight } from "../../core/api";
import { t, tp, useLanguage, type MessageKey } from "../../i18n";
import { useControlState } from "../../state/halt";
import { WEIGHT_LEVELS, applyWeightUpdates, changeRepoWeight } from "../../state/repoWeight";
import { EmptyState } from "../../ui/EmptyState";
import { Icon, type IconName } from "../../ui/Icon";
import { RepoName } from "../../ui/RepoName";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import { inSidebarOrder } from "../sidebar/sidebarOrder";
import { useWorkspace } from "../sidebar/workspace";
import { idPart } from "./boardModel";
import { availableSlots, buildDistribution } from "./distribution";
import "./DistributionView.css";

const WEIGHT_LABEL: Readonly<Record<RepoWeight, MessageKey>> = {
  high: "weight.high",
  normal: "weight.normal",
  low: "weight.low",
};

const WEIGHT_ICON: Readonly<Partial<Record<RepoWeight, IconName>>> = {
  high: "arrowUp",
  low: "arrowDown",
};

function duplicates(values: Iterable<string>): Set<string> {
  const seen = new Set<string>();
  const repeated = new Set<string>();
  for (const value of values) {
    if (seen.has(value)) repeated.add(value);
    seen.add(value);
  }
  return repeated;
}

export function DistributionView() {
  useLanguage();
  const workspace = useWorkspace();
  const { reply } = useDispatcherStatus();
  const control = useControlState();
  // Show the chosen level immediately while its write is in flight.
  const [pending, setPending] = useState<ReadonlyMap<string, RepoWeight>>(() => new Map());
  const [status, setStatus] = useState("");
  const [error, setError] = useState<string | null>(null);

  const effectiveWeights = useMemo(
    () => applyWeightUpdates(workspace.weights, pending),
    [workspace.weights, pending],
  );

  const orderedRepos = useMemo(
    () =>
      inSidebarOrder(
        workspace.repos,
        (r) => ({ key: r.key, accountId: r.account, fullName: r.fullName }),
        {
          groups: workspace.model,
          repos: workspace.repos,
          favorites: workspace.prefs.favorites,
        },
      ),
    [workspace.repos, workspace.model, workspace.prefs.favorites],
  );

  const capacity = useMemo(() => availableSlots(reply, control), [reply, control]);
  const working = useMemo(() => {
    const keys = new Set<string>();
    for (const repo of workspace.readModel) {
      if (repo.issues.some((issue) => issue.readiness === "ready" && !issue.outside_focus)) {
        keys.add(repoKey(repo.account_id, repo.full_name));
      }
    }
    for (const worker of workspace.workers.seen.values()) keys.add(worker.repo);
    return keys;
  }, [workspace.readModel, workspace.workers.seen]);
  const rows = useMemo(
    () => buildDistribution(orderedRepos, effectiveWeights, capacity.slots, working),
    [orderedRepos, effectiveWeights, capacity.slots, working],
  );

  const duplicateNames = useMemo(() => duplicates(rows.map((r) => r.fullName)), [rows]);
  const duplicateLabels = useMemo(
    () => duplicates(workspace.accountLabels.values()),
    [workspace.accountLabels],
  );

  const selectWeight = (key: string, account: string, fullName: string, level: RepoWeight) => {
    setError(null);
    setPending((current) => new Map(current).set(key, level));
    changeRepoWeight(account, fullName, level).then(
      () => {
        setPending((current) => {
          if (current.get(key) !== level) return current;
          const next = new Map(current);
          next.delete(key);
          return next;
        });
        setStatus(t("weight.announcedRepo", { name: fullName, level: t(WEIGHT_LABEL[level]) }));
      },
      () => {
        setPending((current) => {
          if (current.get(key) !== level) return current;
          const next = new Map(current);
          next.delete(key);
          return next;
        });
        const msg = t("weight.saveFailed", { name: fullName });
        setError(msg);
        setStatus(msg);
      },
    );
  };

  return (
    <div className="dist-view" data-testid="dashboard-orchestrator-distribution">
      <div className="dist-summary" data-testid="distribution-summary">
        <p className="dist-summary__counts">
          {tp("weight.activeRepos", rows.length)}
          <span aria-hidden="true"> · </span>
          {tp("weight.availableSlots", capacity.slots)}
        </p>
        <p className="dist-summary__legend">{t("weight.legend")}</p>
        {capacity.fromConfig && (
          <p className="dist-summary__note" data-testid="distribution-fallback-note">
            {t("weight.fallbackNote")}
          </p>
        )}
      </div>

      {error !== null && (
        <p className="dist-error" role="alert" data-testid="distribution-error">
          {error}
        </p>
      )}

      {rows.length === 0 ? (
        <div className="dist-empty" data-testid="distribution-empty">
          <EmptyState>{t("weight.empty")}</EmptyState>
        </div>
      ) : (
        <ul
          className="dist-list"
          aria-label={t("weight.listLabel")}
          data-testid="distribution-list"
        >
          {rows.map((row) => {
            const label = workspace.accountLabels.get(row.account) ?? row.account;
            const account = duplicateLabels.has(label) ? `${label} · ${row.account}` : label;
            const hint = duplicateNames.has(row.fullName) ? account : undefined;
            const displayName = hint === undefined ? row.fullName : `${row.fullName} (${hint})`;
            const id = idPart(hint === undefined ? row.fullName : row.key);
            const shareText =
              capacity.slots > 0
                ? tp("weight.sharePreview", capacity.slots, {
                    share: row.share,
                    total: capacity.slots,
                  })
                : t("weight.noSlots");
            return (
              <li
                key={row.key}
                className="dist-row"
                data-weight={row.weight}
                data-testid={`distribution-row-${id}`}
              >
                <div className="dist-row__info">
                  <RepoName className="dist-row__name" name={row.fullName} />
                  {hint !== undefined && <span className="dist-row__account">{hint}</span>}
                  <div className="dist-row__preview">
                    <span className="dist-row__share" data-testid={`distribution-share-${id}`}>
                      {shareText}
                    </span>
                    {capacity.slots > 0 && (
                      <span className="dist-row__bar" aria-hidden="true">
                        <span
                          className={`dist-row__bar-fill dist-row__bar-fill--${row.weight}`}
                          style={{ width: `${String(Math.round(row.ratio * 100))}%` }}
                        />
                      </span>
                    )}
                  </div>
                </div>
                <div
                  className="dist-switch"
                  role="group"
                  aria-label={t("weight.switchLabel", { repo: displayName })}
                  data-testid={`distribution-switch-${id}`}
                >
                  {WEIGHT_LEVELS.map((level) => {
                    const active = row.weight === level;
                    const icon = WEIGHT_ICON[level];
                    return (
                      <button
                        key={level}
                        type="button"
                        className="dist-switch__option"
                        disabled={pending.has(row.key)}
                        aria-pressed={active}
                        data-level={level}
                        data-testid={`distribution-level-${id}-${level}`}
                        onClick={() => {
                          if (!active) selectWeight(row.key, row.account, row.fullName, level);
                        }}
                      >
                        {icon !== undefined && (
                          <span className="dist-switch__icon" aria-hidden="true">
                            <Icon name={icon} />
                          </span>
                        )}
                        <span>{t(WEIGHT_LABEL[level])}</span>
                      </button>
                    );
                  })}
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <p
        className="visually-hidden"
        role="status"
        aria-live="polite"
        data-testid="distribution-status"
      >
        {status}
      </p>
    </div>
  );
}
