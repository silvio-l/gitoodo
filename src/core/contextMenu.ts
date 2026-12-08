/** Input types without a text caret: their context menu has nothing to copy or paste. */
const NON_TEXT_INPUTS = new Set([
  "button",
  "checkbox",
  "radio",
  "submit",
  "reset",
  "image",
  "file",
  "range",
  "color",
]);

export interface TargetShape {
  tagName?: string;
  type?: string;
  isContentEditable?: boolean;
}

/** True for targets whose native context menu offers copy/paste: text inputs, textareas, contenteditable. */
export function isEditableTarget(target: TargetShape | null): boolean {
  if (target === null) {
    return false;
  }
  if (target.isContentEditable === true) {
    return true;
  }
  const tag = target.tagName?.toUpperCase();
  if (tag === "TEXTAREA") {
    return true;
  }
  return tag === "INPUT" && !NON_TEXT_INPUTS.has(target.type ?? "text");
}

/**
 * Suppresses the webview context menu (Reload, Inspect Element) outside editable fields. Editable
 * fields keep the native edit menu; Cmd/Ctrl+C/V work natively either way.
 */
export function installContextMenuGuard(): void {
  document.addEventListener("contextmenu", (event) => {
    const target = event.target instanceof HTMLElement ? event.target : null;
    if (!isEditableTarget(target)) {
      event.preventDefault();
    }
  });
}
