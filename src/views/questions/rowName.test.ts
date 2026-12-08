import { afterEach, describe, expect, it } from "vitest";
import { LANGS, formatAge, setLanguage } from "../../i18n";
import { questionRowName } from "./rowName";

const DAY = 86_400_000;
const base = {
  repo: "kiezwerk/pegelstand",
  number: 221,
  title: "Offline-Modus",
  unseen: false,
  task: false,
  overdue: false,
};

afterEach(() => {
  setLanguage("en");
});

describe("questionRowName", () => {
  it("names the task and overdue tags the row shows (de)", () => {
    setLanguage("de");
    const age = formatAge(3 * DAY);
    expect(questionRowName({ ...base, task: true, age })).toBe(
      "kiezwerk/pegelstand #221: Offline-Modus, Aufgabe, vor 3 Tagen gestellt",
    );
    expect(questionRowName({ ...base, number: 87, overdue: true, unseen: true, age })).toBe(
      "Neu, kiezwerk/pegelstand #87: Offline-Modus, Überfällig, vor 3 Tagen gestellt",
    );
  });

  it("reads grammatically in English", () => {
    setLanguage("en");
    expect(questionRowName({ ...base, overdue: true, age: formatAge(3 * DAY) })).toBe(
      "kiezwerk/pegelstand #221: Offline-Modus, Overdue, asked 3 days ago",
    );
  });

  it("leaves the age out when it is unknown", () => {
    setLanguage("de");
    expect(questionRowName({ ...base, age: "" })).toBe("kiezwerk/pegelstand #221: Offline-Modus");
  });

  it.each(LANGS)("%s never says 'since … ago'", (language) => {
    setLanguage(language);
    const name = questionRowName({ ...base, age: formatAge(3 * DAY) });
    expect(name).not.toMatch(/seit vor|since .* ago|desde hace/u);
    expect(name).toContain(formatAge(3 * DAY));
  });
});
