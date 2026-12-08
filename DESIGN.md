---
# Landing page design system (site/). Source of truth for site/src/site.css. Colours, radii and
# the font stack are the app's (src/ui/tokens.css).
colors:
  surface: "#ffffff"
  surface-2: "#f6f6f8"
  ink: "#17171a"
  ink-muted: "#52525b"
  line: "#e3e3e8"
  line-strong: "#c4c4cc"
  waiting: "#9a2a9e"
  accent: "#126b67"
  teal-ink: "#126b67"
  check: "#17171a"
  primary-bg: "#17171a"
  on-primary: "#ffffff"
  heart: "#c41f68"
  brand-teal: "#29aea9"
  brand-magenta: "#b235b6"
  dark-surface: "#1c1c20"
  dark-surface-2: "#26262b"
  dark-ink: "#f2f2f4"
  dark-ink-muted: "#aaaab4"
  dark-line: "#3a3a41"
  dark-line-strong: "#5a5a63"
  dark-waiting: "#e68ae7"
  dark-accent: "#33c2bc"
  dark-primary-bg: "#f2f2f4"
  dark-on-primary: "#17171a"
  dark-heart: "#f472b6"
  paypal: "#002991"
  kofi: "#ff6433"
  github-sponsors: "#ea4aaa"
typography:
  ui: { fontFamily: "system-ui, -apple-system, Segoe UI, sans-serif", weight: 400 }
  display: { fontFamily: "system-ui", weight: 650, lineHeight: 1.08, letterSpacing: "-0.035em" }
  mono: { fontFamily: "ui-monospace, SF Mono, Menlo, Consolas", weight: 400 }
  scale: [13, 15, 17, 19, 21, 28, 34, 48, 60, 76]
rounded: [6, 8, 12, 999]
spacing: { base: 4, steps: [8, 12, 16, 24, 32, 48, 64, 72, 88, 128] }
motion: video
breakpoints: [480, 768, 1024, 1100]
---

# Design system

## Principles

1. The page looks like the app it sells: the same tokens, the same system font, the same lockup. Premium comes from scale, tight tracking, generous space, one large product frame, 1px lines and real captures, not from effects.
2. Real app captures and the product video prove each claim. No illustrations of UI the app does not have.
3. Colour keeps the app's meanings. Magenta (`waiting`) marks something waiting: the bars of the mark and the "oodo" of the wordmark. Teal marks handled and finished states (release bar, stage steps) and the 2px focus ring. Buttons are ink, except the hero's primary call to action, which is filled with `waiting` magenta as the hero's single accent (AA in both themes, teal focus ring, `site/TASTE.md`); links are ink with a grey underline. No red, no gradients, no glow, no glass; the one exception is the hero background (a restrained teal-tinted field, dot grid and stage, `site/TASTE.md`).
4. The orchestrator comes first: hero, showcase and feature rows describe the orchestrator; the direct mode and the store build appear only in the FAQ.
5. Only shipped claims: what the app does not do yet is not on the page, neither hidden nor tagged as a placeholder (a test fails on placeholder markers).

## Layout

- Container 1152px, gutter 24px (16px below 480px). Body measure max 64ch.
- Order: centred hero (eyebrow pill, headline, two-line lead, download-first CTA, offset stack of board and question card on a tinted stage over a teal-tinted field, "works with" wordmarks) → showcase (tabs over one large frame) → stage → feature rows (text beside a framed capture, alternating) → bento grid → comparison table → agents → FAQ (centred, 760px, chevrons) → download (installers from `site/releases.json`, developers' build fold) → support → footer (lockup; product, docs, community from `site/community.json`, legal; languages). A round contact launcher sits bottom right (bottom left in RTL) on every page.
- Hero entrance (CSS only, `prefers-reduced-motion: no-preference`): text rises in a 60ms stagger, the board from 40% opacity, the card 220ms later; never from nothing, no perspective (it blurs text).
- Section rhythm: 128px between sections on desktop, 104px from 1024px, 80px below 768px.

## Brand

The brand has three forms. Pick by position, never mix them.

| Form                                 | What                                                                                                                                                                                        | Where                                                                                                                                                                                                                                                  |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **Wordmark** (Wortbildmarke, lockup) | Mark (tray `brand-teal`, bars `waiting`, check `check`) plus the lettering "Git" in `brand-teal` and "oodo" in `waiting`, one picture in the coordinates of assets/brand/gitoodo-lockup.svg | Every place where Gitoodo is shown as a logo or stands for the app in a picture: site header, footer, docs and privacy pages, the app chip of the system graphic, the app's header (the same on every view, a second way to the start page) and About. |
| **Mark only**                        | The three parts of the mark, no lettering                                                                                                                                                   | Only where the name is not beside it: app icon, favicon, tray icon, onboarding art. The app's header never swaps the wordmark for the mark and a view title.                                                                                           |
| **Plain name**                       | The text "Gitoodo"                                                                                                                                                                          | Prose, headings, table headers, alt texts, accessible names, badges without a mark. Always "Gitoodo": capital G, rest lower case; never "Git-to-do", "GitooDo" or "gitoodo" (that is only the technical name in code, paths and commands).             |

- One source each: the site renders the wordmark only through `wordmark()` in site/src/wordmark.ts (the header link through `lockup()` in site/src/render.ts); the app only through `Lockup` and `LogoMark` in src/ui/Logo.tsx. Path data lives once in src/ui/logoPaths.ts.
- **Never the mark next to the name as live text.** That is an incomplete wordmark with the wrong font and colours; use the wordmark instead. Never recolour the lettering (no white or ink "Gitoodo" beside the mark), never set the name in another font beside the mark, never stretch, never mirror (also in RTL).
- Colours come from tokens, so both themes work: `brand-teal` and `waiting` for the lettering, `check` for the check (ink in light, near-white in dark). The magenta of "oodo" is `waiting` (#9a2a9e light, #e68ae7 dark).
- Size: the mark's height sets the size; the lettering's x-height follows. Minimum 16px picture height on screen (the system graphic's chip), 22–26px in headers, 40px in About. Below 16px use the mark only (favicon, tray); the one exception is the static no-JS frame of the system graphic, which scales as one picture and keeps the wordmark a little taller than its label text.
- Clear space: at least the height of the check circle (about a quarter of the picture height) around the wordmark; in a chip at least the chip's padding.
- Accessible name: a standalone wordmark is an image or link named "Gitoodo" (`aria-label`); inside a control with its own name it is `aria-hidden`.
- Guards: site/src/brand.test.ts (every mark on every rendered page is part of a full wordmark, none stands beside the name as text, only wordmark.ts reads the paths, no old spellings) and src/ui/brand.test.ts (only Logo.tsx reads the paths, `LogoMark` never beside the name). Both run in `npm test` and the CI gate.

## Components

- **Lockup**: the wordmark (see Brand) in a link with `aria-label="Gitoodo"`, 26px high.
- **Button**: primary = `primary-bg` ground, `on-primary` text (ink in light, near-white in dark, as in the app); secondary = 1px `line-strong`, transparent. Radius 8, height 44 (40 small, 48 large). Press scales to 0.97.
- **Frame**: 12px radius, 1px line, one soft shadow; panel captures sit centred on `surface-2`, wide captures fill the frame.
- **Showcase tabs**: segmented control on `surface-2`; ARIA tablist with arrow keys (mirrored in RTL), Home and End; no autoplay. Without JS every panel stands in a column.
- **Card** (bento): 1px line, 12px radius; captures on top crop from the top; hover lifts 2px and scales the capture to 1.02.
- **System graphic roles** (site/src/system, `GROUPS` in model.ts, tokens `--sys-<group>` in system.css, read by the WebGL scene through theme.ts): each tile, its icon, outline and label chip carry the hue of its role group, so what belongs together reads as one. `owner` amber (idea and the Gitoodo app, each with the product owner's avatar: you act from outside the pipeline), `forge` blue (forge, pull request, checks, merge: what lives on the forge), `brain` violet (classifier, dispatcher and resolver: the orchestrator's decisions), `workers` teal (both hosts and their worker tiles). At rest: a light tint (`-wash`), the outline 70 % group hue and the icon in the group hue; active (the issue is there): the stronger fill (`-strong`), a full outline and a ring on the chip. Magenta stays reserved for "waiting on you" and overrides the group. Each tile also has its own icon (bulb, app mark, stacked issue cards, funnel, hub, magnifier with a pulse in its lens for the resolver, `>_` prompt, PR branches, checklist, merged branches with a tick), so roles stay apart without colour (deuteranopia and protanopia fold violet into blue and amber into olive). No legend: the chips name every tile. Label tags (`#N` plus the label in mono, model `tagAt`) take the label's colour: `ready` violet (the classifier sets it), `in-progress` teal, `needs-human` magenta, `stalled` ink; failing checks and a stalled issue on its way to the resolver mark the token and the checks tile in ink, as on the board. While the resolver's run holds a worker slot, that tile turns violet and shows the resolver's magnifier instead of the `>_` prompt.
- **Comparison**: one table, Gitoodo column with the ink check circle, other columns as short text or a dash with screen-reader text.

## Contrast (WCAG 2.2)

| Pair                                                        | Light | Dark  |
| ----------------------------------------------------------- | ----- | ----- |
| ink / surface                                               | 17.89 | 15.19 |
| ink-muted / surface                                         | 7.73  | 7.38  |
| ink-muted / surface-2                                       | 7.16  | 6.54  |
| accent / surface (focus ring)                               | 6.32  | 7.75  |
| teal-ink / surface (release label)                          | 6.96  | 7.75  |
| waiting / surface (wordmark "oodo", bars)                   | 6.56  | 7.40  |
| brand-teal / surface (mark and "Git" fill only, never text) | 2.72  | 6.25  |
| sys-owner / surface (system graphic outline, icon, chip)    | 5.02  | 8.15  |
| sys-forge / surface                                         | 6.70  | 6.61  |
| sys-brain / surface                                         | 7.10  | 6.64  |
| sys-workers / surface                                       | 6.32  | 7.75  |
| sys-group / its active fill (`-strong`), lowest of four     | 3.89  | 4.53  |
| ink / sys-group active fill (chip text), lowest of four     | 12.04 | 8.87  |

## Motion

Tier **video** with one signature moment.

- Product video in the showcase: muted, `playsinline`, loops, plays only while in view; `prefers-reduced-motion` never autoplays. The play/pause toggle sits in a bar under the video, never over it.
- Stage: while the card scrolls through the viewport, GSAP ScrollTrigger scrubs its five steps from 35 % opacity to full and fills the release bar. No pin, so no empty strip opens around it. Without JS, with reduced motion and below 768px it is a plain list.
- Rows and the bento grid enter from 14px below and 40 % opacity once, never from nothing.
- Hover and press 100–200ms `cubic-bezier(0.22, 1, 0.36, 1)`, only `transform`, `opacity` and colours.
- Never: bounce, typing cursors, marquees, parallax on text, scroll hijacking.
- System graphic (#748, after the hero): a lazily loaded three.js scene (one shared, tree-shaken chunk) of the real pipeline, forge → classifier → dispatcher → workers on this and remote machines → PR → checks → merge, with one question going to the menu bar and back. It shows the dispatcher as the product runs it (model.ts header, guarded by model.test.ts): a worker tile exists only while it runs, rising from its machine when the dispatcher starts it and sinking when it hands over its PR or asks (empty slots are dashed outlines); two slots per machine, four pips on the dispatcher chip count the taken ones, and a fifth issue waits as "all slots taken" until one frees; placement follows `place` (least loaded machine, this one on a tie); failing checks restart the worker on the same machine and branch; when they fail again the issue is `stalled` and goes down a dashed lane to the resolver (a violet tile in front of PR and checks), which waits for the next slot on this machine, takes it ahead of the issue waiting in the queue, runs there as a violet tile with its own icon, resolves the issue and sends it on to PR, checks and merge (one attempt per issue). The classifier's decision shows as a label tag above its tile (an answered issue's `needs-human` struck through, then `ready`), the tag rides to the dispatcher, which swaps it for `in-progress`; tags hide while a worker or the PR has the issue. Role hues per group (Components, "System graphic roles"), magenta only while an issue waits on the human; flat slabs, 1px lines, no glow. Static SVG frame without JS, with reduced motion, without WebGL and after a lost context; the aspect box is reserved. Renders only in view and in a visible tab; a pause button sits in the bar under it.
- Hero layer: a calm depth field behind the hero (same three.js chunk) that echoes the system graphic: lines carry work from ideas on the left through forge and orchestrator to the workers and the merge on the right, packets travel them and flat slab outlines light up as one arrives; on portrait phones the flow runs top to bottom. Colours follow the system graphic's role palette (`--hero-gl-*` in system.css, falling back to the same values), additive in dark. Loaded after `load` and idle, faded in, slow camera drift and a slight lean toward a mouse; the column under the copy is masked to 15 % (light) / 18 % (dark), so every hero text keeps AA over the brightest frames. Skipped with reduced motion, saveData, ≤ 4 GB memory, ≤ 2 cores or no WebGL (the CSS dot field stays); paused offscreen, in hidden tabs and by the system graphic's button.

## Decisions

- 2026-11-13: Direction 2 (light index) with a pinned stage and a HyperFrames product video.
- 2026-11-16: Redesign on the app's tokens and system font (the app's brand rules). Replaces the index-list layout, the magenta buttons, Hanken Grotesk and Newsreader, the blurred header and the pinned full-bleed stage. The stage scrubs without a pin.
- 2026-11-16: System graphic after the hero and a quiet hero layer in three.js (#748), both theme-aware via `data-theme`; three.js is a pinned dev dependency (MIT, notice kept in the chunk).
- 2026-11-16: System graphic shows the dispatcher's real behaviour (workers start and end per issue, slot limit with a waiting issue, restart after failing checks, a new worker after an answer) and the classifier's labels as tags on the issue; the PR state says `in-progress`, as the dispatcher keeps it until the merge.
- 2026-11-16: Brand forms written down (wordmark, mark only, plain name) after the system graphic showed the mark beside the name as plain text; guarded by site/src/brand.test.ts. The system graphic gets role hues per group (amber, blue, violet, teal), distinct icons per tile and the product owner's avatar at the idea and the app.
- 2026-11-19: System graphic shows the resolver: a stalled issue (checks still failing after the restart) goes to the resolver at once, which takes the next slot on this machine ahead of the queue and resolves it; violet `brain` tile with its own icon (magnifier with a pulse), `stalled` tag in ink, loop 40 → 52 s.
