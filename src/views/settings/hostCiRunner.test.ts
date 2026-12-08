import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { CiRunnerPlan, CiRunnerStatus, HostEntry } from "../../core/hostsApi";
import { CiRunnerPreview, HostCiRunner } from "./HostCiRunner";
import {
  failureText,
  runnerOwnerOptions,
  previewRows,
  scopeOf,
  serviceText,
  statusText,
} from "./hostCiRunnerModel";

const host = (patch: Partial<HostEntry> = {}): HostEntry => ({
  name: "lab",
  ssh: "tester@lab",
  max_workers: null,
  agents_off: [],
  checked: null,
  desktop: null,
  desktop_use: { mode: "off" },
  ...patch,
});

const plan = (patch: Partial<CiRunnerPlan> = {}): CiRunnerPlan => ({
  host: "lab",
  account: "acc",
  runner: "forgejo",
  program: "Forgejo Runner",
  version: "13.3.0",
  download_url:
    "https://code.forgejo.org/forgejo/runner/releases/download/v13.3.0/forgejo-runner-13.3.0-linux-amd64",
  release_page: "https://code.forgejo.org/forgejo/runner/releases/tag/v13.3.0",
  checksum_url:
    "https://code.forgejo.org/forgejo/runner/releases/download/v13.3.0/forgejo-runner-13.3.0-linux-amd64.sha256",
  sha256: "a".repeat(64),
  system: "linux-x64",
  user: "tester",
  install_dir: "/home/tester/.local/share/gitoodo-ci-runner",
  service: "systemd_user",
  service_name: "gitoodo-ci-runner.service",
  service_file: "/home/tester/.config/systemd/user/gitoodo-ci-runner.service",
  linger: false,
  scope: { kind: "repo", full_name: "team/app" },
  forge_url: "https://forge.example",
  runner_name: "gitoodo-lab",
  labels: ["gitoodo-gate", "linux-x64"],
  run_untagged: false,
  existing: null,
  ...patch,
});

function render(entry: HostEntry): string {
  return renderToStaticMarkup(
    createElement(HostCiRunner, {
      testId: "ci",
      host: entry,
      accounts: [
        {
          id: "acc",
          kind: "gitea",
          label: "Forge",
          base_url: "https://forge.example",
          login: "me",
        },
      ],
      disabled: false,
      onChanged: () => undefined,
    }),
  );
}

describe("a machine's CI runner", () => {
  it("is off by default and offers only to set it up", () => {
    const html = render(host());
    expect(html).toContain('data-testid="ci-off"');
    expect(html).toContain("Off. Only when you set it up here explicitly");
    expect(html).toContain('data-testid="ci-setup"');
    expect(html).toContain("Set up as CI runner…");
    expect(html).not.toContain('data-testid="ci-remove"');
    expect(html).not.toContain('data-testid="ci-preview"');
  });

  it("shows a runner that is set up, with status and removal", () => {
    const html = render(
      host({
        ci_runner: {
          account: "acc",
          runner: "forgejo",
          scope: { kind: "owner", owner: "team" },
          name: "gitoodo-lab",
          labels: ["gitoodo-gate", "linux-x64"],
          version: "13.3.0",
          forge_id: 7,
        },
      }),
    );
    expect(html).toContain("Forgejo Runner 13.3.0 for team");
    expect(html).toContain("Labels: gitoodo-gate, linux-x64");
    expect(html).toContain('data-testid="ci-check"');
    expect(html).toContain('data-testid="ci-remove"');
    expect(html).not.toContain('data-testid="ci-setup"');
  });

  it("previews everything before anything is installed", () => {
    const html = renderToStaticMarkup(
      createElement(CiRunnerPreview, { testId: "ci", plan: plan() }),
    );
    for (const text of [
      "What happens on lab",
      "Forgejo Runner 13.3.0, the forge&#x27;s official runner",
      "forgejo-runner-13.3.0-linux-amd64",
      "a".repeat(64),
      ".sha256",
      "checks the download against it before anything is installed",
      "/home/tester/.local/share/gitoodo-ci-runner",
      "systemd user service gitoodo-ci-runner.service",
      "lingering",
      "tester",
      "Repository team/app on https://forge.example, as “gitoodo-lab”",
      "gitoodo-gate, linux-x64; jobs run directly on the machine, without containers",
      "Jobs run code on this machine",
      "including jobs from pull requests",
      "unregisters the runner at the forge",
    ]) {
      expect(html).toContain(text);
    }
    expect(html).not.toContain('data-testid="ci-existing"');
  });

  it("names the service of each system and an existing runner", () => {
    expect(
      serviceText(plan({ service: "launch_agent", service_name: "x.ci-runner", linger: null })),
    ).toBe("LaunchAgent x.ci-runner, runs while tester is signed in");
    expect(
      serviceText(plan({ service: "scheduled_task", service_name: "Gitoodo CI runner" })),
    ).toBe(
      "Scheduled task “Gitoodo CI runner”, starts when tester signs in and runs while tester is signed in",
    );
    expect(serviceText(plan({ linger: true }))).toContain("Runs from start-up");
    const owner = previewRows(
      plan({ scope: { kind: "owner", owner: "team" }, run_untagged: true }),
    );
    expect(owner.find(([k]) => k === "registers")?.[2]).toContain(
      "every repository of this owner may use it",
    );
    expect(owner.find(([k]) => k === "labels")?.[2]).toContain("jobs without tags");
    const again = renderToStaticMarkup(
      createElement(CiRunnerPreview, {
        testId: "ci",
        plan: plan({
          existing: {
            account: "acc",
            runner: "forgejo",
            scope: { kind: "repo", full_name: "team/app" },
            name: "gitoodo-lab",
            labels: [],
            version: "13.2.0",
          },
        }),
      }),
    );
    expect(again).toContain("Already set up as Forgejo Runner 13.2.0 for team/app");
  });

  it("identifies the community distributor in the Forgejo Windows preview", () => {
    const rows = previewRows(plan({ service: "scheduled_task", system: "windows-x64" }));
    expect(rows.find(([key]) => key === "program")?.[2]).toContain(
      "Windows community build by Crown0815",
    );
  });

  it("reads the form's scope", () => {
    expect(scopeOf("team/app", false)).toEqual({ kind: "repo", full_name: "team/app" });
    expect(scopeOf("team", true)).toEqual({ kind: "owner", owner: "team" });
    expect(scopeOf("group/sub", true)).toEqual({ kind: "owner", owner: "group/sub" });
  });

  it("offers the signed-in user for Forgejo and organizations across forges", () => {
    const common = { avatar_url: null, color: null, name: null };
    const owners = {
      items: [
        { ...common, source: "account" as const, value: "me" },
        { ...common, source: "forge" as const, value: "group/sub", name: "Team" },
      ],
      limited: [],
      missing_scope: null,
    };
    const group = { value: "group/sub", label: "group/sub (Team)" };
    expect(runnerOwnerOptions(owners, "gitea")).toEqual([{ value: "me", label: "me" }, group]);
    expect(runnerOwnerOptions(owners, "github")).toEqual([group]);
    expect(runnerOwnerOptions(owners, "gitlab")).toEqual([group]);
  });

  it("words status and failures", () => {
    const status: CiRunnerStatus = {
      config: {
        account: "acc",
        runner: "gitea",
        scope: { kind: "repo", full_name: "team/app" },
        name: "gitoodo-lab",
        labels: [],
        version: "6.1.0",
      },
      program: "Gitea Runner",
      install_dir: "/x",
      version: "6.1.0",
      registered: true,
      service: "running",
      linger: true,
      online: null,
    };
    expect(statusText(status)).toBe("Service: running · Registered: yes · Forge: not asked");
    expect(statusText({ ...status, service: "missing", registered: false, online: true })).toBe(
      "Service: missing · Registered: no · Forge: online",
    );
    expect(failureText("checksum_mismatch", "lab")).toContain("nothing was installed");
    expect(failureText("unreachable", "lab")).toBe("lab does not answer over SSH.");
    expect(failureText(null, "lab")).toBe("That did not work.");
  });
});
