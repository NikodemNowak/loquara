import { messages, translate, type TranslationKey } from "./i18n";

/**
 * Failed recordings saved by versions before error codes still carry plain
 * English, in the forms the engine and the recorder used to report.
 */
const storedMessages: Array<[RegExp, TranslationKey]> = [
  [/^Previous dictation was interrupted before completion\.$/, "error.interrupted"],
  [
    /^Previous dictation was interrupted before audio finalization\.$/,
    "error.interrupted_before_save",
  ],
  [/audio input buffer overflowed$/, "error.audio_overflow"],
  [/^Microphone interrupted: /, "error.microphone_lost"],
  [/^audio I\/O failed: /, "error.audio_failed"],
  [/^the model files for .+ are missing or incomplete$/, "error.model_incomplete"],
  [/could not load the model: /, "error.model_load_failed"],
  [/^could not read the recording: /, "error.audio_unreadable"],
  [/^the speech engine stopped: /, "error.engine_stopped"],
  [/^transcription failed: /, "error.transcription_failed"],
  [/recording is not active$/, "error.recording_inactive"],
];

const isMessage = (key: string): key is TranslationKey => Object.hasOwn(messages.pl, key);

/** Reads the first known `[code name="value"]`; see src-tauri/src/errors.rs. */
function translateCode(raw: string): string | undefined {
  for (const [, code, values] of raw.matchAll(/\[([a-z_]+)((?: [a-z]+="[^"]*")*)\]/g)) {
    const key = `error.${code}`;
    if (!isMessage(key)) continue;
    const params = [...values.matchAll(/([a-z]+)="([^"]*)"/g)].map(([, name, value]) => [
      name,
      value,
    ]);
    return translate(key, Object.fromEntries(params));
  }
  return undefined;
}

/** What went wrong, in the user's language. The raw text is in `errorDetail`. */
export function normalizeError(error: unknown): string {
  const raw = rawMessage(error);
  const stored = storedMessages.find(([pattern]) => pattern.test(raw));
  return translateCode(raw) ?? translate(stored ? stored[1] : "errors.unexpected");
}

/** The technical text behind a message, for a "details" disclosure. */
export function errorDetail(error: unknown): string | undefined {
  return rawMessage(error) || undefined;
}

export function rawMessage(error: unknown): string {
  if (typeof error === "string") return error.trim();
  if (error && typeof error === "object") {
    const { message, error: nested } = error as { message?: unknown; error?: unknown };
    if (typeof message === "string" && message.trim()) return message.trim();
    if (nested && nested !== error) return rawMessage(nested);
    try {
      const serialized = JSON.stringify(error);
      return serialized === "{}" ? "" : serialized;
    } catch {
      return "";
    }
  }
  return error === null || error === undefined ? "" : String(error);
}
