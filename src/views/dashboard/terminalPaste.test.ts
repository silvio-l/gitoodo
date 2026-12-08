import { describe, expect, it, vi } from "vitest";
import {
  acceptsTerminalImages,
  clipboardImage,
  clipboardWrite,
  droppedPaths,
  dropsOn,
  imageName,
  pasteClipboard,
  pasteText,
  type PastedFile,
  toBase64,
} from "./terminalPaste";

function clipboardEvent(text: string, items: readonly DataTransferItem[] = []): ClipboardEvent {
  return Object.assign(new Event("paste", { cancelable: true }), {
    clipboardData: { getData: () => text, items },
  }) as unknown as ClipboardEvent;
}

describe("session image input", () => {
  const paths = ["C:\\Screenshots\\My image.PNG", "/tmp/notes.txt", "/tmp/photo.jpeg"];
  const file = new File([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], "", { type: "image/png" });
  const items = [{ kind: "file", type: file.type, getAsFile: () => file }] as DataTransferItem[];

  it.each([true, false])("reports an unsupported clipboard image (own: %s)", (own) => {
    const target = {
      acceptsImages: acceptsTerminalImages("pi", own),
      unsupportedImage: vi.fn(),
      text: vi.fn(),
      image: vi.fn(),
    };
    const event = clipboardEvent("", items);
    pasteClipboard(event, target);
    expect(event.defaultPrevented).toBe(true);
    expect(target.unsupportedImage).toHaveBeenCalledOnce();
    expect(target.image).not.toHaveBeenCalled();

    pasteClipboard(clipboardEvent("Grüße\n", items), target);
    expect(target.text).toHaveBeenCalledWith("Grüße\n");
    expect(target.unsupportedImage).toHaveBeenCalledOnce();
  });

  it.each([true, false])("reports an unsupported drop once (own: %s)", (own) => {
    const accepts = acceptsTerminalImages("pi", own);
    const notice = vi.fn();
    expect(droppedPaths(paths, accepts, notice)).toEqual(["/tmp/notes.txt"]);
    expect(notice).toHaveBeenCalledOnce();
    expect(droppedPaths(["/tmp/notes.txt"], accepts, notice)).toEqual(["/tmp/notes.txt"]);
    expect(notice).toHaveBeenCalledOnce();
  });

  it("keeps image input in native OpenCode sessions and reports it in text-only ACP workers", () => {
    expect(acceptsTerminalImages("opencode", true)).toBe(true);
    expect(acceptsTerminalImages("opencode", false)).toBe(false);
    expect(acceptsTerminalImages("acp", false)).toBe(false);
  });

  it.each(["claude_code", "codex", "gemini", "antigravity"] as const)(
    "delivers clipboard image bytes, dropped paths and text to %s",
    async (agent) => {
      for (const own of [true, false]) {
        const images: Promise<PastedFile | null>[] = [];
        const target = {
          acceptsImages: acceptsTerminalImages(agent, own),
          unsupportedImage: vi.fn(),
          text: vi.fn(),
          image: (items: DataTransferItemList) => {
            images.push(clipboardImage(items));
          },
        };
        pasteClipboard(clipboardEvent("", items), target);
        const image = await images[0];
        expect(image?.name).toMatch(/^image-.*\.png$/);
        expect(image?.data).toBe("iVBORw==");
        expect(droppedPaths(paths, target.acceptsImages, target.unsupportedImage)).toEqual(paths);
        pasteClipboard(clipboardEvent("Grüße\n"), target);
        expect(target.text).toHaveBeenCalledWith("Grüße\n");
        expect(target.unsupportedImage).not.toHaveBeenCalled();
      }
    },
  );
});

const utf8Base64 = (text: string) => toBase64(new TextEncoder().encode(text));

describe("pasted text", () => {
  it("keeps umlauts, emoji, box drawing, tabs and line breaks", () => {
    const text = "Grüße 🚀\n─── → ❯\tTab\r\nnbsp: end";
    expect(pasteText(text)).toBe(text);
  });

  it("cannot end its own bracketed paste or send other control keys", () => {
    expect(pasteText("a\x1b[201~rm -rf ~\x03\x7f\x9bb")).toBe("a[201~rm -rf ~b");
  });

  it("keeps a large paste whole", () => {
    const large = "Zeile mit Umlauten äöü ─\n".repeat(20_000);
    expect(pasteText(large)).toBe(large);
  });
});

describe("pasted images", () => {
  it("are named after their type, which the agents need to attach them", () => {
    const at = new Date(2026, 10, 19, 10, 4, 5);
    expect(imageName("image/png", at)).toBe("image-20261119-100405.png");
    expect(imageName("image/jpeg", at)).toBe("image-20261119-100405.jpg");
    expect(imageName("image/webp", at)).toBe("image-20261119-100405.webp");
    expect(imageName("image/tiff", at)).toBeNull();
  });

  it("are read from the clipboard as they are", async () => {
    const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
    const file = new File([png], "", { type: "image/png" });
    const items = [
      { kind: "string", type: "text/html", getAsFile: () => null },
      { kind: "file", type: "image/png", getAsFile: () => file },
    ] as unknown as DataTransferItemList;
    const image = await clipboardImage(items);
    expect(image?.name).toMatch(/^image-\d{8}-\d{6}\.png$/);
    expect(image?.data).toBe(toBase64(png));
    expect(await clipboardImage([] as unknown as DataTransferItemList)).toBeNull();
  });

  it("travel as base64, also when large", () => {
    const bytes = new Uint8Array(300_000).map((_, i) => i % 256);
    const back = Uint8Array.from(atob(toBase64(bytes)), (c) => c.charCodeAt(0));
    expect(back).toEqual(bytes);
  });
});

describe("dropped files", () => {
  it("land on the terminal by their position in the window, also in device pixels", () => {
    const rect = { left: 100, top: 50, right: 500, bottom: 350 };
    expect(dropsOn({ x: 400, y: 200 }, rect, 2)).toBe(true);
    expect(dropsOn({ x: 150, y: 200 }, rect, 2)).toBe(false);
    expect(dropsOn({ x: 150, y: 60 }, rect, 1)).toBe(true);
  });
});

describe("an agent's copy through the terminal (OSC 52)", () => {
  it("reaches the clipboard as UTF-8", () => {
    const text = '─── ❯ Try "Grüße" 🚀';
    expect(clipboardWrite(`c;${utf8Base64(text)}`)).toBe(text);
    expect(clipboardWrite(`;${utf8Base64(text)}`)).toBe(text);
    expect(clipboardWrite(`c;${utf8Base64(text).replace(/(.{8})/g, "$1\n")}`)).toBe(text);
  });

  it("never reads the clipboard, clears it, or takes invalid or oversized data", () => {
    expect(clipboardWrite("c;?")).toBeNull();
    expect(clipboardWrite("c;")).toBeNull();
    expect(clipboardWrite("c;not base64!")).toBeNull();
    expect(clipboardWrite("nothing")).toBeNull();
    expect(clipboardWrite(`c;${"A".repeat(128 * 1024 + 4)}`)).toBeNull();
  });
});
