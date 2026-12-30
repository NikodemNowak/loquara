import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";

import { Copy, FolderOpen, RotateCcw, Search, Trash2 } from "../../components/Icons";
import { EmptyState } from "../../components/EmptyState";
import { AudioPlayer } from "../../components/AudioPlayer";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Waveform } from "../../components/Waveform";
import { Select } from "../../components/Select";
import type { AppAdapter } from "../../lib/tauri";
import type { Recording, RecordingStatus } from "../../lib/types";
import { ErrorNote, type ToastKind } from "../../components/Toast";
import { useAsyncAction } from "../../lib/useAsyncAction";
import { dateLocale, useI18n } from "../../lib/i18n";
import { errorDetail, normalizeError } from "../../lib/errors";
import { dayLabel, groupByDay } from "./days";
import { transcriptDrafts, useTranscriptDraft } from "./transcriptDrafts";
import { useHistory } from "./useHistory";

const SEARCH_DELAY_MS = 120;

const formatDuration = (ms: number) =>
  `${String(Math.floor(ms / 60_000)).padStart(2, "0")}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}`;

export function HistoryPage({
  adapter,
  revision,
  initialSelectedId,
  onChanged,
  onToast,
}: {
  adapter: AppAdapter;
  /** Grows whenever recordings change, which reloads the list. */
  revision: number;
  initialSelectedId?: string;
  onChanged: () => Promise<void>;
  onToast: (message: string, kind: ToastKind) => void;
}) {
  const { t, lang } = useI18n();
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<RecordingStatus | "all">("all");
  const [query, setQuery] = useState("");
  const { items, phase, error, hasMore, loadingMore, failedCount, reload, loadMore } = useHistory(
    adapter,
    query,
    filter === "all" ? undefined : filter,
    revision,
  );
  const [selectedId, setSelectedId] = useState(initialSelectedId);
  const [pendingClear, setPendingClear] = useState(false);
  const [pendingDelete, setPendingDelete] = useState<string>();
  const [inspectorReady, setInspectorReady] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);
  const selectedRowRef = useRef<HTMLButtonElement>(null);
  const olderRef = useRef<HTMLButtonElement>(null);
  const { busy, pendingKey, run } = useAsyncAction(onToast);

  const labels: Record<RecordingStatus, string> = {
    completed: t("history.status.completed"),
    failed: t("history.status.failed"),
    recording: t("history.status.recording"),
    processing: t("history.status.processing"),
    cancelled: t("history.status.cancelled"),
  };
  /** A completed take counts as transcribed only when it has text; an empty
   *  result reads as a missing transcript that can be run again. */
  const missingTranscript = (item: Recording) => item.status === "completed" && !item.text?.trim();
  const awaitsTranscript = (item: Recording) =>
    item.status === "failed" || item.status === "cancelled" || missingTranscript(item);
  const inProgress = (item: Recording) =>
    item.status === "recording" || item.status === "processing";
  const rowLabel = (item: Recording) => {
    const text = drafts.get(item.id)?.text ?? item.text;
    if (text?.trim()) return text;
    if (item.error) return normalizeError(item.error);
    return item.status === "completed" ? t("history.transcript.missing") : labels[item.status];
  };
  const locale = dateLocale(lang);
  const timeFormatter = useMemo(
    () => new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }),
    [locale],
  );
  const formatTime = (timestamp: number) => timeFormatter.format(timestamp);

  const days = useMemo(() => groupByDay(items), [items]);
  const selected = items.find((item) => item.id === selectedId) ?? items[0];

  const drafts = transcriptDrafts(adapter);
  const draft = useTranscriptDraft(drafts, selected?.id);
  const text = draft?.text ?? selected?.text ?? "";

  useEffect(() => {
    const timer = window.setTimeout(() => setQuery(search.trim()), SEARCH_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [search]);

  useEffect(() => {
    if (listRef.current) listRef.current.scrollTop = 0;
  }, [query, filter]);

  useEffect(() => {
    if (!selectedId && items[0]) setSelectedId(items[0].id);
  }, [items, selectedId]);

  useEffect(() => {
    const id = selected?.id;
    return () => {
      if (id) void drafts.finish(id);
    };
  }, [drafts, selected?.id]);

  useEffect(() => {
    setInspectorReady(false);
    const frame = window.requestAnimationFrame(() => setInspectorReady(true));
    return () => window.cancelAnimationFrame(frame);
  }, [selected?.id]);

  useEffect(() => {
    selectedRowRef.current?.scrollIntoView({ block: "nearest" });
  }, [selectedId]);

  const showOlder = useCallback(
    () => void run("older", loadMore, "useAppModel.loadHistoryError"),
    [loadMore, run],
  );
  useEffect(() => {
    if (!olderRef.current || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry?.isIntersecting) showOlder();
      },
      { root: listRef.current, rootMargin: "400px" },
    );
    observer.observe(olderRef.current);
    return () => observer.disconnect();
  }, [showOlder]);

  const action = (key: string, fn: () => Promise<unknown>) =>
    run(key, async () => {
      if (selected) await drafts.finish(selected.id);
      await fn();
      await onChanged();
    });
  const copy = () =>
    run(
      "copy",
      async () => {
        if (!navigator.clipboard?.writeText) throw new Error(t("history.error.clipboard"));
        await navigator.clipboard.writeText(text);
      },
      "history.error.copy",
    );

  return (
    <section className="page history-page">
      <header className="page-header">
        <div>
          <h1>{t("history.title")}</h1>
          <p>{t("history.subtitle")}</p>
        </div>
      </header>

      <div className="history-toolbar">
        <label className="search-field">
          <Search size={16} />
          <span className="sr-only">{t("history.search.label")}</span>
          <input
            type="search"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder={t("history.search.label")}
          />
        </label>
        <Select
          label={t("history.filter.label")}
          value={filter}
          onChange={(next) => setFilter(next as RecordingStatus | "all")}
          options={[
            { value: "all", label: t("history.filter.all") },
            { value: "completed", label: t("history.filter.completed") },
            { value: "failed", label: t("history.filter.failed") },
            { value: "recording", label: t("history.filter.recording") },
            { value: "processing", label: labels.processing },
            { value: "cancelled", label: labels.cancelled },
          ]}
        />
        <button
          className="toolbar-button"
          onClick={() => void action("folder", () => adapter.openRecordingsFolder())}
          title={t("history.action.openFolder")}
        >
          <FolderOpen size={15} />
          {t("history.action.openFolder")}
        </button>
        {failedCount > 0 && (
          <button
            className="toolbar-button toolbar-button--danger"
            onClick={() => setPendingClear(true)}
            title={t("history.action.clearFailed")}
          >
            <Trash2 size={14} />
            {t("history.action.clearFailed")}
          </button>
        )}
      </div>

      <div className="history-workspace">
        <div
          ref={listRef}
          className="history-list"
          aria-busy={phase === "loading"}
          aria-label={t("history.list.label")}
          onKeyDown={(event) => {
            if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
            if (!items.length) return;
            event.preventDefault();
            const currentIndex = items.findIndex((item) => item.id === selected?.id);
            const nextIndex =
              event.key === "ArrowDown"
                ? Math.min(items.length - 1, currentIndex + 1)
                : Math.max(0, currentIndex - 1);
            const next = items[nextIndex];
            if (next && next.id !== selected?.id) {
              setInspectorReady(false);
              setSelectedId(next.id);
            }
          }}
        >
          {days.map((day) => (
            <Fragment key={day[0].id}>
              <h2 className="history-day">{dayLabel(day[0].createdAt, Date.now(), lang)}</h2>
              {day.map((item) => (
                <button
                  key={item.id}
                  ref={item.id === selected?.id ? selectedRowRef : undefined}
                  className={`history-row ${selected?.id === item.id ? "history-row--selected" : ""}`}
                  onClick={() => {
                    setInspectorReady(false);
                    setSelectedId(item.id);
                  }}
                  aria-current={selected?.id === item.id ? "true" : undefined}
                  aria-label={rowLabel(item)}
                >
                  <span className="history-row__copy">
                    <span
                      className={`history-row__text ${item.text?.trim() ? "" : "history-row__text--empty"}`}
                    >
                      {rowLabel(item)}
                    </span>
                    <span className="history-row__meta">
                      {item.status !== "completed" && (
                        <span
                          className={`record-status record-status--${item.status}`}
                          title={labels[item.status]}
                        />
                      )}
                      <time dateTime={new Date(item.createdAt).toISOString()}>
                        {formatTime(item.createdAt)}
                      </time>
                      <span>{formatDuration(item.durationMs)}</span>
                      {item.sourceApp && <span>{item.sourceApp}</span>}
                    </span>
                  </span>
                  <Waveform peaks={item.peaks} />
                </button>
              ))}
            </Fragment>
          ))}
          {hasMore && (
            <button
              ref={olderRef}
              className="text-button history-older"
              disabled={loadingMore}
              onClick={showOlder}
            >
              {t(loadingMore ? "history.loadingMore" : "history.loadMore")}
            </button>
          )}
          {phase === "loading" && (
            <div className="panel-loading" role="status">
              {t("history.loading")}
            </div>
          )}
          {phase === "failed" && (
            <EmptyState
              title={t("history.loadError.title")}
              description={normalizeError(error)}
              action={
                <button className="primary-button" onClick={() => void reload()}>
                  {t("common.retryAction")}
                </button>
              }
            />
          )}
          {phase === "ready" && !items.length && (
            <EmptyState
              icon={<Search size={18} />}
              title={t("history.empty.title")}
              description={t("history.empty.description")}
            />
          )}
        </div>

        <aside className="record-inspector" aria-label={t("history.inspector.label")}>
          {selected ? (
            <>
              {selected.status === "completed" ? (
                <div className="inspector-transcript">
                  <div className="inspector-transcript__head">
                    <span>{t("history.transcript.title")}</span>
                    <span className="inspector-transcript__status" role="status">
                      {draft?.status === "saving" && t("history.transcript.saving")}
                      {draft?.status === "saved" && t("history.transcript.saved")}
                    </span>
                  </div>
                  <textarea
                    className="transcript-edit"
                    value={text}
                    aria-label={t("history.transcript.title")}
                    onChange={(event) =>
                      drafts.edit(selected.id, selected.text ?? "", event.target.value)
                    }
                    onBlur={() => {
                      // Leaving the app in the middle of a word is not the end of the edit.
                      if (document.hasFocus()) void drafts.finish(selected.id);
                      else void drafts.save(selected.id);
                    }}
                  />
                  {draft && !text.trim() && draft.saved.trim() && (
                    <p className="inspector-hint">{t("history.transcript.blank")}</p>
                  )}
                  {draft?.status === "failed" && (
                    <div className="inspector-save-error">
                      <ErrorNote
                        live
                        message={t("history.transcript.saveFailed", {
                          error: normalizeError(draft.error),
                        })}
                        detail={errorDetail(draft.error)}
                      />
                      <button
                        className="text-button"
                        onClick={() => void drafts.finish(selected.id)}
                      >
                        {t("common.retry")}
                      </button>
                    </div>
                  )}
                  {missingTranscript(selected) && (
                    <p className="inspector-hint">{t("history.transcript.emptyHint")}</p>
                  )}
                </div>
              ) : (
                <p className="inspector-facts">
                  <span>{labels[selected.status]}</span>
                </p>
              )}

              {selected.error && (
                <ErrorNote
                  message={normalizeError(selected.error)}
                  detail={errorDetail(selected.error)}
                />
              )}

              {selected.audioPath && inspectorReady && (
                <AudioPlayer
                  adapter={adapter}
                  recording={selected}
                  onReveal={() => void action("reveal", () => adapter.revealRecording(selected.id))}
                />
              )}

              <dl className="inspector-facts">
                <div>
                  <dt>{t("history.inspector.duration")}</dt>
                  <dd>{formatDuration(selected.durationMs)}</dd>
                </div>
                <div>
                  <dt>{t("history.inspector.model")}</dt>
                  <dd>{selected.model ?? "—"}</dd>
                </div>
                <div>
                  <dt>{t("history.inspector.audioSaved")}</dt>
                  <dd>
                    {selected.audioPath
                      ? t("history.inspector.audioYesLocal")
                      : t("history.inspector.audioNo")}
                  </dd>
                </div>
              </dl>

              <div className="inspector-actions">
                <button
                  className="text-button"
                  disabled={!text.trim() || busy}
                  onClick={() => void copy()}
                >
                  <Copy size={14} />
                  {pendingKey === "copy" ? t("history.action.copying") : t("history.action.copy")}
                </button>
                <button
                  className="text-button"
                  disabled={!text.trim() || busy}
                  onClick={() => void action("paste", () => adapter.pasteTranscript(selected.id))}
                >
                  {pendingKey === "paste" ? t("common.pasting") : t("history.action.paste")}
                </button>
                {text.trim() && (
                  <button
                    className="text-button"
                    disabled={busy}
                    onClick={() =>
                      void action("export", async () => {
                        const path = await adapter.exportTranscript(selected.id);
                        onToast(t("history.action.exported", { path }), "success");
                      })
                    }
                  >
                    {pendingKey === "export"
                      ? t("history.action.exporting")
                      : t("history.action.export")}
                  </button>
                )}
                {selected.audioPath && (
                  <button
                    className="text-button"
                    disabled={busy}
                    onClick={() =>
                      void action("copyPath", async () => {
                        if (!navigator.clipboard?.writeText)
                          throw new Error(t("history.error.clipboard"));
                        await navigator.clipboard.writeText(selected.audioPath ?? "");
                        onToast(t("history.action.copyPathDone"), "success");
                      })
                    }
                  >
                    {t("history.action.copyPath")}
                  </button>
                )}
                {selected.audioPath && !inProgress(selected) && (
                  <button
                    className="text-button"
                    disabled={busy}
                    onClick={() =>
                      void action("retry", async () => {
                        await adapter.retryTranscription(selected.id);
                        drafts.discard(selected.id);
                      })
                    }
                  >
                    <RotateCcw size={14} />
                    {pendingKey === "retry"
                      ? t("history.action.retrying")
                      : awaitsTranscript(selected)
                        ? t("common.retry")
                        : t("history.action.reprocess")}
                  </button>
                )}
                {!selected.audioPath && awaitsTranscript(selected) && (
                  <span className="retry-unavailable">{t("history.action.retryUnavailable")}</span>
                )}
                <button
                  className="danger-button"
                  disabled={inProgress(selected) || busy}
                  onClick={() => setPendingDelete(selected.id)}
                >
                  <Trash2 size={15} />
                  {pendingKey === "delete" ? t("common.deleting") : t("history.action.delete")}
                </button>
              </div>
            </>
          ) : (
            <EmptyState
              title={t("history.inspector.emptyTitle")}
              description={t("history.inspector.emptyDescription")}
            />
          )}
        </aside>
      </div>

      <ConfirmDialog
        open={pendingDelete !== undefined}
        title={t("history.action.deleteConfirm")}
        message={t("history.action.deleteMessage")}
        confirmLabel={t("history.action.delete")}
        cancelLabel={t("common.cancel")}
        danger
        busy={pendingKey === "delete"}
        onCancel={() => setPendingDelete(undefined)}
        onConfirm={() => {
          const id = pendingDelete;
          setPendingDelete(undefined);
          if (id)
            void action("delete", async () => {
              await adapter.deleteHistory(id);
              drafts.discard(id);
            });
        }}
      />
      <ConfirmDialog
        open={pendingClear}
        title={t("history.action.clearFailedConfirm")}
        message={t("history.action.clearFailedMessage", { count: failedCount })}
        confirmLabel={t("history.action.clearFailed")}
        cancelLabel={t("common.cancel")}
        danger
        busy={pendingKey === "clearFailed"}
        onCancel={() => setPendingClear(false)}
        onConfirm={() => {
          setPendingClear(false);
          void action("clearFailed", async () => {
            const deleted = await adapter.clearFailedRecordings();
            if (deleted > 0)
              onToast(t("history.action.clearFailedDone", { count: deleted }), "success");
          });
        }}
      />
    </section>
  );
}
