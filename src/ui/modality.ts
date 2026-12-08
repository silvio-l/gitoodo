// Last input kind on <html> (#337). WebKit drops `:focus-visible` when an arrow key moves the
// selection inside a radio group, so the focus ring vanished while the keyboard was in use;
// tokens.css draws it for a focused radio while `data-modality="keyboard"`.

export type Modality = "keyboard" | "pointer";

/** The modality after an event of this type, or null when the event does not change it. */
export function modalityOf(type: string, key?: string): Modality | null {
  if (type === "pointerdown") return "pointer";
  if (type !== "keydown") return null;
  // Modifier-only presses (holding Cmd before a click) do not mean keyboard navigation.
  return key === "Meta" || key === "Control" || key === "Alt" || key === "Shift"
    ? null
    : "keyboard";
}

export function installModality(root: HTMLElement = document.documentElement): void {
  const set = (event: Event) => {
    const next = modalityOf(event.type, event instanceof KeyboardEvent ? event.key : undefined);
    if (next !== null && root.dataset["modality"] !== next) root.dataset["modality"] = next;
  };
  window.addEventListener("keydown", set, true);
  window.addEventListener("pointerdown", set, true);
}
