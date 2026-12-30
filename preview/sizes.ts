import tauri from "../src-tauri/tauri.conf.json";

const [main, overlay] = tauri.app.windows;

export const SIZES = {
  main: {
    default: { width: main.width, height: main.height },
    minimum: { width: main.minWidth ?? main.width, height: main.minHeight ?? main.height },
  },
  overlay: {
    default: { width: overlay.width, height: overlay.height },
    minimum: { width: overlay.width, height: overlay.height },
  },
};

export const sceneUrl = (scene: string, lang: string, theme: string) =>
  `/preview/?${new URLSearchParams({ scene, lang, theme })}`;
