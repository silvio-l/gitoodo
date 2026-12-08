// The coding agents' own marks (#966), drawn wherever a worker, run or session names its agent
// (`AgentIcon`). Bundled as paths, never fetched: the frontend makes no network calls. Source and
// licence of each mark are in `AgentLogo.NOTICE.txt`; the marks are trademarks of their owners and
// only name the tool a worker runs (docs/agents.md, "Agent icons").
//
// Colours: Claude in its brand orange (`--color-agent-claude`, the deeper shade of its palette in
// light) and Gemini in its brand colours in every theme, both at least 3:1 against the light and
// dark surfaces (contrast.test.ts); Codex is monochrome and follows the text colour, as are the
// plain glyphs of Antigravity, OpenCode, Pi and the ACP agent (#1821), which are Gitoodo's own drawings.
// In forced colours all three take the system's text colour (AgentIcon.css).

import { useId, type JSX } from "react";
import type { AgentKind } from "../core/types";

/** Claude: the starburst. Simple Icons `claude` (CC0 1.0). */
const CLAUDE =
  "m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z";

/** Codex: the cloud with a prompt. Lobe Icons `codex` (MIT). */
const CODEX =
  "M8.086.457a6.105 6.105 0 013.046-.415c1.333.153 2.521.72 3.564 1.7a.117.117 0 00.107.029c1.408-.346 2.762-.224 4.061.366l.063.03.154.076c1.357.703 2.33 1.77 2.918 3.198.278.679.418 1.388.421 2.126a5.655 5.655 0 01-.18 1.631.167.167 0 00.04.155 5.982 5.982 0 011.578 2.891c.385 1.901-.01 3.615-1.183 5.14l-.182.22a6.063 6.063 0 01-2.934 1.851.162.162 0 00-.108.102c-.255.736-.511 1.364-.987 1.992-1.199 1.582-2.962 2.462-4.948 2.451-1.583-.008-2.986-.587-4.21-1.736a.145.145 0 00-.14-.032c-.518.167-1.04.191-1.604.185a5.924 5.924 0 01-2.595-.622 6.058 6.058 0 01-2.146-1.781c-.203-.269-.404-.522-.551-.821a7.74 7.74 0 01-.495-1.283 6.11 6.11 0 01-.017-3.064.166.166 0 00.008-.074.115.115 0 00-.037-.064 5.958 5.958 0 01-1.38-2.202 5.196 5.196 0 01-.333-1.589 6.915 6.915 0 01.188-2.132c.45-1.484 1.309-2.648 2.577-3.493.282-.188.55-.334.802-.438.286-.12.573-.22.861-.304a.129.129 0 00.087-.087A6.016 6.016 0 015.635 2.31C6.315 1.464 7.132.846 8.086.457zm-.804 7.85a.848.848 0 00-1.473.842l1.694 2.965-1.688 2.848a.849.849 0 001.46.864l1.94-3.272a.849.849 0 00.007-.854l-1.94-3.393zm5.446 6.24a.849.849 0 000 1.695h4.848a.849.849 0 000-1.696h-4.848z";

/** Gemini: the sparkle. Lobe Icons `gemini-color` (MIT). */
const GEMINI =
  "M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z";

/**
 * OpenCode, Pi and the ACP agent (#1821): plain monochrome glyphs drawn for Gitoodo, not the
 * products' own marks. OpenCode: a block in a frame.
 */
const OPENCODE =
  "M4 3h16a1 1 0 011 1v16a1 1 0 01-1 1H4a1 1 0 01-1-1V4a1 1 0 011-1zm2 3v12h12V6zm3 3h6v6H9z";

/**
 * Antigravity: a plain glyph drawn for Gitoodo (an arch lifting off a line), not the product's own
 * mark.
 */
const ANTIGRAVITY = "M12 2.5 20.5 18h-3.3L12 8.4 6.8 18H3.5zM4 20h16v1.8H4z";

/** Pi: the letter π. */
const PI =
  "M4 5h16v2.5H4zm4 2.5h2.5V19H8zm6 0h2.5v8.5a1 1 0 001 1H20V19h-2.5a3.5 3.5 0 01-3.5-3.5z";

/** The ACP agent, whatever program it is: two ends joined by one protocol. */
const ACP =
  "M6 8.5a3.5 3.5 0 110 7 3.5 3.5 0 010-7zm12 0a3.5 3.5 0 110 7 3.5 3.5 0 010-7zM9 11h6v2H9z";

/** Gemini's brand blue, the base of its sparkle. */
export const GEMINI_BLUE = "#3186FF";

function Claude() {
  return <path className="agent-logo__fill" fill="var(--color-agent-claude)" d={CLAUDE} />;
}

/** A solid shape weighs more than the open starburst and sparkle: drawn at 87.5 %, centred. */
function Codex() {
  return (
    <path
      className="agent-logo__fill"
      fill="currentColor"
      fillRule="evenodd"
      transform="translate(1.5 1.5) scale(0.875)"
      d={CODEX}
    />
  );
}

/** The Gemini sparkle: brand blue with the green, red and yellow washes of its gradient. */
function Gemini() {
  // One id per instance: a gradient referenced through a duplicate id breaks once the first copy
  // is hidden.
  const id = useId();
  const green = `${id}-g`;
  const red = `${id}-r`;
  const yellow = `${id}-y`;
  return (
    <>
      <defs>
        <linearGradient id={green} gradientUnits="userSpaceOnUse" x1="7" x2="11" y1="15.5" y2="12">
          <stop stopColor="#08B962" />
          <stop offset="1" stopColor="#08B962" stopOpacity="0" />
        </linearGradient>
        <linearGradient id={red} gradientUnits="userSpaceOnUse" x1="8" x2="11.5" y1="5.5" y2="11">
          <stop stopColor="#F94543" />
          <stop offset="1" stopColor="#F94543" stopOpacity="0" />
        </linearGradient>
        <linearGradient
          id={yellow}
          gradientUnits="userSpaceOnUse"
          x1="3.5"
          x2="17.5"
          y1="13.5"
          y2="12"
        >
          <stop stopColor="#FABC12" />
          <stop offset=".46" stopColor="#FABC12" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path className="agent-logo__fill" fill={GEMINI_BLUE} d={GEMINI} />
      <path className="agent-logo__wash" fill={`url(#${green})`} d={GEMINI} />
      <path className="agent-logo__wash" fill={`url(#${red})`} d={GEMINI} />
      <path className="agent-logo__wash" fill={`url(#${yellow})`} d={GEMINI} />
    </>
  );
}

/** A monochrome glyph of #1821 in the text colour. */
function glyph(d: string) {
  return function Glyph() {
    return <path className="agent-logo__fill" fill="currentColor" fillRule="evenodd" d={d} />;
  };
}

/** Every agent has its mark: a new `AgentKind` does not compile without one. */
const MARKS: Readonly<Record<AgentKind, () => JSX.Element>> = {
  claude_code: Claude,
  codex: Codex,
  antigravity: glyph(ANTIGRAVITY),
  gemini: Gemini,
  opencode: glyph(OPENCODE),
  pi: glyph(PI),
  acp: glyph(ACP),
};

/** The agent's mark, `size` px square; decorative, the surrounding `AgentIcon` names it. */
export function AgentLogo({ agent, size }: { readonly agent: AgentKind; readonly size: number }) {
  const Mark = MARKS[agent];
  return (
    <svg
      className="agent-logo"
      viewBox="0 0 24 24"
      width={size}
      height={size}
      aria-hidden="true"
      focusable="false"
    >
      <Mark />
    </svg>
  );
}
