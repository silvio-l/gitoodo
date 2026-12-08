// The translation of one text of a reply dialog (the inquiry, the reply) into the app language
// (#2368), only to read: made by the agent backend (`inquiry_translate`, smallest model, cached per text hash in Rust),
// made again only when the text rests and the translation is shown, else marked stale.

import { useCallback, useEffect, useRef, useState } from "react";
import { inquiryTranslate } from "../../core/replyApi";
import type { Lang } from "../../i18n/define";
import {
  TRANSLATE_DEBOUNCE_MS,
  needsTranslation,
  translationState,
  type TextLang,
  type Translated,
  type TranslationState,
} from "./replyLanguage";

export interface ReplyTranslation {
  /** The text is in another language than the app: the translation UI shows. */
  readonly needed: boolean;
  readonly state: TranslationState;
  /** The last translation, also while it is stale. */
  readonly text: string | null;
  /** Translate the current text now ("refresh", "try again"). */
  readonly refresh: () => void;
}

export function useReplyTranslation(
  source: string,
  lang: TextLang | null,
  app: Lang,
  options: {
    /** The AI may run (consent given, an agent ready). */
    readonly enabled: boolean;
    /** The translation is on screen: a stale one is made again once the text rests. */
    readonly shown: boolean;
    /**
     * A stale translation is made again on its own once the text rests (default); else it shows
     * "outdated – refresh" until asked for, so typing in the reply costs no AI calls.
     */
    readonly followEdits?: boolean;
    /** Changes when the AI wrote the text (draft, revision): translated at once. */
    readonly written?: number;
  },
): ReplyTranslation {
  const { enabled, shown, written, followEdits = true } = options;
  const needed = enabled && source.trim() !== "" && needsTranslation(lang, app);
  const [done, setDone] = useState<Translated | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const run = useRef(0);
  const latest = useRef({ source, lang, app });
  useEffect(() => {
    latest.current = { source, lang, app };
  });

  const refresh = useCallback(() => {
    const { source: text, lang: from, app: target } = latest.current;
    if (text.trim() === "") return;
    const id = ++run.current;
    setBusy(true);
    setFailed(false);
    inquiryTranslate(text, from, target).then(
      (result) => {
        if (id !== run.current) return;
        setBusy(false);
        setDone({ source: text, target, text: result.text });
      },
      () => {
        if (id !== run.current) return;
        setBusy(false);
        setFailed(true);
      },
    );
  }, []);

  const state = translationState(source, app, done, busy, failed);

  // Written by the AI: translated right away, shown or not, so it is ready when looked at.
  const writtenRef = useRef(written);
  useEffect(() => {
    if (writtenRef.current === written) return;
    writtenRef.current = written;
    if (needed) refresh();
  }, [written, needed, refresh]);

  // On screen and not current: made once the text rests, not on every keystroke.
  useEffect(() => {
    if (!needed || !shown || (state !== "none" && (state !== "stale" || !followEdits))) return;
    const timer = setTimeout(refresh, state === "none" ? 0 : TRANSLATE_DEBOUNCE_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [needed, shown, followEdits, state, source, refresh]);

  return { needed, state, text: done?.text ?? null, refresh };
}
