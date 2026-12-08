// Login-to-handle mapping of the team chat (#706): rows of forge login and chat handle, saved
// together with the other chat settings. Every complete change saves at once (#935): a picked
// login or a removed row right away, a typed handle after a pause and when the field is left. A
// mapping stored from elsewhere (restored defaults, an import) replaces the rows.

import { useEffect, useMemo, useRef, useState } from "react";
import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { Picker } from "../../ui/Picker";
import { useCandidates } from "../../state/candidates";
import { useSync } from "../../state/sync";
import { TEXT_SAVE_DELAY_MS } from "./autoSave";
import {
  MAX_HANDLES,
  addHandleRow,
  handleHint,
  handleRows,
  handlesOf,
  sameHandles,
  type HandleProblem,
  type HandleRow,
} from "./chatHandlesModel";

export function ChatHandles({
  chat,
  disabled,
  onSave,
}: {
  readonly chat: Settings["chat"];
  readonly disabled: boolean;
  readonly onSave: (handles: Readonly<Record<string, string>>) => void;
}) {
  const [rows, setRows] = useState<readonly HandleRow[]>(() => handleRows(chat.handles));
  const [problem, setProblem] = useState<HandleProblem | null>(null);
  const { accounts } = useSync();
  // Logins of every connected forge (#728): the account, its organisations, the user search.
  const scopes = useMemo(() => accounts.map((a) => ({ account: a.id, repo: null })), [accounts]);
  const people = useCandidates(scopes, "people");

  // The mapping this panel sent last: when it comes back stored, the rows stay as typed.
  const [sent, setSent] = useState<Readonly<Record<string, string>> | null>(null);
  const [stored, setStored] = useState(chat.handles);
  if (stored !== chat.handles) {
    setStored(chat.handles);
    const ours = sent !== null && sameHandles(handleRows(sent), chat.handles);
    if (!ours && !sameHandles(rows, chat.handles)) {
      setRows(handleRows(chat.handles));
      setProblem(null);
    }
  }
  const timer = useRef<number | null>(null);
  const stop = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
  };
  useEffect(() => stop, []);

  // Controls stay focusable while a save runs (`aria-disabled`, #1323); a removed row hands the
  // focus to its neighbour's remove button or to Add, a new row takes it in its login field.
  const box = useRef<HTMLFieldSetElement>(null);
  const focus = useRef<string | null>(null);
  useEffect(() => {
    const target = focus.current;
    if (target === null) return;
    focus.current = null;
    box.current?.querySelector<HTMLElement>(`[data-testid="${target}"]`)?.focus();
  });

  /**
   * Saves `next` when it differs from the stored mapping. A row that cannot be stored is not
   * saved; `show` names it at the row (on leaving the field), otherwise it waits quietly.
   */
  const commit = (next: readonly HandleRow[], show: boolean) => {
    stop();
    const result = handlesOf(next);
    if ("problem" in result) {
      if (show) setProblem(result.problem);
      return;
    }
    setProblem(null);
    if (sameHandles(next, chat.handles)) return;
    setSent(result.handles);
    onSave(result.handles);
  };
  const edit = (key: number, patch: Partial<Pick<HandleRow, "login" | "handle">>) => {
    const next = rows.map((r) => (r.key === key ? { ...r, ...patch } : r));
    setRows(next);
    setProblem(null);
    return next;
  };

  return (
    <fieldset className="repo-routes" ref={box} data-testid="settings-chat-handles">
      <legend className="wizard-label">{t("settings.chatHandles")}</legend>
      <p className="wizard-hint">
        {t("settings.chatHandlesHint")} {t(handleHint(chat.kind))}
      </p>
      {rows.map((row, index) => {
        const rowId = `settings-chat-handle-${String(row.key)}`;
        const errorAt = problem?.key === row.key ? problem.field : null;
        return (
          <div
            key={row.key}
            className="repo-routes__row"
            role="group"
            aria-label={t("settings.chatHandleRow", { number: index + 1 })}
            data-testid={rowId}
          >
            <div className="repo-routes__field">
              <label className="repo-routes__caption" htmlFor={`${rowId}-login-input`}>
                {t("settings.chatHandleLogin")}
              </label>
              <Picker
                id={`${rowId}-login-input`}
                testId={`${rowId}-login`}
                look="person"
                values={row.login.trim() === "" ? [] : [row.login]}
                options={people.options}
                loading={people.loading}
                failed={people.failed}
                notice={people.notice}
                onSearch={people.search}
                searching={people.searching}
                placeholder={t("picker.placeholderPeople")}
                disabled={disabled}
                invalid={errorAt === "login"}
                describedBy={errorAt === "login" ? `${rowId}-error` : undefined}
                onChange={(next) => {
                  commit(edit(row.key, { login: next[0] ?? "" }), false);
                }}
              />
            </div>
            <label className="repo-routes__field">
              <span className="repo-routes__caption">{t("settings.chatHandleValue")}</span>
              <Input
                type="text"
                dir="ltr"
                autoComplete="off"
                autoCapitalize="off"
                spellCheck={false}
                value={row.handle}
                readOnly={disabled}
                aria-disabled={disabled || undefined}
                aria-invalid={errorAt === "handle"}
                aria-describedby={errorAt === "handle" ? `${rowId}-error` : undefined}
                onChange={(event) => {
                  const next = edit(row.key, { handle: event.target.value });
                  stop();
                  timer.current = window.setTimeout(() => {
                    commit(next, false);
                  }, TEXT_SAVE_DELAY_MS);
                }}
                onBlur={() => {
                  commit(rows, true);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter") commit(rows, true);
                }}
                data-testid={`${rowId}-handle`}
              />
            </label>
            <Button
              variant="secondary"
              aria-disabled={disabled || undefined}
              aria-label={t("settings.chatHandleRemove", { number: index + 1 })}
              title={t("settings.chatHandleRemove", { number: index + 1 })}
              onClick={() => {
                if (disabled) return;
                const neighbour = rows[index + 1] ?? rows[index - 1];
                const next = rows.filter((r) => r.key !== row.key);
                setRows(next);
                focus.current =
                  neighbour === undefined
                    ? "settings-chat-handle-add"
                    : `settings-chat-handle-${String(neighbour.key)}-remove`;
                setProblem(null);
                commit(next, false);
              }}
              data-testid={`${rowId}-remove`}
            >
              <Icon name="remove" />
            </Button>
            {errorAt !== null && problem !== null && (
              <span
                className="dispatcher-error repo-routes__error"
                id={`${rowId}-error`}
                role="alert"
                data-testid={`${rowId}-error`}
              >
                {t(problem.message)}
              </span>
            )}
          </div>
        );
      })}
      <div className="wizard-actions wizard-actions--start">
        <Button
          variant="secondary"
          aria-disabled={disabled || rows.length >= MAX_HANDLES || undefined}
          onClick={() => {
            if (disabled || rows.length >= MAX_HANDLES) return;
            const next = addHandleRow(rows);
            setRows(next);
            const added = next.at(-1);
            if (added !== undefined) {
              focus.current = `settings-chat-handle-${String(added.key)}-login-input`;
            }
          }}
          data-testid="settings-chat-handle-add"
        >
          <Icon name="plus" />
          {t("settings.chatHandleAdd")}
        </Button>
      </div>
    </fieldset>
  );
}
