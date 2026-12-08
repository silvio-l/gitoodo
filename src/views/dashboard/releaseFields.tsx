// Shared fields of the release settings (#1146, #1147): a labelled single-line text field with an
// optional hint, plain or for code (commands, paths, patterns), and the problem lines under a part.

import { Input } from "../../ui/Input";

/** A labelled text field; `code` sets it in the monospace font and left to right. */
export function TextField({
  id,
  label,
  hint,
  value,
  code = false,
  onChange,
  testId,
  placeholder,
}: {
  readonly id: string;
  readonly label: string;
  readonly hint?: string;
  readonly value: string;
  readonly code?: boolean;
  readonly onChange: (value: string) => void;
  readonly testId: string;
  readonly placeholder?: string;
}) {
  return (
    <span className="release-steps__field">
      <label className="label-dialog__field" htmlFor={id}>
        {label}
      </label>
      <Input
        id={id}
        value={value}
        autoComplete="off"
        spellCheck={false}
        dir={code ? "ltr" : "auto"}
        className={code ? "release-steps__code" : undefined}
        aria-describedby={hint === undefined ? undefined : `${id}-hint`}
        placeholder={placeholder}
        onChange={(event) => {
          onChange(event.target.value);
        }}
        data-testid={testId}
      />
      {hint !== undefined && (
        <span className="label-dialog__hint release-steps__hint" id={`${id}-hint`}>
          {hint}
        </span>
      )}
    </span>
  );
}

/** Problem lines in the error style. */
export function ProblemLines({
  texts,
  testId,
}: {
  readonly texts: readonly string[];
  readonly testId?: string;
}) {
  return (
    <>
      {texts.map((text) => (
        <p key={text} className="label-dialog__hint label-dialog__hint--error" data-testid={testId}>
          {text}
        </p>
      ))}
    </>
  );
}
