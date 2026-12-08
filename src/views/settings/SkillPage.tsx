// Skill page (#995): Gitoodo's skills (the question format and Agent Desktop's) in every
// assistant's skill folder, kept current by Gitoodo itself, and Agent Desktop below them. Only a
// status here: a folder of the same name the user made stays theirs and is shown as such.

import { useEffect, useRef, useState } from "react";
import {
  agentsMdSection,
  chooseSkillTarget,
  skillsOverview,
  skillsRefresh,
  type SkillFolder,
  type SkillTarget,
  type SkillsOverview,
} from "../../core/api";
import { copyText } from "../../core/share";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { AdvancedSection } from "./AdvancedSection";
import { DesktopControl } from "./DesktopControl";
import { Page } from "./GeneralPages";

const FOLDER_NAMES: Readonly<Record<SkillTarget, MessageKey>> = {
  claude: "skills.folderClaude",
  shared: "skills.folderShared",
  gemini: "skills.folderGemini",
  codex: "skills.folderShared",
};

/** One line per skill: current everywhere, or which folders differ and how. */
function skillLine(name: string, folders: readonly SkillFolder[]): string {
  const states = folders
    .filter((f) => !f.access_required)
    .map((f) => ({ folder: f, state: f.skills.find((s) => s.name === name)?.state ?? "missing" }));
  const own = states.filter((s) => s.state === "own").map((s) => t(FOLDER_NAMES[s.folder.target]));
  const pending = states.filter((s) => s.state === "missing" || s.state === "outdated");
  const parts: string[] = [];
  if (pending.length > 0)
    parts.push(
      t("skills.statePending", {
        folders: pending.map((s) => t(FOLDER_NAMES[s.folder.target])).join(", "),
      }),
    );
  if (own.length > 0) parts.push(t("skills.stateOwn", { folders: own.join(", ") }));
  return parts.length === 0 ? t("skills.stateCurrent") : parts.join(" · ");
}

export function SkillPage({ onBack }: { readonly onBack: () => void }) {
  const [overview, setOverview] = useState<SkillsOverview | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<MessageKey | null>(null);
  const [copied, setCopied] = useState<"idle" | "copied" | "failed">("idle");
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    skillsOverview().then(
      (value) => {
        if (alive.current) setOverview(value);
      },
      () => {
        if (alive.current) setError("settings.loadFailed");
      },
    );
    return () => {
      alive.current = false;
    };
  }, []);

  const refresh = () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    skillsRefresh()
      .then(
        (value) => {
          if (alive.current) setOverview(value);
        },
        () => {
          if (alive.current) setError("settings.skillInstallFailed");
        },
      )
      .finally(() => {
        if (alive.current) setBusy(false);
      });
  };

  /** The store build: the user opens the folder once, then the rollout reaches it. */
  const grant = async (folder: SkillFolder) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const choice = await chooseSkillTarget(
        folder.target,
        t("skills.choose"),
        `${t("skills.folderMessage")}\n${folder.path}`,
        t("skills.choose"),
      );
      if (choice.status === "wrong") setError("skills.folderWrong");
      if (choice.status === "chosen") {
        const value = await skillsRefresh();
        if (alive.current) setOverview(value);
      }
    } catch {
      if (alive.current) setError("settings.loadFailed");
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  const copyAgents = () => {
    setCopied("idle");
    void agentsMdSection()
      .then(copyText)
      .then(
        (ok) => {
          setCopied(ok ? "copied" : "failed");
        },
        () => {
          setCopied("failed");
        },
      );
  };

  const names = overview?.folders[0]?.skills.map((s) => s.name) ?? [];
  const locked = overview?.folders.filter((f) => f.access_required) ?? [];

  return (
    <Page page="skill" title={t("skills.title")} onBack={onBack}>
      <div className="skill-catalog-toolbar">
        <p className="settings-switch__hint" data-testid="settings-skill-intro">
          {t("skills.intro")}
        </p>
        <Button
          variant="secondary"
          // Not `disabled` while refreshing: the button keeps focus during its own run (#337).
          aria-disabled={busy}
          onClick={refresh}
          data-testid="settings-skill-refresh"
        >
          {t("skills.refresh")}
        </Button>
      </div>
      {overview === null && error === null && (
        <p role="status" data-testid="settings-skill-loading">
          {t("settings.skillChecking")}
        </p>
      )}
      {overview !== null && (
        <ul
          className="skill-catalog-list"
          aria-label={t("skills.title")}
          aria-busy={busy}
          data-testid="settings-skill-packages"
        >
          {names.map((name) => (
            <li key={name} className="skill-catalog-row" data-testid={`settings-skill-${name}`}>
              <div className="skill-catalog-info">
                <strong dir="ltr">{name}</strong>
                <span className="settings-status" data-testid={`settings-skill-${name}-status`}>
                  {skillLine(name, overview.folders)}
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
      {locked.map((folder) => (
        <div
          key={folder.target}
          className="skill-catalog-access"
          data-testid={`settings-skill-access-${folder.target}`}
        >
          <span>{t("skills.access", { folder: t(FOLDER_NAMES[folder.target]) })}</span>
          <Button
            variant="secondary"
            aria-disabled={busy}
            onClick={() => {
              void grant(folder);
            }}
            data-testid={`settings-skill-choose-${folder.target}`}
          >
            {t("skills.choose")}
          </Button>
        </div>
      ))}
      {error && <ErrorBar message={t(error)} testId="settings-skill-error" />}
      {error === "settings.skillInstallFailed" && (
        <p className="settings-status" data-testid="settings-skill-error-hint">
          {t("skills.writeFailedHint")}
        </p>
      )}
      <DesktopControl />
      <AdvancedSection label={t("skills.requirements")} testId="settings-skill-requirements">
        <p className="settings-status">{t("skills.requirementsText")}</p>
      </AdvancedSection>
      <AdvancedSection label={t("skills.snippet")} testId="settings-skill-snippet">
        <p className="settings-status">{t("settings.agentsHint")}</p>
        <p className="settings-status" data-testid="settings-agents-commit-worth">
          {t("setup.agentCommitWorth")}
        </p>
        <Button variant="secondary" onClick={copyAgents} data-testid="settings-agents-copy">
          {t("settings.agentsCopy")}
        </Button>
        {copied !== "idle" && (
          <p role="status" data-testid="settings-agents-copy-status">
            {t(copied === "copied" ? "settings.agentsCopied" : "settings.agentsCopyFailed")}
          </p>
        )}
      </AdvancedSection>
    </Page>
  );
}
