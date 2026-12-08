import { describe, expect, it } from "vitest";
import { asTaken, filesOf, isPasteKey, isTextEntry } from "./pastedFiles";

function transfer(files: File[], items: { kind: string; file: File | null }[]): DataTransfer {
  return {
    files: files as unknown as FileList,
    items: items.map((i) => ({
      kind: i.kind,
      getAsFile: () => i.file,
    })) as unknown as DataTransferItemList,
  } as DataTransfer;
}

describe("filesOf", () => {
  const png = new File(["x"], "image.png", { type: "image/png" });

  it("takes the files of the transfer", () => {
    expect(filesOf(transfer([png], []))).toEqual([png]);
  });

  it("falls back to the file items: a clipboard image in the macOS web view", () => {
    const tiff = new File(["x"], "image.tiff", { type: "image/tiff" });
    const items = [
      { kind: "string", file: null },
      { kind: "file", file: tiff },
    ];
    expect(filesOf(transfer([], items))).toEqual([tiff]);
  });

  it("has nothing without a transfer or files", () => {
    expect(filesOf(null)).toEqual([]);
    expect(filesOf(transfer([], [{ kind: "string", file: null }]))).toEqual([]);
  });
});

describe("asTaken", () => {
  it("keeps the image types the field takes and every other file", async () => {
    const png = new File(["x"], "a.png", { type: "image/png" });
    const pdf = new File(["x"], "a.pdf", { type: "application/pdf" });
    expect(await asTaken(png)).toBe(png);
    expect(await asTaken(pdf)).toBe(pdf);
  });

  it("leaves an image it cannot draw as it is, so the field names its type", async () => {
    const tiff = new File(["not an image"], "a.tiff", { type: "image/tiff" });
    expect(await asTaken(tiff)).toBe(tiff);
  });
});

describe("isTextEntry", () => {
  it("knows fields that take text", () => {
    expect(isTextEntry({ tagName: "TEXTAREA" })).toBe(true);
    expect(isTextEntry({ tagName: "INPUT", type: "text" })).toBe(true);
    expect(isTextEntry({ tagName: "DIV", isContentEditable: true })).toBe(true);
  });

  it("knows the rest does not: buttons, the page, a checkbox", () => {
    expect(isTextEntry(null)).toBe(false);
    expect(isTextEntry({ tagName: "BUTTON" })).toBe(false);
    expect(isTextEntry({ tagName: "BODY", isContentEditable: false })).toBe(false);
    expect(isTextEntry({ tagName: "INPUT", type: "checkbox" })).toBe(false);
  });
});

describe("isPasteKey", () => {
  const key = (
    k: string,
    mods: Partial<Record<"metaKey" | "ctrlKey" | "altKey" | "shiftKey", boolean>>,
  ) => ({
    key: k,
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    ...mods,
  });

  it("is Cmd+V on macOS and Ctrl+V elsewhere", () => {
    expect(isPasteKey(key("v", { metaKey: true }), true)).toBe(true);
    expect(isPasteKey(key("V", { ctrlKey: true }), false)).toBe(true);
    expect(isPasteKey(key("v", { ctrlKey: true }), true)).toBe(false);
    expect(isPasteKey(key("v", { metaKey: true }), false)).toBe(false);
  });

  it("is not another combination", () => {
    expect(isPasteKey(key("v", { metaKey: true, shiftKey: true }), true)).toBe(false);
    expect(isPasteKey(key("c", { metaKey: true }), true)).toBe(false);
    expect(isPasteKey(key("v", {}), true)).toBe(false);
  });
});
