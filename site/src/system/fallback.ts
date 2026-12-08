// When the WebGL layers run (#748). Pure decisions over what the browser reports, so the fallback
// rules are unit-tested; loader.ts gathers the facts.

export interface MotionEnv {
  /** `prefers-reduced-motion: reduce`. */
  readonly reducedMotion: boolean;
  /** A WebGL 2 context could be created (three.js needs WebGL 2). */
  readonly webgl: boolean;
  /** `navigator.connection.saveData`. */
  readonly saveData: boolean;
  /** `navigator.deviceMemory` in GB, where the browser reports it. */
  readonly deviceMemory: number | undefined;
  /** `navigator.hardwareConcurrency`, where reported. */
  readonly cores: number | undefined;
}

export type SystemMode = "animated" | "static";

/**
 * The system graphic animates unless the visitor prefers reduced motion or WebGL is missing; then
 * the static SVG frame stays. It carries content, so it does not give way to data-saving hints.
 */
export function systemMode(env: MotionEnv): SystemMode {
  return env.reducedMotion || !env.webgl ? "static" : "animated";
}

/**
 * The hero's background layer is decoration: it also stays off when the visitor saves data or the
 * device hints at low memory (4 GB or less) or low power (2 cores or fewer). The CSS field stays.
 */
export function heroLayer(env: MotionEnv): boolean {
  if (env.reducedMotion || !env.webgl || env.saveData) return false;
  if (env.deviceMemory !== undefined && env.deviceMemory <= 4) return false;
  if (env.cores !== undefined && env.cores <= 2) return false;
  return true;
}

/** Device pixel ratio for a canvas, capped. */
export function pixelRatio(dpr: number, cap: number): number {
  if (!Number.isFinite(dpr) || dpr <= 0) return 1;
  return Math.min(dpr, cap);
}

/**
 * Size of the WebGL viewport that shows the frame `frameAspect` (width / height) inside an element
 * of `width` x `height` pixels: the frame is contained, so nothing of the scene is cut off.
 * Returns the orthographic half extents to add to the frame (in frame units) on each axis.
 */
export function containPad(
  width: number,
  height: number,
  frameAspect: number,
): { padX: number; padY: number } {
  if (width <= 0 || height <= 0) return { padX: 0, padY: 0 };
  const aspect = width / height;
  if (aspect > frameAspect) return { padX: (aspect / frameAspect - 1) / 2, padY: 0 };
  return { padX: 0, padY: (frameAspect / aspect - 1) / 2 };
}
