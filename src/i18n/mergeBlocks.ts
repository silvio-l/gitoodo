import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Merges a repository setting refuses (#942): the card in "Fragen an mich" with the cause, its one
 * action "Allow the merge account", the link to the exact forge setting and the guide. A refusal
 * no rule explains and a run of server errors (#1880) say what was checked, quote the forge, and
 * offer "Open PR" and "Try again".
 */
export const mergeBlocks = defineMessages({
  de: {
    title: "Ein Merge geht nicht durch",
    place: "PR #{pull} in {repo} (Issue #{issue})",
    causeAllowlist: "Das Merge-Konto {login} darf nicht in {branch} mergen.",
    causeCheckMissing:
      "Der Pflicht-Check {checks} hat für diese PR kein Ergebnis gemeldet und auch nicht auf dem neuesten Commit von {branch} oder anderen offenen PRs. Ohne sein Ergebnis nimmt {branch} keinen Merge an.",
    causeApprovals: "{branch} verlangt {required} Freigaben, der Pull-Request hat {approvals}.",
    causeUnknown:
      "Die Forge hat den Merge in {branch} abgelehnt, und ihre Regeln erklären es nicht.",
    causeUnreadable:
      "Der Branch-Schutz von {branch} hat den Merge abgelehnt. Seine Regeln lassen sich nur mit Admin-Rechten lesen.",
    causeNotChecked:
      "Der Branch-Schutz von {branch} hat den Merge abgelehnt. Auf dieser Forge prüft Gitoodo die Regeln noch nicht.",
    hintAllowlist: "Trage {login} in der Regel „{rule}“ unter „Merge erlauben“ ein.",
    hintCheckMissing:
      "„Einrichtung prüfen“ zeigt alle Regeln des Repositorys, die den Autopiloten aufhalten, mit den Schritten dazu.",
    causeCheckMissingUnseen:
      "Der Pflicht-Check {checks} hat für diese PR kein Ergebnis gemeldet; ob er auf anderen Commits meldet, ließ sich nicht lesen. Ohne sein Ergebnis nimmt {branch} keinen Merge an.",
    missingWhat:
      "Ein Pflicht-Check ist eine Prüfung, deren Ergebnis die Regel von {branch} vor jedem Merge sehen will. Die Pipeline meldet es unter einem festen Namen, und genau dieser Name muss in der Regel stehen.",
    missingChoices: "Du hast zwei Möglichkeiten:",
    missingChoiceReport:
      "Die Pipeline meldet {checks}: Richte die CI so ein, dass sie ihr Ergebnis unter genau diesem Namen meldet, oder trage in der Regel den Namen ein, unter dem sie meldet. Die Prüfung schützt weiter jeden Merge.",
    missingChoiceDrop:
      "{checks} nicht mehr verlangen: nur, wenn es diese Prüfung nicht gibt. Dann mergt Gitoodo ohne sie, und was sie gefunden hätte, kommt ungeprüft in {branch}.",
    setupCheck: "Einrichtung prüfen",
    causeCheckNotRun:
      "Der Pflicht-Check {checks} meldet sich auf anderen Commits, für den neuesten Commit dieser PR lief er aber nicht. An der Einstellung liegt es nicht.",
    notRunTried:
      "Gitoodo hat die Prüfung für diesen Commit neu angestoßen (Versuche: {reruns}), ein Ergebnis kam trotzdem nicht.",
    notRunFailed:
      "Gitoodo konnte die Prüfung für diesen Commit nicht neu anstoßen: Die Forge hat es abgelehnt.",
    causeCheckBehind:
      "Der Pflicht-Check {checks} lief nicht, weil der Branch dieser PR hinter {branch} liegt und vermutlich älter ist als der Workflow. Deine Hausregeln verbieten Gitoodo, ihn nachzuziehen.",
    hintCheckBehind:
      "Hole {branch} in den Branch der PR (Rebase oder Merge) und pushe ihn. Sobald der Check grün ist, mergt Gitoodo.",
    hintCheckNotRun:
      "Stoße die Prüfung noch einmal an oder sieh in der PR nach, warum die Pipeline für diesen Commit nicht lief. Ein neuer Push startet sie ebenfalls. Sobald sie grün ist, mergt Gitoodo.",
    rerun: "Prüfung neu anstoßen",
    rerunRequested: "Gitoodo stößt die Prüfung gleich neu an.",
    hintApprovals: "Gib den Pull-Request frei oder senke die Zahl der nötigen Freigaben.",
    hintUnknown:
      "Öffne die PR auf der Forge und merge dort einmal von Hand – die Meldung dort nennt den Grund. Danach „Erneut versuchen“.",
    hintRule: "Prüfe die Regel des Branches {branch}.",
    causeServer: "Die Forge meldet beim Merge einen Serverfehler, mehrmals hintereinander.",
    causePromise:
      "Gitoodo hält den Merge an: Die Änderung berührt Zusagen des Repositorys, deren Prüfung für diese PR nicht bestanden hat.",
    promiseNotRun: "{promise}: nicht gelaufen",
    promiseFailed: "{promise}: fehlgeschlagen",
    hintPromise:
      "Gitoodo hat die Prüfung für diesen Stand nicht erfolgreich abgeschlossen. „Prüfung ausführen lassen“ schickt den Worker noch einmal los. „Trotzdem mergen“ gilt nur für diesen Commit; ein neuer Commit wird neu geprüft.",
    promiseRerun: "Prüfung ausführen lassen",
    promiseWaive: "Trotzdem mergen",
    promiseRequested: "Gitoodo setzt das gleich um.",
    hintServer:
      "Gitoodo versucht es weiter, in wachsenden Abständen. Hält der Fehler an, öffne die PR und sieh nach, ob die Forge sie mergen kann.",
    fineTitle: "Geprüft und in Ordnung:",
    fineAllowlist: "{login} darf mergen",
    fineChecks: "Die Pflicht-Checks sind grün",
    fineApprovals: "Die nötigen Freigaben liegen vor",
    fineUpToDate: "Der Branch ist auf dem Stand von {branch}",
    forgeSays: "Die Forge meldet: „{message}“",
    forgeSaysNothing: "Die Forge nennt keinen Grund.",
    openPull: "PR öffnen",
    retry: "Erneut versuchen",
    retryRequested: "Gitoodo versucht den Merge gleich noch einmal.",
    retryFailed: "Der neue Versuch ließ sich nicht anstoßen.",
    quiet:
      "Bis sich die Einstellung ändert, versucht Gitoodo keinen Merge und meldet nichts Neues.",
    allow: "Merge-Konto erlauben",
    allowing: "Wird erlaubt …",
    allowed: "Erlaubt. Gitoodo prüft die Regel erneut und mergt.",
    noAdmin:
      "Dein Konto darf diese Regel nicht ändern (Admin-Rechte nötig). Ändere sie in der Einstellung der Forge.",
    failed: "Die Regel ließ sich nicht ändern. Ändere sie in der Einstellung der Forge.",
    openSetting: "Einstellung öffnen",
    guide: "Branch-Regeln für den Autopiloten",
    guidePromises: "Zusagen des Repositorys",
  },
  en: {
    title: "A merge does not go through",
    place: "PR #{pull} in {repo} (issue #{issue})",
    causeAllowlist: "The merge account {login} may not merge into {branch}.",
    causeCheckMissing:
      "The required check {checks} reported no result for this pull request, nor on the newest commit of {branch} or other open pull requests. Without its result, {branch} accepts no merge.",
    causeApprovals: "{branch} needs {required} approvals; the pull request has {approvals}.",
    causeUnknown: "The forge refused the merge into {branch}, and its rules do not explain why.",
    causeUnreadable:
      "The branch protection of {branch} refused the merge. Its rules can only be read with admin rights.",
    causeNotChecked:
      "The branch protection of {branch} refused the merge. Gitoodo does not check the rules on this forge yet.",
    hintAllowlist: "Add {login} to “Allowed to merge” in the rule “{rule}”.",
    hintCheckMissing:
      "“Check the setup” shows every rule of the repository that holds the autopilot back, with the steps.",
    causeCheckMissingUnseen:
      "The required check {checks} reported no result for this pull request; whether it reports on other commits could not be read. Without its result, {branch} accepts no merge.",
    missingWhat:
      "A required check is a check whose result the rule of {branch} wants to see before every merge. The pipeline reports it under a fixed name, and the rule must list exactly that name.",
    missingChoices: "You have two choices:",
    missingChoiceReport:
      "Have the pipeline report {checks}: set CI up to report its result under exactly this name, or put the name it reports under into the rule. The check keeps guarding every merge.",
    missingChoiceDrop:
      "Stop requiring {checks}: only if this check does not exist. Gitoodo then merges without it, and what it would have caught reaches {branch} unchecked.",
    setupCheck: "Check the setup",
    causeCheckNotRun:
      "The required check {checks} reports on other commits, but it did not run for the newest commit of this pull request. The setting is fine.",
    notRunTried:
      "Gitoodo started the check again for this commit (attempts: {reruns}); still no result came.",
    notRunFailed: "Gitoodo could not start the check again for this commit: the forge refused.",
    causeCheckBehind:
      "The required check {checks} did not run because the branch of this pull request is behind {branch} and probably older than the workflow. Your house rules keep Gitoodo from updating it.",
    hintCheckBehind:
      "Bring {branch} into the pull request branch (rebase or merge) and push it. Once the check is green, Gitoodo merges.",
    hintCheckNotRun:
      "Start the check again, or look in the pull request why the pipeline did not run for this commit. A new push starts it too. Once it is green, Gitoodo merges.",
    rerun: "Start the check again",
    rerunRequested: "Gitoodo starts the check again shortly.",
    hintApprovals: "Approve the pull request, or lower the number of required approvals.",
    hintUnknown:
      "Open the pull request on the forge and merge it there once by hand – the message there names the reason. Then choose “Try again”.",
    hintRule: "Check the rule of the branch {branch}.",
    causeServer: "The forge answers the merge with a server error, several times in a row.",
    causePromise:
      "Gitoodo holds the merge: the change touches promises of the repository whose check did not pass for this PR.",
    promiseNotRun: "{promise}: not run",
    promiseFailed: "{promise}: failed",
    hintPromise:
      "Gitoodo could not get the check done for this commit on its own. “Run the check” sends the worker back once more. “Merge anyway” holds for this commit only; a new commit is checked again.",
    promiseRerun: "Run the check",
    promiseWaive: "Merge anyway",
    promiseRequested: "Gitoodo acts on it shortly.",
    hintServer:
      "Gitoodo keeps trying, at growing intervals. If the error stays, open the pull request and see whether the forge can merge it.",
    fineTitle: "Checked and fine:",
    fineAllowlist: "{login} may merge",
    fineChecks: "The required checks are green",
    fineApprovals: "The required approvals are there",
    fineUpToDate: "The branch is up to date with {branch}",
    forgeSays: "The forge says: “{message}”",
    forgeSaysNothing: "The forge gives no reason.",
    openPull: "Open PR",
    retry: "Try again",
    retryRequested: "Gitoodo tries the merge again shortly.",
    retryFailed: "The new attempt could not be started.",
    quiet: "Until the setting changes, Gitoodo attempts no merge and sends nothing new.",
    allow: "Allow the merge account",
    allowing: "Allowing …",
    allowed: "Allowed. Gitoodo checks the rule again and merges.",
    noAdmin:
      "Your account may not change this rule (admin rights needed). Change it in the forge setting.",
    failed: "The rule could not be changed. Change it in the forge setting.",
    openSetting: "Open the setting",
    guide: "Branch rules for the autopilot",
    guidePromises: "Repository promises",
  },
});

type Texts = Translation["mergeBlocks"];

export const mergeBlocksEs: Texts = {
  title: "Una fusión no se completa",
  place: "PR #{pull} en {repo} (issue #{issue})",
  causeAllowlist: "La cuenta de fusión {login} no puede fusionar en {branch}.",
  causeCheckMissing:
    "El check obligatorio {checks} no informó ningún resultado para este pull request, ni en el commit más reciente de {branch} ni en otros pull requests abiertos. Sin su resultado, {branch} no acepta ninguna fusión.",
  causeApprovals: "{branch} exige {required} aprobaciones; el pull request tiene {approvals}.",
  causeUnknown: "La forja rechazó la fusión en {branch} y sus reglas no lo explican.",
  causeUnreadable:
    "La protección de la rama {branch} rechazó la fusión. Sus reglas solo se pueden leer con permisos de administrador.",
  causeNotChecked:
    "La protección de la rama {branch} rechazó la fusión. Gitoodo aún no comprueba las reglas en esta forja.",
  hintAllowlist: "Añade {login} a «Permitido fusionar» en la regla «{rule}».",
  hintCheckMissing:
    "«Revisar la configuración» muestra todas las reglas del repositorio que frenan el piloto automático, con los pasos.",
  causeCheckMissingUnseen:
    "El check obligatorio {checks} no informó ningún resultado para este pull request; no se pudo leer si informa en otros commits. Sin su resultado, {branch} no acepta ninguna fusión.",
  missingWhat:
    "Un check obligatorio es una comprobación cuyo resultado la regla de {branch} quiere ver antes de cada fusión. La pipeline lo informa con un nombre fijo, y la regla debe indicar exactamente ese nombre.",
  missingChoices: "Tienes dos opciones:",
  missingChoiceReport:
    "Que la pipeline informe {checks}: configura la CI para que informe su resultado con exactamente este nombre, o pon en la regla el nombre con el que informa. La comprobación sigue protegiendo cada fusión.",
  missingChoiceDrop:
    "Dejar de exigir {checks}: solo si esta comprobación no existe. Después Gitoodo fusiona sin ella, y lo que habría detectado llega a {branch} sin comprobar.",
  setupCheck: "Revisar la configuración",
  causeCheckNotRun:
    "El check obligatorio {checks} informa en otros commits, pero no se ejecutó para el commit más reciente de este pull request. El ajuste está bien.",
  notRunTried:
    "Gitoodo volvió a lanzar la comprobación para este commit (intentos: {reruns}); aun así no llegó ningún resultado.",
  notRunFailed:
    "Gitoodo no pudo volver a lanzar la comprobación para este commit: la forja lo rechazó.",
  causeCheckBehind:
    "El check obligatorio {checks} no se ejecutó porque la rama de este pull request está por detrás de {branch} y probablemente es más antigua que el workflow. Las reglas de tu repositorio impiden que Gitoodo la actualice.",
  hintCheckBehind:
    "Incorpora {branch} a la rama del pull request (rebase o merge) y haz push. En cuanto el check esté en verde, Gitoodo fusiona.",
  hintCheckNotRun:
    "Vuelve a lanzar la comprobación o mira en el pull request por qué la pipeline no se ejecutó para este commit. Un nuevo push también la inicia. En cuanto esté en verde, Gitoodo fusiona.",
  rerun: "Volver a lanzar la comprobación",
  rerunRequested: "Gitoodo vuelve a lanzar la comprobación en breve.",
  hintApprovals: "Aprueba el pull request o reduce el número de aprobaciones necesarias.",
  hintUnknown:
    "Abre el pull request en la forja y fusiónalo allí una vez a mano: el mensaje de allí indica el motivo. Después elige «Reintentar».",
  hintRule: "Revisa la regla de la rama {branch}.",
  causeServer: "La forja responde a la fusión con un error del servidor, varias veces seguidas.",
  causePromise:
    "Gitoodo detiene la fusión: el cambio toca compromisos del repositorio cuya comprobación no pasó para esta PR.",
  promiseNotRun: "{promise}: no ejecutada",
  promiseFailed: "{promise}: fallida",
  hintPromise:
    "Gitoodo no logró completar la comprobación de este commit por sí solo. «Ejecutar la comprobación» vuelve a enviar al worker. «Fusionar igualmente» vale solo para este commit; un commit nuevo se comprueba de nuevo.",
  promiseRerun: "Ejecutar la comprobación",
  promiseWaive: "Fusionar igualmente",
  promiseRequested: "Gitoodo lo aplica en breve.",
  hintServer:
    "Gitoodo sigue intentándolo, con intervalos cada vez mayores. Si el error persiste, abre el pull request y comprueba si la forja puede fusionarlo.",
  fineTitle: "Comprobado y correcto:",
  fineAllowlist: "{login} puede fusionar",
  fineChecks: "Los checks obligatorios están en verde",
  fineApprovals: "Están las aprobaciones necesarias",
  fineUpToDate: "La rama está al día con {branch}",
  forgeSays: "La forja dice: «{message}»",
  forgeSaysNothing: "La forja no da ningún motivo.",
  openPull: "Abrir el PR",
  retry: "Reintentar",
  retryRequested: "Gitoodo volverá a intentar la fusión en breve.",
  retryFailed: "No se pudo iniciar el nuevo intento.",
  quiet: "Hasta que cambie el ajuste, Gitoodo no intenta fusionar ni envía avisos nuevos.",
  allow: "Permitir la cuenta de fusión",
  allowing: "Permitiendo…",
  allowed: "Permitido. Gitoodo vuelve a comprobar la regla y fusiona.",
  noAdmin:
    "Tu cuenta no puede cambiar esta regla (hacen falta permisos de administrador). Cámbiala en el ajuste de la forja.",
  failed: "No se pudo cambiar la regla. Cámbiala en el ajuste de la forja.",
  openSetting: "Abrir el ajuste",
  guide: "Reglas de rama para el piloto automático",
  guidePromises: "Compromisos del repositorio",
};

export const mergeBlocksZhHans: Texts = {
  title: "有一个合并无法完成",
  place: "{repo} 中的 PR #{pull}（Issue #{issue}）",
  causeAllowlist: "合并账户 {login} 无权合并到 {branch}。",
  causeCheckMissing:
    "必需检查 {checks} 未对此拉取请求报告任何结果，在 {branch} 的最新提交和其他打开的拉取请求上也没有。没有它的结果，{branch} 不接受任何合并。",
  causeApprovals: "{branch} 需要 {required} 个批准，该拉取请求有 {approvals} 个。",
  causeUnknown: "代码托管平台拒绝了合并到 {branch}，其规则也无法解释原因。",
  causeUnreadable: "{branch} 的分支保护拒绝了合并。其规则只有管理员权限才能读取。",
  causeNotChecked: "{branch} 的分支保护拒绝了合并。Gitoodo 尚不检查此代码托管平台上的规则。",
  hintAllowlist: "在规则“{rule}”的“允许合并”中添加 {login}。",
  hintCheckMissing: "“检查设置”会列出此 Repo 中所有阻碍自动驾驶的规则，并附上步骤。",
  causeCheckMissingUnseen:
    "必需检查 {checks} 未对此拉取请求报告任何结果；无法读取它是否在其他提交上报告。没有它的结果，{branch} 不接受任何合并。",
  missingWhat:
    "必需检查是 {branch} 的规则在每次合并前都要看到其结果的检查。流水线以固定名称报告它，规则中必须写入完全相同的名称。",
  missingChoices: "你有两个选择：",
  missingChoiceReport:
    "让流水线报告 {checks}：设置 CI，使其以完全相同的名称报告结果，或在规则中填写它实际报告时使用的名称。该检查会继续把关每次合并。",
  missingChoiceDrop:
    "不再要求 {checks}：仅当这个检查不存在时。之后 Gitoodo 会在没有它的情况下合并，它本应发现的问题会未经检查进入 {branch}。",
  setupCheck: "检查设置",
  causeCheckNotRun:
    "必需检查 {checks} 在其他提交上会报告，但没有针对此拉取请求的最新提交运行。设置没有问题。",
  notRunTried: "Gitoodo 已为此提交重新启动检查（尝试次数：{reruns}），但仍然没有结果。",
  notRunFailed: "Gitoodo 无法为此提交重新启动检查：代码托管平台拒绝了。",
  causeCheckBehind:
    "必需检查 {checks} 未运行，因为此拉取请求的分支落后于 {branch}，很可能比工作流还旧。Repo 的内部规则不允许 Gitoodo 更新它。",
  hintCheckBehind:
    "将 {branch} 合入拉取请求分支（变基或合并）并推送。检查通过后，Gitoodo 就会合并。",
  hintCheckNotRun:
    "再次启动检查，或在拉取请求中查看流水线为何没有为此提交运行。新的推送也会启动它。一旦通过，Gitoodo 就会合并。",
  rerun: "重新启动检查",
  rerunRequested: "Gitoodo 很快会重新启动检查。",
  hintApprovals: "批准该拉取请求，或降低所需的批准数量。",
  hintUnknown:
    "在代码托管平台上打开该拉取请求，并在那里手动合并一次——那里的消息会说明原因。然后选择“重试”。",
  hintRule: "检查分支 {branch} 的规则。",
  causeServer: "合并时代码托管平台连续多次报告服务器错误。",
  causePromise: "Gitoodo 暂停了合并：此更改涉及 Repo 的承诺，而其检查在此 PR 上未通过。",
  promiseNotRun: "{promise}：未运行",
  promiseFailed: "{promise}：失败",
  hintPromise:
    "Gitoodo 自己未能完成此提交的检查。“运行检查”会再次让 Worker 去执行。“仍然合并”只对此提交有效，新的提交会重新检查。",
  promiseRerun: "运行检查",
  promiseWaive: "仍然合并",
  promiseRequested: "Gitoodo 很快会处理。",
  hintServer:
    "Gitoodo 会以逐渐拉长的间隔继续尝试。如果错误持续，请打开拉取请求，查看代码托管平台能否合并它。",
  fineTitle: "已检查且正常：",
  fineAllowlist: "{login} 有权合并",
  fineChecks: "必需检查已通过",
  fineApprovals: "所需的批准已具备",
  fineUpToDate: "分支与 {branch} 保持同步",
  forgeSays: "代码托管平台的消息：“{message}”",
  forgeSaysNothing: "代码托管平台未给出原因。",
  openPull: "打开拉取请求",
  retry: "重试",
  retryRequested: "Gitoodo 很快会再次尝试合并。",
  retryFailed: "无法发起新的尝试。",
  quiet: "在设置更改之前，Gitoodo 不会尝试合并，也不会发送新通知。",
  allow: "允许合并账户",
  allowing: "正在允许…",
  allowed: "已允许。Gitoodo 会重新检查规则并合并。",
  noAdmin: "你的账户无权更改此规则（需要管理员权限）。请在代码托管平台的设置中更改。",
  failed: "无法更改该规则。请在代码托管平台的设置中更改。",
  openSetting: "打开设置",
  guide: "适用于自动驾驶的分支规则",
  guidePromises: "Repo 的承诺",
};

export const mergeBlocksHi: Texts = {
  title: "एक मर्ज पूरा नहीं हो रहा",
  place: "{repo} में PR #{pull} (इश्यू #{issue})",
  causeAllowlist: "मर्ज खाता {login} को {branch} में मर्ज करने की अनुमति नहीं है।",
  causeCheckMissing:
    "ज़रूरी चेक {checks} ने इस पुल रिक्वेस्ट के लिए कोई परिणाम रिपोर्ट नहीं किया, न ही {branch} के नवीनतम कमिट या दूसरी खुली पुल रिक्वेस्ट पर। इसके परिणाम के बिना {branch} कोई मर्ज स्वीकार नहीं करता।",
  causeApprovals: "{branch} को {required} स्वीकृतियाँ चाहिए; पुल रिक्वेस्ट के पास {approvals} हैं।",
  causeUnknown: "फ़ोर्ज ने {branch} में मर्ज अस्वीकार किया, और उसके नियम इसका कारण नहीं बताते।",
  causeUnreadable:
    "{branch} की ब्रांच सुरक्षा ने मर्ज अस्वीकार किया। इसके नियम केवल एडमिन अधिकारों से पढ़े जा सकते हैं।",
  causeNotChecked:
    "{branch} की ब्रांच सुरक्षा ने मर्ज अस्वीकार किया। Gitoodo इस फ़ोर्ज पर नियम अभी नहीं जाँचता।",
  hintAllowlist: "नियम “{rule}” में “मर्ज की अनुमति” के अंतर्गत {login} जोड़ें।",
  hintCheckMissing:
    "“सेटअप जाँचें” रिपो के वे सभी नियम दिखाता है जो ऑटोपायलट को रोकते हैं, कदमों के साथ।",
  causeCheckMissingUnseen:
    "ज़रूरी चेक {checks} ने इस पुल रिक्वेस्ट के लिए कोई परिणाम रिपोर्ट नहीं किया; यह दूसरे कमिट पर रिपोर्ट करता है या नहीं, यह पढ़ा नहीं जा सका। इसके परिणाम के बिना {branch} कोई मर्ज स्वीकार नहीं करता।",
  missingWhat:
    "ज़रूरी चेक वह जाँच है जिसका परिणाम {branch} का नियम हर मर्ज से पहले देखना चाहता है। पाइपलाइन इसे एक तय नाम से रिपोर्ट करती है, और नियम में ठीक वही नाम होना चाहिए।",
  missingChoices: "आपके पास दो विकल्प हैं:",
  missingChoiceReport:
    "पाइपलाइन से {checks} रिपोर्ट करवाएँ: CI को ऐसे सेट करें कि वह परिणाम ठीक इसी नाम से रिपोर्ट करे, या नियम में वह नाम डालें जिससे वह रिपोर्ट करती है। जाँच हर मर्ज की रक्षा करती रहती है।",
  missingChoiceDrop:
    "{checks} की माँग बंद करें: केवल तब, जब यह जाँच मौजूद ही न हो। तब Gitoodo इसके बिना मर्ज करता है, और जो यह पकड़ती, वह बिना जाँच के {branch} में पहुँचता है।",
  setupCheck: "सेटअप जाँचें",
  causeCheckNotRun:
    "ज़रूरी चेक {checks} दूसरे कमिट पर रिपोर्ट करता है, लेकिन इस पुल रिक्वेस्ट के नवीनतम कमिट के लिए नहीं चला। सेटिंग ठीक है।",
  notRunTried:
    "Gitoodo ने इस कमिट के लिए जाँच फिर से शुरू की (प्रयास: {reruns}), फिर भी कोई परिणाम नहीं आया।",
  notRunFailed: "Gitoodo इस कमिट के लिए जाँच फिर से शुरू नहीं कर सका: फ़ोर्ज ने मना कर दिया।",
  causeCheckBehind:
    "आवश्यक जाँच {checks} नहीं चली, क्योंकि इस पुल रिक्वेस्ट की ब्रांच {branch} से पीछे है और शायद वर्कफ़्लो से पुरानी है। आपके रिपॉज़िटरी के नियम Gitoodo को इसे अपडेट करने से रोकते हैं।",
  hintCheckBehind:
    "{branch} को पुल रिक्वेस्ट की ब्रांच में लाएँ (rebase या merge) और पुश करें। जाँच पास होते ही Gitoodo मर्ज करेगा।",
  hintCheckNotRun:
    "जाँच फिर से शुरू करें, या पुल रिक्वेस्ट में देखें कि पाइपलाइन इस कमिट के लिए क्यों नहीं चली। नया पुश भी इसे शुरू करता है। सफल होते ही Gitoodo मर्ज करता है।",
  rerun: "जाँच फिर से शुरू करें",
  rerunRequested: "Gitoodo जल्द ही जाँच फिर से शुरू करेगा।",
  hintApprovals: "पुल रिक्वेस्ट स्वीकृत करें, या ज़रूरी स्वीकृतियों की संख्या घटाएँ।",
  hintUnknown:
    "फ़ोर्ज पर पुल रिक्वेस्ट खोलें और वहाँ एक बार हाथ से मर्ज करें – वहाँ का संदेश कारण बताता है। फिर “फिर से प्रयास करें” चुनें।",
  hintRule: "ब्रांच {branch} का नियम जाँचें।",
  causeServer: "मर्ज पर फ़ोर्ज बार-बार सर्वर त्रुटि लौटा रहा है।",
  causePromise:
    "Gitoodo ने मर्ज रोका है: बदलाव रिपॉज़िटरी के उन वादों को छूता है जिनकी जाँच इस PR के लिए सफल नहीं हुई।",
  promiseNotRun: "{promise}: नहीं चली",
  promiseFailed: "{promise}: विफल",
  hintPromise:
    "Gitoodo इस कमिट की जाँच ख़ुद पूरी नहीं कर सका। „जाँच चलवाएँ“ वर्कर को एक बार फिर भेजता है। „फिर भी मर्ज करें“ सिर्फ़ इसी कमिट पर लागू होता है; नया कमिट दोबारा जाँचा जाता है।",
  promiseRerun: "जाँच चलवाएँ",
  promiseWaive: "फिर भी मर्ज करें",
  promiseRequested: "Gitoodo जल्द ही इसे लागू करेगा।",
  hintServer:
    "Gitoodo बढ़ते अंतराल पर प्रयास करता रहता है। अगर त्रुटि बनी रहे, तो पुल रिक्वेस्ट खोलें और देखें कि फ़ोर्ज उसे मर्ज कर सकता है या नहीं।",
  fineTitle: "जाँचा गया और ठीक है:",
  fineAllowlist: "{login} को मर्ज करने की अनुमति है",
  fineChecks: "ज़रूरी चेक सफल हैं",
  fineApprovals: "ज़रूरी स्वीकृतियाँ मौजूद हैं",
  fineUpToDate: "ब्रांच {branch} के साथ अद्यतन है",
  forgeSays: "फ़ोर्ज का संदेश: “{message}”",
  forgeSaysNothing: "फ़ोर्ज कोई कारण नहीं बताता।",
  openPull: "PR खोलें",
  retry: "फिर से प्रयास करें",
  retryRequested: "Gitoodo जल्द ही मर्ज का फिर से प्रयास करेगा।",
  retryFailed: "नया प्रयास शुरू नहीं हो सका।",
  quiet: "सेटिंग बदलने तक Gitoodo मर्ज का प्रयास नहीं करता और कोई नई सूचना नहीं भेजता।",
  allow: "मर्ज खाते को अनुमति दें",
  allowing: "अनुमति दी जा रही है…",
  allowed: "अनुमति दी गई। Gitoodo नियम फिर से जाँचता है और मर्ज करता है।",
  noAdmin: "आपका खाता यह नियम नहीं बदल सकता (एडमिन अधिकार चाहिए)। इसे फ़ोर्ज की सेटिंग में बदलें।",
  failed: "नियम बदला नहीं जा सका। इसे फ़ोर्ज की सेटिंग में बदलें।",
  openSetting: "सेटिंग खोलें",
  guide: "ऑटोपायलट के लिए ब्रांच नियम",
  guidePromises: "रिपॉज़िटरी के वादे",
};

export const mergeBlocksAr: Texts = {
  title: "دمجٌ لا يكتمل",
  place: "طلب السحب #{pull} في {repo} (المسألة #{issue})",
  causeAllowlist: "حساب الدمج {login} غير مسموح له بالدمج في {branch}.",
  causeCheckMissing:
    "لم يُبلِغ الفحص الإلزامي {checks} عن أي نتيجة لطلب السحب هذا، ولا على أحدث إيداع في {branch} أو في طلبات السحب المفتوحة الأخرى. ومن دون نتيجته لا يقبل {branch} أي دمج.",
  causeApprovals: "يتطلب {branch} عدد {required} من الموافقات، ولطلب السحب {approvals}.",
  causeUnknown: "رفضت المنصة الدمج في {branch}، وقواعدها لا تفسّر السبب.",
  causeUnreadable: "رفضت حماية الفرع {branch} الدمج. لا تُقرأ قواعدها إلا بصلاحيات المسؤول.",
  causeNotChecked: "رفضت حماية الفرع {branch} الدمج. لا يفحص Gitoodo القواعد على هذه المنصة بعد.",
  hintAllowlist: "أضف {login} إلى «مسموح له بالدمج» في القاعدة «{rule}».",
  hintCheckMissing: "يعرض «فحص الإعداد» كل قواعد المستودع التي تعيق الطيار الآلي، مع الخطوات.",
  causeCheckMissingUnseen:
    "لم يُبلِغ الفحص الإلزامي {checks} عن أي نتيجة لطلب السحب هذا، وتعذّرت قراءة ما إذا كان يُبلِغ على إيداعات أخرى. ومن دون نتيجته لا يقبل {branch} أي دمج.",
  missingWhat:
    "الفحص الإلزامي فحصٌ تريد قاعدة {branch} رؤية نتيجته قبل كل دمج. يُبلِغ عنه خط المعالجة باسم ثابت، ويجب أن تذكر القاعدة هذا الاسم نفسه تمامًا.",
  missingChoices: "أمامك خياران:",
  missingChoiceReport:
    "اجعل خط المعالجة يُبلِغ عن {checks}: اضبط CI لتُبلِغ عن نتيجتها بهذا الاسم تمامًا، أو ضع في القاعدة الاسم الذي تُبلِغ به. يبقى الفحص يحمي كل دمج.",
  missingChoiceDrop:
    "التوقف عن طلب {checks}: فقط إن لم يكن هذا الفحص موجودًا. بعدها يدمج Gitoodo من دونه، وما كان سيكتشفه يصل إلى {branch} دون فحص.",
  setupCheck: "فحص الإعداد",
  causeCheckNotRun:
    "الفحص الإلزامي {checks} يُبلِغ على إيداعات أخرى، لكنه لم يعمل لأحدث إيداع في طلب السحب هذا. الإعداد سليم.",
  notRunTried:
    "أعاد Gitoodo تشغيل الفحص لهذا الإيداع (المحاولات: {reruns})، ومع ذلك لم تصل أي نتيجة.",
  notRunFailed: "تعذّر على Gitoodo إعادة تشغيل الفحص لهذا الإيداع: رفضت المنصة ذلك.",
  causeCheckBehind:
    "لم يعمل الفحص المطلوب {checks} لأن فرع طلب السحب هذا متأخر عن {branch} وربما أقدم من سير العمل. قواعد المستودع تمنع Gitoodo من تحديثه.",
  hintCheckBehind:
    "أدخل {branch} في فرع طلب السحب (rebase أو merge) ثم ادفعه. عندما ينجح الفحص سيدمج Gitoodo.",
  hintCheckNotRun:
    "أعد تشغيل الفحص، أو انظر في طلب السحب لماذا لم يعمل خط المعالجة لهذا الإيداع. الدفع الجديد يشغّله أيضًا. وبمجرد نجاحه يدمج Gitoodo.",
  rerun: "إعادة تشغيل الفحص",
  rerunRequested: "سيعيد Gitoodo تشغيل الفحص قريبًا.",
  hintApprovals: "وافق على طلب السحب، أو خفّض عدد الموافقات المطلوبة.",
  hintUnknown:
    "افتح طلب السحب على المنصة وادمجه هناك يدويًا مرة واحدة – الرسالة هناك تذكر السبب. ثم اختر «إعادة المحاولة».",
  hintRule: "تحقّق من قاعدة الفرع {branch}.",
  causeServer: "تردّ المنصة على الدمج بخطأ في الخادم مرارًا.",
  causePromise: "أوقف Gitoodo الدمج: يمسّ التغيير تعهدات للمستودع لم ينجح فحصها في طلب السحب هذا.",
  promiseNotRun: "{promise}: لم يُشغَّل",
  promiseFailed: "{promise}: فشل",
  hintPromise:
    "لم يتمكن Gitoodo من إتمام فحص هذا الإيداع بنفسه. «تشغيل الفحص» يعيد العامل مرة أخرى. «الدمج على أي حال» يسري على هذا الإيداع فقط؛ ويُفحص أي إيداع جديد من جديد.",
  promiseRerun: "تشغيل الفحص",
  promiseWaive: "الدمج على أي حال",
  promiseRequested: "سينفّذ Gitoodo ذلك قريبًا.",
  hintServer:
    "يواصل Gitoodo المحاولة على فترات متزايدة. إن استمر الخطأ، افتح طلب السحب وتحقّق مما إذا كانت المنصة تستطيع دمجه.",
  fineTitle: "تم فحصه وهو سليم:",
  fineAllowlist: "يحق لـ {login} الدمج",
  fineChecks: "الفحوص الإلزامية ناجحة",
  fineApprovals: "الموافقات المطلوبة متوفرة",
  fineUpToDate: "الفرع محدَّث مع {branch}",
  forgeSays: "رسالة المنصة: «{message}»",
  forgeSaysNothing: "لا تذكر المنصة سببًا.",
  openPull: "فتح طلب السحب",
  retry: "إعادة المحاولة",
  retryRequested: "سيحاول Gitoodo الدمج مجددًا قريبًا.",
  retryFailed: "تعذّر بدء محاولة جديدة.",
  quiet: "إلى أن يتغيّر الإعداد، لا يحاول Gitoodo الدمج ولا يرسل تنبيهات جديدة.",
  allow: "السماح لحساب الدمج",
  allowing: "جارٍ السماح…",
  allowed: "تم السماح. يفحص Gitoodo القاعدة من جديد ويدمج.",
  noAdmin: "لا يحق لحسابك تغيير هذه القاعدة (تلزم صلاحيات المسؤول). غيّرها في إعداد المنصة.",
  failed: "تعذّر تغيير القاعدة. غيّرها في إعداد المنصة.",
  openSetting: "فتح الإعداد",
  guide: "قواعد الفروع التي تناسب الطيار الآلي",
  guidePromises: "تعهدات المستودع",
};
