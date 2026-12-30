import { expect, test } from "bun:test";

import { messages, type TranslationKey } from "./messages";

const keys = Object.keys(messages.pl) as TranslationKey[];
const placeholders = (text: string) => (text.match(/\{\w+\}/g) ?? []).sort();

test("both languages have the same messages", () => {
  expect(Object.keys(messages.en).sort()).toEqual([...keys].sort());
});

test("both languages fill in the same values", () => {
  const different = keys.filter(
    (key) => String(placeholders(messages.pl[key])) !== String(placeholders(messages.en[key])),
  );
  expect(different).toEqual([]);
});

test("no message is empty", () => {
  expect(keys.filter((key) => !messages.pl[key].trim() || !messages.en[key].trim())).toEqual([]);
});
