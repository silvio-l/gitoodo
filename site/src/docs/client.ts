// Browser script of the web docs (#745): search over the page's own index (fetched from the same
// origin on first use, no external service), copy buttons on code blocks and the page menu on narrow
// screens, plus the landing page's language and theme switch (../prefs). Every page works without
// it; the controls it needs start hidden.

import { headerPopovers, rememberLanguage, themeSwitch } from "../prefs";

interface Entry {
  readonly u: string;
  readonly t: string;
  readonly s: string;
  readonly h: readonly (readonly [string, string])[];
  readonly b: string;
}

interface Hit {
  readonly href: string;
  readonly title: string;
  readonly context: string;
  readonly score: number;
}

const MAX_HITS = 8;

function fold(text: string): string {
  return text.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase();
}

/** Best matches of `query` in the index: title, then heading, then body text. */
export function search(entries: readonly Entry[], query: string): Hit[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const hits: Hit[] = [];
  for (const entry of entries) {
    const title = fold(entry.t);
    const body = fold(entry.b);
    let score = 0;
    let anchor: readonly [string, string] | undefined;
    let all = true;
    for (const word of words) {
      const heading = entry.h.find(([, text]) => fold(text).includes(word));
      if (title.includes(word)) score += title.startsWith(word) ? 12 : 8;
      else if (heading !== undefined) {
        score += 5;
        anchor ??= heading;
      } else if (body.includes(word)) score += 1;
      else all = false;
    }
    if (!all) continue;
    let context = entry.s;
    if (anchor !== undefined) context = `${entry.s} › ${anchor[1]}`;
    else {
      const at = body.indexOf(words[0] ?? "");
      if (at >= 0 && !title.includes(words[0] ?? "")) {
        // Cut at word boundaries, so the snippet never starts or ends inside a word.
        let start = Math.max(0, at - 40);
        while (start > 0 && start < at && !/\s/.test(entry.b.charAt(start - 1))) start += 1;
        let end = Math.min(entry.b.length, at + 80);
        while (end < entry.b.length && end > at && !/\s/.test(entry.b.charAt(end))) end -= 1;
        const more = end < entry.b.length ? " …" : "";
        context = `${start > 0 ? "… " : ""}${entry.b.slice(start, end).trim()}${more}`;
      }
    }
    hits.push({
      href: anchor === undefined ? entry.u : `${entry.u}#${anchor[0]}`,
      title: entry.t,
      context,
      score,
    });
  }
  return hits.sort((a, b) => b.score - a.score).slice(0, MAX_HITS);
}

function setupSearch(body: HTMLElement): void {
  const input = document.getElementById("docs-search-input");
  const list = document.getElementById("docs-search-results");
  if (!(input instanceof HTMLInputElement) || list === null) return;
  const root = body.dataset["docsRoot"] ?? "";
  const indexUrl = body.dataset["searchIndex"] ?? "";
  let entries: Promise<Entry[]> | null = null;
  let active = -1;

  const load = () => {
    entries ??= fetch(indexUrl)
      .then((r) => (r.ok ? (r.json() as Promise<Entry[]>) : []))
      .catch(() => []);
    return entries;
  };
  const options = () => Array.from(list.querySelectorAll<HTMLAnchorElement>("[role=option]"));
  const select = (index: number) => {
    const all = options();
    active = all.length === 0 ? -1 : (index + all.length) % all.length;
    all.forEach((a, i) => {
      a.setAttribute("aria-selected", String(i === active));
    });
    const current = all[active];
    if (current === undefined) input.removeAttribute("aria-activedescendant");
    else {
      input.setAttribute("aria-activedescendant", current.id);
      current.scrollIntoView({ block: "nearest" });
    }
  };
  const close = () => {
    list.hidden = true;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
    active = -1;
  };
  const status = document.getElementById("docs-search-status");
  let announce: ReturnType<typeof setTimeout> | undefined;
  const say = (text: string) => {
    clearTimeout(announce);
    if (status === null) return;
    if (text === "") {
      status.textContent = "";
      return;
    }
    announce = setTimeout(() => {
      status.textContent = text;
    }, 400);
  };
  const render = async () => {
    const query = input.value.trim();
    if (query === "") {
      say("");
      close();
      list.replaceChildren();
      return;
    }
    const hits = search(await load(), query);
    if (input.value.trim() !== query) return;
    list.replaceChildren();
    if (hits.length === 0) {
      const empty = document.createElement("p");
      empty.className = "docs-search__empty";
      empty.textContent = (list.dataset["empty"] ?? "").replace("{query}", query);
      list.append(empty);
      say(empty.textContent);
    } else {
      say((status?.dataset["count"] ?? "").replace("{count}", String(hits.length)));
    }
    hits.forEach((hit, i) => {
      const a = document.createElement("a");
      a.id = `docs-search-hit-${String(i)}`;
      a.href = root + hit.href;
      a.setAttribute("role", "option");
      a.setAttribute("aria-selected", "false");
      a.dataset["testid"] = `docs-search-hit-${String(i)}`;
      a.tabIndex = -1;
      const title = document.createElement("span");
      title.className = "docs-search__title";
      // Hits may be English pages inside an Arabic frame: each line takes its own direction.
      title.dir = "auto";
      title.textContent = hit.title;
      const context = document.createElement("span");
      context.className = "docs-search__context";
      context.dir = "auto";
      context.textContent = hit.context;
      a.append(title, context);
      list.append(a);
    });
    list.hidden = false;
    input.setAttribute("aria-expanded", "true");
    active = -1;
  };

  input.addEventListener("focus", () => void load());
  input.addEventListener("input", () => void render());
  input.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (list.hidden) void render();
      select(active + 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      select(active - 1);
    } else if (event.key === "Enter") {
      const target = options()[active < 0 ? 0 : active];
      if (target !== undefined) {
        event.preventDefault();
        window.location.href = target.href;
      }
    } else if (event.key === "Escape") {
      if (!list.hidden) {
        event.preventDefault();
        close();
      } else input.value = "";
    }
  });
  document.addEventListener("click", (event) => {
    const search = input.closest(".docs-search");
    if (search !== null && event.target instanceof Node && !search.contains(event.target)) close();
  });
  document.addEventListener("keydown", (event) => {
    const target = event.target;
    const typing =
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      (target instanceof HTMLElement && target.isContentEditable);
    if (event.key === "/" && !typing && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      input.focus();
    }
  });
  // A link to the docs with ?q= opens the search with that query.
  const query = new URLSearchParams(window.location.search).get("q");
  if (query !== null && query !== "") {
    input.value = query;
    input.focus();
    void render();
  }
}

function setupCopy(body: HTMLElement): void {
  const copied = body.dataset["copied"] ?? "Copied";
  // The clipboard API exists only in secure contexts (https, localhost); elsewhere the buttons stay hidden.
  if (!window.isSecureContext || !("clipboard" in navigator)) return;
  for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-copy]")) {
    const code = button.parentElement?.querySelector("code");
    if (code === null || code === undefined) continue;
    const label = button.textContent;
    button.hidden = false;
    button.addEventListener("click", () => {
      void navigator.clipboard.writeText(code.textContent).then(() => {
        button.textContent = copied;
        button.dataset["state"] = "copied";
        window.setTimeout(() => {
          button.textContent = label;
          delete button.dataset["state"];
        }, 1600);
      });
    });
  }
}

function setupMenu(): void {
  const button = document.querySelector<HTMLButtonElement>(".docs-menu");
  const nav = document.getElementById("docs-nav");
  if (button === null || nav === null) return;
  button.hidden = false;
  document.body.classList.add("docs--js");
  const set = (open: boolean) => {
    button.setAttribute("aria-expanded", String(open));
    nav.classList.toggle("docs-nav--open", open);
  };
  button.addEventListener("click", () => {
    set(button.getAttribute("aria-expanded") !== "true");
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && button.getAttribute("aria-expanded") === "true") {
      set(false);
      button.focus();
    }
  });
}

function start(): void {
  const body = document.body;
  setupSearch(body);
  setupCopy(body);
  setupMenu();
  rememberLanguage();
  headerPopovers();
  themeSwitch();
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();
}
