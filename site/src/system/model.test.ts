import { readFileSync } from "node:fs";
import { join } from "node:path";

import { describe, expect, it } from "vitest";

import { SITE_LANGS } from "../logic";
import { SYSTEM_COPY } from "./copy";
import {
  DASHED,
  FAINT,
  LAYOUTS,
  LOOP,
  STATIONS,
  LABELS,
  LOCAL_SLOTS,
  SLOTS_PER_HOST,
  STILL,
  TOKENS,
  UNDRAWN,
  WORKERS,
  activeNodes,
  busySlots,
  stays,
  tagAt,
  tagPlace,
  workersAt,
  arrowHead,
  chipPlace,
  chipPercent,
  duration,
  edge,
  frame,
  layoutFor,
  node,
  project,
  statusAt,
  tokenAt,
  type Layout,
  type NodeId,
  type StateId,
} from "./model";
import { renderSystem } from "./section";

const layouts = Object.values(LAYOUTS);

/** The node a token sits at, sampled every 50 ms over one loop. */
function visits(layout: Layout, id: string): NodeId[] {
  const token = TOKENS.find((t) => t.id === id);
  if (token === undefined) throw new Error(id);
  const seen: NodeId[] = [];
  for (let t = token.offset; t < token.offset + LOOP - 0.01; t += 0.05) {
    const at = tokenAt(layout, token, t).at;
    if (at !== null && seen.at(-1) !== at) seen.push(at);
  }
  return seen;
}

describe("system graphic: scene model", () => {
  it.each(layouts)(
    "$id: every station and worker is a node, every edge joins two nodes",
    (layout) => {
      for (const id of [...STATIONS, ...WORKERS]) expect(() => node(layout, id)).not.toThrow();
      for (const e of layout.edges) {
        expect(() => node(layout, e.from)).not.toThrow();
        expect(() => node(layout, e.to)).not.toThrow();
        expect(e.points.length).toBeGreaterThanOrEqual(2);
      }
    },
  );

  it.each(layouts)("$id: edges start and end on their nodes", (layout) => {
    for (const e of layout.edges) {
      const [first, last] = [e.points[0], e.points.at(-1)];
      const a = node(layout, e.from);
      const b = node(layout, e.to);
      expect([first?.[0], first?.[1]]).toEqual([a.x, a.z]);
      expect([last?.[0], last?.[1]]).toEqual([b.x, b.z]);
    }
  });

  it("the main issue starts as an idea, goes through the app into the forge and on to the merge", () => {
    for (const layout of layouts) {
      expect(visits(layout, "t42")).toEqual([
        "idea",
        "human",
        "forge",
        "triage",
        "classifier",
        "dispatcher",
        "remote-1",
        "pr",
        "checks",
        "merge",
      ]);
      expect(visits(layout, "t43")).toContain("local-1");
    }
  });

  it("one issue asks, waits on the human, and resumes through the classifier with a new worker", () => {
    for (const layout of layouts) {
      expect(visits(layout, "t44")).toEqual([
        "forge",
        "triage",
        "classifier",
        "dispatcher",
        "local-2",
        "human",
        "forge",
        "classifier",
        "dispatcher",
        "local-1",
        "pr",
        "checks",
        "merge",
      ]);
    }
  });

  it("magenta only while an issue waits on the human", () => {
    for (const token of TOKENS) {
      for (const leg of token.legs) {
        if (leg.tone === "waiting") expect(["asked", "parked", "waiting"]).toContain(leg.state);
        else expect(["asked", "parked", "waiting"]).not.toContain(leg.state);
      }
    }
    const t44 = TOKENS.find((t) => t.id === "t44");
    const atHuman = t44?.legs.find((l) => l.kind === "dwell" && l.at === "human");
    expect(atHuman?.tone).toBe("waiting");
  });

  it("every token fits in the loop, so the loop is seamless", () => {
    for (const token of TOKENS) {
      expect(duration(token)).toBeLessThanOrEqual(LOOP);
      for (const layout of layouts) {
        // Just before and just after the wrap, every token is where it was (no jump).
        const a = tokenAt(layout, token, LOOP - 1e-6);
        const b = tokenAt(layout, token, 0);
        const seen = (f: typeof a): number => (f.visible ? f.opacity : 0);
        expect(seen(b)).toBeCloseTo(seen(a), 3);
        if (seen(a) > 0) {
          expect(b.state).toBe(a.state);
          for (const i of [0, 1, 2]) expect(b.position[i]).toBeCloseTo(a.position[i] ?? 0, 3);
        }
        expect(tokenAt(layout, token, 3.3 + LOOP).position[0]).toBeCloseTo(
          tokenAt(layout, token, 3.3).position[0],
          6,
        );
      }
    }
  });

  it("tokens fade in at the start and out at the end of their run", () => {
    for (const token of TOKENS) {
      const layout = LAYOUTS.wide;
      expect(tokenAt(layout, token, token.offset).opacity).toBe(0);
      expect(tokenAt(layout, token, token.offset + duration(token) / 2).opacity).toBe(1);
    }
  });

  it("several issues run in parallel at every moment of the loop", () => {
    for (let t = 0; t < LOOP; t += 0.5) {
      const visible = TOKENS.filter((tk) => tokenAt(LAYOUTS.wide, tk, t).visible);
      expect(visible.length, `t=${String(t)}`).toBeGreaterThanOrEqual(1);
    }
    const together = TOKENS.filter((tk) => tokenAt(LAYOUTS.wide, tk, STILL).visible);
    expect(together.length).toBe(6);
  });

  it("no two issues dwell on one tile at the same moment", () => {
    for (const layout of layouts) {
      for (let k = 0; k < LOOP * 20; k++) {
        const t = k / 20 + 0.025;
        const at = TOKENS.map((tk) => tokenAt(layout, tk, t).at).filter((a) => a !== null);
        expect(new Set(at).size, `t=${t.toFixed(3)} ${at.join(",")}`).toBe(at.length);
      }
    }
  });

  it("the still frame: every slot taken, #45 and the stalled #41 waiting, #44's question leaving", () => {
    expect(busySlots(STILL)).toBe(WORKERS.length);
    for (const layout of layouts) {
      const active = activeNodes(layout, STILL);
      expect(active.get("remote-1")).toBe("teal");
      expect(active.get("dispatcher")).toBe("teal");
      expect(active.get("resolver")).toBe("teal");
      const t45 = TOKENS.find((t) => t.id === "t45");
      const t41 = TOKENS.find((t) => t.id === "t41");
      if (t45 === undefined || t41 === undefined) throw new Error("t45/t41");
      expect(tokenAt(layout, t45, STILL).state).toBe("full");
      expect(tokenAt(layout, t41, STILL).state).toBe("resolver");
      expect(statusAt(layout, STILL)).toEqual({ issue: 44, state: "parked" });
    }
    // The slot #44's worker frees goes to the resolver next, ahead of #45.
    const next = stays()
      .filter((s) => s.slot === "local-2" && wrap(s.from - STILL) < LOOP / 2)
      .sort((a, b) => wrap(a.from - STILL) - wrap(b.from - STILL))[0];
    expect(next).toMatchObject({ token: "t41", resolver: true });
  });

  it("the status line follows the main issue while nothing else needs saying", () => {
    expect(statusAt(LAYOUTS.wide, 10)).toEqual({ issue: 42, state: "ready" });
    // Failing checks and the restart outrank it.
    expect(statusAt(LAYOUTS.wide, 5)).toEqual({ issue: 41, state: "restart" });
  });

  it("the status line shows the main issue's triage and the smaller model its size earns", () => {
    expect(statusAt(LAYOUTS.wide, 7)).toEqual({ issue: 42, state: "triage" });
    expect(statusAt(LAYOUTS.wide, 8)).toEqual({ issue: 42, state: "triaged-s" });
    expect(statusAt(LAYOUTS.wide, 15.5)).toEqual({ issue: 42, state: "small" });
    // In the code's order: the triage before the classifier's `ready`, the dispatcher after it.
    const states = tokenById("t42").legs.map((l) => l.state);
    expect(states.indexOf("triaged-s")).toBeLessThan(states.indexOf("ready"));
    expect(states.indexOf("ready")).toBeLessThan(states.indexOf("small"));
    // Every new issue is triaged once; an answered one passes the triage on its way back.
    for (const token of TOKENS) {
      const atTriage = token.legs.filter((l) => l.kind === "dwell" && l.at === "triage");
      expect(atTriage.length).toBeGreaterThan(0);
      expect(atTriage.every((l) => token.legs.indexOf(l) < 8)).toBe(true);
    }
    expect(UNDRAWN).toContain("recheck");
  });
});

/** Loop time in [0, LOOP). */
const wrap = (t: number): number => ((t % LOOP) + LOOP) % LOOP;
/**
 * Whether loop time `t` falls in the stay [from, until), modulo the loop; `slack` lets a stay
 * that starts the moment another ends count as after it (sums of leg times are not exact).
 */
const within = (t: number, from: number, until: number, slack = 0): boolean =>
  wrap(t - from + slack) < until - from;
const hostOf = (w: string): string => w.replace(/-\d$/, "");
const tokenById = (id: string): (typeof TOKENS)[number] => {
  const token = TOKENS.find((t) => t.id === id);
  if (token === undefined) throw new Error(id);
  return token;
};

describe("system graphic: the dispatcher as the product runs it", () => {
  const all = stays();

  it("never puts two workers in one slot", () => {
    for (const a of all)
      for (const b of all) {
        if (a === b || a.slot !== b.slot) continue;
        expect(within(a.from, b.from, b.until, 1e-6), `${a.token}/${b.token} in ${a.slot}`).toBe(
          false,
        );
      }
  });

  it("a worker exists only between its start and its end", () => {
    // Sampled between the 0.1 s grid every leg time sits on, so no sample hits a hand-over.
    for (let k = 0; k < LOOP * 10; k++) {
      const t = k / 10 + 0.05;
      const live = workersAt(t);
      for (const w of WORKERS) {
        const holder = all.find((s) => s.slot === w && within(t, s.from, s.until));
        expect(live.get(w)?.issue, `t=${t.toFixed(1)} ${w}`).toBe(holder?.issue);
      }
    }
    // Empty slots exist: workers are started and ended, not kept.
    expect([...Array(LOOP * 10).keys()].some((k) => busySlots(k / 10) < 2)).toBe(true);
  });

  it("places like `place` (host.rs): the least loaded machine with a free slot, this one on a tie", () => {
    for (const s of all.filter((x) => !x.restart && !x.resolver)) {
      const t = s.from;
      const others = all.filter((o) => o !== s && within(t, o.from, o.until, 1e-6));
      const load = (host: string): number => others.filter((o) => hostOf(o.slot) === host).length;
      const free = (host: string): boolean => load(host) < SLOTS_PER_HOST;
      const hosts = ["local", "remote"].filter(free);
      hosts.sort((a, b) => load(a) - load(b) || (a === "local" ? -1 : 1));
      expect(hostOf(s.slot), `${s.token} at ${t.toFixed(1)}`).toBe(hosts[0]);
      // The lowest free slot on that machine.
      const taken = new Set(others.map((o) => o.slot));
      const first = WORKERS.find((w) => hostOf(w) === hostOf(s.slot) && !taken.has(w));
      expect(s.slot).toBe(first);
    }
  });

  it("an issue waits as `full` only while every slot is taken, and starts as one frees", () => {
    for (const token of TOKENS) {
      let t = token.offset;
      for (const leg of token.legs) {
        if (leg.state === "full") {
          for (let u = t; u < t + leg.seconds - 1e-6; u += 0.1)
            expect(busySlots(u), `${token.id} at ${u.toFixed(1)}`).toBe(WORKERS.length);
          expect(busySlots(t + leg.seconds - 0.01)).toBe(WORKERS.length);
          // The moment it ends, a slot is free and this issue takes it.
          const next = all.find(
            (s) => s.token === token.id && Math.abs(s.from - (t + leg.seconds)) < 1e-6,
          );
          expect(next).toBeDefined();
        }
        if (leg.state === "queued") expect(busySlots(t + 0.01)).toBeLessThan(WORKERS.length);
        t += leg.seconds;
      }
    }
  });

  it("failing checks restart the worker on the same machine and branch (restart_or_stall)", () => {
    const restarts = all.filter((s) => s.restart);
    expect(restarts.length).toBeGreaterThan(0);
    for (const r of restarts) {
      const before = all.filter((s) => s.token === r.token && !s.restart && s.from < r.from);
      expect(before.at(-1)?.slot).toBe(r.slot);
      const token = TOKENS.find((t) => t.id === r.token);
      expect(token?.legs.some((l) => l.state === "failed")).toBe(true);
    }
    for (const id of UNDRAWN) expect(id === "recheck" || id.startsWith("rework-")).toBe(true);
  });

  it("a stalled issue goes to the resolver: checks fail, restart, fail again, `stalled`", () => {
    for (const layout of layouts) {
      expect(visits(layout, "t41")).toEqual([
        "forge",
        "triage",
        "classifier",
        "dispatcher",
        "local-1",
        "pr",
        "checks",
        "local-1",
        "pr",
        "checks",
        "resolver",
        "local-2",
        "pr",
        "checks",
        "merge",
      ]);
      expect(edge(layout, "stall")).toMatchObject({ from: "checks", to: "resolver" });
      for (const w of LOCAL_SLOTS) expect(edge(layout, `solve-${w}`)).toMatchObject({ to: w });
    }
    const states = tokenById("t41").legs.map((l) => l.state);
    // The restart comes first; the resolver only after the restarts are used up.
    expect(states.indexOf("restart")).toBeLessThan(states.indexOf("stalled"));
    expect(states.indexOf("stalled")).toBeLessThan(states.indexOf("resolver"));
  });

  it("the resolver runs in a worker slot, once per stalled issue, never in a loop", () => {
    const runs = all.filter((s) => s.resolver);
    expect(runs.length).toBeGreaterThan(0);
    for (const run of runs) {
      expect(LOCAL_SLOTS as readonly string[]).toContain(run.slot);
      // Exactly one attempt per issue, and only for one that is stalled.
      expect(runs.filter((r) => r.token === run.token)).toHaveLength(1);
      const legs = tokenById(run.token).legs;
      expect(legs.filter((l) => l.state === "stalled").length).toBeGreaterThan(0);
      expect(legs.filter((l) => l.kind === "move" && l.edge.startsWith("solve-"))).toHaveLength(1);
      // After it, the issue never stalls again.
      const at = legs.findIndex((l) => l.kind === "move" && l.edge.startsWith("solve-"));
      expect(legs.slice(at).some((l) => l.state === "stalled" || l.state === "failed")).toBe(false);
    }
  });

  it("the resolver's run ends resolved or with a question, and keeps `stalled` until then", () => {
    expect(LABELS.resolver).toBe("stalled");
    expect(LABELS.solving).toBe("stalled");
    expect(LABELS.resolved).toBe("ready");
    expect(LABELS.resumed).toBe("in-progress");
    for (const run of all.filter((s) => s.resolver)) {
      const legs = tokenById(run.token).legs;
      const at = legs.findIndex((l) => l.kind === "move" && l.edge.startsWith("solve-"));
      const inSlot: StateId[] = [];
      for (const l of legs.slice(at + 1)) {
        if (l.kind !== "dwell" || l.at !== run.slot) break;
        inSlot.push(l.state);
      }
      expect(["resolved", "asked"]).toContain(inSlot.at(-1));
      for (const s of inSlot.slice(0, -1)) expect(LABELS[s]).toBe("stalled");
      // While it runs, the slot's tile is the resolver's.
      for (let t = run.arrive; t < run.leave; t += 0.25)
        expect(workersAt(t).get(run.slot)?.resolver).toBe(true);
    }
  });

  it("the resolver takes a slot ahead of an issue waiting in the queue, and waits only while this machine is full", () => {
    for (const run of all.filter((s) => s.resolver)) {
      // Someone waits in the queue as the resolver takes the slot, and still waits after.
      const waiting = TOKENS.filter(
        (tk) =>
          tokenAt(LAYOUTS.wide, tk, run.from - 0.05).state === "full" &&
          tokenAt(LAYOUTS.wide, tk, run.from + 0.05).state === "full",
      );
      expect(waiting.length, `${run.token} at ${run.from.toFixed(1)}`).toBeGreaterThan(0);
      // Before that, it waited at the resolver only while both slots here were taken.
      const token = tokenById(run.token);
      let t = token.offset;
      for (const leg of token.legs) {
        if (leg.kind === "dwell" && leg.at === "resolver")
          for (let u = t + 0.05; u < t + leg.seconds; u += 0.1) {
            const live = workersAt(u);
            for (const w of LOCAL_SLOTS) expect(live.has(w), `${w} at ${u.toFixed(2)}`).toBe(true);
          }
        t += leg.seconds;
      }
    }
  });

  it("labels follow the classifier: `ready`, `in-progress` while dispatched, `needs-human` while asked", () => {
    expect(LABELS.ready).toBe("ready");
    expect(LABELS.full).toBe("ready");
    expect(LABELS.working).toBe("in-progress");
    // The dispatcher merges itself: the issue keeps `in-progress` until the merge closes it.
    expect(LABELS.pr).toBe("in-progress");
    expect(LABELS.checks).toBe("in-progress");
    expect(LABELS.waiting).toBe("needs-human");
    expect(LABELS.merged).toBeNull();
  });

  it("the classifier's decision shows as a tag above it; after an answer it replaces `needs-human`", () => {
    for (const layout of layouts) {
      const t44 = TOKENS.find((t) => t.id === "t44");
      if (t44 === undefined) throw new Error("t44");
      const seen: string[] = [];
      for (let t = t44.offset; t < t44.offset + duration(t44); t += 0.05) {
        const f = tokenAt(layout, t44, t);
        const tag = tagAt(layout, f);
        if (f.at !== "classifier" || tag === null) continue;
        const key = `${tag.struck ? "~" : ""}${tag.label}`;
        if (seen.at(-1) !== key) seen.push(key);
      }
      expect(seen).toEqual(["ready", "~needs-human", "ready"]);
      // The stalled issue carries `stalled` at the resolver (wide only: no room beside it when tall).
      const t41 = tokenById("t41");
      const atResolver = tokenAt(layout, t41, STILL);
      expect(atResolver.at).toBe("resolver");
      expect(tagAt(layout, atResolver)?.label ?? null).toBe(
        layout.id === "wide" ? "stalled" : null,
      );
      if (layout.id === "wide") expect(tagPlace(layout, atResolver)).toBe("above");
      // No tag while a worker has the issue.
      for (let t = 0; t < LOOP; t += 0.1) {
        for (const token of TOKENS) {
          const f = tokenAt(layout, token, t);
          if (f.at !== null && (WORKERS as readonly string[]).includes(f.at))
            expect(tagAt(layout, f)).toBeNull();
        }
      }
    }
  });

  it("travelling tokens stay on their edge", () => {
    const t42 = TOKENS[0];
    if (t42 === undefined) throw new Error("t42");
    for (let t = 0; t < duration(t42); t += 0.25) {
      const f = tokenAt(LAYOUTS.wide, t42, t);
      if (f.edge === null) continue;
      const pts = edge(LAYOUTS.wide, f.edge).points;
      const xs = pts.map((p) => p[0]);
      const zs = pts.map((p) => p[1]);
      expect(f.position[0]).toBeGreaterThanOrEqual(Math.min(...xs) - 1e-9);
      expect(f.position[0]).toBeLessThanOrEqual(Math.max(...xs) + 1e-9);
      expect(f.position[2]).toBeGreaterThanOrEqual(Math.min(...zs) - 1e-9);
      expect(f.position[2]).toBeLessThanOrEqual(Math.max(...zs) + 1e-9);
    }
  });

  it("the idea has two ways in: through the app, and fainter straight into the forge", () => {
    for (const layout of layouts) {
      expect(edge(layout, "idea")).toMatchObject({ from: "idea", to: "human" });
      expect(edge(layout, "answer")).toMatchObject({ from: "human", to: "forge" });
      expect(edge(layout, "direct")).toMatchObject({ from: "idea", to: "forge" });
      expect(FAINT).toEqual(["direct"]);
    }
  });

  it.each(layouts)(
    "$id: every dashed lane ends in an arrowhead just outside its target",
    (layout) => {
      for (const id of DASHED) {
        const e = edge(layout, id);
        const [tip, left, right] = arrowHead(layout, e);
        const to = node(layout, e.to);
        // The tip lies outside the target's footprint and closer to it than the base corners.
        const outside = Math.max(
          Math.abs(tip[0] - to.x) - to.w / 2,
          Math.abs(tip[1] - to.z) - to.d / 2,
        );
        expect(outside).toBeGreaterThan(0);
        expect(outside).toBeLessThan(0.2);
        const d = (p: readonly [number, number]): number => Math.hypot(p[0] - to.x, p[1] - to.z);
        expect(d(tip)).toBeLessThan(d(left));
        expect(d(tip)).toBeLessThan(d(right));
      }
    },
  );

  it("chips sit inside the frame", () => {
    for (const layout of layouts) {
      for (const id of STATIONS) {
        const [x, y] = chipPercent(layout, id);
        expect(x).toBeGreaterThan(0);
        expect(x).toBeLessThan(100);
        expect(y).toBeGreaterThan(0);
        expect(y).toBeLessThan(100);
      }
    }
  });

  it("system.css reserves the frame's aspect ratio for both layouts (no layout shift)", () => {
    const css = readFileSync(join(import.meta.dirname, "system.css"), "utf8");
    const ratios = [...css.matchAll(/aspect-ratio:\s*([\d.]+);/g)].map((m) => Number(m[1]));
    for (const [i, layout] of [LAYOUTS.wide, LAYOUTS.tall].entries()) {
      const f = frame(layout);
      expect(ratios[i]).toBeCloseTo(f.width / f.height, 3);
    }
    // The mirrored tall layout of right-to-left pages has the same box.
    const rtl = frame(layoutFor("tall", true));
    expect(ratios[1]).toBeCloseTo(rtl.width / rtl.height, 3);
  });

  it("right-to-left pages get the tall layout as an exact mirror image, chips on the right", () => {
    const ltr = LAYOUTS.tall;
    const rtl = layoutFor("tall", true);
    expect(layoutFor("wide", true)).toBe(LAYOUTS.wide);
    expect(layoutFor("tall", false)).toBe(ltr);
    const fl = frame(ltr);
    const fr = frame(rtl);
    for (const n of ltr.nodes) {
      const m = node(rtl, n.id);
      const [x, y] = project(ltr.view, [n.x, n.base, n.z]);
      const [mx, my] = project(rtl.view, [m.x, m.base, m.z]);
      expect(mx - fr.x).toBeCloseTo(fl.x + fl.width - x, 6);
      expect(my - fr.y).toBeCloseTo(y - fl.y, 6);
      // The resolver's chip sits on the other side, clear of the pull request and the checks.
      if (n.kind === "station") {
        expect(chipPlace(ltr, n)).toBe(n.id === "resolver" ? "right" : "left");
        expect(chipPlace(rtl, m)).toBe(n.id === "resolver" ? "left" : "right");
      }
    }
  });
});

describe("system graphic: section markup", () => {
  it.each(SITE_LANGS)("%s: localised, CSP-safe, with the ordered text alternative", (lang) => {
    const html = renderSystem(lang);
    const copy = SYSTEM_COPY[lang];
    expect(html).not.toMatch(/\sstyle=/);
    expect(html).not.toMatch(/https?:\/\//);
    expect(html).toContain(`<h2 id="sys-title">${copy.title}</h2>`);
    const items = /<ol class="visually-hidden"[^>]*>(.*?)<\/ol>/s.exec(html)?.[1] ?? "";
    expect(items.match(/<li>/g)?.length).toBe(copy.steps.length);
    for (const id of STATIONS) {
      expect(html).toContain(`data-sys-chip="${id}"`);
      expect(html).toContain(`id="sys-explain-${id}"`);
    }
    expect(html).toContain('data-testid="landing-system-toggle"');
    // The dispatcher's slot meter (all four taken in the still frame) and one tag per issue.
    expect(html.match(/<i class="is-on"><\/i>/g)?.length).toBe(WORKERS.length);
    for (const token of TOKENS) expect(html).toContain(`data-sys-tag="${token.id}"`);
    expect(html).toContain('data-sys-tag="t45"');
    expect(html).toMatch(/sys__tag--ready"[^>]*data-sys-tag="t45"/);
    // The stalled #41 waits at the resolver with its tag in ink.
    expect(html).toMatch(/sys__tag--stalled"[^>]*data-sys-tag="t41"/);
    expect(html).toContain('data-sys-chip="resolver"');
    // #44's question is just leaving its worker: its tag shows once clear of the host chip.
    expect(html).toMatch(/class="sys__tag"[^>]*data-sys-tag="t44"[^>]*hidden/);
    // Restart lanes reuse drawn lanes; they are never drawn themselves.
    expect(html).not.toContain("rework");
  });

  it("every language has every station, step and state", () => {
    const en = SYSTEM_COPY.en;
    for (const lang of SITE_LANGS) {
      const copy = SYSTEM_COPY[lang];
      expect(Object.keys(copy.stations).sort()).toEqual(Object.keys(en.stations).sort());
      expect(Object.keys(copy.states).sort()).toEqual(Object.keys(en.states).sort());
      expect(Object.keys(copy.states).sort()).toEqual(Object.keys(LABELS).sort());
      for (const text of Object.values(copy.states)) expect(text.trim()).not.toBe("");
      expect(copy.steps.length).toBe(en.steps.length);
      for (const s of Object.values(copy.stations)) {
        expect(s.label.trim()).not.toBe("");
        expect(s.explain.trim()).not.toBe("");
      }
    }
  });
});
