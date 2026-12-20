import { describe, expect, it } from "bun:test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const repository = resolve(import.meta.dir, "..");
const readJson = (rel: string) => JSON.parse(readFileSync(resolve(repository, rel), "utf8"));
const readText = (rel: string) => readFileSync(resolve(repository, rel), "utf8");

// Authoritative keys accepted under `bundle > windows > nsis` by the pinned
// `@tauri-apps/cli` 2.11.4 (`NsisConfig`, `additionalProperties: false`).
const ALLOWED_NSIS_KEYS = new Set([
  "template",
  "headerImage",
  "sidebarImage",
  "installerIcon",
  "uninstallerIcon",
  "uninstallerHeaderImage",
  "installMode",
  "languages",
  "customLanguageFiles",
  "displayLanguageSelector",
  "compression",
  "startMenuFolder",
  "installerHooks",
  "minimumWebview2Version",
]);

describe("packaging configuration", () => {
  it("starts the main window hidden until ready and installs for current user", () => {
    const config = readJson("src-tauri/tauri.conf.json");
    const main = config.app.windows.find((w: { label: string }) => w.label === "main");
    expect(main.visible).toBe(false);
    expect(config.bundle.windows.nsis.installMode).toBe("currentUser");
  });

  it("uses only NSIS keys known to the pinned Tauri CLI", () => {
    const config = readJson("src-tauri/tauri.conf.json");
    const nsis = config.bundle.windows.nsis;
    for (const key of Object.keys(nsis)) {
      expect(ALLOWED_NSIS_KEYS.has(key)).toBe(true);
    }
    expect(nsis).not.toHaveProperty("createDesktopShortcut");
    expect(nsis).not.toHaveProperty("createStartMenuShortcut");
  });

  it("bundles engine libraries only on Windows", () => {
    const base = readJson("src-tauri/tauri.conf.json");
    const windows = readJson("src-tauri/tauri.windows.conf.json");
    expect(base.bundle.resources).toBeUndefined();
    expect(windows.bundle.resources).toEqual({ "transcribe-libs": "." });
    expect(new Set(windows.bundle.targets)).toEqual(new Set(["nsis", "msi"]));
    expect(base.build.beforeBuildCommand).toBe("bun run build");
  });

  it("declares xdotool dependency on Linux", () => {
    const linux = readJson("src-tauri/tauri.linux.conf.json");
    expect(linux.bundle.resources).toBeUndefined();
    expect(new Set(linux.bundle.targets)).toEqual(new Set(["deb", "appimage"]));
    expect(linux.bundle.linux.deb.depends).toContain("xdotool");
  });

  it("carries microphone permission on macOS", () => {
    const macos = readJson("src-tauri/tauri.macos.conf.json");
    const info = readText("src-tauri/Info.plist");
    const entitlements = readText("src-tauri/entitlements.plist");
    expect(macos.build).toBeUndefined();
    expect(macos.bundle.macOS.files).toBeUndefined();
    expect(macos.bundle.macOS.entitlements).toBe("entitlements.plist");
    expect(info).toContain("NSMicrophoneUsageDescription");
    expect(entitlements).toContain("com.apple.security.device.audio-input");
    expect(entitlements).toContain("com.apple.security.automation.apple-events");
    expect(entitlements).toContain("com.apple.security.cs.disable-library-validation");
  });
});
