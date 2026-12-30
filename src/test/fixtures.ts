import type { AppAdapter } from "../lib/tauri";
import type {
  AppSettings,
  AppSnapshot,
  HistoryQuery,
  Recording,
  VocabularyEntry,
} from "../lib/types";
export const recordings: Recording[] = [
  {
    id: "failed-1",
    createdAt: 1_786_000_000_000,
    durationMs: 14_000,
    status: "failed",
    text: null,
    model: "NVIDIA Parakeet 0.6B v3",
    audioPath: "C:\\Mow\\failed-1.wav",
    sourceApp: "Word",
    error: "[model_load_failed] onnxruntime error 7",
    peaks: [40, 180, 90, 220, 60],
  },
  {
    id: "active-1",
    createdAt: 1_786_000_100_000,
    durationMs: 4_000,
    status: "recording",
    text: null,
    model: null,
    audioPath: "C:\\Mow\\active-1.wav",
    sourceApp: null,
    error: null,
    // Still capturing, so the envelope does not exist yet.
    peaks: null,
  },
  {
    id: "complete-1",
    createdAt: 1_786_000_200_000,
    durationMs: 24_000,
    status: "completed",
    text: "Przygotuj proszę podsumowanie spotkania.",
    model: "NVIDIA Parakeet 0.6B v3",
    audioPath: "C:\\Mow\\complete-1.wav",
    sourceApp: "Outlook",
    error: null,
    peaks: [10, 120, 200, 255, 140, 60, 20],
  },
];
export const settings: AppSettings = {
  inputDevice: null,
  shortcut: "Ctrl+Space",
  activationMode: "toggle",
  autoPaste: true,
  retentionDays: 30,
  launchOnLogin: true,
  startMinimized: false,
  showOverlay: true,
  overlaySize: "mini",
  model: "cohere-2b",
  streaming: true,
  realtimeByEngine: { "local:cohere-2b": true },
  language: "system",
  speechLanguage: "pl",
  modelKeepAliveSecs: 0,
  pasteMode: "auto",
  mediaDuringDictation: "muffle",
  fillerRemoval: "light",
  voiceCommands: true,
  snippets: [],
  appProfiles: [],
};
export const snapshot: AppSnapshot = {
  dictation: { status: "idle" },
  settings,
  model: {
    key: "cohere-2b",
    display: "Cohere Transcribe 2",
    provider: "Cohere",
    installed: true,
    totalBytes: 2_352_361_856,
  },
  modelLoading: false,
};
/** What the backend answers to a history query, for a list held in a test. */
export function historyPage(items: Recording[], query: HistoryQuery): Recording[] {
  const term = query.search?.toLowerCase() ?? "";
  const offset = query.offset ?? 0;
  return items
    .filter((item) => !query.status || item.status === query.status)
    .filter((item) => `${item.text ?? ""} ${item.error ?? ""}`.toLowerCase().includes(term))
    .slice(offset, offset + (query.limit ?? Infinity));
}
export function adapterStub(overrides: Partial<AppAdapter> = {}): AppAdapter {
  const vocabulary: VocabularyEntry[] = [];
  let currentSettings = { ...settings };
  return {
    getAppSnapshot: async () => snapshot,
    listInputDevices: async () => [
      { id: "default", name: "Mikrofon domyślny", isDefault: true, available: true },
    ],
    startRecording: async () => snapshot,
    stopRecording: async () => snapshot,
    cancelRecording: async () => snapshot,
    requestCancel: async () => snapshot,
    hideOverlay: async () => undefined,
    dismissOverlayNotice: async () => snapshot,
    openOverlayDetails: async () => undefined,
    saveOverlayPosition: async () => undefined,
    setShortcutSuspended: async () => undefined,
    retryTranscription: async () => snapshot,
    pasteTranscript: async () => undefined,
    listHistory: async (query) => historyPage(recordings, query),
    countHistory: async (query) => historyPage(recordings, query).length,
    deleteHistory: async () => true,
    exportTranscript: async () => "exported.txt",
    clearFailedRecordings: async () => 0,
    playRecording: async () => undefined,
    getRecordingAudio: async () => new Uint8Array(0),
    revealRecording: async () => undefined,
    openRecordingsFolder: async () => undefined,
    openModelFolder: async () => undefined,
    saveTranscript: async () => undefined,
    correctTranscript: async () => 0,
    listVocabulary: async () => vocabulary,
    addVocabulary: async (term, aliases) => {
      const index = vocabulary.findIndex((item) => item.term.toLowerCase() === term.toLowerCase());
      const item =
        index >= 0
          ? {
              ...vocabulary[index],
              aliases: [...new Set([...vocabulary[index].aliases, ...aliases])],
            }
          : { id: Math.max(0, ...vocabulary.map(({ id }) => id)) + 1, term, aliases };
      if (index >= 0) vocabulary[index] = item;
      else vocabulary.push(item);
      return item;
    },
    deleteVocabulary: async (id) => {
      const index = vocabulary.findIndex((item) => item.id === id);
      if (index >= 0) vocabulary.splice(index, 1);
      return index >= 0;
    },
    vocabularySuggestions: async () => [],
    getSettings: async () => currentSettings,
    getModelStatus: async () => ({
      state: "ready",
      model: "Parakeet TDT 0.6B v3",
      revision: "",
      device: null,
      message: null,
    }),
    getHardware: async () => ({ gpu: null, cpuThreads: 8, recommendedModel: "cohere-nano" }),
    listModels: async () => [
      {
        key: "cohere-2b",
        id: "CohereLabs/cohere-transcribe-2.0 (Q8_0)",
        provider: "Cohere",
        source: "local",
        revision: "",
        display: "Cohere Transcribe 2",
        minVramGb: 4,
        minRamGb: 4,
        languages: ["de", "en", "pl"],
        estimatedSizeBytes: 2_352_361_856,
        status: "ready",
        installedSizeBytes: 2_352_361_856,
        message: null,
        tier: "accurate",
        recommended: false,
      },
      {
        key: "cohere-nano",
        id: "CohereLabs/cohere-transcribe-2.0-nano (Q8_0)",
        provider: "Cohere",
        source: "local",
        revision: "",
        display: "Cohere Transcribe 2 Nano",
        minVramGb: 0,
        minRamGb: 2,
        languages: ["de", "en", "pl"],
        estimatedSizeBytes: 527_797_280,
        status: "not_installed",
        installedSizeBytes: null,
        message: null,
        tier: "fast",
        recommended: true,
      },
    ],
    downloadModel: async () => undefined,
    cancelDownload: async () => undefined,
    deleteModel: async () => undefined,
    updateSettings: async (next) => {
      currentSettings = { ...next };
      return { settings: currentSettings, warning: null };
    },
    updateSettingValue: async () => undefined,
    onState: async () => () => undefined,
    onLevel: async () => () => undefined,
    onModelProgress: async () => () => undefined,
    onInputDevicesChanged: async () => () => undefined,
    onError: async () => () => undefined,
    ...overrides,
  };
}
