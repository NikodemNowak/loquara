import { useCallback, useEffect, useRef, useState } from "react";
import type { AppAdapter } from "../lib/tauri";
import type { AppSettings, AppSnapshot, Recording } from "../lib/types";
import { normalizeError } from "../lib/errors";
import { translate } from "../lib/i18n/lang";
const fallbackSettings: AppSettings = {
  inputDevice: null,
  shortcut: "Ctrl+Space",
  autoPaste: true,
  retentionDays: 30,
  launchOnLogin: false,
  startMinimized: false,
  showOverlay: true,
  overlaySize: "mini",
  model: "cohere-2b",
  streaming: true,
  language: "system",
  modelKeepAliveSecs: 0,
  pasteMode: "auto",
  mediaDuringDictation: "muffle",
  fillerRemoval: "light",
  voiceCommands: true,
  snippets: [],
  appProfiles: [],
};
export function useAppModel(adapter: AppAdapter, onError: (message: string) => void) {
  const [snapshot, setSnapshot] = useState<AppSnapshot>({
    dictation: { status: "idle" },
    settings: fallbackSettings,
    modelLoading: false,
  });
  const [history, setHistory] = useState<Recording[]>([]);
  const [loading, setLoading] = useState(true);
  const previousStatus = useRef(snapshot.dictation.status);
  const mounted = useRef(true);
  const historySeq = useRef(0);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const refreshHistory = useCallback(async () => {
    const seq = ++historySeq.current;
    try {
      const next = await adapter.listHistory({ limit: 250 });
      if (mounted.current && seq === historySeq.current) {
        setHistory(next);
      }
    } catch (error) {
      if (mounted.current) {
        onError(translate("useAppModel.loadHistoryError", { error: normalizeError(error) }));
      }
    }
  }, [adapter, onError]);
  useEffect(() => {
    let active = true;
    let stateEventSeen = false;
    const unlisteners: Array<() => void> = [];
    const keepOrDispose = (unlisten: () => void) => {
      if (active) unlisteners.push(unlisten);
      else unlisten();
    };
    const initHistorySeq = ++historySeq.current;
    Promise.all([adapter.getAppSnapshot(), adapter.listHistory({ limit: 250 })])
      .then(([nextSnapshot, nextHistory]) => {
        if (!active) return;
        if (!stateEventSeen) {
          previousStatus.current = nextSnapshot.dictation.status;
          setSnapshot(nextSnapshot);
        }
        if (nextSnapshot.startupWarning)
          onError(translate("useAppModel.startupWarning", { error: nextSnapshot.startupWarning }));
        if (initHistorySeq === historySeq.current) {
          setHistory(nextHistory);
        }
      })
      .catch((error) => {
        if (active) onError(translate("useAppModel.initError", { error: normalizeError(error) }));
      })
      .finally(() => active && setLoading(false));
    adapter
      .onState((next) => {
        if (!active) return;
        stateEventSeen = true;
        const wasTerminal =
          ["processing", "pasting"].includes(previousStatus.current) &&
          ["idle", "failed"].includes(next.dictation.status);
        previousStatus.current = next.dictation.status;
        setSnapshot(next);
        if (wasTerminal) void refreshHistory();
      })
      .then(keepOrDispose);
    adapter.onError(onError).then(keepOrDispose);
    return () => {
      active = false;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [adapter, onError, refreshHistory]);
  return { snapshot, setSnapshot, history, refreshHistory, loading };
}
