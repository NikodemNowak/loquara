import { render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi, type Mock } from "bun:test";

import { scenes, sceneAdapter } from "./scenes";
import { App } from "../src/app/App";
import { ErrorBoundary } from "../src/components/ErrorBoundary";
import { RecorderOverlay } from "../src/features/dictation/RecorderOverlay";
import { I18nProvider, setCurrentLang } from "../src/lib/i18n";

const reactGlobals = globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean };
let consoleError: Mock<typeof console.error>;

beforeEach(() => {
  consoleError = vi.spyOn(console, "error").mockImplementation(() => undefined);
});

afterEach(() => {
  consoleError.mockRestore();
  reactGlobals.IS_REACT_ACT_ENVIRONMENT = true;
  localStorage.clear();
});

describe.each(["pl", "en"] as const)("preview scenes in %s", (lang) => {
  test.each(scenes.map((scene) => [scene.id, scene] as const))("%s", async (id, scene) => {
    localStorage.setItem("mow-lang-pref", lang);
    setCurrentLang(lang);
    const adapter = sceneAdapter(scene, lang);
    const { container } = render(
      <I18nProvider>
        <ErrorBoundary>
          {scene.window === "main" ? (
            <App adapter={adapter} />
          ) : (
            <RecorderOverlay adapter={adapter} />
          )}
        </ErrorBoundary>
      </I18nProvider>,
    );
    // The steps wait for real renders, which React holds back while it thinks a test drives it.
    reactGlobals.IS_REACT_ACT_ENVIRONMENT = false;
    await scene.steps?.(lang);
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(container).not.toBeEmptyDOMElement();
    expect(container.querySelector(".error-boundary") !== null).toBe(id === "crash");
  });
});
