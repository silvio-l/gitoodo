// Part of the page script (client.ts): places the system graphic's label chips, shows a node's
// explanation on hover or focus, owns the pause control and loads the WebGL layers lazily as
// module scripts beside client.js (system.js and hero.js share one three.js chunk). Nothing here
// imports three.js, so the page script stays small.

import { WIDE_QUERY } from "./model";
import { heroLayer, systemMode, type MotionEnv } from "./fallback";

import { ANIMATED_EVENT, MOTION_EVENT, STATIC_EVENT } from "./events";

const REDUCED = "(prefers-reduced-motion: reduce)";

function hasWebGL2(): boolean {
  try {
    const canvas = document.createElement("canvas");
    const gl = canvas.getContext("webgl2", { failIfMajorPerformanceCaveat: true });
    if (gl === null) return false;
    gl.getExtension("WEBGL_lose_context")?.loseContext();
    return true;
  } catch {
    return false;
  }
}

function env(webgl: boolean): MotionEnv {
  const nav = navigator as Navigator & {
    connection?: { saveData?: boolean };
    deviceMemory?: number;
  };
  return {
    reducedMotion: window.matchMedia(REDUCED).matches,
    webgl,
    saveData: nav.connection?.saveData === true,
    deviceMemory: nav.deviceMemory,
    cores: nav.hardwareConcurrency > 0 ? nav.hardwareConcurrency : undefined,
  };
}

/** Loads a module script that sits beside client.js (CSP: script-src 'self'). */
function loadModule(name: string): void {
  const client = document.querySelector<HTMLScriptElement>('script[src$="assets/client.js"]');
  if (client === null) return;
  const script = document.createElement("script");
  script.type = "module";
  script.src = new URL(name, client.src).href;
  document.head.append(script);
}

/**
 * Puts every chip and label tag at its static position for the current layout and shows the still
 * frame's tags and worker slots again (after the scene has moved them).
 */
function placeChips(section: HTMLElement): void {
  const key = window.matchMedia(WIDE_QUERY).matches ? "wide" : "tall";
  for (const chip of section.querySelectorAll<HTMLElement>("[data-sys-chip], [data-sys-tag]")) {
    const [x, y] = (chip.dataset[key] ?? "0,0").split(",").map(Number);
    chip.style.left = `${String(x ?? 0)}%`;
    chip.style.top = `${String(y ?? 0)}%`;
    chip.dataset["placed"] = "";
  }
  for (const tag of section.querySelectorAll<HTMLElement>("[data-sys-tag]")) {
    const label = tag.dataset[key === "wide" ? "still" : "stillTall"] ?? "";
    tag.className = label === "" ? "sys__tag" : `sys__tag sys__tag--${label}`;
    tag.hidden = label === "";
    const text = tag.querySelector(".sys__tag-label");
    if (text !== null) text.textContent = label;
  }
  const slots = section.querySelector<HTMLElement>("[data-sys-slots]");
  const busy = Number(slots?.dataset["still"] ?? 0);
  slots?.querySelectorAll("i").forEach((pip, i) => pip.classList.toggle("is-on", i < busy));
}

function explanations(section: HTMLElement): void {
  const line = section.querySelector<HTMLElement>("[data-sys-line]");
  const explain = section.querySelector<HTMLElement>("[data-sys-explain]");
  if (line === null || explain === null) return;
  let pinned: HTMLElement | null = null;
  // The last hovered chip keeps its explanation after the pointer leaves, so it can be
  // reached and read (WCAG 1.4.13); another chip or Escape (anywhere) dismisses it.
  let hovered: HTMLElement | null = null;
  const show = (chip: HTMLElement | null): void => {
    for (const c of section.querySelectorAll<HTMLElement>("[data-sys-chip]")) {
      c.setAttribute("aria-expanded", String(c === chip));
    }
    const source =
      chip === null
        ? null
        : document.getElementById(`sys-explain-${chip.dataset["sysChip"] ?? ""}`);
    if (source === null) {
      explain.hidden = true;
      line.hidden = false;
      return;
    }
    explain.replaceChildren(...[...source.childNodes].map((n) => n.cloneNode(true)));
    explain.hidden = false;
    line.hidden = true;
  };
  for (const chip of section.querySelectorAll<HTMLElement>("[data-sys-chip]")) {
    chip.removeAttribute("aria-expanded");
    chip.addEventListener("pointerenter", () => {
      hovered = chip;
      show(chip);
    });
    chip.addEventListener("focus", () => {
      show(chip);
    });
    chip.addEventListener("blur", () => {
      pinned = null;
      show(hovered);
    });
    // Touch has no hover: a tap pins the explanation until the next tap.
    chip.addEventListener("click", () => {
      pinned = pinned === chip ? null : chip;
      show(pinned);
    });
  }
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    pinned = null;
    hovered = null;
    show(null);
  });
}

/** The pause control; it pauses the system graphic and the hero layer together. */
function toggle(section: HTMLElement): void {
  const button = section.querySelector<HTMLButtonElement>("[data-sys-toggle]");
  if (button === null) return;
  const label = button.querySelector<HTMLElement>(".sys__toggle-label");
  const set = (paused: boolean): void => {
    document.documentElement.dataset["motion"] = paused ? "paused" : "running";
    button.setAttribute("aria-pressed", String(paused));
    if (label !== null)
      label.textContent = (paused ? button.dataset["play"] : button.dataset["pause"]) ?? "";
    document.dispatchEvent(new CustomEvent(MOTION_EVENT, { detail: { paused } }));
  };
  button.addEventListener("click", () => {
    set(document.documentElement.dataset["motion"] !== "paused");
  });
  section.addEventListener(ANIMATED_EVENT, () => {
    button.hidden = false;
  });
  section.addEventListener(STATIC_EVENT, () => {
    button.hidden = true;
    placeChips(section);
  });
}

/**
 * Runs `cb` once the page has loaded and the main thread is idle, so WebGL probes and the
 * three.js chunk never compete with the hero's first paint (LCP).
 */
function afterLoadIdle(cb: () => void): void {
  const idle = (): void => {
    if ("requestIdleCallback" in window) window.requestIdleCallback(cb, { timeout: 2500 });
    else setTimeout(cb, 600);
  };
  if (document.readyState === "complete") idle();
  else window.addEventListener("load", idle, { once: true });
}

/** The system graphic below the hero: static frame first, WebGL when the section comes near. */
export function systemGraphic(): void {
  const section = document.querySelector<HTMLElement>("[data-sys-section]");
  if (section === null) return;
  placeChips(section);
  window.matchMedia(WIDE_QUERY).addEventListener("change", () => {
    if (section.dataset["mode"] !== "animated") placeChips(section);
  });
  explanations(section);
  toggle(section);
  if (!("IntersectionObserver" in window)) return;
  afterLoadIdle(() => {
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((e) => e.isIntersecting)) return;
        observer.disconnect();
        if (systemMode(env(hasWebGL2())) === "animated") loadModule("system.js");
      },
      { rootMargin: "400px 0px" },
    );
    observer.observe(section);
  });
}

/** The hero's background layer: only after load and idle, never on constrained devices. */
export function heroBackground(): void {
  const mount = document.querySelector<HTMLElement>("[data-hero-3d]");
  if (mount === null) return;
  afterLoadIdle(() => {
    if (heroLayer(env(hasWebGL2()))) loadModule("hero.js");
  });
}
