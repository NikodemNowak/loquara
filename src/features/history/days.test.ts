import { expect, test } from "bun:test";

import { dayLabel, groupByDay } from "./days";
import { setCurrentLang } from "../../lib/i18n";

const at = (year: number, month: number, day: number, hour = 12) =>
  new Date(year, month - 1, day, hour).getTime();
const now = at(2026, 3, 1, 0);

test("dni najbliższe mają nazwy, dalsze datę", () => {
  expect(dayLabel(now, now, "pl")).toBe("Dzisiaj");
  expect(dayLabel(at(2026, 2, 28, 23), now, "pl")).toBe("Wczoraj");
  expect(dayLabel(at(2026, 2, 27), now, "pl")).toBe("Piątek, 27 lutego");
  expect(dayLabel(at(2025, 12, 31), now, "pl")).toBe("Środa, 31 grudnia 2025");
  setCurrentLang("en");
  expect(dayLabel(at(2026, 2, 28, 1), now, "en")).toBe("Yesterday");
  expect(dayLabel(at(2026, 2, 27), now, "en")).toBe("Friday, February 27");
});

test("nagrania tego samego dnia trafiają do jednej grupy", () => {
  const items = [at(2026, 3, 1, 9), at(2026, 3, 1, 0), at(2026, 2, 28, 23)].map((createdAt) => ({
    createdAt,
  }));
  expect(groupByDay(items).map((group) => group.length)).toEqual([2, 1]);
  expect(groupByDay([])).toEqual([]);
});
