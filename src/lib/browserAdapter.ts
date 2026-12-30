import type {
  AppSettings,
  AppSnapshot,
  InputDeviceInfo,
  InputDevicesChanged,
  ModelDescriptor,
  HardwareInfo,
  HistoryQuery,
  Recording,
  VocabularyEntry,
  VocabularySuggestion,
} from "./types";
import { realtimeEnabled } from "./types";
import { microphoneChoices, microphonePreferences, resolveMicrophone } from "./microphones";
import { translate } from "./i18n/lang";
import type { AppAdapter } from "./tauri";

type Listener<T> = (payload: T) => void;

const LANGUAGES = "ar de el en es fr it ja ko nl pl pt vi zh".split(" ");

export const DEMO_MODELS: ModelDescriptor[] = [
  {
    key: "cohere-2b",
    id: "CohereLabs/cohere-transcribe-2.0 (Q8_0)",
    provider: "Cohere",
    source: "local",
    revision: "",
    display: "Cohere Transcribe 2",
    minVramGb: 4,
    minRamGb: 4,
    languages: LANGUAGES,
    estimatedSizeBytes: 2_352_361_856,
    status: "ready",
    installedSizeBytes: 2_352_361_856,
    message: null,
    tier: "accurate",
    recommended: true,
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
    languages: LANGUAGES,
    estimatedSizeBytes: 527_797_280,
    status: "not_installed",
    installedSizeBytes: null,
    message: null,
    tier: "fast",
    recommended: false,
  },
];

const initialSettings: AppSettings = {
  inputDevice: null,
  shortcut: "Ctrl+Space",
  activationMode: "toggle",
  autoPaste: true,
  retentionDays: 30,
  launchOnLogin: false,
  startMinimized: false,
  showOverlay: true,
  overlaySize: "mini",
  model: "cohere-2b",
  streaming: false,
  realtimeByEngine: {},
  language: "system",
  speechLanguage: "pl",
  theme: "dark",
  modelKeepAliveSecs: 0,
  pasteMode: "auto",
  mediaDuringDictation: "muffle",
  fillerRemoval: "light",
  voiceCommands: true,
  snippets: [],
  appProfiles: [],
};

/** A speech-shaped envelope, so the demo mode looks like real dictation. */
const demoPeaks = (seed: number): number[] => {
  let value = seed * 2_654_435_761;
  const next = () => {
    value = (value * 1_103_515_245 + 12_345) & 0x7fffffff;
    return value / 0x7fffffff;
  };
  return Array.from({ length: 200 }, (_, index) => {
    const syllable = 0.5 + 0.5 * Math.sin(index / 3.1);
    const phrase = index % 47 < 6 ? 0.12 : 1;
    return Math.round(Math.min(1, syllable * phrase * (0.55 + 0.45 * next())) * 255);
  });
};

const demoHistory = (): Recording[] =>
  [
    [
      "r1",
      "Przygotuj proszę podsumowanie dzisiejszego spotkania i wyślij je do zespołu.",
      "completed",
      24_000,
      "Word",
    ],
    ["r2", "Omówiliśmy harmonogram wdrożenia oraz kluczowe ryzyka.", "completed", 18_000, "Teams"],
    [
      "r3",
      "W załączniku przesyłam uwagi do umowy i propozycję zmian.",
      "completed",
      12_000,
      "Outlook",
    ],
    ["r4", null, "failed", 9_000, null],
    [
      "r5",
      "Sprawdź proszę najnowsze wymagania i daj znać, jeśli coś jest niejasne.",
      "completed",
      17_000,
      "Edge",
    ],
  ].map(([id, text, status, durationMs, sourceApp], index) => ({
    id: String(id),
    peaks: demoPeaks(index + 1),
    createdAt: Date.now() - index * 3_600_000,
    durationMs: Number(durationMs),
    status: status as Recording["status"],
    text: text as string | null,
    model: "Cohere Transcribe 2",
    audioPath: `C:\\Loquara\\recordings\\${id}.wav`,
    sourceApp: sourceApp as string | null,
    error:
      status === "failed" ? "[model_load_failed] could not load the model: out of memory" : null,
  }));

const demoDevices: InputDeviceInfo[] = [
  { id: "default", name: "Mikrofon (domyślny)", isDefault: true, available: true },
  { id: "studio", name: "Mikrofon USB", isDefault: false, available: true },
];

const demoVocabulary: VocabularyEntry[] = [
  { id: 1, term: "Cohere", aliases: ["koher"] },
  { id: 2, term: "Loquara", aliases: [] },
  { id: 3, term: "Claude Code", aliases: [] },
];

const demoHardware: HardwareInfo = {
  gpu: { name: "NVIDIA GeForce RTX 5080", memoryGb: 16, dedicated: true },
  cpuThreads: 24,
  recommendedModel: "cohere-2b",
};

/** Starting data for the demo adapter; whatever is left out uses the defaults above. */
export interface DemoSeed {
  settings?: Partial<AppSettings>;
  snapshot?: Partial<AppSnapshot>;
  history?: Recording[];
  vocabulary?: VocabularyEntry[];
  suggestions?: VocabularySuggestion[];
  devices?: InputDeviceInfo[];
  models?: ModelDescriptor[];
  hardware?: HardwareInfo;
}

export function createBrowserAdapter(seed: DemoSeed = {}): AppAdapter {
  let settings = { ...initialSettings, ...seed.settings };
  const devices = seed.devices ?? demoDevices;
  const models = seed.models ?? DEMO_MODELS;
  settings.microphones = microphonePreferences(settings, devices);
  const deviceListeners = new Set<Listener<InputDevicesChanged>>();
  let deviceGeneration = 0;
  const modelSummary = () => {
    const model = models.find((item) => item.key === settings.model) ?? models[0];
    return {
      key: model.key,
      display: model.display,
      provider: model.provider,
      installed: model.status === "ready",
      totalBytes: model.estimatedSizeBytes,
    };
  };
  let snapshot: AppSnapshot = {
    dictation: { status: "idle" },
    settings,
    modelLoading: false,
    model: modelSummary(),
    liveTranscript: null,
    ...seed.snapshot,
  };
  let history = seed.history ?? demoHistory();
  let vocabulary = seed.vocabulary ?? demoVocabulary;
  const matching = (query: HistoryQuery) => {
    const term = query.search?.trim().toLocaleLowerCase("pl") ?? "";
    return history.filter(
      (item) =>
        (!query.status || item.status === query.status) &&
        `${item.text ?? ""} ${item.error ?? ""} ${item.sourceApp ?? ""}`
          .toLocaleLowerCase("pl")
          .includes(term),
    );
  };
  const saveText = (recordingId: string, text: string) => {
    history = history.map((item) => (item.id === recordingId ? { ...item, text } : item));
  };
  const stateListeners = new Set<Listener<AppSnapshot>>();
  const levelListeners = new Set<Listener<number>>();
  const emit = () => stateListeners.forEach((listener) => listener(snapshot));
  let generation = 0;
  const timers = new Set<number>();
  const schedule = (work: () => void, ms: number) => {
    const token = generation;
    const timer = window.setTimeout(() => {
      timers.delete(timer);
      if (token === generation) work();
    }, ms);
    timers.add(timer);
  };
  const invalidate = () => {
    generation += 1;
    timers.forEach((timer) => window.clearTimeout(timer));
    timers.clear();
  };
  const setState = (dictation: AppSnapshot["dictation"]) => {
    snapshot = {
      ...snapshot,
      dictation,
      settings,
      modelLoading: false,
      model: modelSummary(),
      liveTranscript: dictation.status === "idle" ? null : snapshot.liveTranscript,
    };
    emit();
    return snapshot;
  };
  return {
    getAppSnapshot: async () => snapshot,
    listInputDevices: async () =>
      microphoneChoices(microphonePreferences(settings, devices), devices),
    onInputDevicesChanged: async (listener) => {
      deviceListeners.add(listener);
      return () => deviceListeners.delete(listener);
    },
    startRecording: async () => {
      resolveMicrophone(microphonePreferences(settings, devices), devices);
      invalidate();
      const id = `demo-${Date.now()}-${generation}`;
      const preview = realtimeEnabled(settings, true);
      snapshot = {
        dictation: { status: "recording", recordingId: id, audioPath: `${id}.wav` },
        settings,
        modelLoading: false,
        model: modelSummary(),
        recordingStartedAt: Date.now(),
        liveTranscript: preview
          ? { recordingId: id, text: "", revision: 0, status: "listening" }
          : null,
      };
      emit();
      if (preview)
        [800, 1600, 2400].forEach((delay, index) =>
          schedule(() => {
            if (snapshot.dictation.status !== "recording" || snapshot.dictation.recordingId !== id)
              return;
            const words = translate("demo.previewText").split(" ");
            snapshot = {
              ...snapshot,
              liveTranscript: {
                recordingId: id,
                text: words.slice(0, Math.ceil((words.length * (index + 1)) / 3)).join(" "),
                revision: index + 1,
                status: "draft",
              },
            };
            levelListeners.forEach((listener) => listener(0.34 + index * 0.12));
            emit();
          }, delay),
        );
      return snapshot;
    },
    stopRecording: async () => {
      if (snapshot.dictation.status !== "recording") return snapshot;
      const { recordingId, audioPath } = snapshot.dictation;
      invalidate();
      if (snapshot.liveTranscript)
        snapshot = {
          ...snapshot,
          liveTranscript: { ...snapshot.liveTranscript, status: "finalizing" },
        };
      setState({ status: "processing", recordingId, audioPath });
      schedule(() => {
        history = [
          {
            id: recordingId,
            createdAt: Date.now(),
            durationMs: 8_000,
            status: "completed",
            text: "To jest przykładowa transkrypcja z trybu demonstracyjnego.",
            model: "Cohere Transcribe 2",
            audioPath,
            sourceApp: null,
            error: null,
            peaks: demoPeaks(history.length + 1),
          },
          ...history,
        ];
        setState({ status: "idle" });
      }, 900);
      return snapshot;
    },
    cancelRecording: async () => {
      invalidate();
      return setState({ status: "idle" });
    },
    requestCancel: async () => {
      invalidate();
      return setState({ status: "idle" });
    },
    hideOverlay: async () => undefined,
    dismissOverlayNotice: async (key, owner) => {
      if (
        snapshot.overlayNotice?.key === key &&
        snapshot.overlayNotice.generation === owner &&
        owner === generation
      ) {
        snapshot = { ...snapshot, overlayNotice: null };
        emit();
      }
      return snapshot;
    },
    openOverlayDetails: async () => undefined,
    saveOverlayPosition: async () => undefined,
    setShortcutSuspended: async () => undefined,
    retryTranscription: async (recordingId) => {
      const item = history.find((recording) => recording.id === recordingId);
      if (!item?.audioPath) throw new Error("[audio_missing] this recording has no audio file");
      invalidate();
      snapshot = { ...snapshot, overlayNotice: null };
      return setState({ status: "processing", recordingId, audioPath: item.audioPath });
    },
    pasteTranscript: async () => undefined,
    listHistory: async (query) => {
      const offset = query.offset ?? 0;
      return matching(query).slice(offset, offset + (query.limit ?? Infinity));
    },
    countHistory: async (query) => matching(query).length,
    deleteHistory: async (recordingId) => {
      const before = history.length;
      history = history.filter((item) => item.id !== recordingId);
      return before !== history.length;
    },
    exportTranscript: async (recordingId) => {
      const item = history.find((recording) => recording.id === recordingId);
      if (!item?.text) throw new Error("[no_transcript] this recording has no transcript");
      return `${item.text}`;
    },
    clearFailedRecordings: async () => {
      const before = history.length;
      history = history.filter((item) => item.status !== "failed");
      return before - history.length;
    },
    playRecording: async () => undefined,
    getRecordingAudio: async () => new Uint8Array(0),
    revealRecording: async () => undefined,
    openRecordingsFolder: async () => undefined,
    openModelFolder: async () => undefined,
    saveTranscript: async (recordingId, text) => saveText(recordingId, text),
    correctTranscript: async (recordingId, _previous, text) => {
      saveText(recordingId, text);
      return 0;
    },
    listVocabulary: async () => [...vocabulary],
    addVocabulary: async (term, aliases) => {
      const existing = vocabulary.find(
        (item) => item.term.toLocaleLowerCase() === term.toLocaleLowerCase(),
      );
      const item = existing
        ? {
            ...existing,
            aliases: [
              ...existing.aliases,
              ...aliases.filter(
                (alias) =>
                  !existing.aliases.some(
                    (known) => known.toLocaleLowerCase() === alias.toLocaleLowerCase(),
                  ),
              ),
            ],
          }
        : { id: Math.max(0, ...vocabulary.map(({ id }) => id)) + 1, term, aliases };
      vocabulary = existing
        ? vocabulary.map((entry) => (entry.id === item.id ? item : entry))
        : [...vocabulary, item];
      return item;
    },
    deleteVocabulary: async (id) => {
      const before = vocabulary.length;
      vocabulary = vocabulary.filter((item) => item.id !== id);
      return before !== vocabulary.length;
    },
    vocabularySuggestions: async () => {
      if (seed.suggestions) return seed.suggestions;
      const term = vocabulary.find(
        (item) => item.term === "Loquara" && !item.aliases.includes("lokwara"),
      );
      return term
        ? [
            {
              termId: term.id,
              term: term.term,
              heard: "lokwara",
              count: 3,
              example: "…wklej to do lokwara i sprawdź…",
            },
          ]
        : [];
    },
    getSettings: async () => settings,
    getModelStatus: async () => {
      const { display, installed } = modelSummary();
      return {
        state: installed ? "ready" : "not_installed",
        model: display,
        revision: "",
        device: null,
        message: null,
      };
    },
    listModels: async () => models,
    getHardware: async () => seed.hardware ?? demoHardware,
    downloadModel: async () => undefined,
    cancelDownload: async () => undefined,
    deleteModel: async () => undefined,
    updateSettings: async (next) => {
      const microphones = microphonePreferences(next, devices);
      if (microphones.selection === "manual" && microphones.selectedId !== null)
        microphones.hiddenIds = microphones.hiddenIds.filter((id) => id !== microphones.selectedId);
      settings = { ...next, microphones, inputDevice: microphones.selectedId, overlaySize: "mini" };
      const change = {
        generation: ++deviceGeneration,
        devices: microphoneChoices(microphones, devices),
      };
      deviceListeners.forEach((listener) => listener(change));
      snapshot = { ...snapshot, settings, model: modelSummary() };
      emit();
      return { settings, warning: null };
    },
    updateSettingValue: async () => undefined,
    onState: async (listener) => {
      stateListeners.add(listener);
      return () => stateListeners.delete(listener);
    },
    onLevel: async (listener) => {
      levelListeners.add(listener);
      return () => levelListeners.delete(listener);
    },
    onModelProgress: async () => () => undefined,
    onError: async () => () => undefined,
  };
}
