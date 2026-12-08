// Header preferences shared by the landing page (client.ts) and the docs (docs/client.ts): the
// remembered language choice, the language and menu popovers, and the theme switch. Pure DOM
// enhancement of what render.ts `languageSwitcher` and `themeSwitcher` render; without it the
// language links still work and the theme follows the system (or the head script's stored choice).

import { LANGUAGE_KEY, THEME_KEY } from "./logic";

export function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

export function rememberLanguage(): void {
  for (const link of document.querySelectorAll<HTMLAnchorElement>("a[data-lang]")) {
    link.addEventListener("click", () => {
      try {
        storage()?.setItem(LANGUAGE_KEY, link.dataset["lang"] ?? "en");
      } catch {
        // Private mode: the choice just is not remembered.
      }
    });
  }
}

type ThemeChoice = "system" | "light" | "dark";
const THEMES: readonly ThemeChoice[] = ["system", "light", "dark"];
const DARK_QUERY = "(prefers-color-scheme: dark)";

/** The scheme the page shows now: the explicit choice, else the system's. */
function themeScheme(choice: ThemeChoice): "light" | "dark" {
  if (choice !== "system") return choice;
  return window.matchMedia(DARK_QUERY).matches ? "dark" : "light";
}

/**
 * Theme switch (render.ts `themeSwitcher`): cycles System -> Light -> Dark. The head script has
 * already applied a stored choice before the first paint; this keeps <html data-theme>, the
 * stored choice and the button in step. Every change (also the system's while on "system")
 * dispatches `themechange` on document with `{ choice, scheme }`, so other layers (e.g. the hero
 * graphic) can follow; they may also observe data-theme on <html>.
 */
export function themeSwitch(): void {
  const root = document.documentElement;
  const stored = root.getAttribute("data-theme");
  let choice: ThemeChoice = stored === "light" || stored === "dark" ? stored : "system";
  const buttons = [...document.querySelectorAll<HTMLButtonElement>("[data-theme-toggle]")];
  const announce = (): void => {
    document.dispatchEvent(
      new CustomEvent("themechange", { detail: { choice, scheme: themeScheme(choice) } }),
    );
  };
  const paint = (): void => {
    const next = THEMES[(THEMES.indexOf(choice) + 1) % THEMES.length] ?? "system";
    for (const button of buttons) {
      const label = (c: ThemeChoice): string => button.dataset[c] ?? c;
      const name = (button.dataset["label"] ?? "{current}")
        .replace("{current}", label(choice))
        .replace("{next}", label(next));
      button.dataset["choice"] = choice;
      button.setAttribute("aria-label", name);
      button.title = name;
      button.hidden = false;
    }
  };
  for (const button of buttons) {
    button.addEventListener("click", () => {
      choice = THEMES[(THEMES.indexOf(choice) + 1) % THEMES.length] ?? "system";
      if (choice === "system") root.removeAttribute("data-theme");
      else root.setAttribute("data-theme", choice);
      try {
        if (choice === "system") storage()?.removeItem(THEME_KEY);
        else storage()?.setItem(THEME_KEY, choice);
      } catch {
        // Private mode: the choice holds for this page only.
      }
      paint();
      announce();
    });
  }
  window.matchMedia(DARK_QUERY).addEventListener("change", () => {
    if (choice === "system") announce();
  });
  paint();
}

/**
 * Header popovers built on details/summary (language switcher, mobile menu): the native element
 * already opens with Enter/Space and works without JS. This adds Escape (closes and returns focus
 * to the toggle), closing on an outside click or when focus leaves, and for the language list
 * arrow keys, Home and End between the entries; opening the list focuses the current language.
 */
export function headerPopovers(): void {
  const popovers = document.querySelectorAll<HTMLDetailsElement>(
    "details[data-langs], details.menu",
  );
  for (const details of popovers) {
    const summary = details.querySelector("summary");
    if (summary === null) continue;
    const links = (): HTMLAnchorElement[] => [
      ...details.querySelectorAll<HTMLAnchorElement>("li a"),
    ];
    const close = (focusToggle: boolean): void => {
      if (!details.open) return;
      details.open = false;
      if (focusToggle) summary.focus();
    };
    details.addEventListener("toggle", () => {
      if (!details.open || !details.hasAttribute("data-langs")) return;
      // Only for a keyboard opening; a mouse click keeps the focus where the pointer is.
      if (document.activeElement !== summary || !summary.matches(":focus-visible")) return;
      (links().find((a) => a.hasAttribute("aria-current")) ?? links()[0])?.focus();
    });
    details.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && details.open) {
        event.preventDefault();
        close(true);
        return;
      }
      if (!details.open || !details.hasAttribute("data-langs")) return;
      const all = links();
      const at = all.indexOf(document.activeElement as HTMLAnchorElement);
      const go = (index: number): void => {
        event.preventDefault();
        all[(index + all.length) % all.length]?.focus();
      };
      if (event.key === "ArrowDown") go(at + 1);
      else if (event.key === "ArrowUp") go(at < 0 ? all.length - 1 : at - 1);
      else if (event.key === "Home") go(0);
      else if (event.key === "End") go(all.length - 1);
    });
    details.addEventListener("focusout", (event) => {
      const next = event.relatedTarget;
      if (next instanceof Node && !details.contains(next)) close(false);
    });
    // Activating a link inside (an in-page anchor in the mobile menu) closes the popover, so it
    // does not cover the section it just scrolled to.
    details.addEventListener("click", (event) => {
      if (event.target instanceof Element && event.target.closest("li a") !== null) close(false);
    });
    document.addEventListener("click", (event) => {
      if (event.target instanceof Node && !details.contains(event.target)) close(false);
    });
  }
}
