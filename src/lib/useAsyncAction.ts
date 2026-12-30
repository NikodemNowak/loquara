import { useCallback, useEffect, useRef, useState } from "react";

import type { ShowToast } from "../components/Toast";
import { errorDetail, normalizeError } from "./errors";
import { translate, type TranslationKey } from "./i18n/lang";

export function useAsyncAction(onToast: ShowToast) {
  const [pendingKey, setPendingKey] = useState("");
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const run = useCallback(
    async <T>(
      key: string,
      action: () => Promise<T>,
      failureLabel: TranslationKey = "common.error.action",
    ): Promise<T | undefined> => {
      setPendingKey(key);
      try {
        return await action();
      } catch (error) {
        if (mounted.current) {
          onToast(
            translate(failureLabel, { error: normalizeError(error) }),
            "error",
            errorDetail(error),
          );
        }
        return undefined;
      } finally {
        if (mounted.current) {
          setPendingKey("");
        }
      }
    },
    [onToast],
  );

  return {
    pendingKey,
    busy: Boolean(pendingKey),
    run,
  };
}
