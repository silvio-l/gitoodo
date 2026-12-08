import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Picker, type PickerProps } from "./Picker";

function render(props: Partial<PickerProps>): string {
  return renderToStaticMarkup(
    createElement(Picker, {
      id: "who",
      testId: "who",
      values: [],
      onChange: () => undefined,
      options: [
        { value: "maik", name: "Maik Lindstedt", group: "collaborators" },
        { value: "eva", group: "recent" },
      ],
      look: "person",
      ...props,
    }),
  );
}

/** Attributes of the element with `data-testid="<testId>"`. */
function attrsOf(html: string, testId: string): Map<string, string> {
  const tag = new RegExp(`<[a-z]+\\s[^>]*data-testid="${testId}"[^>]*>`).exec(html)?.[0];
  if (tag === undefined) throw new Error(`no element with data-testid="${testId}"`);
  return new Map([...tag.matchAll(/([a-z-]+)="([^"]*)"/g)].map((m) => [m[1] ?? "", m[2] ?? ""]));
}

describe("Picker (#728)", () => {
  it("is an ARIA combobox controlling a listbox, closed at first", () => {
    const html = render({ describedBy: "who-hint" });
    const input = attrsOf(html, "who-input");
    expect(input.get("role")).toBe("combobox");
    expect(input.get("aria-autocomplete")).toBe("list");
    expect(input.get("aria-expanded")).toBe("false");
    expect(input.get("aria-describedby")).toBe("who-hint");
    expect(html).toContain(`id="${input.get("aria-controls") ?? "-"}" role="listbox"`);
    expect(attrsOf(html, "who-popup").has("hidden")).toBe(true);
    expect(html).toContain('role="status"');
  });

  it("groups options under their source with option roles", () => {
    const html = render({});
    expect(attrsOf(html, "who-group-collaborators").get("role")).toBe("group");
    expect(attrsOf(html, "who-option-maik").get("role")).toBe("option");
    expect(attrsOf(html, "who-option-maik").get("aria-selected")).toBe("false");
    expect(html).toContain("@maik");
    expect(html).toContain("Maik Lindstedt");
    // The chosen value is not offered again.
    expect(render({ values: ["eva"], multiple: true })).not.toContain(
      'data-testid="who-option-eva"',
    );
  });

  it("shows chosen values as chips with a named remove button", () => {
    const html = render({ values: ["maik", "eva"], multiple: true });
    expect(html).toContain('data-testid="who-chip-maik"');
    const remove = attrsOf(html, "who-remove-eva");
    expect(remove.get("type")).toBe("button");
    expect(remove.get("aria-label")).toContain("eva");
    expect(attrsOf(html, "who-input").has("aria-multiselectable")).toBe(false);
    expect(html).toContain('aria-multiselectable="true"');
  });

  it("marks a refused value and states a failed load in words", () => {
    const html = render({ invalid: true, failed: true, options: [] });
    expect(attrsOf(html, "who-input").get("aria-invalid")).toBe("true");
    expect(html).toContain('data-testid="who-failed"');
  });

  it("locks the input and the chips together, still focusable (#1323)", () => {
    const html = render({ values: ["maik"], disabled: true });
    const input = attrsOf(html, "who-input");
    const remove = attrsOf(html, "who-remove-maik");
    // A native `disabled` drops the focus to the document while an autosave runs.
    expect(input.has("disabled")).toBe(false);
    expect(remove.has("disabled")).toBe(false);
    expect(input.get("aria-disabled")).toBe("true");
    expect(remove.get("aria-disabled")).toBe("true");
    expect(html).toMatch(/<input[^>]*readOnly=""[^>]*data-testid="who-input"/);
  });

  it("leaves an unlocked picker without aria-disabled", () => {
    const html = render({ values: ["maik"] });
    expect(attrsOf(html, "who-input").has("aria-disabled")).toBe(false);
    expect(attrsOf(html, "who-remove-maik").has("aria-disabled")).toBe(false);
  });
});
