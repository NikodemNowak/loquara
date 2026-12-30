import { useCallback, useSyncExternalStore } from "react";

import type { AppAdapter } from "../../lib/tauri";

const SAVE_DELAY_MS = 400;

export interface TranscriptDraft {
  /** The wording on screen. */
  text: string;
  /** The wording in the database. */
  saved: string;
  /** The wording the edit started from, which the vocabulary learns against. */
  original: string;
  status: "pending" | "saving" | "saved" | "failed";
  error?: unknown;
}

export type DraftOutcome = { kind: "saved"; learned: number } | { kind: "failed"; error: unknown };

type SaveAdapter = Pick<AppAdapter, "saveTranscript" | "correctTranscript">;

/**
 * Edited transcripts on their way to the database.
 *
 * They live outside the history page, so switching notes or pages in the
 * middle of a word loses nothing, and a failed save can be tried again.
 */
export class TranscriptDrafts {
  private drafts = new Map<string, TranscriptDraft>();
  private timers = new Map<string, ReturnType<typeof setTimeout>>();
  private queues = new Map<string, Promise<void>>();
  private changeListeners = new Set<() => void>();
  private outcomeListeners = new Set<(outcome: DraftOutcome) => void>();

  constructor(private adapter: SaveAdapter) {}

  subscribe = (listener: () => void) => {
    this.changeListeners.add(listener);
    return () => void this.changeListeners.delete(listener);
  };

  onOutcome(listener: (outcome: DraftOutcome) => void) {
    this.outcomeListeners.add(listener);
    return () => void this.outcomeListeners.delete(listener);
  }

  get(id: string | undefined) {
    return id === undefined ? undefined : this.drafts.get(id);
  }

  edit(id: string, stored: string, text: string) {
    const draft = this.drafts.get(id) ?? {
      saved: stored,
      original: stored,
      text,
      status: "pending",
    };
    this.set(id, { ...draft, text, status: "pending", error: undefined });
    this.cancelTimer(id);
    this.timers.set(
      id,
      setTimeout(() => void this.save(id), SAVE_DELAY_MS),
    );
  }

  /** Stores the text now. Nothing is learnt yet: the edit may not be over. */
  save(id: string) {
    this.cancelTimer(id);
    return this.inTurn(id, async (draft) => {
      if (!draft.text.trim()) return;
      if (draft.text === draft.saved) {
        this.patch(id, { status: "saved" });
        return;
      }
      await this.store(id, draft.text, () => this.adapter.saveTranscript(id, draft.text));
    });
  }

  /** Ends the edit: stores the text and lets the vocabulary learn from it. */
  finish(id: string) {
    this.cancelTimer(id);
    return this.inTurn(id, async (draft) => {
      // A transcript cannot be saved empty, so clearing it takes the edit back.
      const text = draft.text.trim() || draft.original;
      if (text === draft.original && text === draft.saved) {
        this.settle(id, draft.text, text);
        return;
      }
      let learned = 0;
      const stored = await this.store(id, draft.text, async () => {
        if (text === draft.original) await this.adapter.saveTranscript(id, text);
        else learned = await this.adapter.correctTranscript(id, draft.original, text);
      });
      if (!stored) {
        this.report({ kind: "failed", error: this.drafts.get(id)?.error });
        return;
      }
      this.settle(id, draft.text, text);
      this.report({ kind: "saved", learned });
    });
  }

  /** False when something could not be stored. */
  async finishAll() {
    await Promise.all([...this.drafts.keys()].map((id) => this.finish(id)));
    return [...this.drafts.values()].every((draft) => draft.status !== "failed");
  }

  saveAll() {
    return Promise.all([...this.drafts.keys()].map((id) => this.save(id)));
  }

  /** The recording is gone or has a new transcript; the edit no longer applies. */
  discard(id: string) {
    this.cancelTimer(id);
    if (this.drafts.delete(id)) this.notify();
  }

  private async store(id: string, text: string, write: () => Promise<unknown>) {
    this.patch(id, { status: "saving" });
    try {
      await write();
    } catch (error) {
      this.patch(id, { status: "failed", error });
      return false;
    }
    const typedMeanwhile = this.drafts.get(id)?.text !== text;
    this.patch(id, { saved: text, status: typedMeanwhile ? "pending" : "saved" });
    return true;
  }

  private settle(id: string, before: string, text: string) {
    const typedMeanwhile = this.drafts.get(id)?.text !== before;
    this.patch(id, {
      original: text,
      saved: text,
      ...(typedMeanwhile ? {} : { text, status: "saved" as const }),
    });
  }

  private inTurn(id: string, work: (draft: TranscriptDraft) => Promise<void>) {
    const next = (this.queues.get(id) ?? Promise.resolve()).then(async () => {
      const draft = this.drafts.get(id);
      if (draft) await work(draft);
    });
    this.queues.set(id, next);
    return next;
  }

  private cancelTimer(id: string) {
    clearTimeout(this.timers.get(id));
    this.timers.delete(id);
  }

  private patch(id: string, change: Partial<TranscriptDraft>) {
    const draft = this.drafts.get(id);
    if (draft) this.set(id, { ...draft, ...change });
  }

  private set(id: string, draft: TranscriptDraft) {
    this.drafts.set(id, draft);
    this.notify();
  }

  private notify() {
    this.changeListeners.forEach((listener) => listener());
  }

  private report(outcome: DraftOutcome) {
    this.outcomeListeners.forEach((listener) => listener(outcome));
  }
}

const draftsByAdapter = new WeakMap<SaveAdapter, TranscriptDrafts>();

export function transcriptDrafts(adapter: SaveAdapter): TranscriptDrafts {
  let drafts = draftsByAdapter.get(adapter);
  if (!drafts) {
    drafts = new TranscriptDrafts(adapter);
    draftsByAdapter.set(adapter, drafts);
  }
  return drafts;
}

export function useTranscriptDraft(drafts: TranscriptDrafts, id: string | undefined) {
  return useSyncExternalStore(
    drafts.subscribe,
    useCallback(() => drafts.get(id), [drafts, id]),
  );
}
