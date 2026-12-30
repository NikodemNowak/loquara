import { useEffect } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import type { ToastKind } from "../components/Toast";
import { transcriptDrafts, type TranscriptDrafts } from "../features/history/transcriptDrafts";
import { errorDetail, normalizeError } from "../lib/errors";
import { translate } from "../lib/i18n";
import { isTauriWindow, type AppAdapter } from "../lib/tauri";

const CLOSE_TIMEOUT_MS = 3000;

type Toast = (message: string, kind: ToastKind, detail?: string) => void;

/**
 * Decides whether the window may close. The first attempt is held back when an
 * edit cannot be stored, so the user can copy it; the second always succeeds,
 * and so does one whose save takes suspiciously long.
 */
export function closeGuard(drafts: Pick<TranscriptDrafts, "finishAll">) {
  let warned = false;
  return async () => {
    const timeout = new Promise<boolean>((resolve) =>
      setTimeout(() => resolve(true), CLOSE_TIMEOUT_MS),
    );
    const mayClose = warned || (await Promise.race([drafts.finishAll(), timeout]));
    warned = !mayClose;
    return mayClose;
  };
}

/** Keeps edited transcripts safe for as long as the window lives, whatever page is open. */
export function useTranscriptSaving(
  adapter: AppAdapter,
  onSaved: () => Promise<void>,
  onToast: Toast,
) {
  useEffect(
    () =>
      transcriptDrafts(adapter).onOutcome((outcome) => {
        if (outcome.kind === "failed") {
          onToast(
            translate("history.transcript.saveFailed", { error: normalizeError(outcome.error) }),
            "error",
            errorDetail(outcome.error),
          );
          return;
        }
        if (outcome.learned === 1) onToast(translate("history.transcript.savedOne"), "success");
        else if (outcome.learned > 1)
          onToast(translate("history.transcript.savedMany", { count: outcome.learned }), "success");
        void onSaved();
      }),
    [adapter, onSaved, onToast],
  );

  useEffect(() => {
    const save = () => void transcriptDrafts(adapter).saveAll();
    window.addEventListener("blur", save);
    return () => window.removeEventListener("blur", save);
  }, [adapter]);

  useEffect(() => {
    if (!isTauriWindow()) return;
    const mayClose = closeGuard(transcriptDrafts(adapter));
    const unlisten = getCurrentWindow().onCloseRequested(async (event) => {
      if (!(await mayClose())) event.preventDefault();
    });
    return () => void unlisten.then((dispose) => dispose());
  }, [adapter]);
}
