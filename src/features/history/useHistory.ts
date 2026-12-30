import { useCallback, useEffect, useRef, useState } from "react";

import type { AppAdapter } from "../../lib/tauri";
import type { Recording, RecordingStatus } from "../../lib/types";
import { getViewCache, HISTORY_PAGE } from "../../lib/viewCache";

interface HistoryState {
  items: Recording[];
  phase: "loading" | "ready" | "failed";
  hasMore: boolean;
  loadingMore: boolean;
  error?: unknown;
}

/**
 * The part of the history that has been scrolled to, searched and filtered by
 * the backend over the whole database. A new `revision` reloads it in place.
 */
export function useHistory(
  adapter: AppAdapter,
  search: string,
  status: RecordingStatus | undefined,
  revision: number,
) {
  const [state, setState] = useState<HistoryState>(() => {
    const cached = getViewCache(adapter).history;
    return {
      items: cached ?? [],
      phase: cached ? "ready" : "loading",
      hasMore: cached?.length === HISTORY_PAGE,
      loadingMore: false,
    };
  });
  const [failedCount, setFailedCount] = useState(0);
  // Every reload makes the answers still on their way obsolete.
  const request = useRef(0);
  const shown = useRef<{ query: string; count: number }>({ query: "", count: 0 });

  const reload = useCallback(async () => {
    const current = ++request.current;
    const query = JSON.stringify([search, status]);
    const sameQuery = shown.current.query === query;
    const limit = Math.max(HISTORY_PAGE, sameQuery ? shown.current.count : 0);
    try {
      const items = await adapter.listHistory({ search, status, limit, offset: 0 });
      if (current !== request.current) return;
      shown.current = { query, count: items.length };
      if (!search && !status) getViewCache(adapter).history = items.slice(0, HISTORY_PAGE);
      setState({ items, phase: "ready", hasMore: items.length === limit, loadingMore: false });
    } catch (error) {
      if (current !== request.current) return;
      setState((previous) =>
        sameQuery && previous.phase === "ready"
          ? { ...previous, loadingMore: false }
          : { items: [], phase: "failed", hasMore: false, loadingMore: false, error },
      );
    }
  }, [adapter, search, status]);

  useEffect(() => {
    void reload();
    return () => {
      request.current += 1;
    };
  }, [reload, revision]);

  useEffect(() => {
    let active = true;
    adapter
      .countHistory({ status: "failed" })
      .then((count) => active && setFailedCount(count))
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [adapter, revision]);

  const { hasMore, loadingMore, items } = state;
  const loadMore = useCallback(async () => {
    if (!hasMore || loadingMore) return;
    const current = request.current;
    setState((previous) => ({ ...previous, loadingMore: true }));
    try {
      const older = await adapter.listHistory({
        search,
        status,
        limit: HISTORY_PAGE,
        offset: items.length,
      });
      if (current !== request.current) return;
      setState((previous) => {
        // A take that arrived in the meantime pushes known rows onto this page.
        const known = new Set(previous.items.map((item) => item.id));
        const merged = [...previous.items, ...older.filter((item) => !known.has(item.id))];
        shown.current.count = merged.length;
        return {
          ...previous,
          items: merged,
          hasMore: older.length === HISTORY_PAGE,
          loadingMore: false,
        };
      });
    } catch (error) {
      if (current === request.current)
        setState((previous) => ({ ...previous, loadingMore: false }));
      throw error;
    }
  }, [adapter, hasMore, items.length, loadingMore, search, status]);

  return { ...state, failedCount, reload, loadMore };
}
