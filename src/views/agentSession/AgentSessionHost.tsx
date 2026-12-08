// Agent session per repository (#433): mounted once in the shell. Shows the dialog the buttons ask
// for and binds the shortcut, which opens the session of the focused repo (or the page's repo).

import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import { isTypingTarget, matchShortcut } from "../../ui/shortcuts";
import { AgentSessionDialog } from "./AgentSessionDialog";
import {
  closeAgentSession,
  focusedSessionTarget,
  openAgentSession,
  usePendingSession,
} from "./sessionStore";

const NOTICE_MS = 4000;

export function AgentSessionHost() {
  const pending = usePendingSession();
  const [notice, setNotice] = useState("");
  const timer = useRef<number | undefined>(undefined);

  const say = useCallback((text: string) => {
    setNotice(text);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      setNotice("");
    }, NOTICE_MS);
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (document.querySelector("dialog[open]") !== null) return;
      const id = matchShortcut(event, "agentSession", {
        mac: false,
        typing: isTypingTarget(event.target),
      });
      if (id === null) return;
      const target = focusedSessionTarget(document.activeElement);
      event.preventDefault();
      if (target === null) {
        // Say what the shortcut needs instead of ignoring it (#337).
        say(t("agentSession.noTarget"));
        return;
      }
      openAgentSession(target);
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [say]);

  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );

  return (
    <>
      {pending !== null && (
        <AgentSessionDialog
          key={`${pending.account}/${pending.repo}`}
          target={pending}
          onOpened={(inApp) => {
            // In the app the repo page shows the session itself; a terminal window needs a word.
            if (!inApp) say(t("agentSession.opened", { repo: pending.repo }));
            closeAgentSession();
          }}
          onClose={closeAgentSession}
        />
      )}
      <p
        className={notice === "" ? "visually-hidden" : "agent-session-notice"}
        role="status"
        data-testid="agent-session-notice"
      >
        {notice}
      </p>
    </>
  );
}
