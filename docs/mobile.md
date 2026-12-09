# Phone access

"Fragen an mich" on the phone (#1687): the desktop app serves a small web app to phones in the
same local network. A phone pairs once by scanning a QR code: the phone icon in the top bar or
"Pair a phone" in the status bar opens Settings → Notifications & feedback → Phone with the code
already shown (#1836); once a phone is paired, the status bar shows how many and both open that
page without a new pairing. After that the phone lists the questions waiting for you and answers a question card
(or comments on an item without one) through the same path as the desktop's card. It can be put
on the home screen and then opens like an app.

- **Home screen (#1855):** below the list a card offers to put the page on the home screen. Where
  the browser offers its own install prompt (`beforeinstallprompt`, Chromium in a secure context)
  it shows an "Install" button; otherwise it names the steps for the phone's system (iPhone/iPad:
  Safari's Share menu, Android: the browser menu), chosen by `installWay` in
  `src/mobile/model.ts`. Over the plain-HTTP local address Android adds a shortcut that opens in
  the browser; iPhone/iPad open it full screen from the manifest (`/manifest.webmanifest`,
  `display: standalone`). The card disappears once the page runs from the home screen. If the home-screen app
  starts with empty storage, it accepts a fresh pairing address from the same desktop. This pairs
  the web app independently of the Safari tab.

- **Where it runs:** in the desktop app (`src-tauri/src/mobile.rs`), so only while the app runs.
  The server and the desktop's half of the protocol are in the core (`crates/core/src/mobile/`),
  the cryptography, the labels and the phone's client in `crates/mobile-protocol`, which the
  native app uses as well; the phone page is `mobile.html` with `src/mobile/`, built into the app
  with the main window.
- **Off by default:** no port is open until you press "Pair a phone". The access listens while a
  pairing is open (10 minutes) or at least one phone is paired; unpairing the last phone, or a
  pairing nobody completed, closes the port again.
- **Local network only:** it listens on all IPv4 interfaces, on port 47823 when free (otherwise
  another free port, which it keeps), and drops connections from addresses outside the private
  ranges (`10/8`, `172.16/12`, `192.168/16`), link-local and loopback. Access on the go goes
  through an end-to-end encrypted relay with the same encryption (#2122, decided in #2119; the
  desktop side is described under "The desktop's connection" below); the local network stays as
  the faster way where the phone reaches the computer directly.
- **What the phone can do:** read the questions of every account and repository the desktop
  shows under "Fragen an mich", answer a card (choices, yes/no, text, "explain better", a note),
  and post a comment on an item without a card. Like the desktop's cards (#1876) it can also close
  the issue (an optional reason is posted first, after a short confirmation), put an item off until
  later (1 hour, tomorrow morning, 1 week; the desktop's "Later") and, on a task, tick its checklist
  and mark it done (optionally closing the issue) or hand it back to the orchestrator with a note.
  A closed or finished item leaves the desktop list at once and the phone list with its next check;
  the window says "Closed on <phone>", "Done on <phone>" or "Handed back … on <phone>". A refused
  close names the reason (no right to close, open prerequisites on the forge). The comment that
  finishes a task uses the desktop's words in the phone's language. Since #1895 it can also list
  the repositories with their autopilot, switch the autopilot of one on or to paused, and look at
  its running and latest sessions (see "Orchestrator" under "Protocol"). It lists the same
  repositories as the desktop's sidebar (#2286), each with its state: on, paused or never
  switched on ("Autopilot never switched on"); the switch changes a state only after the person
  taps it and confirms, nothing switches on by itself. Since #2115 a status page
  shows the computer's parts and services (running, problem, not reachable) with the desktop's
  short reason, its key figures and the running workers (see "Status page" under "Protocol"); it
  only reads, a problem says in one sentence what to do at the computer. Since #2060 "Releases"
  shows each repository's current release with its progress and its issues (state, what they
  wait for, blockers in another release), and "Overview" the desktop's overview in short:
  questions, workers, the computer's state, the releases' progress and what they finished lately
  (see "Releases and overview" under "Protocol"). Both only read. Each release's bar has a
  legend with counts on both pages, a row's marker is the legend's swatch for its state, and a
  release without issues says so instead of showing an empty bar (#2193). Both list the
  repositories the desktop's release tab lists (#2282), also those without autopilot, with the
  same card; neither page has an autopilot control, and nothing there switches one on. While the computer
  cannot be reached, these pages show the failure above their last reply of the pairing
  (`keptReply` in `src/mobile/page.tsx`). Nothing else: no
  settings, no tokens, no transcripts.
- **Help and feedback (#2116):** the settings sheet opens a help (what the phone can and cannot
  do, the terms question, task, approval, "Later" and autopilot, the gestures, pairing and
  unpairing, notifications; before pairing, the "?" in the header opens it). Its texts are in
  `src/i18n/mobileHelp.ts`, a chunk loaded when opened; labels of the app inside them are filled
  from the app's own keys, and the guide's introduction comes from `src/i18n/guide.ts`
  (`src/mobile/help.ts`). "Send feedback" writes a message or bug report (category, text, an
  optional reply address) that the desktop sends like its own feedback dialog (see "Feedback"
  under "Protocol").
- **Desktop only, on purpose:** forwarding a question to someone else (it picks people from the
  forge and lets the local AI draft the note), trusting a contribution's author (an app-wide
  security setting) and the AI answer assist.
- **Snoozed items (#2118):** the list leaves them out, and counters and the app icon's badge do
  not count them. `sync` sends them apart as `snoozed` (the list items plus `until`, unix
  seconds, with every reply), the phone shows them under "Zurückgestellt" with the time they
  rest until, and "Jetzt wieder anzeigen" sends `unsnooze` (`account`, `repo`, `number`), the
  hub's `unsnooze` the window uses. Capability `snoozed`, listed only (like `push`).
- **"Remember?" cards (#2236):** the desktop's cards of global memory proposals (one per worker
  run, [memory.md](memory.md) "In the inbox") come with every `sync` reply as `memory` (the cards
  as the desktop's `memory_inbox` lists them; left out when none waits) and show under the
  questions with Remember, Edit and Remove per entry; with several waiting, tick boxes, "Select
  all" and Remember or Remove for the ticked ones. A decision sends `remember` (`id`, `decision`
  `remember`, `remove` or `restore` (the notice's Undo after a removal), and `text` for an edited
  entry), one call per ticked entry, stopping at the first refusal; the reply is the cards
  afterwards with the refusal, if any (`decided` when it was decided elsewhere), and the window
  reads its cards again (event `memory-decided`). The cards count in the tab, the page title and
  the app icon's badge (also in a push's `waiting`), but nothing notifies for them. Capability
  `memory`, listed only.
- **Merges on hold (#3032):** the desktop's cards of merges a setting, the repository's promises or
  a forge error holds back (`merge_blocks`, [orchestrator/promises.md](orchestrator/promises.md))
  come with every `sync` reply as `merge_blocks` (the entries the waiting cards are made of;
  left out when none waits, and without what the orchestrator fixes itself) and show under the
  questions in the desktop's words. A card offers "Run the check" and "Merge anyway" (merge held
  for promises) or "Try again", and links the pull request and the forge setting; "Allow the
  merge account" stays on the desktop, which needs the person's own account. A button sends
  `merge_block` (`account`, `repo`, `pull`, `action` `rerun`, `waive` or `retry`); the reply is
  the cards afterwards. The cards count in the tab, the page title and the app icon's badge
  (also in a push's `waiting`). Capability `merge_blocks`, listed only.
- **Same list as the desktop (#1839):** the core leaves out what the desktop list leaves out
  (switched-off repos, snoozed items, items answered in the app) and gives every item its `place`
  (`ListPlace` in `crates/core/src/sync/counts.rs`): `question` for the list, `approval` for the
  approvals' bundle, `other` for repos without the autopilot, which the phone folds away and does
  not count, like the desktop's "N more". The page's title carries the same count as the tray.
- **No notifications yet:** the page is served over plain HTTP on a local address, which is no
  secure context. Phone browsers offer notifications, push, service workers and the home-screen
  badge only in a secure context: Android (Chrome and others) needs HTTPS for all of them, and
  iPhone/iPad (iOS 16.4 and later) needs HTTPS and the page added to the home screen. So the phone
  only refreshes while it is open (see "Answered once" below) and when it comes to the front.
  Notifications arrive with the encrypted relay, which serves the page over HTTPS and can send Web
  Push.

## Answered once

A question is answered once, whichever client answers it (#1873). The phone's answer is posted
by the desktop app through the same path as the window's card (`answer_card` in
`src-tauri/src/answer.rs`), so the core sees every answer:

- **Desktop at once:** every step of an answer from any client (sending, answered, failed) goes to
  every window as the `answered` event with the item, the core's mark after the step and where the
  answer came from (`AnsweredBy`: `computer`, `phone` with the phone's name, `forge`). The window's
  answer marks (`src/state/answered.tsx`, `answerMarks.ts`) follow it, so a phone's answer hides
  the question in the desktop list the moment it is sent, the window says "Answered on <phone>",
  and a failed post brings it back with "The answer from <phone> was not sent". A window that opens
  later reads the marks with `get_answer_marks`.
- **Phone within seconds:** the open page asks every 3 seconds with the `sync` call whether the
  list changed. The reply carries the list's version, a fingerprint of exactly the list the phone
  would get (`list_version` in `crates/core/src/mobile/mod.rs`), and the list itself only when the
  phone's version differs; an unchanged check is a few bytes. Every change counts without
  bookkeeping: a poll, an answer from any client, a failed post, a snooze running out, a repo
  switched off. An answer on the desktop therefore leaves the phone's list within about 3 seconds.
  An open question the desktop no longer lists says "This question is no longer open" and offers no
  sending. Checks only run while the page is in the front; no new port, service or relay.
- **No second answer:** one answer per item runs at a time (`ItemLocks` in
  `crates/core/src/answer_lock.rs`); a second one waits, then is refused while the first one's mark
  covers the question. Right before posting, the core reads the issue's comments once and refuses
  when the account already answered this block in the marker format (another computer, the
  browser). The refused client is told `already_answered` and where: the window says "Already
  answered on <phone>" (or "in Gitoodo on this computer", or "the answer is already in the issue"),
  the phone "Already answered on <computer>" and so on, and its card goes away. A post that fails
  takes the mark back on every client, so the question can be answered again.

## Protocol

A browser on a local address gets no trusted HTTPS, so every request is encrypted end to end
instead. Base64url without padding throughout; labels are ASCII.

**Pairing offer (QR code).** `http://<ip>:<port>/#pair=<base64url(json)>` with
`{"v":3,"m":1,"k":<desktop public key>,"t":<token>,"x":<expiry, unix seconds>}` (`v` the desktop's
protocol version, `m` the oldest phone version it serves; see "Compatibility"). `k` is a fresh X25519
key for this one pairing, `t` 16 random bytes. The part after `#` never reaches a server; the
page removes it from the address and the history at once.

**Pairing request.** The phone makes its own X25519 key `p` and computes

- `proof = HMAC-SHA256(t, "gitoodo-mobile-v1 pair proof" || p)`
- `key = HKDF-SHA256(ikm = X25519(phone, k), salt = t, info = "gitoodo-mobile-v1 device key" || p || k)`, 32 bytes

and sends `POST /api/pair` `{"v":<agreed version>,"m":<its oldest>,"p":…,"h":proof,"c":seal(key, "gitoodo-mobile-v1 pair", {"name","ts"})}`.
The desktop checks the proof first (a request without the token leaves the pairing open), then
derives the same key (the pairing's private key is used up by this), opens the hello, checks its
time, stores the device and answers `{"c":seal(key, "gitoodo-mobile-v1 paired", {"device","host"})}`.

**Calls.** `POST /api/call` `{"v":<agreed version>,"m":<its oldest>,"d":<device id>,"c":seal(key, "gitoodo-mobile-v1 call <id>", call)}`
with `call = {"id":<16 random bytes>,"ts":<unix ms>,"op":…,"args":…}`; ops are `sync`
(`since`: the list version the phone shows, or `null`; replies `{"version","items","protocol","caps"}`,
`items` left out when the version is `since`, `protocol` the desktop's `{"version","min"}` and
`caps` its capabilities, see "Compatibility"), `questions` (the plain list without a
version), `answer` (`account`, `repo`, `number`, `kind`, `block`, `answers`, `note`), `comment`
(`account`, `repo`, `number`, `kind`, `body`), and since #1876 `close` (the item and `reason`),
`finish` (the item, `finish`: `{"done":{"close":…}}` or `"hand_back"`, `lead`, `note`, `label`),
`tick` (the item, `index`, `text`, `checked`; replies the new checklist) and `snooze` (`account`,
`repo`, `number`, `until` in unix seconds). Each one runs through the same path as the desktop's
command (`close_card`, `finish_card`, `tick_card` in `src-tauri/src/answer.rs`, the hub's snooze),
under the same per-item lock as answers. The reply is
`{"c":seal(key, "gitoodo-mobile-v1 reply <id>", {"re":<call id>,"ok",…})}`; the phone accepts
only a reply that names its call. A refused call carries `"ok":false` and the category in `error`;
`already_answered` adds `"data":{"by":{"via":"computer"|"phone"|"forge","name":…}}` (`name` only
for a phone). An op the desktop does not know is refused for that call alone with `unsupported`.

**Orchestrator (#1895).** Three ops let a paired phone see the orchestrator and steer it per
repository, built from the same sources as the window's sidebar and worker list
(`crates/core/src/mobile/orchestrator.rs`, the app side in `src-tauri/src/mobile.rs`):

- `repos` (no args) replies `{"orchestrator","dispatcher","repos":[…]}`: `orchestrator` is `false`
  in direct mode (then `repos` is empty), `dispatcher` whether the dispatcher answered. Each repo
  is `{"account","repo","state","autopilot","running","waiting","stalled","poll_failed"}` with
  `state` `active`, `paused` or `observed` (the stored state of `orchestration.json` first, as the
  window's switch, then the read model's). The list is the sidebar's (#2286): the stored states,
  the read model's repositories and the account's last listing of the sync with its dashboard rows
  (`SyncHub::sidebar_names`, also the listing of a poll still running), ordered by account and
  name. A repository only the listing knows was never switched on: `observed`, with no running,
  waiting or stalled issues and no sessions, until its autopilot is switched on. A repo switched
  off in the settings or of an account that is not connected is not listed.
- `sessions` (`account`, `repo`) replies `{"account","repo","state","running":[…],"recent":[…]}`.
  A session is `{"number","title","state","since","secs","host","hint"}`: `state` is `working`,
  `needs_you`, `at_prompt`, `held`, `limited` or `disk_paused` for a running worker and
  `in_review`, `needs_human` or `stalled` for the latest ones (at most 10); `since` and `secs` are
  unix seconds and the running time, `hint` a code (`{"kind":"stall","cause","runs"}`,
  `{"kind":"pull","number"}`, `{"kind":"limit","until"}`). No transcript, no comment text, no
  token.
- `autopilot` (`account`, `repo`, `on`) takes the window's step: `active` → `paused`
  (`on: false`), `paused` → `active`, `observed` → `active` with backlog `ask` as the switch adopts
  a repo, anything else unchanged. It writes through the same store paths as `set_repo_state` and
  `adopt_repo` (`src-tauri/src/labels.rs`), sets an activated repo up on the forge in the
  background like the window (`prepare_repo`), and replies `{"state","autopilot"}`. The window gets
  the `repo-steered` event with the phone's name, reads the states again and says "Autopilot paused
  for <repo> on <phone>" (or "switched on").

**Feedback (#2116).** `feedback` (`id`, `category` `problem`/`idea`/`other` or `null`, `text`,
`email` or `null`, `app_version` (the app's, `null` in a browser), `system` `ios`/`android`/`other`,
`client` `app`/`browser`) hands a message to the desktop's feedback outbox
(`crates/core/src/feedback.rs`): the same relay, cooldown, retries and `id` deduplication as the
desktop's dialog, replying `{"kind":"accepted","reference"}`, `queued`, `rejected` or `cooldown`
(`wait_secs`). The desktop writes the technical lines itself from allow-listed values (where it
was sent from, the phone's app version and system, the desktop's version;
`crates/core/src/mobile/feedback.rs`); unknown arguments are dropped, so no key, device id,
desktop name, question or token reaches the message. A build without a feedback relay answers
`unsupported`.

Refusals of these ops: `unknown_repo` (an account that is not connected or a repository the desktop
does not list), `no_right` (a repository switched off in the settings, which the phone may neither
see nor change), `direct_mode` (no orchestrator); a failed write carries the desktop command's
category (`store`). `sync` adds `"orchestrator":<version>` in orchestrator mode, a fingerprint of
what `repos` and every repo's `sessions` show without the running times
(`orchestrator_version`): when it changes the phone asks those again. The model is read without
starting the classifier and without waiting more than 2 seconds, so a busy classifier never delays
the questions.

**Status page (#2115).** `status` (`lang`, the phone's language) replies
`{"desktop","orchestrator","dispatcher","workers":[…]}`. `desktop` is the window's status page in
short, `null` until the window published one: `{"read_at","summary","count","text","rows":[…],
"figures":[…]}` with `summary` `ok`, `halted`, `needs` or `stopped`, `text` its sentence, a row
`{"id","state","restarting","name","state_text","reason","todo"}` (`state` the desktop's
`running`, `needs_you`, `idle`, `stopped`, `off` or `error`; `reason` and `todo` only when there is
something to say) and a figure `{"id","label","value","hint"}`. The health model lives in the
window, so the window words the page in all six languages and hands it to the app
(`set_mobile_status`, `src/views/status/phoneStatus.ts`) while a phone is paired, every minute and
whenever it changed; the app keeps it in memory (`DesktopStatus` in
`crates/core/src/mobile/status.rs`, bounded) and picks the phone's language (falling back to
English). A `status` call asks the window to read again (`mobile-status-wanted`), so the next pull
shows the fresh page. `workers` are the running workers of the orchestrator, oldest first, each a
session of `sessions` with its `account` and `repo` (empty in direct mode). `sync` adds
`"status":<version>`, a fingerprint of the page without its read time and of the workers
(`status_version`): when it changes the phone asks `status` again.

**Releases and overview (#2060).** Both read only what the desktop already holds; the phone asks
the forge nothing. `releases` replies `{"orchestrator","classifier","repos":[…]}`, one entry per
repository of the desktop's release tab (`crates/core/src/mobile/releases.rs`, from
`orchestration::release::report`): every repository with release planning on, its autopilot on,
paused or never switched on, including those the classifier reads for the release view only
(`ReadModel::release_only`, see "Which repositories" in `docs/orchestrator/release.md`), which
bring their own open issues for the `waiting` state (#2282). A repository of an account that is
not connected, one switched off in the settings or stored as off (the stored state wins over the
read model's) is left out. Entries are ordered by account and name, each entry is
`{"account","repo","title"?,"due"?,"progress","items":[…],"more"?}`. `title` is the version
(missing while the release is the `release:next` issues alone), `due` a `YYYY-MM-DD`, `progress`
`{"done","open","working","waiting","total"}` over the members (`waiting`: the issue waits for a
human, a clarification or an approval; `working`: the desktop's release view has it in
progress). An item is `{"number","title","state","outside"?,"waits_for":[…],"elsewhere":[…],"via"?,
"repo"?}` with `state` `waiting`, `working`, `open`, `merged` or `closed`, `waits_for` the open
issues it waits for and `elsewhere` those of them in a later release (`{"number","release"}`) or
in none (`{"number"}`); `outside` marks a dependency the release only shows, with the member it
belongs to (`via`) and its repository when that differs. Items are ordered members first, then
by state and number, at most 150 per release (`more` counts the rest); no links leave the
desktop. A release that holds no issue yet comes after the others. `overview` (`lang`) replies
`{"orchestrator","dispatcher","desktop","workers","releases","done"}`: `desktop` the status page's `{"summary","count","text"}` (`null` until published),
`workers` as in `status`, `releases` each repository's `{"account","repo","title"?,"progress"}`,
and `done` the finished members of the current releases, highest number first, at most six
(`{"account","repo","number","title","state"}`). The read model keeps no closing times, so "done
lately" means "finished in the current releases", which the page says. The phone counts the
questions itself from its list. `sync` adds `"releases"` and `"overview"`, fingerprints of the two
replies (the overview's without read times); when one changes the phone reads that page again.

**Versions.** The protocol version is `3` since #1895 (the orchestrator ops), `2` since #1876 (the
item actions); #1873's `sync` op was added within `1`. The version sits in the QR code and in every
request. The keys, the labels and the pairing stay valid across versions, so a paired phone does
not pair again. Which versions meet is "Compatibility" below.

**Sealing.** ChaCha20-Poly1305 with a random 12-byte nonce: `seal = base64url(nonce || ciphertext || tag)`,
the label as associated data. Both sides check the same test vector
(`crates/mobile-protocol/src/crypto/tests.rs`, `src/mobile/crypto.test.ts`), and a sealed reply both
the page and the native app's client open (`crates/mobile-protocol/src/phone/tests.rs`).

**Backends (#2211).** `crates/mobile-protocol/src/crypto.rs` keeps the wire format, the labels,
the lengths and the errors; the primitives (system random, X25519, HKDF-SHA256, HMAC-SHA256,
SHA-256, ChaCha20-Poly1305) come from a `crypto::Backend`. The desktop, the relay and Android use
Rust's (`ring`, the protocol crate's feature of that name); the iOS app installs CryptoKit's at
start (`crates/mobile-cryptokit`, the C functions of `src-mobile/ios/Sources/GitoodoCrypto`) and
builds without `ring`, which `scripts/ci-gates.sh` checks. Every backend gives the same bytes and
the same failures for `crates/mobile-protocol/vectors/crypto.json`: the X25519 keys of RFC 7748
and public keys it refuses (all zeros, a wrong length), a pairing's proof and device key, sealed
messages in both directions (hello, welcome, call, reply, push) and tampered ones (another label,
a flipped tag, ciphertext or nonce byte, another key: rejected; too short, not base64url:
malformed).

**Refusals** carry a category only, never forge text: `401 unpaired` (unknown device or a
message that does not open), `401 clock` (more than 2 minutes off), `401 replay` (a call id seen
within the window), `410 pairing` (no open pairing), `409 full` (10 phones), `400 malformed`,
`400 outdated` (a phone below the desktop's oldest version: update the app, or reload the page)
and `400 desktop_outdated` (a phone that speaks only versions newer than the desktop's: update
Gitoodo on the computer). Both version refusals add `"protocol":{"version","min"}`, the desktop's
range.

## Compatibility

A phone from the App Store or Google Play cannot reload like the page, and the stores take days to
review a release, so for a while after every release the phone and the desktop are different
builds. The rules live in `crates/mobile-protocol/src/compat.rs` (both Rust ends) and
`src/mobile/protocol.ts` (the page).

- **A window, not one version.** Each end has `VERSION` (the newest it speaks) and `MIN_PEER` (the
  oldest of the other end it still talks to), today `3` and `1`. Both send them: `v` and `m` in the
  QR code and in every request. They talk in the lower `v` when that lies in the other end's
  window, or in the desktop's `VERSION` for a newer phone whose `m` reaches down to it
  (`negotiate`). The desktop answers every phone in `MIN_PEER..=VERSION` in that version's own
  shape (`shape_reply` in `crates/core/src/mobile/mod.rs`; `orchestrator` in `sync` only from
  `3`). A phone below the window gets `outdated`, a phone above it `desktop_outdated`.
- **Capabilities.** `sync` lists what the desktop offers beyond `sync`, `questions`, `answer` and
  `comment`: `item_actions` (`close`, `finish`, `tick`, `snooze`) and `orchestrator` (`repos`,
  `sessions`, `autopilot`), `snoozed` (`unsnooze`, #2118), `push` (the `push` op, #1897) and
  `status` (the `status` op, #2115), `releases` (`releases` and `overview`, #2060) and `history`
  (the `item` op, #2114), `feedback` (the `feedback` op, #2116) and `memory` (`remember` and the `memory` cards in `sync`,
  #2236, listed only) and `merge_blocks` (`merge_block` and the `merge_blocks` cards in `sync`, #3032, listed only). The phone shows only what is listed; for a desktop before the window, which lists nothing, the version implies them
  (`implied`), and the native app's client fills them in. `push` came with the window, so a
  desktop that lists nothing never has it (`Capability::LISTED_ONLY`): the app hands its push
  address only to a desktop that lists `push`. `status` came after the window too: the phone shows
  its status page only to a desktop that lists it, and so does `releases` for its two pages and
  `history` for the detail page's whole history. `feedback` (the `feedback` op, #2116) is listed
  only by a build with a feedback relay and is never implied either; without it the phone hides
  "Send feedback". An op the desktop does not know fails alone with `unsupported`, never the
  session.
- **Tolerant reading.** Both ends ignore fields they do not know (no `deny_unknown_fields`), and an
  unknown enum value falls back instead of failing: an unknown capability is left out, an item of
  an unknown place is shown among the other repos.
- **On the phone.** A phone inside the window works normally; when `sync` names a newer desktop
  version, the list shows a dismissible banner "A newer version of the app is available" ("… of
  this page", with "Reload", in the browser). `outdated` in the app replaces the list with a
  screen that says the computer no longer supports this version and to update the app from its
  store; `desktop_outdated` with one that says to update Gitoodo on the computer, and "Try again".
  The page in a browser offers "Reload" for `outdated`, which loads the desktop's own page.
- **Desktops before the window** answer another version with a bare `outdated` (no `protocol`).
  The native app then tries one version lower, down to its `MIN_PEER`, and says
  `desktop_outdated` once none is left (`step_down` in `crates/mobile-protocol/src/phone.rs`).
  Store builds from before the window read only a QR code of their own version, so they cannot
  pair with a newer desktop; once paired they keep working with it, because it serves their
  version.

**Planned relay capability (#2124).** Keep the mobile window at 1–3. The optional QR fields and
new `relay` op are additive. Advertise `relay` explicitly in `sync.caps` only when enabled;
never infer it from the version. Older phones ignore the fields and continue over LAN. A phone
that sees no capability or receives `unsupported` keeps its existing local pairing. The relay
transport has its own version (1), independent of the negotiated mobile version.

**Changing the protocol.** An additive change (a new field in a reply, a new optional argument, a
new value of an enum the phone reads tolerantly) keeps `VERSION`. A new op is a new capability:
add it to `Capability` and to `OPS`, list it in `sync`, and gate the phone's UI on it. Removing or
retyping a field, a new required argument or a new envelope raises `VERSION` in `compat.rs` and
`src/mobile/protocol.ts` together; the desktop keeps serving the old shape (`shape_reply`) and
`MIN_PEER` stays, so the window covers at least the two versions before the current one, and
always every version a store build still in review or in use speaks.

**Retiring a version.** Raise `MIN_PEER` only once the store builds that speak the version are
replaced (the App Store and Google Play report the share per build) and at least two releases
after the version was superseded. Remove its `shape_reply` branch and its fixture in the same
change; such a phone then sees the screen that asks it to update.

**The test that guards it.** `crates/mobile-protocol/compat/v<N>.json` records every call and
reply of each served version, written when the version was current. The core's
`crates/core/src/mobile/compat_tests.rs` opens every recorded call in its version and checks that
the replies the desktop builds today still carry every recorded field with the same type;
`crates/mobile-protocol/src/compat/tests.rs` and `src/mobile/compat.test.ts` read the recorded
replies as the current phone would and check that both sides name the same window. A fixture
must exist for exactly `MIN_PEER..=VERSION`: raising `VERSION` records a new one, retiring
removes one.

## Remote access relay

Comparable remote-access designs use a rendezvous service to reach a machine behind a firewall,
prefer a direct connection when available and authenticate peers independently of the forwarding
service. Here the QR exchange on the LAN establishes trust. The desktop opens the outbound
connection, and both paths use the same paired-device key and mobile call handler.

**Enrollment and lifetime.** When remote access is enabled, the desktop generates a random
32-byte registration secret in its secure store. Its computer identifier (CID) is the base64url
SHA-256 digest of that secret. The relay verifies the digest on every registration. Learning a
CID from a QR or request gives no right to register a socket. The optional QR fields
`relay_origin` (HTTPS origin) and `cid` are hints. After local pairing, the phone confirms both
in the sealed response to the no-argument `relay` op. An already paired phone requests the same
op over LAN without scanning again. Never send pairing tokens or follow credentialed redirects
to obtain remote access.

The op returns `{relay_origin,cid,salt,expires}` for the calling device, with a fresh 16-byte
salt per grant and expiry in Unix seconds (30 days). Until renewal it returns the current grant.
Both endpoints derive a 32-byte bearer with HMAC-SHA256 keyed by the device key over the ASCII
label `gitoodo-mobile-v1 relay grant`, the decoded 32-byte CID and the raw salt, in that order.
The desktop registers only SHA-256(bearer), the device id and expiry on its authenticated socket.
The relay hashes the presented bearer and compares in constant time. Even the bearer gives no
means to derive the device key or seal a call. Renew in the last seven days through the sealed
op on either path, replacing the verifier atomically; recover a missed renewal on LAN.

**One call over the relay.**

1. The desktop connects to `wss://<origin-host>/v1/desktop` with the registration secret in
   the Authorization bearer header. The relay derives the CID from this secret instead of
   accepting a client-supplied CID. The first WebSocket text message is a complete snapshot
   `{"grants":[{"device":"…","verifier":"…","expires":123}]}`. Publish updates on the same
   socket in the same format, using `{"grants":[]}` to revoke all grants. The relay sends
   `{"ready":true}` after applying each snapshot and cancels pending calls whose grants it
   withdrew or replaced. One ready socket owns the CID. Replacement closes the old socket and
   cancels its outstanding requests. Disconnect discards the snapshot; reconnect uses the
   desktop's current pairings.
2. When LAN is unreachable, the phone posts the existing mobile call envelope (`v,m,d,c`) to
   `https://<origin-host>/v1/call/<cid>` with its bearer in the Authorization header. TLS
   certificate and hostname checks apply to both legs. The relay checks device, verifier and
   expiry before forwarding. Missing, expired and unknown credentials get the same refusal.
3. The socket carries JSON frames `{request,call:{v,m,d,c}}` and `{request,reply:{c}}`.
   The relay assigns a unique outstanding request id per socket and completes only its matching
   HTTPS request. The only application payload is the unchanged ciphertext from
   `crates/mobile-protocol`. The desktop applies its normal call checks; the phone opens the
   reply and verifies the inner call id. Transport failures carry only a status category and
   never confirm an action. After an ambiguous timeout refresh state before repeating a write.
4. Bound both directions to 1 MiB per frame, 16 outstanding calls per CID and 30 seconds per
   call. Limit arrivals to 300 calls/minute per CID and 600/minute per source IP, counting
   refusals before allocating pending calls. Apply the IP limit to registrations too. Trust
   forwarded addresses only from a configured proxy. Return 429 at capacity and discard late
   replies. An offline desktop has no queue.

### The desktop's connection

`crates/core/src/mobile/link.rs` keeps the desktop's socket (#2127); the app starts it once
(`src-tauri/src/mobile.rs`) and it idles while there is nothing to register.

- **When it connects.** Settings → Phone → "On the go" holds a switch, "Reachable on the go
  too", on by default, and the relay's address (empty = `https://relay.gitoodo.com`,
  `DEFAULT_REMOTE_RELAY`; any other `https://` origin, `http://` only for `127.0.0.1`, `::1` or
  `localhost`, for trials). The desktop registers (`relay_origin` and `cid` in `mobile.json`)
  exactly while the switch is on and a phone is paired or a pairing is open
  (`MobileHub::apply_remote`). Switched off, the phone access is local network only, as before
  #2122, and the `relay` op answers `unsupported`.
- **Acting at once.** Every write of `mobile.json` wakes the link (`MobileHub::subscribe`): a new
  verifier set (a pairing, a grant, a renewal, an unpairing) is published on the open socket, and
  the relay must confirm it within 10 seconds or the socket ends, so a withdrawal never stays
  unconfirmed. Another relay, the switch turned off or the last phone gone close the socket.
- **Same path as the Wi-Fi.** A forwarded call goes through `server::answer_call`, the function
  behind `POST /api/call`: device, key, time window, durable replay admission, the same backend
  and so the same "answered once" (#1873). Calls run beside the socket, at most 16 at a time. A
  call the desktop cannot open (unknown device, clock, replay) gets no reply; the relay answers
  the phone with its timeout.
- **Reconnecting.** A failed attempt or a lost socket (closed, no ping from the relay for 60
  seconds) waits 1, 2, 4 … seconds up to 5 minutes, each wait randomly between half and all of
  it, and starts over at 1 second after a socket that held 30 seconds. `mobile_relay_lost` is
  logged at info once per outage; the further failed attempts of it are debug with `attempt`. A changed registration
  ends the wait at once.
- **TLS** uses the system's trust store (as the forge requests do). The log names only
  categories (`mobile_relay_connected`, `mobile_relay_lost` with `connect`, `tls`, `refused`,
  `silent`, `unconfirmed` …), never the address, the computer id or a credential.
- **Changing the relay or turning off and on.** On again at the same relay keeps the computer
  id and every phone's grant. Another relay is another registration: the phones fetch a new
  grant with the `relay` op the next time they reach the desktop on the Wi-Fi.
- **Tests.** `crates/core/src/mobile/link/tests.rs` starts the relay service
  (`gitoodo-mobile-relay`) on a local port and calls it as the phone does: calls and "answered
  once" through the relay, the switch off and on, unpairing, a grant published on the open
  socket, reconnecting once the relay comes up, no reply for a call that cannot be opened.

### Choosing the path

The native app (`crates/mobile-protocol/src/route.rs`, followed by `client.rs`) and the phone
page (`src/mobile/route.ts`, followed by `webClient.ts`) make the same decisions (#2128):

- **Getting the grant.** After every successful `sync` the phone compares `caps` with the grant it
  keeps (`after_sync`/`afterSync`): `relay` offered and no grant, or one that runs out within
  seven days, fetches one with the `relay` op; `relay` no longer offered forgets it. A failed
  fetch keeps what there is and tries again after the next sync. The grant is kept with the
  pairing (the app's secure store, the page's local storage) and only a usable one is taken: not
  expired, a non-empty CID and an `https://` origin (`http://` only for `localhost`,
  `127.0.0.1` or `[::1]`). Existing pairings need no new scan: they fetch the grant on the Wi-Fi.
- **Order.** Without a usable grant only the local address, as before #2122. With one, the local
  address first, then the relay; right after the relay carried a call and the local address
  failed less than 60 seconds ago, the relay first.
- **Never twice.** The next way is tried only while the call cannot have reached the desktop. The
  local address gets 2 seconds to connect (the app's connect timeout; the page probes
  `GET /api/call`, which the desktop answers with 405, before posting). A relay refusal (403,
  429, 503 …) means not sent; a relay timeout (504) or a lost answer on either way gives
  `network` at once, and the person refreshes before repeating a write. A browser cannot tell a
  refused connection from a lost answer, so a relay call that fails without an answer gives the
  local address the first try on the next call.
- **Switching networks.** Leaving the Wi-Fi while the app is open makes the next call fall back on
  the relay without an error; back on the Wi-Fi the local address is first again after 60
  seconds at the latest.
- **Shown quietly.** The header adds "via the relay" after the desktop's name while the last call
  went that way (the app's `route` command, the page's session).
- **CORS.** The page runs on the desktop's local origin, so `/v1/call/<cid>` answers the preflight
  and allows any origin with the `Authorization` and `Content-Type` headers. No cookies are
  involved; the bearer is the only credential. The page's content security policy adds the active
  relay origin to `connect-src` (`server::csp`); a page opened before remote access was switched
  on reaches the relay after its next load.
- **Tests.** `crates/mobile-protocol/src/route/tests.rs` and `client/tests.rs` (fallback, no
  second send after a timeout, back to local) and `src/mobile/route.test.ts` (the same for the
  page, the bearer test vector shared with `relay.rs`).

### Hosting the relay

Build the standalone binary with `cargo build --locked --release -p gitoodo-mobile-relay`.
The service needs no accounts, database, or credential files. It derives a desktop's CID from
its bearer on the WebSocket handshake and holds device verifiers in memory only while that
socket is active. Sealed calls and replies are held only for forwarding. The binary logs
lifecycle events and fixed error categories.

Put a TLS reverse proxy in front of the relay and give the clients the proxy's HTTPS origin.
Keep the relay backend private, preferably on loopback. The proxy should forward
`GET /v1/desktop` with HTTP/1.1 WebSocket upgrade and `POST /v1/call/<cid>` with the
Authorization header intact on both routes. Use an idle timeout beyond the 20-second
WebSocket ping interval and a request timeout longer than the 30-second relay call deadline.
Disable caching and request and response body buffering on these routes. Disable proxy access
logs and any error logging that includes URLs, addresses, headers or bodies. Apply connection
and header limits at the proxy.

- `GITOODO_MOBILE_RELAY_LISTEN` sets the backend socket address (default `127.0.0.1:8091`).
- `GITOODO_MOBILE_RELAY_PROXY` optionally sets the trusted proxy's source IP as seen by the
  relay. Configure that proxy to overwrite `X-Forwarded-For` with the client's address, or
  append that address as the rightmost entry. With no trusted proxy configured, the relay
  uses the TCP peer address.

**Threat model.**

- A network observer can interrupt connections. TLS protects credentials in transit, and the
  paired key authenticates content through either transport.
- A compromised relay can drop, delay or misroute traffic. Only an authenticated mobile call
  for a currently paired device reaches an operation. This guarantee assumes trusted endpoint
  code: the installed app bundles its client. A web client needs an independently trusted
  delivery origin; a compromised service serving its JavaScript could read its stored key.
- A stolen unlocked phone can act with its pairing's rights. Desktop unpair deletes the key,
  rejects further calls on both paths and withdraws the verifier. Disconnect if withdrawal
  cannot be confirmed. Local forgetting on the phone alone cannot revoke a copied key.
- A recorded call has a random id and a two-minute timestamp window. Both paths must share
  atomic replay admission before dispatch. For remote access, retain accepted ids durably until
  each call's timestamp plus two minutes, including across restart; the current in-memory cache
  alone cannot provide that guarantee. Reject on storage failure.
- Timing and volume can reveal when someone is active. Minimize retention and use aggregate
  counters. This design offers no anonymity or traffic padding.

**What the relay sees.** Both network addresses, CID, device id, connection times, sizes,
transport outcomes, registration and routing credentials, and opaque sealed bytes. It can link
calls to the same desktop. Keep credentials, bodies, identifiers and addresses out of access
logs (including the proxy). Only the endpoints see operations, repository names, questions and
answers. Forge credentials stay on the desktop.

## Push

Push notifications to the phone's app (#1897): when the desktop shows a system notification for a
new question or approval, it also tells every paired phone whose app registered for pushes. A
push to an iPhone goes through Apple's push service (APNs), to an Android phone through Firebase
Cloud Messaging (FCM). Both need keys of the publisher's accounts, which must not ship inside an
app anyone can unpack. A small push relay holds them instead (`crates/push-relay`, the program
`gitoodo-push-relay`); the desktop and the phone app speak only to the relay.

**Data flow.**

1. The phone's app gets its push token from the system and registers it at the relay:
   `POST /v1/register` `{"v":1,"platform":"apns"|"fcm","env":"production"|"sandbox","token":…}`.
   The relay answers `{"v":1,"grant":…}`: base64url of `HMAC-SHA256(secret, "gitoodo-push-relay
grant v1\n<platform>\n<env>\n<token>")`. It stores nothing.
2. The app hands `{"platform","env","token","grant"}` to the desktop: as `push` in the hello of
   the pairing request, or later (a renewed token, another relay) with the call op `push`
   (`args` the same object, `null` stops pushes to this phone; replies `{"relay":<address>}`, so an
   app registered at another relay registers again). The pairing offer names the relay in `r`.
   The desktop keeps the push address only in `mobile.json`.
3. On a new question or approval the desktop sends `POST /v1/push`
   `{"v":1,"platform","env","token","grant","kind":"question"|"approval","c":…}` per phone.
   `c` is `seal(device key, "gitoodo-mobile-v1 push <device id>", content)` with
   `content = {"v":1,"kind","account","repo","number","title","count","waiting","ts"}` (title at
   most 120 characters; a summary of several new questions has `count` and no item; `waiting` is
   every question and approval the phone's list counts, the app icon's badge while the app is
   closed). With "Show the
   question in the notification" off, `c` is left out and the push only says "new question" or
   "new approval".
4. The relay checks the grant and its limits and passes the push on. APNs gets an alert the app
   localizes (`loc-key` `GITOODO_PUSH_QUESTION`/`GITOODO_PUSH_APPROVAL`, `title-loc-key`
   `GITOODO_PUSH_TITLE`) and `{"gitoodo":{"v":1,"k":kind,"c":…}}`, with `mutable-content` when `c`
   is there, so the app's notification extension opens it. FCM gets a data message
   `{"gitoodo":"1","k":kind,"c":…}` with high priority; the app opens it and shows the notification.
   A push not delivered within a day expires.

**What the relay sees:** the push token, the grant, the platform, the kind, whether content is
there, and the ciphertext. Never a repository, a question, an account, a name or a key of the
pairing: the device key never leaves the desktop's keychain and the phone. Apple and Google see
the same, plus what they always see of a push (the app and the device). The relay keeps no file
and logs one JSON line per request with event, platform, kind and outcome, never a token, a grant
or content.

**Abuse protection.** The relay sends only to a token with its grant, so whoever pushes must hold
what the phone's app handed to its paired desktop. Limits per window of ten minutes: 30 pushes
per phone (grant), 600 pushes and 30 registrations per sender address. Bodies are capped at
16 KB, ciphertext at 3 KB, tokens have to look like tokens of their platform.

**Answers to the desktop.** `202` sent; `403 grant` (a grant of another relay or of an old
secret) and `410 gone` (the push service no longer knows the token) make the desktop forget that
phone's push address until the app sends a new one; `429 rate`, `502 upstream`,
`503 unavailable` (the relay has no key for that platform) and `400 malformed` leave it. The
desktop logs `mobile_push` with device id, kind and outcome category.

**Settings.** Settings → Notifications & feedback → Phone shows per phone with the app a switch
for push notifications and one for showing the question in them; both are on after pairing. The
relay's address is a setting there too: empty means the Gitoodo relay
(`https://push.gitoodo.com`, `DEFAULT_RELAY` in `crates/core/src/mobile/push.rs`), any other
`https://` address a relay of your own (`http://` only for `127.0.0.1`/`localhost`, for trials).

**Running a relay.** The relay is one program without state. It listens on plain HTTP; put a
reverse proxy with TLS in front of it and set `GITOODO_RELAY_TRUST_PROXY=1`, so the limits count
the real sender. Configuration comes from the environment, keys from files (see
`crates/push-relay/src/config.rs`):

| Variable                                                                         | Meaning                                                                                         |
| -------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `GITOODO_RELAY_LISTEN`                                                           | listen address, default `127.0.0.1:8787`                                                        |
| `GITOODO_RELAY_SECRET_FILE`                                                      | at least 32 bytes of random secret for the grants; changing it makes every phone register again |
| `GITOODO_RELAY_TRUST_PROXY`                                                      | `1` behind a reverse proxy                                                                      |
| `GITOODO_RELAY_APNS_KEY_FILE`, `…_APNS_KEY_ID`, `…_APNS_TEAM_ID`, `…_APNS_TOPIC` | the APNs auth key (`.p8`), its key id, the developer team id and the app's bundle id            |
| `GITOODO_RELAY_FCM_ACCOUNT_FILE`                                                 | the Firebase service account JSON file (role "Firebase Cloud Messaging API Admin")              |
| `GITOODO_RELAY_APNS_URL`, `…_APNS_SANDBOX_URL`, `…_FCM_URL`                      | other push service addresses, for local trials                                                  |

At least one of APNs and FCM is needed; `GET /health` answers which are configured. Build it with
`cargo build --release -p gitoodo-push-relay`. A relay of your own only reaches an app built
with your own keys (the bundle id and Firebase project the keys belong to).

**Gitoodo service rollout (decision for #1897).** The GbR's service will use
`https://push.gitoodo.com` on its own small server or container, with DNS and a TLS reverse proxy.
This is the intended default address, not a promise that the service is already operating.
The server and desktop code can be merged before the phone apps: provisioning the APNs key,
Firebase project and service account, installing their keys on the server, and enabling real
delivery are deferred until the phone apps are ready. At that stage the setup is to be performed
through browser automation, with the account owner signing in interactively when needed.
Provider keys stay on the server. Until rollout, integration tests use a local relay with mocked
push services; users can configure their own compatible relay as described above.

**Tests.** `crates/push-relay/src/tests.rs` checks grants, limits and the requests to mocked APNs
and FCM; `crates/push-relay/tests/e2e.rs` runs a relay on a local port, lets the desktop's code
(`gitoodo_core::mobile::push::deliver`) send through it and opens the content the mocked APNs got
with the device key. The FCM tests sign with a throwaway RSA key they make at
run time, so no private key sits in the tree.

## Keys and files

- The device key lives in the system keychain under `mobile-device-<id>` (`gitoodo.testaccess`
  in the test build, `src-tauri/src/keychain.rs`), cached in memory while the app runs.
- `mobile.json` in the config folder holds the port and per phone its id, name, pairing time and
  last activity, since #1897 also the phone app's push address (token and grant), the two push
  switches and the relay address. Never exported with the settings backup; the push address goes
  only to the relay.
- On the phone, the device id, key and the desktop's name stay in the browser's storage for that
  address. A new address (another IP from the router) means pairing again; "Unpair on this phone"
  forgets them there, "Unpair" in the settings removes the key on the desktop.
- The native app keeps them, with the desktop's address, as one entry in the system's secure
  store instead (`src-mobile/src/secure.rs`): the iOS keychain (this app's access group, not
  synced) or the Android Keystore (a Keystore key encrypts the entry in the app's private
  preferences). The page in the app never sees the key.

## Security notes

- Without the QR code nobody can pair, read or answer; a recorded request cannot be replayed, and
  a passive listener in the network sees only ciphertext.
- The page itself loads over plain HTTP. Someone who can change traffic in your network at the
  moment the phone loads the page could serve it altered and read what it stores. The phone page
  is therefore meant for your own Wi-Fi; unpair phones you no longer use. The relay over HTTPS
  removes this for the page.
- The native app has no such gap: its page is part of the installed app, never loaded from the
  network, and the key stays in Rust and the system's secure store. Only the sealed requests go
  over plain HTTP, the same ciphertext as from the page. It accepts only a pairing code that names
  an address of the local network or the phone itself.
- Answers sent from the phone are the same comments the desktop writes, under your account.
- Logs name the device id, the operation and the outcome category (`mobile_paired`,
  `mobile_call`, `mobile_call_refused`, `mobile_unpaired`, `mobile_push`), never a key, a push
  token, a question, an answer or a repository. The frequent `sync` checks and the `repos` and
  `sessions` reads log at debug level when they succeed.

## Mac App Store and Microsoft Store

The sandboxed Mac build needs `com.apple.security.network.server` for the listening socket
(`Entitlements.appstore.plist`, `Entitlements.appstore.keychain.plist`); the MSIX package already
has `privateNetworkClientServer`. The first listen may bring up the system firewall's question
whether Gitoodo may accept incoming connections; allow it for private networks.

## Native app

The same phone page also comes as an installed app for iOS and Android (#1885, groundwork in
#1893), built with Tauri 2's mobile targets. It does everything the page does (#1894): it lists
and answers the questions, comments, closes, puts items off and finishes tasks, with the same
refusals and "Already answered on …", and it notifies new questions with sound (see
"Notifications" below).

- **Introduction (#2117):** the native app introduces the autopilot and questions, what the
  computer and phone need to pair, the QR code, and notifications. Skip leads straight to pairing.
  The app remembers the first launch independently of the pairing. Open Help: Introduction from
  the pairing screen or the settings sheet to see it again.
- **Pairing by camera:** "Scan QR code" opens the camera (Tauri's barcode scanner plugin) behind
  the page, which shows a frame and "Cancel" on top; the scanned code is the same address the page
  would open. The first scan asks for the camera, with the texts of `cameraUsage` and, for the
  calls in the Wi-Fi, `localNetworkUsage` in `src/i18n/mobile.ts` (iOS:
  `src-mobile/gen/apple/gitoodo-mobile_iOS/<lang>.lproj/InfoPlist.strings`, kept equal by
  `src/i18n/mobilePermissions.test.ts`; Android's camera question is the system's own). A refused
  camera points to the system settings; without a camera (a simulator) or its permission,
  "Enter the address instead" takes the address shown below the QR code.
- **One page, two platforms:** the screens stay `src/mobile/` for both and reach the desktop only
  through a `Platform` with a `Session` (`src/mobile/platform.ts`). The build picks it
  (`src/mobile/main.tsx`): the browser page (`src/mobile/webPlatform.ts`) pairs from the address
  and calls with `src/mobile/webClient.ts` and `src/mobile/crypto.ts`; the app's build
  (`--mode mobile-app`) holds neither them nor `@noble/*`, and Vite's `native-client-only` check
  (`vite.config.ts`) fails it should one come back. The app's platform
  (`src/mobile/appPlatform.ts`) calls four commands of `src-mobile`:
  `paired`, `pair` (the scanned address and the phone's name, "iPhone · App"), `call` (op and
  arguments) and `forget`. Rust reads the code (`crates/mobile-protocol/src/phone.rs`), pairs,
  seals every call and opens its reply (`crates/mobile-protocol/src/client.rs`), so the page
  never holds the key. The app shows no "Add to home screen" card; a desktop outside the app's
  protocol window asks to update the app or the computer's Gitoodo rather than reload
  ("Compatibility").
- **Cryptography on iOS (#2211):** the iOS build computes the protocol with CryptoKit and the
  system random generator (`gitoodo_mobile_cryptokit::install` before anything else), Android
  with Rust's `ring`; the protocol, the stored pairing and the push key copy are the same on both
  ("Backends" under "Protocol"). The iOS notification extension already opened pushes with
  CryptoKit. HTTP requests, and TLS to a relay, still go through the Rust HTTP client.
- **Layout:** `src-mobile/` is its own Tauri crate (`gitoodo-mobile`) next to the desktop's
  `src-tauri/`, a workspace member so the usual Rust gates lint and test it. It holds the webview,
  the protocol client and the secure store: no server, tray, sidecar, autostart or `gitoodo-core`.
  Only its commands (`capabilities/default.json` and `capabilities/notify.json`, listed in
  `build.rs`) and, on iOS and Android, the scanner's scan, cancel, permission and settings calls
  (`capabilities/scanner.json`), the notification permission, haptics and the app event
  `open-item` (`capabilities/notify.json`), the app's version and opening exactly the privacy
  policy and legal notice in the browser (`capabilities/links.json`) are reachable from the page. `tauri.conf.json` embeds `dist-mobile/`, which
  `npm run build:mobile` (Vite `--mode mobile-app`, part of `npm run build`) fills with the phone
  page alone, and opens `mobile.html`.
- **Generated projects:** `src-mobile/gen/apple` (Xcode project and its `project.yml`) and
  `src-mobile/gen/android` (Gradle project) come from `tauri ios init` and `tauri android init`
  and are checked in; their own `.gitignore` files keep build output out. Their build steps call
  back through `npm run tauri:mobile` (one line in `project.yml`/`project.pbxproj` and in
  `buildSrc/…/BuildTask.kt`), so the Tauri CLI uses `src-mobile` instead of `src-tauri`; after a
  new `init`, set that again. `project.yml` is the source of the Xcode project and its
  `Info.plist` (localisations, camera and local network texts): after a change run
  `xcodegen generate --spec project.yml` in `src-mobile/gen/apple` (with empty `Externals/` and
  `assets/` folders if no build made them yet). The unsigned simulator build has no signature
  to carry entitlements, so the keychain would refuse it; `project.yml` links
  `gitoodo-mobile_iOS/simulator.entitlements` (the application identifier) into the simulator
  binary instead, as Xcode does for its own simulator builds. Device builds take theirs from the
  signature. The app icons come from `assets/brand/gitoodo-app-icon.png`
  (`npm run tauri:mobile -- icon assets/brand/gitoodo-app-icon.png --ios-color "#ffffff"`; keep
  only the four PNG files `tauri.conf.json` names in `src-mobile/icons`). The App Store refuses
  an icon with an alpha channel (ITMS-90717), so after generating, flatten the iOS ones:
  `for f in src-mobile/gen/apple/Assets.xcassets/AppIcon.appiconset/*.png; do magick "$f"
-background white -alpha remove -alpha off "PNG24:$f"; done`.
- **Identifier:** `de.gitoodo.app.mobile`, derived from the desktop's `de.gitoodo.app`; the
  Android package is the same. `scripts/check-identifier.py` compares the Tauri config, the
  Xcode project and the Gradle file with `crates/core/src/paths.rs`.
- **Build and start** (`scripts/mobile.ts`; unsigned for the simulator, the Android debug key for
  the emulator, no signing identity needed):
  - `npm run mobile:ios`: macOS with Xcode and the Rust target `aarch64-apple-ios-sim`
    (`x86_64-apple-ios` on Intel). Builds, boots a simulator (`GITOODO_IOS_SIMULATOR`, name or
    UDID; otherwise a booted iPhone or the newest one), shows it (Simulator.app, or Device Hub
    from Xcode 27), installs and starts the app.
  - `npm run mobile:android`: Android SDK with platform tools, an NDK, the emulator and a system
    image, an emulator image (`avdmanager create avd …`), a JDK 17 or later and the Rust target
    `aarch64-linux-android` (`x86_64-linux-android` on Intel). `ANDROID_HOME` and `NDK_HOME`
    default to Android Studio's places and the newest NDK. Builds a debug APK for one ABI,
    starts the emulator (`GITOODO_ANDROID_AVD`, otherwise a running one or the first image),
    installs and starts the app.
  - Anything else goes to the Tauri CLI: `npm run tauri:mobile -- ios dev`,
    `npm run tauri:mobile -- android build`, …
  - **iOS device builds** sign with the team in `APPLE_DEVELOPMENT_TEAM`, e.g.
    `APPLE_DEVELOPMENT_TEAM=<team> npm run tauri:mobile -- ios build --target aarch64 --debug --export-method debugging`.
    The Tauri CLI writes the team only into the app target; `scripts/mobile.ts` hands it on as
    `TAURI_APPLE_DEVELOPMENT_TEAM` (xcodebuild only sees `TAURI_*` variables), which the
    notification extension `gitoodo-push` signs with. The CLI also writes the team into
    `project.pbxproj`; do not commit that line.

### Pairing

- **One scan:** iOS asks for the local network only when the app first connects into it, and
  that first connection fails while its question shows. The client
  (`crates/mobile-protocol/src/client.rs`, `pair`) therefore tries the same offer again every
  second for up to 60 s (`PAIR_PATIENCE`) as long as the desktop is unreachable and the offer is
  valid; a refusal of the desktop ends it at once. After 2.5 s the page explains the system's
  question (`pairingNetwork`).
- **Android 17:** with target SDK 37 Android blocks the local network without the runtime
  permission `ACCESS_LOCAL_NETWORK`. `pair` asks for it first (`WatchPlugin.kt`,
  `localNetwork`; older versions answer yes); refused, pairing stops with `local_network`, and
  the page explains it with a button to the settings. Google Play wants a declaration for the
  permission in the Play Console.
- **Feedback:** paired, the app shows a check that draws itself with the desktop's name for two
  seconds, plays the Gitoodo chime (`src/mobile/chime.m4a`, `scripts/mobile-chime.py`) and gives
  the system's success haptic; a sent answer gives it too. A pull on the list refreshes it with a
  tick when it is far enough.
- **New in the front** (#2113): while the list is in the front, a check that brings a question
  or approval the phone had not listed plays the chime once and a light tap, however many came
  (`arrivalSounds` in `src/mobile/model.ts`). The first list after the start or pairing, a pull
  without anything new, items of the other repositories and a list read right after a time in the
  background (its items had their notification) stay quiet. The settings switch "Sound for new
  questions" (on by default, kept in `localStorage`) turns it off. The app plays it natively
  (`arrived`): iOS as a system sound (quiet with the ring switch on silent) with a light impact;
  Android on the notification stream only in the normal ring mode, the vibration also in vibrate
  mode, neither in silent mode. No notification sounds at the same time: the watch checks only in
  the background, and a push in the front shows nothing (`willPresent` on iOS, `PushService.kt`
  on Android); the list shows the item. In a browser the page plays `chime.m4a` and vibrates
  where it can.

### Notifications

New questions and approvals arrive as local notifications with sound while the app runs
(`src-mobile/src/watch.rs` decides, `src-mobile/src/notify.rs` shows), and by push through the
relay when the desktop pushes to the phone (below).

- **Turning on:** the introduction offers them on its last page. "Turn on" asks the system, and
  watching starts after pairing. The settings sheet offers them again, and older installations
  with no saved choice still get the card under the list. The choice stays on the phone
  (`localStorage`); the page sends the words in the phone's language with `watch_switch`.
  Unpairing stops watching. The app badge uses permission already granted by the system.
- **Watching:** while the app is not in the front (the system's suspend and resume events), Rust
  asks the paired desktop every 15 s (`CHECK_SECS`) with `sync` and the last version, so an
  unchanged list costs one small reply. A waiting item (question, approval) whose key (account,
  repository, number, start of the wait) the phone has not shown yet is notified, at most four
  at a time; one that leaves the list takes its notification back. The very first check of a
  phone only learns the list. What the page shows in the front counts as seen
  (`seen.json` in the app's data folder: keys only, never a title), and coming to the front
  clears the notifications.
- **Tap:** opens the app on the item (`take_open`, the event `open-item`).
- **Android:** the channel "Questions for me" (high importance, `res/raw/gitoodo_chime.wav`,
  vibration, private on the lock screen) and the small icon `ic_stat_gitoodo`. While
  notifications are on, a foreground service of type `connectedDevice` (`WatchService.kt`,
  started by `WatchPlugin.kt`) keeps the process and its checks alive with a silent, minimal
  notification; Play asks for a declaration with a short video of turning it on. Checked on
  Android 11 (Mi A3): the checks go on every 15 s with the app in the background, with the
  screen off and in forced Doze (`dumpsys deviceidle force-idle`). Notifications
  are not grouped: Android hides a grouped notification without a summary. "Do not disturb"
  holds them back like any app's unless the user makes Gitoodo an exception.
- **iOS:** the sound is `gitoodo_chime.caf` in the bundle (iOS plays none without a named
  file). iOS suspends an app soon after it leaves the front; leaving the front asks for
  background time and checks once right away, so a question that arrived just then still rings.
  The item rides in the notification's `extra` as text (`number` too: the iOS notification
  plugin drops a notification whose `extra` holds a number). Notifications for a closed app come
  by push (below).
- **Push** (#1898, the app's half of "Push" above; `src-mobile/src/push.rs`): with notifications
  on, the app asks the system for its push token (APNs, FCM), registers it at the relay the
  pairing offer named (`r`, otherwise `DEFAULT_RELAY`) and hands token and grant to the desktop
  with the op `push` once its `sync` lists the capability `push`; a desktop that names another
  relay in its answer gets a registration there. `push.json` in the app's data folder remembers
  what the desktop got (relay, device id, token: no key, no grant), so a start registers only
  when something changed; notifications off stop pushes (`push` with `null`). While the desktop
  has the phone's current push address the local watch only takes back answered items, and the
  pushes ring, never both. The push half gets a copy of the device id and key
  (`Paired::push_secret`): on iOS in the keychain group the app shares with its notification
  extension (`gen/apple/gitoodo-push`, readable after the first unlock), on Android encrypted
  with a Keystore key in the app's private preferences (`PushService.kt`). The extension and the
  service open `c` (ChaCha20-Poly1305, Android 9 and later; before that the push only says "New
  question") and show what the local watch shows, with `waiting` as the icon's badge (iOS) or
  the notification's number (Android launchers that show counts); a tap opens the item (`take_open` asks the
  native plugin: `src-mobile/ios` on iOS, `WatchPlugin.kt` on Android). Their words come from
  `src/i18n/mobile.ts` (`push-texts/<lang>.lproj/Localizable.strings`,
  `values-*/push_strings.xml`, written by `src/i18n/mobilePermissions.test.ts`).
  - **Builds without push:** a phone without a token (a simulator without APNs, an Android build
    without a Firebase project) keeps the local watch. The Android build takes its Firebase
    project from `src-mobile/gen/android/app/firebase.properties` (`app_id`, `api_key`,
    `project_id`, `sender_id`; not in the repository) or `GITOODO_FIREBASE_*`; iOS device builds
    need the App ID's push capability (`aps-environment`) in their provisioning profile.
  - **Local trial:** `cargo run -p gitoodo-push-relay --example phone_trial` runs a desktop with
    a typed list and the real relay with a faked APNs, whose pushes go to the iPhone simulator
    with `xcrun simctl push`; see the head of `crates/push-relay/examples/phone_trial.rs`. The
    simulator hands such a push straight to the system without the notification extension, so
    it shows the content-free text ("New question"); a real push on a device runs the extension.

### Badge

The app icon shows the number of waiting items, the count in the list's title (`waitingCount`,
#2092): the page reports it with `app_badge` whenever it changes, with the words of Android's
counter notification (`src-mobile/src/badge.rs`). Zero shows nothing; unpairing clears it.

- **In the background** the number last shown stays; what the page reports meanwhile is kept and
  shown when the app is in the front again. Coming to the front withdraws delivered notifications and reapplies
  the current count.
- **iOS:** the notification center sets the icon badge (UIApplication on iOS 15). It needs the notification permission, which
  includes badges; without it the badge stays off.
- **Android:** a launcher badge needs a notification, so a quiet notification of its own carries
  the number (`WatchPlugin.kt`, `badge`): the channel "Number of open questions" (low importance,
  no sound, no vibration, badge allowed), the title "Questions for me", the text "Waiting: 3" and
  `setNumber`. Launchers that show counts take the number from it; others show a dot or nothing.
  Without the notification permission there is none.
- **Quitting:** the app removes it when the system lets it run until the end (`RunEvent::Exit`);
  a phone that ends the app without that keeps the last number until the next start.

### Navigation

The pages the paired desktop offers (`navPages` in `src/mobile/pages.ts`: Questions, Overview,
Releases, Repos, Status, in that order) are a tab bar at the bottom (`src/mobile/TabBar.tsx`, the
"Tab bar" section of `src/mobile/mobile.css`): a rounded bar that floats inset from the screen's
edges above the home indicator (`env(safe-area-inset-bottom)`), translucent with the content
blurred behind it, solid where the browser cannot blur or the system asks for less transparency
or more contrast. Each tab is an icon of the desktop's set (`src/ui/Icon.tsx`) over a short label
(`tabQuestions`, `tabRepositories` and the page names in `src/i18n/mobile.ts`, at most 11
characters so five fit on a 320 pt phone); the page shown is in the accent on a soft pill and
`aria-current="page"` in a `nav` landmark. The questions carry the number waiting for you (questions
and approvals, the app icon's number) in magenta, "99+" above 99, announced as "Waiting for you: 3".
All five pages fit, so there is no "More" tab; the settings stay the "…" button in the header.

- **Fewer pages:** a desktop that offers fewer pages gets fewer tabs; with only the questions
  (direct mode, an older desktop) there is no bar.
- **Hidden:** while an item, the settings sheet, the welcome, a version screen, pairing or the
  introduction is shown; the page then has no room kept for it.
- **Switching:** each page keeps where it was scrolled and comes back there; a page that reads
  its contents anew is scrolled there once it is tall enough again, unless the person scrolls
  first. Tapping the page already shown scrolls it to the top (at once with reduced motion). The
  native app gives a light tick on a change (`feel("tap")`), the browser none.
- **Page titles:** each page opens with its name as a large bold title, its "Refresh" a quiet
  text button at the title's end (pull to refresh does the same). Above it the header keeps the
  wordmark and the "…" button in one row and the connection quietly below.
- **Room:** the page keeps space under its end for the bar, so the last row is never hidden.
- **System bars on Android:** the app draws edge to edge, but Android's WebView reports no
  safe-area inset, so the page would sit under the status bar and the bar on the gesture handle.
  `MainActivity.kt` passes the heights of the system bars (`GitoodoInsets`, read at start in
  `src/mobile/main.tsx`, pushed again on a change) as `--m-system-top`/`--m-system-bottom`;
  `mobile.css` takes the larger of these and the safe-area inset (`--m-inset-top`/`-bottom`), and
  the bar sits above the gesture handle or the three buttons. The activity stays when the theme
  changes, so it picks light or dark status bar icons again then (#2193).

### Settings

The "…" button in the header opens a sheet: notifications on or off (or the way to the system
settings when they are refused), the privacy policy (the website's section `#phone-app` in the
phone's language) and the legal notice in the browser, the open-source licences, the app's
version, and unpairing with a second step. The header shows the connection in one line: "Connected to …" with a green dot, or
"No connection to …" with a grey one, never both. Android's back button and a browser's back
close an open item or the sheet (each is a history step).

The detail page reads the issue or pull request text and pages of comments from the paired desktop through the advertised `history` capability (operation `item`). Older desktops supply their recent comments through the list. The page shares the desktop Markdown renderer and opens links in the system browser.

### Checking changes

How changes to the phone app are accepted (#2119):

- **Every pull request:** the worker checks it itself in the iOS simulator (`npm run mobile:ios`)
  and the Android emulator (`npm run mobile:android`) and puts screenshots of the changed screens
  into the pull request. A phone pull request does not wait for a check on a real device.
- **Before every store release:** the maintainers check the collected changes once on real
  devices (an iPhone and an Android phone, at present a Mi A3 with Android 11). What only a real
  device shows (push, background checks, the camera, Doze) is checked there; a fault found then
  becomes an issue of its own.
- **Cryptography on iOS:** a change to `crates/mobile-protocol/src/crypto.rs`, its vectors,
  `crates/mobile-cryptokit` or `src-mobile/ios/Sources/GitoodoCrypto` runs
  `scripts/ios-crypto-test.sh` on a Mac with Xcode: CryptoKit in the iOS simulator checks the
  vectors and pairs, calls and receives pushes from a Rust peer on the same Mac
  (`crates/mobile-protocol/examples/crypto_peer.rs`), including the tampered cases.
- Store launch and the premium features run in parallel, so several pull requests may touch
  `src/mobile/MobileApp.tsx` at once: rebase on `dev` before delivering and keep changes to that
  file small (new screens in files of their own).

### Stores

- **Privacy manifest:** `gitoodo-mobile_iOS/PrivacyInfo.xcprivacy`: no tracking, optional support messages and reply addresses, file timestamps (`C617.1`) as the only API with a required reason (the Rust standard
  library's `stat` on the app's own files). After adding a crate or plugin, check the binary
  again: `nm -u <app binary> | grep -E '_(f?stat|statfs|getattrlist|mach_absolute_time)'` and
  `NSUserDefaults`.
- **Android manifest:** no TV launcher, no file provider, `allowBackup="false"` (the pairing
  lives in the keystore and cannot move to another phone anyway).
- **Data safety / privacy labels:** questions and answers go end-to-end encrypted to the user's
  own computer only, which the stores do not count as collected. On Android the barcode
  scanner's library sends diagnostics to its vendor (device or installation identifiers, app
  information and performance), which the Data safety form has to name. The answers for both
  stores, permission by permission, are in [store readiness](store.md#phone-app-app-store-and-google-play).
- **Permissions and why** (what the review asks about):
  - _Camera:_ only for scanning the pairing QR code; no picture is stored or sent. iOS asks with
    `NSCameraUsageDescription`, Android with the system's own question on the first scan.
  - _Local network:_ the calls to the paired desktop in the Wi-Fi (iOS
    `NSLocalNetworkUsageDescription`, Android `ACCESS_LOCAL_NETWORK` from Android 17 on). Nothing
    else in the network is browsed or contacted.
  - _Notifications and push:_ asked only when the user turns them on (introduction or settings;
    Android `POST_NOTIFICATIONS`). The app registers its push token at the push relay and hands
    it to the paired desktop; a push carries only the kind and content sealed for the phone
    ("Push" above), so the relay, Apple and Google see no question.
  - _Android foreground service_ (`FOREGROUND_SERVICE_CONNECTED_DEVICE`): keeps the checks alive
    while notifications are on; Play's declaration needs a short video of turning them on.
- **Store texts:** `fastlane/metadata/ios/<locale>/` (App Store: name, subtitle, description,
  keywords, URLs) and `fastlane/metadata/android/<locale>/` (Play: title, short and full
  description), English and German; the orchestrator comes first, the phone app is its
  companion. The privacy URL is the website's `privacy/#phone-app` section in that language.
- **Store artwork:** App Store Connect reads the icon from the IPA. The Play icon and two
  English phone screenshots are under `fastlane/metadata/android/en-US/images/`. The German
  iPhone notification screenshot is under `fastlane/screenshots/de-DE/`. Upload these assets
  with the first listing. Capture replacements from the simulator or emulator with demo data.

### Release

The store builds come from `node scripts/mobile.ts release ios|android` and the fastlane lanes
around it (`fastlane/Fastfile`, overview in [release](release.md#phone-app)). Output goes to
`target/mobile/` (or `$CARGO_TARGET_DIR/mobile`): `Gitoodo-<version>-ios.ipa` and
`Gitoodo-<version>-android.aab`, with `-unsigned` in the name when no signature was configured.
The version is `version` in `src-mobile/tauri.conf.json`.

| Lane                                    | What it does                                                                        |
| --------------------------------------- | ----------------------------------------------------------------------------------- |
| `fastlane ios build`                    | IPA (macOS with Xcode); unsigned without `APPLE_DEVELOPMENT_TEAM`                   |
| `fastlane ios app_ids create:true`      | the bundle IDs `de.gitoodo.app.mobile` and `….push` with push, via the ASC API      |
| `fastlane ios profiles create:true`     | App Store profiles of both into `target/mobile/profiles`                            |
| `fastlane ios testflight upload:true`   | signed IPA to TestFlight (internal testers); refuses an unsigned build              |
| `fastlane ios listing upload:true`      | the store texts, no binary, no review submission                                    |
| `fastlane android build`                | AAB (any system with the Android SDK and NDK); unsigned without an upload key       |
| `fastlane android internal upload:true` | signed AAB as a draft on Play's internal test track; `metadata:true` adds the texts |

Every lane takes `dry_run:true` and prints what it would do; without `upload:true` the upload
lanes only build. `fastlane check` lists what is configured (Android SDK, Xcode, team, upload
key, Play key).

- **Unsigned (anyone, any CI):** `fastlane ios build` builds the device app with `--no-sign` and
  wraps it as an IPA (`Payload/Gitoodo.app`); `fastlane android build` leaves the release AAB
  without a signature. Neither can be installed or uploaded; they prove that both targets build.
  `GATES_ONLY=mobile bash scripts/ci-gates.sh` does the same (iOS only on macOS);
  `GATES_ONLY=android` and `GATES_ONLY=ios` build one of them, and a chosen `ios` fails off
  macOS. No CI runner builds them, so the release Mac builds both unsigned (`GATES_ONLY=mobile`)
  in the **gates** phase of `scripts/ship.sh` before every release, and a failed build stops the
  release.
- **iOS signed:** `APPLE_DEVELOPMENT_TEAM` (the team ID) makes Xcode sign and export the IPA for
  App Store Connect (`tauri ios build --export-method app-store-connect`). The distribution
  certificate lives in the release Mac's keychain; the App Store Connect key is found as for the
  desktop app (`fastlane/.env.example`). Run `ios app_ids` and `ios profiles` once per new
  bundle ID.
- **Push in signed builds:** the app requests APNs and both targets use the app's shared
  keychain group. The App Store distribution profile selects the production APNs environment
  during export.
- **Android signed:** the Play upload key, either `src-mobile/gen/android/keystore.properties`
  (git-ignored; `storeFile` relative to `gen/android`, `storePassword`, `keyAlias`,
  `keyPassword`) or `GITOODO_ANDROID_KEYSTORE`, `GITOODO_ANDROID_KEYSTORE_PASSWORD`,
  `GITOODO_ANDROID_KEY_ALIAS`, `GITOODO_ANDROID_KEY_PASSWORD` in the environment. Keystores stay
  outside the repository (`*.jks` and `*.keystore` are ignored); Play App Signing keeps the
  real app key, so a lost upload key can be reset in the Play Console.
- **Google Play upload:** `GITOODO_PLAY_JSON_KEY` names the JSON key file of a service account
  with release rights on the app. Play accepts an API upload only after the app exists in the
  console with one manual upload; the first AAB goes through the console by hand.
- **Before a store release:** the collected changes are checked on real devices (see "Checking
  changes"); the version in `src-mobile/tauri.conf.json` is raised like any other (patch by
  default).
- **Licences:** the third-party code the app ships and its licences, under "Open-source
  licences" in the settings (`Licences.tsx`, loaded as a separate chunk only when opened). The
  list `src/mobile/licenses.json` comes from `node scripts/mobile-licenses.mjs` (its header names
  what it needs): the Rust crates of `src-mobile` on Android and iOS (normal dependencies, with
  the licence files they ship; a crate without one gets the standard text of a licence it offers
  from `scripts/licenses/`, its authors as the copyright holders), the npm packages of the
  page's bundle (from a build's source maps) and the Maven libraries of the Android release
  build (the licence their POM names, Apache 2.0 text once). `src/mobile/licenses.test.ts` fails
  once a listed crate or npm version is no longer locked: run the script again.
