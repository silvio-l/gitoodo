// New questions as notifications in the app (#1885, src-mobile/src/watch.rs): the user turns them
// on once (a card under the list explains what for, then the system asks); the choice is kept on
// this phone. Only the app notifies: the page in a browser gets no notifications over plain HTTP.

import { useCallback, useEffect, useState } from "react";

import type { Notifications, WatchTexts } from "./platform";
import { m } from "./texts";

const CHOICE_KEY = "gitoodo.mobile.notify";

/** `on`: notifications wanted; `later`: the card was put away; `null`: not asked yet. */
type Choice = "on" | "later" | null;

export function readNotificationChoice(): Choice {
  try {
    const value = localStorage.getItem(CHOICE_KEY);
    return value === "on" || value === "later" ? value : null;
  } catch {
    return null;
  }
}

function keepChoice(choice: Exclude<Choice, null>): void {
  try {
    localStorage.setItem(CHOICE_KEY, choice);
  } catch {
    // Not kept: the card asks again next time.
  }
}

function watchTexts(): WatchTexts {
  return {
    channel: m("notifyChannel"),
    channel_hint: m("notifyChannelHint"),
    question: m("notifyQuestion"),
    approval: m("notifyApproval"),
  };
}

/**
 * Where notifications stand: `off` (not offered: a browser, or the phone not paired), `ask` (the
 * card shows), `on`, `denied` (wanted, but the system's setting is off).
 */
export type NotifyState = "off" | "ask" | "on" | "denied";

export function useNotifications(notifications: Notifications | null, paired: boolean) {
  const [state, setState] = useState<NotifyState>("off");
  const offered = notifications !== null && paired;

  useEffect(() => {
    if (!offered) return undefined;
    const run = { live: true };
    // A function, so the check after the await reads the current value.
    const live = () => run.live;
    const choice = readNotificationChoice();
    void notifications.permission().then(async (permission) => {
      if (!live()) return;
      if (choice !== "on") {
        setState(choice === "later" ? "off" : "ask");
        return;
      }
      if (permission !== "granted") {
        setState("denied");
        return;
      }
      await notifications.switch(watchTexts()).catch(() => undefined);
      if (live()) setState("on");
    });
    return () => {
      run.live = false;
    };
  }, [notifications, offered]);

  const turnOn = useCallback(async () => {
    if (notifications === null) return;
    keepChoice("on");
    const permission = await notifications.request();
    if (permission !== "granted") {
      setState("denied");
      return;
    }
    // Before pairing, only remember the choice. The effect starts watching after pairing.
    if (paired) await notifications.switch(watchTexts()).catch(() => undefined);
    setState("on");
  }, [notifications, paired]);

  const turnOff = useCallback(async () => {
    if (notifications === null) return;
    keepChoice("later");
    await notifications.switch(null).catch(() => undefined);
    setState("off");
  }, [notifications]);

  const later = useCallback(() => {
    keepChoice("later");
    setState("off");
  }, []);

  return { state: offered ? state : ("off" as const), turnOn, turnOff, later };
}
