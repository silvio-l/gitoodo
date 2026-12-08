// Background illustrations of the onboarding panel (#617): one world of lanes and nodes (branches
// and commits), one motif per step. Inline SVG, so the colours follow the accent, light/dark and
// high contrast through CSS variables; decorative only (aria-hidden on the panel).
import type { ReactNode } from "react";
import { LogoMark } from "../../ui/Logo";
import type { Step } from "./model";

const W = 400;
const H = 480;

/** Smooth lane from (x1, y1) to (x2, y2), bending horizontally. */
function lane(x1: number, y1: number, x2: number, y2: number): string {
  const mid = (x1 + x2) / 2;
  return `M${String(x1)} ${String(y1)} C${String(mid)} ${String(y1)} ${String(mid)} ${String(y2)} ${String(x2)} ${String(y2)}`;
}

function Node({
  x,
  y,
  r = 7,
  lit = false,
}: {
  readonly x: number;
  readonly y: number;
  readonly r?: number;
  readonly lit?: boolean;
}) {
  return (
    <circle
      cx={x}
      cy={y}
      r={r}
      className={lit ? "onboarding-art__node onboarding-art__node--lit" : "onboarding-art__node"}
    />
  );
}

/** A lane with commits travelling along it (still under reduced motion). */
function Flow({ d, opacity = 1 }: { readonly d: string; readonly opacity?: number }) {
  return (
    <g style={{ opacity }}>
      <path d={d} className="onboarding-art__lane" />
      <path d={d} className="onboarding-art__flow" />
    </g>
  );
}

function Glow({ x, y, r }: { readonly x: number; readonly y: number; readonly r: number }) {
  return <circle cx={x} cy={y} r={r} fill="url(#onboarding-art-glow)" />;
}

/** The app mark on a tile centred on (x, y): where the lanes arrive. */
function MarkTile({
  x,
  y,
  size,
}: {
  readonly x: number;
  readonly y: number;
  readonly size: number;
}) {
  const pad = size * 0.2;
  return (
    <>
      <rect
        x={x - size / 2}
        y={y - size / 2}
        width={size}
        height={size}
        rx={size * 0.24}
        className="onboarding-art__tile"
      />
      <LogoMark x={x - size / 2 + pad} y={y - size / 2 + pad} size={size - pad * 2} />
    </>
  );
}

/** Lanes from the left edge converging on the app mark: everything that waits, gathered. */
function Gather() {
  const ys = [40, 110, 170, 240, 310, 370, 440];
  return (
    <>
      <Glow x={290} y={240} r={190} />
      {ys.map((y, i) => (
        <Flow key={y} d={lane(-20, y, 290, 240)} opacity={0.4 + (i % 3) * 0.2} />
      ))}
      {ys.map((y, i) =>
        i % 2 === 0 ? <Node key={y} x={70 + i * 12} y={y + (240 - y) * 0.08} /> : null,
      )}
      <circle cx={290} cy={240} r={92} className="onboarding-art__ring" style={{ opacity: 0.5 }} />
      <circle
        cx={290}
        cy={240}
        r={124}
        className="onboarding-art__ring"
        style={{ opacity: 0.25 }}
      />
      <MarkTile x={290} y={240} size={120} />
    </>
  );
}

/** Two nodes joined by a double lane through a ring: your computer and your forge. */
function Connect() {
  return (
    <>
      <Glow x={290} y={240} r={150} />
      <Flow d={lane(60, 300, 290, 200)} />
      <path
        d={lane(60, 316, 290, 216)}
        className="onboarding-art__lane"
        style={{ opacity: 0.45 }}
      />
      {[0, 1, 2].map((i) => (
        <rect
          key={i}
          x={290 - 34 - i * 22}
          y={208 - 34 - i * 22}
          width={68 + i * 44}
          height={68 + i * 44}
          rx={18 + i * 10}
          className="onboarding-art__ring"
          style={{ opacity: 0.7 - i * 0.2 }}
        />
      ))}
      <Node x={60} y={308} r={10} />
      <Node x={290} y={208} r={14} lit />
    </>
  );
}

/** A field of repos: each node a repo, some switched on. */
function Field() {
  const lit = new Set([1, 4, 5, 9, 12, 13, 14, 18, 20, 23, 25, 27, 30, 31]);
  const nodes: ReactNode[] = [];
  for (let row = 0; row < 7; row += 1) {
    const y = 60 + row * 60;
    nodes.push(
      <path
        key={`l${String(row)}`}
        d={`M-10 ${String(y)} H${String(W + 10)}`}
        className="onboarding-art__lane"
        style={{ opacity: 0.18 }}
      />,
    );
    for (let col = 0; col < 5; col += 1) {
      const i = row * 5 + col;
      nodes.push(<Node key={i} x={60 + col * 70 + (row % 2) * 35} y={y} r={9} lit={lit.has(i)} />);
    }
  }
  return (
    <>
      <Glow x={250} y={220} r={190} />
      {nodes}
    </>
  );
}

/** One lane splitting into parallel lanes and merging again: agents working side by side. */
function Split() {
  const ys = [120, 190, 260, 330];
  return (
    <>
      <Glow x={200} y={225} r={180} />
      <path d={`M-20 225 H70`} className="onboarding-art__lane" />
      <path d={`M330 225 H${String(W + 20)}`} className="onboarding-art__lane" />
      {ys.map((y) => (
        <g key={y}>
          <path d={lane(70, 225, 150, y)} className="onboarding-art__lane" />
          <Flow d={`M150 ${String(y)} H250`} />
          <path d={lane(250, y, 330, 225)} className="onboarding-art__lane" />
          <Node x={200} y={y} r={8} lit={y !== 260} />
        </g>
      ))}
      <Node x={70} y={225} r={10} />
      <Node x={330} y={225} r={12} lit />
    </>
  );
}

/** Ripples from one node: something new reached you. */
function Ripple() {
  return (
    <>
      <Glow x={230} y={240} r={170} />
      {[30, 62, 98, 138, 182].map((r, i) => (
        <circle
          key={r}
          cx={230}
          cy={240}
          r={r}
          className="onboarding-art__ring onboarding-art__pulse"
          style={{ opacity: 0.85 - i * 0.15, animationDelay: `${String(i * 0.6)}s` }}
        />
      ))}
      <path
        d={lane(-20, 380, 230, 240)}
        className="onboarding-art__lane"
        style={{ opacity: 0.4 }}
      />
      <Node x={230} y={240} r={14} lit />
    </>
  );
}

/** A rising arc over a horizon: Gitoodo is there before you look. */
function Rise() {
  return (
    <>
      <Glow x={220} y={330} r={200} />
      {[70, 110, 150, 190].map((r, i) => (
        <path
          key={r}
          d={`M${String(220 - r)} 330 A${String(r)} ${String(r)} 0 0 1 ${String(220 + r)} 330`}
          className="onboarding-art__ring"
          style={{ opacity: 0.9 - i * 0.2 }}
        />
      ))}
      <path d={`M-10 330 H${String(W + 10)}`} className="onboarding-art__lane" />
      {[60, 120, 320, 370].map((x) => (
        <Node key={x} x={x} y={330} r={6} />
      ))}
      <Node x={220} y={330} r={14} lit />
    </>
  );
}

/** Every lane merged into one: done. */
function Merge() {
  const ys = [90, 160, 230, 300, 370];
  return (
    <>
      <Glow x={260} y={230} r={180} />
      {ys.map((y, i) => (
        <path
          key={y}
          d={lane(-20, y, 260, 230)}
          className="onboarding-art__lane"
          style={{ opacity: 0.3 + i * 0.1 }}
        />
      ))}
      <path
        d={`M260 230 H${String(W + 20)}`}
        className="onboarding-art__lane onboarding-art__lane--main"
      />
      <Node x={260} y={230} r={22} lit />
      <path d="M249 230 l8 8 l15 -16" className="onboarding-art__check" />
    </>
  );
}

const MOTIF: Record<Step, () => ReactNode> = {
  language: Gather,
  account: Connect,
  repos: Field,
  copies: Field,
  worker: Connect,
  orchestrator: Merge,
  workers: Gather,
  work: Field,
  first: Rise,
  mode: Split,
  notifications: Ripple,
  autostart: Rise,
  usage: Merge,
};

export function OnboardingArt({ step }: { readonly step: Step }) {
  const Motif = MOTIF[step];
  return (
    <svg
      className="onboarding-art"
      viewBox={`0 0 ${String(W)} ${String(H)}`}
      preserveAspectRatio="xMidYMid slice"
      focusable="false"
      data-testid={`onboarding-art-${step}`}
    >
      <defs>
        <radialGradient id="onboarding-art-glow">
          <stop offset="0" className="onboarding-art__glow-in" />
          <stop offset="1" className="onboarding-art__glow-out" />
        </radialGradient>
      </defs>
      {/* Raised, so the motif's centre stays clear of the card on the panel's lower edge. */}
      <g transform="translate(0 -56)">
        <Motif />
      </g>
    </svg>
  );
}
