// "Prompts" (#1820): the one button that opens the library wherever text goes to an agent. The
// picked prompt is handed over only once the picker has closed and given the focus back, so the
// place it goes (a terminal, a text field) keeps the focus afterwards.

import { useState } from "react";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { PromptPicker, type PromptTarget } from "./PromptPicker";

export function PromptButton({
  target,
  onInsert,
  saveText,
  disabled = false,
  compact = false,
  className,
  testId,
}: {
  readonly target: PromptTarget;
  readonly onInsert: (text: string) => void;
  /** Text typed there already, which the picker offers to keep as a prompt. */
  readonly saveText?: string | undefined;
  readonly disabled?: boolean;
  /** Only the icon, the name as its label (a tight spot such as the chat's input row). */
  readonly compact?: boolean;
  readonly className?: string | undefined;
  readonly testId: string;
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button
        variant="secondary"
        className={className}
        disabled={disabled}
        aria-haspopup="dialog"
        aria-label={compact ? t("prompts.button") : undefined}
        title={t("prompts.buttonHint")}
        onClick={() => {
          setOpen(true);
        }}
        data-testid={testId}
      >
        <Icon name="library" />
        {!compact && t("prompts.button")}
      </Button>
      {open && (
        <PromptPicker
          target={target}
          saveText={saveText}
          onPick={(text) => {
            setOpen(false);
            // After the picker closed and the focus went back to this button.
            window.setTimeout(() => {
              onInsert(text);
            }, 0);
          }}
          onClose={() => {
            setOpen(false);
          }}
        />
      )}
    </>
  );
}
