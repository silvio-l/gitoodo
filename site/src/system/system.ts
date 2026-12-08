// WebGL scene of the system graphic (#748), loaded lazily as assets/system.js when the section
// comes near the viewport. three.js (MIT, © 2010-2026 three.js authors) is bundled from the pinned
// npm package with named imports only, shared with hero.js in one chunk.
//
// The scene is built from model.ts, the same model as the static SVG, so the first frame matches
// the frame it replaces. Rendering runs only while the section is on screen, the tab is visible and
// the visitor has not paused it; a lost context or a switch to reduced motion returns to the SVG.

import {
  BoxGeometry,
  BufferAttribute,
  BufferGeometry,
  CircleGeometry,
  Color,
  DoubleSide,
  EdgesGeometry,
  Group,
  LineBasicMaterial,
  LineDashedMaterial,
  LineSegments,
  Mesh,
  MeshBasicMaterial,
  OrthographicCamera,
  RingGeometry,
  Scene,
  Vector3,
  WebGLRenderer,
} from "three";

import { containPad, pixelRatio } from "./fallback";
import { ANIMATED_EVENT, MOTION_EVENT, STATIC_EVENT } from "./events";
import {
  DASHED,
  FAINT,
  GLYPHS,
  GROUPS,
  LANE,
  RESOLVER_GLYPH,
  layoutFor,
  LOOP,
  STATIONS,
  STILL,
  TOKENS,
  UNDRAWN,
  WIDE_QUERY,
  WORKERS,
  activeNodes,
  tagAt,
  tagPlace,
  arrowHead,
  axes,
  chipAnchor,
  frame,
  node,
  statusAt,
  tokenAt,
  workersAt,
  type Glyph,
  type Layout,
  type NodeId,
  type StationId,
  type Tone,
  type Vec2,
} from "./model";
import { motionPaused, onTheme, palette, type Palette } from "./theme";

const REDUCED = "(prefers-reduced-motion: reduce)";
/** Right-to-left pages get the mirrored tall layout (model.ts `layoutFor`). */
const RTL = (): boolean => document.documentElement.dir === "rtl";
/** Half width of a path ribbon and of a token trail, in scene units. */
const PATH_W = 0.012;
const TRAIL_W = 0.022;
const GLYPH_W = 0.013;
/** Samples and time step of a token's trail. */
const TRAIL_N = 22;
const TRAIL_DT = 0.035;

interface NodeView {
  readonly id: NodeId;
  readonly top: MeshBasicMaterial;
  readonly outline: LineBasicMaterial;
  readonly kind: string;
  /** 0 idle .. 1 marked; eased toward the target every frame. */
  mix: number;
  tone: Tone;
  /** Progress bar on a worker's top while it works. */
  readonly bar: Mesh | null;
  readonly glyph: MeshBasicMaterial;
  /** A worker's tile (box, outline, icon, bar), scaled up from its machine as it starts. */
  readonly body: Group | null;
  /** The dashed outline of an empty worker slot. */
  readonly ghost: LineSegments | null;
  /** A worker tile's two icons: the agent's prompt, and the resolver's while its run holds the slot. */
  readonly prompt: Group | null;
  readonly probe: Group | null;
  /** The resolver's run holds this slot: the tile takes the resolver's hue and icon. */
  resolver: boolean;
}

interface TokenView {
  readonly core: Mesh;
  readonly halo: Mesh;
  readonly coreMat: MeshBasicMaterial;
  readonly haloMat: MeshBasicMaterial;
  readonly trail: Mesh;
  readonly trailPos: BufferAttribute;
  readonly trailCol: BufferAttribute;
}

/** A flat ribbon on the lane plane along a polyline (WebGL lines are one device pixel thin). */
function ribbon(points: readonly Vec2[], halfWidth: number, y: number): BufferGeometry {
  const pos: number[] = [];
  const quad = (a: Vec2, b: Vec2): void => {
    const dx = b[0] - a[0];
    const dz = b[1] - a[1];
    const len = Math.hypot(dx, dz) || 1;
    const nx = (-dz / len) * halfWidth;
    const nz = (dx / len) * halfWidth;
    // Extend each segment by the half width, so corners close without a gap.
    const ex = (dx / len) * halfWidth;
    const ez = (dz / len) * halfWidth;
    const a0: [number, number] = [a[0] - ex, a[1] - ez];
    const b0: [number, number] = [b[0] + ex, b[1] + ez];
    pos.push(a0[0] + nx, y, a0[1] + nz, b0[0] + nx, y, b0[1] + nz, b0[0] - nx, y, b0[1] - nz);
    pos.push(a0[0] + nx, y, a0[1] + nz, b0[0] - nx, y, b0[1] - nz, a0[0] - nx, y, a0[1] - nz);
  };
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    if (a !== undefined && b !== undefined) quad(a, b);
  }
  const g = new BufferGeometry();
  g.setAttribute("position", new BufferAttribute(new Float32Array(pos), 3));
  return g;
}

/** A dashed ribbon for the question and answer lanes. */
function dashed(points: readonly Vec2[], halfWidth: number, y: number): BufferGeometry {
  const dash = 0.12;
  const gap = 0.1;
  const pieces: Vec2[][] = [];
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    if (a === undefined || b === undefined) continue;
    const len = Math.hypot(b[0] - a[0], b[1] - a[1]);
    for (let s = 0; s < len; s += dash + gap) {
      const e = Math.min(len, s + dash);
      const at = (d: number): Vec2 => [
        a[0] + ((b[0] - a[0]) * d) / len,
        a[1] + ((b[1] - a[1]) * d) / len,
      ];
      pieces.push([at(s), at(e)]);
    }
  }
  const pos: number[] = [];
  for (const p of pieces) {
    const arr = ribbon(p, halfWidth, y).getAttribute("position").array;
    pos.push(...Array.from(arr));
  }
  const g = new BufferGeometry();
  g.setAttribute("position", new BufferAttribute(new Float32Array(pos), 3));
  return g;
}

class SystemScene {
  private readonly renderer: WebGLRenderer;
  private readonly scene = new Scene();
  private readonly camera = new OrthographicCamera(-1, 1, 1, -1, 0.1, 200);
  private readonly root = new Group();
  private layout: Layout;
  private colors: Palette = palette();
  private nodes: NodeView[] = [];
  private tokens: TokenView[] = [];
  private readonly shared = {
    side: new MeshBasicMaterial(),
    hostTop: new MeshBasicMaterial(),
    // Double-sided: an arrowhead's winding depends on the lane's direction.
    path: new MeshBasicMaterial({ side: DoubleSide }),
    faint: new MeshBasicMaterial({ side: DoubleSide, transparent: true, opacity: 0.45 }),
    bar: new MeshBasicMaterial(),
    ghost: new LineDashedMaterial({
      dashSize: 0.07,
      gapSize: 0.06,
      transparent: true,
      opacity: 0.7,
    }),
  };
  private readonly chips = new Map<StationId, HTMLElement>();
  private readonly tags = new Map<string, HTMLElement>();
  private pips: HTMLElement[] = [];
  private time = STILL;
  private last = 0;
  private frameId = 0;
  private visible = false;
  private dead = false;
  private lastStatus = "";
  private readonly v = new Vector3();

  constructor(
    private readonly section: HTMLElement,
    private readonly stage: HTMLElement,
  ) {
    this.layout = layoutFor(window.matchMedia(WIDE_QUERY).matches ? "wide" : "tall", RTL());
    this.renderer = new WebGLRenderer({
      antialias: true,
      alpha: true,
      powerPreference: "low-power",
    });
    this.renderer.setPixelRatio(pixelRatio(window.devicePixelRatio, 2));
    const canvas = this.renderer.domElement;
    canvas.classList.add("sys__canvas");
    canvas.setAttribute("aria-hidden", "true");
    canvas.addEventListener("webglcontextlost", (event) => {
      event.preventDefault();
      this.fallBack();
    });
    const chipLayer = stage.querySelector("[data-sys-chips]");
    stage.insertBefore(canvas, chipLayer);
    for (const chip of section.querySelectorAll<HTMLElement>("[data-sys-chip]")) {
      const id = chip.dataset["sysChip"] as StationId | undefined;
      if (id !== undefined) this.chips.set(id, chip);
    }
    for (const tag of section.querySelectorAll<HTMLElement>("[data-sys-tag]")) {
      const id = tag.dataset["sysTag"];
      if (id !== undefined) this.tags.set(id, tag);
    }
    this.pips = [...section.querySelectorAll<HTMLElement>("[data-sys-slots] i")];
    this.scene.add(this.root);
    this.build();
    this.resize();
    this.applyColors();
  }

  start(): void {
    new ResizeObserver(() => {
      this.resize();
      this.draw();
    }).observe(this.stage);
    new IntersectionObserver(
      (entries) => {
        this.visible = entries.some((e) => e.isIntersecting);
        this.sync();
      },
      { rootMargin: "100px 0px" },
    ).observe(this.stage);
    document.addEventListener("visibilitychange", () => {
      this.sync();
    });
    document.addEventListener(MOTION_EVENT, () => {
      this.sync();
    });
    window.matchMedia(WIDE_QUERY).addEventListener("change", (e) => {
      this.layout = layoutFor(e.matches ? "wide" : "tall", RTL());
      this.build();
      this.applyColors();
      this.resize();
      this.draw();
    });
    window.matchMedia(REDUCED).addEventListener("change", (e) => {
      if (e.matches) this.fallBack();
    });
    onTheme(() => {
      this.colors = palette();
      this.applyColors();
      this.draw();
    });
    this.draw();
    requestAnimationFrame(() => {
      this.renderer.domElement.classList.add("is-ready");
      this.section.dataset["mode"] = "animated";
      this.section.dispatchEvent(new Event(ANIMATED_EVENT));
    });
  }

  private running(): boolean {
    return !this.dead && this.visible && !document.hidden && !motionPaused();
  }

  private sync(): void {
    if (this.running()) {
      if (this.frameId === 0) {
        this.last = performance.now();
        this.frameId = requestAnimationFrame(this.tick);
      }
    } else if (this.frameId !== 0) {
      cancelAnimationFrame(this.frameId);
      this.frameId = 0;
    }
  }

  private readonly tick = (now: number): void => {
    // A long gap (background tab, slow frame) never jumps the story forward.
    const dt = Math.min(0.1, (now - this.last) / 1000);
    this.last = now;
    this.time = (this.time + dt) % LOOP;
    this.draw(dt);
    this.frameId = this.running() ? requestAnimationFrame(this.tick) : 0;
  };

  private fallBack(): void {
    if (this.dead) return;
    this.dead = true;
    if (this.frameId !== 0) cancelAnimationFrame(this.frameId);
    this.frameId = 0;
    this.renderer.domElement.remove();
    this.renderer.dispose();
    this.section.dataset["mode"] = "static";
    for (const chip of this.chips.values()) chip.classList.remove("is-active", "is-waiting");
    for (const tag of this.tags.values()) tag.style.removeProperty("opacity");
    this.section.dispatchEvent(new Event(STATIC_EVENT));
  }

  /** Builds the meshes of the current layout. */
  private build(): void {
    for (const child of [...this.root.children]) {
      this.root.remove(child);
      child.traverse((o) => {
        if (o instanceof Mesh || o instanceof LineSegments)
          (o.geometry as BufferGeometry).dispose();
      });
    }
    this.nodes = [];
    this.tokens = [];
    const L = this.layout;
    for (const e of L.edges) {
      if (UNDRAWN.includes(e.id)) continue;
      const ret = DASHED.includes(e.id);
      const mat = FAINT.includes(e.id) ? this.shared.faint : this.shared.path;
      const g = ret ? dashed(e.points, PATH_W, LANE) : ribbon(e.points, PATH_W, LANE);
      this.root.add(new Mesh(g, mat));
      if (!ret) continue;
      // The arrowhead says which way the dashed lane runs.
      const head = new BufferGeometry();
      const pos = arrowHead(L, e).flatMap(([x, z]) => [x, LANE + 0.001, z]);
      head.setAttribute("position", new BufferAttribute(new Float32Array(pos), 3));
      this.root.add(new Mesh(head, mat));
    }
    for (const n of L.nodes) {
      const geo = new BoxGeometry(n.w, n.h, n.d);
      const top = new MeshBasicMaterial();
      const sideMats = [this.shared.side, this.shared.side];
      const box = new Mesh(geo, [
        ...sideMats,
        n.kind === "host" ? this.shared.hostTop : top,
        this.shared.side,
        ...sideMats,
      ]);
      box.position.set(n.x, n.base + n.h / 2, n.z);
      const outline = new LineBasicMaterial({ transparent: true });
      const edges = new LineSegments(new EdgesGeometry(geo), outline);
      edges.position.copy(box.position);
      // A worker's parts sit in one group pivoting on its machine's plate, so it can rise and sink.
      const worker = n.kind === "worker";
      const parent = worker ? new Group() : this.root;
      parent.add(box, edges);
      const glyph = new MeshBasicMaterial();
      const icon = (target: Group, glyphs: readonly Glyph[]): void => {
        for (const g of glyphs) {
          const s = Math.min(n.w, n.d);
          const y = n.base + n.h + 0.003;
          if (g.kind === "line") {
            const pts = g.points.map((p): Vec2 => [n.x + p[0] * s, n.z + p[1] * s]);
            target.add(new Mesh(ribbon(pts, GLYPH_W, y), glyph));
            continue;
          }
          const r = g.r * s;
          const geo =
            g.kind === "dot"
              ? new CircleGeometry(r, 24)
              : new RingGeometry(r - GLYPH_W, r + GLYPH_W, 32);
          const mesh = new Mesh(geo, glyph);
          mesh.rotation.x = -Math.PI / 2;
          mesh.position.set(n.x + g.at[0] * s, y, n.z + g.at[1] * s);
          target.add(mesh);
        }
      };
      let prompt: Group | null = null;
      let probe: Group | null = null;
      if (worker) {
        prompt = new Group();
        probe = new Group();
        icon(prompt, GLYPHS[n.id] ?? []);
        icon(probe, RESOLVER_GLYPH);
        probe.visible = false;
        parent.add(prompt, probe);
      } else icon(this.root, GLYPHS[n.id] ?? []);
      let bar: Mesh | null = null;
      let body: Group | null = null;
      let ghost: LineSegments | null = null;
      if (worker && parent instanceof Group) {
        // A thin progress bar along the worker's front edge while the agent works.
        const len = Math.min(n.w, n.d) * 0.62;
        bar = new Mesh(new BoxGeometry(len, 0.012, 0.05), this.shared.bar);
        bar.position.set(n.x, n.base + n.h + 0.008, n.z + n.d / 2 - 0.14);
        bar.scale.x = 0.0001;
        parent.add(bar);
        for (const child of parent.children) child.position.y -= n.base;
        parent.position.y = n.base;
        this.root.add(parent);
        body = parent;
        const slot = new EdgesGeometry(new BoxGeometry(n.w, 0.001, n.d));
        ghost = new LineSegments(slot, this.shared.ghost);
        ghost.computeLineDistances();
        ghost.position.set(n.x, n.base + 0.002, n.z);
        this.root.add(ghost);
      }
      this.nodes.push({
        id: n.id,
        kind: n.kind,
        top,
        outline,
        mix: 0,
        tone: "teal",
        bar,
        glyph,
        body,
        ghost,
        prompt,
        probe,
        resolver: false,
      });
    }
    for (let k = TOKENS.length; k > 0; k--) {
      const coreMat = new MeshBasicMaterial({ transparent: true, depthTest: false });
      const haloMat = new MeshBasicMaterial({ transparent: true, depthTest: false });
      const core = new Mesh(new CircleGeometry(0.085, 32), coreMat);
      const halo = new Mesh(new CircleGeometry(0.2, 40), haloMat);
      core.renderOrder = 3;
      halo.renderOrder = 2;
      const trailGeo = new BufferGeometry();
      const trailPos = new BufferAttribute(new Float32Array(TRAIL_N * 2 * 3), 3);
      const trailCol = new BufferAttribute(new Float32Array(TRAIL_N * 2 * 4), 4);
      const index: number[] = [];
      for (let k = 0; k < TRAIL_N - 1; k++) {
        const a = k * 2;
        index.push(a, a + 1, a + 2, a + 1, a + 3, a + 2);
      }
      trailGeo.setIndex(index);
      trailGeo.setAttribute("position", trailPos);
      trailGeo.setAttribute("color", trailCol);
      const trail = new Mesh(
        trailGeo,
        new MeshBasicMaterial({ vertexColors: true, transparent: true, depthTest: false }),
      );
      trail.frustumCulled = false;
      trail.renderOrder = 1;
      this.root.add(trail, halo, core);
      this.tokens.push({ core, halo, coreMat, haloMat, trail, trailPos, trailCol });
    }
  }

  private applyColors(): void {
    const c = this.colors;
    this.shared.side.color.setStyle(c.side);
    this.shared.hostTop.color.setStyle(c.surface2);
    this.shared.path.color.setStyle(c.lineStrong);
    this.shared.faint.color.setStyle(c.lineStrong);
    this.shared.bar.color.setStyle(c.accent);
    this.shared.ghost.color.setStyle(c.lineStrong);
    for (const n of this.nodes) this.paintNode(n);
  }

  /**
   * A tile at rest shows its role group's tint, outline and icon (DESIGN.md, "System graphic
   * roles"); while the issue is there it eases to the group's stronger fill, or to magenta while it
   * waits for you.
   */
  private paintNode(n: NodeView): void {
    const c = this.colors;
    const g = c.groups[n.resolver ? "brain" : GROUPS[n.id]];
    const host = n.kind === "host";
    const rest = new Color().setStyle(host ? c.surface2 : g.wash);
    const fill = new Color().setStyle(n.tone === "waiting" ? c.waitingWash : g.strong);
    const hue = new Color().setStyle(g.line);
    const line = new Color().setStyle(c.lineStrong).lerp(hue, 0.7);
    // Failing checks mark their tile in ink, as the board does; magenta only waits on you.
    const mark = new Color().setStyle(
      n.tone === "waiting" ? c.waiting : n.tone === "failed" ? c.ink : g.line,
    );
    n.top.color.copy(rest).lerp(fill, host ? 0 : n.mix);
    n.outline.color.copy(line).lerp(mark, host ? n.mix * 0.6 : n.mix);
    n.glyph.color.copy(hue).lerp(mark, n.mix);
  }

  private resize(): void {
    const w = this.stage.clientWidth;
    const h = this.stage.clientHeight;
    if (w === 0 || h === 0) return;
    this.renderer.setSize(w, h, false);
  }

  /** Camera for loop time `t`: the model's view with a slow, seamless drift. */
  private aim(): void {
    const L = this.layout;
    const phase = (this.time / LOOP) * Math.PI * 2;
    const view = {
      azimuth: L.view.azimuth + Math.sin(phase) * 1.4,
      elevation: L.view.elevation + Math.sin(phase * 2) * 0.6,
    };
    const { back, up } = axes(view);
    const f = frame(L);
    const w = this.stage.clientWidth;
    const h = this.stage.clientHeight;
    const { padX, padY } = containPad(w, h, f.width / f.height);
    this.camera.position.set(back[0] * 60, back[1] * 60, back[2] * 60);
    this.camera.up.set(up[0], up[1], up[2]);
    this.camera.lookAt(0, 0, 0);
    this.camera.left = f.x - padX * f.width;
    this.camera.right = f.x + f.width + padX * f.width;
    this.camera.top = -f.y + padY * f.height;
    this.camera.bottom = -(f.y + f.height) - padY * f.height;
    this.camera.updateProjectionMatrix();
  }

  private draw(dt = 0): void {
    if (this.dead) return;
    const L = this.layout;
    const t = this.time;
    this.aim();
    const c = this.colors;
    const active = activeNodes(L, t);
    // Nodes ease toward their marked state.
    const ease = dt === 0 ? 1 : 1 - Math.exp(-dt * 6);
    for (const n of this.nodes) {
      const tone = active.get(n.id);
      if (tone !== undefined) n.tone = tone;
      const target = tone === undefined ? 0 : 1;
      n.mix += (target - n.mix) * ease;
      this.paintNode(n);
    }
    // A worker exists while it runs: it rises from its machine as it starts and sinks as it ends;
    // an empty slot is a dashed outline.
    const workers = workersAt(t);
    for (const n of this.nodes) {
      if (n.bar !== null) {
        n.bar.scale.x = 0.0001;
        n.bar.visible = false;
      }
      if (n.body === null || n.ghost === null) continue;
      const w = workers.get(n.id as (typeof WORKERS)[number]);
      const p = w?.presence ?? 0;
      // A slot the resolver's run holds (until its tile has sunk) shows the resolver's hue and icon.
      const resolver = w?.resolver === true;
      if (resolver !== n.resolver) {
        n.resolver = resolver;
        if (n.prompt !== null) n.prompt.visible = !resolver;
        if (n.probe !== null) n.probe.visible = resolver;
        this.paintNode(n);
      }
      n.body.visible = p > 0.02;
      n.body.scale.y = Math.max(0.02, p);
      n.ghost.visible = p < 0.98;
    }
    const busy = workers.size;
    this.pips.forEach((pip, i) => {
      pip.classList.toggle("is-on", i < busy);
    });
    const accent = new Color().setStyle(c.accent);
    const waiting = new Color().setStyle(c.waiting);
    const ink = new Color().setStyle(c.ink);
    TOKENS.forEach((token, i) => {
      const view = this.tokens[i];
      if (view === undefined) return;
      const f = tokenAt(L, token, t);
      view.core.visible = f.visible;
      view.halo.visible = f.visible;
      view.trail.visible = f.visible;
      this.tag(token.id, f);
      if (!f.visible) return;
      const color = f.tone === "waiting" ? waiting : f.tone === "failed" ? ink : accent;
      view.coreMat.color.copy(color);
      view.haloMat.color.copy(color);
      view.coreMat.opacity = f.opacity;
      // The waiting token breathes slowly; the others keep a still halo.
      const breathe = f.tone === "waiting" ? 0.5 + 0.5 * Math.sin(t * 2.4) : 0;
      view.haloMat.opacity = f.opacity * (0.16 + breathe * 0.12);
      view.core.position.set(...f.position);
      view.halo.position.set(...f.position);
      view.core.quaternion.copy(this.camera.quaternion);
      view.halo.quaternion.copy(this.camera.quaternion);
      if (f.at !== null && (f.state === "working" || f.state === "solving")) {
        const bar = this.nodes.find((n) => n.id === f.at)?.bar;
        if (bar) {
          bar.scale.x = Math.max(0.0001, f.legTime / f.legSeconds);
          bar.visible = true;
        }
      }
      this.trail(view, token, f.opacity, color);
    });
    this.status(t);
    this.renderer.render(this.scene, this.camera);
    this.placeChips(active);
  }

  /** A short fading ribbon behind a travelling token. */
  private trail(
    view: TokenView,
    token: (typeof TOKENS)[number],
    opacity: number,
    color: Color,
  ): void {
    const L = this.layout;
    const pos = view.trailPos.array as Float32Array;
    const col = view.trailCol.array as Float32Array;
    let prev = tokenAt(L, token, this.time).position;
    for (let k = 0; k < TRAIL_N; k++) {
      const f = tokenAt(L, token, this.time - k * TRAIL_DT);
      const p = f.visible ? f.position : prev;
      const q = k === 0 ? tokenAt(L, token, this.time - TRAIL_DT).position : prev;
      // Width across the direction of travel on the ground plane.
      let dx = (k === 0 ? p[0] - q[0] : prev[0] - p[0]) || 0;
      let dz = (k === 0 ? p[2] - q[2] : prev[2] - p[2]) || 0;
      const len = Math.hypot(dx, dz);
      if (len < 1e-6) {
        dx = 1;
        dz = 0;
      } else {
        dx /= len;
        dz /= len;
      }
      const w = TRAIL_W * (1 - k / TRAIL_N);
      pos.set([p[0] - dz * w, p[1], p[2] + dx * w, p[0] + dz * w, p[1], p[2] - dx * w], k * 6);
      const a = opacity * 0.55 * (1 - k / TRAIL_N) ** 1.6 * (f.visible && f.at === null ? 1 : 0);
      col.set([color.r, color.g, color.b, a, color.r, color.g, color.b, a], k * 8);
      prev = p;
    }
    view.trailPos.needsUpdate = true;
    view.trailCol.needsUpdate = true;
  }

  /** Moves an issue's label tag with its token and shows the label it carries (model `tagAt`). */
  private tag(id: string, f: ReturnType<typeof tokenAt>): void {
    const el = this.tags.get(id);
    if (el === undefined) return;
    const tag = tagAt(this.layout, f);
    el.hidden = tag === null;
    if (tag === null) return;
    const place = tagPlace(this.layout, f);
    el.dataset[this.layout.id === "wide" ? "placeWide" : "placeTall"] = place;
    const cls = `sys__tag sys__tag--${tag.label}${tag.struck ? " is-struck" : ""}${
      tag.decision ? " is-decision" : ""
    }`;
    if (el.className !== cls) {
      el.className = cls;
      const text = el.querySelector(".sys__tag-label");
      if (text !== null) text.textContent = tag.label;
    }
    this.v.set(...f.position).project(this.camera);
    el.style.left = `${((this.v.x + 1) * 50).toFixed(3)}%`;
    el.style.top = `${((1 - this.v.y) * 50).toFixed(3)}%`;
    el.style.opacity = f.opacity.toFixed(3);
    el.dataset["placed"] = "";
  }

  private status(t: number): void {
    const s = statusAt(this.layout, t);
    const key = s === null ? "" : `${String(s.issue)}:${s.state}`;
    if (key === this.lastStatus) return;
    this.lastStatus = key;
    const line = this.section.querySelector<HTMLElement>("[data-sys-line]");
    const issue = this.section.querySelector<HTMLElement>("[data-sys-issue]");
    const text = this.section.querySelector<HTMLElement>("[data-sys-text]");
    if (line === null || issue === null || text === null || s === null) return;
    issue.textContent = `#${String(s.issue)}`;
    text.textContent = line.getAttribute(`data-state-${s.state}`) ?? "";
    line.classList.toggle("is-waiting", ["asked", "parked", "waiting"].includes(s.state));
    line.classList.toggle("is-failed", ["failed", "restart", "stalled"].includes(s.state));
  }

  /** Moves every chip to its node's projection and marks the chips of busy stations. */
  private placeChips(active: Map<NodeId, Tone>): void {
    const tone = (id: StationId): Tone | undefined => {
      if (id === "local" || id === "remote") {
        const tones = [active.get(`${id}-1`), active.get(`${id}-2`)];
        return tones.includes("waiting") ? "waiting" : tones.find((x) => x !== undefined);
      }
      return active.get(id);
    };
    for (const id of STATIONS) {
      const chip = this.chips.get(id);
      if (chip === undefined) continue;
      const [x, y, z] = chipAnchor(this.layout, node(this.layout, id));
      this.v.set(x, y, z).project(this.camera);
      chip.style.left = `${((this.v.x + 1) * 50).toFixed(3)}%`;
      chip.style.top = `${((1 - this.v.y) * 50).toFixed(3)}%`;
      chip.dataset["placed"] = "";
      const t = tone(id);
      chip.classList.toggle("is-active", t === "teal" || t === "failed");
      chip.classList.toggle("is-waiting", t === "waiting");
    }
  }
}

function mount(): void {
  const section = document.querySelector<HTMLElement>("[data-sys-section]");
  const stage = section?.querySelector<HTMLElement>("[data-sys-stage]") ?? null;
  if (section === null || stage === null || section.dataset["mode"] === "animated") return;
  if (window.matchMedia(REDUCED).matches) return;
  try {
    new SystemScene(section, stage).start();
  } catch {
    // No context after all: the static frame stays.
  }
}

mount();
