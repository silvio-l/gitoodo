import { describe, expect, it } from "vitest";
import {
  MAX_ROUTES,
  addRow,
  problemAt,
  removeRow,
  routesOf,
  rowsOf,
  sameRoutes,
  updateRow,
} from "./routesModel";

describe("routing rules model", () => {
  it("adds, edits and removes rows with stable keys", () => {
    let rows = rowsOf([{ label: "design", to: "eva" }]);
    rows = addRow(rows);
    expect(rows.map((r) => r.key)).toEqual([0, 1]);
    rows = updateRow(rows, 1, { label: "backend", to: "@maik" });
    rows = removeRow(rows, 0);
    rows = addRow(rows);
    expect(rows.map((r) => r.key)).toEqual([1, 2]);
    expect(routesOf(rows)).toEqual([
      { label: "backend", to: "@maik" },
      { label: "", to: "" },
    ]);
  });

  it("stops at the core's limit", () => {
    let rows = rowsOf([]);
    for (let i = 0; i < MAX_ROUTES + 3; i++) rows = addRow(rows);
    expect(rows).toHaveLength(MAX_ROUTES);
  });

  it("is unchanged when only blanks, spaces or an @ differ", () => {
    const saved = [{ label: "design", to: "eva" }];
    const rows = addRow(rowsOf([{ label: " design ", to: "@eva" }]));
    expect(sameRoutes(rows, saved)).toBe(true);
    expect(sameRoutes(updateRow(rows, 0, { to: "maik" }), saved)).toBe(false);
    expect(sameRoutes(rowsOf([]), [])).toBe(true);
  });

  it("points a refusal at its row and field", () => {
    const rows = removeRow(
      rowsOf([
        { label: "a", to: "x" },
        { label: "b", to: "y" },
        { label: "", to: "z" },
      ]),
      1,
    );
    expect(problemAt(rows, { index: 1, field: "label", problem: { kind: "empty" } })).toEqual({
      key: 2,
      field: "label",
    });
    expect(problemAt(rows, { index: 5, field: "to", problem: { kind: "empty" } })).toBeNull();
  });
});
