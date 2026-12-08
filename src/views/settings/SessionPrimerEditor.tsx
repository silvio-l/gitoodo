// Agent session per repository (#433): the editable primer template on the AI assist page. An empty
// template means the built-in one; the core fills the placeholders, strips secrets and cuts the
// result to MAX characters. The text saves by itself after a pause and on leaving it (#935); a
// text over the limit is not saved and stays as typed.

import { useEffect, useId, useRef, useState } from "react";
import { agentSessionDefaultTemplate } from "../../core/agentSession";
import type { AiConfig, Settings } from "../../core/types";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { useTextCommit } from "./SaveStatus";
import "./SessionPrimerEditor.css";

/** = `MAX_PRIMER_CHARS` in crates/core/src/agent_session/primer.rs (about 400 tokens). */
const MAX = 1600;

const PLACEHOLDERS = [
  "{repo}",
  "{forge}",
  "{default_branch}",
  "{merge_style}",
  "{workspace}",
  "{dispatcher}",
  "{language}",
] as const;

const ID = "settings-aiAssist-primer";

export function SessionPrimerEditor({
  settings,
  save,
  busy,
}: {
  readonly settings: Settings;
  readonly save: (next: Settings) => void;
  readonly busy: boolean;
}) {
  const ids = useId();
  const stored = settings.ai?.session?.primer ?? "";
  const [fallback, setFallback] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  // The own text a reset discarded, kept until the next edit so the reset can be undone.
  const [undoText, setUndoText] = useState<string | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const current = stored.trim() === "" ? (fallback ?? "") : stored;

  const write = (primer: string) => {
    const ai: AiConfig = settings.ai ?? { language: "app", custom_language: "" };
    save({ ...settings, ai: { ...ai, session: { ...ai.session, primer } } });
    setSaved(true);
  };
  const edit = useTextCommit({
    stored: current,
    multiline: true,
    onCommit: (typed) => {
      if (Array.from(typed).length > MAX) return "refused";
      if (typed === current) return "unchanged";
      // The built-in text typed again is stored as "none", so it follows later versions.
      write(fallback !== null && typed.trim() === fallback.trim() ? "" : typed);
      return "saved";
    },
  });

  useEffect(() => {
    let live = true;
    agentSessionDefaultTemplate().then(
      (text) => {
        if (live) setFallback(text);
      },
      () => {
        if (live) setFallback("");
      },
    );
    return () => {
      live = false;
    };
  }, []);

  if (fallback === null) {
    return (
      <p className="settings-status" role="status" data-testid={`${ID}-loading`}>
        {t("agentSession.primerLoading")}
      </p>
    );
  }

  const text = edit.value;
  // Code points, like Rust's `chars().count()` in the core limit.
  const count = Array.from(text).length;
  const over = count > MAX;
  // The built-in template is English whatever the UI language is: mark it and say so (#1378).
  const builtIn = fallback.trim() !== "" && text.trim() === fallback.trim();

  return (
    <section className="primer-editor" aria-labelledby={`${ids}-title`} data-testid={ID}>
      <h3 className="primer-editor__title" id={`${ids}-title`}>
        {t("agentSession.primerTitle")}
      </h3>
      <p className="primer-editor__hint" id={`${ids}-hint`}>
        {t("agentSession.primerHint")}
        {builtIn && (
          <>
            {" "}
            <span id={`${ids}-lang`} data-testid={`${ID}-lang-note`}>
              {t("agentSession.primerLangNote")}
            </span>
          </>
        )}
      </p>
      <label className="primer-editor__label" htmlFor={`${ids}-text`}>
        {t("agentSession.primerLabel")}
      </label>
      <textarea
        id={`${ids}-text`}
        className="input input--mono primer-editor__text"
        rows={9}
        value={text}
        ref={field}
        lang={builtIn ? "en" : undefined}
        aria-describedby={`${ids}-hint ${ids}-count`}
        aria-invalid={over}
        spellCheck={false}
        onChange={(event) => {
          edit.onChange(event.target.value);
          setSaved(false);
          setUndoText(null);
        }}
        onBlur={edit.onBlur}
        data-testid={`${ID}-text`}
      />
      <div className="primer-editor__meta">
        <span className="primer-editor__chips" aria-label={t("agentSession.primerPlaceholders")}>
          {PLACEHOLDERS.map((name) => (
            <code key={name} className="primer-editor__chip">
              {name}
            </code>
          ))}
        </span>
        <span
          id={`${ids}-count`}
          className={`primer-editor__count${over ? " primer-editor__count--over" : ""}`}
          data-testid={`${ID}-count`}
        >
          {t("agentSession.primerCount", { count: String(count), max: String(MAX) })}
        </span>
      </div>
      <div className="primer-editor__actions">
        <span className="primer-editor__saved" role="status" data-testid={`${ID}-saved`}>
          {saved && !edit.edited ? t("agentSession.primerSaved") : ""}
        </span>
        <Button
          variant="secondary"
          busy={busy}
          disabled={stored.trim() === "" && !edit.edited}
          onClick={() => {
            const own =
              edit.value.trim() === "" || edit.value.trim() === fallback.trim() ? "" : edit.value;
            edit.reset();
            write("");
            setUndoText(own === "" ? null : own);
            // "Reset" disables itself once used: focus goes back to the text (#337).
            field.current?.focus();
          }}
          data-testid={`${ID}-reset`}
        >
          {t("agentSession.primerReset")}
        </Button>
        {undoText !== null && (
          <Button
            variant="secondary"
            busy={busy}
            onClick={() => {
              write(undoText);
              setUndoText(null);
              field.current?.focus();
            }}
            data-testid={`${ID}-undo`}
          >
            {t("agentSession.primerUndo")}
          </Button>
        )}
      </div>
    </section>
  );
}
