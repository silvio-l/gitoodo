import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** Full user control (#568) and the intake reason (#566): merge gates and the activity log. */
export const control = defineMessages({
  de: {
    mergeTitle: "Merge-Kontrolle",
    mergeSubtitle: "Pull Requests anhalten, ein Veto einlegen oder freigeben",
    mergeHint:
      "Halte einen Pull Request an oder lege ein Veto ein, bevor der Orchestrator ihn zusammenführt. Eine auf der Forge bereits eingeschaltete automatische Zusammenführung lässt sich von hier nicht zurücknehmen.",
    mergeNone: "Kein Pull Request ist angehalten.",
    gateHeld: "Angehalten",
    gateVetoed: "Veto",
    release: "Freigeben",
    releaseHint: "{repo} #{number} wieder zum Zusammenführen freigeben",
    hold: "Anhalten",
    veto: "Einspruch",
    holdHint: "Wartet, bis du freigibst",
    vetoHint: "Wird nicht zusammengeführt, der Orchestrator meldet es",
    repoLabel: "Repo",
    pullLabel: "Pull Request",
    pullInvalid: "Gib die Nummer des Pull Requests ein.",
    gateFailed: "Der Merge-Status ließ sich nicht setzen: {message}",
    inReviewGate: "Merge steuern",
    inReviewGateHint: "Pull Request zu #{number} anhalten oder ein Veto einlegen",
    rowPull: "PR #{number}",
    rowPullHint: "Pull Request #{number} auf der Forge öffnen",
    rowHoldHint: "Pull Request #{number} anhalten: wartet, bis du freigibst",
    rowVetoHint: "Einspruch gegen Pull Request #{number}: wird nicht zusammengeführt",
    rowAutoMerge: "Forge führt selbst zusammen, stoppen nur dort",
    rowAutoMergeHint:
      "Auf der Forge ist die automatische Zusammenführung eingeschaltet. Anhalten oder Einspruch stoppt sie nicht mehr; das geht nur, indem du sie auf der Forge ausschaltest oder den Pull Request schließt.",
    rowResourceWait: "Wartet auf {resource} bis {time}",
    rowResourceWaitHint:
      "Der Worker wartete auf eine belegte gemeinsame Ressource. Das Issue wartet außerhalb eines Laufs, ohne einen Platz zu belegen; danach macht ein Worker auf dem Branch weiter.",
    prWaitReviewSlot: "Wartet auf einen Platz für die Prüfung",
    prWaitReviewRunning: "Prüfung läuft",
    prWaitUpdateTurn: "Aktualisierung nach #{number}",
    prWaitUpdate: "Wartet auf seine Aktualisierung",
    prWaitHost: "Wartet auf den Rechner des Zweigs",
    prWaitApproval: "Wartet auf Freigabe",
    prWaitChecks: "Checks laufen",
    prWaitConflicts: "Konflikte mit dem Basiszweig",
    prWaitHint:
      "Darauf wartet die Zusammenführung von Pull Request #{number} gerade. Wartende Pull Requests gehen nach Priorität, Vorrang des Repositorys und Wartezeit, und ihre Prüfungen kommen vor neuer Arbeit.",
    activityTitle: "Aktivität",
    activityHint: "Jeder Schreibzugriff auf die Forge, neueste zuerst",
    activityAll: "Alle",
    activityFilter: "Nach Repository filtern",
    activityEmpty: "Noch keine Schreibzugriffe protokolliert.",
    activityLoading: "Protokoll wird geladen …",
    activityFailed: "Protokoll nicht lesbar: {message}",
    activityRefresh: "Aktualisieren",
    writeOk: "Erfolgreich",
    writeFailed: "Fehlgeschlagen",
    reasonTrusted: "Vertrauter Autor: ohne Freigabe bereit",
    reasonApproved: "Freigegeben",
    reasonUntrusted: "Wartet auf deine Freigabe",
    reasonUntrustedOpen: "Zur Freigabe",
    reasonUntrustedHint:
      "Der Autor ist für dieses Repo nicht als vertrauenswürdig hinterlegt; Gitoodo arbeitet erst nach deiner Freigabe daran.",
    reasonBacklog: "Bestand vor dem Einschalten: wartet auf Freigabe",
    reasonIncomplete: "Beschreibung zu knapp: Rückfrage gestellt",
    reasonUntrustedHintNamed:
      "{author} ist für dieses Repo nicht als vertrauenswürdig bekannt: ohne Schreibrechte und nicht unter deinen vertrauten Autoren. Gitoodo arbeitet erst nach deiner Freigabe daran.",
    reasonUntrustedHintDeleted:
      "Das Konto, das dieses Issue geschrieben hat, wurde gelöscht; wer es war, kann Gitoodo nicht mehr prüfen. Gitoodo arbeitet erst nach deiner Freigabe daran.",
    reasonFollowUp: "Vorschlag eines Workers: wartet auf deine Freigabe",
    reasonFollowUpHint:
      "Ein Worker hat dieses Issue vorgeschlagen; dieses Repo lässt Vorschläge erst nach deiner Freigabe bearbeiten.",
    reasonApproveNow: "Jetzt freigeben",
    reasonApproveBusy: "Wird freigegeben …",
    reasonApproveDone: "Freigegeben: Gitoodo nimmt es beim nächsten Abgleich in die Warteschlange.",
    reasonApproveFailed: "Freigeben hat nicht geklappt. Versuche es noch einmal.",
    reasonHostWait: "Wartet auf einen passenden Worker-Rechner: {target}",
    reasonHostMissing:
      "Wartet auf den Rechner „{target}“, den es hier nicht gibt. Nenne diesen Rechner so oder richte ihn als Worker-Rechner ein.",
    waitUnknownHost:
      "Wartet auf den Rechner „{target}“, den es hier nicht gibt. Nenne diesen Rechner so oder richte ihn als Worker-Rechner ein.",
    waitNoPlatform:
      "Wartet auf einen passenden Rechner ({target}); startet, sobald einer verbunden ist. Ist nach einer Stunde keiner verbunden, entfernt Gitoodo das Label host: bzw. os:.",
    waitOsMismatch:
      "Die Labels widersprechen sich: {target} passt nicht zusammen. Entferne das Label host: oder os:.",
    waitTestMachine:
      "Wartet auf {target}: Das ist ein Testrechner, dort arbeiten nie KI-Agenten. Richte das Label host: auf einen Worker-Rechner oder stelle den Rechner unter Einstellungen › Worker-Rechner auf „Worker-Rechner“ um.",
    waitOffline:
      "Wartet auf den Worker-Rechner „{target}“, der nicht antwortet. Starte ihn oder prüfe die Verbindung.",
    waitOfflineName:
      "Wartet auf „{target}“: Der Name lässt sich in diesem Netz nicht auflösen. Trage unter Einstellungen → Worker- und Testrechner → „Name und SSH-Ziel bearbeiten“ den richtigen Namen oder die IP-Adresse als SSH-Ziel ein.",
    waitOfflineAsleep:
      "Wartet auf „{target}“: Der Rechner antwortet nicht, er schläft, ist aus oder nicht in diesem Netz. Wecke ihn auf oder schalte ihn ein.",
    waitOfflineSsh:
      "Wartet auf „{target}“: Der Rechner ist im Netz, aber sein SSH-Dienst nimmt keine Verbindung an. Schalte dort die Anmeldung von außen (SSH) ein.",
    waitOfflineLogin:
      "Wartet auf „{target}“: Der Rechner lehnt die Anmeldung ab. Entferne ihn unter Einstellungen → Worker-Rechner und füge ihn wieder hinzu, um die Anmeldung neu einzurichten.",
    waitOfflineHostKey:
      "Wartet auf „{target}“: Der Rechner zeigt einen anderen Host-Schlüssel als den bestätigten. Wurde er neu eingerichtet, entferne ihn unter Einstellungen → Worker-Rechner und füge ihn wieder hinzu.",
    waitOfflineSatellite:
      "Wartet auf „{target}“: Der Rechner ist erreichbar, aber Gitoodo startet dort nicht. Gitoodo versucht es selbst erneut; bleibt es so, starte den Rechner neu.",
    waitSleeping: "Warten darauf, dass „{target}“ aufwacht.",
    waitMachinePaused:
      "Wartet auf „{target}“: Der Rechner ist nach einem fehlgeschlagenen Start pausiert und versucht es bald von selbst wieder.",
    waitDiskLow:
      "Wartet auf „{target}“: Dort ist der Speicherplatz fast voll. Gib Platz frei, dann geht es weiter.",
    waitBuildBudget:
      "Wartet auf „{target}“: Der Build dieses Repositorys passt dort nicht, ohne dass weniger frei bleibt, als du unter Einstellungen → Speicherplatz für dich frei hältst. Es startet, sobald Gitoodo Platz geschaffen hat.",
    waitUpdatePending:
      "Wartet auf „{target}“: Der Worker-Rechner hat eine ältere Gitoodo-Version und wird gerade aktualisiert. Danach geht es von selbst weiter.",
    waitAgentMissing:
      "Wartet auf „{target}“: Dort fehlt der Coding-Agent oder er ist abgemeldet. Installiere ihn oder melde dich an.",
    waitUsageGate: "Wartet auf „{target}“: Das Nutzungslimit des Agenten ist erreicht.",
    waitLoginExpired:
      "Wartet auf „{target}“: Die Anmeldung des Agenten gilt dort nicht mehr. Melde dich auf dem Rechner neu an.",
    waitLowMemory: "Wartet auf „{target}“: zu wenig freier Speicher.",
    waitAtCapacity: "Wartet auf einen freien Platz auf „{target}“.",
    waitHostLimit:
      "Wartet auf „{target}“: Dort laufen schon so viele Worker, wie du für diesen Rechner eingestellt hast ({max}).",
    waitGlobalLimit: "Wartet, bis weniger Worker laufen (Grenze über alle Worker-Rechner).",
    waitToolMissing:
      "Wartet auf einen Rechner mit {tools}: Keiner der passenden Rechner hat es. Installiere es auf einem davon, dann geht es von selbst weiter.",
    waitRepoShare: "Wartet auf einen freien Platz dieses Repositorys.",
    waitRepoShareRelease:
      "Wartet auf einen freien Platz: Release {title} von {repo} ist am {due} fällig und bekommt mehr Plätze.",
    waitRepoShareFavored: "Wartet auf einen freien Platz: {repo} hat Vorrang.",
    waitDesktop: "Wartet auf den Desktop von „{target}“, den gerade ein anderer Worker nutzt.",
    waitDesktopHere:
      "Wartet auf den Desktop dieses Computers, den gerade ein anderer Worker nutzt.",
    waitDesktopPerson: "Wartet, bis an „{target}“ niemand mehr arbeitet.",
    waitDesktopPersonHere: "Wartet, bis an diesem Computer niemand mehr arbeitet.",
    waitDesktopPermission:
      "Wartet auf eine Berechtigung für Desktop-Tests auf {target} und macht solange anderes.",
    waitDesktopPermissionHere:
      "Wartet auf eine Berechtigung für Desktop-Tests auf diesem Computer und macht solange anderes.",
    waitDesktopHolder: "Gerade belegt von {holder}",
    waitDesktopNoOther: "Kein anderer Rechner kann die Desktop-Tests gerade übernehmen.",
    desktopMoved: "Für Desktop-Tests nach „{target}“ verschoben.",
    emergencyStopFreed:
      "Gitoodo hat „{program}“ aus diesem Lauf beendet (zu viel Speicher belegt), {freed} frei.",
    emergencyStop: "Gitoodo hat „{program}“ aus diesem Lauf beendet (zu viel Speicher belegt).",
  },
  en: {
    mergeTitle: "Merge control",
    mergeSubtitle: "Hold, veto or release pull requests",
    mergeHint:
      "Hold or veto a pull request before the orchestrator merges it. An auto-merge already enabled on the forge cannot be withdrawn from here.",
    mergeNone: "No pull request is held.",
    gateHeld: "Held",
    gateVetoed: "Vetoed",
    release: "Release",
    releaseHint: "Let {repo} #{number} merge again",
    hold: "Hold",
    veto: "Veto",
    holdHint: "Waits until you release it",
    vetoHint: "Is not merged; the orchestrator reports it",
    repoLabel: "Repository",
    pullLabel: "Pull request",
    pullInvalid: "Enter the pull request number.",
    gateFailed: "Could not set the merge gate: {message}",
    inReviewGate: "Control merge",
    inReviewGateHint: "Hold or veto the pull request for #{number}",
    rowPull: "PR #{number}",
    rowPullHint: "Open pull request #{number} on the forge",
    rowHoldHint: "Hold pull request #{number}: it waits until you release it",
    rowVetoHint: "Veto pull request #{number}: it is not merged",
    rowAutoMerge: "Forge merges by itself, stop it there",
    rowAutoMergeHint:
      "Auto-merge is on at the forge. A hold or veto no longer stops it; only turning auto-merge off on the forge or closing the pull request does.",
    rowResourceWait: "Waits for {resource} until {time}",
    rowResourceWaitHint:
      "Its worker waited for a busy shared resource. The issue waits outside a run without taking a slot; then a worker goes on from the branch.",
    prWaitReviewSlot: "Waiting for a review slot",
    prWaitReviewRunning: "Review running",
    prWaitUpdateTurn: "Update turn after #{number}",
    prWaitUpdate: "Waiting for its update turn",
    prWaitHost: "Waiting for the branch's machine",
    prWaitApproval: "Waiting for approval",
    prWaitChecks: "Checks running",
    prWaitConflicts: "Conflicts with the base branch",
    prWaitHint:
      "What the merge of pull request #{number} waits for right now. Waiting pull requests go by priority, repository precedence and waiting time, and their reviews come before new work.",
    activityTitle: "Activity",
    activityHint: "Every write to the forge, newest first",
    activityAll: "All",
    activityFilter: "Filter by repository",
    activityEmpty: "No forge writes logged yet.",
    activityLoading: "Loading the log …",
    activityFailed: "Could not read the log: {message}",
    activityRefresh: "Refresh",
    writeOk: "OK",
    writeFailed: "Failed",
    reasonTrusted: "Trusted author: ready without approval",
    reasonApproved: "Approved",
    reasonUntrusted: "Waits for your approval",
    reasonUntrustedOpen: "Go to approval",
    reasonUntrustedHint:
      "The author is not trusted for this repository; Gitoodo works on it only after your approval.",
    reasonBacklog: "Open before the repo was switched on: waits for a release",
    reasonIncomplete: "Description too short: clarification asked",
    reasonUntrustedHintNamed:
      "{author} is not known as trusted for this repository: no write access and not among your trusted authors. Gitoodo works on it only after your approval.",
    reasonUntrustedHintDeleted:
      "The account that wrote this issue was deleted, so Gitoodo can no longer check who it was. Gitoodo works on it only after your approval.",
    reasonFollowUp: "Proposed by a worker: waits for your approval",
    reasonFollowUpHint:
      "A worker proposed this issue; this repository has proposals worked on only after your approval.",
    reasonApproveNow: "Approve now",
    reasonApproveBusy: "Approving …",
    reasonApproveDone: "Approved: Gitoodo puts it in the queue on the next sync.",
    reasonApproveFailed: "Approving did not work. Please try again.",
    reasonHostWait: "Waiting for a matching worker machine: {target}",
    reasonHostMissing:
      "Waits for the machine “{target}”, which does not exist here. Give this machine that name or set it up as a worker machine.",
    waitUnknownHost:
      "Waits for the machine “{target}”, which does not exist here. Give this machine that name or set it up as a worker machine.",
    waitNoPlatform:
      "Waits for a matching machine ({target}); starts once one is connected. If none is connected within an hour, Gitoodo removes the host: or os: label.",
    waitOsMismatch:
      "The labels contradict each other: {target} do not fit together. Remove the host: or os: label.",
    waitTestMachine:
      "Waiting for {target}: it is a test machine, where AI agents never work. Point the host: label at a worker machine, or make it a worker machine under Settings › Worker machines.",
    waitOffline:
      "Waits for the worker machine “{target}”, which does not answer. Start it or check the connection.",
    waitOfflineName:
      "Waits for “{target}”: the name cannot be resolved in this network. Under Settings → Worker and test machines → “Edit name and SSH target”, enter the right name or its IP address as the SSH target.",
    waitOfflineAsleep:
      "Waits for “{target}”: the machine does not answer, it is asleep, switched off or not in this network. Wake it up or switch it on.",
    waitOfflineSsh:
      "Waits for “{target}”: the machine is in the network, but its SSH service accepts no connection. Turn on remote login (SSH) there.",
    waitOfflineLogin:
      "Waits for “{target}”: the machine refuses the sign-in. Remove it under Settings → Worker machines and add it again to set up the sign-in anew.",
    waitOfflineHostKey:
      "Waits for “{target}”: the machine presents another host key than the confirmed one. If it was set up again, remove it under Settings → Worker machines and add it again.",
    waitOfflineSatellite:
      "Waits for “{target}”: the machine is reachable, but Gitoodo does not start there. Gitoodo tries again by itself; if it stays this way, restart the machine.",
    waitSleeping: "Waiting for “{target}” to wake up.",
    waitMachinePaused:
      "Waits for “{target}”: the machine is paused after a failed start and tries again by itself soon.",
    waitDiskLow:
      "Waits for “{target}”: its disk is nearly full. Free up space there and work goes on.",
    waitBuildBudget:
      "Waits for “{target}”: this repository's build does not fit there without leaving less free than you keep free for you under Settings → Storage. It starts once Gitoodo has made room.",
    waitUpdatePending:
      "Waits for “{target}”: the worker machine runs an older Gitoodo version and is being updated. Work goes on there by itself afterwards.",
    waitAgentMissing:
      "Waits for “{target}”: the coding agent is missing or signed out there. Install it or sign in.",
    waitUsageGate: "Waits for “{target}”: the agent’s usage limit is reached.",
    waitLoginExpired:
      "Waits for “{target}”: the agent’s login there no longer works. Sign in again on that machine.",
    waitLowMemory: "Waits for “{target}”: too little free memory.",
    waitAtCapacity: "Waits for a free slot on “{target}”.",
    waitHostLimit:
      "Waits for “{target}”: it already runs as many workers as you set for this machine ({max}).",
    waitGlobalLimit: "Waits until fewer workers run (limit over all worker machines).",
    waitToolMissing:
      "Waits for a machine with {tools}: none of the machines that fit has it. Install it on one of them and it goes on by itself.",
    waitRepoShare: "Waits for a free slot of this repository.",
    waitRepoShareRelease:
      "Waits for a free slot: release {title} of {repo} is due on {due} and gets more slots.",
    waitRepoShareFavored: "Waits for a free slot: {repo} has precedence.",
    waitDesktop: "Waits for the desktop of “{target}” while another worker uses it.",
    waitDesktopHere: "Waits for this computer’s desktop while another worker uses it.",
    waitDesktopPerson: "Waits until nobody works at “{target}”.",
    waitDesktopPersonHere: "Waits until nobody works at this computer.",
    waitDesktopPermission:
      "Waits for a permission for desktop tests on {target} and does other work meanwhile.",
    waitDesktopPermissionHere:
      "Waits for a permission for desktop tests on this computer and does other work meanwhile.",
    waitDesktopHolder: "Currently used by {holder}",
    waitDesktopNoOther: "No other machine can take the desktop tests right now.",
    desktopMoved: "Moved to “{target}” for desktop tests.",
    emergencyStopFreed: "Gitoodo ended “{program}” of this run (too much disk used), {freed} free.",
    emergencyStop: "Gitoodo ended “{program}” of this run (too much disk used).",
  },
});

type Texts = Translation["control"];

export const controlZhHans: Texts = {
  mergeTitle: "合并控制",
  mergeSubtitle: "暂缓、否决或放行拉取请求",
  mergeHint: "在编排器合并之前暂缓或否决拉取请求。已在代码托管平台上启用的自动合并无法从这里撤回。",
  mergeNone: "没有暂缓的拉取请求。",
  gateHeld: "已暂缓",
  gateVetoed: "已否决",
  release: "放行",
  releaseHint: "允许 {repo} #{number} 再次合并",
  hold: "暂缓",
  veto: "否决",
  holdHint: "等待你放行",
  vetoHint: "不会合并，编排器会报告",
  repoLabel: "Repo",
  pullLabel: "拉取请求",
  pullInvalid: "请输入拉取请求编号。",
  gateFailed: "无法设置合并状态：{message}",
  inReviewGate: "控制合并",
  inReviewGateHint: "暂缓或否决 #{number} 的拉取请求",
  rowPull: "PR #{number}",
  rowPullHint: "在代码托管平台上打开拉取请求 #{number}",
  rowHoldHint: "暂缓拉取请求 #{number}：等待你放行",
  rowVetoHint: "否决拉取请求 #{number}：不会合并",
  rowAutoMerge: "由平台自动合并，只能在平台上阻止",
  rowAutoMergeHint:
    "代码托管平台上已启用自动合并。暂缓或否决已无法阻止；只有在平台上关闭自动合并或关闭拉取请求才能阻止。",
  rowResourceWait: "等待 {resource}，直到 {time}",
  rowResourceWaitHint:
    "其 Worker 在等待一个被占用的共享资源。该 Issue 在运行之外等待，不占用名额；之后由 Worker 在分支上继续。",
  prWaitReviewSlot: "等待审查名额",
  prWaitReviewRunning: "审查进行中",
  prWaitUpdateTurn: "排在 #{number} 之后更新",
  prWaitUpdate: "等待更新轮次",
  prWaitHost: "等待分支所在的机器",
  prWaitApproval: "等待批准",
  prWaitChecks: "检查运行中",
  prWaitConflicts: "与基础分支冲突",
  prWaitHint:
    "拉取请求 #{number} 的合并当前在等待的内容。等待中的拉取请求按优先级、Repo 的优先级别和等待时间排序，它们的审查先于新工作。",
  activityTitle: "活动",
  activityHint: "每一次对代码托管平台的写入，最新的在前",
  activityAll: "全部",
  activityFilter: "按 Repo 筛选",
  activityEmpty: "尚未记录任何写入。",
  activityLoading: "正在加载日志……",
  activityFailed: "无法读取日志：{message}",
  activityRefresh: "刷新",
  writeOk: "成功",
  writeFailed: "失败",
  reasonTrusted: "受信任的作者：无需批准即可就绪",
  reasonApproved: "已批准",
  reasonUntrusted: "等待你的批准",
  reasonUntrustedOpen: "前往批准",
  reasonUntrustedHint: "作者在此 Repo 中不受信任；Gitoodo 只有在你批准后才会处理。",
  reasonBacklog: "启用 Repo 前已存在：等待放行",
  reasonIncomplete: "描述过短：已请求澄清",
  reasonUntrustedHintNamed:
    "{author} 在此 Repo 中未被视为可信：没有写入权限，也不在你的可信作者中。Gitoodo 只有在你批准后才会处理。",
  reasonUntrustedHintDeleted:
    "撰写此 Issue 的账户已被删除，Gitoodo 无法再核实是谁。Gitoodo 只有在你批准后才会处理。",
  reasonFollowUp: "由 Worker 提议：等待你的批准",
  reasonFollowUpHint: "此 Issue 由一个 Worker 提议；此 Repo 只在你批准后处理提议。",
  reasonApproveNow: "立即批准",
  reasonApproveBusy: "正在批准…",
  reasonApproveDone: "已批准：Gitoodo 会在下次同步时将其加入队列。",
  reasonApproveFailed: "批准未成功。请重试。",
  reasonHostWait: "等待匹配的工作机：{target}",
  reasonHostMissing:
    "正在等待机器“{target}”，但此处没有这台机器。请将这台机器命名为该名称，或将其设置为工作机。",
  waitUnknownHost:
    "正在等待机器“{target}”，但此处没有这台机器。请将这台机器命名为该名称，或将其设置为工作机。",
  waitNoPlatform:
    "正在等待匹配的机器（{target}）；连接一台后自动开始。若一小时内仍未连接，Gitoodo 会移除 host: 或 os: 标签。",
  waitOsMismatch: "标签相互矛盾：{target} 无法匹配。请删除 host: 或 os: 标签。",
  waitTestMachine:
    "正在等待“{target}”：这是一台测试机，AI 代理从不在上面工作。请把 host: 标签指向一台工作机，或在“设置 › 工作机”中将它改为工作机。",
  waitOffline: "正在等待工作机“{target}”，它没有响应。请启动它或检查连接。",
  waitOfflineName:
    "正在等待“{target}”：在此网络中无法解析该名称。请在“设置 → 工作机和测试机”中移除该机器，并用正确的名称或其 IP 地址重新添加。",
  waitOfflineAsleep:
    "正在等待“{target}”：该机器没有响应，它处于睡眠、已关机或不在此网络中。请唤醒它或开机。",
  waitOfflineSsh:
    "正在等待“{target}”：该机器在网络中，但其 SSH 服务不接受连接。请在那里开启远程登录（SSH）。",
  waitOfflineLogin:
    "正在等待“{target}”：该机器拒绝登录。请在“设置 → 工作机和测试机”中移除它并重新添加，以重新设置登录。",
  waitOfflineHostKey:
    "正在等待“{target}”：该机器出示的主机密钥与已确认的不同。如果它已重新安装，请在“设置 → 工作机和测试机”中移除它并重新添加。",
  waitOfflineSatellite:
    "正在等待“{target}”：该机器可以访问，但 Gitoodo 无法在那里启动。Gitoodo 会自动重试；如果一直如此，请重启该机器。",
  waitSleeping: "正在等待“{target}”唤醒。",
  waitMachinePaused: "正在等待“{target}”：该机器在一次启动失败后已暂停，稍后会自动重试。",
  waitDiskLow: "正在等待“{target}”：该机器的磁盘几乎已满。请释放空间，之后会继续。",
  waitBuildBudget:
    "正在等待“{target}”：此 Repo 的构建在那里放不下，否则剩余空间会少于你在“设置 → 存储空间”中为自己保留的空间。Gitoodo 腾出空间后便会开始。",
  waitUpdatePending:
    "正在等待“{target}”：该工作机运行的是旧版 Gitoodo，正在更新。更新后会自动继续。",
  waitAgentMissing: "正在等待“{target}”：该机器上缺少编码代理或代理已退出登录。请安装或登录。",
  waitUsageGate: "正在等待“{target}”：代理的用量已达上限。",
  waitLoginExpired: "正在等待“{target}”：该机器上代理的登录已失效。请在那台机器上重新登录。",
  waitLowMemory: "正在等待“{target}”：可用内存不足。",
  waitAtCapacity: "正在等待“{target}”上的空闲位置。",
  waitHostLimit: "正在等待“{target}”：该机器运行的 Worker 已达到你为它设置的上限（{max}）。",
  waitGlobalLimit: "正在等待运行中的 Worker 减少（所有工作机的总上限）。",
  waitToolMissing:
    "正在等待装有 {tools} 的机器：合适的机器都没有它。在其中一台上安装后会自动继续。",
  waitRepoShare: "正在等待此 Repo 的空闲位置。",
  waitRepoShareRelease: "正在等待空闲位置：{repo} 的发布 {title} 将于 {due} 到期，获得更多位置。",
  waitRepoShareFavored: "正在等待空闲位置：{repo} 优先。",
  waitDesktop: "正在等待“{target}”的桌面，另一个 Worker 正在使用它。",
  waitDesktopHere: "正在等待本机的桌面，另一个 Worker 正在使用它。",
  waitDesktopPerson: "正在等待“{target}”前无人操作。",
  waitDesktopPersonHere: "正在等待本机前无人操作。",
  waitDesktopPermission: "正在等待 {target} 上桌面测试的权限，期间先做其他工作。",
  waitDesktopPermissionHere: "正在等待本机桌面测试的权限，期间先做其他工作。",
  waitDesktopHolder: "当前由 {holder} 使用",
  waitDesktopNoOther: "目前没有其他计算机可以接手桌面测试。",
  desktopMoved: "为进行桌面测试已移至“{target}”。",
  emergencyStopFreed: "Gitoodo 已结束此运行中的“{program}”（占用磁盘过多），已释放 {freed}。",
  emergencyStop: "Gitoodo 已结束此运行中的“{program}”（占用磁盘过多）。",
};

export const controlHi: Texts = {
  mergeTitle: "मर्ज नियंत्रण",
  mergeSubtitle: "पुल रिक्वेस्ट रोकें, वीटो करें या छोड़ें",
  mergeHint:
    "ऑर्केस्ट्रेटर के मर्ज करने से पहले पुल रिक्वेस्ट रोकें या वीटो करें। फ़ोर्ज पर पहले से चालू ऑटो-मर्ज यहाँ से वापस नहीं लिया जा सकता।",
  mergeNone: "कोई पुल रिक्वेस्ट रुका नहीं है।",
  gateHeld: "रुका हुआ",
  gateVetoed: "वीटो",
  release: "छोड़ें",
  releaseHint: "{repo} #{number} को फिर से मर्ज होने दें",
  hold: "रोकें",
  veto: "वीटो",
  holdHint: "आपके छोड़ने तक इंतज़ार करता है",
  vetoHint: "मर्ज नहीं होता, ऑर्केस्ट्रेटर इसकी सूचना देता है",
  repoLabel: "रिपॉज़िटरी",
  pullLabel: "पुल रिक्वेस्ट",
  pullInvalid: "पुल रिक्वेस्ट की संख्या दर्ज करें।",
  gateFailed: "मर्ज स्थिति सेट नहीं हो सकी: {message}",
  inReviewGate: "मर्ज नियंत्रित करें",
  inReviewGateHint: "#{number} का पुल रिक्वेस्ट रोकें या वीटो करें",
  rowPull: "PR #{number}",
  rowPullHint: "फ़ोर्ज पर पुल रिक्वेस्ट #{number} खोलें",
  rowHoldHint: "पुल रिक्वेस्ट #{number} रोकें: आपके छोड़ने तक इंतज़ार करता है",
  rowVetoHint: "पुल रिक्वेस्ट #{number} पर वीटो: मर्ज नहीं होता",
  rowAutoMerge: "फ़ोर्ज खुद मर्ज करता है, वहीं रोकें",
  rowAutoMergeHint:
    "फ़ोर्ज पर ऑटो-मर्ज चालू है। रोकना या वीटो अब इसे नहीं रोकता; केवल फ़ोर्ज पर ऑटो-मर्ज बंद करना या पुल रिक्वेस्ट बंद करना ही रोकता है।",
  rowResourceWait: "{time} तक {resource} का इंतज़ार",
  rowResourceWaitHint:
    "इसका वर्कर एक व्यस्त साझा संसाधन का इंतज़ार कर रहा था। इश्यू बिना स्लॉट लिए रन के बाहर इंतज़ार करता है; फिर एक वर्कर ब्रांच से आगे बढ़ता है।",
  prWaitReviewSlot: "समीक्षा स्लॉट की प्रतीक्षा",
  prWaitReviewRunning: "समीक्षा चल रही है",
  prWaitUpdateTurn: "#{number} के बाद अपडेट की बारी",
  prWaitUpdate: "अपडेट की बारी की प्रतीक्षा",
  prWaitHost: "ब्रांच वाली मशीन की प्रतीक्षा",
  prWaitApproval: "स्वीकृति की प्रतीक्षा",
  prWaitChecks: "जाँचें चल रही हैं",
  prWaitConflicts: "बेस ब्रांच से टकराव",
  prWaitHint:
    "पुल रिक्वेस्ट #{number} का मर्ज अभी इसकी प्रतीक्षा कर रहा है। प्रतीक्षारत पुल रिक्वेस्ट प्राथमिकता, रिपॉज़िटरी की वरीयता और प्रतीक्षा समय के क्रम में चलते हैं, और उनकी समीक्षा नए काम से पहले आती है।",
  activityTitle: "गतिविधि",
  activityHint: "फ़ोर्ज पर हर लेखन, सबसे नया पहले",
  activityAll: "सभी",
  activityFilter: "रिपॉज़िटरी से छाँटें",
  activityEmpty: "अभी तक कोई लेखन दर्ज नहीं हुआ।",
  activityLoading: "लॉग लोड हो रहा है …",
  activityFailed: "लॉग पढ़ा नहीं जा सका: {message}",
  activityRefresh: "ताज़ा करें",
  writeOk: "ठीक",
  writeFailed: "विफल",
  reasonTrusted: "भरोसेमंद लेखक: बिना मंज़ूरी तैयार",
  reasonApproved: "मंज़ूर",
  reasonUntrusted: "आपकी मंज़ूरी का इंतज़ार",
  reasonUntrustedOpen: "मंज़ूरी पर जाएँ",
  reasonUntrustedHint:
    "लेखक इस रिपॉज़िटरी के लिए भरोसेमंद नहीं है; Gitoodo आपकी मंज़ूरी के बाद ही इस पर काम करता है।",
  reasonBacklog: "रिपो चालू होने से पहले का: जारी होने की प्रतीक्षा",
  reasonIncomplete: "विवरण बहुत छोटा: स्पष्टीकरण माँगा गया",
  reasonUntrustedHintNamed:
    "{author} इस रिपॉज़िटरी के लिए भरोसेमंद नहीं माना गया है: लिखने की अनुमति नहीं और आपके भरोसेमंद लेखकों में नहीं। Gitoodo आपकी मंज़ूरी के बाद ही इस पर काम करता है।",
  reasonUntrustedHintDeleted:
    "जिस खाते ने यह इश्यू लिखा था, वह हटा दिया गया है, इसलिए Gitoodo अब जाँच नहीं सकता कि वह कौन था। Gitoodo आपकी मंज़ूरी के बाद ही इस पर काम करता है।",
  reasonFollowUp: "एक वर्कर का सुझाव: आपकी मंज़ूरी का इंतज़ार",
  reasonFollowUpHint:
    "यह इश्यू एक वर्कर ने सुझाया है; यह रिपॉज़िटरी सुझावों पर आपकी मंज़ूरी के बाद ही काम करवाती है।",
  reasonApproveNow: "अभी मंज़ूरी दें",
  reasonApproveBusy: "मंज़ूरी दी जा रही है …",
  reasonApproveDone: "मंज़ूर: Gitoodo अगले सिंक पर इसे कतार में लेगा।",
  reasonApproveFailed: "मंज़ूरी नहीं हो पाई। कृपया फिर से कोशिश करें।",
  reasonHostWait: "मेल खाने वाली वर्कर मशीन की प्रतीक्षा: {target}",
  reasonHostMissing:
    "मशीन “{target}” का इंतज़ार है, जो यहाँ नहीं है। इस मशीन को यह नाम दें या उसे वर्कर मशीन के रूप में जोड़ें।",
  waitUnknownHost:
    "मशीन “{target}” का इंतज़ार है, जो यहाँ नहीं है। इस मशीन को यह नाम दें या उसे वर्कर मशीन के रूप में जोड़ें।",
  waitNoPlatform:
    "मेल खाने वाली मशीन ({target}) का इंतज़ार है; कोई जुड़ते ही शुरू होगा। एक घंटे में कोई न जुड़े, तो Gitoodo host: या os: लेबल हटा देता है।",
  waitOsMismatch: "लेबल आपस में टकराते हैं: {target} मेल नहीं खाते। host: या os: लेबल हटाएँ।",
  waitTestMachine:
    "“{target}” का इंतज़ार है: यह एक टेस्ट मशीन है, जहाँ AI एजेंट कभी काम नहीं करते। host: लेबल को किसी वर्कर मशीन पर लगाएँ या सेटिंग्स › वर्कर मशीनें में इसे वर्कर मशीन बनाएँ।",
  waitOffline:
    "वर्कर मशीन “{target}” का इंतज़ार है, जो जवाब नहीं दे रही। उसे चालू करें या कनेक्शन जाँचें।",
  waitOfflineName:
    "“{target}” का इंतज़ार है: इस नेटवर्क में यह नाम हल नहीं हो पाता। सेटिंग्स → वर्कर और टेस्ट मशीनें में मशीन हटाएँ और सही नाम या उसके IP पते के साथ फिर से जोड़ें।",
  waitOfflineAsleep:
    "“{target}” का इंतज़ार है: मशीन जवाब नहीं दे रही, वह स्लीप में है, बंद है या इस नेटवर्क में नहीं है। उसे जगाएँ या चालू करें।",
  waitOfflineSsh:
    "“{target}” का इंतज़ार है: मशीन नेटवर्क में है, लेकिन उसकी SSH सेवा कोई कनेक्शन नहीं लेती। वहाँ रिमोट लॉगिन (SSH) चालू करें।",
  waitOfflineLogin:
    "“{target}” का इंतज़ार है: मशीन साइन-इन अस्वीकार करती है। सेटिंग्स → वर्कर और टेस्ट मशीनें में उसे हटाएँ और साइन-इन फिर से सेट करने के लिए दोबारा जोड़ें।",
  waitOfflineHostKey:
    "“{target}” का इंतज़ार है: मशीन पुष्टि की गई होस्ट कुंजी से अलग कुंजी दिखाती है। अगर उसे फिर से सेट किया गया था, तो सेटिंग्स → वर्कर और टेस्ट मशीनें में उसे हटाएँ और दोबारा जोड़ें।",
  waitOfflineSatellite:
    "“{target}” का इंतज़ार है: मशीन पहुँच में है, लेकिन वहाँ Gitoodo शुरू नहीं होता। Gitoodo अपने आप फिर कोशिश करता है; अगर ऐसा ही रहे, तो मशीन को रीस्टार्ट करें।",
  waitSleeping: "“{target}” के सक्रिय होने की प्रतीक्षा है।",
  waitMachinePaused:
    "“{target}” का इंतज़ार: एक विफल शुरुआत के बाद मशीन रुकी हुई है और जल्द ही अपने आप फिर कोशिश करेगी।",
  waitDiskLow:
    "“{target}” का इंतज़ार: वहाँ डिस्क लगभग भर गई है। जगह खाली करें, फिर काम आगे बढ़ेगा।",
  waitBuildBudget:
    "“{target}” का इंतज़ार: इस रिपॉज़िटरी का बिल्ड वहाँ तभी आएगा जब सेटिंग्स → स्टोरेज में आपके लिए खाली रखी जगह से कम बचे, इसलिए यह रुका है। Gitoodo जगह बना ले तो यह शुरू होगा।",
  waitUpdatePending:
    "“{target}” का इंतज़ार है: वर्कर मशीन पर Gitoodo का पुराना संस्करण है और उसे अपडेट किया जा रहा है। उसके बाद काम अपने आप आगे बढ़ेगा।",
  waitAgentMissing:
    "“{target}” का इंतज़ार: वहाँ कोडिंग एजेंट नहीं है या साइन आउट है। उसे इंस्टॉल करें या साइन इन करें।",
  waitUsageGate: "“{target}” का इंतज़ार: एजेंट की उपयोग सीमा पूरी हो गई है।",
  waitLoginExpired:
    "“{target}” का इंतज़ार: वहाँ एजेंट का लॉगिन अब काम नहीं करता। उस कंप्यूटर पर फिर से साइन इन करें।",
  waitLowMemory: "“{target}” का इंतज़ार: खाली मेमोरी बहुत कम है।",
  waitAtCapacity: "“{target}” पर खाली जगह का इंतज़ार।",
  waitHostLimit:
    "“{target}” का इंतज़ार: वहाँ उतने वर्कर पहले से चल रहे हैं जितने आपने इस मशीन के लिए तय किए हैं ({max})।",
  waitGlobalLimit: "कम वर्कर चलने का इंतज़ार (सभी वर्कर मशीनों की कुल सीमा)।",
  waitToolMissing:
    "{tools} वाली मशीन का इंतज़ार: उपयुक्त मशीनों में से किसी में यह नहीं है। इसे उनमें से किसी एक पर इंस्टॉल करें, फिर यह अपने आप आगे बढ़ेगा।",
  waitRepoShare: "इस रिपॉज़िटरी के लिए खाली जगह का इंतज़ार।",
  waitRepoShareRelease:
    "खाली जगह का इंतज़ार: {repo} की रिलीज़ {title} की नियत तिथि {due} है, उसे ज़्यादा जगहें मिलती हैं।",
  waitRepoShareFavored: "खाली जगह का इंतज़ार: {repo} को वरीयता है।",
  waitDesktop: "“{target}” के डेस्कटॉप का इंतज़ार, जिसे अभी दूसरा वर्कर इस्तेमाल कर रहा है।",
  waitDesktopHere: "इस कंप्यूटर के डेस्कटॉप का इंतज़ार, जिसे अभी दूसरा वर्कर इस्तेमाल कर रहा है।",
  waitDesktopPerson: "इंतज़ार, जब तक “{target}” पर कोई काम न कर रहा हो।",
  waitDesktopPersonHere: "इंतज़ार, जब तक इस कंप्यूटर पर कोई काम न कर रहा हो।",
  waitDesktopPermission: "{target} पर डेस्कटॉप टेस्ट की अनुमति का इंतज़ार, तब तक दूसरा काम।",
  waitDesktopPermissionHere: "इस कंप्यूटर पर डेस्कटॉप टेस्ट की अनुमति का इंतज़ार, तब तक दूसरा काम।",
  waitDesktopHolder: "अभी {holder} इस्तेमाल कर रहा है",
  waitDesktopNoOther: "अभी कोई दूसरा कंप्यूटर डेस्कटॉप टेस्ट नहीं ले सकता।",
  desktopMoved: "डेस्कटॉप टेस्ट के लिए “{target}” पर भेजा गया।",
  emergencyStopFreed:
    "Gitoodo ने इस रन का “{program}” रोक दिया (डिस्क बहुत ज़्यादा भर रही थी), {freed} खाली हुआ।",
  emergencyStop: "Gitoodo ने इस रन का “{program}” रोक दिया (डिस्क बहुत ज़्यादा भर रही थी)।",
};

export const controlEs: Texts = {
  mergeTitle: "Control de fusión",
  mergeSubtitle: "Retener, vetar o liberar pull requests",
  mergeHint:
    "Retén o veta una pull request antes de que el orquestador la fusione. Una fusión automática ya activada en la forja no se puede retirar desde aquí.",
  mergeNone: "Ninguna pull request está retenida.",
  gateHeld: "Retenida",
  gateVetoed: "Vetada",
  release: "Liberar",
  releaseHint: "Permitir de nuevo fusionar {repo} #{number}",
  hold: "Retener",
  veto: "Vetar",
  holdHint: "Espera hasta que la liberes",
  vetoHint: "No se fusiona; el orquestador lo notifica",
  repoLabel: "Repositorio",
  pullLabel: "Solicitud de cambios",
  pullInvalid: "Introduce el número de la pull request.",
  gateFailed: "No se pudo fijar el estado de fusión: {message}",
  inReviewGate: "Controlar fusión",
  inReviewGateHint: "Retener o vetar la pull request de #{number}",
  rowPull: "PR #{number}",
  rowPullHint: "Abrir la pull request #{number} en la forja",
  rowHoldHint: "Retener la pull request #{number}: espera hasta que la liberes",
  rowVetoHint: "Vetar la pull request #{number}: no se fusiona",
  rowAutoMerge: "La forja fusiona sola, detenla allí",
  rowAutoMergeHint:
    "La fusión automática está activada en la forja. Retener o vetar ya no la detiene; solo desactivarla en la forja o cerrar la pull request lo hace.",
  rowResourceWait: "Espera {resource} hasta {time}",
  rowResourceWaitHint:
    "Su worker esperaba un recurso compartido ocupado. El issue espera fuera de una ejecución, sin ocupar un hueco; después un worker sigue desde la rama.",
  prWaitReviewSlot: "Esperando un hueco para la revisión",
  prWaitReviewRunning: "Revisión en curso",
  prWaitUpdateTurn: "Actualiza después de #{number}",
  prWaitUpdate: "Esperando su turno de actualización",
  prWaitHost: "Esperando la máquina de la rama",
  prWaitApproval: "Esperando aprobación",
  prWaitChecks: "Comprobaciones en curso",
  prWaitConflicts: "Conflictos con la rama base",
  prWaitHint:
    "Lo que espera ahora la fusión de la solicitud de cambios #{number}. Las solicitudes en espera van por prioridad, preferencia del repositorio y tiempo de espera, y sus revisiones van antes que el trabajo nuevo.",
  activityTitle: "Actividad",
  activityHint: "Cada escritura en la forja, la más reciente primero",
  activityAll: "Todos",
  activityFilter: "Filtrar por repositorio",
  activityEmpty: "Todavía no hay escrituras registradas.",
  activityLoading: "Cargando el registro …",
  activityFailed: "No se pudo leer el registro: {message}",
  activityRefresh: "Actualizar",
  writeOk: "Correcto",
  writeFailed: "Falló",
  reasonTrusted: "Autor de confianza: lista sin aprobación",
  reasonApproved: "Aprobada",
  reasonUntrusted: "Espera tu aprobación",
  reasonUntrustedOpen: "Ir a la aprobación",
  reasonUntrustedHint:
    "El autor no es de confianza para este repositorio; Gitoodo solo trabaja en ella tras tu aprobación.",
  reasonBacklog: "Abierto antes de activar el repositorio: espera liberación",
  reasonIncomplete: "Descripción demasiado breve: aclaración solicitada",
  reasonUntrustedHintNamed:
    "{author} no figura como de confianza en este repositorio: sin permiso de escritura y no está entre tus autores de confianza. Gitoodo trabaja en ello solo tras tu aprobación.",
  reasonUntrustedHintDeleted:
    "La cuenta que escribió este issue se eliminó, así que Gitoodo ya no puede comprobar quién era. Gitoodo trabaja en ello solo tras tu aprobación.",
  reasonFollowUp: "Propuesta de un worker: espera tu aprobación",
  reasonFollowUpHint:
    "Un worker propuso este issue; este repositorio solo trabaja las propuestas tras tu aprobación.",
  reasonApproveNow: "Aprobar ahora",
  reasonApproveBusy: "Aprobando …",
  reasonApproveDone: "Aprobado: Gitoodo lo pone en la cola en la próxima sincronización.",
  reasonApproveFailed: "No se pudo aprobar. Inténtalo de nuevo.",
  reasonHostWait: "Esperando un equipo de workers adecuado: {target}",
  reasonHostMissing:
    "Espera al equipo «{target}», que no existe aquí. Ponle ese nombre a este equipo o configúralo como equipo de workers.",
  waitUnknownHost:
    "Espera al equipo «{target}», que no existe aquí. Ponle ese nombre a este equipo o configúralo como equipo de workers.",
  waitNoPlatform:
    "Espera un equipo adecuado ({target}); empieza en cuanto se conecte uno. Si en una hora no se conecta ninguno, Gitoodo quita la etiqueta host: u os:.",
  waitOsMismatch:
    "Las etiquetas se contradicen: {target} no encajan. Quita la etiqueta host: u os:.",
  waitTestMachine:
    "Esperando a {target}: es un equipo de pruebas, donde nunca trabajan agentes de IA. Apunta la etiqueta host: a un equipo de workers o conviértelo en uno en Ajustes › Equipos de workers.",
  waitOffline:
    "Espera al equipo de workers «{target}», que no responde. Enciéndelo o revisa la conexión.",
  waitOfflineName:
    "Espera a «{target}»: el nombre no se puede resolver en esta red. Quita el equipo en Ajustes → Equipos de workers y vuelve a añadirlo con el nombre correcto o su dirección IP.",
  waitOfflineAsleep:
    "Espera a «{target}»: el equipo no responde, está en reposo, apagado o fuera de esta red. Despiértalo o enciéndelo.",
  waitOfflineSsh:
    "Espera a «{target}»: el equipo está en la red, pero su servicio SSH no acepta conexiones. Activa allí el inicio de sesión remoto (SSH).",
  waitOfflineLogin:
    "Espera a «{target}»: el equipo rechaza el inicio de sesión. Quítalo en Ajustes → Equipos de workers y vuelve a añadirlo para configurar el acceso de nuevo.",
  waitOfflineHostKey:
    "Espera a «{target}»: el equipo presenta otra clave de host distinta de la confirmada. Si se reinstaló, quítalo en Ajustes → Equipos de workers y vuelve a añadirlo.",
  waitOfflineSatellite:
    "Espera a «{target}»: el equipo es accesible, pero Gitoodo no se inicia allí. Gitoodo lo vuelve a intentar por sí solo; si sigue así, reinicia el equipo.",
  waitSleeping: "Esperando a que «{target}» salga del modo de suspensión.",
  waitMachinePaused:
    "Espera a «{target}»: el equipo está en pausa tras un inicio fallido y volverá a intentarlo solo en breve.",
  waitDiskLow: "Espera a «{target}»: su disco está casi lleno. Libera espacio allí y seguirá.",
  waitBuildBudget:
    "Espera a «{target}»: la compilación de este repositorio no cabe allí sin dejar menos libre de lo que mantienes libre para ti en Ajustes → Almacenamiento. Empezará cuando Gitoodo haya hecho sitio.",
  waitUpdatePending:
    "Espera a «{target}»: el equipo de workers tiene una versión anterior de Gitoodo y se está actualizando. Después sigue solo.",
  waitAgentMissing:
    "Espera a «{target}»: allí falta el agente de programación o no tiene sesión iniciada. Instálalo o inicia sesión.",
  waitUsageGate: "Espera a «{target}»: se alcanzó el límite de uso del agente.",
  waitLoginExpired:
    "Espera a «{target}»: el inicio de sesión del agente ya no es válido allí. Vuelve a iniciar sesión en ese equipo.",
  waitLowMemory: "Espera a «{target}»: hay muy poca memoria libre.",
  waitAtCapacity: "Espera un hueco libre en «{target}».",
  waitHostLimit:
    "Espera a «{target}»: ya ejecuta tantos workers como fijaste para este equipo ({max}).",
  waitGlobalLimit: "Espera a que se ejecuten menos workers (límite de todos los equipos).",
  waitToolMissing:
    "Espera un equipo con {tools}: ninguno de los equipos adecuados lo tiene. Instálalo en uno de ellos y seguirá solo.",
  waitRepoShare: "Espera un hueco libre de este repositorio.",
  waitRepoShareRelease:
    "Espera un hueco libre: la versión {title} de {repo} vence el {due} y recibe más huecos.",
  waitRepoShareFavored: "Espera un hueco libre: {repo} tiene preferencia.",
  waitDesktop: "Espera el escritorio de «{target}», que ahora usa otro worker.",
  waitDesktopHere: "Espera el escritorio de este ordenador, que ahora usa otro worker.",
  waitDesktopPerson: "Espera a que nadie trabaje en «{target}».",
  waitDesktopPersonHere: "Espera a que nadie trabaje en este ordenador.",
  waitDesktopPermission:
    "Espera un permiso para las pruebas de escritorio en {target} y mientras hace otro trabajo.",
  waitDesktopPermissionHere:
    "Espera un permiso para las pruebas de escritorio en este ordenador y mientras hace otro trabajo.",
  waitDesktopHolder: "Ahora lo usa {holder}",
  waitDesktopNoOther: "Ningún otro ordenador puede encargarse ahora de las pruebas de escritorio.",
  desktopMoved: "Movido a «{target}» para las pruebas de escritorio.",
  emergencyStopFreed:
    "Gitoodo terminó «{program}» de esta ejecución (usaba demasiado disco), {freed} libres.",
  emergencyStop: "Gitoodo terminó «{program}» de esta ejecución (usaba demasiado disco).",
};

export const controlAr: Texts = {
  mergeTitle: "التحكم في الدمج",
  mergeSubtitle: "إيقاف طلبات السحب أو رفضها أو إطلاقها",
  mergeHint:
    "أوقف طلب سحب أو ارفضه قبل أن يدمجه المنسّق. لا يمكن من هنا سحب دمج تلقائي مفعّل مسبقًا على منصة الاستضافة.",
  mergeNone: "لا يوجد طلب سحب موقوف.",
  gateHeld: "موقوف",
  gateVetoed: "مرفوض",
  release: "إطلاق",
  releaseHint: "السماح بدمج {repo} #{number} مجددًا",
  hold: "إيقاف",
  veto: "رفض",
  holdHint: "ينتظر حتى تطلقه",
  vetoHint: "لا يُدمج، ويبلّغ المنسّق عن ذلك",
  repoLabel: "المستودع",
  pullLabel: "طلب السحب",
  pullInvalid: "أدخل رقم طلب السحب.",
  gateFailed: "تعذّر ضبط حالة الدمج: {message}",
  inReviewGate: "التحكم في الدمج",
  inReviewGateHint: "إيقاف طلب السحب الخاص بـ #{number} أو رفضه",
  rowPull: "PR #{number}",
  rowPullHint: "فتح طلب السحب #{number} على منصة الاستضافة",
  rowHoldHint: "إيقاف طلب السحب #{number}: ينتظر حتى تطلقه",
  rowVetoHint: "رفض طلب السحب #{number}: لا يُدمج",
  rowAutoMerge: "المنصة تدمج تلقائيًا، أوقفه هناك",
  rowAutoMergeHint:
    "الدمج التلقائي مفعّل على منصة الاستضافة. الإيقاف أو الرفض لم يعد يمنعه؛ لا يمنعه إلا إيقاف الدمج التلقائي على المنصة أو إغلاق طلب السحب.",
  rowResourceWait: "ينتظر {resource} حتى {time}",
  rowResourceWaitHint:
    "كان العامل ينتظر موردًا مشتركًا مشغولًا. تنتظر المشكلة خارج أي تشغيل دون أن تشغل مكانًا؛ ثم يتابع عامل من الفرع.",
  prWaitReviewSlot: "بانتظار مكان للمراجعة",
  prWaitReviewRunning: "المراجعة جارية",
  prWaitUpdateTurn: "دور التحديث بعد #{number}",
  prWaitUpdate: "بانتظار دوره في التحديث",
  prWaitHost: "بانتظار جهاز الفرع",
  prWaitApproval: "بانتظار الموافقة",
  prWaitChecks: "الفحوص جارية",
  prWaitConflicts: "تعارضات مع الفرع الأساسي",
  prWaitHint:
    "ما ينتظره دمج طلب السحب #{number} الآن. تمضي طلبات السحب المنتظرة حسب الأولوية وأسبقية المستودع ووقت الانتظار، وتأتي مراجعاتها قبل العمل الجديد.",
  activityTitle: "النشاط",
  activityHint: "كل كتابة على منصة الاستضافة، الأحدث أولًا",
  activityAll: "الكل",
  activityFilter: "التصفية حسب المستودع",
  activityEmpty: "لم تُسجَّل أي كتابة بعد.",
  activityLoading: "جارٍ تحميل السجل …",
  activityFailed: "تعذّرت قراءة السجل: {message}",
  activityRefresh: "تحديث",
  writeOk: "تم",
  writeFailed: "فشل",
  reasonTrusted: "مؤلف موثوق: جاهز دون موافقة",
  reasonApproved: "تمت الموافقة",
  reasonUntrusted: "تنتظر موافقتك",
  reasonUntrustedOpen: "الانتقال إلى الموافقة",
  reasonUntrustedHint: "المؤلف غير موثوق في هذا المستودع؛ لا يعمل Gitoodo عليها إلا بعد موافقتك.",
  reasonBacklog: "مفتوحة قبل تفعيل المستودع: بانتظار الاعتماد",
  reasonIncomplete: "الوصف قصير جدًا: طُلب توضيح",
  reasonUntrustedHintNamed:
    "{author} غير معروف كموثوق في هذا المستودع: بلا صلاحية كتابة، وليس ضمن المؤلفين الموثوقين لديك. لا يعمل Gitoodo عليها إلا بعد موافقتك.",
  reasonUntrustedHintDeleted:
    "حُذف الحساب الذي كتب هذه المشكلة، لذلك لم يعد بإمكان Gitoodo التحقق من صاحبه. لا يعمل Gitoodo عليها إلا بعد موافقتك.",
  reasonFollowUp: "اقتراح من عامل: بانتظار موافقتك",
  reasonFollowUpHint:
    "اقترح عامل هذه المشكلة؛ لا يعمل هذا المستودع على الاقتراحات إلا بعد موافقتك.",
  reasonApproveNow: "وافق الآن",
  reasonApproveBusy: "جارٍ الاعتماد …",
  reasonApproveDone: "تمت الموافقة: يضعها Gitoodo في قائمة الانتظار عند المزامنة التالية.",
  reasonApproveFailed: "تعذّرت الموافقة. حاول مرة أخرى.",
  reasonHostWait: "في انتظار جهاز عمل مناسب: {target}",
  reasonHostMissing:
    "ينتظر الجهاز «{target}» غير الموجود هنا. أطلق هذا الاسم على هذا الجهاز أو أعدّه جهاز عمل.",
  waitUnknownHost:
    "ينتظر الجهاز «{target}» غير الموجود هنا. أطلق هذا الاسم على هذا الجهاز أو أعدّه جهاز عمل.",
  waitNoPlatform:
    "ينتظر جهازًا مناسبًا ({target})؛ يبدأ فور توصيل جهاز. إن لم يتصل أي جهاز خلال ساعة، يزيل Gitoodo الوسم host: أو os:.",
  waitOsMismatch: "الوسوم متعارضة: {target} لا يتوافقان. احذف الوسم host: أو os:.",
  waitTestMachine:
    "بانتظار «{target}»: إنه جهاز اختبار لا تعمل عليه وكلاء الذكاء الاصطناعي أبدًا. وجّه الوسم host: إلى جهاز عمل، أو اجعله جهاز عمل من الإعدادات › أجهزة العمل.",
  waitOffline: "ينتظر جهاز العمل «{target}» الذي لا يستجيب. شغّله أو افحص الاتصال.",
  waitOfflineName:
    "ينتظر «{target}»: لا يمكن تحليل الاسم في هذه الشبكة. أزل الجهاز من الإعدادات ← أجهزة العمل والاختبار وأضفه من جديد بالاسم الصحيح أو بعنوان IP الخاص به.",
  waitOfflineAsleep:
    "ينتظر «{target}»: الجهاز لا يستجيب، فهو في وضع السكون أو مطفأ أو ليس في هذه الشبكة. أيقظه أو شغّله.",
  waitOfflineSsh:
    "ينتظر «{target}»: الجهاز في الشبكة، لكن خدمة SSH فيه لا تقبل أي اتصال. فعّل تسجيل الدخول عن بُعد (SSH) هناك.",
  waitOfflineLogin:
    "ينتظر «{target}»: الجهاز يرفض تسجيل الدخول. أزله من الإعدادات ← أجهزة العمل والاختبار وأضفه من جديد لإعداد تسجيل الدخول مرة أخرى.",
  waitOfflineHostKey:
    "ينتظر «{target}»: الجهاز يقدّم مفتاح مضيف غير المفتاح المؤكَّد. إذا أُعيد إعداده، فأزله من الإعدادات ← أجهزة العمل والاختبار وأضفه من جديد.",
  waitOfflineSatellite:
    "ينتظر «{target}»: الجهاز متاح، لكن Gitoodo لا يبدأ هناك. يعيد Gitoodo المحاولة تلقائيًا؛ وإذا استمر الأمر، فأعد تشغيل الجهاز.",
  waitSleeping: "بانتظار خروج «{target}» من وضع السكون.",
  waitMachinePaused:
    "ينتظر «{target}»: الجهاز متوقف مؤقتًا بعد بدء فاشل وسيعيد المحاولة تلقائيًا قريبًا.",
  waitDiskLow: "ينتظر «{target}»: القرص هناك ممتلئ تقريبًا. حرّر مساحة ليتابع العمل.",
  waitBuildBudget:
    "ينتظر «{target}»: لا يتسع بناء هذا المستودع هناك دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك في الإعدادات ← التخزين. سيبدأ حين يُفسح Gitoodo المجال.",
  waitUpdatePending:
    "ينتظر «{target}»: جهاز العمل يعمل بإصدار أقدم من Gitoodo ويجري تحديثه. بعد ذلك يتابع العمل تلقائيًا.",
  waitAgentMissing:
    "ينتظر «{target}»: وكيل البرمجة مفقود هناك أو غير مسجّل الدخول. ثبّته أو سجّل الدخول.",
  waitUsageGate: "ينتظر «{target}»: بلغ الوكيل حد الاستخدام.",
  waitLoginExpired:
    "ينتظر «{target}»: لم يعد تسجيل دخول الوكيل صالحًا هناك. سجّل الدخول من جديد على ذلك الجهاز.",
  waitLowMemory: "ينتظر «{target}»: الذاكرة المتاحة قليلة جدًا.",
  waitAtCapacity: "ينتظر مكانًا شاغرًا على «{target}».",
  waitHostLimit:
    "ينتظر «{target}»: يشغّل بالفعل العدد الأقصى من العمّال الذي حددته لهذا الجهاز ({max}).",
  waitGlobalLimit: "ينتظر حتى يقل عدد العمال قيد التشغيل (الحد الأقصى لكل أجهزة العمل).",
  waitToolMissing:
    "ينتظر جهازًا فيه {tools}: لا يملكه أي من الأجهزة المناسبة. ثبّته على أحدها وسيتابع تلقائيًا.",
  waitRepoShare: "ينتظر مكانًا شاغرًا لهذا المستودع.",
  waitRepoShareRelease:
    "ينتظر مكانًا شاغرًا: الإصدار {title} من {repo} يحين موعده في {due} ويحصل على أماكن أكثر.",
  waitRepoShareFavored: "ينتظر مكانًا شاغرًا: {repo} له الأسبقية.",
  waitDesktop: "ينتظر سطح مكتب «{target}» الذي يستخدمه عامل آخر الآن.",
  waitDesktopHere: "ينتظر سطح مكتب هذا الحاسوب الذي يستخدمه عامل آخر الآن.",
  waitDesktopPerson: "ينتظر حتى لا يعمل أحد على «{target}».",
  waitDesktopPersonHere: "ينتظر حتى لا يعمل أحد على هذا الحاسوب.",
  waitDesktopPermission:
    "ينتظر إذنًا لاختبارات سطح المكتب على {target} ويعمل على غيرها في الأثناء.",
  waitDesktopPermissionHere:
    "ينتظر إذنًا لاختبارات سطح المكتب على هذا الحاسوب ويعمل على غيرها في الأثناء.",
  waitDesktopHolder: "يستخدمه الآن {holder}",
  waitDesktopNoOther: "لا يستطيع أي حاسوب آخر تولّي اختبارات سطح المكتب الآن.",
  desktopMoved: "نُقل إلى «{target}» لاختبارات سطح المكتب.",
  emergencyStopFreed:
    "أنهى Gitoodo «{program}» من هذا التشغيل (استهلك مساحة قرص كبيرة)، وتحرّر {freed}.",
  emergencyStop: "أنهى Gitoodo «{program}» من هذا التشغيل (استهلك مساحة قرص كبيرة).",
};
