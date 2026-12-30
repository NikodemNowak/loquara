import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, mock, test, vi } from "bun:test";

import { Waveform } from "../components/Waveform";
import { applyTheme, startTheme, useTheme } from "./theme";

const shown = () => document.documentElement.dataset.theme;
let systemLight = false;
let systemListeners = new Set<() => void>();

function switchSystem(light: boolean) {
  systemLight = light;
  act(() => systemListeners.forEach((listener) => listener()));
}

beforeEach(() => {
  localStorage.clear();
  systemLight = false;
  systemListeners = new Set();
  vi.stubGlobal("matchMedia", () => ({
    get matches() {
      return systemLight;
    },
    addEventListener: (_: string, listener: () => void) => systemListeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => systemListeners.delete(listener),
  }));
  applyTheme("dark");
  localStorage.clear();
});
afterEach(() => {
  applyTheme("dark");
  localStorage.clear();
  vi.unstubAllGlobals();
});

test("„jak w systemie” zmienia się razem z systemem", () => {
  startTheme();
  applyTheme("system");
  expect(shown()).toBe("dark");
  switchSystem(true);
  expect(shown()).toBe("light");
  switchSystem(false);
  expect(shown()).toBe("dark");
});

test("wybrany motyw nie zależy od systemu", () => {
  startTheme();
  applyTheme("light");
  expect(shown()).toBe("light");
  switchSystem(true);
  applyTheme("dark");
  switchSystem(true);
  expect(shown()).toBe("dark");
});

test("następne uruchomienie zaczyna od ostatniego motywu", () => {
  applyTheme("light");
  document.documentElement.dataset.theme = "dark";
  startTheme();
  expect(shown()).toBe("light");
});

test("widoki dowiadują się o zmianie motywu", () => {
  const seen: string[] = [];
  const Probe = () => {
    seen.push(useTheme());
    return null;
  };
  render(<Probe />);
  act(() => applyTheme("light"));
  expect(seen).toEqual(["dark", "light"]);
});

test("fala nagrania jest rysowana od nowa w kolorach motywu", () => {
  const colours: string[] = [];
  const context = {
    setTransform: mock(),
    clearRect: mock(),
    scale: mock(),
    beginPath: mock(),
    roundRect: mock(),
    fill: mock(),
    fillRect: mock(),
    set fillStyle(colour: string) {
      colours.push(colour);
    },
  };
  const getContext = vi
    .spyOn(HTMLCanvasElement.prototype, "getContext")
    .mockReturnValue(context as never);
  const width = vi.spyOn(HTMLCanvasElement.prototype, "clientWidth", "get").mockReturnValue(100);
  vi.stubGlobal("IntersectionObserver", undefined);
  const style = document.createElement("style");
  style.textContent = ':root { --faint: #aaaaaa } :root[data-theme="light"] { --faint: #333333 }';
  document.head.append(style);

  render(<Waveform peaks={[10, 200, 90]} />);
  expect(colours).toContain("#aaaaaa");
  expect(colours).not.toContain("#333333");
  act(() => applyTheme("light"));
  expect(colours).toContain("#333333");

  style.remove();
  width.mockRestore();
  getContext.mockRestore();
});
