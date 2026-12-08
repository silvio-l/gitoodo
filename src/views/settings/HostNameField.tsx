// One field for every machine name (#750): a new worker machine, this machine's name, its
// aliases. Upper case turns into lower case while typing (names are `host:` label values, which
// the dispatcher matches without case), with a polite note. Every other problem shows inline and
// translated, with a valid suggestion one click away. The backend checks again on save.

import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import {
  checkHostName,
  HOST_NAME_MAX,
  hostNameProblem,
  lowerAscii,
  normalizeHostName,
  RESERVED_HOST_NAME,
  suggestHostName,
  type HostNameCheck,
  type TakenNames,
} from "../../core/hostName";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";

/** Offending characters as the user sees them: quoted, a blank named. */
export function charList(chars: readonly string[]): string {
  return chars
    .map((c) => (c === " " ? t("hosts.charSpace") : t("hosts.charQuoted", { char: c })))
    .join(", ");
}

/** The translated sentence for a name problem; `name` is the name as it would be stored. */
export function hostNameMessage(check: HostNameCheck, name: string): string {
  switch (check.code) {
    case "empty":
      return t("hosts.nameEmpty");
    case "invalid_char":
      return t("hosts.nameInvalidChar", { chars: charList(check.chars) });
    case "uppercase":
      return t("hosts.nameUppercase", { chars: charList(check.chars) });
    case "edge_dash":
      return t("hosts.nameEdgeDash");
    case "too_long":
      return t("hosts.nameTooLong", { max: HOST_NAME_MAX, count: check.length });
    case "reserved":
      return t("hosts.nameReserved", { name: RESERVED_HOST_NAME });
    case "duplicate":
      return t("hosts.nameDuplicate", { name });
    case "this_machine":
      return t("hosts.nameThisMachine", { name });
  }
}

/**
 * A valid, free name for a refused one: the cleaned-up text, or for a taken name the first free
 * `name-2`, `name-3`, …; `null` when nothing sensible follows.
 */
export function hostNameFix(raw: string, taken: TakenNames): string | null {
  const base = suggestHostName(raw);
  if (base === "") return null;
  if (checkHostName(base, taken) === null) return base === lowerAscii(raw.trim()) ? null : base;
  for (let i = 2; i < 100; i += 1) {
    const suffix = `-${String(i)}`;
    const stem = base.slice(0, HOST_NAME_MAX - suffix.length).replace(/-+$/, "");
    const candidate = `${stem}${suffix}`;
    if (checkHostName(candidate, taken) === null) return candidate;
  }
  return null;
}

/** Whether a typed name may be saved as it is. */
export function hostNameOk(raw: string, taken: TakenNames): boolean {
  return checkHostName(raw, taken) === null;
}

export function HostNameField({
  testId,
  label,
  hint,
  value,
  taken,
  disabled,
  readOnly = false,
  inputRef,
  showEmpty = false,
  refused = null,
  onChange,
}: {
  readonly testId: string;
  readonly label: string;
  /** Quiet hint while the name is fine. */
  readonly hint?: string;
  readonly value: string;
  readonly taken: TakenNames;
  readonly disabled: boolean;
  /** Keeps the field focusable while a request runs, unlike `disabled` (#1336). */
  readonly readOnly?: boolean;
  readonly inputRef?: RefObject<HTMLInputElement | null>;
  /** Also flag an empty field (after the user cleared it or tried to go on). */
  readonly showEmpty?: boolean;
  /** What the backend said when it refused the name; shown until the next edit. */
  readonly refused?: string | null;
  /** Gets the lower-cased text; `fromFix` when the user took the suggestion. */
  readonly onChange: (value: string, fromFix: boolean) => void;
}) {
  const fallback = useRef<HTMLInputElement | null>(null);
  const own = inputRef ?? fallback;
  const caret = useRef<readonly [number, number] | null>(null);
  const [lowered, setLowered] = useState(false);
  const [cleared, setCleared] = useState(false);

  // Lower-casing replaces the value, which would throw the caret to the end; put it back.
  useLayoutEffect(() => {
    const input = own.current;
    const at = caret.current;
    caret.current = null;
    if (input !== null && at !== null && document.activeElement === input) {
      input.setSelectionRange(at[0], at[1]);
    }
  }, [value, own]);

  const check = checkHostName(value, taken);
  const shown = check !== null && (check.code !== "empty" || showEmpty || cleared) ? check : null;
  const fix = shown === null || shown.code === "empty" ? null : hostNameFix(value, taken);
  const stored = lowerAscii(value.trim());
  const hintId = `${testId}-hint`;
  const noteId = `${testId}-lowered`;
  const hintText = shown !== null ? hostNameMessage(shown, stored) : (refused ?? hint);
  const invalid = shown !== null || refused !== null;

  return (
    <div className="settings-labels wizard-field host-name-field" data-testid={testId}>
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {label}
      </label>
      <Input
        ref={own}
        id={`${testId}-input`}
        type="text"
        autoComplete="off"
        autoCapitalize="off"
        spellCheck={false}
        value={value}
        disabled={disabled}
        readOnly={readOnly}
        aria-invalid={invalid}
        aria-describedby={hintText === undefined ? noteId : `${hintId} ${noteId}`}
        onChange={(e) => {
          const raw = e.target.value;
          const next = lowerAscii(raw);
          if (next !== raw) {
            const { selectionStart, selectionEnd } = e.target;
            caret.current = [selectionStart ?? next.length, selectionEnd ?? next.length];
            setLowered(true);
          }
          setCleared(next.trim() === "");
          onChange(next, false);
        }}
        data-testid={`${testId}-input`}
      />
      {hintText !== undefined && (
        <span
          className={`wizard-hint${invalid ? " wizard-hint--problem" : ""}`}
          id={hintId}
          data-testid={`${testId}-hint`}
          data-problem={shown?.code ?? ""}
        >
          {hintText}
        </span>
      )}
      <span
        className="wizard-hint host-name-field__note"
        id={noteId}
        aria-live="polite"
        data-testid={noteId}
      >
        {lowered && stored !== "" ? t("hosts.nameLowered", { name: stored }) : ""}
      </span>
      {fix !== null && (
        <Button
          variant="secondary"
          className="host-name-field__fix"
          disabled={disabled}
          onClick={() => {
            onChange(fix, true);
            own.current?.focus();
          }}
          data-testid={`${testId}-fix`}
        >
          {t("hosts.nameUse", { name: fix })}
        </Button>
      )}
    </div>
  );
}

/**
 * Why the host of a `host:` label can never name a machine (so neither "this machine" nor a new
 * machine can take it), translated; `null` when it can. Case does not matter: the dispatcher
 * matches labels without case, and the name is stored lower-cased.
 */
export function labelHostProblem(label: string, host: string): string | null {
  const name = normalizeHostName(host);
  const problem = hostNameProblem(name);
  if (problem === null) return null;
  return t("hosts.labelNoName", { label, reason: hostNameMessage(problem, name) });
}
