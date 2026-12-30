import { useCallback, useEffect, useRef, useState } from "react";
import type { AppAdapter } from "../lib/tauri";
import type { AppSettings, AppSnapshot, Recording } from "../lib/types";
import { errorDetail, normalizeError } from "../lib/errors";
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
/** The start page shows two notes; a few more make up for ones without speech. */
const RECENT_QUERY = { status: "completed", limit: 10 } as const;

export function useAppModel(
  adapter: AppAdapter,
  onError: (message: string, detail?: string) => void,
) {
  const [snapshot, setSnapshot] = useState<AppSnapshot>({
    dictation: { status: "idle" },
    settings: fallbackSettings,
    modelLoading: false,
  });
  const [recent, setRecent] = useState<Recording[]>([]);
  const [historyRevision, setHistoryRevision] = useState(0);
  const [loading, setLoading] = useState(true);
  const [startupError, setStartupError] = useState<unknown>();
  const [startupAttempt, setStartupAttempt] = useState(0);
  const previousStatus = useRef(snapshot.dictation.status);
  const mounted = useRef(true);
  const historySeq = useRef(0);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const reportHistoryError = useCallback(
    (error: unknown) => {
      if (!mounted.current) return;
      onError(
        translate("useAppModel.loadHistoryError", { error: normalizeError(error) }),
        errorDetail(error),
      );
    },
    [onError],
  );
  const refreshHistory = useCallback(async () => {
    const seq = ++historySeq.current;
    setHistoryRevision((revision) => revision + 1);
    try {
      const next = await adapter.listHistory(RECENT_QUERY);
      if (mounted.current && seq === historySeq.current) {
        setRecent(next);
      }
    } catch (error) {
      reportHistoryError(error);
    }
  }, [adapter, reportHistoryError]);
  const retryStartup = useCallback(() => setStartupAttempt((attempt) => attempt + 1), []);
  useEffect(() => {
    let active = true;
    let stateEventSeen = false;
    const unlisteners: Array<() => void> = [];
    const keepOrDispose = (unlisten: () => void) => {
      if (active) unlisteners.push(unlisten);
      else unlisten();
    };
    setLoading(true);
    setStartupError(undefined);
    const initHistorySeq = ++historySeq.current;
    const recentNotes = adapter.listHistory(RECENT_QUERY).catch((error) => {
      if (active) reportHistoryError(error);
      return [];
    });
    Promise.all([adapter.getAppSnapshot(), recentNotes])
      .then(([nextSnapshot, nextRecent]) => {
        if (!active) return;
        if (!stateEventSeen) {
          previousStatus.current = nextSnapshot.dictation.status;
          setSnapshot(nextSnapshot);
        }
        for (const warning of nextSnapshot.startupWarning?.split("\n") ?? [])
          onError(
            translate("useAppModel.startupWarning", { error: normalizeError(warning) }),
            errorDetail(warning),
          );
        if (initHistorySeq === historySeq.current) {
          setRecent(nextRecent);
        }
      })
      .catch((error) => active && setStartupError(error ?? ""))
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
    adapter
      .onError((error) => onError(normalizeError(error), errorDetail(error)))
      .then(keepOrDispose);
    return () => {
      active = false;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [adapter, onError, refreshHistory, reportHistoryError, startupAttempt]);
  return {
    snapshot,
    setSnapshot,
    recent,
    historyRevision,
    refreshHistory,
    loading,
    startupError,
    retryStartup,
  };
}
