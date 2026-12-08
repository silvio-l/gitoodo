// "Take my setup along" in a worker machine's card: one switch; one line with one action when
// something blocks; what goes along (and what stays here, and why) only on demand. Credentials
// appear by name only, each with its own switch; no value ever reaches the app.

import { useState } from "react";
import { t } from "../../i18n";
import {
  hostCarryList,
  type CarryCredential,
  type CarryHostStatus,
  type CarryList,
  type CarrySkipped,
  type HostEntry,
} from "../../core/hostsApi";
import { Button } from "../../ui/Button";
import { Switch } from "./GeneralPages";
import { carryLeaving, carryNotice, carryOn, carrySkipKey, toggledOff } from "./hostCarryModel";

type ListState =
  | { readonly phase: "closed" }
  | { readonly phase: "loading" }
  | { readonly phase: "failed" }
  | { readonly phase: "ready"; readonly list: CarryList };

function credentialSource(c: CarryCredential): string {
  if (c.kind === "env_file" && c.file !== undefined)
    return t("hosts.carryFromFile", { file: c.file });
  if (c.kind === "cli_login" && c.program !== undefined)
    return t("hosts.carryFromLogin", { program: c.program });
  return t("hosts.carryFromEnv");
}

function skippedLine(s: CarrySkipped): string {
  return `${s.item}: ${t(carrySkipKey(s.reason), { missing: s.missing ?? "" })}`;
}

export function HostCarry({
  testId,
  host,
  status,
  disabled,
  onSet,
  onRetry,
}: {
  readonly testId: string;
  readonly host: HostEntry;
  /** What the machine does with it, from the dispatcher's status. */
  readonly status: CarryHostStatus | undefined;
  readonly disabled: boolean;
  readonly onSet: (on: boolean | null, prefer: boolean, off: readonly string[]) => void;
  readonly onRetry: () => void;
}) {
  const [list, setList] = useState<ListState>({ phase: "closed" });
  const on = carryOn(host, status);
  const prefer = host.carry_prefer ?? false;
  const off = host.carry_off ?? [];
  const notice = carryNotice(host, status);
  const leaving = carryLeaving(host, status);
  const name = host.name;

  const toggleList = () => {
    if (list.phase !== "closed") {
      setList({ phase: "closed" });
      return;
    }
    setList({ phase: "loading" });
    hostCarryList().then(
      (loaded) => {
        setList({ phase: "ready", list: loaded });
      },
      () => {
        setList({ phase: "failed" });
      },
    );
  };

  const details = (
    <Button
      variant="secondary"
      onClick={toggleList}
      aria-expanded={list.phase !== "closed"}
      aria-label={t("hosts.carryDetailsLabel", { name })}
      data-testid={`${testId}-details`}
    >
      {t(list.phase === "closed" ? "hosts.carryDetails" : "hosts.carryHide")}
    </Button>
  );

  const skipped = list.phase === "ready" ? [...list.list.skipped, ...(status?.skipped ?? [])] : [];

  return (
    <div className="host-agents host-carry" data-testid={testId}>
      <div className="host-agents__head">
        <Switch
          testId={`${testId}-switch`}
          label={t("hosts.carryTitle")}
          hint={t("hosts.carryHint", { name })}
          checked={on}
          disabled={disabled}
          onChange={(next) => {
            onSet(next, prefer, off);
          }}
        />
        {on && notice === null && details}
      </div>
      {notice !== null && (
        <div className="host-agents__login" data-testid={`${testId}-notice`}>
          <span className="settings-switch__hint">
            {notice.kind === "failed"
              ? t("hosts.carryFailed", { name })
              : notice.kind === "missing"
                ? t("hosts.carryMissing", { name, programs: notice.programs.join(", ") })
                : t("hosts.carryUnset", { names: notice.names.join(", ") })}
          </span>
          {notice.kind === "missing" ? (
            details
          ) : (
            <Button
              variant="primary"
              aria-disabled={disabled}
              onClick={() => {
                if (!disabled) onRetry();
              }}
              data-testid={`${testId}-retry`}
            >
              {t(notice.kind === "failed" ? "hosts.carryRetry" : "hosts.carryLookAgain")}
            </Button>
          )}
        </div>
      )}
      {leaving !== null && (
        <p className="settings-switch__hint host-carry__leaving" data-testid={`${testId}-leaving`}>
          {leaving.kind === "all"
            ? t("hosts.carryLeaving")
            : t("hosts.carryLeavingCredentials", { names: leaving.ids.join(", ") })}
        </p>
      )}
      {list.phase === "loading" && (
        <p className="settings-switch__hint host-carry__list">{t("hosts.carryLoading")}</p>
      )}
      {list.phase === "failed" && (
        <p className="settings-switch__hint host-carry__list">{t("hosts.carryLoadFailed")}</p>
      )}
      {list.phase === "ready" && (
        <div className="host-carry__list" data-testid={`${testId}-list`}>
          {list.list.files.length === 0 && list.list.credentials.length === 0 ? (
            <p className="settings-switch__hint">{t("hosts.carryNothing")}</p>
          ) : (
            <>
              <details className="host-carry__group">
                <summary className="settings-switch__hint" data-testid={`${testId}-files-toggle`}>
                  {t("hosts.carryFiles", { count: list.list.files.length })}
                </summary>
                <ul className="host-carry__items" data-testid={`${testId}-files`}>
                  {list.list.git_hooks.map((h) => (
                    <li key={`hook-${h}`}>{t("hosts.carryGitHook", { hook: h })}</li>
                  ))}
                  {list.list.files.map((f) => (
                    <li key={f}>
                      <code>~/{f}</code>
                    </li>
                  ))}
                </ul>
              </details>
              {list.list.credentials.length > 0 && (
                <fieldset className="host-carry__group" data-testid={`${testId}-credentials`}>
                  <legend className="settings-switch__hint">{t("hosts.carryCredentials")}</legend>
                  {list.list.credentials.map((c) => (
                    <Switch
                      key={c.id}
                      testId={`${testId}-credential-${c.id}`}
                      label={c.env}
                      hint={credentialSource(c)}
                      checked={!off.includes(c.id)}
                      disabled={disabled || !on}
                      onChange={(keep) => {
                        onSet(host.carry ?? null, prefer, toggledOff(off, c.id, keep));
                      }}
                    />
                  ))}
                </fieldset>
              )}
              <Switch
                testId={`${testId}-prefer`}
                label={t("hosts.carryPrefer")}
                hint={t("hosts.carryPreferHint", { name })}
                checked={prefer}
                disabled={disabled || !on}
                onChange={(next) => {
                  onSet(host.carry ?? null, next, off);
                }}
              />
            </>
          )}
          {list.list.programs.length > 0 && (
            <details className="host-carry__group">
              <summary className="settings-switch__hint" data-testid={`${testId}-programs-toggle`}>
                {t("hosts.carryPrograms")}
              </summary>
              <ul className="host-carry__items" data-testid={`${testId}-programs`}>
                {list.list.programs.map((p) => (
                  <li key={p.name}>
                    <code>{p.name}</code>
                    {p.hint !== undefined && (
                      <>
                        {" "}
                        <code className="host-carry__hint">{p.hint}</code>
                      </>
                    )}
                  </li>
                ))}
              </ul>
            </details>
          )}
          {skipped.length > 0 && (
            <details className="host-carry__group">
              <summary className="settings-switch__hint" data-testid={`${testId}-skipped-toggle`}>
                {t("hosts.carryStays")}
              </summary>
              <ul className="host-carry__items" data-testid={`${testId}-skipped`}>
                {skipped.map((s) => (
                  <li key={`${s.item}-${s.reason}`}>{skippedLine(s)}</li>
                ))}
              </ul>
            </details>
          )}
        </div>
      )}
    </div>
  );
}
