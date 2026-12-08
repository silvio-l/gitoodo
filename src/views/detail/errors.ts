/** Translated error texts of the issue write calls (answer, comment, close, reopen). */
import type { CmdError } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { createFailure } from "../overview/taskFiles";

const ERROR_KEYS: Readonly<Record<string, MessageKey>> = {
  token_rejected: "detail.errorTokenRejected",
  token_forbidden: "detail.errorForbidden",
  forge_unreachable: "detail.errorUnreachable",
  tls: "detail.errorTls",
  rate_limited: "detail.errorRateLimited",
  invalid_answer: "detail.errorInvalid",
  unknown_account: "detail.errorAccount",
};

/** Closing names its missing permission and unmet forge prerequisites. */
export const CLOSE_ERROR_KEYS: Readonly<Record<string, MessageKey>> = {
  ...ERROR_KEYS,
  token_forbidden: "detail.errorCloseForbidden",
  close_blocked: "detail.errorCloseBlocked",
};

/** Translated cause only; the raw core text is never shown (it could carry server details). */
export function errorText(
  error: unknown,
  keys: Readonly<Record<string, MessageKey>> = ERROR_KEYS,
): string {
  const kind =
    typeof error === "object" && error !== null && "kind" in error
      ? (error as CmdError).kind
      : undefined;
  // A file of an answer (#2196): the same causes as the files of a new task, with the file.
  if (kind === "attachment") {
    const failure = createFailure(error);
    const problem =
      failure.file === null
        ? t(failure.text)
        : t("newTask.fileProblem", { name: failure.file, problem: t(failure.text) });
    return t("detail.errorFile", { problem });
  }
  return t((kind !== undefined ? keys[kind] : undefined) ?? "detail.errorFailed");
}
