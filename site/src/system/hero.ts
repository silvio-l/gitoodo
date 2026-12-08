// The hero's background layer (#748): a calm depth field behind the hero text that echoes the system
// graphic below. A field of fine points rides a slow swell; lines carry work from the left (ideas,
// amber) through the forge (blue) and the orchestrator (violet) to the workers (teal) and converge on
// the merge on the right. Bright packets travel the lines, and a station's flat slab lights up as
// one arrives. Colours come from CSS custom properties on the host (system.css, `--hero-gl-*`), which
// follow the system graphic's role palette. Loaded as assets/hero.js after load and idle
// (loader.ts); shares the three.js chunk with system.js. Purely decorative (aria-hidden), masked
// under the hero text in system.css, ~30 fps, pixel ratio at most 1.5, paused offscreen, in hidden
// tabs and with the page's pause control. The camera drifts slowly and leans a little toward a
// mouse; touch and pen never move it.

import {
  AdditiveBlending,
  BufferAttribute,
  BufferGeometry,
  Color,
  Group,
  LineSegments,
  NormalBlending,
  PerspectiveCamera,
  Points,
  Scene,
  ShaderMaterial,
  WebGLRenderer,
} from "three";

import { MOTION_EVENT } from "./events";
import { pixelRatio } from "./fallback";
import { at, ROLE_STOPS, routes, STATIONS } from "./heroFlow";
import { motionPaused, onTheme } from "./theme";

const FRAME_MS = 1000 / 30;
/** Packets in flight and the trail points behind each. */
const PACKETS = 30;
const TRAIL = 5;

const COMMON = /* glsl */ `
uniform float uTime;
uniform float uScale;
uniform vec3 uIdea;
uniform vec3 uForge;
uniform vec3 uBrain;
uniform vec3 uDone;
float swell(vec2 p) {
  return 0.22 * sin(p.x * 0.3 + uTime * 0.35) * cos(p.y * 0.4 + uTime * 0.22)
       + 0.12 * sin((p.x + p.y) * 0.18 - uTime * 0.27);
}
vec3 role(float x) {
  vec3 c = mix(uIdea, uForge, smoothstep(${ROLE_STOPS.idea.toFixed(1)}, ${ROLE_STOPS.forge.toFixed(1)}, x));
  c = mix(c, uBrain, smoothstep(${(ROLE_STOPS.forge + 2).toFixed(1)}, ${ROLE_STOPS.brain.toFixed(1)}, x));
  return mix(c, uDone, smoothstep(${(ROLE_STOPS.brain + 2).toFixed(1)}, ${ROLE_STOPS.done.toFixed(1)}, x));
}
float depthFade(float depth) {
  return smoothstep(80.0, 46.0, depth) * smoothstep(8.0, 16.0, depth);
}`;

const FIELD_VERT = /* glsl */ `${COMMON}
uniform vec3 uField;
attribute float aSeed;
varying vec3 vColor;
varying float vAlpha;
void main() {
  vec3 p = position;
  p.y += swell(p.xz);
  vec4 mv = modelViewMatrix * vec4(p, 1.0);
  gl_Position = projectionMatrix * mv;
  float depth = -mv.z;
  gl_PointSize = uScale * (2.0 + aSeed * 0.9) * (42.0 / depth);
  // The field takes a hint of the role colour above it; crests catch a little more light.
  vColor = mix(uField, role(p.x), 0.35);
  vAlpha = depthFade(depth) * (0.75 + 1.2 * max(p.y, 0.0));
}`;

const LINE_VERT = /* glsl */ `${COMMON}
attribute float aLift;
attribute float aStation;
uniform float uPulse[${String(STATIONS.length)}];
varying vec3 vColor;
varying float vAlpha;
void main() {
  vec3 p = position;
  p.y += swell(p.xz) + aLift;
  vec4 mv = modelViewMatrix * vec4(p, 1.0);
  gl_Position = projectionMatrix * mv;
  vColor = role(p.x);
  float pulse = aStation < 0.0 ? 0.0 : uPulse[int(aStation)];
  vAlpha = depthFade(-mv.z) * (aStation < 0.0 ? 0.55 : 0.9 + 0.6 * pulse);
}`;

const PACKET_VERT = /* glsl */ `${COMMON}
attribute float aSize;
attribute float aFade;
varying vec3 vColor;
varying float vAlpha;
void main() {
  vec3 p = position;
  p.y += swell(p.xz) + 0.34;
  vec4 mv = modelViewMatrix * vec4(p, 1.0);
  gl_Position = projectionMatrix * mv;
  gl_PointSize = uScale * aSize * (42.0 / -mv.z);
  vColor = role(p.x);
  vAlpha = depthFade(-mv.z) * aFade;
}`;

const LINE_FRAG = /* glsl */ `
uniform float uAlpha;
varying vec3 vColor;
varying float vAlpha;
void main() {
  gl_FragColor = vec4(vColor, uAlpha * vAlpha);
}`;

const POINT_FRAG = /* glsl */ `
uniform float uAlpha;
varying vec3 vColor;
varying float vAlpha;
void main() {
  float d = length(gl_PointCoord - 0.5);
  if (d > 0.5) discard;
  gl_FragColor = vec4(vColor, uAlpha * vAlpha * (1.0 - smoothstep(0.3, 0.5, d)));
}`;

function field(): BufferGeometry {
  const cols = 132;
  const rows = 64;
  const pos = new Float32Array(cols * rows * 3);
  const seed = new Float32Array(cols * rows);
  let i = 0;
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      pos[i * 3] = (c - cols / 2) * 0.46;
      pos[i * 3 + 2] = 14 - r * 0.66;
      seed[i] = ((c * 73 + r * 151) % 97) / 97;
      i++;
    }
  }
  const g = new BufferGeometry();
  g.setAttribute("position", new BufferAttribute(pos, 3));
  g.setAttribute("aSeed", new BufferAttribute(seed, 1));
  return g;
}

/** The flow lines (one per route) and every station's slab, as one set of segments. */
function lines(paths: ReturnType<typeof routes>): BufferGeometry {
  const pos: number[] = [];
  const lift: number[] = [];
  const station: number[] = [];
  const seg = (
    ax: number,
    ay: number,
    az: number,
    bx: number,
    by: number,
    bz: number,
    s: number,
  ): void => {
    pos.push(ax, 0, az, bx, 0, bz);
    lift.push(ay, by);
    station.push(s, s);
  };
  for (const r of paths) {
    for (let k = 1; k < r.xs.length; k++) {
      seg(r.xs[k - 1] ?? 0, 0.3, r.zs[k - 1] ?? 0, r.xs[k] ?? 0, 0.3, r.zs[k] ?? 0, -1);
    }
  }
  STATIONS.forEach((s, i) => {
    const rings = s.double ? [s.size / 2, s.size / 2 - 0.28] : [s.size / 2];
    for (const h of rings) {
      const c: [number, number][] = [
        [s.x - h, s.z - h],
        [s.x + h, s.z - h],
        [s.x + h, s.z + h],
        [s.x - h, s.z + h],
      ];
      for (let k = 0; k < 4; k++) {
        const [ax, az] = c[k] ?? [0, 0];
        const [bx, bz] = c[(k + 1) % 4] ?? [0, 0];
        seg(ax, 0.5, az, bx, 0.5, bz, i);
        if (h === s.size / 2) {
          // A flat slab: top outline, bottom outline and the corners between them.
          seg(ax, 0.3, az, bx, 0.3, bz, i);
          seg(ax, 0.3, az, ax, 0.5, az, i);
        }
      }
    }
  });
  const g = new BufferGeometry();
  g.setAttribute("position", new BufferAttribute(new Float32Array(pos), 3));
  g.setAttribute("aLift", new BufferAttribute(new Float32Array(lift), 1));
  g.setAttribute("aStation", new BufferAttribute(new Float32Array(station), 1));
  return g;
}

function packets(): BufferGeometry {
  const n = PACKETS * TRAIL;
  const size = new Float32Array(n);
  const fade = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const k = i % TRAIL;
    size[i] = k === 0 ? 5 : 3.6 - k * 0.5;
    fade[i] = k === 0 ? 1 : 0.55 - k * 0.1;
  }
  const g = new BufferGeometry();
  g.setAttribute("position", new BufferAttribute(new Float32Array(n * 3), 3));
  g.setAttribute("aSize", new BufferAttribute(size, 1));
  g.setAttribute("aFade", new BufferAttribute(fade, 1));
  return g;
}

function mount(): void {
  const host = document.querySelector<HTMLElement>("[data-hero-3d]");
  if (host === null || host.childElementCount > 0) return;
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;

  let renderer: WebGLRenderer;
  try {
    renderer = new WebGLRenderer({ antialias: true, alpha: true, powerPreference: "low-power" });
  } catch {
    return;
  }
  const ratio = pixelRatio(window.devicePixelRatio, 1.5);
  renderer.setPixelRatio(ratio);
  const canvas = renderer.domElement;
  canvas.setAttribute("aria-hidden", "true");
  host.append(canvas);

  const scene = new Scene();
  // Far back with a narrow lens: little perspective, close to the system graphic's isometric view.
  const camera = new PerspectiveCamera(20, 2, 1, 140);
  const wide = { fov: 20, base: { x: 0, y: 24, z: 27.4 }, target: { x: 0, y: 0, z: -7 } };
  const tall = { fov: 46, base: { x: 0, y: 30, z: 20 }, target: { x: 0, y: 0, z: -2 } };
  let view = wide;

  const u = {
    uTime: { value: 0 },
    uScale: { value: ratio },
    uIdea: { value: new Color() },
    uForge: { value: new Color() },
    uBrain: { value: new Color() },
    uDone: { value: new Color() },
    uField: { value: new Color() },
    uPulse: { value: STATIONS.map(() => 0) },
  };
  const material = (vertexShader: string, fragmentShader: string): ShaderMaterial =>
    new ShaderMaterial({
      vertexShader,
      fragmentShader,
      uniforms: { ...u, uAlpha: { value: 1 } },
      transparent: true,
      depthWrite: false,
      depthTest: false,
    });
  const fieldMat = material(FIELD_VERT, POINT_FRAG);
  const lineMat = material(LINE_VERT, LINE_FRAG);
  const packetMat = material(PACKET_VERT, POINT_FRAG);

  const paths = routes();
  const packetGeo = packets();
  const packetPos = packetGeo.getAttribute("position") as BufferAttribute;
  const packetPoints = new Points(packetGeo, packetMat);
  packetPoints.frustumCulled = false;
  const world = new Group();
  world.add(new Points(field(), fieldMat), new LineSegments(lines(paths), lineMat), packetPoints);
  scene.add(world);

  // Each packet keeps its route, speed and start; a trip takes 26 to 40 seconds.
  const flights = Array.from({ length: PACKETS }, (_, i) => ({
    route: paths[(i * 4) % paths.length] ?? paths[0],
    speed: 1 / (26 + ((i * 7) % 15)),
    phase: (i * 0.618034) % 1,
  }));

  const colors = (): void => {
    const css = getComputedStyle(host);
    const v = (name: string, fallback: string): string =>
      css.getPropertyValue(name).trim() || fallback;
    u.uIdea.value.setStyle(v("--hero-gl-idea", "#b45309"));
    u.uForge.value.setStyle(v("--hero-gl-forge", "#1d4ed8"));
    u.uBrain.value.setStyle(v("--hero-gl-brain", "#6d28d9"));
    u.uDone.value.setStyle(v("--hero-gl-done", "#126b67"));
    u.uField.value.setStyle(v("--hero-gl-field", "#126b67"));
    // Dark adds light onto the page; light lays the colour on at partial alpha.
    const dark = v("--hero-gl-blend", "normal") === "add";
    const alpha = Number.parseFloat(v("--hero-gl-alpha", "1")) || 1;
    const set = (m: ShaderMaterial, a: number): void => {
      (m.uniforms["uAlpha"] as { value: number }).value = a * alpha;
      m.blending = dark ? AdditiveBlending : NormalBlending;
      m.needsUpdate = true;
    };
    set(fieldMat, dark ? 0.5 : 0.42);
    set(lineMat, dark ? 0.5 : 0.65);
    set(packetMat, 1);
  };
  colors();

  const resize = (): void => {
    const w = host.clientWidth;
    const h = host.clientHeight;
    if (w === 0 || h === 0) return;
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    // Portrait phones turn the flow a quarter: ideas at the back (top), the merge in front, so the
    // run spans the height behind the copy instead of a thin band across it.
    view = w < 768 && h > w ? tall : wide;
    world.rotation.y = view === tall ? -Math.PI / 2 : 0;
    world.position.x = view === tall ? -7.5 : 0;
    // Wide: open the lens on narrower windows, so ideas and merge stay inside the frame.
    const reach = Math.hypot(view.base.y - view.target.y, view.base.z - view.target.z);
    camera.fov =
      view === tall
        ? view.fov
        : Math.max(view.fov, (2 * Math.atan(14.5 / (camera.aspect * reach)) * 180) / Math.PI);
    camera.updateProjectionMatrix();
  };
  resize();

  // A slight lean toward a mouse, only where hover is the primary input.
  const fine = window.matchMedia("(hover: hover) and (pointer: fine)");
  const pointer = { x: 0, y: 0 };
  const lean = { x: 0, y: 0 };
  window.addEventListener(
    "pointermove",
    (e) => {
      if (e.pointerType !== "mouse" || !fine.matches) return;
      pointer.x = (e.clientX / window.innerWidth) * 2 - 1;
      pointer.y = (e.clientY / window.innerHeight) * 2 - 1;
    },
    { passive: true },
  );

  let time = 0;
  const step = (): void => {
    const pulse = u.uPulse.value;
    for (let s = 0; s < pulse.length; s++) pulse[s] = (pulse[s] ?? 0) * 0.9;
    const arr = packetPos.array as Float32Array;
    flights.forEach((f, i) => {
      if (f.route === undefined) return;
      const head = (time * f.speed + f.phase) % 1;
      for (let k = 0; k < TRAIL; k++) {
        const [x, z] = at(f.route, head - k * 0.004);
        const o = (i * TRAIL + k) * 3;
        arr[o] = x;
        arr[o + 2] = z;
        if (k !== 0) continue;
        STATIONS.forEach((s, j) => {
          if (Math.abs(s.x - x) < s.size / 2 && Math.abs(s.z - z) < s.size / 2) pulse[j] = 1;
        });
      }
    });
    packetPos.needsUpdate = true;
  };

  const render = (): void => {
    lean.x += (pointer.x - lean.x) * 0.04;
    lean.y += (pointer.y - lean.y) * 0.04;
    // A slow drift of the camera, a few degrees either way.
    const drift = Math.sin(time * 0.045);
    const lift = Math.sin(time * 0.031);
    const { base, target } = view;
    camera.position.set(
      base.x + drift * 3 + lean.x * 2.4,
      base.y + lift * 1.2 - lean.y * 1.2,
      base.z,
    );
    camera.lookAt(target.x + drift * 0.5, target.y, target.z);
    u.uTime.value = time;
    step();
    renderer.render(scene, camera);
  };
  const running = (): boolean => !dead && visible && !document.hidden && !motionPaused();
  let last = 0;
  let lastFrame = 0;
  let frame = 0;
  let visible = true;
  let dead = false;
  const tick = (now: number): void => {
    frame = 0;
    if (!running()) return;
    if (now - lastFrame >= FRAME_MS - 1) {
      time += Math.min(0.1, (now - last) / 1000);
      last = now;
      lastFrame = now;
      render();
    }
    frame = requestAnimationFrame(tick);
  };
  const sync = (): void => {
    if (running() && frame === 0) {
      last = performance.now();
      frame = requestAnimationFrame(tick);
    } else if (!running() && frame !== 0) {
      cancelAnimationFrame(frame);
      frame = 0;
    }
  };

  canvas.addEventListener("webglcontextlost", (e) => {
    e.preventDefault();
    dead = true;
    host.classList.remove("is-ready");
    canvas.remove();
  });
  new ResizeObserver(() => {
    resize();
    render();
  }).observe(host);
  new IntersectionObserver((entries) => {
    visible = entries.some((e) => e.isIntersecting);
    sync();
  }).observe(host);
  document.addEventListener("visibilitychange", sync);
  document.addEventListener(MOTION_EVENT, sync);
  window.matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", (e) => {
    if (!e.matches) return;
    dead = true;
    sync();
    host.classList.remove("is-ready");
  });
  onTheme(() => {
    colors();
    render();
  });

  // Start part-way into the flow, so the first frame already has packets on every stretch.
  time = 12;
  render();
  requestAnimationFrame(() => {
    host.classList.add("is-ready");
  });
  sync();
}

mount();
