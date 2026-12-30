import { createBrowserAdapter, type DemoSeed } from "../src/lib/browserAdapter";
import { DEMO_MODELS } from "../src/lib/browserAdapter";
import { normalizeError } from "../src/lib/errors";
import { translate, type I18nLanguage } from "../src/lib/i18n";
import type { Theme } from "../src/lib/theme";
import type { AppAdapter } from "../src/lib/tauri";
import type { AppSnapshot, HardwareInfo, LiveTranscript } from "../src/lib/types";
import { advanceClock } from "./clock";
import {
  audiolessNote,
  cancelledNote,
  emptyNote,
  failedNote,
  longText,
  manyNotes,
  manyWords,
  missingModels,
  note,
  notes,
  notice,
  processingNote,
  take,
} from "./fixtures";
import { ui } from "./ui";

export interface Scene {
  id: string;
  window: "main" | "overlay";
  /** Taller than the real window, for pages that scroll. */
  height?: number;
  seed?: (lang: I18nLanguage) => DemoSeed;
  adapter?: (lang: I18nLanguage) => Partial<AppAdapter>;
  steps?: (lang: I18nLanguage) => Promise<void>;
}

const LEVEL = 0.5;
const [accurateModel, fastModel] = DEMO_MODELS;
const deliveryError =
  "[delivery_target_unavailable] target unavailable; final text is in the clipboard";
const databaseLocked = "[storage_failed] database is locked";
const modelFailed = "[model_load_failed] could not load the model: not enough memory";
const never = () => new Promise<never>(() => undefined);
const fails = (message: string) => () => Promise.reject(message);

const processor: HardwareInfo = { gpu: null, cpuThreads: 8, recommendedModel: fastModel.key };

const level: Pick<AppAdapter, "onLevel"> = {
  onLevel: async (listener) => {
    const timer = setInterval(() => listener(LEVEL), 40);
    return () => clearInterval(timer);
  },
};

const draft = (lang: I18nLanguage, status: LiveTranscript["status"]): LiveTranscript => ({
  recordingId: take.recordingId,
  text: status === "draft" || status === "finalizing" ? (notes(lang)[2].text ?? "") : "",
  revision: 1,
  status,
});

const recording = (snapshot: Partial<AppSnapshot> = {}): Partial<AppSnapshot> => ({
  dictation: { status: "recording", ...take },
  recordingStartedAt: Date.now() - 72_000,
  ...snapshot,
});

const download = {
  model: accurateModel.key,
  downloadedBytes: 940_000_000,
  totalBytes: accurateModel.estimatedSizeBytes,
};

const downloading: Partial<AppAdapter> = {
  downloadModel: never,
  onModelProgress: async (listener) => {
    const progress = {
      model: download.model,
      phase: "downloading",
      totalBytes: download.totalBytes,
    } as const;
    listener({ ...progress, downloadedBytes: 860_000_000 });
    advanceClock(5000);
    listener({ ...progress, downloadedBytes: download.downloadedBytes });
    return () => undefined;
  },
};

const withNotes = (lang: I18nLanguage): DemoSeed => ({ history: notes(lang) });

const openHistory = () => ui.click("nav.history");
const openSettings = async (tab: "dictation" | "text" | "models" | "app") => {
  await ui.click("nav.settings");
  await ui.click(`settings.tab.${tab}`);
};

const mainScenes: Omit<Scene, "window">[] = [
  { id: "startup", adapter: () => ({ getAppSnapshot: never }) },
  { id: "startup-error", adapter: () => ({ getAppSnapshot: fails(databaseLocked) }) },
  { id: "crash", adapter: () => ({ listHistory: async () => null as never }) },

  { id: "home-empty", seed: () => ({ history: [] }) },
  { id: "home", seed: withNotes },
  {
    id: "home-hold-to-talk",
    seed: (lang) => ({ ...withNotes(lang), settings: { activationMode: "push_to_talk" } }),
  },
  {
    id: "home-warming-up",
    seed: (lang) => ({ ...withNotes(lang), snapshot: { modelLoading: true } }),
  },
  {
    id: "home-shortcut-taken",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: {
        startupWarning: '[shortcut_not_registered shortcut="Ctrl+Space"] HotKey already registered',
      },
    }),
  },

  { id: "setup", seed: () => ({ history: [], models: missingModels(DEMO_MODELS) }) },
  {
    id: "setup-no-graphics-card",
    seed: () => ({
      history: [],
      models: missingModels(DEMO_MODELS),
      hardware: processor,
      settings: { model: fastModel.key },
    }),
  },
  {
    id: "setup-downloading",
    seed: () => ({ history: [], models: missingModels(DEMO_MODELS), snapshot: { download } }),
    adapter: () => downloading,
  },
  {
    id: "setup-download-failed",
    seed: () => ({ history: [], models: missingModels(DEMO_MODELS) }),
    adapter: () => ({ downloadModel: fails("[download_network] connection reset by peer") }),
    steps: () => ui.click("dictate.action.getModel"),
  },

  {
    id: "recording",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: recording({ liveTranscript: draft(lang, "listening") }),
    }),
    adapter: () => level,
  },
  {
    id: "recording-draft",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: recording({ liveTranscript: draft(lang, "draft") }),
    }),
    adapter: () => level,
  },
  {
    id: "recording-no-draft",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: recording({ liveTranscript: draft(lang, "fallback") }),
    }),
    adapter: () => level,
  },
  {
    id: "transcribing",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: {
        dictation: { status: "processing", ...take },
        liveTranscript: draft(lang, "finalizing"),
      },
    }),
  },
  {
    id: "transcribing-loading-model",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: { dictation: { status: "processing", ...take }, modelLoading: true },
    }),
  },
  {
    id: "pasting",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: {
        dictation: { status: "pasting", transcript: notes(lang)[0].text ?? "", ...take },
      },
    }),
  },
  {
    id: "cancelled",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: { dictation: { status: "cancelling", ...take } },
    }),
  },
  {
    id: "failed",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: {
        dictation: {
          status: "failed",
          recovery: take,
          error: modelFailed,
        },
      },
    }),
  },
  {
    id: "delivery-failed",
    seed: (lang) => ({
      ...withNotes(lang),
      snapshot: { overlayNotice: notice("deliveryFailed", { detail: deliveryError }) },
    }),
  },
  {
    id: "toast-error",
    seed: withNotes,
    adapter: () => ({ startRecording: fails("[microphone_unavailable] the microphone is gone") }),
    steps: () => ui.click("dictate.action.start"),
  },

  { id: "history-empty", seed: () => ({ history: [] }), steps: openHistory },
  { id: "history", seed: withNotes, steps: openHistory },
  {
    id: "history-all-states",
    seed: (lang) => ({
      history: [
        failedNote(),
        processingNote(),
        cancelledNote(),
        emptyNote(),
        audiolessNote(),
        ...notes(lang),
      ],
    }),
    steps: openHistory,
  },
  { id: "history-cancelled", seed: () => ({ history: [cancelledNote()] }), steps: openHistory },
  { id: "history-no-speech", seed: () => ({ history: [emptyNote()] }), steps: openHistory },
  { id: "history-no-audio", seed: () => ({ history: [audiolessNote()] }), steps: openHistory },
  {
    id: "history-long",
    seed: (lang) => ({
      history: [note("note-long", { text: longText(lang), durationMs: 754_000 }), ...notes(lang)],
    }),
    steps: openHistory,
  },
  {
    id: "history-many",
    seed: (lang) => ({ history: manyNotes(lang) }),
    steps: openHistory,
  },
  {
    id: "history-loading",
    adapter: () => ({
      listHistory: (query) => (query.status ? Promise.resolve([]) : never()),
    }),
    steps: openHistory,
  },
  {
    id: "history-load-error",
    adapter: () => ({
      listHistory: (query) => (query.status ? Promise.resolve([]) : Promise.reject(databaseLocked)),
    }),
    steps: openHistory,
  },
  {
    id: "history-no-results",
    seed: withNotes,
    steps: async () => {
      await openHistory();
      await ui.type("history.search.label", "xyz");
      await ui.see(translate("history.empty.title"));
    },
  },
  {
    id: "history-edited",
    seed: withNotes,
    steps: async (lang) => {
      await openHistory();
      await ui.type("history.transcript.title", `${notes(lang)[0].text} Loquara.`);
      await ui.see(translate("history.transcript.saved"));
    },
  },
  {
    id: "history-save-failed",
    seed: withNotes,
    adapter: () => ({ saveTranscript: fails(databaseLocked) }),
    steps: async (lang) => {
      await openHistory();
      await ui.type("history.transcript.title", `${notes(lang)[0].text} Loquara.`);
      await ui.see(translate("history.transcript.saveFailed", { error: "" }).trim());
    },
  },
  {
    id: "history-filter",
    seed: withNotes,
    steps: async () => {
      await openHistory();
      await ui.openSelect("history.filter.label");
    },
  },
  {
    id: "history-delete",
    seed: withNotes,
    steps: async () => {
      await openHistory();
      await ui.click("history.action.delete");
    },
  },
  {
    id: "history-clear-failed",
    seed: (lang) => ({ history: [failedNote(), ...notes(lang)] }),
    steps: async () => {
      await openHistory();
      await ui.click("history.action.clearFailed");
    },
  },

  {
    id: "vocabulary-empty",
    seed: () => ({ vocabulary: [], suggestions: [] }),
    steps: () => ui.click("vocab.title"),
  },
  {
    id: "vocabulary",
    height: 900,
    seed: () => ({ vocabulary: manyWords }),
    steps: async () => {
      await ui.click("vocab.title");
      await ui.click("vocab.aliases.toggle");
    },
  },
  {
    id: "vocabulary-loading",
    adapter: () => ({ listVocabulary: never }),
    steps: () => ui.click("vocab.title"),
  },
  {
    id: "vocabulary-error",
    adapter: () => ({ listVocabulary: fails(databaseLocked) }),
    steps: () => ui.click("vocab.title"),
  },

  { id: "settings-dictation", height: 1000, steps: () => openSettings("dictation") },
  {
    id: "settings-speech-language",
    height: 1000,
    steps: async () => {
      await openSettings("dictation");
      await ui.openSelect("settings.speechLanguage.label");
    },
  },
  {
    id: "settings-shortcut-capture",
    steps: async () => {
      await openSettings("dictation");
      await ui.click("settings.shortcut.recordAria", { shortcut: "Ctrl + Space" });
    },
  },
  {
    id: "settings-microphones",
    height: 1300,
    seed: () => ({
      settings: {
        microphones: {
          selection: "favorites",
          selectedId: null,
          favorites: [
            { id: "studio", name: "Studio USB" },
            { id: "headset", name: "Headset" },
          ],
          hiddenIds: ["camera"],
          allowSystemDefaultFallback: true,
          unresolvedLegacyName: null,
        },
      },
      devices: [
        { id: "default", name: "Realtek Audio", isDefault: true, available: true },
        { id: "studio", name: "Studio USB", isDefault: false, available: true },
        { id: "camera", name: "Webcam", isDefault: false, available: true },
      ],
    }),
    steps: async () => {
      await openSettings("dictation");
      await ui.click("settings.mic.manage");
    },
  },
  {
    id: "settings-microphone-error",
    height: 1000,
    adapter: () => ({ listInputDevices: fails("[system_failed] audio service is not running") }),
    steps: () => openSettings("dictation"),
  },
  { id: "settings-text-empty", height: 1000, steps: () => openSettings("text") },
  {
    id: "settings-text",
    height: 1200,
    seed: (lang) => ({
      settings: {
        snippets: [
          {
            trigger: lang === "pl" ? "mój podpis" : "my signature",
            text: lang === "pl" ? "Pozdrawiam\nJan Kowalski" : "Best regards\nJane Doe",
          },
          {
            trigger: lang === "pl" ? "link do kalendarza" : "calendar link",
            text: "https://example.com/calendar",
          },
        ],
        appProfiles: [
          { app: "slack", noTrailingPeriod: true, lowercaseStart: true, pressEnter: false },
          {
            app: "windowsterminal",
            noTrailingPeriod: true,
            lowercaseStart: false,
            pressEnter: true,
          },
        ],
      },
    }),
    steps: () => openSettings("text"),
  },
  { id: "settings-models", steps: () => openSettings("models") },
  {
    id: "settings-models-downloading",
    seed: () => ({ models: missingModels(DEMO_MODELS), snapshot: { download } }),
    adapter: () => downloading,
    steps: () => openSettings("models"),
  },
  {
    id: "settings-models-error",
    adapter: () => ({
      listModels: fails("[storage_failed] access denied"),
    }),
    steps: () => openSettings("models"),
  },
  {
    id: "settings-model-delete",
    seed: () => ({
      models: [
        accurateModel,
        { ...fastModel, status: "ready", installedSizeBytes: fastModel.estimatedSizeBytes },
      ],
    }),
    steps: async () => {
      await openSettings("models");
      await ui.click("settings.models.removeAria", { model: fastModel.display });
    },
  },
  { id: "settings-app", height: 900, steps: () => openSettings("app") },
  {
    id: "settings-save-failed",
    height: 1000,
    adapter: () => ({ updateSettings: fails(databaseLocked) }),
    steps: async () => {
      await openSettings("dictation");
      await ui.click("settings.autoPaste.label");
      await ui.see(translate("settings.saveError", { error: normalizeError(databaseLocked) }));
    },
  },
];

const overlayNotice = (...args: Parameters<typeof notice>) => ({
  seed: () => ({ snapshot: { overlayNotice: notice(...args) } }),
});

const overlayScenes: Omit<Scene, "window">[] = [
  { id: "boot", adapter: () => ({ getAppSnapshot: never }) },
  { id: "init-error", adapter: () => ({ getAppSnapshot: fails(databaseLocked) }) },
  { id: "recording", seed: () => ({ snapshot: recording() }), adapter: () => level },
  {
    id: "recording-actions",
    seed: () => ({ snapshot: recording() }),
    adapter: () => level,
    steps: () => ui.focus("overlay.stop"),
  },
  {
    id: "transcribing",
    seed: () => ({ snapshot: { dictation: { status: "processing", ...take } } }),
  },
  {
    id: "transcribing-actions",
    seed: () => ({ snapshot: { dictation: { status: "processing", ...take } } }),
    steps: () => ui.focus("overlay.cancel"),
  },
  {
    id: "pasting",
    seed: () => ({ snapshot: { dictation: { status: "pasting", transcript: "…", ...take } } }),
  },
  {
    id: "undo-cancel",
    seed: () => ({ snapshot: { dictation: { status: "cancelling", ...take } } }),
  },
  {
    id: "failed",
    seed: () => ({
      snapshot: {
        dictation: {
          status: "failed",
          recovery: take,
          error: modelFailed,
        },
      },
    }),
  },
  { id: "pasted", ...overlayNotice("pasteRequested") },
  { id: "copied", ...overlayNotice("copied") },
  { id: "no-speech", ...overlayNotice("noSpeech") },
  { id: "microphone-too-loud", ...overlayNotice("pasteRequested", { micLevel: "clipping" }) },
  { id: "microphone-too-quiet", ...overlayNotice("copied", { micLevel: "quiet" }) },
  { id: "cancelled", ...overlayNotice("cancelled") },
  { id: "delivery-failed", ...overlayNotice("deliveryFailed", { detail: deliveryError }) },
  {
    id: "delivery-failed-actions",
    ...overlayNotice("deliveryFailed", { detail: deliveryError }),
    steps: () => ui.focus("overlay.openDetails"),
  },
  {
    id: "start-failed",
    ...overlayNotice("startFailed", { detail: "[microphone_unavailable] the microphone is gone" }),
  },
];

export const scenes: Scene[] = [
  ...mainScenes.map((scene) => ({ ...scene, window: "main" as const })),
  ...overlayScenes.map((scene) => ({
    ...scene,
    id: `overlay-${scene.id}`,
    window: "overlay" as const,
  })),
];

export function sceneAdapter(scene: Scene, lang: I18nLanguage, theme: Theme = "dark"): AppAdapter {
  const seed = scene.seed?.(lang) ?? withNotes(lang);
  return {
    ...createBrowserAdapter({ ...seed, settings: { ...seed.settings, language: lang, theme } }),
    ...scene.adapter?.(lang),
  };
}
