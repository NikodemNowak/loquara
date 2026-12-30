import { act, fireEvent, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "bun:test";

import { AudioPlayer } from "./AudioPlayer";
import { adapterStub, recordings } from "../test/fixtures";
import { renderWithI18n } from "../test/renderWithI18n";

const recording = recordings.find((item) => item.id === "complete-1")!;
const context = { setTransform: vi.fn(), clearRect: vi.fn(), fillRect: vi.fn(), fillStyle: "" };
const originalObserver = globalThis.ResizeObserver;
let resize: (width: number) => void;

beforeEach(() => {
  context.fillRect.mockClear();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as never);
  vi.spyOn(HTMLCanvasElement.prototype, "clientWidth", "get").mockReturnValue(200);
  globalThis.ResizeObserver = class {
    constructor(callback: ResizeObserverCallback) {
      resize = (width) => callback([{ contentRect: { width } } as ResizeObserverEntry], this);
    }
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

afterEach(() => {
  vi.restoreAllMocks();
  globalThis.ResizeObserver = originalObserver;
});

const renderPlayer = (overrides = {}) =>
  renderWithI18n(
    <AudioPlayer adapter={adapterStub()} recording={{ ...recording, ...overrides }} />,
  );

test("the waveform is drawn again when its canvas is resized", () => {
  renderPlayer();
  context.fillRect.mockClear();
  act(() => resize(160));
  expect(context.fillRect).toHaveBeenCalled();
});

test("arrow keys move through the recording without leaving it", () => {
  renderPlayer();
  const track = screen.getByRole("slider");
  fireEvent.keyDown(track, { key: "ArrowRight" });
  expect(track).toHaveAttribute("aria-valuetext", "00:05");
  fireEvent.keyDown(track, { key: "End" });
  fireEvent.keyDown(track, { key: "ArrowRight" });
  expect(track).toHaveAttribute("aria-valuetext", "00:24");
  fireEvent.keyDown(track, { key: "Home" });
  fireEvent.keyDown(track, { key: "ArrowLeft" });
  expect(track).toHaveAttribute("aria-valuetext", "00:00");
});

test("a recording without audio has no player", () => {
  renderPlayer({ audioPath: null });
  expect(screen.queryByRole("slider")).not.toBeInTheDocument();
});
