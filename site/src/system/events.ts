// Events between the page script (loader.ts) and the lazily loaded WebGL modules (#748).

/** On document when the visitor pauses or resumes the motion (detail: { paused }). */
export const MOTION_EVENT = "gitoodo:motion";
/** On the system section: system.js took over from the static frame. */
export const ANIMATED_EVENT = "sys:animated";
/** On the system section: system.js gave up (context lost, reduced motion); the SVG is back. */
export const STATIC_EVENT = "sys:static";
