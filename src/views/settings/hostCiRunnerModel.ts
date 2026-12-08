// The CI runner of a machine (Settings → Machines): the texts of its preview and status and the
// scope the form names (pure; `HostCiRunner.tsx` renders them).

import type { Candidates } from "../../core/api";
import type { ForgeKind } from "../../core/types";
import { t } from "../../i18n";
import type { CiRunnerPlan, CiRunnerStatus, RunnerKind, RunnerScope } from "../../core/hostsApi";

/** Only Forgejo/Gitea supports runners for the signed-in personal account. */
export function runnerOwnerOptions(result: Candidates, kind: ForgeKind) {
  return result.items
    .filter((item) => kind === "gitea" || item.source !== "account")
    .map(({ value, name }) => ({
      value,
      label: name && name !== value ? `${value} (${name})` : value,
    }));
}

export function scopeOf(target: string, wholeOwner: boolean): RunnerScope {
  return wholeOwner ? { kind: "owner", owner: target } : { kind: "repo", full_name: target };
}

/** The scope as people read it. */
export function scopeName(scope: RunnerScope): string {
  return scope.kind === "repo" ? scope.full_name : scope.owner;
}

/** The program's name (`ci_runner::RunnerKind::program`). */
export function programName(kind: RunnerKind): string {
  switch (kind) {
    case "forgejo":
      return "Forgejo Runner";
    case "gitea":
      return "Gitea Runner";
    case "github":
      return "GitHub Actions Runner";
    case "gitlab":
      return "GitLab Runner";
  }
}

/** The service line of the preview. */
export function serviceText(plan: CiRunnerPlan): string {
  const vars = { service: plan.service_name, user: plan.user };
  switch (plan.service) {
    case "launch_agent":
      return t("ciRunner.serviceLaunchAgent", vars);
    case "scheduled_task":
      return t("ciRunner.serviceTask", vars);
    case "systemd_user":
      return `${t("ciRunner.serviceSystemd", vars)}. ${t(
        plan.linger === true ? "ciRunner.lingerOn" : "ciRunner.lingerOff",
        vars,
      )}`;
  }
}

/** The rows of the preview: what is installed, from where, where, as what, for whom. */
export function previewRows(plan: CiRunnerPlan): readonly (readonly [string, string, string])[] {
  const scope = scopeName(plan.scope);
  const labels = plan.labels.join(", ");
  return [
    [
      "program",
      t("ciRunner.rowProgram"),
      t(
        plan.runner === "forgejo" && plan.service === "scheduled_task"
          ? "ciRunner.communityProgram"
          : "ciRunner.program",
        { program: plan.program, version: plan.version },
      ),
    ],
    ["source", t("ciRunner.rowSource"), plan.download_url],
    [
      "checksum",
      t("ciRunner.rowChecksum"),
      t("ciRunner.checksum", { sha: plan.sha256, url: plan.checksum_url, name: plan.host }),
    ],
    ["folder", t("ciRunner.rowFolder"), plan.install_dir],
    ["service", t("ciRunner.rowService"), serviceText(plan)],
    ["user", t("ciRunner.rowUser"), plan.user],
    [
      "registers",
      t("ciRunner.rowRegisters"),
      t(plan.scope.kind === "repo" ? "ciRunner.registersRepo" : "ciRunner.registersOwner", {
        scope,
        forge: plan.forge_url,
        runner: plan.runner_name,
      }),
    ],
    [
      "labels",
      t("ciRunner.rowLabels"),
      t(plan.run_untagged ? "ciRunner.labelsUntagged" : "ciRunner.labels", { labels }),
    ],
  ];
}

/** The status in one line. */
export function statusText(status: CiRunnerStatus): string {
  const service =
    status.service === "running"
      ? t("ciRunner.serviceRunning")
      : status.service === "stopped"
        ? t("ciRunner.serviceStopped")
        : t("ciRunner.serviceMissing");
  const forge =
    status.online === null
      ? t("ciRunner.forgeUnknown")
      : t(status.online ? "ciRunner.forgeOnline" : "ciRunner.forgeOffline");
  return t("ciRunner.statusLine", {
    service,
    registered: t(status.registered ? "ciRunner.yes" : "ciRunner.no"),
    forge,
  });
}

/** The translated text of a failure's `reason` (`ci_runner::ErrorKind`). */
export function failureText(reason: string | null, name: string): string {
  switch (reason) {
    case "unsupported":
      return t("ciRunner.errorUnsupported");
    case "checksum_missing":
      return t("ciRunner.errorChecksumMissing");
    case "checksum_mismatch":
      return t("ciRunner.errorChecksumMismatch");
    case "plan_changed":
      return t("ciRunner.errorPlanChanged");
    case "other_runner":
      return t("ciRunner.errorOtherRunner");
    case "unreachable":
      return t("ciRunner.errorUnreachable", { name });
    case "forge":
      return t("ciRunner.errorForge");
    case "register_failed":
      return t("ciRunner.errorRegister");
    case "service_failed":
      return t("ciRunner.errorService");
    case "download_failed":
      return t("ciRunner.errorDownload");
    case "machine_tool_missing":
      return t("ciRunner.errorTool");
    default:
      return t("ciRunner.failed");
  }
}
