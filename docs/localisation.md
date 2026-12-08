# Localisation

Gitoodo shows every text in one language, chosen in Settings → General →
Language. The window, the tray menu and tooltip, system notifications, user-facing
errors and chat webhook messages always follow the same language and switch
together at runtime, without a restart.

## Supported languages

| Tag       | Language             | Own name     | Direction     | Intl locale  |
| --------- | -------------------- | ------------ | ------------- | ------------ |
| `de`      | German               | Deutsch      | left to right | `de-DE`      |
| `en`      | English              | English      | left to right | `en-GB`      |
| `zh-Hans` | Chinese (Simplified) | 中文（简体） | left to right | `zh-Hans-CN` |
| `hi`      | Hindi                | हिन्दी       | left to right | `hi-IN`      |
| `es`      | Spanish              | Español      | left to right | `es-ES`      |
| `ar`      | Arabic               | العربية      | right to left | `ar`         |

German is the reference shape of the catalogue; English is the fallback.

## Choosing the language

- The setting is `System` or one of the tags above. It is stored in
  `settings.json` (`language`) and therefore part of the settings export and
  import (see `settings-backup.md`). The frontend mirrors it in `localStorage`
  because the texts are needed before `settings.json` arrives.
- `System` walks `navigator.languages` and takes the first supported language.
  Regional variants map to their language: `es-MX` → `es`, `zh-CN`, `zh-SG` and
  `zh-Hans` → `zh-Hans`, `ar-EG` → `ar`, `de-AT` → `de`, `hi-IN` → `hi`.
  Traditional Chinese (`zh-Hant`, `zh-TW`, `zh-HK`, `zh-MO`) and every other
  language fall back to English.
- The picker shows each language in its own name, regardless of the current
  language.

## How texts are organised

- `src/i18n/<namespace>.ts` holds German and English for one area of the app
  (`shell`, `questions`, `dashboard`, `detail`, `settings`, `filter`,
  `permissions`, `native`, `support`). `src/i18n/catalogue.ts` lists the namespaces.
- `src/i18n/locales/<tag>.ts` holds one further language for all namespaces. Its
  type is `Translation`, so a missing or extra key is a compile error.
- `t("namespace.key", vars)` returns a text; `{name}` marks a variable. Numbers
  passed as variables are formatted in the digits of the language.
- `tp("namespace.key", count, vars)` returns a plural text. A plural is an object
  with one entry per CLDR plural category the language uses (`zero`, `one`,
  `two`, `few`, `many`, `other`); `Intl.PluralRules` picks the entry. Arabic uses
  all six, Chinese only `other`.
- Dates, times, relative ages and numbers go through `Intl`
  (`formatDate`, `formatDateTime`, `formatAge`, `formatNumber`). Never build them
  by hand.

## Texts shown by Rust

The `native` namespace holds the texts of the tray menu and tooltip, system
notifications and chat webhook messages. The frontend resolves them in the current
language and sends them with the language's digits to the `set_ui_texts` command
at start and on every language change (`src/App.tsx`). Rust rebuilds the tray menu
right away and fills the placeholders itself. Until the first push, English
applies. User-facing errors reach the frontend as categories and are translated
there.

## Menu items macOS adds itself

In window mode the menu bar follows the app language: Rust relabels Tauri's default menus
and its own items (About, Settings…, Quit; `src-tauri/src/app_menu.rs`). Some items are
inserted by macOS itself and cannot be relabelled: Close All (File), Minimize All, Zoom All,
Move & Resize, Full Screen Tile (Window), Writing Tools, AutoFill, Start Dictation… and
Emoji & Symbols (Edit). AppKit localises them from the languages the bundle declares,
`CFBundleLocalizations` in `src-tauri/Info.plist` (merged into the direct and the store
build), so the list there must name every supported language (#1601). Empty `.lproj`
folders are not needed.

## The app language for macOS's own texts

The open and save panels (Cancel, New Folder, the sidebar and columns) and the menu items
above are drawn by macOS from the languages the process starts with: `AppleLanguages` in the
app's defaults, else the system's. The panel runs in a process of its own and takes that value
only as it was at launch. So at every start, before AppKit or the webview read a language,
`src-tauri/src/process_language.rs` writes the chosen language there, with the system region
(`de-US` for German on a US Mac, so week starts keep the region), and removes it again for
`System` (#1121). A per-app language set in System Settings → General → Language & Region is
replaced only for a chosen language; `System` removes only the value Gitoodo wrote itself
(noted in `GitoodoAppleLanguages`).

A language change takes effect for these texts at the next start of the app; the window, tray
and notifications switch at once. Because the webview then reports the chosen language in
`navigator.languages`, the window resolves `System` from the shell's `system_languages`
command (the system's list) instead.

## Right to left

Arabic sets `dir="rtl"` and `lang` on the root element. To keep the layout
correct in both directions:

- Use logical CSS properties (`margin-inline-start`, `padding-inline-end`,
  `inset-inline-start`, `text-align: start`, `border-inline-start`), never
  `left`/`right`.
- Horizontal motion multiplies by `var(--dir-sign)` (`1` or `-1`).
- Icons that point along the reading direction (`back`, `chevron`) are listed in
  `DIRECTIONAL` in `src/ui/Icon.tsx` and mirrored by `src/ui/Icon.css`.
- Repository names, issue numbers, code and URLs stay left to right inside the
  text; wrap them in `<bdi>` or set `dir="ltr"` where they stand alone.
- Placeholders need nothing extra: in a right-to-left language `t` and `tp`
  wrap every text value in FSI/PDI, together with an `@` or `#` written right
  before the placeholder (`@{login}`, `#{number}`), so "@alex", "~/gitoodo/repos"
  and "homelab/delta-web" keep their order. `tFor` (texts for the forge) stays
  plain. Paths and handles written into an Arabic text itself go between
  `⁦` and `⁩` (checked by `i18n.test.ts`).

## Question format keywords

The keywords of the question format (`Recommendation:`, `Deadline:`, `(yes/no)` and
the others in `question-format.md`) are part of the machine-readable format and stay
English in every language. Only their explanations in the UI are translated;
answers are read in every supported language.

## Language on the forge

What Gitoodo writes on the forge has its own setting (#980), Settings → Language →
"Language on the forge" (`forge_language` in `settings.json`): `app` (default),
`issue` or one of the six tags. A repository can override it in its repository
settings → Questions (`forge_language` of the repo in `orchestration.json`). It covers the intake and
approval questions and notes (`crates/core/src/orchestration/intake_texts.rs`), the
dispatcher's closing notes on an empty pull request, its issue and `gitoodo worker close`
(`crates/core/src/orchestration/close_texts.rs`, #1889), the dispatcher's and
classifier's other notes (superseded pull request, branch conflict, merged and waiting, an
issue that waits for others, split and follow-up notes on the parent, dependencies closed,
closed milestone, a stalled issue back in the queue;
`crates/core/src/orchestration/note_texts.rs`, #1890), the
answer hint of question headers, the fixed lines the app posts (finishing a task,
the AI summary label, the suggested forward note; `src/views/detail/forgeLang.ts`)
and the worker brief, which names the language for question blocks, status notes
and pull request texts. Code, commit messages and repository files follow the
repository's own rules.

- `app` follows the app language. The services have no window, so `System` uses
  the language the window last resolved (`window_language` in `settings.json`,
  written by the window, never by a settings save); before the first window, English.
- `issue` detects the language of the issue's title and body
  (`crates/core/src/forge_language.rs`). Code, links, mentions, issue references and
  identifiers are left out first. Arabic, Devanagari and Han script must make up at
  least 70 % of the letters (with a minimum length); Latin text needs at least
  eight words and enough common words of English, German or Spanish, clearly ahead
  of the other two. A short, mixed or other-language text falls back to the app
  language.
- The machine-read parts of the question format stay English in every case.

## Adding a language

1. Add the tag to `LANGS` in `src/i18n/define.ts` (the order is the order of the
   picker).
2. Add its Intl locale to `LOCALES` and its own name to `ENDONYMS` in
   `src/i18n/index.ts`. If the language is written right to left, extend
   `direction`.
3. Map regional variants in `matchLang` if the base tag alone is not enough (as
   for Chinese).
4. Create `src/i18n/locales/<tag>.ts` with `export const <name>: Translation`,
   translating every key. Give each plural the categories the language needs.
   Keep every `{placeholder}` and keep question-format keywords German.
5. Register it in `tables` in `src/i18n/index.ts` and in the language union in
   `src/core/types.ts`.
6. Add the variant to `Language` in `crates/core/src/store/settings.rs` (with a
   `serde` rename if the tag is not plain lowercase) and extend its test.
7. Add the tag to `SAME_AS_ENGLISH` in `src/i18n/i18n.test.ts` with the keys that
   are intentionally identical to English (brand names, hosts).
8. Run `npm test`: the guard checks key parity, plural categories, placeholders
   and untranslated values. Then check the layout in the real app at 400 px width
   for clipped labels.

## Translation style

Natural and concise, as a native speaker would write a UI; no word-by-word
translation. Labels must fit the 400 px window. Product name "Gitoodo" and forge
names (GitHub, GitLab, Gitea, Forgejo) are never translated.

## Glossary

One term per concept and language, so one screen never shows two names for the same
thing (#1091). Every language keeps the loanword; Hindi writes it in Devanagari,
Chinese in Latin letters with a space towards Chinese characters and without a plural.

| Concept | `de`              | `en`              | `es`               | `hi`              | `zh-Hans` |
| ------- | ----------------- | ----------------- | ------------------ | ----------------- | --------- |
| worker  | Worker            | worker            | worker             | वर्कर             | Worker    |
| repo    | Repo (Repository) | repo (repository) | repo (repositorio) | रिपो (रिपॉज़िटरी) | Repo      |
| issue   | Issue             | issue             | issue (el issue)   | इश्यू             | Issue     |

The long form in brackets is the same word written out and may stand where German says
"Repository". Not the term: es "trabajador", "incidencia"; hi Latin "worker", "repo",
"issue" and "रेपो"; zh-Hans "工作进程", "工作者", "工作器", "仓库", "议题", and "问题" for an
issue ("问题" is a question). Placeholders (`{repo}`, `#{issue}`), commands
(`gitoodo worker pr`) and the settings search synonyms (`settingsNav.syn*`) are not
prose and stay as they are. `src/i18n/terminology.test.ts` checks the catalogue against
this list.

Arabic says «طلب سحب» for a pull request (plural «طلبات سحب», dual «طلبا سحب» / «طلبَي
سحب»), the term Arabic developer tools use; compact badges keep the Latin "PR", as
English does. Not the term: «طلب دمج» (a GitLab merge request), transliterations and
Latin words in running text (#1409).
