// The core's English release texts in the person's language (#1148). The core keeps its texts in
// English (every prompt is English; the agent answers in the app's language anyway) and names
// each by a stable id; the window keys its own texts by those ids, never by the English text, so
// a changed core text cannot break a translation.
//
// Tasks: the default task and a setup's task show translated while the person leaves them as
// they are; handed back, they become the core's text again. Edited, a task is the person's text.
// Command steps of a setup take the name in the app's language when the setup is applied.

import type { ReleaseStep } from "../../core/releaseRun";
import type {
  ReleaseTemplates,
  SetupCommandId,
  SetupId,
  TemplateStep,
} from "../../core/releaseSetup";
import { t, type MessageKey } from "../../i18n";

export const SETUP_TEXT: Readonly<Record<SetupId, MessageKey>> = {
  tag_only: "releaseSetup.setupTagOnly",
  tag_and_release: "releaseSetup.setupTagAndRelease",
  library: "releaseSetup.setupLibrary",
  web_service: "releaseSetup.setupWebService",
  desktop_app: "releaseSetup.setupDesktopApp",
  release_session: "releaseSetup.setupReleaseSession",
};

export const SETUP_HINT: Readonly<Record<SetupId, MessageKey>> = {
  tag_only: "releaseSetup.setupTagOnlyHint",
  tag_and_release: "releaseSetup.setupTagAndReleaseHint",
  library: "releaseSetup.setupLibraryHint",
  web_service: "releaseSetup.setupWebServiceHint",
  desktop_app: "releaseSetup.setupDesktopAppHint",
  release_session: "releaseSetup.setupReleaseSessionHint",
};

/** The task of the setups that bring their own. */
export const SETUP_TASK: Readonly<Partial<Record<SetupId, MessageKey>>> = {
  desktop_app: "releaseSetup.taskDesktopApp",
  release_session: "releaseSetup.taskReleaseSession",
};

export const COMMAND_TEXT: Readonly<Record<SetupCommandId, MessageKey>> = {
  build: "releaseSetup.stepBuild",
  upload: "releaseSetup.stepUpload",
  publish_release: "releaseSetup.stepPublish",
  package_managers: "releaseSetup.stepPackageManagers",
  stores: "releaseSetup.stepStores",
  publish_package: "releaseSetup.stepPublishPackage",
};

/** A setup's step as it is stored, a command step named in the app's language. */
export function localStep(step: TemplateStep): ReleaseStep {
  if (step.kind !== "command") return step;
  const { template, ...plain } = step;
  return template === undefined ? plain : { ...plain, name: t(COMMAND_TEXT[template]) };
}

/** A task the core knows by its English text, with the text the window shows for it. */
export interface KnownTask {
  readonly core: string;
  readonly key: MessageKey;
}

/** The default task and every setup's task. */
export function knownTasks(
  defaultTask: string,
  templates: ReleaseTemplates | null,
): readonly KnownTask[] {
  const known: KnownTask[] = [{ core: defaultTask, key: "releaseRun.defaultTask" }];
  for (const setup of templates?.setups ?? []) {
    const key = SETUP_TASK[setup.id];
    if (setup.session_task !== undefined && key !== undefined) {
      known.push({ core: setup.session_task, key });
    }
  }
  return known;
}

/** What the field shows for the core's `task`: a known one in the app's language. */
export function shownTask(task: string, known: readonly KnownTask[]): string {
  const hit = known.find((k) => k.core.trim() === task.trim());
  return hit === undefined ? task : t(hit.key);
}

/** What the core gets for the field's `text`: a known one left as it is goes back to English. */
export function coreTask(text: string, known: readonly KnownTask[]): string {
  const hit = known.find((k) => t(k.key).trim() === text.trim());
  return hit === undefined ? text : hit.core;
}
