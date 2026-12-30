import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, test } from "bun:test";

import { errorDetail, normalizeError } from "./errors";
import { messages, setCurrentLang } from "./i18n";

const UNEXPECTED = "Wystąpił nieoczekiwany błąd.";

describe("normalizeError", () => {
  test("tłumaczy kod błędu, a oryginał zostawia w szczegółach", () => {
    const raw = "[model_load_failed] could not load the model: not enough memory";
    expect(normalizeError(raw)).toBe(
      "Nie udało się wczytać modelu. Spróbuj ponownie albo pobierz model jeszcze raz w Ustawieniach.",
    );
    expect(errorDetail(raw)).toBe(raw);
    setCurrentLang("en");
    expect(normalizeError(raw)).toStartWith("The model could not be loaded.");
  });

  test("wstawia wartości z kodu", () => {
    expect(normalizeError('[disk_full needed="600" free="12"] not enough disk space')).toBe(
      "Za mało miejsca na dysku: model potrzebuje 600 MB, wolne jest 12 MB.",
    );
  });

  test("znajduje kod wewnątrz opakowania i bierze pierwszy", () => {
    expect(normalizeError("storage failed: [recording_not_found] gone")).toBe(
      "Nie znaleziono tego nagrania.",
    );
    expect(
      normalizeError('[shortcut_not_registered shortcut="Ctrl+Space"] [shortcut_unavailable] x'),
    ).toContain("Ctrl+Space");
    expect(normalizeError("cannot open [draft] file: [storage_failed] locked")).toBe(
      "Nie udało się odczytać lub zapisać danych aplikacji.",
    );
  });

  test.each([
    ["Previous dictation was interrupted before audio finalization.", "przed zapisaniem audio"],
    ["audio input buffer overflowed", "Kolejka mikrofonu"],
    ["could not load the model: onnxruntime error 7", "Nie udało się wczytać modelu"],
    ["transcription failed: x", "Nie udało się przepisać"],
  ])("rozumie błąd zapisany w historii przez starszą wersję: %s", (raw, expected) => {
    expect(normalizeError(raw)).toContain(expected);
  });

  test.each([
    ["database is locked", "database is locked"],
    [new Error("Write permission denied"), "Write permission denied"],
    [{ message: "x failed" }, "x failed"],
    [{ error: { message: "nested" } }, "nested"],
    [{ code: "busy", retryable: true }, '{"code":"busy","retryable":true}'],
    ["", undefined],
    [undefined, undefined],
  ])("nieznany błąd %o nie trafia na ekran surowy", (error, detail) => {
    expect(normalizeError(error)).toBe(UNEXPECTED);
    expect(errorDetail(error)).toBe(detail);
  });

  test("bezpiecznie obsługuje cykliczny obiekt", () => {
    const cyclic: Record<string, unknown> = {};
    cyclic.error = cyclic;
    expect(normalizeError(cyclic)).toBe(UNEXPECTED);
  });
});

test("każdy kod błędu z Rust ma tłumaczenie i te same wartości", () => {
  const sources = resolve(import.meta.dir, "../../src-tauri/src");
  const codes = new Map<string, string[]>();
  for (const file of readdirSync(sources).filter((name) => name.endsWith(".rs"))) {
    const [code] = readFileSync(resolve(sources, file), "utf8").split("#[cfg(test)]\nmod ");
    for (const [, name, values] of code.matchAll(
      /"\[([a-z]+(?:_[a-z]+)*)((?: [a-z]+=\\"[^\]]*)?)\]/g,
    ))
      codes.set(name, [
        ...(codes.get(name) ?? []),
        ...[...values.matchAll(/([a-z]+)=/g)].map(([, value]) => value),
      ]);
    for (const [, name] of code.matchAll(/coded\("([a-z_]+)"/g)) codes.set(name, []);
  }
  expect(codes.size).toBeGreaterThan(50);

  const translated = Object.entries(messages.pl).filter(([key]) => key.startsWith("error."));
  expect(translated.map(([key]) => key.slice("error.".length)).sort()).toEqual(
    [...codes.keys()].sort(),
  );
  for (const [key, text] of translated) {
    const placeholders = [...text.matchAll(/\{(\w+)\}/g)].map(([, name]) => name);
    expect(codes.get(key.slice("error.".length))).toEqual(expect.arrayContaining(placeholders));
  }
});
