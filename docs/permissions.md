# System permissions

Which permissions Gitoodo needs on macOS and Windows, per build type, when the system asks, what the app
does when the user declines, and where the decision comes from. Principle (Apple HIG "Privacy", Microsoft
"Windows app privacy guidance"): ask in context, only when the feature needs it, explain calmly before
the system prompt, and never block the app when a permission is denied; show a hint that leads to the
system settings.

Build types:

- macOS direct: Developer ID, hardened runtime, notarized, not sandboxed (`Entitlements.direct.plist`).
- macOS App Store: sandboxed (`Entitlements.appstore.plist`, Cargo feature `store`, config overlay
  `tauri.appstore.conf.json`).
- Windows direct: unpackaged installer, full trust.
- Windows MSIX: packaged for the Microsoft Store (`src-tauri/windows/AppxManifest.template.xml`).

## Matrix

| Purpose                                 | macOS direct                                                                                                                                                                  | macOS App Store                                                                            | Windows direct                               | Windows MSIX                                 |
| --------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ | -------------------------------------------- | -------------------------------------------- |
| Network to forges (HTTPS)               | no entitlement needed                                                                                                                                                         | `com.apple.security.network.client`                                                        | none                                         | capability `internetClient`                  |
| Forge on the local network              | Local Network prompt (`NSLocalNetworkUsageDescription`); ATS `NSAllowsLocalNetworking`                                                                                        | same, plus `network.client`                                                                | none (firewall prompt is the system)         | `privateNetworkClientServer`                 |
| Skill install into agent skills folders | writes directly (not sandboxed)                                                                                                                                               | folder dialog (`files.user-selected.read-write`), explanation first                        | writes directly                              | writes directly (`runFullTrust`)             |
| Desktop control (Agent Desktop)         | Accessibility and Screen Recording for Gitoodo Service, requested by the app; see [Agent Desktop](#agent-desktop-desktop-control)                                             | not available (no npm, no SSH in the sandbox)                                              | a signed-in, unlocked session                | not available in the Store build             |
| Screenshot from the app (#1857)         | Screen Recording for Gitoodo, asked by macOS on the first "Screenshot"; without it the picture shows only the desktop and Gitoodo's own windows                               | same; `/usr/sbin/screencapture` runs inside the sandbox (not yet tried in a sandboxed run) | not offered (paste with Win+Shift+S, Ctrl+V) | not offered                                  |
| Notifications                           | `UNUserNotificationCenter`, authorization at start or first send; denial shown                                                                                                | same (sandbox needs no entitlement)                                                        | no prompt; hint to Notifications settings    | same                                         |
| Start at sign-in                        | `SMAppService.mainApp` in the app bundle (macOS 13+, #1250); hint to Login Items. See [Folder access and background items](#folder-access-and-background-items-on-macos-1250) | `SMAppService.mainApp` (macOS 13+)                                                         | autostart plugin (registry)                  | `windows.startupTask`, see [store](store.md) |
| Menu bar / tray only, no Dock icon      | `LSUIElement`                                                                                                                                                                 | `LSUIElement`                                                                              | none                                         | none                                         |
| Tokens                                  | Data protection keychain (group entitlement + profile), file-based fallback; see [Keychain](#keychain)                                                                        | same group; see [Keychain](#keychain)                                                      | Credential Manager, no prompt                | Credential Manager, no prompt                |

## Prompt timing and behaviour when denied

- Local network (macOS): the system asks on the first connection to a local host and holds the
  connection while its prompt is open; the prompt can sit behind the app window. The app does not
  pre-prompt. When a forge check (account wizard in settings, onboarding and worker accounts, and
  the token replacement dialog) of a local forge runs longer than 3 s, a calm note names the prompt
  and the way to System Settings › Privacy & Security › Local Network (#1207). When the connection
  fails as unreachable, the error reads "cannot reach the server on your local network" instead of
  "server unreachable", with a note on how to allow the access later or check the server; both
  notes carry "Systemeinstellungen öffnen" (`Privacy_LocalNetwork`). Only for local hosts on macOS
  (`local_network_hint_applies`: `.local`, `.lan`, `.home.arpa`, `.internal`, single-label names,
  private and link-local IPv4/IPv6, also typed without scheme); loopback never asks, so it gets no
  note.
- Local network, sessions (macOS, #2682): the dispatcher reads each worker session's screen
  (`local_network_loss::lan_network_lost`); "No route to host" or a connection that fails after
  0 ms for a private or link-local IPv4 address or a `.local`/`.lan`/`.home.arpa` name sets
  `network_lost` on the worker, and its tile says macOS may wait for "Allow" for GitoodoService.
  Public targets and other systems get no note; the note goes when the screen no longer shows it.
- Notifications (macOS): Gitoodo asks for alert and sound authorization at start once an account and
  a notification type are set up, and again before every send (the system only prompts while
  undecided). The settings page reads the state the same way: on a denial it says so ("Mitteilungen
  sind ausgeschaltet"), otherwise it keeps the general note; both lead to the Notifications pane.
  See [Notifications on macOS](#notifications-on-macos-131).
- Notifications (Windows, Linux): the Tauri notification plugin reports the permission as granted, so
  a denial cannot be detected; the page keeps the general note with the action
  "Systemeinstellungen öffnen" (`ms-settings:notifications`). A failed send is logged.
- Start at sign-in: toggled by the user on the autostart page. When it fails (denied or pending approval
  in Login Items), the page shows the error with the action "Systemeinstellungen öffnen"
  (`com.apple.LoginItems-Settings.extension`, `ms-settings:startupapps`).
- First-run onboarding (#94, #617): shown on first launch, whenever no account exists, and from
  "Hilfe & Feedback → Erste Schritte". It runs in its own centred window (980 x 680, clamped to the
  screen; its frame is never stored as the window frame) with named phases on top: Willkommen,
  Konto, Repos, Arbeitsweise, Mitteilungen & Start, Fertig. Enter runs the main action and Esc goes
  back, except in text fields. The repo step switches repos on or off with the same
  `disabled_repos` as Settings → Repos and leaves orchestration rules alone. Its notification step
  asks only on the button "Mitteilungen erlauben" and shows the denied hint with the Notifications
  pane; its autostart step (on by default) shows the same error and Login Items action as the
  autostart page. Progress is stored in the settings (`onboarding`), so every step can be skipped
  and an interrupted run resumes; closing the window pauses it and the next tray click reopens it.
  Finishing ("Zum Überblick", or "Orchestrator einrichten" for the setup assistant) turns the window
  into the regular detached window (`finish_onboarding_window`, see `docs/window-frame.md`), where the
  overview and the introduction tour (or the setup assistant) follow.
- Skill folder (App Store build only): the skill page explains why `~/.claude` is needed and what is
  written (only `gitoodo-questions`), then opens the folder dialog. A folder not named `.claude` is
  rejected with a hint; cancelling changes nothing. The direct build skips this step.

The system settings deep links are in `src-tauri/src/permissions.rs` (`settings_url`).

## Notifications on macOS (#131)

Symptom: on macOS 27 no notification appeared and Gitoodo was missing from System Settings >
Notifications.

Root cause: the Tauri notification plugin (2.x) posts through `notify-rust` and
`mac-notification-sys`, which use the deprecated `NSUserNotificationCenter`. Before the first post,
`mac-notification-sys` looks up a bundle id with an AppleScript (`get id of application ...`, blocked
in the sandbox and failing anyway), falls back to `com.apple.Finder`/`com.apple.Terminal` and swaps
the implementation of `NSBundle.bundleIdentifier`. Notifications were therefore posted under another
app's identity; Gitoodo never registered with Notification Center and never asked for authorization.
The plugin spawns the post and returns success, and its desktop permission check always answers
"granted", so nothing was logged.

Fix: on macOS the plugin is not linked any more. `src-tauri/src/notify_macos.rs` uses
`UNUserNotificationCenter` through the safe `objc2-user-notifications` bindings (no `unsafe`):
`requestAuthorizationWithOptions` (alert, sound), then `addNotificationRequest` with a unique
identifier. It only runs inside an `.app` bundle (an unbundled `cargo`/dev binary would make the
center raise); outside, a warning is logged and nothing is posted. Failures are logged as
`notification_error` with a reason (`authorization_failed`, `rejected`, `no_app_bundle`), never with
the notification text. Windows and Linux keep the plugin and now log a failed send.

Limits: the error object of a failed request is not read (that would need `unsafe`), so the log has
the reason but not the system's error code.

Only a click asks (#1215): the "Allow notifications" buttons of the onboarding and of Settings →
Notifications request authorization and take the state from its answer. Nothing else asks: the app
start no longer requests authorization (#166 did, for configured installs), and a post reads the
decision from `UNNotificationSettings` without asking and is skipped while it is undecided
(`notification_skipped`, reason `undecided`) or denied. The notifications page reads the same
state (`notification_status`, `undecided` shows the button instead of the system settings hint);
opening it used to request authorization and so showed the system prompt without a click. The read
needs `unsafe` and lives in `crates/scoped-folder` (`authorization`). There is no
notification-center delegate, so a banner may be held back while Gitoodo's own window is in front.

## Notifications on macOS: prompt shown in the background (#166)

Symptom: after #131 the permission request did not appear and Gitoodo was missing from System
Settings > Notifications.

Evidence (unified log of the installed, Developer ID signed, sandboxed `/Applications/Gitoodo.app`,
macOS 27.2): `usernoted` registers the bundle at the first request ("Sending request for permission
for <bundle id>"), but the prompt record is `alertStyle:"none"` with `response action:
closed` and the settings read `authorizationStatus: Denied`; the authorization was only set to
"allow" seven seconds later, by hand. Signing, bundle identity and sandbox are therefore fine: the
center is reached (`Creating a user notification center`, `didGrant`) and later banners were
delivered (`Presenting ... alertStyle:"banner"`). The app log has no `notification_*` event because
nothing failed.

Cause: the request is made at start from a menu-bar app (`LSUIElement`, accessory policy) that is
not the active app, so the system shows the prompt as a quiet banner that closes by itself. It is
counted as not allowed, and the user never saw a dialog.

Fix then: the first authorization request at start activated the app first. Superseded by #1215:
the app no longer asks at start at all; the request comes from a click on "Allow notifications",
when Gitoodo's window is the active one, so the prompt is shown as a dialog. A leftover
`notification-prompted` marker file in the config dir is no longer read.

Open: without a notification-center delegate a banner is still held back while Gitoodo's own window
is in front (needs `unsafe`, which the crate forbids).

## Full Disk Access on macOS (#2788)

Direct build only; the sandboxed App Store build cannot use it. Gitoodo never needs it to run.

- Detection: the app, the classifier and the dispatcher each try to open the privacy database
  (`~/Library/Application Support/com.apple.TCC/TCC.db`). macOS refuses without it and shows no
  prompt (`gitoodo_core::full_disk_access`). The classifier reports its state in the ping reply, the
  dispatcher in its status; the app command `full_disk_access_status` returns all three.
- Need: only when the clone folder, the worktree folder, a checkouts folder or a repository's working
  copy lies on a volume below `/Volumes`, in Desktop, Documents, Downloads, iCloud Drive or a cloud
  storage folder, or when a folder prompt of the checkout search was
  declined (kept in `folder-access-refused.json` until that folder is readable).
- Settings page: Settings › Permissions shows the state of all three and opens System Settings ›
  Privacy & Security › Full Disk Access (`open_system_settings` with `full_disk_access`).

The hint (#2790, `src/views/questions/fullDiskHint.ts`) appears only while the need rule holds and
the app or a service reports the access as missing (not while a state is unknown or a service does
not answer), never off macOS or in the App Store build:

- a card in "Asked of me" with one action, "View permissions", and "Don't ask again". It is not
  counted as something that needs you, and goes by itself once the access is given or the need ends.
- one system notification ever, sent once notifications are allowed; a click opens the permissions
  page.
- "Don't ask again" removes both for good. The settings page stays.

The window checks at start, on focus and every ten minutes.

When access is refused or not given: Gitoodo keeps running and asks for nothing more. macOS asks
for each guarded folder by itself ([Folder access](#folder-access-and-background-items-on-macos-1250));
a declined folder stays unreadable for that process, so checkouts there are not found and work in
repositories there fails. The way out is Full Disk Access, or System Settings › Privacy & Security ›
Files and Folders, or a folder macOS does not guard.

## Folder access and background items on macOS (#1250)

macOS guards some folders of the home folder with a privacy prompt ("Gitoodo would like to access
files in your Desktop folder"): Desktop, Documents and Downloads, iCloud Drive, other apps' data
and removable and network volumes. Listing such a folder is enough to ask, the answer belongs to the
app identifier (an update keeps it; the change from `online.lindstedt.gitoodo` to `de.gitoodo.app`
does not), and an unexplained prompt is a defect.

- Gitoodo opens a guarded folder only where the user put something of Gitoodo's: a folder named
  under "Do you already have checkouts?" (`dispatch.projects_folders`), the clone folder, a working
  copy set for a repo, or the worktree folder. The app and the background services read those, and
  macOS asks once per identifier for each guarded folder among them (picking a folder in the folder
  dialog covers only the app process; a service asks on its own first access). That prompt follows
  the user's own choice. The defaults (`~/gitoodo/repos`, `~/gitoodo/worktrees`) are not guarded.
- The suggestions of the onboarding's copies step come from a short scan of the home folder
  (`checkouts::scan_home`). On macOS it never opens Desktop, Documents and Downloads, as it never
  opens `Library` (iCloud Drive and other apps' data live there), media and cloud-sync folders.
  Before this rule the scan caused the Desktop and Documents prompts on a first setup. The step
  never ends in silence (#1114): it says when the scan found nothing or failed, names the folders it
  left out with why, and offers "Search these folders too". Only that button opens them
  (`checkouts::scan_guarded`), so macOS asks right after the user's own click; a folder macOS
  refuses is named with the way out (System Settings › Privacy & Security › Files and Folders, then
  "Search again", or "Add folder", which names it for good).
- Nothing else reads below the home folder unasked: the app, the classifier and the dispatcher read
  their own folders in `~/Library`, the agents' folders (`~/.claude`, `~/.codex`, `~/.gemini`,
  `~/.claude.json`, for the clean-up and the sign-in checks), `~/.ssh` (worker machines),
  `~/.local` (installed tools) and the folders above. Processes start in `/` or in a repo folder.
  The login shell's `PATH` is read once (`$SHELL -l -c`, `agent::detect`): it runs the user's own
  profile files as a child of Gitoodo, so a profile that itself reads a guarded folder makes macOS
  ask on Gitoodo's behalf. Checked by reading every such path in `crates/core`, `crates/cli` and
  `src-tauri` (2026-11-19).

Background items. macOS announces each item an app adds to Login Items ("Background items added")
once, when it is added:

| Item                           | Kind                                                                               | Announced                                                                                                   |
| ------------------------------ | ---------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| Start at sign-in               | `SMAppService.mainApp`, listed as Gitoodo                                          | when switched on (the onboarding's default)                                                                 |
| Classifier, dispatcher         | two `SMAppService` agents of the bundle ([Keychain](#keychain), "Login items")     | when the orchestrator is set up                                                                             |
| Start at sign-in, before #1250 | `~/Library/LaunchAgents/Gitoodo.plist` (plugin), listed under the developer's name | replaced by the login item on the first start of a build with #1250: one announcement, this time as Gitoodo |

An app start and an update register nothing that is already registered: the update restarts the
running agents (`kickstart -k`) and registers anew only when launchd refuses the new program (an ad
hoc rebuild). The identifier change registers both agents under their new labels once, so macOS
announces them again (`CHANGELOG`, identifier entry). Two things the identifier change cannot
carry over (#1248), which the move writes to the log as notes when the old build had registered
login items (its `service-program.stamp`):

- The old login items (`<former identifier>.daemon`, `….dispatcher`) stay in the background
  items list until macOS cleans it up or the old app bundle is deleted. Only the bundle that
  registered an item can unregister it (`SMAppService` looks the plist up in the calling bundle),
  and after an update in place that bundle is gone. The entries are inert: launchd no longer finds
  their plist, and the move booted the jobs out and removed any plist in `~/Library/LaunchAgents`.
- A service that was set up but stopped in 0.1.x is not detected: it is neither loaded nor in
  `launchctl print-disabled`, the background items database is closed to the user (`sfltool
dumpbtm` needs an administrator), and the old build left no file per service. It shows as "Nicht
  eingerichtet" after the move and is set up again in Settings. Guessing from leftover logs was
  rejected, since it could set up a service the user had removed.

The services stay two jobs: the dispatcher's
workers outlive a restart of either service, and each can be switched off on its own.

Verified on macOS 26 with a signed build (#1250): the copies step of the earlier build asked for
the Desktop folder; the new build, as an update over it, asked for no protected folder, put
start at sign-in in the list as Gitoodo (`sfltool dumpbtm`: type app) and deleted the old
`Gitoodo.plist` on its first start. The record of the deleted plist stays in the background items
list (inert, pointing to a missing file) until macOS cleans the list up itself; there is no
per-item removal short of `sfltool resetbtm`, which resets every app, so Gitoodo leaves it.

## Keychain

Tokens and the chat webhook URL live in the OS credential store (`crates/core/src/secrets.rs`).
On macOS the app uses the data protection keychain (#126): items belong to a keychain access group
and carry no per-app access list, so the direct, App Store and dev builds that share the group read
the same token without any prompt (TN3137, "Sharing access to keychain items"). The group is
`Q7V3X27S2U.de.gitoodo.app` (team id plus bundle id), the first `keychain-access-groups`
entry, hence the default group of new items; the code sets no group. The direct build lists the
group of the former identifier `online.lindstedt.gitoodo` (Gitoodo 0.1.x, #595) second, only so the
one-time move (`crates/core/src/identity_migration.rs`) can copy the tokens out of it without a
prompt; its Developer ID profile allows `Q7V3X27S2U.*`. Remove that entry once no 0.1.x install
is left (`scripts/check-identifier.py` allows exactly this line).
Items of older versions live in the file-based keychain and are described below.

Entitlements. `keychain-access-groups` is restricted: the data protection keychain needs
`keychain-access-groups` or `com.apple.application-identifier`, and both must be authorized by an
embedded provisioning profile (TN3125, TN3137). A signed app that claims them without a matching
profile is killed at launch, so they are not in the default plists. The extra plists
(`Entitlements.direct.keychain.plist`, `Entitlements.appstore.keychain.plist`) and the overlays
`src-tauri/tauri.keychain.direct.conf.json` / `tauri.keychain.appstore.conf.json` (add
`--config` after the usual config) set the entitlements and embed the profile from
`src-tauri/profiles/{direct,appstore}.provisionprofile` (ignored by git, account specific). The
sandbox of the store build needs no further keychain entitlement. Without the profile (plain
build, dev, ad hoc) the app gets `errSecMissingEntitlement` (-34018) and uses only the
file-based keychain; the prompt hint stays. Builds with the entitlement keep a shared copy there for
exactly these builds (see "Migration and mixed builds").

Profiles (Apple Developer account). Created 2026-11-10 through the App Store Connect API (global key in `~/.config/appstoreconnect/api_key.json`, `POST /v1/bundleIds` and `POST /v1/profiles`, types `MAC_APP_DIRECT` with the Developer ID Application certificate and `MAC_APP_STORE` with the Apple Distribution certificate); the portal steps below are the manual equivalent. The App ID did not exist yet and was created with the same call. The App Store profile expires 2027-04-19 with its certificate and must be recreated then. Since #595 (2026-11-16) the App IDs are `de.gitoodo.app` and `de.gitoodo.app.service` with Developer ID profiles for both; an App Store profile for `de.gitoodo.app` does not exist yet:

1. Identifiers: App ID `de.gitoodo.app` exists; no extra capability is needed for
   keychain sharing on macOS (the group is derived from the team id and the profile's
   application identifier).
2. Profiles, "Developer ID" (macOS): create a Developer ID provisioning profile for the App ID
   with the Developer ID Application certificate; save as `src-tauri/profiles/direct.provisionprofile`.
3. Profiles, "Mac App Store Connect": create a profile for the same App ID with the Apple
   Distribution certificate; save as `src-tauri/profiles/appstore.provisionprofile`.
4. Build with the overlay (direct: `tauri build --config src-tauri/tauri.keychain.direct.conf.json`;
   store: additionally `--features store` and the `appstore` configs, then the keychain overlay
   last). The profile's team and application identifier must equal the plist values.

Background services (#594). The classifier and dispatcher run as launchd agents in their own
process, not in the app, so they need the token too, without any prompt: a background process
cannot answer one. Apple's model for this is the data protection keychain with a keychain access
group that every program of the team claims (TN3137; "Sharing access to keychain items among a
collection of apps"). Access groups are restricted entitlements that must be authorized by an
embedded provisioning profile, and a bare command-line executable cannot embed one; the documented
way is to wrap the program in an app-like bundle ("Signing a daemon with a restricted
entitlement"). Hence, in a Developer ID build with both profiles:

- `Gitoodo.app/Contents/Helpers/GitoodoService.app` is the service helper (Apple: "Placing content
  in a bundle", helper tools go to `Contents/Helpers`): the `gitoodo` CLI, signed with identifier
  `de.gitoodo.app.service`, entitlements `src-tauri/Entitlements.service.plist` (App ID
  `Q7V3X27S2U.de.gitoodo.app.service`, keychain group
  `Q7V3X27S2U.de.gitoodo.app`, the app's group, listed first) and its own profile
  `src-tauri/profiles/service.provisionprofile`. `Info.plist` from
  `src-tauri/macos/GitoodoService.Info.plist` (background only). `scripts/mac-service-helper.sh`
  builds and signs it inside out and seals the app again; `scripts/build-local-mac.sh` (and so
  the release) runs it and the app's keychain overlay when both profiles exist. Without them the
  build stays as before.
- macOS 13+: the agents are login items of the app, registered with
  `SMAppService.agent(plistName:)` (`crates/core/src/login_items.rs`). Their property lists ship
  sealed in the bundle, `Gitoodo.app/Contents/Library/LaunchAgents/de.gitoodo.app.{daemon,dispatcher}.plist`
  (source `src-tauri/macos/LaunchAgents/`, added by `src-tauri/tauri.sidecar.conf.json`), and name
  the program relative to the bundle (`BundleProgram`, which launchd supports only for plists
  installed with SMAppService, `man launchd.plist`). `mac-service-helper.sh` points
  `BundleProgram` at the helper before it seals the app; without the helper it stays
  `Contents/MacOS/gitoodo`. The agents run directly inside the bundle: nothing is copied, an app
  update is an agent update, signature, entitlements and profile stay as signed. Details below
  ("Login items").
- Older installs, macOS 11 and 12 (no SMAppService) and builds without the bundled plists (dev runs
  from a build folder; `GITOODO_SERVICE_MANAGER=launchd` forces it): installing the services
  (`cli_install::install_service`) copies the plain CLI and the whole helper bundle to
  `~/Library/Application Support/de.gitoodo.app/bin/` and writes plists to
  `~/Library/LaunchAgents` that run `bin/GitoodoService.app/Contents/MacOS/gitoodo`. A bundle copy
  keeps signature, entitlements and profile (checked with `codesign --verify --strict`; a failed
  check falls back to the plain CLI). An app update replaces the copy when the helper or its
  profile changed (`refresh_outdated_services`).
- Reads: the helper is in the group, so `load_token` finds the token in the data protection
  keychain without a prompt; its check of the shared file-based copy is silent and ignored when
  refused. A token still only in the file-based keychain (older versions) moves on the app's own
  silent read: the app reads every account before it asks the services (`grant_where_needed`), so
  existing tokens migrate once without user action. `gitoodo token-access` then answers
  `readable`, the setup counts the services as ready, and no approval step, dialog or error appears.
- The shared file-based copy stays (see "Migration and mixed builds"): the plain terminal CLI, dev
  and ad hoc builds have no group and read only that copy.
- Fallback without the helper (unsigned, ad hoc, dev, forks, a build without the profiles): the
  services run the plain CLI and read the file-based item; the app grants them access once
  (`token-access --grant`, issue #594 step 1) and the setup shows the inline approval while a
  service still needs it.
- Uninstall: `scripts/uninstall.sh` first unregisters the login items the documented way
  (`Gitoodo.app/Contents/MacOS/gitoodo service uninstall all`, i.e. `SMAppService.unregister()`;
  deleting the app ends them too) and boots out every label, then runs `gitoodo token-purge` through
  the installed or bundled helper (only a binary in the group can delete data protection items; `security` reaches only the
  file-based keychain), then removes the file-based items as before.
- Store build: sandboxed, no services, nothing to do.

Profiles for the helper (Apple Developer account, once; same way as the app's profiles above):

1. Identifiers: register the App ID `de.gitoodo.app.service` (explicit, macOS). No
   capability needs to be switched on; Developer ID profiles grant `keychain-access-groups`
   `Q7V3X27S2U.*` (checked in the app's `direct.provisionprofile`).
2. Profiles, "Developer ID" (macOS): a profile for that App ID with the Developer ID Application
   certificate; save it as `src-tauri/profiles/service.provisionprofile` (ignored by git).
3. Build with `bash scripts/build-local-mac.sh`; it checks that the profile authorizes the claimed
   App ID and that helper and app claim the same group.

Verified on 2026-11-19 (#837, macOS, Developer-ID-signed dev builds, an existing user account
with the new identifier cleared, not a new macOS account): after a fresh install and after an update
to a second signed build (new cdhash), classifier and dispatcher read the account token in the
background without a keychain dialog. Not verified: the local network prompt of the helper for a
forge in the LAN, and a run in a newly created macOS account.

Login items (#594 step 2b, `crates/core/src/login_items.rs`, `service_install.rs`). Apple's
references: `SMAppService`, `agent(plistName:)`, `register()`, `unregister()`, `status`
(`SMAppService.Status`), `openSystemSettingsLoginItems()`, "Updating your app package installer to
use the new Service Management API", `man launchd.plist` (`BundleProgram`,
`AssociatedBundleIdentifiers`).

- Who registers: the app (setup, "Set up service", the doctor's fixes) and the CLI inside the
  bundle (`Gitoodo.app/Contents/MacOS/gitoodo service install`, also through the `~/.local/bin`
  link of `install.sh`). The framework attributes the agent to the bundle the calling executable
  belongs to; a copy outside the bundle (the stable CLI in `bin/`) gets `notFound` and keeps the
  `launchctl` way; asked to change an existing login item it points to the app.
- Status: `enabled` counts as installed; `requiresApproval` counts as installed too (registered,
  runs once allowed): the setup and the `/doctor` say so and offer "Open Login Items"
  (`open_login_items`, `openSystemSettingsLoginItems()`); `notRegistered` and `notFound` are not
  installed. `gitoodo doctor` prints the registration of each service.
- Start, stop, switch-off: launchd knows the job under the same label, so `launchctl kickstart`,
  `bootout` and `disable` work as before ("Stop services too", #737). A login item has no plist to
  bootstrap: it loads again by registering (`register()` loads a booted-out job and lifts a
  `launchctl disable`; measured on macOS 27).
- Logs: a sealed plist cannot name a per-user `StandardErrorPath`; the plists set
  `GITOODO_SERVICE_STDERR=1` and the service sends its stderr to the same
  `~/Library/Logs/de.gitoodo.app/<service>.stderr.log` itself.
- Updates: an update replaces the program the running agents execute. On launch the app compares
  the program file with the one it last started (`service-program.stamp` in the state folder) and
  restarts running agents (`kickstart -k`); `install.sh` does the same for labels launchd reports
  as `managed_by = com.apple.xpc.ServiceManagement`. When launchd refuses the new program (an ad
  hoc rebuild changes the code directory hash it recorded), the agent is unregistered and
  registered again. A switched-off service stays off.
- Moving older installs (once, `migrate_to_login_items`, at app start and before every install):
  per old plist agent: `bootout` and wait, delete the plist, `register()`, switch it off again if
  the user had switched it off; then delete `bin/GitoodoService.app`. Logs, settings, state and the
  plain CLI copy for the terminal stay. If `register()` fails the old plist is restored and loaded
  again and the move is retried at the next start. The test build (`test-access`) never moves or
  restarts services on its own, but shares the labels with an installed release: its CLI
  (`service install`) does replace them.
- Unsigned and dev builds: SMAppService also works with ad hoc signatures and outside
  `/Applications` (measured on macOS 27); a registration that fails with a signature, plist or
  availability error falls back to the `launchctl` way with the plain CLI copy and says so.

Migration and mixed builds (#236). Builds with and without the entitlement can run on the same Mac
(direct build with profile next to a store preview without profile, dev or ad hoc). A build without
the entitlement cannot see the data protection keychain, so a build with it keeps the token in both
keychains: its own copy in the data protection keychain and the shared copy in the file-based
keychain that every build reads. Until #236 the first read moved the token and deleted the
file-based item; every build without the entitlement then failed with "no token stored for this
account".

- Read, with entitlement: the data protection keychain is asked first. If it has no item, the
  file-based item is read (background: without prompt, so an item of another build yields
  `accessNeeded` and the existing hint; interactive: the one-time prompt), copied to the data
  protection keychain and kept. If it has an item, the shared copy is read without prompt as well:
  a different value wins (another build changed the token) and is copied over; a shared copy that
  needs approval leaves the build on its own copy.
- A token only in the data protection keychain: if the mirror marker (data protection keychain,
  service `gitoodo.mirrored`, value without secret) is present, a build without the entitlement
  removed the account; the copy and the marker are removed and the account reads `missing`, so no
  removed token comes back. Without the marker the item was moved by an older version; the shared
  copy is restored (created by this build, so a build without the entitlement asks once through the
  existing hint).
- Save: the shared copy first (a failure changes nothing, it may need the prompt when the item belongs
  to another build), then the data protection copy and the marker.
- Remove: shared copy first, then the data protection copy, the marker last. A build without the
  entitlement removes only the shared copy; the next read of a build with the entitlement finishes
  the removal through the marker.
- Without the entitlement everything stays in the file-based keychain.

Failures to copy or restore keep the existing items, still return the token and are logged
(`keychain_access` op `migrate`, throttled); the next read tries again. A token moved by a version
before #236 reaches a build without the entitlement only after a build with the entitlement has run
the fixed version once. Tests: `secrets.rs` (`migration_*`, `mixed_builds_*`, `token_moved_*`,
`without_entitlement_*`, `set_*`, `delete_*`).

Verified on the Mac (2026-11-10): both profiles carry `com.apple.application-identifier`
`Q7V3X27S2U.de.gitoodo.app` and the keychain group. The direct build with the overlay embeds
the profile, passes `codesign --verify --strict --deep` and launches. The `keyring_roundtrip` test binary,
wrapped in a bundle with the same profile and entitlements and signed with Developer ID, stores, reads
and deletes a token without any dialog. The store build embeds its profile and is correctly signed, but a
Mac App Store profile cannot be launched outside TestFlight or the App Store, so its keychain run is open.

Not verified here: the cross-build read without prompt on the real Mac, a launch of the App Store build.

When macOS asks for the old file-based keychain (item created by build A, read by build B; builds
without the keychain entitlement read it, builds with it keep the shared copy there):

| Build A → build B                                         | Prompt                                                                                  |
| --------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| Same build type, regular update (same bundle id and team) | no, the designated requirement matches (verified, see below)                            |
| Reinstall of the same build type                          | no; the item stays in the login keychain                                                |
| Developer ID ↔ App Store build                            | yes, once, different signing identity                                                   |
| Restored backup (Time Machine, Migration Assistant)       | no for the same build type; the keychain file and its access lists are restored with it |
| Changed signing identity, same team (renewed certificate) | no; the requirement checks the team id, not the certificate                             |
| Changed signing identity, other team or bundle id         | yes, once                                                                               |
| Dev build (`tauri dev`, ad hoc or unsigned) ↔ release     | yes, once; ad hoc signatures change (verified, see below)                               |
| Windows Credential Manager, any build                     | never; access is bound to the user                                                      |

"Always Allow" adds the reading build to the item's access list, so the question does not come
back for that build. "Allow" grants the single read only; the next start asks again. "Deny" leaves
the item untouched.

Local builds on the Mac (#364): a plain `npm run tauri build` without a signing identity is signed
ad hoc. Its designated requirement is the build's `cdhash`, so every new build is a different app
for the keychain and "Always Allow" from the previous build no longer applies; macOS asks again
and wants the login password. Build local preview apps with the Developer ID identity instead:

```sh
bash scripts/build-local-mac.sh            # build and check the signature
bash scripts/build-local-mac.sh --install  # also replace /Applications/Gitoodo.app and start it
```

The script picks the first `Developer ID Application` identity from the keychain (or
`APPLE_SIGNING_IDENTITY`), refuses an ad hoc result and prints the designated requirement
(bundle id plus team id). After the switch from an ad hoc build, macOS asks once more; answer it
with "Always Allow". Later builds keep the same requirement and read the token without a prompt.

`--install` (#2068) asks the running app to quit and waits up to 60 seconds until its process is
gone; one that is still there is ended (TERM, then KILL). Replacing the bundle under a running app
and opening it again would only bring the old instance to the front, which never takes up the new
build. After `open` the script waits for the app's `app_start` line in
`~/Library/Logs/<identifier>/gitoodo.log` and fails unless its `commit` is the installed one. The
background services are not ended by the script: they notice their replaced program and restart
on the new one (`docs/orchestrator/dispatcher.md`, "Replaced program").

App behaviour:

- Background reads (every sync) run with keychain user interaction switched off
  (`SecKeychainSetUserInteractionAllowed`, guard in `secrets.rs`). A read that would prompt fails
  with `errSecInteractionNotAllowed` (-25308) and becomes the state `accessNeeded`; no dialog
  appears out of context and the sync does not report "server unreachable". Current macOS reports a
  refused access list check without interaction as `errSecAuthFailed` (-25293, measured on
  Darwin 27); a background read cannot have been declined, so it also becomes `accessNeeded`
  (`background_read_error`).
- The popover then shows a calm note per account instead of the red error bar
  (`shell-keychain-<account>`): why the token is needed, that this edition of the app may not read
  it yet (for example after a switch between store and direct build; regular updates of the same
  build type never get here), to choose "Always Allow" and enter the Mac login password. Its action (`shell-keychain-<account>-action`) calls
  `unlock_keychain`, which reads once with the prompt allowed and starts a sync.
- "Deny" (`errSecUserCanceled` -128, `errSecAuthFailed` -25293) becomes the state `denied`. The
  account stays paused with the same note and a retry action, not a generic sync error, until a read
  succeeds. A missing item stays `missing` ("Replace token …" in the settings).
- A locked login keychain also yields -25308 and is handled the same way.
- Logs carry the operation, account id and state only, never the token (`keychain_access`,
  `keychain_unlock` audit event). Error texts are the fixed state texts.
- State mapping tests: `secrets.rs` (`status_codes_map_to_keychain_states`,
  `background_read_refusal_needs_approval_not_denied`, `token_state_of_read_results`) and
  `accounts.rs` (approval, denial, missing).

### Background services read the token without a prompt (#369)

The classifier and dispatcher run the stable per-user CLI copy (`cli_install::stable_path()`), not
the app. On macOS the keychain access list is per binary, so the app being allowed says nothing
about the services: a service that would need a prompt cannot answer it and stops reading.

- State per account (`ServiceTokenAccess`, JSON camelCase): `readable` (silent read works),
  `needsPrompt` (token stored, a prompt or refusal would block the service), `missing` (no token),
  `unsupported` (store build, no services) and `failed` (keychain error, unknown).
- Detection asks the service's own binary: `gitoodo token-access --account <id>` reads through the
  same store the services use (`ServiceEnvStore` over `KeyringStore`) with user interaction
  switched off and prints one state word, never a token. The mapping is the pure function
  `ServiceTokenAccess::of`; a failed or unparsable run counts as `failed`, never `readable`.
- Fix: `gitoodo token-access --account <id> --grant` reads with the prompt allowed. The user
  chooses "Always Allow" once and the CLI copy reads silently afterwards. The grant survives later
  builds only with a stable signing identity (Developer ID, #364); ad-hoc signatures change the
  code hash and the prompt returns after an update, so the status shows `needsPrompt` again.
- Automatic grant (#594): the app runs that grant itself, without a user step, for every
  account in `needsPrompt` after a token is stored or replaced, after the service CLI is installed
  and once at launch. With a Developer ID build the app owns the item and the CLI copy carries the
  same team, so no dialog appears and the item's partition list gains `teamid:<team>`; the
  registered services are restarted to pick it up (audit event `service_token_auto_grant`, with
  the binary asked as `program`). A grant counts only when a silent read through that binary works
  afterwards (#1198): a prompted read that returns the token once but leaves no lasting access
  stays `needsPrompt`, so no success is reported while the services still need approval. The
  manual "Allow access" in the status view stays as the fallback for a declined or ad-hoc build.
- Texts (#594): the setup hint, the grant dialog and the guide never promise a macOS prompt. They
  say that Gitoodo sets the access up, usually without a question, and only if macOS asks, to
  choose "Always Allow".
- Windows Credential Manager has no access list, so the state there is `readable` or `missing`.
- Tauri: `service_token_access(id)` and `service_token_grant(id)` return the state; `setup_status`
  carries `tokenAccess: [{ account, access }]` for all accounts (empty while the CLI copy is not
  installed). The grant writes the audit event `service_token_grant`.
- Tests: `secrets.rs` (`service_access_*`), `service_access.rs` (output mapping), `main.rs`
  (`commands_and_flags_parse`).

Windows: Credential Manager (`CredRead`/`CredWrite`) has no per-app access list and no consent
dialog; any process of the signed-in user reads the credential. There is nothing to announce or
deny, so the keychain states never occur on Windows (Microsoft Learn, `CredReadW`, "Credentials
Management"). Not run on a Windows host.

## Reduced Tauri capabilities

`src-tauri/capabilities/default.json` grants only `core:event:allow-listen`, `core:event:allow-unlisten`
and `core:app:allow-version`. The frontend uses invoke (always allowed for app commands), event
listening and the app version; everything else (network, keychain, files, dialogs, opener, autostart)
runs in Rust.

## Sources

Not machine-verified: the Apple Developer pages are client-rendered and could not be fetched as text, so
statements based on them (entitlement names, usage-description keys, Settings URLs) come from the
documentation as known and from the Tauri/Apple tooling, and must be confirmed in review.

- Apple HIG, Privacy: https://developer.apple.com/design/human-interface-guidelines/privacy
- Apple, App Sandbox entitlements and `NSLocalNetworkUsageDescription`: https://developer.apple.com/documentation/bundleresources/information-property-list/nslocalnetworkusagedescription
- Apple, security-scoped bookmarks: https://developer.apple.com/documentation/foundation/nsurl/bookmark-creation-options
- Apple, `SMAppService`: https://developer.apple.com/documentation/servicemanagement/smappservice
- Microsoft Learn, app capability declarations: https://learn.microsoft.com/windows/uwp/packaging/app-capability-declarations
- Microsoft Learn, `windows.startupTask`: https://learn.microsoft.com/uwp/schemas/appxpackage/uapmanifestschema/element-uap5-startuptask
- Apple TN3137, On Mac keychain APIs and implementations: https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains
- Apple, Sharing access to keychain items among a collection of apps: https://developer.apple.com/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps
- Apple TN3125, Inside Code Signing: Provisioning Profiles: https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles
- Apple, `kSecUseDataProtectionKeychain` (also `errSecMissingEntitlement` -34018 in `SecBase.h`): https://developer.apple.com/documentation/security/ksecusedataprotectionkeychain
- Apple, Code Signing Guide, designated requirements: https://developer.apple.com/library/archive/documentation/Security/Conceptual/CodeSigningGuide/RequirementLang/RequirementLang.html
- Apple TN2206, macOS Code Signing In Depth: https://developer.apple.com/library/archive/technotes/tn2206/_index.html
- Apple Platform Security, Keychain data protection: https://support.apple.com/guide/security/keychain-data-protection-secb0694df1a/web
- Apple Support, Restore your Mac from a backup (Time Machine): https://support.apple.com/en-us/102307
- Apple Support, Transfer to a new Mac with Migration Assistant: https://support.apple.com/en-us/102613
- Apple, Developer ID (certificate renewal keeps the team): https://developer.apple.com/developer-id/
- Apple, `SecKeychainSetUserInteractionAllowed`: https://developer.apple.com/documentation/security/1393270-seckeychainsetuserinteractionall
- Microsoft Learn, Credential Manager / `CredRead`: https://learn.microsoft.com/windows/win32/api/wincred/nf-wincred-credreadw
- Microsoft Learn, Credentials Management: https://learn.microsoft.com/windows/win32/secauthn/credentials-management
- Microsoft Learn, launch Settings with `ms-settings:`: https://learn.microsoft.com/windows/apps/develop/launch/launch-settings-app

## Verified and open

Verified on the Mac: plist lint (`plutil -lint`), Rust and frontend unit tests for the state-to-behaviour
mapping, clippy, typecheck, lint.

The keychain sources TN3137, TN3125, "Sharing access to keychain items" and
`kSecUseDataProtectionKeychain` were fetched as text through the Apple documentation JSON. The
non-interactive read was run against the real keychain under a test service
(`keyring_roundtrip`, ignored by default).

Two consecutively signed builds (2026-11-09, Darwin 27): a probe binary on `crates/core`
(`KeyringStore`, own test service) was built three times with a code change in between, each with a
new cdhash, and signed with the Developer ID certificate, hardened runtime and a fixed identifier.
Build 1 stored the item; builds 2 and 3 read it in the background without a dialog (`available`).
The same code signed ad hoc read `accessNeeded` without a dialog (raw status -25293, see above).
The test item was deleted afterwards.

Open:

- Keychain (#126): the cross-build read without prompt, the migration of a real old item and the
  App Store build's keychain run (TestFlight) are unverified.
- Keychain: no real prompt or "Don't Allow" click (needs a human at the dialog), no App Store build,
  no restored backup; Windows Credential Manager is from the documentation only.

- Sandbox: the store build ran ad hoc signed with `Entitlements.appstore.plist` (2026-11-10);
  notarized, TestFlight and MSIX runs did not happen.
- Windows is not verified on a Windows host (test machine only).
- Agent skill folder access uses persistent security-scoped bookmarks through the scoped-folder
  crate. Per-target restore, stale grants and denied access still need a native store-build run.
- `SMAppService` autostart in the store build and the MSIX `StartupTask` are implemented (#75) but
  not yet exercised on a signed build; the direct build's `SMAppService.mainApp` see #1250.
- Windows has no notification probe (`ToastNotifier.Setting`); the general hint stays there.
- The skill catalog reads package state within the selected folder grant; without access it reports
  an unavailable state. Store compilation passes, but this flow has not been exercised in a store build.
- The MSIX manifest is a template with placeholders (identity, publisher) for the Store account values.

## Forge token scopes (#189)

Gitoodo no longer reads or marks forge notifications, so the token wizard and the permission
check ask for no notification scopes. GitHub needs `repo` (or `public_repo`) and `read:user`;
Gitea `read:user`, `read:repository` and `read:issue` (plus `write:issue` to answer); GitLab
`read_api` (plus `api` to answer). Existing tokens that still carry notification scopes keep
working; the extra scopes are ignored.

## Agent skills

Gitoodo keeps its skills current in every assistant's skill folder on its own, without a choice per
assistant: `~/.claude/skills`, `~/.agents/skills` (the shared folder Codex reads) and
`~/.gemini/skills`. It writes the bundled question-format skill (`gitoodo-questions`) and, when
Agent Desktop is installed, the skills of exactly that Agent Desktop version, at app start, once a
day and after every install or update. Each copy carries Gitoodo's manifest
(`.gitoodo-package.json`); a folder of the same name without it is the user's own and stays
untouched (Settings → AI agents → Skills shows it as "own version"). An earlier link from Claude
Code's folder to the shared copy becomes a real copy. The retired computer-use package
(`lan-computer-use`) is removed where it is Gitoodo's unchanged copy.

The macOS store build asks once for access to each of these folders (`with_access` bookmarks,
explained first) and installs only the question-format skill; it cannot run npm or reach other
computers, so Agent Desktop is a feature of the direct builds.

## Agent Desktop (desktop control)

Workers check native apps with [Agent Desktop](https://github.com/vercel-labs/agent-desktop), the
npm package `agent-desktop` (Apache License 2.0, by Vercel Labs; Gitoodo ships none of its code and
installs it from npm). It reads and operates desktop apps through the system's accessibility
interfaces. Workers operate every user interface with it first, the browser included; a browser
extension of the coding agent is used only when it is connected and fits, and a missing one never
stops a worker ([dispatcher](orchestrator/dispatcher.md#test-desktop-for-desktop-checks-986-995)).

Install and updates (direct builds; not in the store and test access builds):

- Settings → AI agents → Skills (and the onboarding) install it on this computer with one button.
  Gitoodo downloads a private Node.js runtime from `nodejs.org`, installs the package with npm into
  `~/.local/share/gitoodo/assistants` and writes the launcher `~/.local/bin/agent-desktop` (marked
  "Managed by Gitoodo"; a launcher of the user's own is backed up first). Worker computers get the
  same through Settings → Hosts → Install (`crates/core/src/worker_setup.rs`).
- At app start and once a day the app asks the npm registry for the newest version
  (`registry.npmjs.org/agent-desktop/latest`) and updates Agent Desktop and its skills in the
  background, here and on every configured worker computer that is online. A failure stays
  visible: on the skills page for this computer, on the computer's card in Settings → Hosts for a
  worker computer (`desktop-rollout.json` in the state folder holds the last result per computer).
  A failed run is retried after a day; a computer whose only open point is a permission waits for
  the person there instead (and for the next Agent Desktop version).

Permissions:

- macOS: desktop control needs **Accessibility** and **Screen Recording**. macOS grants them to
  the _responsible process_, and workers run under the dispatcher's background service, so the
  grants belong to **Gitoodo Service** (`de.gitoodo.app.service`, the helper inside the app), not to
  the Gitoodo app and not to a terminal (#1449). The app therefore never reads its own grants: it
  starts the service's program as a one-shot job in the signed-in session (`gitoodo
desktop-access`), which reads them as the workers see them and records the result in
  `desktop-access.json` in the state folder (with the program's code requirement, see below).
- Requesting (#1450): the skills page, the onboarding's desktop step and "Asked of me" show one
  "Request permission" button per missing permission. It runs `gitoodo desktop-access --request`
  in the same job, so the system's own dialog names Gitoodo Service, then opens exactly the
  matching System Settings pane (`Privacy_Accessibility`, `Privacy_ScreenCapture`) if the
  permission is still missing. The page rechecks every few seconds for two minutes and when the
  window gets focus again, so a grant shows without a restart. Nobody has to find the program in
  System Settings or add it by hand.
- Denials are fed back (#1451): when Agent Desktop refuses a worker's command (`PERM_DENIED`),
  `gitoodo desktop` records the denial, the worker gets a short "go on without the desktop" line
  instead of instructions, and `gitoodo desktop-turn` answers `PERMISSION` for that machine. The
  dispatcher rechecks every five minutes and holds new desktop-needing work while every desktop it
  could use lacks a permission; work without the desktop goes on, and the hold ends by itself with
  the grant.
- Stale grants after updates (#1452): macOS ties a grant to the program's code requirement
  (identifier and team). A Developer ID build keeps it across updates and reinstalls; a build with
  another signature (ad hoc, another team) is a new program to macOS and the old entry no longer
  applies, although System Settings still shows it switched on. Gitoodo notices that the
  requirement changed while the permission went missing and says so ("granted for an earlier
  build"); requesting again first removes the outdated entry (`tccutil reset <service>
de.gitoodo.app.service`, only for Gitoodo Service) so the system asks afresh.
- Worker Macs: their card in Settings → Worker machines and "Asked of me" show the same state;
  "Request" runs `agent-desktop permissions --request` there over SSH, then the guide, so the
  person at that Mac confirms the system's dialog. Workers there run under the satellite service.
  Its program, the uploaded CLI (`~/.local/bin/gitoodo`), changes with every update and, by
  source, its signature too (a copy of the app's build, a release, a build made on that machine),
  and a grant bound to one signature silently ends with the next while System Settings still
  shows it switched on; `tccutil` cannot remove the entry of a bare program (#1657). So the
  service starts through a fixed starter, **Gitoodo Service**: a frozen copy of the program in
  `~/Library/Application Support/de.gitoodo.app/service/<hash>/Gitoodo Service` that only runs
  `launch -- ~/.local/bin/gitoodo satellite`. It starts the installed program as its child, so
  macOS files the grants under the starter, and the starter never changes with updates: one
  grant there holds across all of them. It is made once (again only when it is missing, then in
  a new folder with a clean entry in System Settings); a service from before switches to it on
  its next idle restart, for example after an update. Checks and requests on such a Mac run
  through the starter too (the program of `satellite.plist` in the state folder while launchd
  knows the job), and `desktop-access.json` there names it. A grant made earlier for
  `gitoodo` or for the app's Gitoodo Service does not reach those workers.
- Asking by itself (#1657): every 15 minutes the app reads the grants again on each worker
  computer with Agent Desktop set up, so a grant ends the hold without anyone pressing a button,
  and a missing one is noticed even when only the workers there were refused. While one is
  missing on a Mac, it asks the system there by itself, at most every six hours: the system's
  dialog and the matching place in System Settings (with the guide) open on that Mac. Granting
  stays with the person at that Mac; macOS lets nobody else do it.
- Explained on the worker Mac first (#1487): a request from the other computer (the button or
  the six-hourly one) no longer leaves the person at the worker Mac alone with the system's
  dialog. `gitoodo desktop permissions --request` there first reads the grants and, while
  Accessibility or Screen Recording is missing, shows a window of its own in the desktop session
  (`crates/core/src/desktop_explain.rs`, an `osascript` dialog whose texts go in as arguments, in
  the Mac's system language, one of the six app languages, else English, Arabic right to left;
  with Gitoodo's icon when the app is installed there, else the caution icon): what desktop checks
  are, each missing permission with what it is for and its place in System Settings › Privacy &
  Security, and the entry to switch on (the name System Settings lists, "Gitoodo Service").
  "Open System Settings" lets the system ask and opens the pane of the first missing permission;
  "Later", Escape or no answer within two minutes asks nothing and only reports the state, and
  the guide that follows from the other computer (`permissions --guide`) keeps System Settings
  closed for ten minutes (`desktop-explained.json` in the state folder holds the last answer,
  logged as `desktop_access.explained`/`desktop_access.guide_held`). The next request by itself
  comes after six hours as before.
- Checklist before the first request (#1487): the last step of "Add worker machine" lists what a
  Mac needs for desktop tests (Accessibility, Screen Recording, each with what it is for, and how
  the person there grants them) or, for Windows, the signed-in, unlocked session; nothing for
  Linux.
- Store builds: no desktop control, so neither checks nor requests run (sandbox, see
  [store](store.md)).
- Windows: no grants. Agent Desktop works in the interactive session, so someone must be signed
  in and the session unlocked (permission `interactive_session`); a locked or signed-out
  computer shows that on its card. Elevated windows and UAC prompts cannot be operated.
- Windows session self-check: from SSH, commands reach the session through a scheduled task.
  Before every `gitoodo desktop status` there, and whenever a command finds no session, the
  computer starts a trivial task in the session (20 s at most). When none answers it ends
  Gitoodo's own stuck helpers (its `gitoodo-desktop-*` PowerShell and the programs they started)
  and its leftover `gitoodo-desktop-*` tasks, never anything else, and checks again; it never
  signs anyone out and never restarts. A session that still starts nothing is `session_stuck`.
  Either fault holds desktop work for that computer (the issue waits and starts by itself), the
  main machine checks it again every two minutes, and "Asked of me" shows one card with the steps
  for the person there (sign in or unlock; or sign out and in, then restart) and "Check again".
  The card goes once a check passes. Workers report the fault as `DESKTOP_DOWN` and hand the
  issue back (`gitoodo worker needs --desktop`); they never ask about it.
- Installing grants nothing; the operating system asks only through these steps.

Which desktops workers may use (#995):

- Every machine has its own "Desktop tests" setting on its card in Settings → Worker and test machines:
  not allowed, when nobody worked there for 1, 2 (default), 5, 10 or 30 minutes, or any time
  (for a dedicated test machine). Every machine whose Agent Desktop is ready and whose setting is
  not "not allowed" is a test desktop for its system, so workers check a cross-platform app on
  each system it targets. A machine that still waits for a permission is offered to workers with
  that note; they do other work there and never ask about it (Gitoodo asks the person itself).
- Workers on this computer reach every such desktop (others over SSH); a worker running on a
  worker computer reaches only that computer's own desktop.
- "When nobody worked there" is measured on the machine itself: on macOS from the system's input
  idle time, on Windows in the signed-in session. On Linux, and on a Windows computer without a
  signed-in session, the idle time is unknown and only the one-session-at-a-time rule applies.
