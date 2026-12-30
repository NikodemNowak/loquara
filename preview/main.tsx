import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { installClock } from "./clock";
import { Gallery } from "./Gallery";
import { sceneAdapter, scenes, type Scene } from "./scenes";
import { ErrorBoundary } from "../src/components/ErrorBoundary";
import { I18nProvider, setCurrentLang, type I18nLanguage } from "../src/lib/i18n";

const params = new URLSearchParams(window.location.search);
const page = document.documentElement;
const root = createRoot(document.getElementById("root") as HTMLElement);

/* Each window loads only its own stylesheets, exactly as the two real entry points do. */
async function windowContent(scene: Scene, lang: I18nLanguage) {
  const adapter = sceneAdapter(scene, lang);
  await import("../src/app/theme.css");
  if (scene.window === "overlay") {
    const { RecorderOverlay } = await import("../src/features/dictation/RecorderOverlay");
    page.classList.add("overlay-window");
    document.body.classList.add("overlay-window");
    page.style.background = params.get("theme") === "light" ? "#e9e9e9" : "#3b3b3b";
    return <RecorderOverlay adapter={adapter} />;
  }
  await import("../src/app/app.css");
  const { App } = await import("../src/app/App");
  return <App adapter={adapter} />;
}

async function showScene(scene: Scene) {
  const lang: I18nLanguage = params.get("lang") === "en" ? "en" : "pl";
  localStorage.setItem("mow-lang-pref", lang);
  setCurrentLang(lang);
  page.dataset.theme = params.get("theme") ?? "dark";
  installClock(params.has("frozen"));
  const content = await windowContent(scene, lang);
  root.render(
    <StrictMode>
      <I18nProvider>
        <ErrorBoundary>{content}</ErrorBoundary>
      </I18nProvider>
    </StrictMode>,
  );
  await scene.steps?.(lang);
  await document.fonts.ready;
}

const id = params.get("scene");
const scene = scenes.find((item) => item.id === id);
if (scene) {
  showScene(scene).then(
    () => (page.dataset.scene = "ready"),
    (error: unknown) => {
      console.error(error);
      page.dataset.scene = "failed";
    },
  );
} else {
  root.render(<Gallery />);
}
