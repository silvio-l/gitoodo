import { describe, expect, it } from "vitest";
import {
  MAX_HANDLES,
  addHandleRow,
  cleanHandle,
  handleHint,
  handleRows,
  handlesOf,
  sameHandles,
} from "./chatHandlesModel";

describe("chat handle mapping", () => {
  it("round-trips the stored mapping and drops blank rows", () => {
    const rows = addHandleRow(handleRows({ maik: "U0MAIK" }));
    expect(rows).toHaveLength(2);
    expect(handlesOf(rows)).toEqual({ handles: { maik: "U0MAIK" } });
    expect(sameHandles(rows, { maik: "U0MAIK" })).toBe(true);
    expect(sameHandles(rows, {})).toBe(false);
    expect(sameHandles(handleRows(undefined), undefined)).toBe(true);
  });

  it("cleans logins and refuses bad rows", () => {
    expect(handlesOf([{ key: 0, login: " @Maik ", handle: " @maik:matrix.org " }])).toEqual({
      handles: { Maik: "@maik:matrix.org" },
    });
    expect(handlesOf([{ key: 3, login: "two words", handle: "U1" }])).toEqual({
      problem: { key: 3, field: "login", message: "settings.chatHandleBadLogin" },
    });
    expect(
      handlesOf([
        { key: 0, login: "maik", handle: "U1" },
        { key: 1, login: "MAIK", handle: "U2" },
      ]),
    ).toEqual({ problem: { key: 1, field: "login", message: "settings.chatHandleTwice" } });
    expect(handlesOf([{ key: 2, login: "maik", handle: "<@U1>" }])).toEqual({
      problem: { key: 2, field: "handle", message: "settings.chatHandleBad" },
    });
  });

  it("accepts handles like the core", () => {
    expect(cleanHandle("maik@example.com")).toBe("maik@example.com");
    for (const bad of ["", "a b", "a&b", "a|b", 'a"b', "x".repeat(129)]) {
      expect(cleanHandle(bad)).toBeNull();
    }
  });

  it("stops at the core's limit and names the service's handle", () => {
    let rows = handleRows({});
    for (let i = 0; i < MAX_HANDLES + 2; i++) rows = addHandleRow(rows);
    expect(rows).toHaveLength(MAX_HANDLES);
    expect(handleHint("slack")).toBe("settings.chatHandleHintSlack");
    expect(handleHint("matrix")).toBe("settings.chatHandleHintMatrix");
  });
});
