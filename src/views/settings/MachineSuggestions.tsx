// Machine suggestions for the "Add remote machine" assistant (#440): what `~/.ssh/config` and
// `known_hosts` know right away, plus SSH machines on the local network on request. The search
// itself runs in Rust (`crates/core/src/discovery`); this module shows it and fills the fields.

import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import {
  discoveryCancel,
  discoveryKnown,
  discoverySearch,
  type DiscoverySource,
  type HostEntry,
  type SearchProgress,
  type Suggestion,
} from "../../core/hostsApi";
import { t, type MessageKey } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { ProblemNote, type Problem } from "./HostParts";
import { failureOf } from "./hosts";
import { Chip } from "../../ui/Chip";
import { Button } from "../../ui/Button";

type Phase = "idle" | "running" | "done" | "cancelled";

export interface Discovery {
  /** `null` while the SSH files are read. */
  readonly list: readonly Suggestion[] | null;
  readonly problem: Problem | null;
  readonly phase: Phase;
  readonly progress: SearchProgress;
  /** Machines the last network search found. */
  readonly found: number;
  readonly search: () => void;
  readonly cancel: () => void;
}

/**
 * State of the suggestions; lives in the assistant so a search keeps running and its result
 * stays while the user moves between steps. Leaving the assistant stops a running search.
 */
export function useDiscovery(): Discovery {
  const [list, setList] = useState<readonly Suggestion[] | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [phase, setPhase] = useState<Phase>("idle");
  const [progress, setProgress] = useState<SearchProgress>({ done: 0, total: 0 });
  const [found, setFound] = useState(0);
  const running = useRef(false);
  const cancelled = useRef(false);

  useEffect(() => {
    let live = true;
    discoveryKnown().then(
      (known) => {
        if (live) setList(known);
      },
      (err: unknown) => {
        if (!live) return;
        setList([]);
        setProblem(failureOf(err));
      },
    );
    return () => {
      live = false;
      if (running.current) void discoveryCancel().catch(() => undefined);
    };
  }, []);

  const search = useCallback(() => {
    if (running.current) return;
    running.current = true;
    cancelled.current = false;
    setProblem(null);
    setProgress({ done: 0, total: 0 });
    setPhase("running");
    discoverySearch(setProgress).then(
      (all) => {
        running.current = false;
        setList(all);
        setFound(all.filter((s) => s.sources.includes("network")).length);
        setPhase(cancelled.current ? "cancelled" : "done");
      },
      (err: unknown) => {
        running.current = false;
        setProblem(failureOf(err));
        setPhase("idle");
      },
    );
  }, []);

  const cancel = useCallback(() => {
    if (!running.current) return;
    cancelled.current = true;
    void discoveryCancel().catch(() => undefined);
  }, []);

  return { list, problem, phase, progress, found, search, cancel };
}

/** The host part of a saved `user@host` target, lowercased for comparison. */
function hostOf(entry: HostEntry): string {
  const at = entry.ssh.lastIndexOf("@");
  return (at < 0 ? entry.ssh : entry.ssh.slice(at + 1)).toLowerCase();
}

/** A stable id part for one suggestion: host and port with anything unusual folded to `-`. */
function idOf(s: Suggestion): string {
  return `${s.host.toLowerCase().replace(/[^a-z0-9.-]/g, "-")}-${String(s.port)}`;
}

/** `user@address:port` (an ssh config alias shows where it points), leaving out port 22. */
export function targetOf(s: Suggestion): string {
  const user = s.user === null ? "" : `${s.user}@`;
  return `${user}${s.address}${s.port === 22 ? "" : `:${String(s.port)}`}`;
}

/** Whether a suggestion is a saved worker machine, by its alias or by its address. */
export function isAddedMachine(s: Suggestion, added: ReadonlySet<string>): boolean {
  return added.has(s.host.toLowerCase()) || added.has(s.address.toLowerCase());
}

/** Sources with a chip of their own; `known_hosts` shows as "connected before". */
type ListedSource = Exclude<DiscoverySource, "known_hosts">;

const SOURCE_LABELS: Readonly<Record<ListedSource, MessageKey>> = {
  ssh_config: "hosts.sourceSshConfig",
  network: "hosts.sourceNetwork",
};

/**
 * The option the arrow keys move to in the suggestion list (#1340), or `null` for any other key.
 * Up and down stop at the ends; Home and End jump there.
 */
export function movedOption(key: string, index: number, count: number): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return Math.min(index + 1, count - 1);
    case "ArrowUp":
      return Math.max(index - 1, 0);
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

export function MachineSuggestions({
  id,
  discovery,
  hosts,
  disabled,
  onPick,
}: {
  /** Test id prefix of the assistant. */
  readonly id: string;
  readonly discovery: Discovery;
  readonly hosts: readonly HostEntry[];
  readonly disabled: boolean;
  readonly onPick: (suggestion: Suggestion) => void;
}) {
  const { list, problem, phase, progress, found, search, cancel } = discovery;
  const added = new Set(hosts.map(hostOf));
  const running = phase === "running";
  const percent = progress.total === 0 ? 0 : Math.round((progress.done / progress.total) * 100);
  const progressText = t("hosts.searchProgress", {
    done: progress.done,
    total: progress.total,
  });
  // One Tab stop for the whole list (#1340): the arrow keys move between the suggestions
  // (roving tabindex), Enter or Space fills the fields with the focused one.
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLUListElement>(null);
  const count = list?.length ?? 0;
  const current = Math.min(active, Math.max(count - 1, 0));

  const onListKey = (event: KeyboardEvent<HTMLUListElement>) => {
    if (list === null) return;
    const picked = list[current];
    if ((event.key === "Enter" || event.key === " ") && picked !== undefined) {
      event.preventDefault();
      if (!disabled) onPick(picked);
      return;
    }
    const next = movedOption(event.key, current, count);
    if (next === null) return;
    event.preventDefault();
    setActive(next);
    listRef.current?.querySelectorAll<HTMLElement>('[role="option"]')[next]?.focus();
  };

  return (
    <div
      className="machine-suggest"
      role="group"
      aria-labelledby={`${id}-suggest-title`}
      aria-busy={list === null || running}
      data-testid={`${id}-suggest`}
      data-phase={phase}
    >
      <div className="machine-suggest__head">
        <span className="wizard-label" id={`${id}-suggest-title`}>
          {t("hosts.suggestTitle")}
        </span>
        {running ? (
          <Button
            variant="secondary"
            className="machine-suggest__action"
            onClick={cancel}
            data-testid={`${id}-search-cancel`}
          >
            <Icon name="close" />
            {t("hosts.searchCancel")}
          </Button>
        ) : (
          <Button
            variant="secondary"
            className="machine-suggest__action"
            disabled={disabled}
            onClick={search}
            aria-describedby={`${id}-search-hint`}
            data-testid={`${id}-search`}
          >
            <Icon name="sync" />
            {phase === "idle" ? t("hosts.searchNetwork") : t("hosts.searchAgain")}
          </Button>
        )}
      </div>

      {running && (
        <div className="machine-suggest__progress" data-testid={`${id}-search-running`}>
          <div
            className="machine-suggest__track"
            role="progressbar"
            aria-label={t("hosts.searchNetwork")}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={percent}
            aria-valuetext={progressText}
            data-testid={`${id}-search-progress`}
          >
            <span className="machine-suggest__bar" style={{ inlineSize: `${String(percent)}%` }} />
          </div>
          <span className="machine-suggest__count" aria-hidden="true">
            {progressText}
          </span>
        </div>
      )}
      <p
        className="machine-suggest__status"
        role="status"
        data-testid={`${id}-search-status`}
        data-phase={phase}
      >
        {phase === "done" &&
          (progress.total === 0 && found === 0
            ? t("hosts.searchNoNetwork")
            : t("hosts.searchDone", { count: found }))}
        {phase === "cancelled" && t("hosts.searchCancelled", { count: found })}
      </p>

      {problem !== null && <ProblemNote problem={problem} testId={`${id}-suggest-problem`} />}

      {list !== null && list.length === 0 && problem === null && (
        <p className="machine-suggest__empty" data-testid={`${id}-suggest-empty`}>
          {t("hosts.suggestEmpty")}
        </p>
      )}

      {list !== null && list.length > 0 && (
        <ul
          className="machine-suggest__list"
          role="listbox"
          ref={listRef}
          aria-labelledby={`${id}-suggest-title`}
          aria-disabled={disabled || undefined}
          onKeyDown={onListKey}
          data-testid={`${id}-suggest-list`}
        >
          {list.map((s, index) => {
            const rowId = `${id}-suggest-${idOf(s)}`;
            const isAdded = isAddedMachine(s, added);
            return (
              <li
                key={`${s.host}:${String(s.port)}`}
                role="option"
                tabIndex={index === current ? 0 : -1}
                aria-selected={index === current}
                aria-disabled={disabled || undefined}
                className={`machine-suggest__item${isAdded ? " machine-suggest__item--added" : ""}`}
                onFocus={() => {
                  setActive(index);
                }}
                onClick={() => {
                  if (!disabled) onPick(s);
                }}
                data-testid={rowId}
                data-host={s.host}
                data-port={s.port}
              >
                <span className="machine-suggest__text">
                  <span className="machine-suggest__label">{s.label}</span>
                  <span className="machine-suggest__target">{targetOf(s)}</span>
                </span>
                <span className="machine-suggest__chips">
                  {s.sources
                    .filter((source): source is ListedSource => source !== "known_hosts")
                    .map((source) => (
                      <Chip
                        key={source}
                        className="machine-suggest__chip"
                        data-testid={`${rowId}-source-${source}`}
                      >
                        {t(SOURCE_LABELS[source])}
                      </Chip>
                    ))}
                  {s.connected_before && (
                    <Chip
                      className="machine-suggest__chip"
                      title={t("hosts.connectedBeforeHint")}
                      data-testid={`${rowId}-source-known_hosts`}
                    >
                      {t("hosts.connectedBefore")}
                    </Chip>
                  )}
                  {isAdded && (
                    <Chip
                      tone="selected"
                      className="machine-suggest__chip"
                      title={t("hosts.alreadyAddedHint")}
                      data-testid={`${rowId}-added`}
                    >
                      <Icon name="check" />
                      {t("hosts.alreadyAdded")}
                    </Chip>
                  )}
                </span>
              </li>
            );
          })}
        </ul>
      )}

      <p className="wizard-hint" id={`${id}-search-hint`} data-testid={`${id}-search-hint`}>
        {t("hosts.searchHint")}
      </p>
    </div>
  );
}
