import { expect, test, vi } from "bun:test";

import { clearModelCache, getViewCache, preloadViewData } from "./viewCache";
import { adapterStub } from "../test/fixtures";

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

test("data is loaded once and kept for the next visit", async () => {
  const listInputDevices = vi.fn(async () => []);
  const adapter = adapterStub({ listInputDevices });
  preloadViewData(adapter);
  preloadViewData(adapter);
  await settled();
  expect(listInputDevices).toHaveBeenCalledTimes(1);
  expect(getViewCache(adapter).devices).toEqual([]);
});

test("one failing request does not stop the others", async () => {
  const adapter = adapterStub({
    listVocabulary: async () => Promise.reject(new Error("database is locked")),
    listModels: async () => [],
  });
  preloadViewData(adapter);
  await settled();
  expect(getViewCache(adapter).vocabulary).toBeUndefined();
  expect(getViewCache(adapter).models).toEqual([]);
});

test("models can be forgotten without losing the rest", async () => {
  const adapter = adapterStub({ listModels: async () => [], listInputDevices: async () => [] });
  preloadViewData(adapter);
  await settled();
  clearModelCache(adapter);
  expect(getViewCache(adapter).models).toBeUndefined();
  expect(getViewCache(adapter).devices).toEqual([]);
});
