import { act, fireEvent, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "bun:test";

import { ToastRegion, type ToastKind } from "./Toast";
import { renderWithI18n } from "../test/renderWithI18n";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

function show(kind: ToastKind, detail?: string) {
  const onDismiss = vi.fn();
  renderWithI18n(
    <ToastRegion items={[{ id: 7, text: "Message", kind, detail }]} onDismiss={onDismiss} />,
  );
  return onDismiss;
}
const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

test("errors are announced at once and stay longer than confirmations", () => {
  const onDismiss = show("error", "raw backend text");
  expect(screen.getByRole("alert")).toHaveTextContent("raw backend text");
  wait(7_900);
  expect(onDismiss).not.toHaveBeenCalled();
  wait(200);
  expect(onDismiss).toHaveBeenCalledWith(7);
});

test("a confirmation leaves on its own", () => {
  const onDismiss = show("success");
  expect(screen.getByRole("status")).toBeInTheDocument();
  wait(3_600);
  expect(onDismiss).toHaveBeenCalledWith(7);
});

test("pointing at a message holds it", () => {
  const onDismiss = show("success");
  fireEvent.mouseEnter(screen.getByRole("status"));
  wait(60_000);
  expect(onDismiss).not.toHaveBeenCalled();
  fireEvent.mouseLeave(screen.getByRole("status"));
  wait(3_600);
  expect(onDismiss).toHaveBeenCalledTimes(1);
});
