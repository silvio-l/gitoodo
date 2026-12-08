// Settings → AI agents → Memory (#2075, part of #2070): what Gitoodo has learned across
// repositories, with filters by scope, kind and status, the token estimate of each entry and of
// the list, adding, editing, pinning, each entry's history with restore, confirming what workers
// proposed, and "Optimise with AI" with its proposals as diffs to take or discard. Entries are
// ticked and changed together (#2236): Remember, Remove and Change scope. Remove archives (history
// kept, workers no longer get it) with Undo in a note; only the archive view deletes for good,
// after a confirmation. A proposal of the optimisation can also be answered by deleting its
// entries (archived, with Undo) or by a note on them that the next run must answer; a shorter
// worker rule is applied on this installation and undone again. Every change goes through
// `gitoodo_core::memory::page`.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  memory,
  MEMORY_KINDS,
  MEMORY_STATUSES,
  type MemoryEntry,
  type MemoryRequest,
  type MemoryScope,
  type MemoryVersion,
  type MemoryView,
} from "../../core/memoryApi";
import { t, tp } from "../../i18n";
import { useRouter } from "../../state/router";
import { refreshMemoryCards } from "../questions/memoryInboxStore";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { SectionHeader } from "../../ui/SectionHeader";
import { UndoToast, type UndoNote } from "../../ui/UndoToast";
import { Page } from "../settings/GeneralPages";
import { BatchBar } from "./BatchBar";
import { MemoryEditor, MemoryHistory } from "./MemoryDialogs";
import {
  DocumentEditor,
  DocumentsSection,
  pointerFlags,
  type DocumentDraft,
} from "./MemoryDocuments";
import {
  EntryRow,
  KIND_TEXT,
  PAGE,
  RunCard,
  STATUS_TEXT,
  tokensText,
  type ChangeAsk,
} from "./MemoryParts";
import {
  DEFAULT_FILTER,
  filterEntries,
  needsPerson,
  refusalText,
  scopeKey,
  scopeLabel,
  scopeOf,
  tokenSums,
  waiting,
  type MemoryFilter,
  type StatusChoice,
} from "./memoryModel";
import {
  batchActions,
  NONE,
  prune,
  removedNow,
  ticked,
  toggle,
  toggleAll,
  type BatchAction,
  type Selection,
} from "./selection";
import "./Memory.css";

/** How often the page looks again while an optimisation run is requested. */
const POLL_MS = 15_000;

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly message: string }
  | { readonly state: "ready"; readonly view: MemoryView };

type Dialog =
  | { readonly kind: "edit"; readonly entry: MemoryEntry | null }
  | {
      readonly kind: "history";
      readonly entry: MemoryEntry;
      readonly versions: readonly MemoryVersion[] | null;
    }
  | { readonly kind: "document"; readonly draft: DocumentDraft; readonly then?: () => void }
  | null;

/** The filter's three lists. */
function Filters({
  view,
  filter,
  onChange,
}: {
  readonly view: MemoryView;
  readonly filter: MemoryFilter;
  readonly onChange: (filter: MemoryFilter) => void;
}) {
  return (
    <div className="memory-filters" role="group" aria-label={t("memory.filterLabel")}>
      <label className="memory-filters__field">
        <span>{t("memory.fieldScope")}</span>
        <select
          className="input"
          value={filter.scope}
          onChange={(e) => {
            onChange({ ...filter, scope: e.target.value });
          }}
          data-testid={`${PAGE}-filter-scope`}
        >
          <option value="all">{t("memory.filterAllScopes")}</option>
          <option value="global">{t("memory.filterGlobalOnly")}</option>
          {view.repos.map((r) => (
            <option key={scopeKey(r)} value={scopeKey(r)}>
              {scopeLabel(r, view.repos)}
            </option>
          ))}
        </select>
      </label>
      <label className="memory-filters__field">
        <span>{t("memory.fieldKind")}</span>
        <select
          className="input"
          value={filter.kind}
          onChange={(e) => {
            onChange({ ...filter, kind: e.target.value as MemoryFilter["kind"] });
          }}
          data-testid={`${PAGE}-filter-kind`}
        >
          <option value="all">{t("memory.filterAllKinds")}</option>
          {MEMORY_KINDS.map((k) => (
            <option key={k} value={k}>
              {t(KIND_TEXT[k])}
            </option>
          ))}
        </select>
      </label>
      <label className="memory-filters__field">
        <span>{t("memory.fieldStatus")}</span>
        <select
          className="input"
          value={filter.status}
          onChange={(e) => {
            onChange({ ...filter, status: e.target.value as StatusChoice });
          }}
          data-testid={`${PAGE}-filter-status`}
        >
          <option value="current">{t("memory.filterCurrent")}</option>
          <option value="all">{t("memory.filterAllStatuses")}</option>
          {MEMORY_STATUSES.map((s) => (
            <option key={s} value={s}>
              {t(STATUS_TEXT[s])}
            </option>
          ))}
        </select>
      </label>
    </div>
  );
}

export function MemoryPage({ onBack }: { readonly onBack: () => void }) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [filter, setFilter] = useState<MemoryFilter>(DEFAULT_FILTER);
  const [dialog, setDialog] = useState<Dialog>(null);
  const [confirming, setConfirming] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  const [selection, setSelection] = useState<Selection>(NONE);
  const [note, setNote] = useState<UndoNote | null>(null);
  // The inline question open on a run's change, or the note open on an entry.
  const [asking, setAsking] = useState<(ChangeAsk & { readonly run: number }) | null>(null);
  const [commenting, setCommenting] = useState<number | null>(null);
  const statusLine = useRef<HTMLParagraphElement>(null);

  /** Sends `request`, shows the memory it returns; the refusal's words, or `null` when done. */
  const send = useCallback(async (request: MemoryRequest): Promise<string | null> => {
    try {
      const reply = await memory(request);
      // A change here may decide a "Remember?" card under "Asked of me" (#2236).
      if (request.action !== "list" && request.action !== "history") refreshMemoryCards();
      if (reply.view !== null) setLoaded({ state: "ready", view: reply.view });
      else if (reply.refused !== null) {
        setLoaded({ state: "failed", message: refusalText(reply.refused) });
      }
      if (reply.history !== null) {
        const versions = reply.history;
        setDialog((d) => (d?.kind === "history" ? { ...d, versions } : d));
      }
      return reply.refused === null ? null : refusalText(reply.refused);
    } catch {
      return t("memory.refusedFailed");
    }
  }, []);

  /** [`send`] for the documents section, with the scan's proposals. */
  const sendFull = useCallback(async (request: MemoryRequest) => {
    try {
      const reply = await memory(request);
      if (reply.view !== null) setLoaded({ state: "ready", view: reply.view });
      return {
        refused: reply.refused === null ? null : refusalText(reply.refused),
        ...(reply.proposals === undefined ? {} : { proposals: reply.proposals }),
        ...(reply.discovered === undefined ? {} : { discovered: reply.discovered }),
        ...(reply.adopted === undefined ? {} : { adopted: reply.adopted }),
        ...(reply.refused?.code === "not_adoptable" && reply.refused.choices !== undefined
          ? { choices: reply.refused.choices }
          : {}),
      };
    } catch {
      return { refused: t("memory.refusedFailed") };
    }
  }, []);

  // Reads the memory again; the first load, "Try again" and the poll while a run is requested.
  const fetchList = useCallback(() => {
    memory({ action: "list" }).then(
      (reply) => {
        if (reply.view !== null) setLoaded({ state: "ready", view: reply.view });
        else {
          const message = refusalText(reply.refused ?? { code: "failed", detail: "" });
          setLoaded((l) => (l.state === "ready" ? l : { state: "failed", message }));
        }
      },
      () => {
        setLoaded((l) =>
          l.state === "ready" ? l : { state: "failed", message: t("memory.refusedFailed") },
        );
      },
    );
  }, []);

  useEffect(() => {
    fetchList();
  }, [fetchList]);

  // A requested run finishes in the background service: look again until it has.
  const requested = loaded.state === "ready" && loaded.view.requested;
  useEffect(() => {
    if (!requested) return undefined;
    const id = window.setInterval(fetchList, POLL_MS);
    return () => {
      window.clearInterval(id);
    };
  }, [requested, fetchList]);

  const retry = () => {
    setLoaded({ state: "loading" });
    fetchList();
  };

  /**
   * A request from the page itself: its refusal shows in the error bar, `done` in the status.
   * `then` runs once it is done (the Undo note of a removal).
   */
  const act = (request: MemoryRequest, done: string, then?: () => void) => {
    setBusy(true);
    setError(null);
    void send(request).then((refused) => {
      setBusy(false);
      if (refused === null) {
        setStatus(done);
        setConfirming(null);
        setAsking(null);
        setCommenting(null);
        then?.();
      } else setError(refused);
    });
  };

  const view = loaded.state === "ready" ? loaded.view : null;
  const shown = useMemo(
    () => (view === null ? [] : filterEntries(view.entries, filter)),
    [view, filter],
  );
  const shownIds = useMemo(() => shown.map((e) => e.id), [shown]);
  // Only what is in view stays ticked: a filter changed or an entry went.
  const selected = prune(selection, shownIds);
  const archiveView = filter.status === "archived";
  const sums = tokenSums(shown);
  const activeTotal = view === null ? 0 : tokenSums(view.entries).active;
  const waitingEntries = view === null ? 0 : view.entries.filter(needsPerson).length;
  // Global proposals wait as "Remember?" cards under "Asked of me" too (#2236).
  const inInbox =
    view === null
      ? 0
      : view.entries.filter((e) => e.status === "proposed" && e.scope.type === "global").length;
  const { showTab } = useRouter();
  const waitingRuns = view === null ? 0 : view.runs.reduce((n, r) => n + waiting(r), 0);
  const filtered =
    filter.scope !== DEFAULT_FILTER.scope ||
    filter.kind !== DEFAULT_FILTER.kind ||
    filter.status !== DEFAULT_FILTER.status;

  /** Archives `ids` and offers Undo for those it archived now. */
  const remove = (ids: readonly number[]) => {
    const back = removedNow(view?.entries ?? [], ids);
    const text = t("memory.removedCount", { entries: tp("memory.entries", ids.length) });
    act({ action: "batch", ids, change: "remove" }, text, () => {
      setSelection(NONE);
      setNote((last) => ({
        key: (last?.key ?? 0) + 1,
        text,
        undo:
          back.length === 0
            ? null
            : () => {
                act(
                  { action: "batch", ids: back, change: "restore" },
                  t("memory.undoneCount", { entries: tp("memory.entries", back.length) }),
                );
              },
      }));
    });
  };

  /**
   * A note on `ids` for the next optimisation run (an empty one withdraws it). Saved, the page
   * offers to start that run now unless one is asked for already or the automation is off.
   */
  const review = (ids: readonly number[], text: string) => {
    const withdrawn = text.trim() === "";
    const done = t(withdrawn ? "memory.noteWithdrawn" : "memory.noteSaved");
    const offerRun = !withdrawn && view !== null && !view.requested && !view.job_off;
    act({ action: "review", ids, text }, done, () => {
      if (!offerRun) return;
      setNote((last) => ({
        key: (last?.key ?? 0) + 1,
        text: done,
        label: t("memory.optimizeNow"),
        undo: () => {
          act({ action: "optimize" }, t("memory.optimizeRequested"));
        },
      }));
    });
  };

  /** Archives the entries of a run's change in place of its proposal, with Undo in a note. */
  const removeEntries = (run: number, change: number, count: number) => {
    const entries = tp("memory.entries", count);
    const text = t("memory.removedCount", { entries });
    act({ action: "remove_entries", run, change }, text, () => {
      setNote((last) => ({
        key: (last?.key ?? 0) + 1,
        text,
        undo: () => {
          act({ action: "undo", run, change }, t("memory.undoneCount", { entries }));
        },
      }));
    });
  };

  /** The selection's action on the ticked entries in view. */
  const batch = (ids: readonly number[], action: BatchAction, scope?: MemoryScope) => {
    const entries = tp("memory.entries", ids.length);
    const clear = () => {
      setSelection(NONE);
    };
    switch (action) {
      case "remember":
        act(
          { action: "batch", ids, change: "remember" },
          t("memory.rememberedCount", { entries }),
          clear,
        );
        return;
      case "remove":
        remove(ids);
        return;
      case "scope":
        act(
          { action: "batch", ids, change: "scope", scope: scope ?? { type: "global" } },
          t("memory.scopeChangedCount", { entries }),
          clear,
        );
        return;
      case "delete":
        act({ action: "delete", ids }, t("memory.deletedCount", { entries }), clear);
        statusLine.current?.focus();
        return;
    }
  };

  const entryActions = (entry: MemoryEntry) => ({
    onEdit: () => {
      setConfirming(null);
      setDialog({ kind: "edit", entry });
    },
    onHistory: () => {
      setConfirming(null);
      setDialog({ kind: "history", entry, versions: null });
      void send({ action: "history", id: entry.id }).then((refused) => {
        if (refused !== null) {
          setDialog(null);
          setError(refused);
        }
      });
    },
    onStatus: (next: MemoryEntry["status"]) => {
      if (entry.status === "archived") {
        // Back to where Remove took it from, like Undo: a removed proposal waits again.
        act(
          { action: "batch", ids: [entry.id], change: "restore" },
          t("memory.restored", { id: String(entry.id) }),
        );
        return;
      }
      const done =
        entry.status === "proposed"
          ? t("memory.approved", { id: String(entry.id) })
          : t("memory.restored", { id: String(entry.id) });
      act({ action: "edit", id: entry.id, status: next }, done);
    },
    onPin: (pinned: boolean) => {
      act(
        { action: "edit", id: entry.id, pinned },
        t(pinned ? "memory.pinnedDone" : "memory.unpinnedDone", { id: String(entry.id) }),
      );
    },
    onRemove: () => {
      setConfirming(null);
      remove([entry.id]);
    },
    onAskDelete: () => {
      setConfirming(entry.id);
    },
    onCancelDelete: () => {
      setConfirming(null);
    },
    onDelete: () => {
      act(
        { action: "delete", ids: [entry.id] },
        t("memory.deletedCount", { entries: tp("memory.entries", 1) }),
      );
      statusLine.current?.focus();
    },
    onToggle: () => {
      setSelection(toggle(selected, entry.id));
    },
    onAskComment: () => {
      setConfirming(null);
      setCommenting(entry.id);
    },
    onCancelComment: () => {
      setCommenting(null);
    },
    onReview: (text: string) => {
      review([entry.id], text);
    },
  });

  return (
    <Page page="memory" title={t("memory.pageTitle")} hint={t("memory.pageHint")} onBack={onBack}>
      {loaded.state === "loading" && (
        <EmptyState role="status" data-testid={`${PAGE}-loading`}>
          {t("memory.loading")}
        </EmptyState>
      )}
      {loaded.state === "failed" && (
        <ErrorBar
          message={loaded.message}
          actionLabel={t("memory.retry")}
          onAction={retry}
          log
          testId={`${PAGE}-load-error`}
        />
      )}
      {view !== null && (
        <>
          <section
            className="settings-section"
            aria-labelledby={`${PAGE}-list-title`}
            data-testid={`${PAGE}-list`}
          >
            <SectionHeader title={t("memory.listTitle")} id={`${PAGE}-list-title`} />
            <div className="memory-toolbar">
              <Button
                variant="primary"
                busy={busy}
                onClick={() => {
                  setDialog({ kind: "edit", entry: null });
                }}
                data-testid={`${PAGE}-new`}
              >
                <Icon name="plus" />
                {t("memory.newEntry")}
              </Button>
              <p className="memory-toolbar__total" data-testid={`${PAGE}-active-total`}>
                {t("memory.activeTotal", { tokens: tokensText(activeTotal) })}
              </p>
            </div>
            {waitingEntries > 0 && (
              <p className="memory-waiting" data-testid={`${PAGE}-waiting`}>
                {tp("memory.waitingEntries", waitingEntries)}
                {inInbox > 0 && (
                  <>
                    {" "}
                    <button
                      type="button"
                      className="memory-waiting__link"
                      onClick={() => {
                        showTab("questions");
                      }}
                      data-testid={`${PAGE}-waiting-open`}
                    >
                      {t("memory.waitingOpen")}
                    </button>
                  </>
                )}
              </p>
            )}
            {view.entries.length === 0 ? (
              <EmptyState data-testid={`${PAGE}-empty`}>{t("memory.empty")}</EmptyState>
            ) : (
              <>
                <Filters
                  view={view}
                  filter={filter}
                  onChange={(next) => {
                    setFilter(next);
                    setConfirming(null);
                  }}
                />
                <p className="memory-count" role="status" data-testid={`${PAGE}-count`}>
                  {t("memory.count", {
                    entries: tp("memory.entries", shown.length),
                    tokens: tokensText(sums.shown),
                  })}
                </p>
                {shown.length === 0 ? (
                  <div className="memory-nomatch">
                    <EmptyState data-testid={`${PAGE}-no-match`}>{t("memory.noMatch")}</EmptyState>
                    {filtered && (
                      <Button
                        variant="secondary"
                        onClick={() => {
                          setFilter(DEFAULT_FILTER);
                        }}
                        data-testid={`${PAGE}-filter-reset`}
                      >
                        {t("memory.filterReset")}
                      </Button>
                    )}
                  </div>
                ) : (
                  <>
                    <BatchBar
                      key={archiveView ? "archive" : "list"}
                      shown={shownIds}
                      selected={ticked(selected, shownIds)}
                      actions={batchActions(archiveView)}
                      repos={view.repos}
                      busy={busy}
                      onToggleAll={() => {
                        setSelection(toggleAll(selected, shownIds));
                      }}
                      onClear={() => {
                        setSelection(NONE);
                      }}
                      onAct={(action, scope) => {
                        batch(ticked(selected, shownIds), action, scope);
                      }}
                      testId={`${PAGE}-batch`}
                    />
                    <Card as="ul" className="memory-list">
                      {shown.map((entry) => (
                        <EntryRow
                          key={entry.id}
                          entry={entry}
                          repos={view.repos}
                          busy={busy}
                          confirming={confirming === entry.id}
                          commenting={commenting === entry.id}
                          selected={selected.has(entry.id)}
                          archiveView={archiveView}
                          actions={entryActions(entry)}
                        />
                      ))}
                    </Card>
                  </>
                )}
              </>
            )}
          </section>
          <DocumentsSection
            documents={view.documents ?? []}
            flags={pointerFlags(view.entries, view.pointers ?? [])}
            scanOffered={view.scan_offered ?? false}
            busy={busy}
            act={act}
            send={sendFull}
            onEdit={(draft, then) => {
              setConfirming(null);
              setDialog(
                then === undefined
                  ? { kind: "document", draft }
                  : { kind: "document", draft, then },
              );
            }}
          />
          <section
            className="settings-section"
            aria-labelledby={`${PAGE}-optimize-title`}
            data-testid={`${PAGE}-optimize`}
          >
            <SectionHeader title={t("memory.optimizeTitle")} id={`${PAGE}-optimize-title`} />
            <p className="memory-hint">{t("memory.optimizeHint")}</p>
            <div className="memory-toolbar">
              <Button
                variant="secondary"
                busy={busy}
                disabled={view.requested || view.job_off}
                onClick={() => {
                  act({ action: "optimize" }, t("memory.optimizeRequested"));
                }}
                data-testid={`${PAGE}-optimize-start`}
              >
                {t("memory.optimize")}
              </Button>
              {view.requested && (
                <p
                  className="memory-toolbar__total"
                  role="status"
                  data-testid={`${PAGE}-optimize-waiting`}
                >
                  {t("memory.optimizeWaiting")}
                </p>
              )}
            </div>
            {view.job_off && (
              <p className="memory-waiting" data-testid={`${PAGE}-optimize-off`}>
                {t("memory.refusedJobOff")}
              </p>
            )}
            {waitingRuns > 0 && (
              <p className="memory-waiting" data-testid={`${PAGE}-runs-waiting`}>
                {tp("memory.waitingProposals", waitingRuns)}
              </p>
            )}
            {view.runs.length === 0 ? (
              <EmptyState data-testid={`${PAGE}-runs-empty`}>{t("memory.runsEmpty")}</EmptyState>
            ) : (
              <div className="memory-runs">
                {view.runs.map((run, i) => (
                  <RunCard
                    key={run.id}
                    run={run}
                    busy={busy}
                    open={i === 0 || waiting(run) > 0 || asking?.run === run.id}
                    asking={asking?.run === run.id ? asking : null}
                    actions={{
                      onApprove: (change) => {
                        act(
                          change === undefined
                            ? { action: "approve", run: run.id }
                            : { action: "approve", run: run.id, change },
                          t("memory.taken"),
                        );
                      },
                      onReject: (change) => {
                        act(
                          change === undefined
                            ? { action: "reject", run: run.id }
                            : { action: "reject", run: run.id, change },
                          t("memory.discarded"),
                        );
                      },
                      onUndo: (change) => {
                        act(
                          change === undefined
                            ? { action: "undo", run: run.id }
                            : { action: "undo", run: run.id, change },
                          t("memory.undone"),
                        );
                      },
                      onRejectCut: (cut) => {
                        act({ action: "reject", run: run.id, cut }, t("memory.discarded"));
                      },
                      onApproveCut: (cut) => {
                        act({ action: "approve", run: run.id, cut }, t("memory.cutTaken"));
                      },
                      onUndoCut: (cut) => {
                        act({ action: "undo", run: run.id, cut }, t("memory.cutUndone"));
                      },
                      onAskDelete: (change) => {
                        setAsking({ run: run.id, change, kind: "delete" });
                      },
                      onAskComment: (change) => {
                        setAsking({ run: run.id, change, kind: "comment" });
                      },
                      onCancelAsk: () => {
                        setAsking(null);
                      },
                      onRemoveEntries: (change) => {
                        const count =
                          run.changes.find((c) => c.index === change)?.entries.length ?? 1;
                        removeEntries(run.id, change, count);
                      },
                      onReview: review,
                    }}
                  />
                ))}
              </div>
            )}
          </section>
        </>
      )}
      {error !== null && <ErrorBar message={error} log testId={`${PAGE}-error`} />}
      <p
        ref={statusLine}
        className="settings-status"
        aria-live="polite"
        tabIndex={-1}
        data-testid={`${PAGE}-status`}
      >
        {status}
      </p>
      <UndoToast
        note={note}
        undoLabel={t("memory.undo")}
        onClose={() => {
          setNote(null);
        }}
        testId={`${PAGE}-toast`}
      />
      {dialog?.kind === "edit" && view !== null && (
        <MemoryEditor
          entry={dialog.entry}
          repos={view.repos}
          initialScope={
            filter.scope === "all" ? { type: "global" } : scopeOf(filter.scope, view.repos)
          }
          send={send}
          onDone={(saved) => {
            const id = dialog.entry?.id;
            setDialog(null);
            if (saved) {
              setStatus(
                id === undefined ? t("memory.added") : t("memory.saved", { id: String(id) }),
              );
            }
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "document" && (
        <DocumentEditor
          draft={dialog.draft}
          send={send}
          onDone={(title) => {
            dialog.then?.();
            setDialog(null);
            setStatus(t("knowledge.saved", { title }));
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "history" && view !== null && (
        <MemoryHistory
          entry={dialog.entry}
          versions={dialog.versions}
          repos={view.repos}
          send={send}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
    </Page>
  );
}
