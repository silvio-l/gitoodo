// Contact launcher, greeting and panel (markup: contactWidget() in render.ts). Wires the pure model
// in contact.ts to the page: one request per send through fetch, nothing stored except the
// greeting flag, the draft only in memory while the page is open. A sent message is announced on
// document (CONTACT_SENT_EVENT) with its kind only; tracking.ts counts it, opt-out included.

import { CONTACT_SENT_EVENT, contactKind } from "./analytics";
import {
  buildRequest,
  canSend,
  CATEGORIES,
  deliver,
  type Draft,
  type Fetcher,
  GREETING_KEY,
  offersMail,
  type RelayConfig,
  type Status,
  type StatusTexts,
  statusText,
} from "./contact";

/** Delay before the greeting, so it never competes with the hero's first read. */
const GREETING_DELAY_MS = 6000;

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

function newKey(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) return crypto.randomUUID();
  return `k${Date.now().toString(36)}${Math.random().toString(36).slice(2, 12)}`;
}

/** Elements that take Tab inside the open panel, in document order. */
function focusables(root: HTMLElement): HTMLElement[] {
  return [
    ...root.querySelectorAll<HTMLElement>(
      "a[href], button:not([disabled]), input:not([disabled]):not([tabindex='-1']), textarea:not([disabled])",
    ),
  ].filter((el) => el.offsetParent !== null || el === document.activeElement);
}

/** Whether the shown bubble overlaps the element's box, even partly. */
function covers(bubble: HTMLElement, el: Element): boolean {
  if (el === document.body || el === document.documentElement) return false;
  const a = bubble.getBoundingClientRect();
  const b = el.getBoundingClientRect();
  if (a.width === 0 || b.width === 0) return false;
  return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
}

export function contactWidget(fetcher: Fetcher = (url, init) => window.fetch(url, init)): void {
  const root = document.querySelector<HTMLElement>("[data-contact]");
  if (root === null) return;
  const launcher = root.querySelector<HTMLButtonElement>("[data-contact-launcher]");
  const panel = root.querySelector<HTMLDialogElement>("[data-contact-panel]");
  const form = root.querySelector<HTMLFormElement>("[data-contact-form]");
  const statusLine = root.querySelector<HTMLElement>("[data-contact-status]");
  const mail = root.querySelector<HTMLElement>("[data-contact-mail]");
  const done = root.querySelector<HTMLElement>("[data-contact-done]");
  const send = root.querySelector<HTMLButtonElement>("[data-contact-send]");
  const greeting = root.querySelector<HTMLElement>("[data-contact-greeting]");
  const textsEl = root.querySelector<HTMLTemplateElement>("template[data-contact-texts]");
  if (
    launcher === null ||
    panel === null ||
    form === null ||
    statusLine === null ||
    mail === null ||
    done === null ||
    send === null ||
    textsEl === null ||
    typeof panel.showModal !== "function"
  ) {
    return;
  }
  const texts = JSON.parse(textsEl.content.textContent) as StatusTexts;
  const config: RelayConfig = {
    url: root.dataset["relay"] ?? "",
    sender: root.dataset["sender"] ?? "",
  };
  const lang = root.dataset["lang"] ?? document.documentElement.lang;
  const message = form.elements.namedItem("message") as HTMLTextAreaElement;
  const email = form.elements.namedItem("email") as HTMLInputElement;
  const website = form.elements.namedItem("website") as HTMLInputElement;
  const fieldError = (field: "message" | "email"): HTMLElement | null =>
    form.querySelector<HTMLElement>(`[data-contact-error="${field}"]`);

  let status: Status = { kind: "idle" };
  let key = newKey();
  let timer: number | undefined;
  let opener: HTMLElement = launcher;
  // The launch notice "Notify me at launch" filled in, until a message is sent.
  let notice: string | null = null;

  const draft = (): Draft => {
    const picked = form.querySelector<HTMLInputElement>("input[name=category]:checked")?.value;
    const category = CATEGORIES.find((c) => c === picked) ?? null;
    return {
      category,
      message: message.value,
      email: email.value,
      website: website.value,
    };
  };

  const render = (): void => {
    const now = Date.now();
    statusLine.textContent = statusText(status, texts, lang, now);
    statusLine.dataset["kind"] = status.kind;
    const sent = status.kind === "sent";
    form.hidden = sent;
    done.hidden = !sent;
    mail.hidden = !offersMail(status);
    send.disabled = !canSend(status, now);
    send.setAttribute("aria-busy", String(status.kind === "sending"));
    // A check error sits right under its field and joins its description (#1083).
    for (const [field, input] of [
      ["message", message],
      ["email", email],
    ] as const) {
      const invalid = status.kind === "invalid" && status.field === field;
      input.setAttribute("aria-invalid", String(invalid));
      const error = fieldError(field);
      if (error === null) continue;
      error.textContent = invalid ? statusLine.textContent : "";
      error.hidden = !invalid;
      const hint = `contact-${field}-hint`;
      input.setAttribute("aria-describedby", invalid ? `${error.id} ${hint}` : hint);
    }
    window.clearTimeout(timer);
    if (status.kind === "rateLimited" || status.kind === "unavailable") {
      // Count down in the status line; the button comes back once Retry-After is over.
      const left = status.until - now;
      if (left > 0) timer = window.setTimeout(render, Math.min(left, 30_000));
    }
  };

  /**
   * Brings what a new status says into the panel's view (it scrolls on short windows), so a send
   * never looks like nothing happened (#1083): the field's error, or the status line and the mail
   * fallback below it.
   */
  const reveal = (): void => {
    if (!panel.open || status.kind === "idle") return;
    const target =
      status.kind === "invalid" ? fieldError(status.field) : mail.hidden ? statusLine : mail;
    if (target === null || target.hidden) return;
    target.scrollIntoView({ block: "nearest", inline: "nearest" });
    if (target === mail) statusLine.scrollIntoView({ block: "nearest", inline: "nearest" });
  };

  const setStatus = (next: Status): void => {
    status = next;
    render();
    reveal();
  };

  // A changed draft is a new message for the relay's idempotency; an unchanged retry is not.
  form.addEventListener("input", () => {
    key = newKey();
    if (status.kind === "invalid" || status.kind === "rejected") setStatus({ kind: "idle" });
  });

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const now = Date.now();
    if (!canSend(status, now)) return;
    const built = buildRequest(config, draft(), {
      lang,
      path: window.location.pathname,
      idempotencyKey: key,
    });
    if ("invalid" in built) {
      (built.invalid === "message" ? message : email).focus();
      setStatus({ kind: "invalid", field: built.invalid });
      return;
    }
    setStatus({ kind: "sending" });
    const sending = draft();
    void deliver(fetcher, built.request, Date.now).then((next) => {
      if (next.kind === "sent") {
        form.reset();
        key = newKey();
        const kind = contactKind({ category: sending.category, message: sending.message, notice });
        notice = null;
        document.dispatchEvent(new CustomEvent(CONTACT_SENT_EVENT, { detail: kind }));
      }
      setStatus(next);
      if (next.kind === "sent") {
        root.querySelector<HTMLButtonElement>("[data-contact-again]")?.focus();
      }
    });
  });

  root.querySelector<HTMLButtonElement>("[data-contact-again]")?.addEventListener("click", () => {
    setStatus({ kind: "idle" });
    message.focus();
  });

  // While the greeting shows: Escape closes it, and so does focus landing on anything it covers
  // (WCAG 2.4.11), so a keyboard walk never stops under the fixed bubble.
  const onGreetingKey = (event: KeyboardEvent): void => {
    if (event.key !== "Escape" || panel.open) return;
    const inside = greeting?.contains(document.activeElement) === true;
    hideGreeting();
    if (inside) launcher.focus();
  };
  const onGreetingFocus = (event: FocusEvent): void => {
    const target = event.target;
    if (greeting === null || !(target instanceof Element) || root.contains(target)) return;
    if (covers(greeting, target)) hideGreeting();
  };
  const hideGreeting = (): void => {
    if (greeting !== null) greeting.hidden = true;
    document.removeEventListener("keydown", onGreetingKey);
    document.removeEventListener("focusin", onGreetingFocus);
    storage()?.setItem(GREETING_KEY, "1");
  };

  const open = (from: HTMLElement): void => {
    hideGreeting();
    opener = from;
    if (panel.open) return;
    panel.showModal();
    launcher.setAttribute("aria-expanded", "true");
    root.dataset["open"] = "";
    render();
    (status.kind === "sent"
      ? root.querySelector<HTMLButtonElement>("[data-contact-again]")
      : message
    )?.focus();
  };

  const close = (): void => {
    if (panel.open) panel.close();
  };

  // Escape (cancel), the close button and a click on the backdrop all end here.
  panel.addEventListener("close", () => {
    launcher.setAttribute("aria-expanded", "false");
    delete root.dataset["open"];
    (opener.isConnected ? opener : launcher).focus();
  });
  panel.addEventListener("click", (event) => {
    if (event.target === panel) close();
  });
  // Keep Tab inside the panel (the browser's own trap lets it leave to the address bar).
  panel.addEventListener("keydown", (event) => {
    if (event.key !== "Tab") return;
    const items = focusables(panel);
    const first = items[0];
    const last = items[items.length - 1];
    if (first === undefined || last === undefined) return;
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  });
  root.querySelector<HTMLButtonElement>("[data-contact-close]")?.addEventListener("click", close);

  launcher.addEventListener("click", () => {
    if (panel.open) close();
    else open(launcher);
  });
  for (const link of document.querySelectorAll<HTMLElement>("[data-contact-open]")) {
    link.addEventListener("click", (event) => {
      event.preventDefault();
      // "Notify me at launch" (render.ts notifyButton) fills in its message, never over a draft.
      const prefill = link.dataset["contactMessage"];
      const filled = prefill !== undefined && message.value.trim() === "";
      if (filled) {
        message.value = prefill;
        notice = prefill;
        const other = form.querySelector<HTMLInputElement>('input[name=category][value="other"]');
        if (other !== null && form.querySelector("input[name=category]:checked") === null) {
          other.checked = true;
        }
      }
      open(link);
      // The message is there; what is left to type is the address to notify.
      if (filled && status.kind !== "sent") email.focus();
    });
  }
  launcher.hidden = false;
  // Lets the share bar make room for the launcher on phones (site.css).
  document.documentElement.dataset["contact"] = "";

  // The greeting: once per browser, after a pause and only once the visitor has scrolled a bit
  // (or right after the pause on pages without a hero).
  if (greeting === null || storage()?.getItem(GREETING_KEY) !== null) return;
  root
    .querySelector<HTMLButtonElement>("[data-contact-greeting-open]")
    ?.addEventListener("click", () => {
      open(launcher);
    });
  root
    .querySelector<HTMLButtonElement>("[data-contact-greeting-dismiss]")
    ?.addEventListener("click", () => {
      hideGreeting();
      launcher.focus();
    });
  const hero = document.querySelector<HTMLElement>(".hero");
  const ready = (): boolean =>
    hero === null || window.scrollY > Math.min(hero.offsetHeight * 0.5, window.innerHeight * 0.6);
  window.setTimeout(() => {
    const show = (): void => {
      if (panel.open || storage()?.getItem(GREETING_KEY) !== null) return;
      greeting.hidden = false;
      document.addEventListener("keydown", onGreetingKey);
      document.addEventListener("focusin", onGreetingFocus);
      storage()?.setItem(GREETING_KEY, "1");
      // Focus already under the bubble when it appears: do not show it over that.
      const active = document.activeElement;
      if (active instanceof Element && !root.contains(active) && covers(greeting, active)) {
        hideGreeting();
      }
    };
    if (ready()) {
      show();
      return;
    }
    const onScroll = (): void => {
      if (!ready()) return;
      window.removeEventListener("scroll", onScroll);
      show();
    };
    window.addEventListener("scroll", onScroll, { passive: true });
  }, GREETING_DELAY_MS);
}
