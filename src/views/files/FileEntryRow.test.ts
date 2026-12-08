import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { FileEntry } from "../../core/filesApi";
import { setLanguage, t } from "../../i18n";
import { FileEntryRow, linkText } from "./FileEntryRow";

const envLink: FileEntry = {
  name: ".env",
  kind: "link",
  to: "file",
  size: 24,
  target: "/Users/me/Projects/app/.env",
};
const folderLink: FileEntry = {
  name: "shared",
  kind: "link",
  to: "dir",
  target: "/Users/me/Projects/shared",
};
const broken: FileEntry = {
  name: ".env.local",
  kind: "link",
  to: "missing",
  target: "/Users/me/Projects/app/.env.local",
};

function render(entry: FileEntry): string {
  return renderToStaticMarkup(
    createElement(FileEntryRow, { entry, current: false, onOpen: () => undefined }),
  );
}

/** The row's click handler, called the way a click would. */
function click(entry: FileEntry, onOpen: (entry: FileEntry) => void): void {
  const row = FileEntryRow({ entry, current: false, onOpen });
  (row.props as { onClick: () => void }).onClick();
}

describe("file browser entry rows", () => {
  beforeEach(() => {
    setLanguage("de");
  });

  it("shows a link to a file as a link with its target and size, and opens it", () => {
    const html = render(envLink);
    expect(html).toContain('data-kind="link"');
    expect(html).toContain('data-to="file"');
    expect(html).toContain("Verknüpfung → /Users/me/Projects/app/.env");
    expect(html).toMatch(/title=".env\nVerknüpfung → \/Users\/me\/Projects\/app\/.env"/);
    expect(html).not.toContain("aria-disabled");
    expect(html).toContain("files-dialog__size");
    const onOpen = vi.fn();
    click(envLink, onOpen);
    expect(onOpen).toHaveBeenCalledWith(envLink);
  });

  it("opens a link to a folder and tells a screen reader it is a folder", () => {
    const html = render(folderLink);
    expect(html).toContain("Verknüpfung → /Users/me/Projects/shared");
    expect(html).toContain(`>${t("files.folder")}<`);
    expect(html).not.toContain("aria-disabled");
    const onOpen = vi.fn();
    click(folderLink, onOpen);
    expect(onOpen).toHaveBeenCalledWith(folderLink);
  });

  it("keeps a broken link closed and says where it pointed and that the target is missing", () => {
    const html = render(broken);
    expect(html).toContain('aria-disabled="true"');
    expect(html).toContain("Verknüpfung → /Users/me/Projects/app/.env.local, Ziel fehlt");
    expect(html).toContain('data-testid="files-entry-missing"');
    expect(html).toContain(">Ziel fehlt<");
    const onOpen = vi.fn();
    click(broken, onOpen);
    expect(onOpen).not.toHaveBeenCalled();
  });

  it("says nothing about links for plain files and folders", () => {
    expect(linkText({ name: "a.txt", kind: "file", size: 1 })).toBeNull();
    expect(linkText({ name: "src", kind: "dir" })).toBeNull();
    const html = render({ name: "a.txt", kind: "file", size: 1 });
    expect(html).toContain('title="a.txt"');
    expect(html).not.toContain("Verknüpfung");
  });

  it("words the link in English too", () => {
    setLanguage("en");
    expect(linkText(envLink)).toBe("Link → /Users/me/Projects/app/.env");
    expect(linkText(broken)).toBe("Link → /Users/me/Projects/app/.env.local, target missing");
    expect(linkText({ name: "x", kind: "link", to: "missing" })).toBe("Target missing");
  });
});
