import type { SiteCopy } from "./types";

export const en: SiteCopy = {
  meta: {
    title: "Gitoodo – AI coding agents work through your issues (open source)",
    description:
      "Open-source orchestrator for macOS and Windows: AI coding agents work through your issues and merge after the required checks. Forgejo, Gitea, GitHub, GitLab.",
  },
  nav: {
    label: "Main navigation",
    skip: "Skip to content",
    menu: "Menu",
    how: "How it works",
    features: "Features",
    faq: "FAQ",
    download: "Install",
    theme: {
      system: "System",
      light: "Light",
      dark: "Dark",
      switch: "Theme: {current}, switch to {next}",
    },
  },
  cta: {
    mac: "Download for macOS",
    windows: "Download for Windows",
    other: "All downloads and systems",
    github: "Source on GitHub",
    note: "Free · Open source (MIT) · macOS (Apple silicon) and Windows 10/11",
    meta: "Version {version} · {size}",
    unsigned:
      "The installer is not signed yet, so Windows may warn: choose “More info”, then “Run anyway”.",
    windowsRemove:
      "Removing it under Settings → Apps keeps a background service you set up, settings and tokens; the uninstall line in Getting started removes everything.",
    share: "Send me the link",
    shareSubject: "Gitoodo for the desktop",
    shareText: "Gitoodo: coding agents work through your issues, all the way to the merge.",
    install: {
      title: "Or install it from the terminal",
      tabs: "Install command for",
      mac: "macOS · Terminal",
      windows: "Windows · PowerShell",
      copy: "Copy",
      copied: "Copied",
      copyFailed: "Could not copy. Select the command and copy it yourself.",
      what: "What does it do?",
      checks: "Checks the SHA-256 checksum and the signature before it installs.",
      windowsUnsigned:
        "The PowerShell command follows once the Windows installer is signed. Until then, download the Windows setup instead.",
    },
  },
  hero: {
    eyebrow: "Open-source orchestrator for AI coding agents",
    headline: "Coding agents work through your issues, all the way to the merge.",
    sub: "Gitoodo starts your coding agents on ready issues and merges once the checks your repo requires pass. You use the sign-in you already have and answer follow-up questions as cards in the app.",
    worksWithLabel: "Works with",
    videoLabel:
      "Video without sound: an issue becomes ready, an agent picks it up, asks a question, gets the answer, and the pull request is merged.",
    videoPlay: "Play video",
    videoPause: "Pause video",
  },
  showcase: {
    label: "Views of the app",
    tabs: [
      {
        id: "orchestrate",
        tab: "Flow",
        alt: "",
        caption: "From a ready issue to the merge, as a short video without sound.",
      },
      {
        id: "overview",
        tab: "Overview",
        alt: "The overview: the week's merges, closed issues and answers, the use of the worker slots and the activity of recent weeks.",
        caption:
          "The overview shows your week in numbers: merges, answers, worker use and activity.",
      },
      {
        id: "chat",
        tab: "Chat",
        alt: "The orchestrator chat with a proposal card waiting for “Apply”.",
        caption: "The chat proposes changes. Nothing is written until you click “Apply”.",
      },
      {
        id: "board",
        tab: "All repos",
        alt: "“All repos” → Issues: the open issues of every repo with status, dependencies and pull requests.",
        caption: "“All repos” reads the state from your issues and labels.",
      },
      {
        id: "release",
        tab: "Releases",
        alt: "The release view: for each repository the next release with its progress, later releases and the issues without a release.",
        caption:
          "Releases are milestones on your forge. The autopilot works through the next one first.",
      },
      {
        id: "questions",
        tab: "Asked of me",
        alt: "“Asked of me”: open agent questions with deadline and repo.",
        caption: "Every open question from an agent, with deadline and repo.",
      },
      {
        id: "steer",
        tab: "Sessions",
        alt: "The sessions under “All repos”: every running agent as a tile with live terminal, pause, restart and cancel.",
        caption:
          "Every running session as a tile: watch, type into the terminal, instruct, pause or restart.",
      },
    ],
  },
  stage: {
    label: "A project on its way to release",
    release: "Next release",
    steps: [
      {
        title: "Project",
        text: "You describe in the chat what you want to build, or let the AI interview you about it.",
      },
      {
        title: "Issues",
        text: "It becomes issues with dependencies and priorities, planned into the next release.",
      },
      {
        title: "Triage",
        text: "The smallest model sets type, priority and size where nobody has yet.",
      },
      { title: "Ready", text: "#41 was blocked by #38. Once that is merged, it is ready." },
      {
        title: "Agent",
        text: "An agent works on the issue in its own working copy (a worktree) and opens the pull request.",
      },
      { title: "Merge", text: "Merged in your repo's style, worktree and branch are gone." },
    ],
  },
  features: {
    title: "Your issues set the work. You decide when questions come up.",
    intro:
      "Gitoodo keeps no ticket system of its own. What needs doing is in your issues, and that is where every result ends up too: as a pull request, a comment or a label.",
  },
  idea: {
    title: "In the chat you talk through what you want to build.",
    text: "In the chat, the coding agent you picked proposes issues, labels and comments as cards. Gitoodo writes a change to the forge only when you click “Apply”.",
    commands:
      "Type `/` for commands such as `/status` or `/pause`, `#` for issues and pull requests, `@` for repos and files. If something is off, `/doctor` checks accounts, services and agents in one list.",
    plan: "You break a larger project down together: it proposes every new issue as its own card, with title, text and labels. If an idea is still vague, the interview in the new-task dialog asks you a few rounds of questions and writes the description from your answers.",
    shotAlt: "The orchestrator chat with a proposal card waiting for “Apply”.",
  },
  forge: {
    title: "What comes next is already in your issues.",
    text: "Gitoodo reads labels, dependencies and priorities and works out which issue is ready. It reports cycles in the dependencies. When Gitoodo restarts, it reads the state from the forge again.",
    releases:
      "If you plan releases, Gitoodo takes on the issues of the next release first, along with their dependencies. Your releases stay milestones on your forge. When you close one, you review the plan; after your OK, Gitoodo writes the release notes, sets the tag and creates a draft release.",
    labels:
      "It maintains the status labels `ready`, `in-progress`, `in-review`, `blocked`, `needs-human` and `stalled` itself. A bar per repo shows how much of the next release is done.",
    shotAlt:
      "“All repos”: the open issues of every repo with status, dependencies and pull requests.",
  },
  flow: {
    title: "One agent per ready issue, all the way to the merge.",
    text: "You only step in when an agent asks or the Resolver cannot free a stuck issue. If one issue fails, the others keep going.",
    steps: [
      "An agent starts in its own worktree. Two agents never take the same issue.",
      "If an agent hangs or the checks fail, Gitoodo restarts it on the same branch.",
      "If an issue is still stuck after the restarts, or there is a merge conflict, the Resolver makes one attempt to fix the cause.",
      "The pull request is updated and merged in the style your repo allows: squash, merge, rebase or fast-forward.",
      "Then Gitoodo removes the worktree and the branch.",
    ],
    shotAlt: "The sessions: running agents per issue with pause, restart and terminal.",
  },
  steer: {
    text: "You can pause, restart or cancel any worker, boost an issue and pause a repo; ⌘⇧H stops everything. For every worker you can attach to the running terminal.",
    usage:
      "For Claude Code, Codex and Gemini CLI signed in with Google, Gitoodo shows how much of your subscription's quota is used. From 90 % (adjustable), it starts no new workers with that agent. If one of these agents runs on an API key, you set a monthly budget and see the estimated cost against it; stopping is then up to you.",
    terminal:
      "⌘⇧A opens an agent session of your own inside the app, in the working copy or in a fresh worktree, or a terminal without an agent.",
  },
  questions: {
    title: "When the agent needs a decision, it asks you.",
    text: "Questions appear as a card in Gitoodo and as a comment on the issue. The agent's recommendation is preselected; you answer with one click on the card or right on the issue.",
    details:
      "The tray counter shows what waits for you: questions, approvals and stuck issues. With “Discuss with AI”, Gitoodo drafts an answer that only goes to the issue after your OK.",
    shotAlt: "A question card with two options, the agent's recommendation preselected.",
  },
  more: {
    title: "What helps day to day",
    intro:
      "Setting up repos, handing questions on, letting more machines join in: things that would otherwise be manual work or a script of your own.",
    items: [
      {
        id: "agents",
        title: "The agent of your choice, local too",
        text: "Pick an agent and a model each for the chat, triage and workers. OpenCode and Pi also run local models, and ACP brings in more agents.",
      },
      {
        id: "forward",
        title: "Questions to the right person",
        text: "Hand a question to someone you trust, or let rules per repo send it straight there by label. Over Slack, Teams or Matrix, whoever is asked gets mentioned.",
        alt: "The Forward dialog with a person being picked.",
      },
      {
        id: "merge",
        title: "Your merge style",
        text: "Squash, merge, rebase or fast-forward, for all repos or per repo. Gitoodo keeps the branch up to date before the merge.",
        alt: "The merge style setting with its four options.",
      },
      {
        id: "setup",
        title: "Ready to go without a script",
        text: "Onboarding checks that your agent is signed in, connects the account and switches on the orchestrator for the repos you pick. The setup assistant creates missing labels, shows missing repo settings and moves old labels over only after a preview.",
        alt: "The setup assistant with a checklist for one repo.",
      },
      {
        id: "accounts",
        title: "Several accounts, tokens in the keychain",
        text: "Several accounts per forge, self-hosted too. The token assistant lists exactly the scopes the mode needs. When the system asks for approval, Gitoodo shows “Allow access”.",
        alt: "The account list with two forges and the token assistant.",
      },
      {
        id: "memory",
        title: "One memory across all repos",
        text: "What keeps coming up, such as how you want something solved, Gitoodo remembers as a short entry and passes it on to the workers it fits. Suggestions from workers only count after your OK.",
      },
      {
        id: "intake",
        title: "Outside contributions in one batch",
        text: "Gitoodo collects issues from outside contributors for approval, yes or no per item. Issues from trusted authors with a description count as ready straight away; a no closes the issue.",
      },
      {
        id: "hosts",
        title: "Your second machine joins in",
        text: "Workers also run over SSH on other Macs, PCs or Linux machines. Gitoodo checks the host key, and the forge tokens stay on the main machine.",
      },
      {
        id: "automations",
        title: "Work that starts by itself",
        text: "Automations run a prompt on a schedule or on an event. On top come nine built-in rules per repo, each one can be switched off.",
      },
      {
        id: "reviews",
        title: "Review comments go to the agent",
        text: "When a trusted reviewer asks for changes on the pull request, the worker restarts on the same branch and works through every point. After three rounds, Gitoodo asks you.",
      },
      {
        id: "phone",
        title: "Answer questions from your phone",
        text: "The Gitoodo app for iPhone and Android, paired once with a QR code, shows “Asked of me”, answers cards, switches the autopilot per repo and notifies you of new questions. End-to-end encrypted to your own computer, off by default.",
      },
      {
        id: "halt",
        title: "Stop everything in one move",
        text: "⌘⇧H stops every worker, and Gitoodo writes nothing more to the forge. Resume brings back each repo as it was.",
      },
    ],
  },
  versus: {
    title: "What Gitoodo takes off your hands",
    intro:
      "Compared with an agent you start yourself in the terminal, and with the issue tracker on its own.",
    feature: "Task",
    self: "Starting the agent yourself",
    tracker: "Issue tracker alone",
    yes: "Yes",
    no: "No",
    rows: [
      {
        label: "An agent starts for every ready issue",
        self: "One by one, by hand",
        tracker: "",
      },
      {
        label: "The next issue follows from dependencies, priority and the release plan",
        self: "",
        tracker: "You sort it yourself",
      },
      {
        label: "Agent questions reach you as a card with a recommendation",
        self: "Only in the open terminal",
        tracker: "As a comment",
      },
      {
        label: "Its own worktree per issue, cleaned up afterwards",
        self: "By hand",
        tracker: "",
      },
      {
        label: "Merged in the style your repo allows",
        self: "By hand",
        tracker: "By hand",
      },
      {
        label: "Merged only after required checks and reviews",
        self: "By hand",
        tracker: "By hand",
      },
      {
        label: "The state lives in your issues",
        self: "",
        tracker: "Yes",
      },
    ],
  },
  privacy: {
    appLink: "App privacy",
  },
  contact: {
    launcher: "Write to Silvio and Maik",
    greetingTitle: "Hi there!",
    greetingText:
      "Questions about Gitoodo, or found something that doesn't work? Write to us right here.",
    greetingFrom: "Silvio and Maik, who build Gitoodo",
    greetingDismiss: "Close greeting",
    title: "Write to us",
    intro: "Your message reaches us by email and is not published.",
    close: "Close",
    category: "What is it about?",
    categories: { problem: "Problem", idea: "Idea", other: "Other" },
    message: "Message",
    messageHint: "Please leave out tokens and credentials.",
    email: "Email for a reply (optional)",
    emailHint: "Without an address we cannot reply.",
    privacy:
      "We send your message, the category, your address if given, and this page's language and path.",
    privacyLink: "Privacy",
    send: "Send",
    again: "New message",
    noScript: "Without JavaScript, reach us by email:",
    mailFallback: "You can also reach us by email:",
    status: {
      sending: "Sending …",
      sent: "Thanks, your message has arrived. Reference: {reference}",
      sentNoReference: "Thanks, your message has arrived.",
      invalidMessage: "Write a few words first.",
      invalidEmail: "Please enter a valid email address or leave the field empty.",
      rateLimited: "Too many messages just now. Try again in {time}; your text stays here.",
      rejected: "The message was not accepted. Check the fields and send it again.",
      tooLong: "The message is too long. Please shorten it.",
      unavailable: "Sending does not work right now. Your text stays here; try again in {time}.",
      unreachable: "Sending is not possible from here right now. Your text stays here.",
    },
  },
  legal: {
    title: "Privacy: website and phone app",
    description:
      "What data the Gitoodo website and phone app process: hosting, downloads, the contact form, cookieless self-hosted statistics with Matomo, and a phone app without account or tracking.",
    back: "← Back to the home page",
    intro:
      "This page describes what data is processed when you visit the Gitoodo website and when you use the phone app. The desktop app has its own document, see below. The German version of this page is the binding one.",
    controllerTitle: "Controller",
    controllerText: "The controller responsible for this website and the phone app is:",
    hostingTitle: "Hosting",
    hostingText:
      "The website is static and served by GitHub Pages, a service of GitHub Inc. (USA). When you load a page, GitHub processes the access data this technically requires: IP address, time, requested address and browser identifier. Legal basis is Art. 6(1)(f) GDPR (legitimate interest in a reachable website). Transfers to the USA are covered by the EU-U.S. Data Privacy Framework and standard contractual clauses (Art. 46(2)(c) GDPR). Fonts, images and scripts are served by this website itself; no CDN is used.",
    releasesTitle: "Downloads",
    releasesText:
      "The download buttons lead to the installers on GitHub (`github.com`). Only when you click one does your browser fetch the file from GitHub; GitHub then receives your IP address and browser identifier. The legal basis is Art. 6(1)(f) GDPR. The page itself asks GitHub for nothing when it loads.",
    analyticsTitle: "Statistics with Matomo",
    analyticsWhat:
      "To understand who visits the website and what helps them, we use the open-source software Matomo. It records the IP address shortened by two bytes, browser, operating system, device type, screen resolution and browser language, the country and region derived from them, the page you came from, campaign details in the link (such as `utm_campaign`), and the pages you visit with language, time and duration. It also records events without any content: clicks on download, source code, support and other buttons, a change of language, which sections came into view, which FAQ entries were opened, whether the video was played, that a contact message was sent (its category only), and technical loading metrics (Core Web Vitals).",
    analyticsWhere:
      "Matomo runs on our own server (`matomo.silvio-und-maik.de`) at netcup GmbH in Germany. The data is not passed on to third parties. There is no profiling and no cross-device tracking; it is only evaluated in aggregate.",
    analyticsCookies:
      "Matomo sets no cookies here and reads nothing from your device. Therefore no consent is required under § 25 TDDDG and there is no cookie banner. Legal basis is Art. 6(1)(f) GDPR, our legitimate interest in developing the website and the app as needed. Matomo does not evaluate your browser's Do Not Track setting; you can object using the field below.",
    analyticsRetention:
      "Raw data is deleted after 180 days. After that only aggregated reports without personal data remain.",
    analyticsOptOut:
      "You can object to this at any time (Art. 21 GDPR) by unticking the box in the following field. For the objection to work, Matomo stores the cookie `mtm_consent_removed` for this website in your browser. If you delete it, you are counted again.",
    analyticsOptOutFallback:
      "The opt-out field could not load, for example because JavaScript or Matomo's address is blocked. As long as that is the case, nothing is recorded either. You can also object by email.",
    storageTitle: "Browser storage",
    storageText:
      "If you choose a language (in the header or at the bottom of the page), the website remembers that choice in your browser's local storage (`gitoodo.site.language`), so the home page opens in that language next time. The entry never leaves your device and is needed for this function (§ 25(2) no. 2 TDDDG). The contact form stores nothing in your browser except a note that you have seen or closed the greeting next to the contact button (`gitoodo.site.contact.greeted`), so it does not come back on every visit. Your draft only lives while the page is open. If you choose “Light” or “Dark” in the header, the website remembers it under `gitoodo-theme`, so the page looks that way on your next visit; “System” removes the entry. It never leaves your device either and serves only this function.",
    contactTitle: "Contact form",
    contactText:
      "The round button at the bottom of the page lets you write to us. Only when you press “Send” does your browser send your message, the chosen category, your email address if you give one, and the page's language and path to our relay (`relay.silvio-und-maik.de`). The legal basis is Art. 6(1)(b) and (f) GDPR: handling your request.",
    contactPath:
      "The relay runs at netcup GmbH in Germany behind Cloudflare (traffic passes Cloudflare's network) and forwards the message by email through its mail provider to our mailbox; your address becomes the reply address. The relay does not store the content. To block abuse it counts requests per hashed IP address for one hour, and it logs only the sender ID, time, reference, result, size and a hash of your IP address with a salt that changes daily; this log is deleted after 14 days. The email stays in our mailbox until the matter is handled.",
    appTitle: "The app",
    appText:
      "The desktop app is separate from this website. It needs no account, its tokens stay in the system keychain, and it sends anonymous usage statistics without cookies to our own server in the EU: on by default, never with repo names, contents or tokens, and switchable off at any time, already during onboarding or in Settings → General. The details are in the app's privacy document.",
    phoneTitle: "The phone app",
    phoneText: [
      "Gitoodo's phone app for iPhone and Android (`de.gitoodo.app.mobile`) shows you the questions of your own Gitoodo desktop app and sends your answers back to it. It needs no account and contains no statistics, no advertising and no tracking; what the scanner on Android reports to Google is described below.",
      "You pair the app once by scanning the QR code your desktop app shows; without a camera you can type in the address shown below it instead. The app exchanges questions and answers with that computer over your local network: it accepts only local network addresses, never goes through a proxy, and every request is end-to-end encrypted (X25519, HKDF-SHA256, ChaCha20-Poly1305). Anyone listening on the network sees only ciphertext. The system asks once for access to the local network. What travels is the questions your computer lists under “Questions for me” (with account, repository, number, title and content), your answers, comments and actions, the list of your repositories with the autopilot's state and their running sessions, and a rough device name such as “iPhone · App” under which your computer lists the phone. The desktop app posts your answers as comments under your account on your forge, whose privacy policy applies there.",
      "On the phone the app keeps only three things. The pairing (the computer's address and name, a device ID and the key) sits in the system's secure store: the iOS keychain, not synced, or on Android encrypted with a key from the Android Keystore. The file `seen.json` in the app's data folder records, for the items it has already shown you, only account, repository, number and when the wait began, so no question is announced twice; it holds no titles or content. And the app view's storage notes whether you turned notifications on or put them off for later (`gitoodo.mobile.notify`). Questions and answers are only displayed; the app does not keep them.",
      "The app uses the camera only to scan the pairing code, and only after you allow it. The images are analysed on the device and neither stored nor sent. On iOS the system itself reads the code. On Android, Google ML Kit does this through Google Play services; according to Google (developers.google.com/ml-kit/android-data-disclosure), ML Kit sends device and app information, device or installation identifiers, performance metrics and error codes to Google over an encrypted connection for diagnostics and usage analytics. The legal basis is Art. 6(1)(f) GDPR (our legitimate interest in a reliable scanner). If you would rather not use the camera, type in the address.",
      "Notifications stay off until you turn them on in the app and the system agrees. While the system lets the app run in the background, it checks with your paired computer every 15 seconds and removes notifications for resolved items. If the computer lacks push support, the app uses these checks to notify you locally about new questions and approval requests. If the computer supports push, your phone registers its device token with the push relay and gives it to your paired computer. The computer sends notifications through the relay to Apple Push Notification service (APNs) on iOS or Firebase Cloud Messaging (FCM) on Android. FCM uses an installation ID. The relay processes the token for delivery and then discards it. If you include question details, your computer encrypts them for your phone. The relay sees only ciphertext for those details and cannot read the question text. Your system settings control what appears on the lock screen. Vibration and sounds as feedback are produced locally on the phone.",
      "You get the app from Apple's App Store or from Google Play. What arises there when you download it (account, purchase, installation) is processed by Apple or Google as controllers in their own right under their own privacy policies. If you share crash reports with developers in your system settings, the stores may pass these reports on to us.",
      "“Unpair on this phone” deletes the pairing on the phone; “Unpair” in the desktop app's settings makes it invalid on the computer. Uninstalling deletes the app's data; on iOS the keychain entry can outlast an uninstall, so unpair first.",
    ],
    rightsTitle: "Your rights",
    rightsText:
      "You have the right to access, rectification, erasure, restriction of processing, data portability and to object. You can also lodge a complaint with a data protection supervisory authority. An email to the address above is enough for any request.",
    imprint: "Imprint",
    updated: "Last updated: November 2026",
  },
  faq: {
    title: "Frequently asked questions",
    items: [
      {
        q: "What does Gitoodo add on top of my coding CLI?",
        a: "Everything around the agent: Gitoodo starts it on ready issues, respects dependencies and releases, gives every issue its own worktree, collects questions as cards, restarts runs that hang and merges after the required checks and reviews. Issues, pull requests and results stay on your forge.",
      },
      {
        q: "What does Gitoodo cost?",
        a: "The app costs nothing: it is under the MIT licence, and everything this page describes is included. Workers run on the access to your coding agent that you already have; supporting Gitoodo is voluntary.",
      },
      {
        q: "Which plan do I need? Do I need an API key?",
        a: "No particular one: Gitoodo starts your agent's command line with the sign-in that already works for you, whether that is a subscription, an API key in the agent's own sign-in or a local model through OpenCode or Pi. Gitoodo itself never asks for an API key. Onboarding checks beforehand that the agent is installed and signed in.",
      },
      {
        q: "How much of my agent's quota do the workers use?",
        a: "As much as any session you start yourself, because they run on the same access. By default at most two workers run at once. For Claude Code, Codex and Gemini CLI signed in with Google, Gitoodo starts no new worker once 90 % of the quota is used; running ones carry on. For agents on an API key you set a monthly budget. You can change all of this in the settings.",
      },
      {
        q: "Which coding agents can I use?",
        a: "Claude Code, Codex, Gemini CLI, OpenCode, Pi and any agent that speaks ACP; local models too, through OpenCode and Pi. All of them except Pi can run the orchestrator chat. In the settings you pick the agent and the model for each step.",
      },
      {
        q: "Is auto-merge safe? Who checks the code?",
        a: "Your repository sets the merge requirements: Gitoodo waits for the required checks and reviews. Without CI, Gitoodo merges after a three-minute wait by default, so set up CI first. You can hold or veto any pull request and pause one repository or everything. Issues from people you don't trust start a worker only after your approval. If an issue gets stuck, on a merge conflict for example, the Resolver tries to free it first, otherwise it reaches you as a question; the others keep going.",
      },
      {
        q: "What can a worker do on my machine?",
        a: "By default a worker runs without permission prompts, because nobody sits there to answer them; in return, only text from people you trust reaches it. For repositories where more is at stake, public ones for example, switch on “Workers with permission checks”: then the agent's own permission checks and sandbox apply. OpenCode and Pi workers only run in repositories without permission checks.",
      },
      {
        q: "Does it work with an agent I start myself?",
        a: "Yes. Copy the instructions from the skill into your repo's instruction file, such as `AGENTS.md`. That agent then asks in the question format too, and Gitoodo shows its question as a card. The skill and the question format are linked at the bottom of the page.",
      },
      {
        q: "Do I have to write every issue myself?",
        a: "No. Write issues yourself on your forge or in a repository's view, or describe in the chat what you want to build: it proposes every issue as its own card and creates it once you click “Apply”. Either way, an agent picks the issue up as soon as it is ready. Agents can also propose follow-up issues for work they find along the way; those join the queue too, or wait for your approval if you switch that on for the repository.",
      },
      {
        q: "Where do Gitoodo and my agents run?",
        a: "Gitoodo starts the agents on your machines; whether the model behind them runs locally or at the provider depends on your agent's sign-in. The state lives in your forge, you need no Gitoodo account, and your tokens stay in the system keychain. The app sends anonymous usage statistics to our own server in the EU: on by default, no cookies, never with repo names, contents or tokens, and switchable off at any time.",
      },
      {
        q: "What happens to my work if Gitoodo goes away?",
        a: "It stays where it is. Issues, labels, pull requests and code live in your forge and your Git repositories, not in Gitoodo; the app reads its state from there on every start. The source code is under the MIT licence, and there is no account that could be closed.",
      },
      {
        q: "Which forges are supported?",
        a: "Forgejo, Gitea, GitHub and GitLab, self-hosted too and with several accounts.",
      },
      {
        q: "Which systems does Gitoodo run on?",
        a: "On macOS with Apple silicon and on Windows 10/11. Intel Macs are not supported. There is no Linux app yet. Linux machines can, however, join as workers over SSH or run the orchestrator headless as a server, set up from the command line; both with a self-built `gitoodo`. The app comes in six languages, Arabic right to left, light and dark, and can be operated entirely by keyboard.",
      },
      {
        q: "Is Gitoodo in the App Store or Microsoft Store?",
        a: "Not yet. A store version is prepared, but the store sandbox limits it to answering questions and showing what waits for you: starting agents and merging only work with the download from this page.",
      },
    ],
  },
  final: {
    title: "Give Gitoodo the next issue.",
    sub: "Free and open source, for macOS (Apple silicon) and Windows 10/11. Issues, pull requests and code stay on your forge.",
    version: "Version {version}",
    installLabel: "For developers: build it yourself",
    installNote:
      "You need Git, Rust (stable), Node.js (LTS) and the Tauri 2 prerequisites for your system. On Windows, run the `bash` line in Git Bash. The finished app lands in `target/release/bundle/`.",
    installLink: "Full build instructions",
  },
  soon: {
    nav: "Get notified",
    badge: "Coming soon",
    title: "The first release is on its way.",
    text: "Gitoodo is not released yet. The first version for macOS and Windows is being finished, and the source code goes public with it under the MIT licence. Leave your email address and we will write to you once when it is out.",
    notify: "Notify me at launch",
    message: "Please let me know when Gitoodo is released.",
    note: "Coming soon · Free · Open source (MIT) from the first release · macOS (Apple silicon) and Windows 10/11",
  },
  languageHint: {
    text: "This page is also available in English.",
    dismiss: "Close notice",
  },
  footer: {
    tagline:
      "Orchestrator for coding agents, steered through issues and pull requests in your forge.",
    product: "Product",
    docs: "Docs",
    community: "Community",
    legal: "Legal",
    changelog: "Changelog",
    issues: "Report a bug",
    discussions: "Discussions",
    guide: "Documentation",
    spec: "Question format",
    skill: "Agent skill",
    imprint: "Imprint",
    privacy: "Privacy",
    contact: "Contact",
    license: "MIT licence",
    trademarks:
      "GitHub, GitLab, Forgejo and Gitea and their logos are trademarks of their respective owners. They only show which forges Gitoodo works with and imply no endorsement. Forgejo logo: Caesar Schinas, {license}.",
    language: "Language",
    support: "Support us",
  },
};
