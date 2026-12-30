import { expect, test, vi } from "bun:test";

import { closeGuard } from "./useTranscriptSaving";

test("okno zamyka się po zapisaniu poprawek", async () => {
  const finishAll = vi.fn(async () => true);
  expect(await closeGuard({ finishAll })()).toBe(true);
  expect(finishAll).toHaveBeenCalledOnce();
});

test("nieudany zapis zatrzymuje okno tylko za pierwszym razem", async () => {
  const mayClose = closeGuard({ finishAll: async () => false });
  expect(await mayClose()).toBe(false);
  expect(await mayClose()).toBe(true);
});
