import type { AccountConfig } from "../../core/types";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { KeychainHint } from "../shell/KeychainHint";
import { repoLoadProblem } from "./model";

/**
 * Why the repos of an account did not load, and the way out. A token the keychain still has to
 * release gets the "allow access" hint (the system prompt never appears on its own); every other
 * cause is named, never the raw core text. `onRetry` loads the list again.
 */
export function RepoLoadError({
  account,
  error,
  onRetry,
  testId,
}: {
  readonly account: AccountConfig;
  readonly error: unknown;
  readonly onRetry: () => void;
  readonly testId: string;
}) {
  const problem = repoLoadProblem(error);
  if (problem.kind === "keychain") {
    return (
      <KeychainHint
        accountId={account.id}
        accountLabel={account.label}
        cause={problem.cause}
        onResolved={onRetry}
        testId={`${testId}-keychain`}
      />
    );
  }
  const { key, vars } = problem;
  return (
    <ErrorBar
      message={t("settings.reposFailedCause", { account: account.label, cause: t(key, vars) })}
      actionLabel={t("onboarding.reposRetry")}
      onAction={onRetry}
      testId={testId}
    />
  );
}
