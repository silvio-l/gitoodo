// Agent Desktop and the skills in the browser demo (#995): this computer has it installed, but
// after an update macOS no longer applies the service's Accessibility grant and a worker was
// refused (#1451, #1452); the demo worker computer waits for its person's approval until asked.
// The Windows worker computer `winpc` has a session that starts no programs even after Gitoodo's
// own repair: "Asked of me" shows its recovery steps until "Check again" (the person followed
// them) finds it working.

import type {
  DesktopPermission,
  DesktopStatus,
  MachineAccess,
  SkillFolder,
  SkillsOverview,
} from "../../core/api";
import type { DesktopRecord, DesktopUse } from "../../core/hostsApi";
import type { CommandArgs } from "../platform";

const VERSION = "0.4.2";
const granted = new Set<string>(["screen_recording"]);
const approved = new Set<string>();
/** The Windows demo computer whose session hung; working again after its first re-check. */
const STUCK_HOST = "winpc";
let stuck = true;

function localPermissions(): DesktopPermission[] {
  return [
    { name: "accessibility", state: granted.has("accessibility") ? "granted" : "denied" },
    { name: "screen_recording", state: granted.has("screen_recording") ? "granted" : "denied" },
    { name: "automation", state: "unknown" },
  ];
}

function localMissing(): string[] {
  return ["accessibility", "screen_recording"].filter((name) => !granted.has(name));
}

export function demoDesktopStatus(): DesktopStatus {
  const missing = localMissing();
  return {
    supported: true,
    installed: VERSION,
    latest: VERSION,
    permissions: localPermissions(),
    checked: true,
    stale: missing.filter((name) => name === "accessibility"),
    denied: missing.length > 0,
    busy: false,
    error: null,
  };
}

/** The request "approves" the permission, as the person would in System Settings. */
export function demoDesktopRequest(args: CommandArgs): DesktopStatus {
  const permission = typeof args["permission"] === "string" ? args["permission"] : "";
  granted.add(permission);
  return demoDesktopStatus();
}

/** "Asked of me": this computer while a permission is missing, the demo worker computer. */
export function demoDesktopAccessOverview(): MachineAccess[] {
  const missing = localMissing();
  const local: MachineAccess[] =
    missing.length === 0
      ? []
      : [
          {
            missing,
            stale: missing.filter((name) => name === "accessibility"),
            denied: true,
          },
        ];
  const host = demoDesktopRecord("ubu");
  const remote: MachineAccess[] =
    host?.needs_permission === true ? [{ host: "ubu", missing: host.missing ?? [] }] : [];
  const session: MachineAccess[] = stuck ? [{ host: STUCK_HOST, missing: ["session_stuck"] }] : [];
  return [...session, ...local, ...remote];
}

const SKILLS = ["gitoodo-questions", "agent-desktop"] as const;

function folder(target: SkillFolder["target"], path: string): SkillFolder {
  return {
    target,
    path,
    access_required: false,
    skills: SKILLS.map((name) => ({
      name,
      // The user's own copy of the question skill stays theirs.
      state: target === "claude" && name === "gitoodo-questions" ? "own" : "current",
    })),
  };
}

export function demoSkillsOverview(): SkillsOverview {
  return {
    folders: [
      folder("claude", "/demo/.claude/skills"),
      folder("shared", "/demo/.agents/skills"),
      folder("gemini", "/demo/.gemini/skills"),
    ],
  };
}

/** The demo worker computer's last setup: Agent Desktop waits for a permission there. */
export function demoDesktopRecord(name: string): DesktopRecord | null {
  if (name !== "ubu") return null;
  return approved.has(name)
    ? { version: VERSION, at: 1_700_000_000 }
    : {
        version: VERSION,
        error: "Agent Desktop: approve the permission on that computer",
        needs_permission: true,
        missing: ["accessibility", "screen_recording"],
        at: 1_700_000_000,
      };
}

export function demoHostDesktopPermissions(args: CommandArgs): DesktopPermission[] {
  const name = typeof args["name"] === "string" ? args["name"] : "";
  if (name === STUCK_HOST) {
    // The check there finds the session working again.
    stuck = false;
    return [{ name: "interactive_session", state: "granted" }];
  }
  if (args["request"] === true) approved.add(name);
  return [
    { name: "accessibility", state: approved.has(name) ? "granted" : "denied" },
    { name: "screen_recording", state: approved.has(name) ? "granted" : "denied" },
  ];
}

/** Desktop use per machine (#995): the demo worker computer is a dedicated test machine. */
const uses = new Map<string, DesktopUse>([["ubu", { mode: "always" }]]);

export function demoDesktopUse(name: string): DesktopUse {
  return uses.get(name) ?? { mode: "when_idle", idle_seconds: 120 };
}

export function demoSetDesktopUse(args: CommandArgs): DesktopUse {
  const name = typeof args["name"] === "string" ? args["name"] : "";
  const desktop = args["desktop"] as DesktopUse;
  uses.set(name, desktop);
  return desktop;
}
