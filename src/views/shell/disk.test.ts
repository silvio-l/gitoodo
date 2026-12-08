import { describe, expect, it } from "vitest";
import type {
  DiskAttention,
  DiskLevel,
  DiskReport,
  DiskVolume,
  DispatcherStatus,
} from "../../core/types";
import { setLanguage } from "../../i18n";
import { diskAlert, diskBody, diskNeedsYou, diskNotice, diskTitle, type DiskAlert } from "./disk";

const GB = 1_000_000_000;

function volume(
  level: DiskLevel,
  free: number | null,
  extra: Partial<DiskVolume> = {},
): DiskVolume {
  return {
    roles: ["worktrees"],
    path: "/w",
    free_bytes: free,
    total_bytes: 500 * GB,
    low_bytes: 10 * GB,
    critical_bytes: 2 * GB,
    level,
    free_up_bytes: level === "ok" ? 0 : 12 * GB - (free ?? 0),
    ...extra,
  };
}

function report(level: DiskLevel, volumes: DiskVolume[], paused = 0): DiskReport {
  return { level, volumes, paused };
}

function status(extra: Partial<DispatcherStatus>): DispatcherStatus {
  return extra as DispatcherStatus;
}

describe("the disk warning (#970)", () => {
  it.each([
    ["local", undefined, "backupd"],
    ["mini", "acc/example/whispaste-api#189", "mysqld"],
  ] as const)(
    "names the process holding deleted files on %s after cleanup",
    (host, issue, process) => {
      setLanguage("en");
      const disk = {
        ...report("low", [volume("low", 6 * GB)]),
        cleanup: { running: false, done_for: "low" as const, at: 1, freed_bytes: 0 },
      };
      const onHost = (report: DiskReport) =>
        status(host === "local" ? { disk: report } : { disk_hosts: { mini: report } });
      const findings = {
        [host]: [{ pid: 1234, process, bytes: 230 * GB, ...(issue ? { issue } : {}) }],
        other: [{ pid: 4321, process: "other-process", bytes: 300 * GB }],
      };
      const body = (unlinked_files: typeof findings | undefined, report: DiskReport = disk) => {
        const alert = diskAlert(onHost(report), unlinked_files ? { unlinked_files } : undefined);
        if (alert === null) throw new Error("no disk warning");
        return diskBody(alert);
      };
      expect(body(undefined)).not.toContain("deleted files");
      expect(body(findings, { ...disk, attention: "info" })).not.toContain("deleted files");
      expect(
        body(findings, { ...disk, cleanup: { ...disk.cleanup, running: true } }),
      ).not.toContain("deleted files");
      const warning = body(findings).replace(/\u00a0/g, " ");
      expect(warning).toContain("230 GB in deleted files");
      expect(warning).toContain(`${process} (PID 1234)`);
      expect(warning).toContain(
        issue ? "Stop worker example/whispaste-api #189" : "Stop the process",
      );
      expect(warning).not.toContain("other-process");
    },
  );

  it("says nothing while every disk is fine or unread", () => {
    expect(diskAlert(null)).toBeNull();
    expect(diskAlert(status({ disk: report("ok", [volume("ok", 80 * GB)]) }))).toBeNull();
    // A missing drive or a failed reading counts as fine; the dispatcher said so.
    expect(diskAlert(status({ disk: report("ok", [volume("ok", null)]) }))).toBeNull();
  });

  it("names the fullest volume at the worst level and what to free", () => {
    const alert = diskAlert(
      status({
        disk: report("low", [
          volume("ok", 80 * GB, { roles: ["app_data"] }),
          volume("low", 6 * GB),
          volume("low", 8 * GB),
        ]),
      }),
    );
    expect(alert).toEqual({
      level: "low",
      attention: "warn",
      host: null,
      freeBytes: 6 * GB,
      freeUpBytes: 6 * GB,
      paused: 0,
    });
  });

  it("prefers a worse worker machine, else this computer", () => {
    const local = report("low", [volume("low", 6 * GB)]);
    const critical = report("critical", [volume("critical", GB)], 2);
    expect(diskAlert(status({ disk: local, disk_hosts: { mini: critical } }))?.host).toBe("mini");
    expect(diskAlert(status({ disk: local, disk_hosts: { mini: local } }))?.host).toBeNull();
    expect(
      diskAlert(status({ disk: report("ok", []), disk_hosts: { zeta: local, alpha: local } }))
        ?.host,
    ).toBe("alpha");
  });

  it("still warns for an older dispatcher that only says the disk is low", () => {
    expect(diskAlert(status({ disk_low: true }))?.level).toBe("low");
  });

  it("announces once, again when it gets worse or after it was fine", () => {
    const low = { level: "low" } as DiskAlert;
    const critical = { level: "critical" } as DiskAlert;
    let state: DiskLevel = "ok";
    const step = (alert: DiskAlert | null) => {
      const next = diskNotice(alert, state);
      state = next.announced;
      return next.notify;
    };
    expect(step(low)).toBe(true);
    expect(step(low)).toBe(false);
    expect(step(critical)).toBe(true);
    // Back to low within the margin: no new notice.
    expect(step(low)).toBe(false);
    expect(step(critical)).toBe(false);
    // Recovered, then low again: a new notice.
    expect(step(null)).toBe(false);
    expect(step(low)).toBe(true);
  });

  it("waits for Gitoodo's own clean-up before it announces a low disk", () => {
    const cleanup = (running: boolean, done_for: DiskLevel, freed_bytes = 0) => ({
      running,
      done_for,
      at: 100,
      freed_bytes,
    });
    const low = (c: ReturnType<typeof cleanup>) =>
      diskAlert(status({ disk: { ...report("low", [volume("low", 9 * GB)]), cleanup: c } }));
    // Owed or running: the alert says so, nothing is posted, and the level stays unannounced.
    expect(low(cleanup(false, "ok"))?.cleaning).toBe(true);
    expect(low(cleanup(true, "ok"))?.cleaning).toBe(true);
    expect(diskNotice(low(cleanup(true, "ok")), "ok")).toEqual({ notify: false, announced: "ok" });
    // Done for this level and still low: announced once, with what it freed.
    const settled = low(cleanup(false, "low", 4 * GB));
    expect(settled?.cleaning).toBe(false);
    expect(settled?.freedBytes).toBe(4 * GB);
    expect(diskNotice(settled, "ok")).toEqual({ notify: true, announced: "low" });
    // Worse: a new pass first.
    const critical = diskAlert(
      status({
        disk: { ...report("critical", [volume("critical", GB)]), cleanup: cleanup(false, "low") },
      }),
    );
    expect(diskNotice(critical, "low").notify).toBe(false);
    // If the pass frees enough, the dispatcher reads "ok": no alert, no notice at all.
    expect(
      diskAlert(
        status({
          disk: { ...report("ok", [volume("ok", 30 * GB)]), cleanup: cleanup(false, "ok", 9 * GB) },
        }),
      ),
    ).toBeNull();
    // A worker machine's report never waits for this computer's clean-up.
    const host = diskAlert(
      status({
        disk: { ...report("ok", []), cleanup: cleanup(true, "ok") },
        disk_hosts: { mini: report("low", [volume("low", 6 * GB)]) },
      }),
    );
    expect(host?.host).toBe("mini");
    expect(host?.cleaning).toBeUndefined();
  });

  it("lets a worker machine clean up by itself before it asks the user (#1675)", () => {
    setLanguage("de");
    const cleanup = (running: boolean, done_for: DiskLevel, freed_bytes = 0) => ({
      running,
      done_for,
      at: 100,
      freed_bytes,
    });
    const mini = (level: DiskLevel, c?: ReturnType<typeof cleanup>): DiskAlert => {
      const alert = diskAlert(
        status({
          disk: report("ok", []),
          disk_hosts: {
            mini: {
              ...report(level, [volume(level, level === "critical" ? GB : 9 * GB)], 1),
              ...(c ? { cleanup: c } : {}),
            },
          },
        }),
      );
      if (alert === null) throw new Error("no alert for mini");
      return alert;
    };
    // Running or owed: the machine cleans up, nothing is posted and no errand is asked for.
    const cleaning = mini("low", cleanup(true, "ok"));
    expect(cleaning.cleaning).toBe(true);
    expect(diskNotice(cleaning, "ok")).toEqual({ notify: false, announced: "ok" });
    // It copes: a calm line, no errand.
    expect(cleaning.attention).toBe("info");
    expect(diskNeedsYou(cleaning)).toBe(false);
    expect(diskTitle(cleaning)).toBe("mini räumt automatisch auf");
    expect(diskBody(cleaning).replace(/\u00a0/g, " ")).toMatch(
      /^Auf mini sind noch 9 .* Du musst nichts tun\.$/,
    );
    // Settled and still low: what it freed, then what is left to do there, announced once.
    const freed = mini("low", cleanup(false, "low", 4.2 * GB));
    expect(freed.cleaning).toBe(false);
    expect(diskNotice(freed, "ok")).toEqual({ notify: true, announced: "low" });
    expect(diskBody(freed)).toMatch(
      /^mini hat Build-Ausgabe .* freigegeben\. Auf mini sind noch 9/,
    );
    setLanguage("en");
    expect(diskBody(freed).replace(/\u00a0/g, " ")).toBe(
      "mini removed build output of ended and waiting runs, caches and old temporary files, freeing 4.2 GB. mini has 9 GB left. Free up 3 GB there, for example by deleting build folders, and it takes workers again.",
    );
    expect(diskBody(mini("critical", cleanup(false, "critical")))).toMatch(
      /^mini checked the build output .*; 1 worker is paused\. Free up/,
    );
    // Worse than the pass was for: a new pass first.
    expect(mini("critical", cleanup(false, "low", GB)).cleaning).toBe(true);
    // An older worker machine says nothing about a clean-up: the errand right away.
    const older = mini("low");
    expect(older.cleaning).toBeUndefined();
    expect(diskBody(older)).toMatch(/^mini has 9 GB left\. Free up/);
  });

  it("points to a worker machine's suggestions (#1680)", () => {
    setLanguage("en");
    const offer = (id: string, bytes: number) => ({
      id,
      kind: "build_elsewhere",
      path: `C:\\Users\\me\\${id}\\target`,
      bytes,
      complete: true,
    });
    const hp = (suggestions: ReturnType<typeof offer>[]) =>
      diskAlert(
        status({
          disk_hosts: {
            hpbox: {
              ...report("low", [volume("low", 9 * GB)]),
              cleanup: { running: false, done_for: "low", at: 1, freed_bytes: 0 },
              suggestions,
            },
          },
        }),
      );
    const alert = hp([offer("w1162", 11 * GB), offer("gitoodo", 31 * GB)]);
    if (alert === null) throw new Error("no alert for hpbox");
    expect(alert.offerBytes).toBe(42 * GB);
    expect(diskBody(alert).replace(/\u00a0/g, " ")).toMatch(
      /none of it could be removed just now\. hpbox has 9 GB left\. .* hpbox holds 42 GB of build output of other projects that can go once you confirm it; you find it under Storage\.$/,
    );
    expect(diskBody(alert, true).replace(/\u00a0/g, " ")).toMatch(
      /Below are 42 GB of build output of other projects on hpbox that you can remove\.$/,
    );
    // Without suggestions (an older worker machine) the text stays as it was.
    const plain = hp([]);
    expect(plain?.offerBytes).toBeUndefined();
    if (plain !== null) expect(diskBody(plain)).not.toContain("confirm");
  });

  it("tells what happens and what to do", () => {
    setLanguage("en");
    const alert: DiskAlert = {
      level: "critical",
      attention: "critical",
      host: null,
      freeBytes: GB,
      freeUpBytes: 2 * GB,
      paused: 2,
    };
    expect(diskTitle(alert)).toBe("Disk almost full");
    expect(diskBody(alert)).toContain("2 workers are paused");
    // Never an errand Gitoodo does itself: no "remove build output under Settings".
    expect(diskBody(alert)).not.toContain("Settings");
    expect(diskBody(alert)).not.toMatch(/remove build output/i);
    // What the user can do: the user's own repositories, never removed without them (#1418).
    expect(diskBody(alert)).toContain("open Storage");
    expect(diskBody(alert)).toContain("your repositories' build output");
    expect(diskBody({ ...alert, paused: 0 })).toContain("Nothing starts");
    // After Gitoodo's clean-up: what it did and freed, or what it checked (#1418).
    expect(diskBody({ ...alert, level: "low", freedBytes: 4.2 * GB, cleaning: false })).toBe(
      "Gitoodo removed build output of ended and waiting runs, caches and old temporary files, freeing 4.2 GB. 1 GB left. New workers wait until 2 GB more are free. Running workers clean up their own build output. To free more space, open Storage, for example to remove your repositories' build output.",
    );
    expect(diskBody({ ...alert, freedBytes: 0, cleaning: false })).toContain(
      "Gitoodo checked the build output of ended and waiting runs",
    );
    expect(diskBody({ ...alert, cleaning: true })).toContain("Gitoodo is removing build output");
    const remote = { ...alert, host: "mini" };
    expect(diskTitle(remote)).toBe("mini: disk almost full");
    expect(diskBody(remote)).toContain("Free up");
    expect(diskBody({ ...alert, freeBytes: null })).toContain("?");
    // On Settings › Storage the button is the action; the text does not send the user there.
    expect(diskBody(alert, true)).not.toContain("Settings");
  });

  describe("warns only when the person must or can act", () => {
    const cleanup = (extra: Partial<NonNullable<DiskReport["cleanup"]>> = {}) => ({
      running: false,
      done_for: "low" as const,
      at: 1_000,
      freed_bytes: 0,
      ...extra,
    });
    const local = (
      level: DiskLevel,
      attention: DiskAttention,
      c = cleanup(),
      paused = 0,
    ): DiskAlert => {
      const alert = diskAlert(
        status({
          disk: {
            ...report(level, [volume(level, level === "critical" ? GB : 9 * GB)], paused),
            cleanup: c,
            attention,
          },
        }),
      );
      if (alert === null) throw new Error("no alert");
      return alert;
    };

    it("the clean-up copes: no chip, no notification, no warning, a calm line", () => {
      setLanguage("de");
      const copes = local("low", "info", cleanup({ freed_bytes: 8 * GB }));
      expect(copes.attention).toBe("info");
      expect(diskNeedsYou(copes)).toBe(false);
      expect(diskNotice(copes, "ok")).toEqual({ notify: false, announced: "ok" });
      expect(diskTitle(copes)).toBe("Gitoodo räumt automatisch auf");
      const body = diskBody(copes, true, 1_000_000 + 120_000).replace(/\u00a0/g, " ");
      expect(body).toMatch(
        /^Noch 9 GB frei\. Gitoodo schafft selbst Platz; neue Worker starten wieder, sobald 3 GB mehr frei sind\. Du musst nichts tun\./,
      );
      // What the last pass freed, with its age; never "Wenig Speicherplatz".
      expect(body).toMatch(/Letzter Durchlauf .*2 Min\.: 8 GB freigegeben\.$/);
      expect(body).not.toContain("Wenig");
      // While a pass runs, no last pass is named.
      const running = local("low", "info", cleanup({ running: true, done_for: "ok", at: 0 }));
      expect(diskBody(running)).not.toContain("Letzter Durchlauf");
    });

    it("stuck below the level after the clean-up did all it may: a warning", () => {
      setLanguage("de");
      const stuck = local("low", "warn");
      expect(diskNeedsYou(stuck)).toBe(true);
      expect(diskNotice(stuck, "ok")).toEqual({ notify: true, announced: "low" });
      expect(diskTitle(stuck)).toBe("Wenig Speicherplatz");
      expect(diskBody(stuck, true)).toContain("nichts davon ließ sich gerade entfernen");
    });

    it("a failed clean-up warns and says so", () => {
      setLanguage("en");
      const failed = local("low", "warn", cleanup({ failed: true }));
      expect(diskNeedsYou(failed)).toBe(true);
      expect(diskBody(failed, true)).toMatch(/^The automatic cleanup failed and freed nothing\. /);
    });

    it("work stopped for lack of space: critical", () => {
      setLanguage("en");
      const stopped = local("critical", "critical", cleanup({ done_for: "critical" }), 2);
      expect(stopped.attention).toBe("critical");
      expect(diskNeedsYou(stopped)).toBe(true);
      expect(diskTitle(stopped)).toBe("Disk almost full");
      expect(diskNotice(stopped, "ok").notify).toBe(true);
    });

    it("a worker machine that needs the person wins over this computer that copes", () => {
      const alert = diskAlert(
        status({
          disk: {
            ...report("low", [volume("low", 16 * GB)]),
            cleanup: cleanup(),
            attention: "info",
          },
          disk_hosts: {
            mini: {
              ...report("low", [volume("low", 9 * GB)]),
              cleanup: cleanup(),
              attention: "warn",
            },
          },
        }),
      );
      expect(alert?.host).toBe("mini");
      expect(diskNeedsYou(alert)).toBe(true);
    });
  });
});
