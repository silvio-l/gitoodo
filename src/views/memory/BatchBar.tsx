// The selection's bar (#2236), on the memory page and over the "Remember?" cards: "Select all"
// for the entries in view, how many are ticked, and what to do with them: Remember, Remove,
// Change scope, and in the archive view Delete for good after a confirmation. The rules of the
// selection are in selection.ts.

import { useState } from "react";
import type { MemoryScope } from "../../core/memoryApi";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { scopeKey, scopeLabel, scopeOf } from "./memoryModel";
import { allState, type BatchAction } from "./selection";
import "./Memory.css";

/** One entry's tick box. */
export function SelectBox({
  id,
  checked,
  disabled,
  onToggle,
  testId,
}: {
  readonly id: number;
  readonly checked: boolean;
  readonly disabled: boolean;
  readonly onToggle: () => void;
  readonly testId: string;
}) {
  return (
    <input
      type="checkbox"
      className="memory-select"
      checked={checked}
      disabled={disabled}
      aria-label={t("memory.selectEntry", { id: String(id) })}
      onChange={onToggle}
      data-testid={testId}
    />
  );
}

export function BatchBar({
  shown,
  selected,
  actions,
  repos,
  busy,
  onToggleAll,
  onClear,
  onAct,
  testId,
}: {
  /** The ids in view, in their order. */
  readonly shown: readonly number[];
  /** The ticked ids in view. */
  readonly selected: readonly number[];
  readonly actions: readonly BatchAction[];
  /** The repositories Change scope offers besides "All repositories". */
  readonly repos: readonly MemoryScope[];
  readonly busy: boolean;
  readonly onToggleAll: () => void;
  readonly onClear: () => void;
  /** `scope` with Change scope; Delete for good comes only after the confirmation here. */
  readonly onAct: (action: BatchAction, scope?: MemoryScope) => void;
  readonly testId: string;
}) {
  const [step, setStep] = useState<"scope" | "delete" | null>(null);
  const [scope, setScope] = useState<string>("global");
  const state = allState(new Set(selected), shown);
  const count = selected.length;
  const entries = tp("memory.entries", count);
  const label: Readonly<Record<BatchAction, string>> = {
    remember: t("memory.rememberSelected"),
    remove: t("memory.remove"),
    scope: t("memory.scopeChange"),
    delete: t("memory.deleteForGood"),
  };

  return (
    <div
      className="memory-batch"
      role="group"
      aria-label={t("memory.selectionLabel")}
      data-testid={testId}
    >
      <div className="memory-batch__row">
        <label className="memory-batch__all">
          <input
            type="checkbox"
            className="memory-select"
            checked={state === "all"}
            ref={(box) => {
              if (box !== null) box.indeterminate = state === "some";
            }}
            disabled={busy || shown.length === 0}
            onChange={() => {
              setStep(null);
              onToggleAll();
            }}
            data-testid={`${testId}-all`}
          />
          <span>{t("memory.selectAll")}</span>
        </label>
        {count > 0 && (
          <>
            <span className="memory-batch__count" data-testid={`${testId}-count`}>
              {t("memory.selectedCount", { entries })}
            </span>
            {actions.map((action) => (
              <Button
                key={action}
                variant={action === "remember" ? "primary" : "secondary"}
                busy={busy}
                aria-expanded={
                  action === "scope" || action === "delete" ? step === action : undefined
                }
                onClick={() => {
                  if (action === "scope" || action === "delete") {
                    setStep((s) => (s === action ? null : action));
                  } else {
                    setStep(null);
                    onAct(action);
                  }
                }}
                data-testid={`${testId}-${action}`}
              >
                {label[action]}
              </Button>
            ))}
            <Button
              variant="secondary"
              disabled={busy}
              onClick={() => {
                setStep(null);
                onClear();
              }}
              data-testid={`${testId}-clear`}
            >
              {t("memory.clearSelection")}
            </Button>
          </>
        )}
      </div>
      {count > 0 && step === "scope" && (
        <div className="memory-batch__row memory-batch__step">
          <label className="memory-batch__field">
            <span>{t("memory.scopeNew")}</span>
            <select
              className="input"
              value={scope}
              onChange={(e) => {
                setScope(e.target.value);
              }}
              data-testid={`${testId}-scope-pick`}
            >
              <option value="global">{t("memory.scopeGlobal")}</option>
              {repos.map((r) => (
                <option key={scopeKey(r)} value={scopeKey(r)}>
                  {scopeLabel(r, repos)}
                </option>
              ))}
            </select>
          </label>
          <Button
            variant="primary"
            busy={busy}
            onClick={() => {
              setStep(null);
              onAct("scope", scopeOf(scope, repos));
            }}
            data-testid={`${testId}-scope-apply`}
          >
            {t("memory.scopeApply")}
          </Button>
        </div>
      )}
      {count > 0 && step === "delete" && (
        <div className="memory-batch__row memory-batch__step" role="alert">
          <p className="memory-entry__confirm">{t("memory.deleteAsk", { entries })}</p>
          <Button
            variant="secondary"
            busy={busy}
            autoFocus
            onClick={() => {
              setStep(null);
            }}
            data-testid={`${testId}-delete-keep`}
          >
            {t("memory.deleteKeep")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            onClick={() => {
              setStep(null);
              onAct("delete");
            }}
            data-testid={`${testId}-delete-confirm`}
          >
            {t("memory.deleteForGood")}
          </Button>
        </div>
      )}
    </div>
  );
}
