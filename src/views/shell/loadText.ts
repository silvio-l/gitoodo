// What the repository load does right now, in words (#940, #1421): the start dialog's detail of
// its "Repositories" step while the count is not known yet.

import { t, tp } from "../../i18n";
import type { LoadStep } from "../../state/loadPanel";

/** A name inside a sentence stays one block in either direction (Unicode first-strong isolate). */
export const isolate = (name: string): string => `⁨${name}⁩`;

export function stepText(step: LoadStep): string {
  switch (step.kind) {
    case "accounts":
      return t("startup.stepAccounts");
    case "list":
      return t("startup.stepList", { account: isolate(step.account) });
    case "read": {
      const repo =
        step.more > 0
          ? tp("startup.andMore", step.more, { repo: isolate(step.repo) })
          : isolate(step.repo);
      return t(step.pass === "questions" ? "startup.stepQuestions" : "startup.stepIssues", {
        repo,
      });
    }
    case "repos":
      return t("startup.stepRepos");
    case "questions":
      return t("startup.stepCollect");
  }
}
