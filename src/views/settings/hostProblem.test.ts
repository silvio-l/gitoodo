import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import { setLanguage, t } from "../../i18n";
import { ProblemNote } from "./HostParts";

const escaped = (text: string) => text.replaceAll("'", "&#x27;");

function note(reason: string, message: string): string {
  return renderToStaticMarkup(
    createElement(ProblemNote, { problem: { reason, message }, testId: "p" }),
  );
}

describe("a machine's setup problem (#995)", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("says in plain words what to do when there is no download for that system", () => {
    const url = "https://example.invalid/v0.1.0/gitoodo-x86_64-pc-windows-msvc.sha256";
    const html = note(
      "no_build",
      `no release build at ${url}; build gitoodo 0.1.0 for that system`,
    );
    expect(html).toContain(t("hosts.errNoBuild"));
    expect(html).toContain('data-testid="p-hint"');
    expect(html).toContain(escaped(t("hosts.noBuildHint")));
    // The URL stays folded away under the technical details.
    const details = html.slice(html.indexOf('data-testid="p-details"'));
    expect(html.indexOf(url)).toBeGreaterThan(html.indexOf('data-testid="p-details"'));
    expect(details).toContain(url);
  });

  it("says to install Rust once where neither a download nor a toolchain exists (#1435)", () => {
    const html = note("no_toolchain", "no Rust toolchain on hpbox");
    expect(html).toContain(t("hosts.errNoToolchain"));
    expect(html).toContain(escaped(t("hosts.noToolchainHint")));
    expect(html).not.toContain(escaped(t("hosts.noBuildHint")));
  });

  it("adds no such hint to other failures", () => {
    expect(note("download_failed", "timeout")).not.toContain(escaped(t("hosts.noBuildHint")));
  });
});

describe("an unreachable machine (#1335)", () => {
  beforeEach(() => {
    setLanguage("de");
  });

  const unreachable = (props: object) =>
    renderToStaticMarkup(
      createElement(ProblemNote, {
        problem: { reason: "unreachable", message: "satellite closed the connection" },
        testId: "p",
        ...props,
      }),
    );

  it("names the next step in German with the stored port and a check command with it", () => {
    const html = unreachable({ reach: { target: "127.0.0.1", port: 1 }, onRetry: () => undefined });
    expect(html).toContain('data-testid="p-hint"');
    expect(html).toContain("SSH-Server auf Port 1 erreichbar");
    expect(html).toContain("ssh -p 1 127.0.0.1 gitoodo --version");
    expect(html).toContain('data-testid="p-retry"');
    expect(html).toContain(t("hosts.versionRetry"));
  });

  it("leaves the port to the ssh config when none is stored, and offers no button without a retry", () => {
    const html = unreachable({ reach: { target: "me@box", port: null } });
    expect(html).toContain(t("hosts.unreachableHintNoPort"));
    expect(html).toContain("ssh me@box gitoodo --version");
    expect(html).not.toContain("-p ");
    expect(html).not.toContain('data-testid="p-retry"');
  });

  it("says the next step even where the address is not known", () => {
    expect(unreachable({})).toContain(t("hosts.unreachableHintNoPort"));
  });

  // #2538: the cause ssh named picks the step; the general hint stays for an unnamed one.
  const because = (cause: string) =>
    unreachable({
      problem: { reason: "unreachable", message: "ssh: connect to host ubu", cause },
      reach: { target: "ubu", port: 22 },
    });

  it("tells a sleeping machine to be woken up, not to install anything", () => {
    const html = because("no_answer");
    expect(html).toContain(escaped(t("hosts.unreachAsleepHint")));
    expect(html).not.toContain("SSH-Server auf Port 22");
    expect(html).not.toContain("installier");
  });

  it("names each cause its own step", () => {
    const hints = {
      name_unresolved: "hosts.unreachNameHint",
      ssh_closed: "hosts.unreachSshHint",
      login_refused: "hosts.unreachLoginHint",
      host_key_changed: "hosts.unreachHostKeyHint",
      satellite_failed: "hosts.unreachSatelliteHint",
    } as const;
    for (const [cause, key] of Object.entries(hints)) {
      expect(because(cause), cause).toContain(escaped(t(key)));
    }
    expect(because("satellite_failed")).toContain(escaped(t("hosts.errSatelliteFailed")));
  });

  it("keeps the general hint for a cause ssh did not name", () => {
    expect(because("unknown")).toContain("SSH-Server auf Port 22");
  });
});
