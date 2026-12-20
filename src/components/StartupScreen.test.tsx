import { StrictMode } from "react";
import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "bun:test";
import { I18nProvider } from "../lib/i18n";
import { StartupScreen } from "./StartupScreen";

function scene(loading = false) {
  return (
    <StrictMode>
      <I18nProvider>
        <StartupScreen loading={loading}>
          <p>Ready content</p>
        </StartupScreen>
      </I18nProvider>
    </StrictMode>
  );
}

describe("StartupScreen", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal(
      "matchMedia",
      vi.fn(() => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() })),
    );
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("reveals the working app immediately when ready, including StrictMode", () => {
    const view = render(scene(false));
    expect(screen.getByText("Ready content")).toBeVisible();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    view.rerender(scene(false));
    expect(screen.getByText("Ready content")).toBeVisible();
  });

  it("shows startup status while initializing and reveals content once ready", () => {
    const view = render(scene(true));
    expect(screen.queryByText("Ready content")).not.toBeInTheDocument();
    expect(screen.getByRole("status")).toBeVisible();
    view.rerender(scene(false));
    expect(screen.getByText("Ready content")).toBeVisible();
  });

  it("offers retry after a slow startup", () => {
    render(scene(true));
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
    act(() => vi.advanceTimersByTime(12_000));
    expect(screen.getByRole("button")).toBeVisible();
  });

  it("removes its pending timer when unmounted", () => {
    const view = render(scene(true));
    view.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
