import { StrictMode } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "bun:test";
import { I18nProvider } from "../lib/i18n";
import { StartupScreen } from "./StartupScreen";

function scene(loading = false, error?: unknown, onRetry?: () => void) {
  return (
    <StrictMode>
      <I18nProvider>
        <StartupScreen loading={loading} error={error} onRetry={onRetry}>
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

  it("explains a failed start instead of revealing an app without data", () => {
    const onRetry = vi.fn();
    render(scene(false, "[storage_failed] database is locked", onRetry));
    expect(screen.queryByText("Ready content")).not.toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("Nie udało się odczytać");
    fireEvent.click(screen.getByRole("button", { name: "Spróbuj ponownie" }));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("removes its pending timer when unmounted", () => {
    const view = render(scene(true));
    view.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
