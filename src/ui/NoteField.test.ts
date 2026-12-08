import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { NOTE_MAX, NoteField, noteKey, noteText } from "./NoteField";

const press = (
  key: string,
  mods: Partial<Record<"meta" | "ctrl" | "shift" | "alt", boolean>> = {},
) =>
  noteKey({
    key,
    metaKey: mods.meta ?? false,
    ctrlKey: mods.ctrl ?? false,
    shiftKey: mods.shift ?? false,
    altKey: mods.alt ?? false,
  });

function render(props: Partial<Parameters<typeof NoteField>[0]> = {}): string {
  return renderToStaticMarkup(
    createElement(NoteField, {
      value: "",
      onChange: () => undefined,
      onSubmit: () => undefined,
      testId: "note",
      ...props,
    }),
  );
}

describe("note field", () => {
  it("is a labelled, capped multiline field with its hint read along", () => {
    const html = render({ value: "Prüft das selbst", hint: "⌘↩ sends" });
    const id = /<textarea id="([^"]+)"/.exec(html)?.[1];
    expect(id).toBeDefined();
    expect(html).toContain(
      `<label class="note-field__label" for="${String(id)}">Note (optional)</label>`,
    );
    expect(html).toContain(`maxLength="${String(NOTE_MAX)}"`);
    expect(html).toContain(`aria-describedby="${String(id)}-hint"`);
    expect(html).toContain('data-testid="note"');
    expect(html).toContain('data-testid="note-field"');
    expect(html).toContain(">Prüft das selbst</textarea>");
    expect(html).toContain("⌘↩ sends");
  });

  it("names the alternative chord only where there is one", () => {
    expect(render()).toContain('aria-keyshortcuts="Meta+Enter Control+Enter"');
    expect(render({ onSubmitAlt: () => undefined })).toContain("Meta+Shift+Enter");
    expect(render()).not.toContain("aria-describedby");
  });

  it("submits with Cmd or Ctrl+Enter, the alternative with Shift, and types otherwise", () => {
    expect(press("Enter", { meta: true })).toBe("submit");
    expect(press("Enter", { ctrl: true })).toBe("submit");
    expect(press("Enter", { meta: true, shift: true })).toBe("alt");
    expect(press("Enter", { ctrl: true, shift: true })).toBe("alt");
    expect(press("Enter")).toBeNull();
    expect(press("Enter", { shift: true })).toBeNull();
    expect(press("Enter", { meta: true, alt: true })).toBeNull();
    expect(press("a", { meta: true })).toBeNull();
    expect(
      noteKey({
        key: "Enter",
        metaKey: true,
        ctrlKey: false,
        shiftKey: false,
        altKey: false,
        isComposing: true,
      }),
    ).toBeNull();
  });

  it("sends a trimmed note or none", () => {
    expect(noteText("  Prüft das selbst \n")).toBe("Prüft das selbst");
    expect(noteText(" \n ")).toBeNull();
    expect(noteText("")).toBeNull();
  });
});
