// A click on a system notification opens what it is about (#939). The core keeps the target of
// the click until the window takes it, and announces it with "notification-open"; a window that
// starts only because of the click takes it when it mounts.

import { useEffect, useRef } from "react";
import { subscribe, takeNotificationTarget, type NotifyTarget } from "../core/api";
import type { ItemRef, TabView } from "./router";

/** The navigation a target needs. */
export interface TargetNavigation {
  readonly showTab: (tab: TabView) => void;
  readonly openDetail: (item: ItemRef) => void;
  readonly openRepo: (key: string, item?: number) => void;
  readonly openHosts: () => void;
  readonly openStatus: () => void;
  readonly openStorage: () => void;
  readonly openPermissions: () => void;
}

/** Opens `target`: the question over "Fragen an mich", the item on its repository's page, … */
export function openNotificationTarget(target: NotifyTarget, nav: TargetNavigation): void {
  switch (target.kind) {
    case "question":
      // Back from the card leads to the list the question belongs to.
      nav.showTab("questions");
      nav.openDetail({ account: target.account, repo: target.repo, number: target.number });
      return;
    case "item":
      nav.openRepo(`${target.account}/${target.repo}`, target.number);
      return;
    case "questions":
      nav.showTab("questions");
      return;
    case "hosts":
      nav.openHosts();
      return;
    case "status":
      nav.openStatus();
      return;
    case "storage":
      nav.openStorage();
      return;
    case "permissions":
      nav.openPermissions();
      return;
  }
}

/** Takes the pending target, now and on every "notification-open", and opens it. */
export function useNotificationTargets(nav: TargetNavigation): void {
  // The latest navigation, so the subscription stays for the whole life of the window.
  const current = useRef(nav);
  useEffect(() => {
    current.current = nav;
  });
  useEffect(() => {
    // Taken is taken: a target that arrives after an unmount (the development double mount)
    // still opens through the latest navigation instead of getting lost.
    const take = () => {
      // A failed call is logged by the invoke layer; the window then simply stays where it is.
      takeNotificationTarget().then(
        (target) => {
          if (target !== null) openNotificationTarget(target, current.current);
        },
        () => undefined,
      );
    };
    take();
    const stop = subscribe("notification-open", take);
    return stop;
  }, []);
}
