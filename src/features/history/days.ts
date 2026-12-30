import { dateLocale, translate, type I18nLanguage } from "../../lib/i18n";

const startOfDay = (timestamp: number, shift = 0) => {
  const day = new Date(timestamp);
  day.setHours(0, 0, 0, 0);
  day.setDate(day.getDate() + shift);
  return day.getTime();
};

export function dayLabel(timestamp: number, now: number, lang: I18nLanguage): string {
  const day = startOfDay(timestamp);
  if (day === startOfDay(now)) return translate("history.day.today");
  if (day === startOfDay(now, -1)) return translate("history.day.yesterday");
  const thisYear = new Date(timestamp).getFullYear() === new Date(now).getFullYear();
  const label = new Intl.DateTimeFormat(dateLocale(lang), {
    weekday: "long",
    day: "numeric",
    month: "long",
    year: thisYear ? undefined : "numeric",
  }).format(timestamp);
  return label.charAt(0).toLocaleUpperCase(dateLocale(lang)) + label.slice(1);
}

/** Splits a list sorted by time into runs of the same calendar day. */
export function groupByDay<T extends { createdAt: number }>(items: T[]): T[][] {
  const groups: T[][] = [];
  let current: number | undefined;
  for (const item of items) {
    const day = startOfDay(item.createdAt);
    if (day !== current) groups.push([]);
    current = day;
    groups[groups.length - 1].push(item);
  }
  return groups;
}
