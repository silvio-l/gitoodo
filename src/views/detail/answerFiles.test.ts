import { describe, expect, it } from "vitest";
import type { TaskFile } from "../overview/taskFiles";
import { clearFiles, fileArgs, loadFiles, saveFiles } from "./answerFiles";

const item = { account: "acc", repo: "o/r", number: 7 };
const shot: TaskFile = {
  id: "f1",
  name: "reference.png",
  size: 3,
  kind: "png",
  data: "AAAA",
  preview: "data:image/png;base64,AAAA",
};

describe("answer files (#2196)", () => {
  it("are kept per issue until sent, so a failed answer comes back with them", () => {
    expect(loadFiles(item)).toEqual([]);
    saveFiles(item, [shot]);
    expect(loadFiles(item)).toEqual([shot]);
    expect(loadFiles({ ...item, number: 8 })).toEqual([]);
    clearFiles(item);
    expect(loadFiles(item)).toEqual([]);
    saveFiles(item, [shot]);
    saveFiles(item, []);
    expect(loadFiles(item)).toEqual([]);
  });

  it("send only id, name and bytes to the core", () => {
    expect(fileArgs([shot])).toEqual([{ id: "f1", name: "reference.png", data: "AAAA" }]);
  });
});
