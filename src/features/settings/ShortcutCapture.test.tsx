import { fireEvent, screen } from "@testing-library/react";
import { expect, test, vi } from "bun:test";

import { ShortcutCapture } from "./ShortcutCapture";
import { renderWithI18n } from "../../test/renderWithI18n";

function startCapture() {
  const onCapture = vi.fn();
  const onActiveChange = vi.fn();
  renderWithI18n(
    <ShortcutCapture value="Ctrl+Space" onCapture={onCapture} onActiveChange={onActiveChange} />,
  );
  fireEvent.click(screen.getByRole("button"));
  return { onCapture, onActiveChange };
}

test("the global shortcut is suspended only while a new one is being pressed", () => {
  const { onCapture, onActiveChange } = startCapture();
  expect(onActiveChange.mock.calls).toEqual([[true]]);
  fireEvent.keyDown(window, { key: "Control", ctrlKey: true });
  expect(onCapture).not.toHaveBeenCalled();
  fireEvent.keyDown(window, { key: "d", ctrlKey: true, shiftKey: true });
  expect(onCapture).toHaveBeenCalledWith("Ctrl+Shift+D");
  expect(onActiveChange.mock.calls).toEqual([[true], [false]]);
});

test("a key without a modifier is not a shortcut", () => {
  const { onCapture } = startCapture();
  fireEvent.keyDown(window, { key: "d" });
  expect(onCapture).not.toHaveBeenCalled();
});

test.each([
  ["Escape", () => fireEvent.keyDown(window, { key: "Escape" })],
  ["leaving the window", () => fireEvent.blur(window)],
])("%s keeps the old shortcut and gives it back", (_, leave) => {
  const { onCapture, onActiveChange } = startCapture();
  leave();
  expect(onCapture).not.toHaveBeenCalled();
  expect(onActiveChange.mock.calls.at(-1)).toEqual([false]);
});
