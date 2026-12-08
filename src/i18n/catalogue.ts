import { skills } from "./skills";
import { prompts } from "./prompts";
import { memory } from "./memory";
import { agentsPage } from "./agentsPage";
import { rights } from "./rights";
// German and English source texts of all namespaces, and the shape every other language follows.

import { about } from "./about";
import { picker } from "./picker";
import { agentSession } from "./agentSession";
import { board } from "./board";
import { control } from "./control";
import { settingsNav } from "./settingsNav";
import { assist } from "./assist";
import { chatTriggers } from "./chatTriggers";
import { automations } from "./automations";
import { dashboard } from "./dashboard";
import { dashSearch } from "./dashSearch";
import type { Shape } from "./define";
import { detail } from "./detail";
import { feedback } from "./feedback";
import { filter } from "./filter";
import { help } from "./help";
import { hosts } from "./hosts";
import { wakeDevices } from "./wakeDevices";
import { native } from "./native";
import { onboarding } from "./onboarding";
import { permissions } from "./permissions";
import { reminder } from "./reminder";
import { overview } from "./overview";
import { kpi } from "./kpi";
import { review } from "./review";
import { health } from "./health";
import { doctor } from "./doctor";
import { questions } from "./questions";
import { projectSetup } from "./projectSetup";
import { readiness } from "./readiness";
import { repoDetail } from "./repoDetail";
import { repoItems } from "./repoItems";
import { tasks } from "./tasks";
import { services } from "./services";
import { settings } from "./settings";
import { setup } from "./setup";
import { shell } from "./shell";
import { shortcuts } from "./shortcuts";
import { support } from "./support";
import { guide } from "./guide";
import { tour } from "./tour";
import { usage } from "./usage";
import { limits } from "./limits";
import { quit } from "./quit";
import { crash } from "./crash";
import { triage } from "./triage";
import { prReview } from "./prReview";
import { repoContext } from "./repoContext";
import { trust } from "./trust";
import { halt } from "./halt";
import { palette } from "./palette";
import { selfUpdate } from "./selfUpdate";
import { mobile } from "./mobile";
import { mobileHelp } from "./mobileHelp";
import { workerBar } from "./workerBar";
import { startup } from "./startup";
import { startDialog } from "./startDialog";
import { repoRemove } from "./repoRemove";
import { replaceToken } from "./replaceToken";
import { annotate } from "./annotate";
import { files } from "./files";
import { interview } from "./interview";
import { workers } from "./workers";
import { ownSession } from "./ownSession";
import { copies } from "./copies";
import { workerAccount } from "./workerAccount";
import { hygiene } from "./hygiene";
import { storage } from "./storage";
import { releasePick } from "./releasePick";
import { releasePlan } from "./releasePlan";
import { releaseFocus } from "./releaseFocus";
import { releaseBatch } from "./releaseBatch";
import { releaseMembers } from "./releaseMembers";
import { releaseMenu } from "./releaseMenu";
import { releaseRemove } from "./releaseRemove";
import { releaseRun } from "./releaseRun";
import { releaseSetup } from "./releaseSetup";
import { mergeBlocks } from "./mergeBlocks";
import { memoryInbox } from "./memoryInbox";
import { knowledge } from "./knowledge";
import { houseRules } from "./houseRules";
import { pullCare } from "./pullCare";
import { promises } from "./promises";
import { approvalPolicy } from "./approvalPolicy";
import { needs } from "./needs";
import { repoSettings } from "./repoSettings";
import { newTask } from "./newTask";
import { reply } from "./reply";
import { inquiry } from "./inquiry";
import { bugReport } from "./bugReport";
import { weight } from "./weight";
import { blockade } from "./blockade";
import { satelliteFiles } from "./satelliteFiles";
import { ciRunner } from "./ciRunner";

export const catalogue = {
  about,
  picker,
  skills,
  prompts,
  memory,
  agentsPage,
  rights,
  shell,
  questions,
  dashboard,
  dashSearch,
  detail,
  settings,
  filter,
  permissions,
  native,
  support,
  reminder,
  onboarding,
  help,
  feedback,
  setup,
  readiness,
  projectSetup,
  repoDetail,
  repoItems,
  tasks,
  automations,
  hosts,
  wakeDevices,
  assist,
  shortcuts,
  chatTriggers,
  agentSession,
  settingsNav,
  overview,
  kpi,
  review,
  board,
  control,
  health,
  doctor,
  services,
  guide,
  tour,
  usage,
  limits,
  quit,
  crash,
  triage,
  prReview,
  repoContext,
  trust,
  halt,
  palette,
  selfUpdate,
  mobile,
  mobileHelp,
  startup,
  startDialog,
  repoRemove,
  replaceToken,
  workers,
  ownSession,
  copies,
  workerAccount,
  hygiene,
  storage,
  releasePlan,
  releaseRemove,
  releaseMenu,
  releasePick,
  releaseFocus,
  releaseBatch,
  releaseMembers,
  releaseRun,
  releaseSetup,
  mergeBlocks,
  memoryInbox,
  knowledge,
  houseRules,
  pullCare,
  promises,
  approvalPolicy,
  needs,
  repoSettings,
  newTask,
  reply,
  inquiry,
  bugReport,
  annotate,
  files,
  interview,
  workerBar,
  weight,
  blockade,
  satelliteFiles,
  ciRunner,
};

export type Catalogue = typeof catalogue;

/** One complete language: every namespace with exactly the keys of the German source. */
export type Translation = { readonly [N in keyof Catalogue]: Shape<Catalogue[N]["de"]> };
