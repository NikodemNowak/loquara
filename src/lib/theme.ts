import { useSyncExternalStore } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { isTauriWindow } from "./tauri";
import type { ThemeChoice } from "./types";

export type Theme = "light" | "dark";

/** The settings arrive after the first paint; the last choice keeps it from flashing. */
const STORAGE_KEY = "loquara-theme";
const SYSTEM_LIGHT = "(prefers-color-scheme: light)";

const listeners = new Set<() => void>();
let choice: ThemeChoice = "dark";
let systemPreference: MediaQueryList | undefined;

const currentTheme = (): Theme =>
  document.documentElement.dataset.theme === "light" ? "light" : "dark";

function render() {
  const next = choice === "system" ? (systemPreference?.matches ? "light" : "dark") : choice;
  if (document.documentElement.dataset.theme === next) return;
  document.documentElement.dataset.theme = next;
  listeners.forEach((listener) => listener());
}

/** Shows the theme used last time and follows the system from now on. */
export function startTheme() {
  const stored = localStorage.getItem(STORAGE_KEY);
  if (stored === "system" || stored === "light" || stored === "dark") choice = stored;
  systemPreference?.removeEventListener("change", render);
  systemPreference = window.matchMedia(SYSTEM_LIGHT);
  systemPreference.addEventListener("change", render);
  render();
}

export function applyTheme(next: ThemeChoice) {
  choice = next;
  localStorage.setItem(STORAGE_KEY, next);
  render();
  // The webview takes its own idea of the system theme from the window, so a
  // fixed one would hide later changes of the system from "system".
  if (isTauriWindow()) void getCurrentWindow().setTheme(next === "system" ? null : next);
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The theme on screen, for drawings that cannot take colours from CSS. */
export const useTheme = () => useSyncExternalStore(subscribe, currentTheme);
