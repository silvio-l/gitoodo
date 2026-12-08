import { describe, expect, it } from "vitest";
import type { CreatePlan, RepoResult, StepResult } from "../../core/workerApi";
import { LANGS, tIn } from "../../i18n";
import {
  adminScopeText,
  CREATE_STEPS,
  canCreateOn,
  creatable,
  elevationField,
  elevationWays,
  guideReason,
  initialRun,
  inputProblem,
  leftoverText,
  leftovers,
  nextStep,
  setupErrorText,
  setupMode,
  stepOutcome,
  stepStatus,
  validEmail,
  validLogin,
  withEvent,
  withResult,
  withState,
} from "./createModel";

const plan = (over: Partial<CreatePlan> = {}): CreatePlan => ({
  host: "https://code.example",
  kind: "gitea",
  admin: "alice",
  admin_id: "acc-1",
  unavailable: null,
  login: "alice-gitoodo",
  email: "alice+gitoodo@example.org",
  repos: ["acme/app"],
  scopes: ["read:user", "write:repository", "write:issue"],
  ...over,
});

const result = (repos: readonly RepoResult[] = []): StepResult => ({
  repos,
  created: false,
  overview: null,
});

const repo = (status: RepoResult["status"], detail: string | null = null): RepoResult => ({
  repo: "acme/app",
  status,
  detail,
});

describe("automatic worker account", () => {
  it("is offered only to an admin and never on GitHub", () => {
    expect(creatable(plan())).toBe(true);
    expect(creatable(plan({ kind: "gitlab" }))).toBe(true);
    expect(creatable(plan({ unavailable: "not_admin" }))).toBe(false);
    expect(creatable(plan({ unavailable: "no_admin_scope" }))).toBe(false);
    expect(creatable(plan({ kind: "github", unavailable: null }))).toBe(false);
    expect(canCreateOn("github")).toBe(false);
  });

  it("puts the automatic card first wherever it is possible", () => {
    // Admin with an admin-scoped token: Gitoodo creates the account.
    expect(setupMode(plan())).toBe("auto");
    expect(setupMode(plan({ kind: "gitlab" }))).toBe("auto");
    // Admin whose token lacks the scope: still automatic, with admin rights lent once.
    expect(setupMode(plan({ unavailable: "no_admin_scope" }))).toBe("elevate");
    expect(setupMode(plan({ kind: "gitlab", unavailable: "no_admin_scope" }))).toBe("elevate");
    // No administrator, GitHub, plan unreadable: the guide, with one line why.
    expect(setupMode(plan({ unavailable: "not_admin" }))).toBe("guide");
    expect(setupMode(plan({ kind: "github", unavailable: "forge" }))).toBe("guide");
    expect(setupMode(null)).toBe("guide");
    expect(guideReason(plan({ unavailable: "not_admin" }), false)).toBe(
      "workerAccount.whyNotAdmin",
    );
    expect(guideReason(plan({ kind: "github", unavailable: "forge" }), false)).toBe(
      "workerAccount.whyGithub",
    );
    expect(guideReason(null, true)).toBe("workerAccount.createPlanFailed");
    expect(guideReason(plan(), false)).toBeNull();
  });

  it("lends admin rights by password only on Forgejo/Gitea", () => {
    expect(elevationWays("gitea")).toEqual(["password", "token"]);
    expect(elevationWays("gitlab")).toEqual(["token"]);
  });

  it("names the admin scope in the token wizard per forge", () => {
    expect(adminScopeText("gitea", "optional")).toBe("workerAccount.adminScopeOptional");
    expect(adminScopeText("gitea", "needed")).toBe("workerAccount.adminScopeNeeded");
    expect(adminScopeText("gitlab", "optional")).toBe("workerAccount.adminScopeOptionalGitlab");
    expect(adminScopeText("gitlab", "needed")).toBe("workerAccount.adminScopeNeededGitlab");
  });

  it("says in the step header who sets the worker account up", () => {
    expect(stepStatus([])).toBeNull();
    expect(stepStatus(["auto", "checking"])).toBeNull();
    expect(stepStatus(["elevate"])).toBe("workerAccount.statusAuto");
    expect(stepStatus(["guide", "auto"])).toBe("workerAccount.statusAuto");
    expect(stepStatus(["guide"])).toBe("workerAccount.statusGuide");
    expect(stepStatus(["ready", "guide"])).toBe("workerAccount.statusGuide");
    expect(stepStatus(["ready", "ready"])).toBe("workerAccount.statusReady");
  });

  it("follows a run's progress messages", () => {
    let run = withEvent(initialRun(), { event: "started", step: "user" });
    expect(run.states.user).toBe("running");
    run = withEvent(run, { event: "finished", step: "user", result: result() });
    run = withEvent(run, { event: "started", step: "access" });
    run = withEvent(run, { event: "failed", step: "access", error: { kind: "worker_setup" } });
    expect(run.states).toEqual({
      user: "done",
      access: "failed",
      merge: "waiting",
      token: "waiting",
    });
    expect(nextStep(run)).toBe("access");
  });

  it("links a refused elevation to its field and names it", () => {
    const err = (reason: string) => ({ kind: "worker_setup", reason, message: "" });
    expect(elevationField(err("wrong_password"))).toBe("password");
    expect(elevationField(err("password_blocked"))).toBe("password");
    expect(elevationField(err("otp_required"))).toBe("otp");
    expect(elevationField(err("otp_invalid"))).toBe("otp");
    expect(elevationField(err("token_not_admin"))).toBe("token");
    expect(elevationField(err("unreachable"))).toBeNull();
    expect(elevationField({ kind: "keychain" })).toBeNull();
    expect(setupErrorText(err("otp_required"), "w").key).toBe("workerAccount.errOtpRequired");
    expect(setupErrorText(err("otp_invalid"), "w").key).toBe("workerAccount.errOtpInvalid");
    expect(setupErrorText(err("wrong_password"), "w").key).toBe("workerAccount.errWrongPassword");
    expect(setupErrorText(err("password_blocked"), "w").key).toBe(
      "workerAccount.errPasswordBlocked",
    );
    expect(setupErrorText(err("token_not_admin"), "w").key).toBe("workerAccount.errTokenNotAdmin");
  });

  it("checks login and email like the core", () => {
    for (const ok of ["alice-gitoodo", "a", "gitoodo_worker.2"]) expect(validLogin(ok)).toBe(true);
    for (const bad of ["", "-a", "a-", "a--b", "a b", "x.git", "a".repeat(40), "ümlaut"]) {
      expect(validLogin(bad)).toBe(false);
    }
    expect(validEmail("a+b@c.de")).toBe(true);
    for (const bad of ["", "a@b", "@c.de", "a@.de", "a@c.de.", "a b@c.de", "a@b@c.de"]) {
      expect(validEmail(bad)).toBe(false);
    }
    expect(inputProblem(" alice-gitoodo ", "a@b.de")).toBeNull();
    expect(inputProblem("-x", "a@b.de")).toBe("login");
    expect(inputProblem("x", "nope")).toBe("email");
  });

  it("runs the steps in order, the token last", () => {
    expect(CREATE_STEPS).toEqual(["user", "access", "merge", "token"]);
    let run = initialRun();
    expect(nextStep(run)).toBe("user");
    run = withResult(run, "user", result());
    run = withState(run, "access", "running");
    expect(nextStep(run)).toBe("access");
    run = withResult(run, "access", result([repo("done", "write")]));
    run = withResult(run, "merge", result([repo("manual", "merge_nobody")]));
    expect(run.states.merge).toBe("attention");
    expect(nextStep(run)).toBe("token");
    run = withResult(run, "token", result());
    expect(nextStep(run)).toBeNull();
  });

  it("stops at a failed repository and resumes there", () => {
    let run = withResult(initialRun(), "user", result());
    run = withResult(run, "access", result([repo("done"), repo("failed", "403")]));
    expect(run.states.access).toBe("failed");
    expect(nextStep(run)).toBe("access");
    expect(leftovers(run)).toHaveLength(1);
    run = withResult(run, "access", result([repo("unchanged"), repo("done")]));
    expect(nextStep(run)).toBe("merge");
    expect(leftovers(run)).toHaveLength(0);
  });

  it("reads a step's outcome from its repositories", () => {
    expect(stepOutcome(result())).toBe("done");
    expect(stepOutcome(result([repo("unchanged")]))).toBe("done");
    expect(stepOutcome(result([repo("manual", "accept_invitation")]))).toBe("attention");
    expect(stepOutcome(result([repo("manual"), repo("failed")]))).toBe("failed");
  });

  it("names what is left in words", () => {
    expect(leftoverText(repo("manual", "accept_invitation")).key).toBe(
      "workerAccount.repoAcceptInvitation",
    );
    expect(leftoverText(repo("manual", "merge_nobody")).key).toBe("workerAccount.repoMergeNobody");
    expect(leftoverText(repo("manual", "merge_rule")).key).toBe("workerAccount.repoMergeRule");
    expect(leftoverText(repo("failed", "rejected (422)"))).toEqual({
      key: "workerAccount.repoFailed",
      vars: { repo: "acme/app", reason: "rejected (422)" },
    });
  });

  it("turns setup errors into their own texts and keeps the forge reason", () => {
    const err = (reason: string, message = "") => ({ kind: "worker_setup", reason, message });
    expect(setupErrorText(err("login_taken"), "w")).toEqual({
      key: "workerAccount.createLoginTaken",
      vars: { login: "w" },
    });
    expect(setupErrorText(err("forbidden"), "w").key).toBe("workerAccount.errForbidden");
    expect(setupErrorText(err("forge", "email already used"), "w")).toEqual({
      key: "workerAccount.errForge",
      vars: { message: "email already used" },
    });
    expect(setupErrorText({ kind: "keychain", message: "x" }, "w").key).toBe(
      "workerAccount.errKeychain",
    );
    expect(setupErrorText("boom", "w").key).toBe("workerAccount.errUnknown");
  });

  it("has every new text in every language", () => {
    const keys = [
      "workerAccount.createTitle",
      "workerAccount.createSumUser",
      "workerAccount.createStepToken",
      "workerAccount.grantHintGithub",
      "onboarding.accountOrchestratorHint",
      "workerAccount.statusAuto",
      "workerAccount.statusGuide",
      "workerAccount.whyNotAdmin",
      "workerAccount.manualShow",
      "workerAccount.elevateTitle",
      "workerAccount.elevatePassword",
      "workerAccount.elevateOtp",
      "workerAccount.elevateTokenTextGitlab",
      "workerAccount.elevateRenew",
      "workerAccount.elevateTokenLeft",
      "workerAccount.errOtpRequired",
      "workerAccount.adminScopeOptional",
      "workerAccount.adminScopeNeededGitlab",
      "onboarding.accountReplace",
      "replaceToken.accountAction",
    ] as const;
    for (const lang of LANGS) {
      for (const key of keys) {
        const text = tIn(lang, key);
        expect(text, `${lang} ${key}`).not.toBe(key);
        expect(text.length).toBeGreaterThan(0);
      }
      // Placeholders survive translation; scope names stay as the forge writes them.
      expect(tIn(lang, "workerAccount.elevatePassword")).toMatch(
        /\{admin\}.*\{host\}|\{host\}.*\{admin\}/,
      );
      expect(tIn(lang, "workerAccount.elevateTokenLeft")).toContain("{name}");
      expect(tIn(lang, "workerAccount.adminScopeNeeded")).toContain("admin");
      expect(tIn(lang, "replaceToken.accountAction")).toContain("{account}");
      // The onboarding hint names the step by its title.
      expect(tIn(lang, "onboarding.accountOrchestratorHint")).toContain(
        tIn(lang, "workerAccount.stepTitle"),
      );
    }
  });
});
