// The phone app's tab bar: the pages the paired desktop offers (./pages) as a floating bar at the
// bottom, an icon over a short label each, the questions first with the number waiting for you.
// Each page keeps where it was scrolled; tapping the page already shown scrolls it to the top.

import { useCallback, useLayoutEffect, useRef } from "react";

import { Icon, type IconName } from "../ui/Icon";
import { PAGE_LABEL, PAGE_TESTID, type Page } from "./pages";
import { m } from "./texts";

/** The desktop's own icons for these places (sidebar, header, release views). */
const PAGE_ICON: Readonly<Record<Page, IconName>> = {
  questions: "inbox",
  overview: "overview",
  releases: "flag",
  repos: "repo",
  status: "health",
};

/** More than this shows as "99+"; the announcement says the full number. */
const BADGE_MAX = 99;

/** How long a page that is still loading may take to grow tall enough for its old place. */
const RESTORE_MS = 1_500;

/**
 * Whether the tab bar shows: paired, on one of the pages (no item, sheet, welcome or version
 * screen over them) and with more than the questions to choose from.
 */
export function showTabBar(state: {
  readonly paired: boolean;
  readonly covered: boolean;
  readonly pages: readonly Page[];
}): boolean {
  return state.paired && !state.covered && state.pages.length > 1;
}

/** The badge's text: the number, capped so it stays a round mark. */
export function badgeText(count: number): string {
  return count > BADGE_MAX ? `${BADGE_MAX}+` : String(count);
}

function scrollTop(): void {
  const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  window.scrollTo({ top: 0, behavior: still ? "auto" : "smooth" });
}

/**
 * Switching pages: remembers where the page that is left was scrolled and brings the next one
 * back there (to its top the first time). A page reads its contents anew when shown, so the
 * place is taken once it is tall enough again, unless the person scrolls first.
 */
export function useTabSwitch(page: Page, setPage: (page: Page) => void): (next: Page) => void {
  const places = useRef(new Map<Page, number>());
  const pending = useRef<number | null>(null);
  useLayoutEffect(() => {
    const target = pending.current;
    pending.current = null;
    if (target === null) return undefined;
    window.scrollTo(0, target);
    if (target === 0 || window.scrollY >= target - 1) return undefined;
    const root = document.documentElement;
    const observer = new ResizeObserver(() => {
      window.scrollTo(0, target);
      if (window.scrollY >= target - 1) stop();
    });
    const stop = () => {
      observer.disconnect();
      window.clearTimeout(timer);
      window.removeEventListener("touchstart", stop);
      window.removeEventListener("wheel", stop);
    };
    const timer = window.setTimeout(stop, RESTORE_MS);
    observer.observe(document.body);
    observer.observe(root);
    window.addEventListener("touchstart", stop, { passive: true });
    window.addEventListener("wheel", stop, { passive: true });
    return stop;
  }, [page]);
  return useCallback(
    (next: Page) => {
      if (next === page) {
        scrollTop();
        return;
      }
      places.current.set(page, window.scrollY);
      pending.current = places.current.get(next) ?? 0;
      setPage(next);
    },
    [page, setPage],
  );
}

export function TabBar({
  pages,
  current,
  waiting,
  onSelect,
}: {
  readonly pages: readonly Page[];
  readonly current: Page;
  /** Questions and approvals waiting: the badge on the questions. */
  readonly waiting: number;
  readonly onSelect: (page: Page) => void;
}) {
  return (
    <nav data-testid="mobile-navigation" className="m-tabbar" aria-label={m("tabsLabel")}>
      {pages.map((entry) => {
        const badge = entry === "questions" && waiting > 0;
        return (
          <button
            key={entry}
            type="button"
            data-testid={`mobile-nav-${PAGE_TESTID[entry]}`}
            className="m-tab"
            aria-current={entry === current ? "page" : undefined}
            onClick={() => {
              onSelect(entry);
            }}
          >
            <span className="m-tab-icon">
              <Icon name={PAGE_ICON[entry]} />
              {badge ? (
                <span className="m-tab-badge" data-testid="mobile-nav-badge" aria-hidden="true">
                  {badgeText(waiting)}
                </span>
              ) : null}
            </span>
            <span className="m-tab-label">{m(PAGE_LABEL[entry])}</span>
            {badge ? (
              <span className="visually-hidden">
                {`, ${m("overviewQuestionsCount", { count: waiting })}`}
              </span>
            ) : null}
          </button>
        );
      })}
    </nav>
  );
}
