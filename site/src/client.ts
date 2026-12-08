// Progressive enhancement of the static page. Without this script every link still works: the
// main call to action offers the macOS installer (or GitHub while there is no release), sharing falls back to mailto, the stage is a plain
// ordered list, the showcase panels stand in a column and the video keeps its native controls.

import { gsap } from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";

import { contactWidget } from "./contactWidget";
import { analytics } from "./tracking";
import { heroBackground, systemGraphic } from "./system/loader";

import { MATOMO_SITE_ID, redirectTarget } from "./analytics";
import {
  type ClientHints,
  LANGUAGE_KEY,
  type Os,
  detectOs,
  redirectLang,
  suggestLang,
  tabTarget,
} from "./logic";
import { headerPopovers, rememberLanguage, storage, themeSwitch } from "./prefs";

function redirectRoot(): boolean {
  // Only the English landing page at the root redirects; the privacy page stays where it is.
  if (document.body.dataset["lang"] !== "en" || document.body.dataset["page"] !== "home") {
    return false;
  }
  // Only an explicit earlier choice redirects; the browser language just offers a hint.
  const target = redirectLang(storedLanguage());
  if (target === null) return false;
  // The query carries campaign parameters (utm_*, mtm_*); the language page counts the visit.
  window.location.replace(redirectTarget(target, window.location.search, window.location.hash));
  return true;
}

function storedLanguage(): string | null {
  try {
    return storage()?.getItem(LANGUAGE_KEY) ?? null;
  } catch {
    return null;
  }
}

function rememberChoice(lang: string): void {
  try {
    storage()?.setItem(LANGUAGE_KEY, lang);
  } catch {
    // Private mode: the hint may come back on the next visit.
  }
}

/**
 * One-time language hint on the English root page (render.ts `languageHints`): for a first visit
 * whose browser prefers another supported language, one small overlay in that language with a link
 * to it. It appears after the first paint and is positioned fixed below the header, so it neither
 * shifts the layout nor becomes the largest paint. Closing it (button or Escape) stores "en" as the
 * language choice, the same key the language links use; following the link stores the target.
 */
function languageHint(): void {
  if (document.body.dataset["lang"] !== "en" || document.body.dataset["page"] !== "home") return;
  const lang = suggestLang(storedLanguage(), navigator.languages);
  const template = document.getElementById("lang-hints");
  if (lang === null || !(template instanceof HTMLTemplateElement)) return;
  const source = template.content.querySelector(`[data-hint-lang="${lang}"]`);
  if (source === null) return;
  const hint = source.cloneNode(true) as HTMLElement;
  const header = document.querySelector(".header");
  const dismiss = (): void => {
    const focused = hint.contains(document.activeElement);
    rememberChoice("en");
    hint.remove();
    document.documentElement.style.removeProperty("--lang-hint-h");
    if (focused) document.getElementById("main")?.focus({ preventScroll: true });
  };
  hint.querySelector("a")?.addEventListener("click", () => {
    rememberChoice(lang);
  });
  hint.querySelector("[data-hint-dismiss]")?.addEventListener("click", dismiss);
  hint.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      dismiss();
    }
  });
  // Two frames: the page has painted (hero heading, stage) before the hint exists.
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      if (header === null) document.body.prepend(hint);
      else header.after(hint);
      // Reserve the hint's height in scroll-padding-top so focus scrolling clears it.
      const reserve = (): void => {
        if (!hint.isConnected) return;
        document.documentElement.style.setProperty(
          "--lang-hint-h",
          `${Math.ceil(hint.getBoundingClientRect().height) + 12}px`,
        );
      };
      reserve();
      if (typeof ResizeObserver !== "undefined") new ResizeObserver(reserve).observe(hint);
    });
  });
}

/** The visitor's desktop system, with Client Hints where the browser has them. */
function visitorOs(): Os {
  const hints = (navigator as Navigator & { userAgentData?: ClientHints }).userAgentData;
  return detectOs(navigator.userAgent, navigator.maxTouchPoints, hints);
}

/** Copies text; the Clipboard API where allowed, else a selection and the copy command. */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.append(area);
    area.select();
    let done: boolean;
    try {
      // eslint-disable-next-line @typescript-eslint/no-deprecated -- the only copy left when the Clipboard API is refused
      done = document.execCommand("copy");
    } catch {
      done = false;
    }
    area.remove();
    return done;
  }
}

/**
 * The one-line install: the two commands become tabs with the visitor's system first (macOS for
 * every other system), and each gets a copy button that says "Copied" for a moment and announces
 * it. The command is copied without its prompt.
 */
function installLine(os: Os): void {
  for (const root of document.querySelectorAll<HTMLElement>("[data-install]")) {
    const list = root.querySelector<HTMLElement>("[data-install-tabs]");
    const status = root.querySelector<HTMLElement>("[data-copy-status]");
    const tabs = [...root.querySelectorAll<HTMLButtonElement>("[data-install-tab]")];
    const panels = tabs.map((tab) =>
      document.getElementById(tab.getAttribute("aria-controls") ?? ""),
    );
    if (list === null || tabs.length < 2) continue;
    const select = (index: number, focus: boolean): void => {
      tabs.forEach((tab, i) => {
        const on = i === index;
        tab.setAttribute("aria-selected", String(on));
        tab.tabIndex = on ? 0 : -1;
        const panel = panels[i];
        if (panel) panel.hidden = !on;
      });
      if (focus) tabs[index]?.focus();
    };
    tabs.forEach((tab, i) => {
      const panel = panels[i];
      if (panel) {
        panel.setAttribute("role", "tabpanel");
        panel.setAttribute("aria-labelledby", tab.id);
      }
      tab.addEventListener("click", () => {
        select(i, false);
      });
      tab.addEventListener("keydown", (event) => {
        const rtl = document.documentElement.dir === "rtl";
        const target = tabTarget(event.key, i, tabs.length, rtl);
        if (target === null) return;
        event.preventDefault();
        select(target, true);
      });
    });
    list.hidden = false;
    root.classList.add("install--tabs");
    const first = tabs.findIndex((tab) => tab.dataset["installTab"] === os);
    select(first < 0 ? 0 : first, false);

    const copyLabel = root.dataset["copyText"] ?? "";
    const copied = root.dataset["copiedText"] ?? "";
    const failed = root.dataset["failedText"] ?? "";
    for (const button of root.querySelectorAll<HTMLButtonElement>("[data-copy]")) {
      const command = button.parentElement?.querySelector<HTMLElement>("[data-install-command]");
      const label = button.querySelector<HTMLElement>("[data-copy-label]");
      // The command without the prompt, which is drawn for orientation only.
      const text = button.dataset["copy"] ?? "";
      if (!command || label === null || text === "") continue;
      let reset = 0;
      button.hidden = false;
      button.addEventListener("click", () => {
        void copyText(text).then((ok) => {
          window.clearTimeout(reset);
          label.textContent = ok ? copied : copyLabel;
          button.dataset["copied"] = String(ok);
          if (status !== null) {
            // A fresh text, so a second copy is announced again.
            status.textContent = "";
            window.setTimeout(() => {
              status.textContent = ok ? copied : failed;
            }, 50);
          }
          if (!ok) {
            const range = document.createRange();
            range.selectNodeContents(command);
            window.getSelection()?.removeAllRanges();
            window.getSelection()?.addRange(range);
          }
          reset = window.setTimeout(() => {
            label.textContent = copyLabel;
            delete button.dataset["copied"];
          }, 2000);
        });
      });
    }
  }
}

function enableShare(): void {
  if (typeof navigator.share !== "function") return;
  const url =
    document.querySelector<HTMLLinkElement>('link[rel="canonical"]')?.href ?? window.location.href;
  for (const link of document.querySelectorAll<HTMLAnchorElement>("a[data-share]")) {
    link.addEventListener("click", (event) => {
      event.preventDefault();
      navigator.share({ title: document.title, url }).catch(() => {
        // Cancelled or refused: nothing to do, the mailto link stays as fallback.
      });
    });
  }
}

const REDUCED = "(prefers-reduced-motion: reduce)";

/**
 * Signature moment: while the stage card scrolls through the viewport, its five steps light up one
 * after another and the release bar fills. No pin, so no empty strip ever opens around the card.
 * Only from 768px and without reduced motion; gsap.matchMedia reverts every set state when that
 * changes, so the static list is never left half dimmed.
 */
function stage(): void {
  const band = document.querySelector<HTMLElement>("[data-stage]");
  if (band === null) return;
  const steps = band.querySelectorAll<HTMLElement>("[data-stage-step]");
  const fill = band.querySelector<HTMLElement>("[data-stage-fill]");
  if (steps.length === 0 || fill === null) return;
  gsap.registerPlugin(ScrollTrigger);
  const mm = gsap.matchMedia();
  mm.add(`(min-width: 768px) and (prefers-reduced-motion: no-preference)`, () => {
    // Dimmed, never faded out: 0.85 keeps inactive steps at >= 4.5:1 (WCAG 1.4.3), light and dark;
    // the active step stands out by moving into place, full opacity and the filling bar.
    gsap.set(steps, { opacity: 0.85, y: 10 });
    gsap.set(fill, { scaleX: 0 });
    const timeline = gsap.timeline({
      defaults: { ease: "power2.out" },
      scrollTrigger: {
        trigger: band,
        start: "top 75%",
        end: "bottom 45%",
        // Smoothing of the scrub: the steps follow the scroll with a short, soft lag.
        scrub: 0.8,
        invalidateOnRefresh: true,
      },
    });
    steps.forEach((step, i) => {
      timeline.to(step, { opacity: 1, y: 0, duration: 1 }, i);
      timeline.to(fill, { scaleX: (i + 1) / steps.length, duration: 1, ease: "none" }, i);
    });
  });
}

/**
 * Feature rows and bento cards enter from a small offset as they reach the viewport. They start
 * at partial opacity, so nothing is ever blank; with reduced motion nothing moves.
 */
function reveal(): void {
  if (window.matchMedia(REDUCED).matches || !("IntersectionObserver" in window)) return;
  const items = document.querySelectorAll<HTMLElement>(".row, .bento");
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        entry.target.classList.add("is-in");
        observer.unobserve(entry.target);
      }
    },
    { rootMargin: "0px 0px -10% 0px" },
  );
  for (const item of items) {
    // Already on screen (anchor jump, reload mid-page): show at once.
    if (item.getBoundingClientRect().top < window.innerHeight) continue;
    item.classList.add("reveal");
    observer.observe(item);
  }
}

/**
 * Turns the showcase strip into an ARIA tablist: one panel at a time, arrow keys (mirrored in RTL),
 * Home and End, no autoplay. Without JS every panel stays visible in a column.
 */
function showcase(): void {
  const root = document.querySelector<HTMLElement>("[data-showcase]");
  const list = root?.querySelector<HTMLElement>("[data-showcase-list]") ?? null;
  if (root === null || list === null) return;
  const tabs = [...list.querySelectorAll<HTMLButtonElement>("[data-showcase-tab]")];
  const panels = tabs.map((tab) =>
    document.getElementById(tab.getAttribute("aria-controls") ?? ""),
  );
  if (tabs.length < 2) return;
  list.setAttribute("role", "tablist");
  const select = (index: number, focus: boolean): void => {
    tabs.forEach((tab, i) => {
      const on = i === index;
      tab.setAttribute("aria-selected", String(on));
      tab.tabIndex = on ? 0 : -1;
      const panel = panels[i];
      if (panel) panel.hidden = !on;
    });
    if (focus) tabs[index]?.focus();
  };
  tabs.forEach((tab, i) => {
    tab.setAttribute("role", "tab");
    const panel = panels[i];
    if (panel) {
      panel.setAttribute("role", "tabpanel");
      panel.setAttribute("aria-labelledby", tab.id);
      panel.tabIndex = 0;
    }
    tab.addEventListener("click", () => {
      select(i, false);
    });
    tab.addEventListener("keydown", (event) => {
      const rtl = document.documentElement.dir === "rtl";
      const target = tabTarget(event.key, i, tabs.length, rtl);
      if (target === null) return;
      event.preventDefault();
      select(target, true);
    });
  });
  select(0, false);
}

/**
 * The hero video plays muted only while it is in view and the visitor allows motion. JS swaps the
 * native controls for one pause/play button; with reduced motion it waits for that button.
 */
function video(): void {
  const figure = document.querySelector<HTMLElement>("[data-video]");
  const el = figure?.querySelector<HTMLVideoElement>("video") ?? null;
  const toggle = figure?.querySelector<HTMLButtonElement>("[data-video-toggle]") ?? null;
  if (figure === null || el === null || toggle === null) return;
  const label = toggle.querySelector<HTMLElement>(".video__label");
  const reduced = window.matchMedia(REDUCED);
  let wanted = !reduced.matches;
  let visible = false;

  const show = (): void => {
    const playing = !el.paused;
    figure.dataset["state"] = playing ? "playing" : "paused";
    const text = (playing ? toggle.dataset["pause"] : toggle.dataset["play"]) ?? "";
    if (label !== null) label.textContent = text;
    toggle.setAttribute("aria-pressed", String(playing));
  };
  const sync = (): void => {
    if (wanted && visible) {
      // render.ts ships preload="none", so nothing loads until the video is wanted.
      el.preload = "auto";
      el.play().catch((error: unknown) => {
        // A pause() while play() still waits for data (scrolling past during loading) rejects with
        // AbortError. That is no refusal: keep wanting it, the next time in view plays again.
        // Before this, any rejection gave up for good and the frame froze on the poster.
        if (error instanceof DOMException && error.name === "AbortError") return;
        wanted = false;
        show();
      });
    } else {
      el.pause();
    }
  };
  // The poster <img> under the video stays visible until a real frame is decoded.
  const showFrame = (): void => {
    if (el.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA) figure.dataset["frame"] = "ready";
  };

  el.controls = false;
  toggle.hidden = false;
  el.addEventListener("loadeddata", showFrame);
  el.addEventListener("playing", showFrame);
  el.addEventListener("play", show);
  el.addEventListener("pause", show);
  toggle.addEventListener("click", () => {
    wanted = el.paused;
    visible = true;
    sync();
  });
  reduced.addEventListener("change", () => {
    if (reduced.matches) {
      wanted = false;
      sync();
    }
  });
  if ("IntersectionObserver" in window) {
    new IntersectionObserver(
      (entries) => {
        visible = entries.some((e) => e.isIntersecting);
        sync();
      },
      { threshold: 0.35 },
    ).observe(el);
  } else {
    visible = true;
    sync();
  }
  show();
}

function start(): void {
  if (redirectRoot()) return;
  document.documentElement.classList.add("js");
  const os = visitorOs();
  document.body.dataset["os"] = os;
  // After the redirect decision, so a redirected root visit never counts a page view.
  analytics(MATOMO_SITE_ID);
  rememberLanguage();
  headerPopovers();
  themeSwitch();
  languageHint();
  enableShare();
  showcase();
  stage();
  reveal();
  video();
  contactWidget();
  installLine(os);
  systemGraphic();
  heroBackground();
}

start();
