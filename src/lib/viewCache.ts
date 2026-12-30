import type { AppAdapter } from "./tauri";
import type {
  HardwareInfo,
  InputDeviceInfo,
  ModelDescriptor,
  ModelStatus,
  Recording,
  VocabularyEntry,
  VocabularySuggestion,
} from "./types";

/** How many recordings the history loads at a time. */
export const HISTORY_PAGE = 50;

export interface ViewCacheEntry {
  /** The newest page of the unfiltered history. */
  history?: Recording[];
  vocabulary?: VocabularyEntry[];
  vocabularySuggestions?: VocabularySuggestion[];
  devices?: InputDeviceInfo[];
  hardware?: HardwareInfo;
  models?: ModelDescriptor[];
  modelStatus?: Record<string, ModelStatus>;
  preloaded?: boolean;
}

/**
 * Per-adapter in-memory cache so switching tabs (or reopening the main window)
 * renders cached data on the very first frame with zero loading flash.
 * Keyed by WeakMap<AppAdapter, ...> so isolated test adapters never leak state.
 */
const cacheByAdapter = new WeakMap<AppAdapter, ViewCacheEntry>();

export function getViewCache(adapter: AppAdapter): ViewCacheEntry {
  let entry = cacheByAdapter.get(adapter);
  if (!entry) {
    entry = {};
    cacheByAdapter.set(adapter, entry);
  }
  return entry;
}

export function clearModelCache(adapter: AppAdapter): void {
  const entry = cacheByAdapter.get(adapter);
  if (!entry) return;
  entry.models = undefined;
  entry.modelStatus = undefined;
}

export function preloadViewData(adapter: AppAdapter, activeModel?: string): void {
  const entry = getViewCache(adapter);
  if (entry.preloaded) return;
  entry.preloaded = true;

  void Promise.resolve(adapter.listHistory?.({ limit: HISTORY_PAGE, offset: 0 }))
    .then((items) => {
      if (Array.isArray(items)) entry.history ??= items;
    })
    .catch(() => undefined);

  void Promise.resolve(adapter.listVocabulary?.())
    .then((items) => {
      if (Array.isArray(items)) entry.vocabulary = items;
    })
    .catch(() => undefined);

  void Promise.resolve(adapter.vocabularySuggestions?.())
    .then((items) => {
      if (Array.isArray(items)) entry.vocabularySuggestions = items;
    })
    .catch(() => undefined);

  void Promise.resolve(adapter.listInputDevices?.())
    .then((items) => {
      if (Array.isArray(items)) entry.devices = items;
    })
    .catch(() => undefined);

  void Promise.resolve(adapter.getHardware?.())
    .then((found) => {
      if (found) entry.hardware = found;
    })
    .catch(() => undefined);

  void Promise.resolve(adapter.listModels?.())
    .then((items) => {
      if (Array.isArray(items)) entry.models = items;
    })
    .catch(() => undefined);

  if (activeModel) {
    void Promise.resolve(adapter.getModelStatus?.())
      .then((status) => {
        if (status) {
          entry.modelStatus = { ...entry.modelStatus, [activeModel]: status };
        }
      })
      .catch(() => undefined);
  }
}
