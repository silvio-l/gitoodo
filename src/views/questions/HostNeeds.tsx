// Ready issues that wait for a machine only the user can provide (#919): an unknown `host:` name,
// a named machine with another system than `os:`, a missing command, a machine whose agent login
// expired. Each line says in one sentence why Gitoodo cannot solve it alone and has one button,
// "Solve", like a stuck issue: it opens the ways out that fit the wait, the recommended one first
// (`hostQuestion`). Label changes go through the core; a setup opens the worker-machine assistant;
// a sign-in starts here where the app can, else shows the command to type on that machine;
// checking again asks the dispatcher; solving with an agent opens the person's own session.

import { useId, useState } from "react";
import { claudeLogin, dispatcherRecheck, dispatcherRecheckTools } from "../../core/api";
import { repoKey } from "../../core/repoGroups";
import { copyText } from "../../core/share";
import type { RepoModel } from "../../core/types";
import { t, tp, type MessageKey } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import type { NeedRef } from "../sidebar/repoActivity";
import { announceStarted } from "../agentSession/ownSessionModel";
import { requestHostSetup } from "../settings/hostSetupRequest";
import { CHECKOUT_FILES_SECTION } from "../settings/structure";
import { say, useNeedRun, useSolveStart } from "./needActions";
import {
  hostQuestion,
  issueOf,
  loginHere,
  needKey,
  type HostDoes,
  type HostWay,
} from "./needsModel";
import { NeedWays } from "./NeedWays";

type Login = Extract<HostDoes, { kind: "login" }>;

/** The command to sign in again on another machine, with a copy button. */
function LoginCommand({ login }: { readonly login: Login }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="need-line__command" data-testid="host-need-command">
      <span>{t("needs.loginCommand", { host: login.host })}</span>
      <code dir="ltr">{login.command}</code>
      <Button
        variant="secondary"
        data-testid="host-need-copy"
        onClick={() => {
          void copyText(login.command).then(setCopied);
        }}
      >
        {copied ? t("needs.copied") : t("needs.copy")}
      </Button>
    </div>
  );
}

/** What a line says after a way that does not end the wait at once: a check asked, a sign-in. */
interface Notice {
  readonly text: MessageKey;
  readonly alert: boolean;
}

export function HostNeeds({
  hosts,
  readModel,
}: {
  readonly hosts: readonly NeedRef[];
  readonly readModel: readonly RepoModel[];
}) {
  const router = useRouter();
  const need = useNeedRun();
  const solver = useSolveStart();
  const ids = useId();
  const [open, setOpen] = useState<string | null>(null);
  /** Issue keys whose sign-in shows its command. */
  const [command, setCommand] = useState<ReadonlySet<string>>(() => new Set());
  /** The issue whose check runs, and what each line said last. */
  const [checking, setChecking] = useState<string | null>(null);
  const [notices, setNotices] = useState<ReadonlyMap<string, Notice>>(() => new Map());
  const live = (
    <span className="visually-hidden" role="status" aria-live="polite">
      {need.announcement}
    </span>
  );
  const lines = hosts.flatMap((ref) => {
    const issue = issueOf(readModel, ref);
    const question = issue === undefined ? null : hostQuestion(issue);
    return question === null ? [] : [{ ref, title: issue?.title ?? "", question }];
  });

  const notice = (key: string, text: MessageKey, alert = false) => {
    setNotices((prev) => new Map([...prev, [key, { text, alert }]]));
  };

  const check = (key: string, ask: Promise<unknown>, done: MessageKey) => {
    setChecking(key);
    ask.then(
      () => {
        setChecking(null);
        setOpen(null);
        notice(key, done);
      },
      () => {
        setChecking(null);
        notice(key, "needs.recheckFailed", true);
      },
    );
  };

  const choose = (ref: NeedRef, way: HostWay) => {
    const { does } = way;
    const key = needKey(ref);
    switch (does.kind) {
      case "labels":
        need.run(ref, does.action);
        return;
      case "open":
        router.openRepo(repoKey(ref.account, ref.repo), ref.number);
        return;
      case "solve":
        solver.start(ref, (session) => {
          setOpen(null);
          announceStarted(session);
          router.openRepo(repoKey(session.account, session.repo));
        });
        return;
      case "setup":
        requestHostSetup({
          ...(does.name === undefined ? {} : { name: does.name }),
          ...(does.os === undefined ? {} : { os: does.os }),
        });
        router.openHosts();
        return;
      case "storage":
        router.openStorage();
        return;
      case "checkout_files":
        router.openRepoSettings(ref.account, ref.repo, CHECKOUT_FILES_SECTION);
        return;
      case "recheck_tools":
        check(key, dispatcherRecheckTools(), "needs.recheckToolsDone");
        return;
      case "recheck_login":
        check(key, dispatcherRecheck(does.agent), "needs.recheckLoginDone");
        return;
      case "login":
        if (loginHere(does)) {
          claudeLogin().then(
            () => {
              setOpen(null);
              notice(key, "needs.loginStarted");
            },
            () => {
              setCommand((prev) => new Set([...prev, key]));
            },
          );
        } else {
          setCommand((prev) => new Set([...prev, key]));
        }
    }
  };

  return (
    <>
      {live}
      {lines.length > 0 && (
        <section className="intake-bundle merge-blocks" data-testid="host-needs">
          <h3 className="intake-bundle__heading">
            {/* Waits that only need checkout files are no machine to provide (#2636). */}
            {tp(
              lines.every((line) => line.question.kind === "checkout_files")
                ? "needs.checkoutTitle"
                : "needs.hostsTitle",
              lines.length,
            )}
          </h3>
          <ul className="intake-bundle__rows">
            {lines.map(({ ref, title, question }) => {
              const key = needKey(ref);
              const busy = need.busy === key || solver.solving === key || checking === key;
              const expanded = open === key;
              const panel = `${ids}-${key}`;
              const login = question.ways.find((w) => w.does.kind === "login")?.does;
              const said = notices.get(key);
              return (
                <li
                  key={key}
                  className="merge-block need-line"
                  data-testid="host-need"
                  data-kind={question.kind}
                >
                  <div className="need-line__head">
                    <p className="merge-block__place need-line__place">{`${ref.repo} #${String(ref.number)}`}</p>
                    {title !== "" && (
                      <p className="need-line__title" title={title}>
                        {title}
                      </p>
                    )}
                  </div>
                  <div className="need-line__body">
                    <p className="need-line__why" data-testid="host-need-why">
                      {say(question.why)}
                      {question.detail !== null && ` ${say(question.detail)}`}
                    </p>
                    <div className="merge-block__actions">
                      <Button
                        variant={expanded ? "secondary" : "primary"}
                        aria-expanded={expanded}
                        aria-controls={expanded ? panel : undefined}
                        busy={busy}
                        data-testid="host-need-solve"
                        onClick={() => {
                          setOpen(expanded ? null : key);
                        }}
                      >
                        {busy ? t("needs.busy") : t("needs.solve")}
                      </Button>
                    </div>
                  </div>
                  {expanded && (
                    <NeedWays
                      id={panel}
                      label={t("needs.ways", { repo: ref.repo, number: ref.number })}
                      recommendFirst
                      testId="host-need-ways"
                      ways={question.ways.map((way) => ({
                        id: way.id,
                        label: say(way.label),
                        why: way.why === null ? null : say(way.why),
                        disabled: busy && way.does.kind !== "open",
                        testId: `host-need-way-${way.id}`,
                        onChoose: () => {
                          choose(ref, way);
                        },
                      }))}
                    />
                  )}
                  {login?.kind === "login" && command.has(key) && <LoginCommand login={login} />}
                  {said !== undefined && (
                    <p
                      className="merge-block__hint"
                      role={said.alert ? "alert" : "status"}
                      data-testid="host-need-notice"
                    >
                      {t(said.text)}
                    </p>
                  )}
                  {solver.error?.key === key && (
                    <p
                      className="merge-block__hint"
                      role="alert"
                      data-testid="host-need-solve-error"
                    >
                      {solver.error.text}
                    </p>
                  )}
                  {need.failed.has(key) && (
                    <p className="merge-block__hint" role="alert">
                      {t("needs.failed")}
                    </p>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      )}
    </>
  );
}
