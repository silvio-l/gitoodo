// Full user control (#568, #933): the merge gates per pull request (the "Held merges" quick filter
// of Issues) and the log of every forge write (on the status page); the cleanup's leftovers moved
// to Settings › Storage.
// The pause switch is the header's "Stop all" and the sidebar's per repo switch. The switches live
// in the core; the tray changes them too, so the views follow `control-changed` instead of keeping
// their own copy.

import { useCallback, useEffect, useId, useRef, useState } from "react";
import { activityForgeWrites, controlSetMergeGate, openUrl } from "../../core/api";
import { publish, useControlState } from "../../state/halt";
import { hostsList } from "../../core/hostsApi";
import type {
  ControlState,
  DesktopWait,
  ForgeWrite,
  HostWait,
  MergeGate,
  RepoModel,
} from "../../core/types";
import { formatDateTime, t } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { Chip } from "../../ui/Chip";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { Input } from "../../ui/Input";
import { ShowMore } from "../../ui/ShowMore";
import { firstFew } from "../../ui/showMoreModel";
import { errorText } from "../detail/errors";
import { idPart } from "./boardModel";
import {
  desktopWaitMessage,
  desktopWaitNote,
  filterWrites,
  gatedPulls,
  hostKnown,
  hostWaitTarget,
  waitNeedsUser,
  waitMessage,
  itemUrl,
  parsePullNumber,
  writeRepos,
} from "./control";
import "./ControlPanel.css";

/** Held or vetoed pull requests shown before "Show all N". */
const FIRST_GATED = 5;
/** Newest forge writes shown before "Show all N"; the log reads up to 200. */
const FIRST_WRITES = 10;

/** The control switches of the core, live; `null` until the first answer. */
export interface Control {
  readonly state: ControlState | null;
  readonly error: string | null;
  readonly setGate: (account: string, repo: string, number: number, gate: MergeGate) => void;
}

export function useControl(): Control {
  // One shared copy for every view (src/state/halt.ts): the header's stop is the only switch (#933).
  const state = useControlState();
  const [error, setError] = useState<string | null>(null);
  const setGate = useCallback((account: string, repo: string, number: number, gate: MergeGate) => {
    setError(null);
    controlSetMergeGate(account, repo, number, gate).then(publish, (e: unknown) => {
      setError(t("control.gateFailed", { message: errorText(e) }));
    });
  }, []);
  return { state, error, setGate };
}

/** Machine names known on this device, read once per board and shared by every row. */
let hostNames: Promise<readonly string[] | null> | null = null;

function useHostNames(): readonly string[] | null {
  const [names, setNames] = useState<readonly string[] | null>(null);
  useEffect(() => {
    let live = true;
    // Every name a machine here answers to: the satellites and this machine's name and aliases.
    hostNames ??= hostsList().then(
      (reply) => [
        ...(reply.supported ? reply.hosts.map((h) => h.name) : []),
        reply.local.name,
        ...reply.local.aliases,
      ],
      () => null,
    );
    void hostNames.then((next) => {
      if (live) setNames(next);
    });
    return () => {
      live = false;
    };
  }, []);
  return names;
}

/** Forgets the host list, so the next board reads it again (after a host was set up). */
function forgetHostNames(): void {
  hostNames = null;
}

/**
 * Why a ready issue does not start: the host it waits for, the concrete reason the dispatcher
 * gave (#750), and the way to Settings → Hosts, so it never waits silently (#735).
 */
/** The running worker waits for its test desktop (#986); calm, it goes on by itself. */
export function DesktopWaitReason({
  wait,
  testId,
}: {
  readonly wait: DesktopWait;
  readonly testId: string;
}) {
  const message = desktopWaitMessage(wait);
  const note = desktopWaitNote(wait);
  return (
    <span
      className="board-item__reason"
      title={
        wait.holder === undefined
          ? undefined
          : t("control.waitDesktopHolder", { holder: wait.holder })
      }
      data-testid={testId}
      data-reason={wait.reason}
    >
      {t(`control.${message.key}`, message.values)}
      {note !== null && ` ${t(`control.${note}`)}`}
    </span>
  );
}

export function HostWaitReason({
  wait,
  testId,
}: {
  readonly wait: Pick<HostWait, "host" | "os" | "reason" | "limit" | "release">;
  readonly testId: string;
}) {
  const known = hostKnown(wait, useHostNames());
  const { openHosts, openStorage } = useRouter();
  // A full build budget is settled on the Storage page, not among the machines (#1804).
  const storage = wait.reason === "build_budget";
  const target = hostWaitTarget(wait);
  const message = waitMessage(wait);
  // Without a reason (older dispatcher), the host list tells missing from merely busy.
  const yours = waitNeedsUser(wait.reason) ?? known === false;
  return (
    <span
      className={yours ? "board-item__reason board-item__reason--you" : "board-item__reason"}
      data-testid={testId}
      data-reason={wait.reason}
    >
      {message !== null
        ? t(`control.${message.key}`, message.values)
        : known === false
          ? t("control.reasonHostMissing", { target })
          : t("control.reasonHostWait", { target })}
      {/* The fair share across repositories (#959) is no host matter: nothing to set up. */}
      {wait.reason !== "repo_share" && (
        <>
          {" "}
          <button
            type="button"
            className="board-item__reason-link"
            data-testid={`${testId}-hosts`}
            onClick={(event) => {
              event.stopPropagation();
              if (storage) {
                // At the bar, which shows the build beside the space kept free (#1809).
                openStorage("disk");
                return;
              }
              forgetHostNames();
              openHosts();
            }}
          >
            {t(storage ? "storage.diskOpen" : "health.actionHosts")}
          </button>
        </>
      )}
    </span>
  );
}

/** Where the merge form starts: a repository picked from an in-review row. */
export interface MergePrefill {
  readonly account: string;
  readonly repo: string;
  /** Changes on every pick, so picking the same repo again still focuses the field. */
  readonly nonce: number;
}

/** Held and vetoed pull requests with Release, and a form to hold or veto one more. */
export function MergeControl({
  control,
  repos,
  prefill,
}: {
  readonly control: Control;
  readonly repos: readonly RepoModel[];
  readonly prefill: MergePrefill | null;
}) {
  const ids = useId();
  const [repoKey, setRepoKey] = useState("");
  const [pull, setPull] = useState("");
  const [invalid, setInvalid] = useState(false);
  const pullRef = useRef<HTMLInputElement>(null);
  const gated = control.state === null ? [] : gatedPulls(control.state, repos);
  const [allGated, setAllGated] = useState(false);
  const gatedShown = firstFew(gated, FIRST_GATED, allGated);
  const chosen =
    repos.find((r) => `${r.account_id}/${r.full_name}` === repoKey) ?? repos[0] ?? null;

  // A pick from an in-review row takes over the repository once (adjusting state while rendering).
  const [seen, setSeen] = useState<number | null>(null);
  if (prefill !== null && prefill.nonce !== seen) {
    setSeen(prefill.nonce);
    setRepoKey(`${prefill.account}/${prefill.repo}`);
    setInvalid(false);
  }
  useEffect(() => {
    if (prefill === null) return;
    pullRef.current?.scrollIntoView({ block: "center", behavior: "smooth" });
    pullRef.current?.focus({ preventScroll: true });
  }, [prefill]);

  const apply = (gate: "held" | "vetoed") => {
    const number = parsePullNumber(pull);
    if (chosen === null || number === null) {
      setInvalid(true);
      pullRef.current?.focus();
      return;
    }
    setInvalid(false);
    control.setGate(chosen.account_id, chosen.full_name, number, gate);
    setPull("");
  };

  return (
    <div className="control-merge">
      {gated.length === 0 ? (
        <EmptyState>{t("control.mergeNone")}</EmptyState>
      ) : (
        <ul
          className="control-merge__list"
          id={`${ids}-gated`}
          data-testid="dashboard-orchestrator-control-merge-list"
        >
          {gatedShown.shown.map((g) => {
            const target = `${idPart(g.repo)}-${String(g.number)}`;
            return (
              <li key={g.key} className="control-merge__item">
                <Chip tone={g.gate === "vetoed" ? "error" : "waiting"}>
                  {g.gate === "vetoed" ? t("control.gateVetoed") : t("control.gateHeld")}
                </Chip>
                <span className="control-merge__name">
                  {g.repo} <span className="control-merge__number">#{g.number}</span>
                </span>
                <Button
                  variant="secondary"
                  className="control-merge__release"
                  title={t("control.releaseHint", { repo: g.repo, number: String(g.number) })}
                  aria-label={t("control.releaseHint", { repo: g.repo, number: String(g.number) })}
                  data-testid={`dashboard-orchestrator-control-release-${target}`}
                  onClick={() => {
                    control.setGate(g.account, g.repo, g.number, "open");
                  }}
                >
                  {t("control.release")}
                </Button>
              </li>
            );
          })}
        </ul>
      )}
      {gatedShown.long && (
        <ShowMore
          total={gated.length}
          expanded={allGated}
          controls={`${ids}-gated`}
          onToggle={() => {
            setAllGated((v) => !v);
          }}
          testId="dashboard-orchestrator-control-merge-more"
        />
      )}
      {repos.length > 0 && (
        <form
          className="control-merge__form"
          data-testid="dashboard-orchestrator-control-merge-form"
          onSubmit={(event) => {
            event.preventDefault();
            apply("held");
          }}
        >
          <label className="control-field">
            <span className="control-field__label">{t("control.repoLabel")}</span>
            <select
              className="input"
              value={chosen === null ? "" : `${chosen.account_id}/${chosen.full_name}`}
              data-testid="dashboard-orchestrator-control-merge-repo"
              onChange={(event) => {
                setRepoKey(event.target.value);
              }}
            >
              {repos.map((r) => (
                <option
                  key={`${r.account_id}/${r.full_name}`}
                  value={`${r.account_id}/${r.full_name}`}
                >
                  {r.full_name}
                </option>
              ))}
            </select>
          </label>
          <label className="control-field control-field--pull">
            <span className="control-field__label">{t("control.pullLabel")}</span>
            <Input
              ref={pullRef}
              inputMode="numeric"
              autoComplete="off"
              placeholder="#12"
              value={pull}
              aria-invalid={invalid}
              aria-describedby={invalid ? `${ids}-invalid` : undefined}
              data-testid="dashboard-orchestrator-control-merge-pull"
              onChange={(event) => {
                setPull(event.target.value);
              }}
            />
          </label>
          <div className="control-merge__actions">
            <Button
              variant="secondary"
              type="submit"
              title={t("control.holdHint")}
              data-testid="dashboard-orchestrator-control-merge-hold"
            >
              {t("control.hold")}
            </Button>
            <Button
              variant="secondary"
              className="control-merge__veto"
              title={t("control.vetoHint")}
              data-testid="dashboard-orchestrator-control-merge-veto"
              onClick={() => {
                apply("vetoed");
              }}
            >
              {t("control.veto")}
            </Button>
          </div>
          {invalid && (
            <p
              className="control-field__error"
              id={`${ids}-invalid`}
              role="alert"
              data-testid="dashboard-orchestrator-control-merge-pull-invalid"
            >
              {t("control.pullInvalid")}
            </p>
          )}
        </form>
      )}
    </div>
  );
}

type LogState =
  | { readonly kind: "loading" }
  | { readonly kind: "error"; readonly message: string }
  | { readonly kind: "ready"; readonly records: readonly ForgeWrite[] };

/** Every forge write with time, repo, item, action, reason and outcome; filterable by repo. */
export function ActivityLog({ repos }: { readonly repos: readonly RepoModel[] }) {
  const [log, setLog] = useState<LogState>({ kind: "loading" });
  const [repo, setRepo] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  const listId = useId();
  const fetchLog = useCallback(() => {
    let live = true;
    activityForgeWrites(200).then(
      (records) => {
        if (live) setLog({ kind: "ready", records });
      },
      (e: unknown) => {
        if (live) setLog({ kind: "error", message: errorText(e) });
      },
    );
    return () => {
      live = false;
    };
  }, []);
  useEffect(fetchLog, [fetchLog]);
  const load = () => {
    setLog({ kind: "loading" });
    fetchLog();
  };

  const records = log.kind === "ready" ? log.records : [];
  const names = writeRepos(records);
  const shown = filterWrites(records, repo !== null && names.includes(repo) ? repo : null);
  const options: readonly (string | null)[] = [null, ...names];
  const few = firstFew(shown, FIRST_WRITES, all);

  return (
    <div className="control-activity">
      <div className="control-activity__bar">
        {names.length > 1 && (
          <fieldset className="board-filter control-activity__filter">
            <legend className="board-filter__legend">{t("control.activityFilter")}</legend>
            <div className="board-filter__chips">
              {options.map((name) => (
                <button
                  key={name ?? ""}
                  type="button"
                  className="board-filter__chip"
                  aria-pressed={(repo ?? null) === name}
                  data-testid={`dashboard-orchestrator-control-activity-repo-${name === null ? "all" : idPart(name)}`}
                  onClick={() => {
                    setRepo(name);
                  }}
                >
                  {name ?? t("control.activityAll")}
                </button>
              ))}
            </div>
          </fieldset>
        )}
        <Button
          variant="secondary"
          className="control-activity__refresh"
          data-testid="dashboard-orchestrator-control-activity-refresh"
          onClick={load}
        >
          {t("control.activityRefresh")}
        </Button>
      </div>
      {log.kind === "loading" && (
        <p
          className="orch-status"
          role="status"
          data-testid="dashboard-orchestrator-control-activity-loading"
        >
          {t("control.activityLoading")}
        </p>
      )}
      {log.kind === "error" && (
        <ErrorBar
          testId="dashboard-orchestrator-control-activity-error"
          message={t("control.activityFailed", { message: log.message })}
          actionLabel={t("control.activityRefresh")}
          onAction={load}
        />
      )}
      {log.kind === "ready" && shown.length === 0 && (
        <EmptyState>{t("control.activityEmpty")}</EmptyState>
      )}
      {shown.length > 0 && (
        <ol
          className="control-activity__list"
          id={listId}
          data-testid="dashboard-orchestrator-control-activity-list"
        >
          {few.shown.map((w, index) => {
            const url = itemUrl(repos, w.repo, w.item);
            const item = w.item === null || w.item === undefined ? null : `#${String(w.item)}`;
            return (
              <li
                key={`${w.at}-${String(index)}`}
                className={w.ok ? "control-write" : "control-write control-write--failed"}
                data-testid={`dashboard-orchestrator-control-activity-row-${String(index)}`}
              >
                <time className="control-write__time" dateTime={w.at}>
                  {formatDateTime(Date.parse(w.at))}
                </time>
                <span className="control-write__where">
                  <span className="control-write__repo">{w.repo}</span>
                  {item !== null &&
                    (url === null ? (
                      <span className="control-write__item">{item}</span>
                    ) : (
                      <button
                        type="button"
                        className="board-link control-write__item"
                        data-testid={`dashboard-orchestrator-control-activity-link-${String(index)}`}
                        onClick={() => {
                          void openUrl(url);
                        }}
                      >
                        {item}
                      </button>
                    ))}
                </span>
                <span className="control-write__what">
                  <code className="control-write__action">{w.action}</code>
                  {w.detail !== null && w.detail !== undefined && w.detail !== "" && (
                    <span className="control-write__detail">{w.detail}</span>
                  )}
                </span>
                <span className="control-write__reason">{w.reason}</span>
                <Chip tone={w.ok ? "outline" : "error"} className="control-write__ok">
                  {w.ok ? t("control.writeOk") : t("control.writeFailed")}
                </Chip>
              </li>
            );
          })}
        </ol>
      )}
      {few.long && (
        <ShowMore
          total={shown.length}
          expanded={all}
          controls={listId}
          onToggle={() => {
            setAll((v) => !v);
          }}
          testId="dashboard-orchestrator-control-activity-more"
        />
      )}
    </div>
  );
}
