import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppSettings,
  AppSnapshot,
  HistoryQuery,
  InputDeviceInfo,
  InputDevicesChanged,
  HardwareInfo,
  ModelDescriptor,
  ModelDownloadProgress,
  ModelStatus,
  Recording,
  SettingsUpdateResult,
  VocabularyEntry,
  VocabularySuggestion,
} from "./types";
import { normalizeError } from "./errors";
import { translate } from "./i18n/lang";
import { createBrowserAdapter } from "./browserAdapter";

export { createBrowserAdapter };

type Listener<T> = (payload: T) => void;
export interface AppAdapter {
  getAppSnapshot(): Promise<AppSnapshot>;
  listInputDevices(): Promise<InputDeviceInfo[]>;
  onInputDevicesChanged(listener: Listener<InputDevicesChanged>): Promise<UnlistenFn>;
  startRecording(): Promise<AppSnapshot>;
  stopRecording(): Promise<AppSnapshot>;
  cancelRecording(): Promise<AppSnapshot>;
  requestCancel(): Promise<AppSnapshot>;
  hideOverlay(): Promise<void>;
  dismissOverlayNotice(key: string, generation: number): Promise<AppSnapshot>;
  openOverlayDetails(key: string, generation: number): Promise<void>;
  saveOverlayPosition(x: number, y: number): Promise<void>;
  setShortcutSuspended(suspended: boolean): Promise<void>;
  retryTranscription(recordingId: string): Promise<AppSnapshot>;
  pasteTranscript(recordingId?: string): Promise<void>;
  listHistory(query: HistoryQuery): Promise<Recording[]>;
  /** How many recordings match in the whole history, whatever the page. */
  countHistory(query: HistoryQuery): Promise<number>;
  deleteHistory(recordingId: string): Promise<boolean>;
  exportTranscript(recordingId: string): Promise<string>;
  clearFailedRecordings(): Promise<number>;
  playRecording(recordingId: string): Promise<void>;
  getRecordingAudio(recordingId: string): Promise<Uint8Array>;
  revealRecording(recordingId: string): Promise<void>;
  openRecordingsFolder(): Promise<void>;
  openModelFolder(modelKey: string): Promise<void>;
  /** Keeps the text of an edit that is still going on. */
  saveTranscript(recordingId: string, text: string): Promise<void>;
  /** Ends an edit and returns how many words the vocabulary learnt from it. */
  correctTranscript(recordingId: string, previous: string, text: string): Promise<number>;
  listVocabulary(): Promise<VocabularyEntry[]>;
  /** Adding a term that already exists merges the aliases into it. */
  addVocabulary(term: string, aliases: string[]): Promise<VocabularyEntry>;
  deleteVocabulary(id: number): Promise<boolean>;
  vocabularySuggestions(): Promise<VocabularySuggestion[]>;
  getSettings(): Promise<AppSettings>;
  getModelStatus(): Promise<ModelStatus>;
  listModels(): Promise<ModelDescriptor[]>;
  /** The graphics card and processor found, and the model they suggest. */
  getHardware(): Promise<HardwareInfo>;
  downloadModel(model: string): Promise<void>;
  cancelDownload(): Promise<void>;
  deleteModel(model: string): Promise<void>;
  updateSettings(settings: AppSettings): Promise<SettingsUpdateResult>;
  updateSettingValue(key: string, value: unknown): Promise<void>;
  onState(listener: Listener<AppSnapshot>): Promise<UnlistenFn>;
  onLevel(listener: Listener<number>): Promise<UnlistenFn>;
  onModelProgress(listener: Listener<ModelDownloadProgress>): Promise<UnlistenFn>;
  onError(listener: Listener<string>): Promise<UnlistenFn>;
}
export function platformErrorMessage(payload: unknown): string {
  return normalizeError(payload, translate("errors.platform"));
}
function isStateNotManaged(error: unknown): boolean {
  const message = normalizeError(error, "").toLowerCase();
  return message.includes("state not managed") || message.includes("not managed for field");
}
async function invokeAfterStateReady<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  let lastError: unknown;
  for (let attempt = 0; attempt < 40; attempt += 1) {
    try {
      return await invoke<T>(command, args);
    } catch (error) {
      lastError = error;
      if (!isStateNotManaged(error)) throw error;
      await new Promise((resolve) => window.setTimeout(resolve, 50));
    }
  }
  throw lastError ?? new Error(translate("errors.stateInit"));
}
const realAdapter: AppAdapter = {
  getAppSnapshot: () => invokeAfterStateReady("get_app_snapshot"),
  listInputDevices: () => invoke("list_input_devices"),
  onInputDevicesChanged: (listener) =>
    listen<InputDevicesChanged>("audio://devices-changed", (event) => listener(event.payload)),
  startRecording: () => invoke("start_recording"),
  stopRecording: () => invoke("stop_recording"),
  cancelRecording: () => invoke("cancel_recording"),
  requestCancel: () => invoke("request_cancel"),
  hideOverlay: () => invoke("hide_overlay"),
  dismissOverlayNotice: (key, generation) => invoke("dismiss_overlay_notice", { key, generation }),
  openOverlayDetails: (key, generation) => invoke("open_overlay_details", { key, generation }),
  saveOverlayPosition: (x, y) => invoke("save_overlay_position", { x, y }),
  setShortcutSuspended: (suspended) => invoke("set_shortcut_suspended", { suspended }),
  retryTranscription: (recordingId) => invoke("retry_transcription", { recordingId }),
  pasteTranscript: (recordingId) => invoke("paste_transcript", { recordingId }),
  listHistory: (query) => invokeAfterStateReady("list_history", { query }),
  countHistory: (query) => invoke("count_history", { query }),
  deleteHistory: (recordingId) => invoke("delete_history", { recordingId }),
  exportTranscript: (recordingId) => invoke("export_transcript", { recordingId }),
  clearFailedRecordings: () => invoke("clear_failed_recordings"),
  playRecording: (recordingId) => invoke("play_recording", { recordingId }),
  getRecordingAudio: (recordingId) => invoke("read_recording_audio", { recordingId }),
  revealRecording: (recordingId) => invoke("reveal_recording", { recordingId }),
  openRecordingsFolder: () => invoke("reveal_recordings_dir"),
  openModelFolder: (modelKey) => invoke("reveal_model_dir", { model: modelKey }),
  saveTranscript: (recordingId, text) => invoke("save_transcript", { recordingId, text }),
  correctTranscript: (recordingId, previous, text) =>
    invoke("correct_transcript", { recordingId, previous, text }),
  listVocabulary: () => invoke("list_vocabulary"),
  addVocabulary: (term, aliases) => invoke("add_vocabulary", { term, aliases }),
  deleteVocabulary: (id) => invoke("delete_vocabulary", { id }),
  vocabularySuggestions: () => invoke("vocabulary_suggestions"),
  getSettings: () => invoke("get_settings"),
  getModelStatus: () => invoke("get_model_status"),
  listModels: () => invoke("list_models"),
  getHardware: () => invoke("get_hardware"),
  downloadModel: (model) => invoke("download_model", { model }),
  cancelDownload: () => invoke("cancel_download"),
  deleteModel: (model) => invoke("delete_model", { model }),
  updateSettings: (settings) =>
    invoke("update_settings", { settings: { ...settings, overlaySize: "mini" } }),
  updateSettingValue: (key, value) => invoke("update_setting_value", { key, value }),
  onState: (listener) =>
    listen<AppSnapshot>("dictation://state", (event) => listener(event.payload)),
  onLevel: (listener) => listen<number>("dictation://level", (event) => listener(event.payload)),
  onModelProgress: (listener) =>
    listen<ModelDownloadProgress>("models://progress", (event) => listener(event.payload)),
  onError: async (listener) => {
    const unlistenPaste = await listen<unknown>("dictation://paste_error", (event) =>
      listener(platformErrorMessage(event.payload)),
    );
    const unlistenPersistence = await listen<string>("dictation://persistence_error", (event) =>
      listener(platformErrorMessage(event.payload)),
    );
    return () => {
      unlistenPaste();
      unlistenPersistence();
    };
  },
};

export function isTauriWindow(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

let browserAdapter: AppAdapter | undefined;
export function getAdapter(): AppAdapter {
  if (isTauriWindow() || import.meta.env?.PROD) return realAdapter;
  browserAdapter ??= createBrowserAdapter();
  return browserAdapter;
}
