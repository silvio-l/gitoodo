// The checklist of the chat's `/doctor` (system check): one row per item with its state as mark
// plus text (never colour alone), the reason in plain words and the one action that fixes it.

import { useId, useState } from "react";
import {
  claudeLogin,
  desktopPermissionRequest,
  openLoginItems,
  hygieneRequest,
  installSkillPackage,
  serviceTokenGrant,
  setupInstallService,
  setupServiceAction,
  unlockKeychain,
} from "../../core/api";
import { hostDesktopPermissions } from "../../core/hostsApi";
import { formatAge, formatDateTime, t, type MessageKey } from "../../i18n";
import { useRouter } from "../../state/router";
import { useNow } from "../../state/sync";
import { Button } from "../../ui/Button";
import { KeychainGrantDialog } from "../settings/KeychainGrantDialog";
import {
  SECTIONS,
  type DoctorCheck,
  type DoctorFix,
  type DoctorItem,
  type DoctorNote,
  type DoctorReport,
  type DoctorSection,
  type DoctorState,
} from "./doctor";

const SECTION_TEXT: Readonly<Record<DoctorSection, MessageKey>> = {
  forges: "doctor.sectionForges",
  services: "doctor.sectionServices",
  worker: "doctor.sectionWorker",
};

const STATE_TEXT: Readonly<Record<DoctorState, MessageKey>> = {
  ok: "doctor.stateOk",
  attention: "doctor.stateAttention",
  problem: "doctor.stateProblem",
};

const SUMMARY_TEXT: Readonly<Record<DoctorState, MessageKey>> = {
  ok: "doctor.summaryOk",
  attention: "doctor.summaryAttention",
  problem: "doctor.summaryProblem",
};

const NOTE_TEXT: Readonly<Record<DoctorNote, MessageKey>> = {
  keychain_approval: "health.problemKeychainApproval",
  keychain_denied: "health.problemKeychainDenied",
  token_missing: "health.problemTokenMissing",
  token_rejected: "health.problemTokenRejected",
  missing_scope: "health.problemMissingScope",
  agent_login: "health.problemAgentLogin",
  agent_missing: "health.problemAgentMissing",
  network: "health.problemNetwork",
  forge_server: "health.problemForgeServer",
  delivery: "health.problemDelivery",
  rate_limited: "health.problemRateLimited",
  other: "health.problemOther",
  service_stopped: "health.problemServiceStopped",
  classifier_down: "health.problemClassifierDown",
  host_wait: "health.problemHostWait",
  disk_low: "hygiene.diskLowWorkers",
  disk_critical: "storage.diskCriticalWorkers",
  start_failed: "health.problemStartFailed",
  no_checkout: "health.problemStartFailed",
  outdated_build: "health.problemOutdatedBuild",
  host_signed_out: "health.problemHostSignedOut",
  desktop_permission: "health.problemDesktopPermission",
  desktop_session: "health.problemDesktopSession",
  step_no_model: "health.problemStepNoModel",
  step_failing: "health.problemStepFailing",
  no_accounts: "doctor.noteNoAccounts",
  synced: "doctor.noteSynced",
  not_synced: "doctor.noteNotSynced",
  forge_ok: "doctor.noteForgeOk",
  timeout: "doctor.noteTimeout",
  token_readable: "doctor.noteTokenReadable",
  token_failed: "doctor.noteTokenFailed",
  running: "doctor.noteRunning",
  stopped: "doctor.noteStopped",
  not_installed: "doctor.noteNotInstalled",
  login_items_approval: "doctor.noteLoginItemsApproval",
  versions_match: "doctor.noteVersionsMatch",
  versions_differ: "doctor.noteVersionsDiffer",
  agent_ready: "doctor.noteAgentReady",
  skill_installed: "doctor.noteSkillInstalled",
  skill_missing: "doctor.noteSkillMissing",
  not_checked: "doctor.noteNotChecked",
  step_budget: "health.problemStepBudget",
  step_stuck: "health.problemStepStuck",
};

const FIX_TEXT: Readonly<Record<DoctorFix["kind"], MessageKey>> = {
  grant_keychain: "health.actionGrantKeychain",
  unlock_keychain: "health.actionGrantKeychain",
  sign_in: "health.actionSignIn",
  claude_login: "services.loginAction",
  restart_service: "health.actionRestart",
  start_service: "health.actionStartClassifier",
  open_settings: "health.actionSettings",
  open_hosts: "health.actionHosts",
  clean_up: "hygiene.cleanUp",
  open_storage: "storage.diskOpen",
  install_service: "doctor.fixInstallService",
  reinstall_cli: "doctor.fixReinstall",
  install_skill: "doctor.fixInstallSkill",
  open_login_items: "setup.loginItemsOpen",
  request_desktop_permission: "health.actionRequestPermission",
  recheck_desktop: "health.actionRecheck",
  open_triage: "health.actionTriageLimit",
};

/** The item's title; checks about one account or agent name it. */
function title(item: DoctorItem): string {
  const subject = item.subject ?? "";
  const names: Readonly<Record<DoctorCheck, () => string>> = {
    accounts: () => t("doctor.checkAccounts"),
    app_sync: () => t("doctor.checkAppSync"),
    forge: () => (subject === "" ? t("doctor.checkForgeAll") : t("doctor.checkForge", { subject })),
    service_token: () => t("doctor.checkServiceToken", { subject }),
    classifier: () => t("health.componentClassifier"),
    dispatcher: () => t("health.componentDispatcher"),
    versions: () => t("doctor.checkVersions"),
    agent: () => t("doctor.checkAgent", { subject }),
    skill: () => t("doctor.checkSkill", { subject }),
  };
  return names[item.check]();
}

function note(item: DoctorItem): string {
  const version = item.version ?? "";
  if (item.note === "running" && version !== "") return t("doctor.noteRunningVersion", { version });
  if (item.note === "agent_ready" && version !== "") {
    return t("doctor.noteAgentReadyVersion", { version });
  }
  if (item.note === "versions_match" || item.note === "versions_differ") {
    return t(NOTE_TEXT[item.note], { version });
  }
  return t(NOTE_TEXT[item.note]);
}

/** State mark: teal check, open ring, ink "!"; the state is also spelled out for readers. */
function StateMark({ state }: { readonly state: DoctorState }) {
  return (
    <span className={`chat-doctor__mark chat-doctor__mark--${state}`} aria-hidden="true">
      {state === "ok" && (
        <svg viewBox="0 0 16 16" width="12" height="12">
          <path d="M3.5 8.5l3 3 6-7" />
        </svg>
      )}
      {state === "problem" && "!"}
    </span>
  );
}

type FixStatus = "busy" | "done" | "failed";

function ItemRow({
  item,
  status,
  onFix,
}: {
  readonly item: DoctorItem;
  readonly status: FixStatus | undefined;
  readonly onFix: (item: DoctorItem, fix: DoctorFix) => void;
}) {
  const nameId = useId();
  const { fix } = item;
  return (
    <li
      className={`chat-doctor__item chat-doctor__item--${item.state}`}
      aria-labelledby={nameId}
      data-testid={`chat-doctor-item-${item.id}`}
      data-state={item.state}
    >
      <StateMark state={item.state} />
      <div className="chat-doctor__body">
        <p className="chat-doctor__name" id={nameId}>
          {title(item)}
          <span className="visually-hidden">: {t(STATE_TEXT[item.state])}</span>
        </p>
        <p className="chat-doctor__note">{note(item)}</p>
        {status !== undefined && (
          <p
            className="chat-doctor__fix-note"
            role="status"
            data-testid={`chat-doctor-fix-note-${item.id}`}
          >
            {t(
              status === "busy"
                ? "doctor.fixBusy"
                : status === "done"
                  ? "doctor.fixDone"
                  : "health.actionFailed",
            )}
          </p>
        )}
      </div>
      {fix !== null && item.state !== "ok" && (
        <Button
          variant="secondary"
          className="chat-doctor__fix"
          busy={status === "busy"}
          disabled={status === "done"}
          aria-busy={status === "busy"}
          aria-describedby={nameId}
          onClick={() => {
            onFix(item, fix);
          }}
          data-testid={`chat-doctor-fix-${item.id}`}
        >
          {t(FIX_TEXT[fix.kind])}
        </Button>
      )}
    </li>
  );
}

export function ChatDoctor({
  entryKey,
  report,
  onRecheck,
}: {
  readonly entryKey: number;
  readonly report: DoctorReport | null;
  readonly onRecheck: () => void;
}) {
  const headId = useId();
  const now = useNow();
  const { openSettings, openRenew, openHosts, openStorage } = useRouter();
  // Keyed by the report time, so a new check starts without old fix notes.
  const [fixes, setFixes] = useState<Readonly<Record<string, FixStatus>>>({});
  const [explaining, setExplaining] = useState<{
    readonly item: DoctorItem;
    readonly fix: Extract<DoctorFix, { kind: "grant_keychain" | "unlock_keychain" }>;
  } | null>(null);
  const stamp = report === null ? "" : String(report.at);
  const mark = (item: DoctorItem, status: FixStatus) => {
    setFixes((prev) => ({ ...prev, [`${stamp}:${item.id}`]: status }));
  };

  const run = (item: DoctorItem, work: Promise<unknown>) => {
    mark(item, "busy");
    work.then(
      () => {
        mark(item, "done");
        onRecheck();
      },
      () => {
        mark(item, "failed");
      },
    );
  };

  const onFix = (item: DoctorItem, fix: DoctorFix) => {
    switch (fix.kind) {
      case "sign_in":
        openRenew(fix.account);
        return;
      case "open_settings":
        openSettings();
        return;
      case "open_hosts":
        openHosts();
        return;
      case "open_storage":
        openStorage();
        return;
      case "grant_keychain":
      case "unlock_keychain":
        // Explain the coming prompt first; the dialog continues with the read.
        setExplaining({ item, fix });
        return;
      case "claude_login":
        run(item, claudeLogin());
        return;
      case "open_login_items":
        run(item, openLoginItems());
        return;
      case "clean_up":
        run(item, hygieneRequest("reconcile"));
        return;
      case "restart_service":
        run(item, setupServiceAction(fix.service, "restart"));
        return;
      case "start_service":
        run(item, setupServiceAction(fix.service, "start"));
        return;
      case "install_service":
        run(item, setupServiceAction(fix.service, "install"));
        return;
      case "reinstall_cli":
        run(item, setupInstallService());
        return;
      case "install_skill":
        run(item, installSkillPackage(fix.target, "questions"));
        return;
      case "request_desktop_permission":
        run(
          item,
          fix.host === null
            ? desktopPermissionRequest(fix.permission)
            : hostDesktopPermissions(fix.host, true),
        );
        return;
      case "recheck_desktop":
        // The check there repairs Gitoodo's leftovers; still failing, it stays a problem.
        run(
          item,
          hostDesktopPermissions(fix.host, false).then((permissions) => {
            if (permissions.some((p) => p.name !== "automation" && p.state !== "granted")) {
              throw new Error("desktop still down");
            }
          }),
        );
        return;
    }
  };

  const key = String(entryKey);
  return (
    <li
      className="chat-doctor"
      aria-labelledby={headId}
      aria-busy={report === null}
      data-testid={`chat-doctor-${key}`}
    >
      <div className="chat-doctor__head">
        <div className="chat-doctor__heading">
          <span className="chat-doctor__eyebrow" id={headId}>
            {t("doctor.title")}
          </span>
          {report === null ? (
            <p
              className="chat-doctor__summary chat-doctor__summary--running"
              role="status"
              data-testid={`chat-doctor-running-${key}`}
            >
              <span className="chat__dots" aria-hidden="true">
                <span />
                <span />
                <span />
              </span>
              {t("doctor.running")}
            </p>
          ) : (
            <p className="chat-doctor__summary" data-testid={`chat-doctor-summary-${key}`}>
              <StateMark state={report.overall} />
              {t(SUMMARY_TEXT[report.overall])}
            </p>
          )}
        </div>
        <Button
          variant="secondary"
          className="chat-doctor__recheck"
          disabled={report === null}
          onClick={onRecheck}
          data-testid={`chat-doctor-recheck-${key}`}
        >
          {t("doctor.recheck")}
        </Button>
      </div>
      {report !== null && (
        <>
          <p className="chat-doctor__counts">
            <span className="chat-doctor__count">
              {t("doctor.countOk", { count: report.counts.ok })}
            </span>
            <span className="chat-doctor__count">
              {t("doctor.countAttention", { count: report.counts.attention })}
            </span>
            <span className="chat-doctor__count">
              {t("doctor.countProblem", { count: report.counts.problem })}
            </span>
            <time
              className="chat-doctor__time"
              dateTime={new Date(report.at).toISOString()}
              title={formatDateTime(report.at)}
            >
              {t("doctor.checkedAt", { age: formatAge(Math.max(0, now - report.at)) })}
            </time>
          </p>
          {SECTIONS.map((section) => {
            const items = report.items.filter((i) => i.section === section);
            if (items.length === 0) return null;
            const sectionId = `${headId}-${section}`;
            return (
              <section
                key={section}
                className="chat-doctor__section"
                aria-labelledby={sectionId}
                data-testid={`chat-doctor-section-${section}`}
              >
                <h3 className="chat-doctor__section-title" id={sectionId}>
                  {t(SECTION_TEXT[section])}
                </h3>
                <ul className="chat-doctor__items" aria-label={t("doctor.itemsLabel")}>
                  {items.map((item) => (
                    <ItemRow
                      key={item.id}
                      item={item}
                      status={fixes[`${stamp}:${item.id}`]}
                      onFix={onFix}
                    />
                  ))}
                </ul>
              </section>
            );
          })}
        </>
      )}
      {explaining !== null && (
        <KeychainGrantDialog
          testId="chat-doctor-keychain-explain"
          accountName={explaining.item.subject ?? explaining.fix.account}
          onCancel={() => {
            setExplaining(null);
          }}
          onContinue={() => {
            const { item, fix } = explaining;
            setExplaining(null);
            run(
              item,
              fix.kind === "unlock_keychain"
                ? unlockKeychain(fix.account)
                : serviceTokenGrant(fix.account),
            );
          }}
        />
      )}
    </li>
  );
}
