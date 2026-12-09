import { afterEach, expect, it, vi } from "vitest";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

it.each([true, false])(
  "updates video playback when reduced motion changes (visible: %s)",
  async (visible) => {
    const reduced = Object.assign(new EventTarget(), { matches: false });
    const setReduced = (matches: boolean): void => {
      reduced.matches = matches;
      reduced.dispatchEvent(new Event("change"));
    };
    const el = Object.assign(new EventTarget(), {
      paused: true,
      play: vi.fn(() => {
        el.paused = false;
        return Promise.resolve();
      }),
      pause: () => {
        el.paused = true;
      },
    });
    const toggle = Object.assign(new EventTarget(), {
      dataset: {},
      querySelector: () => null,
      setAttribute: () => undefined,
    });
    const figure = {
      dataset: {},
      querySelector: (selector: string) => (selector === "video" ? el : toggle),
    };
    const observers = new Map<unknown, (entries: { isIntersecting: boolean }[]) => void>();
    class Observer {
      constructor(private readonly callback: (entries: { isIntersecting: boolean }[]) => void) {}
      observe(target: unknown): void {
        observers.set(target, this.callback);
      }
    }
    vi.stubGlobal("IntersectionObserver", Observer);
    vi.stubGlobal("window", {
      IntersectionObserver: Observer,
      location: { hostname: "localhost", pathname: "/" },
      matchMedia: (query: string) =>
        query === "(prefers-reduced-motion: reduce)" ? reduced : new EventTarget(),
    });
    vi.stubGlobal("document", {
      body: { dataset: {} },
      documentElement: { classList: { add: vi.fn() }, getAttribute: () => null },
      querySelector: (selector: string) => (selector === "[data-video]" ? figure : null),
      querySelectorAll: () => [],
      addEventListener: () => undefined,
    });

    await import("./client");
    const notify = observers.get(el);
    if (notify === undefined) throw new Error("The client did not observe the video");

    notify([{ isIntersecting: true }]);
    expect(el.paused).toBe(false);
    setReduced(true);
    expect(el.paused).toBe(true);

    notify([{ isIntersecting: visible }]);
    expect(el.paused).toBe(true);
    setReduced(false);
    expect(el.paused).toBe(!visible);

    notify([{ isIntersecting: true }]);
    expect(el.paused).toBe(false);
  },
);
