import type { I18nLanguage } from "../src/lib/i18n";
import type {
  ModelDescriptor,
  OverlayNotice,
  Recording,
  RecoveryRecording,
  VocabularyEntry,
} from "../src/lib/types";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

const texts: Record<I18nLanguage, string[]> = {
  pl: [
    "Przygotuj proszę podsumowanie dzisiejszego spotkania i wyślij je do zespołu przed szesnastą.",
    "Lista zakupów: chleb, pomidory, oliwa, kawa ziarnista i coś słodkiego na wieczór.",
    "Omówiliśmy harmonogram wdrożenia oraz kluczowe ryzyka. Największym z nich jest migracja danych, bo stary system nie eksportuje załączników. Proponuję zacząć od kopii testowej, sprawdzić na niej pełny proces i dopiero wtedy ustalić termin przełączenia.\n\nDo piątku potrzebujemy listy osób z dostępem oraz potwierdzenia, kto odpowiada za kontakt z dostawcą.",
    "Pomysł na wpis: dlaczego dyktowanie zmienia sposób, w jaki układamy zdania.",
    "W załączniku przesyłam uwagi do umowy i propozycję zmian w paragrafie czwartym.",
    "Sprawdź proszę najnowsze wymagania i daj znać, jeśli coś jest niejasne.",
    "Tak.",
  ],
  en: [
    "Please prepare a summary of today's meeting and send it to the team before four.",
    "Shopping list: bread, tomatoes, olive oil, coffee beans and something sweet for the evening.",
    "We went through the rollout schedule and the main risks. The biggest one is the data migration, because the old system does not export attachments. I suggest starting with a test copy, running the whole process on it and only then setting the switch-over date.\n\nBy Friday we need the list of people with access and confirmation of who talks to the vendor.",
    "Post idea: why dictating changes the way we put sentences together.",
    "Attached are my comments on the contract and the proposed changes to section four.",
    "Please check the latest requirements and let me know if anything is unclear.",
    "Yes.",
  ],
};

const apps = ["Word", null, "Teams", "Notion", "Outlook", "Edge", "Slack"];
const ages = [4 * MINUTE, 50 * MINUTE, 3 * HOUR, 20 * HOUR, 2 * DAY, 5 * DAY, 12 * DAY];
const durations = [24_000, 11_000, 96_000, 9_000, 14_000, 17_000, 1_000];

const peaks = (seed: number) =>
  Array.from({ length: 200 }, (_, index) => {
    const syllable = 0.5 + 0.5 * Math.sin(index / 3.1 + seed);
    const phrase = (index + seed * 11) % 47 < 6 ? 0.12 : 1;
    const grain = 0.6 + 0.4 * Math.abs(Math.sin(index * 12.9898 + seed * 78.233));
    return Math.round(syllable * phrase * grain * 255);
  });

export function note(id: string, overrides: Partial<Recording> = {}): Recording {
  return {
    id,
    createdAt: Date.now() - 10 * MINUTE,
    durationMs: 9_000,
    status: "completed",
    text: null,
    model: "Cohere Transcribe 2",
    audioPath: `C:\\Loquara\\recordings\\${id}.wav`,
    sourceApp: null,
    error: null,
    peaks: peaks(id.length),
    ...overrides,
  };
}

export const notes = (lang: I18nLanguage): Recording[] =>
  texts[lang].map((text, index) =>
    note(`note-${index + 1}`, {
      text,
      createdAt: Date.now() - ages[index],
      durationMs: durations[index],
      sourceApp: apps[index],
      peaks: peaks(index + 1),
    }),
  );

/** More than one page, two notes a day. */
export const manyNotes = (lang: I18nLanguage): Recording[] =>
  Array.from({ length: 120 }, (_, index) =>
    note(`many-${index}`, {
      text: texts[lang][index % texts[lang].length],
      createdAt: Date.now() - index * 12 * HOUR,
      peaks: peaks(index),
    }),
  );

export const failedNote = () =>
  note("note-failed", {
    status: "failed",
    error: "could not load the model: not enough memory",
    sourceApp: "Word",
  });

export const cancelledNote = () =>
  note("note-cancelled", { status: "cancelled", durationMs: 5_000 });

export const processingNote = () => note("note-processing", { status: "processing", peaks: null });

export const emptyNote = () => note("note-empty", { text: "", durationMs: 2_000 });

export const audiolessNote = () =>
  note("note-audioless", {
    status: "failed",
    audioPath: null,
    peaks: null,
    error: "[audio_missing] recording has no finalized audio",
  });

export const longText = (lang: I18nLanguage) =>
  Array.from({ length: 6 }, () => texts[lang][2]).join("\n\n");

export const manyWords: VocabularyEntry[] = [
  ["Loquara", "lokwara", "lo kwara"],
  ["Cohere", "koher"],
  ["Claude Code", "klod kod", "kloda"],
  ["Tauri"],
  ["Kubernetes", "kubernetis"],
  ["PostgreSQL", "postgres kju el"],
  ["Świnoujście"],
].map(([term, ...aliases], index) => ({ id: index + 1, term, aliases }));

export const missingModels = (models: ModelDescriptor[]): ModelDescriptor[] =>
  models.map((model) => ({ ...model, status: "not_installed", installedSizeBytes: null }));

export const take: RecoveryRecording = {
  recordingId: "take",
  audioPath: "C:\\Loquara\\recordings\\take.wav",
};

export const notice = (
  kind: OverlayNotice["kind"],
  overrides: Partial<OverlayNotice> = {},
): OverlayNotice => ({
  key: "notice",
  generation: 0,
  recordingId: take.recordingId,
  kind,
  ...overrides,
});
