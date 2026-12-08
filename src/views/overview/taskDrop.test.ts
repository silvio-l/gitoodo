import { describe, expect, it, vi } from "vitest";
import { carriesFiles, fromDropped, fromFile, shellDrag, shellScale } from "./taskDrop";
import { MAX_FILE_BYTES, MAX_FILES, takeFiles } from "./taskFiles";

const at = new Date(2026, 10, 23, 9, 0, 0);
const rect = { left: 100, top: 50, right: 500, bottom: 450 };

describe("shellDrag (#1838)", () => {
  it("shows the drop target while files are over the dialog, not beside it", () => {
    expect(shellDrag({ kind: "enter", position: { x: 200, y: 100 } }, rect, 1)).toEqual({
      dragging: true,
      paths: [],
    });
    expect(shellDrag({ kind: "over", position: { x: 20, y: 100 } }, rect, 1).dragging).toBe(false);
    expect(shellDrag({ kind: "over", position: { x: 499, y: 449 } }, rect, 1).dragging).toBe(true);
    expect(shellDrag({ kind: "over", position: { x: 500, y: 200 } }, rect, 1).dragging).toBe(false);
  });

  it("hides it when the drag leaves or is cancelled", () => {
    expect(shellDrag({ kind: "leave" }, rect, 1)).toEqual({ dragging: false, paths: [] });
  });

  it("takes every path of a drop on the dialog and hides the target", () => {
    const paths = ["/Users/a/one.png", "/Users/a/two.jpg"];
    expect(shellDrag({ kind: "drop", position: { x: 300, y: 300 }, paths }, rect, 1)).toEqual({
      dragging: false,
      paths,
    });
  });

  it("takes nothing from a drop beside the dialog", () => {
    const drop = { kind: "drop", position: { x: 600, y: 300 }, paths: ["/a.png"] } as const;
    expect(shellDrag(drop, rect, 1)).toEqual({ dragging: false, paths: [] });
  });

  it("takes nothing while the dialog takes no files", () => {
    const drop = { kind: "drop", position: { x: 300, y: 300 }, paths: ["/a.png"] } as const;
    expect(shellDrag(drop, null, 1)).toEqual({ dragging: false, paths: [] });
    expect(shellDrag({ kind: "enter", position: { x: 300, y: 300 } }, null, 1).dragging).toBe(
      false,
    );
  });

  it("maps device pixels on Windows to CSS pixels", () => {
    expect(shellScale("Win32", 1.5)).toBe(1.5);
    expect(shellScale("MacIntel", 2)).toBe(1);
    // (900, 150) device pixels at 1.5 is (600, 100): beside the dialog.
    expect(shellDrag({ kind: "over", position: { x: 900, y: 150 } }, rect, 1.5).dragging).toBe(
      false,
    );
    expect(shellDrag({ kind: "over", position: { x: 600, y: 150 } }, rect, 1.5).dragging).toBe(
      true,
    );
  });
});

describe("carriesFiles", () => {
  it("is true only for a drag with files", () => {
    expect(carriesFiles(["Files"])).toBe(true);
    expect(carriesFiles(["text/plain", "text/uri-list"])).toBe(false);
  });
});

describe("dropped files go through the same limits (#1838)", () => {
  const found = (name: string, size: number, file = true) => ({ name, size, file });

  it("takes several dropped images and reads only the taken ones", async () => {
    const read = vi.fn((path: string) => Promise.resolve(path === "/x/a.png" ? "QUJD" : "REVG"));
    const files = [
      fromDropped("/x/a.png", found("a.png", 3), read),
      fromDropped("/x/b.webp", found("b.webp", 3), read),
      fromDropped("/x/tool.exe", found("tool.exe", 3), read),
    ];
    const { taken, refused } = takeFiles(files, [], at);
    expect(taken.map((f) => [f.name, f.kind])).toEqual([
      ["a.png", "png"],
      ["b.webp", "webp"],
    ]);
    expect(refused).toEqual([{ name: "tool.exe", reason: "unsupported_type" }]);
    expect(read).not.toHaveBeenCalled();
    await expect(taken[0]?.file.read()).resolves.toBe("QUJD");
    expect(read).toHaveBeenCalledWith("/x/a.png");
  });

  it("refuses a folder, an empty and a too large file with the usual reasons", () => {
    const read = () => Promise.resolve("");
    const { taken, refused } = takeFiles(
      [
        fromDropped("/x/pics.png", found("pics.png", 0, false), read),
        fromDropped("/x/empty.png", found("empty.png", 0), read),
        fromDropped("/x/big.png", found("big.png", MAX_FILE_BYTES + 1), read),
      ],
      [],
      at,
    );
    expect(taken).toEqual([]);
    expect(refused.map((r) => r.reason)).toEqual(["unsupported_type", "empty", "too_large"]);
  });

  it("refuses files beyond the count the dialog still has room for", () => {
    const read = () => Promise.resolve("");
    const held = Array.from({ length: MAX_FILES - 1 }, (_, i) => ({
      name: `h${String(i)}`,
      size: 1,
    }));
    const { taken, refused } = takeFiles(
      [
        fromDropped("/a.png", found("a.png", 1), read),
        fromDropped("/b.png", found("b.png", 1), read),
      ],
      held,
      at,
    );
    expect(taken.map((f) => f.name)).toEqual(["a.png"]);
    expect(refused).toEqual([{ name: "b.png", reason: "too_many" }]);
  });

  it("rejects the read when the core does not take the file", async () => {
    const file = fromDropped("/x/fake.png", found("fake.png", 5), () => Promise.resolve(null));
    await expect(file.read()).rejects.toThrow();
  });

  it("reads a page-dropped File as base64, judged by its own type", async () => {
    const file = fromFile(new File([new Uint8Array([65, 66, 67])], "s.png", { type: "image/png" }));
    expect([file.name, file.type, file.size]).toEqual(["s.png", "image/png", 3]);
    await expect(file.read()).resolves.toBe("QUJD");
  });
});
