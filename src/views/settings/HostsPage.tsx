// Remote machines (#357, #429, #441): list with state and version, check, install or update
// (one or all with another version), add and remove.
// Every SSH step runs in Rust (`crates/core/src/satellite_host.rs`); this page only shows what it reports.

import { Fragment, useCallback, useEffect, useRef, useState } from "react";
import {
  hostAgentsCheck,
  hostCarrySet,
  hostDesktopPermissions,
  hostDesktopUseSet,
  hostInstall,
  hostLabelRemove,
  hostLoginTransferNow,
  hostLoginTransferSet,
  hostMaxWorkersSet,
  hostRoleSet,
  isTestMachine,
  hostLabelsScan,
  hostProbe,
  hostRemove,
  hostRename,
  hostTargetSet,
  hostAliasLabels,
  hostAliasRelabel,
  type AliasLabel,
  hostCarryLeaving,
  type CarryLeaving,
  hostsList,
  hostsWake,
  localHostAliasAdd,
  localHostAliasRemove,
  localHostRename,
  LOCAL_HOST_ID,
  type AgentId,
  type DesktopRecord,
  type DesktopUse,
  type HostEntry,
  type HostRole,
  type HostState,
  type LocalHost,
  type UnknownHostLabel,
} from "../../core/hostsApi";
import { dispatcherStatus, type DesktopPermission } from "../../core/api";
import { sleepingHosts, sleepState, type SleepState } from "../../core/hostSleep";
import { LOCAL_ROW_ID, LocalHostRow, UnknownLabels } from "./LocalHostParts";
import { LOCALES, formatAge, formatDateTime, lang, t } from "../../i18n";
import { desktopSystem, permissionName } from "./DesktopControl";
import { useNow } from "../../state/sync";
import { useRouter } from "../../state/router";
import { ErrorBar } from "../../ui/ErrorBar";
import { AdvancedSection } from "./AdvancedSection";
import { Icon } from "../../ui/Icon";
import { Page, type PageProps } from "./GeneralPages";
import {
  AgentStatusList,
  DesktopUseField,
  MaxWorkersField,
  ProblemNote,
  WakeHostButton,
  RoleField,
  desktopUseLabel,
  type Problem,
} from "./HostParts";
import { RemoteAssistant } from "./RemoteAssistant";
import { AliasLabelNote, HostEditForm } from "./HostEdit";
import { renameKey, runEdit, type EditPlan } from "./hostEditModel";
import { WorkerLoginCard, hostLogins } from "./WorkerLogins";
import { SatelliteFiles } from "./SatelliteFiles";
import { HostCarry } from "./HostCarry";
import { HostCiRunner } from "./HostCiRunner";
import { CARRY_EXPIRY_DAYS } from "./hostCarryModel";
import { takeHostSetup } from "./hostSetupRequest";
import { Chip, type ChipTone } from "../../ui/Chip";
import { useFocusRescue } from "../../ui/focusRescue";
import {
  CHIP_LABELS,
  afterFailedWakeCall,
  autoWorkers,
  chipOf,
  checkedProbe,
  clearsWakeFailure,
  failureOf,
  hostSlug,
  installOffered,
  machineFacts,
  memoryKnown,
  rowProblem,
  stateVersion,
  signedOutAgents,
  upkeepOf,
  wakeOffered,
  withoutHost,
  withoutRemoved,
  type Probe,
  type Upkeep,
} from "./hosts";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import type { AccountConfig, DispatcherStatus, HostSleep } from "../../core/types";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";
import { hostFault, machineFaultParts, readableReason } from "../status/model";
import { problemText } from "../status/partTexts";
import { SectionHeader } from "../../ui/SectionHeader";
import { OrchestratorOnlyNote } from "./OrchestratorOnlyNote";
import { entryWaitsForOrchestrator } from "./structure";

const PAGE = "settings-hosts";

type Load =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | {
      readonly state: "ready";
      readonly supported: boolean;
      readonly appVersion: string;
      readonly hosts: readonly HostEntry[];
      readonly local: LocalHost;
      readonly coresPerWorker: number;
      /** Removed machines whose drop of this computer's setup is not confirmed yet (#1416). */
      readonly leaving: readonly CarryLeaving[];
    };

/** What one row is doing right now: `agents` saves the agent switches. */
type Work = "install" | "remove" | "limit" | "agents" | "wake";

/**
 * Scrolls only the pane that holds `el`, so the app shell around it stays put (`scrollIntoView`
 * would also move the window's own layout).
 */
function scrollPaneTo(el: HTMLElement): void {
  for (let pane = el.parentElement; pane !== null; pane = pane.parentElement) {
    const { overflowY } = getComputedStyle(pane);
    if ((overflowY === "auto" || overflowY === "scroll") && pane.scrollHeight > pane.clientHeight) {
      const offset = el.getBoundingClientRect().top - pane.getBoundingClientRect().top;
      pane.scrollTo({ top: pane.scrollTop + offset - 8, behavior: "smooth" });
      return;
    }
  }
}

function hostTestId(name: string): string {
  return `${PAGE}-host-${hostSlug(name)}`;
}

/** A copy of `all` with `name` set to `value`, or without `name` for `null`. */
function withEntry<T>(
  all: Readonly<Record<string, T>>,
  name: string,
  value: T | null,
): Readonly<Record<string, T>> {
  const next = Object.fromEntries(Object.entries(all).filter(([key]) => key !== name));
  if (value !== null) next[name] = value;
  return next;
}

/** The page checks every machine again this often while it is open. */
const RECHECK_MS = 3 * 60_000;
/** A machine Gitoodo updates by itself is checked again this often, so "Current" shows soon. */
const UPDATING_RECHECK_MS = 30_000;
/** Coding agents are checked again once their last check is older than this. */
const AGENTS_STALE_MS = 10 * 60_000;

/** The record after a permission check there; the backend stores the same. */
function withPermissions(
  record: DesktopRecord | null,
  permissions: readonly DesktopPermission[],
): DesktopRecord | null {
  if (record === null || (record.error !== undefined && record.needs_permission !== true)) {
    return record;
  }
  const missing = permissions
    .filter((p) => p.name !== "automation" && p.state !== "granted")
    .map((p) => p.name);
  if (missing.length === 0) {
    return { ...(record.version === undefined ? {} : { version: record.version }), at: record.at };
  }
  return { ...record, needs_permission: true, missing, error: record.error ?? missing.join(", ") };
}

export function HostsPage({ onBack, settings }: PageProps) {
  const { openWorkerAgents } = useRouter();
  const [load, setLoad] = useState<Load>({ state: "loading" });
  // The last start that failed for a reason of the machine (#965): reachable is not working.
  // The dispatcher: its faults per machine, and whether it updates machines by itself (#1181).
  const watch = useDispatcherStatus();
  const dispatcher = watch.reply?.status;
  // Stable, so the automatic checks can patch a row from inside callbacks.
  const patchHostRef = useRef((name: string, patch: Partial<HostEntry>) => {
    setLoad((current) =>
      current.state === "ready"
        ? {
            ...current,
            hosts: current.hosts.map((h) => (h.name === name ? { ...h, ...patch } : h)),
          }
        : current,
    );
  });
  const [probes, setProbes] = useState<Readonly<Record<string, Probe>>>({});
  const [work, setWork] = useState<Readonly<Record<string, Work>>>({});
  const [problems, setProblems] = useState<Readonly<Record<string, Problem>>>({});
  const [wakeFailed, setWakeFailed] = useState<Readonly<Record<string, true>>>({});
  const [confirming, setConfirming] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  // Where focus goes once the page has rendered (#1336): opening or closing a confirmation,
  // removing a machine and renaming this one unmount the pressed control, and WebKit would
  // drop the focus to the page, where a following Escape closes the settings.
  const [focusTo, setFocusTo] = useState<{ readonly targets: readonly string[] } | null>(null);
  useEffect(() => {
    if (focusTo === null) return;
    for (const id of focusTo.targets) {
      const found = document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
      if (found !== null) {
        found.focus();
        return;
      }
    }
  }, [focusTo]);
  const focusAfter = (...targets: string[]) => {
    setFocusTo({ targets });
  };
  // This machine's name and the unknown `host:` labels (#750).
  const [labels, setLabels] = useState<readonly UnknownHostLabel[]>([]);
  // A worker machine's name and target being edited (#2551), and the former names open issues
  // still carry as `host:` labels, with the move of one of them to the name now.
  const [editing, setEditing] = useState<string | null>(null);
  const [aliasLabels, setAliasLabels] = useState<readonly AliasLabel[]>([]);
  const [relabelling, setRelabelling] = useState<string | null>(null);
  const [relabelProblem, setRelabelProblem] = useState<{
    readonly label: string;
    readonly problem: Problem;
  } | null>(null);
  const [localBusy, setLocalBusy] = useState(false);
  const [localProblem, setLocalProblem] = useState<Problem | null>(null);
  const [labelBusy, setLabelBusy] = useState<string | null>(null);
  const [labelConfirm, setLabelConfirm] = useState<string | null>(null);
  const [labelProblem, setLabelProblem] = useState<{
    readonly label: string;
    readonly problem: Problem;
  } | null>(null);
  // The add section: open on demand, prefilled from a label's "set up as a remote computer".
  // A wish from "Asked of me" (#919) opens it at once, with the name or system an issue asks for.
  const [request] = useState(takeHostSetup);
  const [addOpen, setAddOpen] = useState<boolean | null>(request === null ? null : true);
  const [prefill, setPrefill] = useState(request?.name ?? "");

  // Labels removed from the forge in this session. The classifier's read model still lists them
  // until its next poll, so a scan right after the removal hides them until the model catches up.
  const removedLabels = useRef<Set<string>>(new Set());

  const scanLabels = useCallback(() => {
    hostLabelsScan().then(
      (all) => {
        setLabels(withoutRemoved(all, removedLabels.current));
      },
      () => {
        // Logged by the api layer; without a read model the warning just stays away.
        setLabels([]);
      },
    );
    hostAliasLabels().then(
      (all) => {
        setAliasLabels(all);
      },
      () => {
        // Without a read model nothing is known about the labels; the note stays away.
        setAliasLabels([]);
      },
    );
  }, []);

  /** Checks reachability and version; resolves with what it found. */
  const probe = useCallback((name: string): Promise<Probe> => {
    setProbes((all) => ({ ...all, [name]: { phase: "checking" } }));
    return hostProbe(name).then(
      (state): Probe => {
        const done = checkedProbe(state);
        setProbes((all) => ({ ...all, [name]: done }));
        if (clearsWakeFailure(done)) {
          setWakeFailed((all) => withEntry(all, name, null));
        }
        if (done.phase === "done" && done.state.state !== "unreachable") {
          setProblems((all) =>
            all[name]?.reason === "wake_failed" ? withEntry(all, name, null) : all,
          );
        }
        return done;
      },
      (err: unknown): Probe => {
        const failed: Probe = { phase: "failed", ...failureOf(err) };
        setProbes((all) => ({ ...all, [name]: failed }));
        return failed;
      },
    );
  }, []);

  const refreshDetails = useCallback((host: HostEntry, found: Probe) => {
    // An outdated machine answers too: its agents are checked over ssh, not its service.
    if (found.phase !== "done" || machineFacts(found.state) === null) return;
    const { name, checked } = host;
    if (checked === null || Date.now() - checked.checked_at * 1000 >= AGENTS_STALE_MS) {
      hostAgentsCheck(name).then(
        (fresh) => {
          patchHostRef.current(name, { checked: fresh });
        },
        () => {
          // The row keeps its last result; the next round tries again.
        },
      );
    }
    // Permissions granted or revoked there show up without a button.
    if (host.desktop?.version !== undefined) {
      hostDesktopPermissions(name, false).then(
        (permissions) => {
          patchHostRef.current(name, {
            desktop: withPermissions(host.desktop, permissions),
          });
        },
        () => {
          // Unreadable now: the row keeps its last state until the next round.
        },
      );
    }
  }, []);

  /**
   * Reachability and version, then the coding agents when their last check is older than
   * [`AGENTS_STALE_MS`]; a machine that cannot be reached skips the agents.
   */
  const refresh = useCallback(
    (host: HostEntry) => {
      void probe(host.name).then((found) => {
        refreshDetails(host, found);
      });
    },
    [probe, refreshDetails],
  );

  const reload = useCallback(() => {
    hostsList().then(
      (reply) => {
        setLoad({
          state: "ready",
          supported: reply.supported,
          appVersion: reply.app_version,
          hosts: reply.hosts,
          local: reply.local,
          coresPerWorker: reply.cores_per_worker,
          leaving: reply.carry_leaving ?? [],
        });
        scanLabels();
        if (reply.supported) {
          for (const host of reply.hosts) refresh(host);
        }
      },
      () => {
        setLoad({ state: "failed" });
      },
    );
  }, [refresh, scanLabels]);

  useEffect(reload, [reload]);

  // A passive probe skips a sleeping machine. Refresh its details as soon as the fleet
  // reports that the machine answered or ran out of wake attempts.
  const asleep = useRef<readonly string[]>([]);
  useEffect(() => {
    if (dispatcher === undefined || dispatcher === null) return;
    const sleeping = sleepingHosts(dispatcher.host_sleep).map(({ host }) => host);
    const previous = asleep.current;
    asleep.current = sleeping;
    if (load.state !== "ready") return;
    for (const host of load.hosts) {
      if (
        previous.includes(host.name) &&
        !sleeping.includes(host.name) &&
        work[host.name] !== "wake"
      ) {
        refresh(host);
      }
    }
  }, [dispatcher, load, refresh, work]);
  // Checks itself (no button): every few minutes while the page is open.
  useEffect(() => {
    const timer = window.setInterval(reload, RECHECK_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [reload]);

  // Machines being updated by themselves are checked quietly more often (the chip keeps saying
  // "Updating automatically …" instead of flashing "Checking"), so "Current" follows soon.
  const updatingNames = Object.entries(probes)
    .filter(
      ([name, p]) =>
        chipOf(
          p,
          upkeepOf(watch.orchestrator, watch.reply, name),
          sleepState(dispatcher?.host_sleep?.[name]),
        ) === "updating",
    )
    .map(([name]) => name)
    .sort()
    .join("\n");
  useEffect(() => {
    if (updatingNames === "") return;
    const timer = window.setInterval(() => {
      for (const name of updatingNames.split("\n")) {
        hostProbe(name).then(
          (state) => {
            setProbes((all) => ({ ...all, [name]: checkedProbe(state) }));
          },
          () => {
            // The next round or the regular check tells.
          },
        );
      }
    }, UPDATING_RECHECK_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [updatingNames]);

  const setLocal = (local: LocalHost) => {
    setLoad((current) => (current.state === "ready" ? { ...current, local } : current));
  };

  const rename = (name: string): Promise<boolean> => {
    setLocalBusy(true);
    setLocalProblem(null);
    return localHostRename(name).then(
      (local) => {
        setLocalBusy(false);
        setLocal(local);
        setLabels((all) => withoutHost(all, local.name));
        setStatus(t("hosts.localRenamed", { name: local.name }));
        // The row mounts anew under its new name; its "Rename" button takes the focus back.
        focusAfter(`${LOCAL_ROW_ID}-rename`);
        return true;
      },
      (err: unknown) => {
        setLocalBusy(false);
        setLocalProblem(failureOf(err));
        return false;
      },
    );
  };

  /** Saves whether workers may use a machine's desktop (#995) and names the result. */
  const setDesktopUse = (name: string, use: DesktopUse) => {
    const local = name === LOCAL_HOST_ID;
    const label = local && load.state === "ready" ? load.local.name : name;
    if (local) {
      setLocalBusy(true);
      setLocalProblem(null);
    } else {
      setRowWork(name, "limit");
      setRowProblem(name, null);
    }
    hostDesktopUseSet(name, use)
      .then(
        (stored) => {
          setLoad((current) => {
            if (current.state !== "ready") return current;
            return local
              ? { ...current, local: { ...current.local, desktop_use: stored } }
              : {
                  ...current,
                  hosts: current.hosts.map((h) =>
                    h.name === name ? { ...h, desktop_use: stored } : h,
                  ),
                };
          });
          setStatus(t("hosts.desktopUseSaved", { name: label, choice: desktopUseLabel(stored) }));
        },
        (err: unknown) => {
          if (local) setLocalProblem(failureOf(err));
          else setRowProblem(name, failureOf(err));
        },
      )
      .finally(() => {
        if (local) setLocalBusy(false);
        else setRowWork(name, null);
      });
  };

  /** Saves a machine's "workers at once" (#967) and names the result. */
  const setMaxWorkers = (name: string, max: number | null) => {
    const local = name === LOCAL_HOST_ID;
    const label = local && load.state === "ready" ? load.local.name : name;
    if (local) {
      setLocalBusy(true);
      setLocalProblem(null);
    } else {
      setRowWork(name, "limit");
      setRowProblem(name, null);
    }
    hostMaxWorkersSet(name, max)
      .then(
        (stored) => {
          setLoad((current) => {
            if (current.state !== "ready") return current;
            return local
              ? { ...current, local: { ...current.local, max_workers: stored } }
              : {
                  ...current,
                  hosts: current.hosts.map((h) =>
                    h.name === name ? { ...h, max_workers: stored } : h,
                  ),
                };
          });
          setStatus(
            stored === null
              ? t("hosts.maxWorkersAutoSaved", { name: label })
              : t("hosts.maxWorkersSaved", { name: label, count: stored }),
          );
        },
        (err: unknown) => {
          if (local) setLocalProblem(failureOf(err));
          else setRowProblem(name, failureOf(err));
        },
      )
      .finally(() => {
        if (local) setLocalBusy(false);
        else setRowWork(name, null);
      });
  };

  /**
   * Makes a machine a worker machine or a test machine, where no AI agent ever starts; a new
   * test machine's desktop is offered for desktop tests at any time unless set otherwise.
   */
  const setRole = (name: string, role: HostRole) => {
    setRowWork(name, "limit");
    setRowProblem(name, null);
    hostRoleSet(name, role)
      .then(
        (stored) => {
          patchHostRef.current(name, { role: stored.role, desktop_use: stored.desktop_use });
          setStatus(
            stored.role === "test"
              ? t("hosts.roleSavedTest", { name })
              : t("hosts.roleSavedWorker", { name }),
          );
          // The row moves to the other group; its role field keeps the focus there.
          focusAfter(`${hostTestId(name)}-role-select`);
        },
        (err: unknown) => {
          setRowProblem(name, failureOf(err));
        },
      )
      .finally(() => {
        setRowWork(name, null);
      });
  };

  /** Replaces one satellite's entry in the loaded list. */
  const patchHost = (name: string, patch: Partial<HostEntry>) => {
    patchHostRef.current(name, patch);
  };

  // This computer's sign-ins for worker machines (#1259): after a change the dispatcher reads
  // them again at once, and the page shows its answer.
  const update = watch.update;
  const sendLogins = useCallback(() => {
    hostLoginTransferNow().then(update, () => undefined);
  }, [update]);

  /** Lets worker machine `name` use this computer's sign-in of `agent` again, or not. */
  const setLoginTransfer = (name: string, agent: AgentId, on: boolean) => {
    setRowWork(name, "agents");
    setRowProblem(name, null);
    hostLoginTransferSet(name, agent, on)
      .then(
        (stored) => {
          const host = load.state === "ready" ? load.hosts.find((h) => h.name === name) : undefined;
          const off = (host?.login_transfer_off ?? []).filter((a) => a !== agent);
          patchHost(name, { login_transfer_off: stored ? off : [...off, agent] });
          setStatus(t(on ? "hosts.loginSent" : "hosts.loginStopped", { name }));
          sendLogins();
        },
        (err: unknown) => {
          setRowProblem(name, failureOf(err));
        },
      )
      .finally(() => {
        setRowWork(name, null);
      });
  };

  /** "Take my setup along" for machine `name`; the dispatcher carries it at once. */
  const setCarry = (name: string, on: boolean | null, prefer: boolean, off: readonly string[]) => {
    setRowWork(name, "agents");
    setRowProblem(name, null);
    hostCarrySet(name, on, prefer, off)
      .then(
        () => {
          patchHost(name, { carry: on, carry_prefer: prefer, carry_off: off });
          setStatus(t("hosts.carrySaved", { name }));
        },
        (err: unknown) => {
          setRowProblem(name, failureOf(err));
        },
      )
      .finally(() => {
        setRowWork(name, null);
      });
  };

  const removeAlias = (alias: string) => {
    setLocalBusy(true);
    setLocalProblem(null);
    localHostAliasRemove(alias).then(
      (local) => {
        setLocalBusy(false);
        setLocal(local);
        setStatus(t("hosts.localAliasRemoved", { alias }));
        scanLabels();
      },
      (err: unknown) => {
        setLocalBusy(false);
        setLocalProblem(failureOf(err));
      },
    );
  };

  const treatAsLocal = (label: UnknownHostLabel) => {
    setLabelBusy(label.label);
    setLabelProblem(null);
    localHostAliasAdd(label.host).then(
      (local) => {
        setLabelBusy(null);
        setLocal(local);
        setLabels((all) => withoutHost(all, label.host));
        setStatus(t("hosts.labelAliased", { label: label.label }));
      },
      (err: unknown) => {
        setLabelBusy(null);
        setLabelProblem({ label: label.label, problem: failureOf(err) });
      },
    );
  };

  const removeLabel = (label: UnknownHostLabel) => {
    setLabelBusy(label.label);
    setLabelProblem(null);
    hostLabelRemove(label.label).then(
      (out) => {
        setLabelBusy(null);
        setLabelConfirm(null);
        if (out.failed.length === 0) {
          removedLabels.current.add(label.label);
          setLabels((all) => all.filter((l) => l.label !== label.label));
        }
        setStatus(
          out.failed.length === 0
            ? t("hosts.labelRemoved", { label: label.label, count: out.removed })
            : t("hosts.labelRemoveFailed", {
                label: label.label,
                removed: out.removed,
                failed: out.failed.length,
              }),
        );
        scanLabels();
      },
      (err: unknown) => {
        setLabelBusy(null);
        setLabelConfirm(null);
        setLabelProblem({ label: label.label, problem: failureOf(err) });
      },
    );
  };

  const addAsSatellite = (label: UnknownHostLabel) => {
    setPrefill(label.host);
    setAddOpen(true);
    // After the section opened: bring the assistant into view with the name already filled in.
    window.setTimeout(() => {
      const section = document.querySelector<HTMLElement>(`[data-testid="${PAGE}-add-section"]`);
      if (section !== null) scrollPaneTo(section);
    }, 0);
  };

  // "Load again" leaves with its bar: once the answer is in, focus goes to what replaced it, the
  // retry button again or the page title, instead of falling back to the document (#337).
  const retried = useRef(false);
  useEffect(() => {
    if (!retried.current || load.state === "loading") return;
    retried.current = false;
    const target =
      load.state === "failed"
        ? document.querySelector<HTMLElement>(`[data-testid="${PAGE}-load-error-action"]`)
        : document.querySelector<HTMLElement>('[data-testid="settings-page-title"]');
    target?.focus();
  }, [load.state]);

  const setRowWork = (name: string, next: Work | null) => {
    setWork((all) => withEntry(all, name, next));
  };

  const setRowProblem = (name: string, next: Problem | null) => {
    setProblems((all) => withEntry(all, name, next));
  };

  const wake = async (name: string) => {
    setRowWork(name, "wake");
    setRowProblem(name, null);
    setStatus(null);
    try {
      const result = await hostsWake(name);
      const done = checkedProbe(result);
      setProbes((all) => ({ ...all, [name]: done }));
      setWakeFailed((all) =>
        withEntry(
          all,
          name,
          done.phase === "done" && done.state.state === "unreachable" ? true : null,
        ),
      );
      const host = load.state === "ready" ? load.hosts.find((h) => h.name === name) : undefined;
      if (host !== undefined) refreshDetails(host, done);
    } catch (err) {
      const failed = failureOf(err);
      const found = await probe(name);
      const outcome = afterFailedWakeCall(failed, found);
      setProbes((all) => ({ ...all, [name]: outcome.probe }));
      setWakeFailed((all) => withEntry(all, name, outcome.wakeFailed ? true : null));
      setRowProblem(name, outcome.problem);
      if (outcome.probe.phase === "done" && outcome.probe.state.state !== "unreachable") {
        const host = load.state === "ready" ? load.hosts.find((h) => h.name === name) : undefined;
        if (host !== undefined) refreshDetails(host, outcome.probe);
      }
    } finally {
      if (watch.orchestrator === true) {
        try {
          watch.update(await dispatcherStatus());
        } catch {
          // The regular status poll will catch up.
        }
      }
      setRowWork(name, null);
    }
  };

  const [updatingAll, setUpdatingAll] = useState(false);

  const install = (name: string, appVersion: string): Promise<void> => {
    setRowWork(name, "install");
    setRowProblem(name, null);
    setStatus(t("hosts.installing", { name }));
    return hostInstall(name)
      .then(async (state) => {
        setProbes((all) => ({ ...all, [name]: checkedProbe(state) }));
        setWakeFailed((all) => withEntry(all, name, null));
        const checked = await hostAgentsCheck(name);
        patchHost(name, { checked });
        setStatus(
          state.state === "online"
            ? t("hosts.installed", { version: appVersion, name })
            : t("hosts.installCheckFailed", { name }),
        );
      })
      .catch((err: unknown) => {
        setRowProblem(name, failureOf(err));
        setStatus(null);
        // Gitoodo itself may be in place (only a permission is open): bring the agents up to date.
        hostAgentsCheck(name).then(
          (checked) => {
            patchHost(name, { checked });
          },
          () => {
            // The row keeps its last result; the page checks again on its own.
          },
        );
      })
      .finally(() => {
        setRowWork(name, null);
      });
  };

  /** Updates every machine with another version, one after the other (each opens its own SSH). */
  const updateAll = async (names: readonly string[], appVersion: string) => {
    setUpdatingAll(true);
    for (const name of names) await install(name, appVersion);
    setUpdatingAll(false);
  };

  // Removed machines that still hold this computer's setup: read again whenever the dispatcher's
  // list of them changes (a drop confirmed, or one more owed), so a card goes once confirmed.
  const leavingKey = (dispatcher?.carry_leaving ?? []).join("\n");
  const readLeaving = useCallback(() => {
    hostCarryLeaving().then(
      (leaving) => {
        setLoad((current) => (current.state === "ready" ? { ...current, leaving } : current));
      },
      () => {
        // Logged by the api layer; the cards keep their last state.
      },
    );
  }, []);
  const live = dispatcher !== undefined && dispatcher !== null;
  useEffect(() => {
    if (live) readLeaving();
  }, [leavingKey, live, readLeaving]);

  /**
   * Saves an edit of a worker machine (#2551): the target first (it is checked on the machine
   * and may fail without changing anything), then the name. Resolves to the problem that
   * stopped it, or `null` once all of it is saved. The page's state follows the new name.
   */
  const saveEdit = async (name: string, plan: EditPlan): Promise<Problem | null> => {
    const out = await runEdit(name, plan, { target: hostTargetSet, rename: hostRename });
    // A target saved before a failed rename stays saved: the row shows it either way.
    if (out.state !== null && plan.target !== null) {
      const { ssh, port } = plan.target;
      const state = out.state;
      setProbes((all) => ({ ...all, [name]: checkedProbe(state) }));
      setWakeFailed((all) => withEntry(all, name, null));
      patchHost(name, { ssh, port });
    }
    if (!out.ok) return failureOf(out.error);
    const to = out.name;
    if (out.renamed) {
      setLoad((current) =>
        current.state === "ready"
          ? {
              ...current,
              hosts: current.hosts.map((h) =>
                h.name === name ? { ...h, name: to, aliases: [...(h.aliases ?? []), name] } : h,
              ),
            }
          : current,
      );
      setProbes((all) => renameKey(all, name, to));
      setWork((all) => renameKey(all, name, to));
      setProblems((all) => renameKey(all, name, to));
      setWakeFailed((all) => renameKey(all, name, to));
      scanLabels();
    }
    setStatus(
      out.renamed
        ? t("hosts.editRenamed", { from: name, name: to })
        : t("hosts.editTargetSaved", { name: to }),
    );
    // Closed here, in the same render as the new name: the form's own close would still name
    // the old row, and the focus would fall to the page (#1336).
    setEditing(null);
    focusAfter(`${hostTestId(to)}-edit-open`);
    return null;
  };

  /** Moves the issues with a former name's label to the machine's name now (#2551). */
  const relabel = (alias: AliasLabel) => {
    setRelabelling(alias.label);
    setRelabelProblem(null);
    hostAliasRelabel(alias.label).then(
      (out) => {
        setRelabelling(null);
        if (out.failed.length > 0) {
          setRelabelProblem({
            label: alias.label,
            problem: {
              reason: null,
              message: out.failed.map(([issue, why]) => `${issue}: ${why}`).join("\n"),
            },
          });
        } else {
          setAliasLabels((all) => all.filter((a) => a.label !== alias.label));
          setStatus(
            t("hosts.aliasRelabelled", { count: out.removed, label: `host:${alias.host}` }),
          );
        }
      },
      (err: unknown) => {
        setRelabelling(null);
        setRelabelProblem({ label: alias.label, problem: failureOf(err) });
      },
    );
  };

  const remove = (name: string) => {
    setRowWork(name, "remove");
    setRowProblem(name, null);
    hostRemove(name).then(
      () => {
        setRowWork(name, null);
        setConfirming(null);
        setWakeFailed((all) => withEntry(all, name, null));
        // The next machine's remove button, the previous one's at the end, else "Add".
        const names = load.state === "ready" ? load.hosts.map((h) => h.name) : [];
        const at = names.indexOf(name);
        const rest = names.filter((n) => n !== name);
        const near = rest[Math.min(Math.max(at, 0), rest.length - 1)];
        focusAfter(
          ...(near === undefined ? [] : [`${hostTestId(near)}-remove`]),
          `${PAGE}-add-section-toggle`,
          "settings-page-title",
        );
        setLoad((current) =>
          current.state === "ready"
            ? { ...current, hosts: current.hosts.filter((host) => host.name !== name) }
            : current,
        );
        setStatus(t("hosts.removed", { name }));
        readLeaving();
      },
      (err: unknown) => {
        setRowWork(name, null);
        setConfirming(null);
        setRowProblem(name, failureOf(err));
        focusAfter(`${hostTestId(name)}-remove`);
      },
    );
  };

  const added = (name: string) => {
    reload();
    setPrefill("");
    setStatus(t("hosts.added", { name }));
  };

  const ready = load.state === "ready" ? load : null;
  // Worker machines first, then test machines (stable: each group keeps its order).
  const listed = [...(ready?.hosts ?? [])].sort(
    (a, b) => Number(isTestMachine(a)) - Number(isTestMachine(b)),
  );
  const firstTest = listed.find((host) => isTestMachine(host))?.name;
  const checkingAny = Object.values(probes).some((p) => p.phase === "checking");
  const upkeep = (name: string) => upkeepOf(watch.orchestrator, watch.reply, name);
  // Only machines the automatic update gave up on, or with no dispatcher running.
  const outdated =
    ready?.hosts
      .map((host) => host.name)
      .filter((name) => {
        const p = probes[name];
        return (
          p !== undefined &&
          chipOf(p, upkeep(name), sleepState(dispatcher?.host_sleep?.[name])) === "mismatch" &&
          work[name] === undefined
        );
      }) ?? [];

  return (
    <Page page="hosts" title={t("hosts.title")} hint={t("hosts.hint")} onBack={onBack}>
      {entryWaitsForOrchestrator("hosts", settings.app_mode) && (
        <OrchestratorOnlyNote testId={`${PAGE}-orchestrator-only`} />
      )}
      {load.state === "loading" && (
        <EmptyState role="status" data-testid={`${PAGE}-loading`}>
          {t("hosts.loading")}
        </EmptyState>
      )}
      {load.state === "failed" && (
        <ErrorBar
          message={t("hosts.loadFailed")}
          actionLabel={t("hosts.retryLoad")}
          onAction={() => {
            retried.current = true;
            setLoad({ state: "loading" });
            reload();
          }}
          log
          testId={`${PAGE}-load-error`}
        />
      )}
      {ready !== null && (
        <>
          <LocalHostRow
            key={ready.local.name}
            local={ready.local}
            busy={localBusy}
            problem={localProblem}
            satellites={ready.hosts.map((h) => h.name)}
            coresPerWorker={ready.coresPerWorker}
            onRename={rename}
            onRemoveAlias={removeAlias}
            onMaxWorkers={(max) => {
              setMaxWorkers(LOCAL_HOST_ID, max);
            }}
            desktopTests={ready.supported}
            onDesktopUse={(use) => {
              setDesktopUse(LOCAL_HOST_ID, use);
            }}
          />
          <UnknownLabels
            labels={labels}
            canAddSatellite={ready.supported}
            confirming={labelConfirm}
            busy={labelBusy}
            problem={labelProblem}
            onAdd={addAsSatellite}
            onLocal={treatAsLocal}
            onAskRemove={(label) => {
              setLabelProblem(null);
              setLabelConfirm(label.label);
            }}
            onCancelRemove={() => {
              setLabelConfirm(null);
            }}
            onRemove={removeLabel}
          />
        </>
      )}
      {ready !== null && !ready.supported && (
        <p className="automation-failure host-unsupported" data-testid={`${PAGE}-unsupported`}>
          {t("hosts.unsupported")}
        </p>
      )}
      {ready?.supported === true && (
        <>
          <section
            className="settings-section"
            aria-labelledby={`${PAGE}-list-title`}
            data-testid={`${PAGE}-list`}
          >
            <SectionHeader
              title={t("hosts.listTitle")}
              id={`${PAGE}-list-title`}
              className="host-list__header"
            >
              <div className="host-list__actions">
                {outdated.length > 0 && (
                  <Button
                    variant="primary"
                    busy={checkingAny || updatingAll}
                    onClick={() => {
                      void updateAll(outdated, ready.appVersion);
                    }}
                    data-testid={`${PAGE}-update-all`}
                  >
                    {t("hosts.updateAll")}
                  </Button>
                )}
              </div>
            </SectionHeader>
            {outdated.length > 0 && (
              <p className="automation-section-hint" data-testid={`${PAGE}-update-hint`}>
                {t("hosts.updateAllHint", { count: outdated.length })}
              </p>
            )}
            {ready.hosts.length === 0 ? (
              <EmptyState className="automation-empty" data-testid={`${PAGE}-empty`}>
                {t("hosts.empty")}
              </EmptyState>
            ) : (
              <Card as="ul">
                {listed.map((host) => (
                  <Fragment key={host.name}>
                    {/* Test machines come last, under their own heading: no AI works there. */}
                    {host.name === firstTest && (
                      <li
                        className="automation-row host-group"
                        data-testid={`${PAGE}-test-machines`}
                      >
                        <h4 className="wizard-label">{t("hosts.testListTitle")}</h4>
                        <p className="automation-section-hint" data-testid={`${PAGE}-test-hint`}>
                          {t("hosts.testListHint")}
                        </p>
                      </li>
                    )}
                    <HostRow
                      host={host}
                      appVersion={ready.appVersion}
                      probe={probes[host.name] ?? { phase: "checking" }}
                      upkeep={upkeep(host.name)}
                      sleep={sleepState(dispatcher?.host_sleep?.[host.name])}
                      fleetSleep={dispatcher?.host_sleep?.[host.name]}
                      wakeFailed={wakeFailed[host.name] === true}
                      onWake={() => {
                        void wake(host.name);
                      }}
                      work={work[host.name] ?? null}
                      problem={problems[host.name] ?? null}
                      fault={faultText(dispatcher, host.name)}
                      signedOut={signedOutAgents(dispatcher, host.name)}
                      dispatcher={dispatcher}
                      onLoginTransfer={(agent, on) => {
                        setLoginTransfer(host.name, agent, on);
                      }}
                      onCarry={(on, prefer, off) => {
                        setCarry(host.name, on, prefer, off);
                      }}
                      onCarryRetry={sendLogins}
                      accounts={settings.accounts}
                      onCiRunnerChanged={reload}
                      confirming={confirming === host.name}
                      edit={{
                        open: editing === host.name,
                        hosts: ready.hosts,
                        local: ready.local,
                        onOpen: () => {
                          setEditing(host.name);
                        },
                        onClose: () => {
                          setEditing(null);
                          focusAfter(`${hostTestId(host.name)}-edit-open`);
                        },
                        onSave: (plan) => saveEdit(host.name, plan),
                      }}
                      aliases={aliasLabels.filter((a) => a.host === host.name)}
                      relabelling={relabelling}
                      relabelProblem={relabelProblem}
                      onRelabel={relabel}
                      coresPerWorker={ready.coresPerWorker}
                      onMaxWorkers={(max) => {
                        setMaxWorkers(host.name, max);
                      }}
                      onRole={(role) => {
                        setRole(host.name, role);
                      }}
                      onOpenWorkerAgents={openWorkerAgents}
                      onDesktopUse={(use) => {
                        setDesktopUse(host.name, use);
                      }}
                      onInstall={() => {
                        void install(host.name, ready.appVersion);
                      }}
                      onRecheck={() => {
                        setRowProblem(host.name, null);
                        refresh(host);
                      }}
                      onDesktopApproved={() => {
                        setRowProblem(host.name, null);
                        patchHost(host.name, {
                          desktop:
                            host.desktop === null
                              ? null
                              : {
                                  ...(host.desktop.version === undefined
                                    ? {}
                                    : { version: host.desktop.version }),
                                  at: host.desktop.at,
                                },
                        });
                      }}
                      onAskRemove={() => {
                        setConfirming(host.name);
                        focusAfter(`${hostTestId(host.name)}-confirm-cancel`);
                      }}
                      onCancelRemove={() => {
                        setConfirming(null);
                        focusAfter(`${hostTestId(host.name)}-remove`);
                      }}
                      onRemove={() => {
                        remove(host.name);
                      }}
                    />
                  </Fragment>
                ))}
              </Card>
            )}
          </section>
          {ready.leaving.length > 0 && (
            <section
              className="settings-section"
              aria-labelledby={`${PAGE}-leaving-title`}
              data-testid={`${PAGE}-leaving`}
            >
              <SectionHeader title={t("hosts.leavingTitle")} id={`${PAGE}-leaving-title`} />
              <Card as="ul">
                {ready.leaving.map((gone) => (
                  <li
                    key={gone.name}
                    className="automation-row"
                    data-testid={`${hostTestId(gone.name)}-leaving`}
                  >
                    <span className="list-row__text host-row__text">
                      <span className="list-row__label">{gone.name}</span>
                      <span className="settings-switch__hint">
                        {t("hosts.leavingHint", {
                          when: formatDateTime(gone.since * 1000),
                          days: CARRY_EXPIRY_DAYS,
                        })}
                      </span>
                    </span>
                  </li>
                ))}
              </Card>
            </section>
          )}
          {ready.hosts.length > 0 && <WorkerLoginCard status={dispatcher} />}
          {ready.hosts.length > 0 && <SatelliteFiles status={dispatcher} />}
          <AdvancedSection
            testId={`${PAGE}-add-section`}
            label={t("hosts.addTitle")}
            open={addOpen ?? ready.hosts.length === 0}
            onToggle={setAddOpen}
          >
            <RemoteAssistant
              key={prefill}
              hosts={ready.hosts}
              onAdded={added}
              onSaved={patchHost}
              titled={false}
              initialName={prefill}
              wantedOs={request?.os}
              localNames={[ready.local.name, ...ready.local.aliases]}
              coresPerWorker={ready.coresPerWorker}
              onOpenWorkerAgents={openWorkerAgents}
            />
          </AdvancedSection>
        </>
      )}
      {ready !== null && (
        <p className="settings-status" aria-live="polite" data-testid={`${PAGE}-status`}>
          {status}
        </p>
      )}
    </Page>
  );
}

const CHIP_TONES: Record<ReturnType<typeof chipOf>, ChipTone> = {
  online: "selected",
  mismatch: "stale",
  updating: "neutral",
  missing: "neutral",
  offline: "error",
  error: "error",
  checking: "neutral",
  sleeping: "neutral",
  waking: "neutral",
};

function StateChip({
  probe,
  chip,
  testId,
}: {
  readonly probe: Probe;
  readonly chip: ReturnType<typeof chipOf>;
  readonly testId: string;
}) {
  // The version is a detail on demand: the chip says whether the machine is current.
  const version = probe.phase === "done" ? stateVersion(probe.state) : null;
  return (
    <Chip
      tone={CHIP_TONES[chip]}
      className={`automation-chip host-chip host-chip--${chip}`}
      data-testid={`${testId}-state`}
      data-state={chip}
      aria-live="polite"
      tabIndex={-1}
      {...(version === null ? {} : { title: `Gitoodo ${version}` })}
    >
      {chip === "online" && <Icon name="check" />}
      {t(CHIP_LABELS[chip])}
    </Chip>
  );
}

/**
 * Whether the row offers "Install": Gitoodo is missing, another version or answers wrongly
 * there, or its setup is unfinished, Agent Desktop was never set up on a desktop system or its
 * last update failed. A permission that is still open is settled at the machine, not by
 * installing again; an unreachable machine cannot be installed on, and one Gitoodo updates by
 * itself needs no button (#1181).
 */
function setupNeeded(host: HostEntry, probe: Probe, upkeep: Upkeep): boolean {
  if (probe.phase === "checking") return false;
  if (probe.phase === "failed") return true;
  if (probe.phase !== "done") return false;
  const state = probe.state;
  if (state.state !== "online") return installOffered(state, upkeep);
  const hasDesktop = desktopSystem(state.os) !== null;
  const record = host.desktop;
  if (hasDesktop && record?.version === undefined) return true;
  return record?.error !== undefined && record.needs_permission !== true;
}

/** What the last automatic setup of Agent Desktop left open there (#995), if anything. */
function desktopProblem(host: HostEntry): Problem | null {
  const record = host.desktop;
  if (record?.error === undefined) return null;
  const missing = record.missing ?? [];
  if (record.needs_permission === true && missing.length > 0) {
    // Named in the app's language; the record's own text is English.
    return {
      reason: "desktop_permission",
      message: t("hosts.desktopMissing", {
        host: host.name,
        list: new Intl.ListFormat(LOCALES[lang], { type: "conjunction" }).format(
          missing.map(permissionName),
        ),
      }),
    };
  }
  return {
    reason: record.needs_permission === true ? "desktop_permission" : "desktop_update",
    message: record.error,
  };
}

function HostFacts({
  state: probed,
  testId,
}: {
  readonly state: HostState;
  readonly testId: string;
}) {
  const state = machineFacts(probed);
  if (state === null) return null;
  return (
    <dl className="automation-meta automation-meta--inline" data-testid={`${testId}-facts`}>
      <div className="automation-meta__item" data-testid={`${testId}-system`}>
        <dt>{t("hosts.factSystem")}</dt>
        <dd>{state.os}</dd>
      </div>
      <div className="automation-meta__item" data-testid={`${testId}-cores`}>
        <dt>{t("hosts.factCores")}</dt>
        <dd>{state.cores}</dd>
      </div>
      {memoryKnown(state.free_memory_mb) && (
        <div className="automation-meta__item" data-testid={`${testId}-memory`}>
          <dt>{t("hosts.factMemory")}</dt>
          <dd>{t("hosts.factMemoryValue", { mb: state.free_memory_mb })}</dd>
        </div>
      )}
      <div className="automation-meta__item" data-testid={`${testId}-workers`}>
        <dt>{t("hosts.factWorkers")}</dt>
        <dd>{state.workers}</dd>
      </div>
      {state.commit !== undefined && (
        <div className="automation-meta__item" data-testid={`${testId}-commit`}>
          <dt>{t("hosts.factCommit")}</dt>
          <dd title={state.commit}>
            <code>{state.commit.slice(0, 7)}</code>
          </dd>
        </div>
      )}
    </dl>
  );
}

/** The fault on a machine's row: the translated text, the technical reason on hover (#1466). */
function faultText(
  status: Parameters<typeof hostFault>[0],
  host: string,
): { readonly text: string; readonly detail: string } | null {
  const fault = hostFault(status, host);
  if (fault === null) return null;
  const { problem, params } = machineFaultParts(fault);
  return { text: problemText(problem, undefined, params), detail: readableReason(fault.reason) };
}

export function HostRow({
  host,
  appVersion,
  probe,
  upkeep,
  sleep,
  fleetSleep,
  wakeFailed,
  onWake,
  work,
  problem,
  fault,
  signedOut,
  dispatcher,
  onLoginTransfer,
  onCarry,
  onCarryRetry,
  accounts,
  onCiRunnerChanged,
  confirming,
  edit,
  aliases,
  relabelling,
  relabelProblem,
  onRelabel,
  coresPerWorker,
  onMaxWorkers,
  onRole,
  onOpenWorkerAgents,
  onDesktopUse,
  onInstall,
  onRecheck,
  onDesktopApproved,
  onAskRemove,
  onCancelRemove,
  onRemove,
}: {
  readonly host: HostEntry;
  /** Editing its name and SSH target (#2551). */
  readonly edit: {
    readonly open: boolean;
    readonly hosts: readonly HostEntry[];
    readonly local: LocalHost;
    readonly onOpen: () => void;
    readonly onClose: () => void;
    readonly onSave: (plan: EditPlan) => Promise<Problem | null>;
  };
  /** Its former names that open issues still carry as `host:` labels. */
  readonly aliases: readonly AliasLabel[];
  /** The former name's label being moved now, if any. */
  readonly relabelling: string | null;
  readonly relabelProblem: { readonly label: string; readonly problem: Problem } | null;
  readonly onRelabel: (alias: AliasLabel) => void;
  readonly coresPerWorker: number;
  readonly onMaxWorkers: (max: number | null) => void;
  /** Makes it a worker machine or a test machine. */
  readonly onRole: (role: HostRole) => void;
  readonly onOpenWorkerAgents: () => void;
  readonly onDesktopUse: (use: DesktopUse) => void;
  readonly appVersion: string;
  readonly probe: Probe;
  readonly upkeep: Upkeep;
  readonly sleep: SleepState | undefined;
  readonly fleetSleep?: HostSleep | undefined;
  readonly wakeFailed?: boolean | undefined;
  readonly onWake: () => void;
  readonly work: Work | null;
  readonly problem: Problem | null;
  /** Why new workers do not start there, with what to do; replaces "set up". */
  readonly fault: { readonly text: string; readonly detail: string } | null;
  /** Agents signed out there, as the dispatcher found them. */
  readonly signedOut: readonly AgentId[];
  /** The dispatcher's status: this computer's sign-ins there (#1259). */
  readonly dispatcher: DispatcherStatus | null | undefined;
  readonly onLoginTransfer: (agent: AgentId, on: boolean) => void;
  /** "Take my setup along": the switch, the credentials switched off, the carried one wins. */
  readonly onCarry: (on: boolean | null, prefer: boolean, off: readonly string[]) => void;
  /** Sends it again at once; this computer's setup is looked up again with it. */
  readonly onCarryRetry: () => void;
  /** The forge accounts a CI runner may register with. */
  readonly accounts: readonly AccountConfig[];
  /** A CI runner was installed or removed there: the list is read again. */
  readonly onCiRunnerChanged: () => void;
  readonly confirming: boolean;
  readonly onInstall: () => void;
  /** Checks it again at once (the unreachable hint's button, #1335). */
  readonly onRecheck: () => void;
  readonly onDesktopApproved: () => void;
  readonly onAskRemove: () => void;
  readonly onCancelRemove: () => void;
  readonly onRemove: () => void;
}) {
  const { name } = host;
  const testId = hostTestId(name);
  // "Checked 2 days ago" stays current while the page is open.
  const now = useNow(60_000);
  const chip = chipOf(probe, upkeep, work === "wake" ? "waking" : sleep);
  const resting = chip === "sleeping" || chip === "waking";
  const canWake = wakeOffered(chip, probe, fleetSleep, wakeFailed === true);
  const checking = !resting && probe.phase === "checking";
  const busy = work !== null || checking;
  const rescueWakeFocus = useFocusRescue(canWake, () =>
    document.querySelector<HTMLElement>(`[data-testid="${testId}-state"]`),
  );
  // Another build or version runs there and Gitoodo does not (or no longer) update it by
  // itself: the button updates it, and the problem box says what the automatic update hit.
  const outdated = chip === "mismatch";
  const shown = rowProblem({
    resting,
    outdated,
    problem,
    upkeep,
    probe,
    desktop: desktopProblem(host),
  });
  const needsInstall = !resting && setupNeeded(host, probe, upkeep);
  const setUp =
    !resting && probe.phase === "done" && probe.state.state === "online" && !needsInstall;
  // A test machine never runs an agent: no agents, sign-ins or worker count to show there.
  const test = isTestMachine(host);
  return (
    <li
      className="automation-row"
      aria-busy={busy && chip !== "waking"}
      data-testid={testId}
      data-state={chip}
    >
      <div className="automation-row__head">
        <span className="list-row__text host-row__text">
          <span className="list-row__label" data-testid={`${testId}-name`}>
            {name}
          </span>
          <span className="settings-switch__hint host-row__ssh" data-testid={`${testId}-ssh`}>
            {host.ssh}
          </span>
        </span>
        {!edit.open && (
          <button
            type="button"
            className="icon-button host-row__edit"
            aria-disabled={work !== null}
            aria-label={t("hosts.editLabel", { name })}
            title={t("hosts.edit")}
            onClick={() => {
              if (work === null) edit.onOpen();
            }}
            data-testid={`${testId}-edit-open`}
          >
            <Icon name="pencil" />
          </button>
        )}
        <StateChip probe={probe} chip={chip} testId={testId} />
      </div>
      {edit.open && (
        <HostEditForm
          host={host}
          hosts={edit.hosts}
          local={edit.local}
          testId={testId}
          onSave={edit.onSave}
          onClose={edit.onClose}
        />
      )}
      {aliases.map((alias) => (
        <AliasLabelNote
          key={alias.label}
          alias={alias}
          testId={`${testId}-alias-${hostSlug(alias.alias)}`}
          busy={relabelling === alias.label}
          problem={relabelProblem?.label === alias.label ? relabelProblem.problem : null}
          onRelabel={() => {
            onRelabel(alias);
          }}
        />
      ))}
      {!resting && probe.phase === "done" && <HostFacts state={probe.state} testId={testId} />}
      <div className="host-fields">
        <RoleField
          testId={`${testId}-role`}
          name={name}
          value={host.role ?? "worker"}
          disabled={work !== null}
          onChange={onRole}
        />
        {!test && (
          <MaxWorkersField
            testId={`${testId}-max-workers`}
            value={host.max_workers}
            auto={autoWorkers(
              probe.phase === "done" && probe.state.state === "online" ? probe.state.cores : null,
              coresPerWorker,
            )}
            coresPerWorker={coresPerWorker}
            disabled={work !== null}
            onChange={onMaxWorkers}
          />
        )}
        {host.desktop !== null && (
          <DesktopUseField
            testId={`${testId}-desktop-use`}
            name={name}
            value={host.desktop_use}
            disabled={work !== null}
            onChange={onDesktopUse}
          />
        )}
      </div>
      {!test && (
        <AgentStatusList
          testId={`${testId}-agents`}
          agents={host.checked?.agents ?? null}
          signedOut={signedOut}
          logins={hostLogins(
            dispatcher,
            name,
            host.login_transfer_off ?? [],
            work !== null,
            `${testId}-agents`,
            onLoginTransfer,
          )}
          off={host.agents_off}
          aside={
            <span className="host-agents__aside">
              {host.checked !== null && (
                <span
                  className="settings-switch__hint"
                  title={formatDateTime(host.checked.checked_at * 1000)}
                  data-testid={`${testId}-agents-checked-at`}
                >
                  {t("hosts.agentsCheckedAt", {
                    when: formatAge(Math.max(0, now - host.checked.checked_at * 1000)),
                  })}
                </span>
              )}
            </span>
          }
          onOpenWorkerAgents={onOpenWorkerAgents}
        />
      )}
      {!test && (
        <HostCarry
          testId={`${testId}-carry`}
          host={host}
          status={dispatcher?.carry?.[name]}
          disabled={work !== null}
          onSet={onCarry}
          onRetry={onCarryRetry}
        />
      )}
      <HostCiRunner
        testId={`${testId}-ci-runner`}
        host={host}
        accounts={accounts}
        disabled={work !== null}
        onChanged={onCiRunnerChanged}
      />
      {checking && (
        <p
          className="automation-section-hint host-row__progress"
          data-testid={`${testId}-checking`}
        >
          {t("hosts.checking", { name })}
        </p>
      )}
      {/* Built on the machine from this computer's source (#1435): calm, nothing to do. */}
      {chip === "updating" &&
        upkeep.kind === "auto" &&
        upkeep.building === true &&
        work === null && (
          <p
            className="automation-section-hint host-row__progress"
            data-testid={`${testId}-building`}
          >
            {upkeep.step === undefined
              ? t("hosts.buildingHint", { name })
              : t("hosts.buildingHintStep", { name, step: upkeep.step })}
          </p>
        )}
      {/* Installed already, the switch waits for the workers there (the chip says the rest). */}
      {!resting &&
        probe.phase === "done" &&
        probe.state.state === "version_mismatch" &&
        probe.state.updating === true &&
        !(upkeep.kind === "auto" && upkeep.building === true) &&
        work === null && (
          <p
            className="automation-section-hint host-row__progress"
            data-testid={`${testId}-updating`}
          >
            {probe.state.facts !== undefined && probe.state.facts.workers > 0
              ? t("hosts.updatingHintWorkers", { name, count: probe.state.facts.workers })
              : t("hosts.updatingHint", { name })}
          </p>
        )}
      {work === "install" && (
        <p
          className="automation-section-hint host-row__progress"
          data-testid={`${testId}-installing`}
        >
          {t("hosts.installing", { name })}
        </p>
      )}
      {resting && problem?.reason === "wake_failed" && work === null && (
        <p className="settings-switch__hint" role="status" title={problem.message}>
          {t("hosts.errWakeFailed")}
        </p>
      )}
      {shown !== null && work === null && !checking && (
        <ProblemNote
          problem={shown}
          testId={`${testId}-problem`}
          host={name}
          onApproved={onDesktopApproved}
          reach={{ target: host.ssh, port: host.port ?? null }}
          onRetry={onRecheck}
        />
      )}
      {fault !== null && setUp && work === null && (
        <div
          className="automation-failure host-problem"
          role="status"
          data-testid={`${testId}-fault`}
        >
          <p className="host-problem__text" title={fault.detail}>
            {fault.text}
          </p>
        </div>
      )}
      {!confirming && (
        <div className="automation-actions">
          {canWake && (
            <WakeHostButton
              busy={work !== null || chip === "waking"}
              onWake={() => {
                rescueWakeFocus();
                onWake();
              }}
              testId={testId}
            />
          )}
          {needsInstall && (
            <Button
              variant="primary"
              // Not `disabled` while it runs: focus must stay on the pressed button (#1336).
              aria-disabled={busy}
              {...(outdated
                ? {}
                : { "aria-label": t("hosts.installLabel", { version: appVersion, name }) })}
              onClick={() => {
                if (!busy) onInstall();
              }}
              data-testid={`${testId}-install`}
            >
              {outdated ? t("hosts.update") : t("hosts.install")}
            </Button>
          )}
          {setUp && fault === null && work === null && (
            <span
              className="settings-switch__hint host-row__set-up"
              data-testid={`${testId}-set-up`}
            >
              <Icon name="check" />
              {t("hosts.setUp", { version: appVersion })}
            </span>
          )}
          <button
            type="button"
            className="icon-button automation-actions__delete"
            aria-disabled={work !== null}
            aria-label={t("hosts.removeLabel", { name })}
            title={t("hosts.remove")}
            onClick={() => {
              if (work === null) onAskRemove();
            }}
            data-testid={`${testId}-remove`}
          >
            <Icon name="remove" />
          </button>
        </div>
      )}
      {confirming && (
        <div
          className="account-confirm automation-confirm"
          role="group"
          aria-label={t("hosts.confirmRemove", { name })}
          data-testid={`${testId}-confirm`}
          onKeyDown={(event) => {
            // Escape cancels the removal, not the settings around it.
            if (event.key !== "Escape") return;
            event.stopPropagation();
            if (work === null) onCancelRemove();
          }}
        >
          <span>{t("hosts.confirmRemove", { name })}</span>
          <div className="account-confirm__actions">
            <Button
              variant="secondary"
              aria-disabled={work !== null}
              onClick={() => {
                if (work === null) onCancelRemove();
              }}
              data-testid={`${testId}-confirm-cancel`}
            >
              {t("hosts.cancel")}
            </Button>
            <Button
              variant="primary"
              aria-disabled={work !== null}
              onClick={() => {
                if (work === null) onRemove();
              }}
              data-testid={`${testId}-confirm-remove`}
            >
              {t("hosts.removeConfirm")}
            </Button>
          </div>
        </div>
      )}
    </li>
  );
}
