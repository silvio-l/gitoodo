// Line icons for header actions (16 pt, 1.5 pt stroke, currentColor). Decorative: buttons carry labels.

import "./Icon.css";

const PATHS = {
  sync: "M13 3.5v3h-3M3 12.5v-3h3M12.4 6.5A5 5 0 0 0 3.6 5.6M3.6 9.5a5 5 0 0 0 8.8.9",
  // Six teeth on a 60° pitch around (8, 8): tips on r 5.5 (1.9 wide), roots on r 4 (2.7 wide),
  // hub r 1.5. Generated, so every tooth is identical and the outline mirrors on both axes; the
  // outer edge (r 6.25 with stroke) matches the optical size of the sync icon.
  settings:
    "M7.05 2.58A5.5 5.5 0 0 1 8.95 2.58L9.35 4.23A4 4 0 0 1 10.59 4.95L12.22 4.47A5.5 5.5 0 0 1 13.17 6.11L11.94 7.29A4 4 0 0 1 11.94 8.71L13.17 9.89A5.5 5.5 0 0 1 12.22 11.53L10.59 11.05A4 4 0 0 1 9.35 11.77L8.95 13.42A5.5 5.5 0 0 1 7.05 13.42L6.65 11.77A4 4 0 0 1 5.41 11.05L3.78 11.53A5.5 5.5 0 0 1 2.83 9.89L4.06 8.71A4 4 0 0 1 4.06 7.29L2.83 6.11A5.5 5.5 0 0 1 3.78 4.47L5.41 4.95A4 4 0 0 1 6.65 4.23ZM9.5 8a1.5 1.5 0 1 1-3 0 1.5 1.5 0 1 1 3 0Z",
  back: "M10 3 5 8l5 5",
  external: "M9 3h4v4M13 3 7.5 8.5M11.5 9.5V13H3V4.5h3.5",
  detach: "M7 3H3v10h10V9M9.5 2.5h4v4M13.5 2.5 8 8",
  attach: "M7 3H3v10h10V9M13.5 2.5 8 8M8 4.5V8h3.5",
  chevron: "M6 3l5 5-5 5",
  up: "M3.5 10 8 5.5l4.5 4.5",
  down: "M3.5 6 8 10.5 12.5 6",
  arrowUp: "M8 12.5V3.5M4.5 7 8 3.5 11.5 7",
  arrowDown: "M8 3.5v9M4.5 9 8 12.5 11.5 9",
  // Points along the reading direction (mirrored in right-to-left text): "from → to".
  arrowForward: "M3.5 8h9M9 4.5 12.5 8 9 11.5",
  check: "M3.5 8.5l3 3 6-7",
  // Two ticks, "seen" (mark read); distinct from the single tick of "done".
  read: "M1.5 8.5l3 3 6-7M8.5 11.5l6-7",
  link: "M6.5 9.5l3-3M7.2 4.8l1-1a2.6 2.6 0 0 1 3.7 3.7l-1 1M8.8 11.2l-1 1a2.6 2.6 0 0 1-3.7-3.7l1-1",
  share: "M8 2.5v7.5M5.5 5 8 2.5 10.5 5M5.5 7H4v6.5h8V7h-1.5",
  plus: "M8 3v10M3 8h10",
  remove: "M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5",
  heart:
    "M8 13.5S2.5 10.2 2.5 6.2A2.9 2.9 0 0 1 8 4.8a2.9 2.9 0 0 1 5.5 1.4C13.5 10.2 8 13.5 8 13.5Z",
  chat: "M3 3.5h10v7H7l-3 2.5v-2.5H3Z",
  copy: "M5.5 5.5V3h7.5v7.5h-2.5M3 5.5h7.5V13H3Z",
  help: "M8 13.5a5.5 5.5 0 1 1 0-11 5.5 5.5 0 0 1 0 11ZM6.3 6.4a1.8 1.8 0 0 1 3.5.5c0 1.2-1.8 1.4-1.8 2.6M8 11.3v.1",
  close: "M4 4l8 8M12 4l-8 8",
  search: "M7 11.5a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9ZM10.3 10.3l3.2 3.2",
  lock: "M4.5 7.5h7v5.5h-7ZM6 7.5V5.5a2 2 0 0 1 4 0v2",
  bell: "M3 11h10l-1.5-2V6a3.5 3.5 0 0 0-7 0v3ZM6.5 13a1.5 1.5 0 0 0 3 0",
  terminal: "M2.5 3.5h11v9h-11ZM5 6.5l2 1.5-2 1.5M8.5 10h2.5",
  star: "M8 2.5l1.7 3.5 3.8.5-2.8 2.6.7 3.8L8 11.1l-3.4 1.8.7-3.8-2.8-2.6 3.8-.5Z",
  inbox: "M2.5 9.5 4.3 3.5h7.4l1.8 6v3h-11ZM2.5 9.5h3.2l.8 1.5h3l.8-1.5h3.2",
  clock: "M8 13.5a5.5 5.5 0 1 1 0-11 5.5 5.5 0 0 1 0 11ZM8 5v3.2l2 1.3",
  overview: "M3 3h4v4H3ZM9 3h4v4H9ZM3 9h4v4H3ZM9 9h4v4H9Z",
  // Three board columns of different fill, the board's status lanes.
  board: "M2.5 3h3v10h-3ZM6.5 3h3v6.5h-3ZM10.5 3h3v8h-3Z",
  // A bound book with its spine at the start side, the usual repository glyph.
  repo: "M3.5 12V4A1.5 1.5 0 0 1 5 2.5h7.5v8H5a1.5 1.5 0 0 0 0 3h7.5",
  folder: "M2.5 4.5a1 1 0 0 1 1-1h3l1.5 1.5h4.5a1 1 0 0 1 1 1v6.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1Z",
  owner: "M8 8a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5ZM3 13.5a5 4.5 0 0 1 10 0",
  pause: "M6 4.5v7M10 4.5v7",
  // Two chevrons pointing at each other: fold everything (#758).
  collapse: "M4.5 2.5 8 6l3.5-3.5M4.5 13.5 8 10l3.5 3.5",
  // Four corners pointing out: the terminal takes the window; pointing in: back to its place.
  maximize: "M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10",
  restore: "M6 2.5V6H2.5M13.5 6H10V2.5M10 13.5V10h3.5M2.5 10H6v3.5",
  health: "M2 8.5h3l1.5-4 3 7 1.5-3H14",
  // An arrow up out of the composer: send the message.
  send: "M8 13V3.5M4 7.5l4-4 4 4",
  // Three dots: more actions of one thing, in a menu (#1499).
  more: "M3.5 8h.01M8 8h.01M12.5 8h.01",
  play: "M5.5 3.8v8.4L12 8Z",
  // A filled-looking square: stop everything (the emergency stop).
  stop: "M4.5 4.5h7v7h-7Z",
  // A milestone flag on its pole.
  flag: "M4 14V2.5M4 3h7.5l-1.8 2.8 1.8 2.7H4",
  // A ticked circle: completing a release (#1139), apart from the flag that places issues in one.
  complete: "M8 13.5a5.5 5.5 0 1 1 0-11 5.5 5.5 0 0 1 0 11ZM5.5 8.2l1.8 1.8 3.2-3.7",
  // A label (#1707: the batch label edit).
  tag: "M2.5 2.5h5l6 6-5 5-6-6ZM5.5 5.5h.01",
  // Stacked layers: the model a step runs on.
  layers: "M8 2.5 13.5 5.5 8 8.5 2.5 5.5ZM2.5 8.5 8 11.5l5.5-3M2.5 11 8 14l5.5-3",
  // A curved arrow handing something on: forward a question (#704).
  forward: "M9.5 4 13 7.5 9.5 11M13 7.5H7a4 4 0 0 0-4 4v1",
  // Triage's verdict as a ranked list, longest bar first (the landing page's triage station).
  triage: "M3.5 4.5h.01M6.5 4.5h6M3.5 8h.01M6.5 8h4.5M3.5 11.5h.01M6.5 11.5h2.5",
  // A magnifier with a pulse in its lens (the landing page's resolver station).
  resolver:
    "M6.6 11a4.4 4.4 0 1 1 0-8.8 4.4 4.4 0 0 1 0 8.8ZM9.8 9.8l3.7 3.7M3.6 6.6h1.1l.9-1.6 1.3 3.2.9-1.6h1.1",
  // Two branches joined: a merged pull request.
  merged:
    "M5 5v6M5 5a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3ZM5 14a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3ZM11.5 10a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3ZM5 5c0 2.5 2 3.5 5 3.5",
  // A paper clip: attach a file to a new task (#1459).
  paperclip:
    "M12.5 7.5 8 12a3 3 0 0 1-4.2-4.2l4.7-4.7a2 2 0 0 1 2.8 2.8L6.6 10.6a1 1 0 0 1-1.4-1.4L9.5 5",
  // A sheet with a folded corner: an attached file that is no image.
  file: "M4 2.5h5l3 3v8H4ZM9 2.5v3h3",
  // A beetle with feelers and legs: reporting a bug (#1852).
  bug: "M5.5 7a2.5 2.5 0 0 1 5 0v3a2.5 2.5 0 0 1-5 0ZM8 7v5.5M6.5 4.8 5.5 3M9.5 4.8l1-1.8M5.5 8.5H3M10.5 8.5H13M5.5 6.5 3.5 5.5M10.5 6.5l2-1M5.7 11 3.8 12.5M10.3 11l1.9 1.5",
  // A phone upright with its home bar: the phone access (#1836).
  phone: "M5.5 1.5h5a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-5a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1ZM7 12h2",
  // Screenshot (#1857): take one, and the tools of the annotation editor.
  camera: "M2.5 5.5h2.5l1-1.5h4l1 1.5h2.5v7h-11ZM8 11a2 2 0 1 0 0-4 2 2 0 0 0 0 4Z",
  markArrow: "M3 13 13 3M7.5 3H13v5.5",
  markRect: "M2.5 4h11v8h-11Z",
  markMarker: "M2.5 10h11v3.5h-11ZM5 10V7.5l3-5 3 5V10",
  markText: "M3.5 4V2.5h9V4M8 2.5v11M6 13.5h4",
  markCounter: "M8 14a6 6 0 1 1 0-12 6 6 0 0 1 0 12ZM7 6.2 8.5 5v6",
  markConceal: "M2.5 2.5h11v11h-11ZM2.5 6.2h11M2.5 9.8h11M6.2 2.5v11M9.8 2.5v11",
  markCrop: "M4.5 1.5v10h10M1.5 4.5h10v10",
  pencil: "M10.5 2.5l3 3-8 8h-3v-3ZM9 4l3 3",
  undo: "M5.5 3.5 2.5 6.5l3 3M2.5 6.5h7a4 4 0 0 1 0 8H7",
  redo: "M10.5 3.5l3 3-3 3M13.5 6.5h-7a4 4 0 0 0 0 8H9",
  /** The prompt library (#1820): an open book. */
  library:
    "M8 4.5C6.8 3.6 5 3.2 2.5 3.3v9c2.5-.1 4.3.3 5.5 1.2 1.2-.9 3-1.3 5.5-1.2v-9C11 3.2 9.2 3.6 8 4.5ZM8 4.5v9",
} as const;

/** Name of a line icon. */
export type IconName = keyof typeof PATHS;

/** Icons that point along the reading direction; Icon.css mirrors them in right-to-left text. */
const DIRECTIONAL: ReadonlySet<keyof typeof PATHS> = new Set([
  "back",
  "chevron",
  "forward",
  "arrowForward",
]);

export function Icon({ name }: { readonly name: IconName }) {
  return (
    <svg
      className={DIRECTIONAL.has(name) ? "icon--directional" : undefined}
      viewBox="0 0 16 16"
      width="16"
      height="16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
