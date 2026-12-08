import { describe, expect, it } from "vitest";
import { pastedFilesOf } from "./useFileIntake";

function clipboard(files: File[], items: File[], text: string) {
  const list = Object.assign([...files], { item: (i: number) => files[i] ?? null });
  return {
    files: list as unknown as FileList,
    items: items.map((file) => ({
      kind: "file",
      type: file.type,
      getAsFile: () => file,
    })) as unknown as DataTransferItemList,
    getData: (type: string) => (type === "text/plain" ? text : ""),
  };
}

describe("pastedFilesOf (#2196)", () => {
  const shot = new File(["x"], "image.png", { type: "image/png" });
  const doc = new File(["x"], "brief.docx", { type: "" });

  it("takes a screenshot, with or without a text field", () => {
    expect(pastedFilesOf(clipboard([], [shot], ""), true)).toEqual([shot]);
    expect(pastedFilesOf(clipboard([], [shot], ""), false)).toEqual([shot]);
  });

  it("leaves text with a picture of it to a text field", () => {
    expect(pastedFilesOf(clipboard([], [shot], "Quarterly numbers"), true)).toEqual([]);
    expect(pastedFilesOf(clipboard([], [shot], "Quarterly numbers"), false)).toEqual([shot]);
  });

  it("takes copied files even when their names come as text", () => {
    expect(pastedFilesOf(clipboard([doc], [], "brief.docx"), true)).toEqual([doc]);
    expect(pastedFilesOf(null, true)).toEqual([]);
  });
});
