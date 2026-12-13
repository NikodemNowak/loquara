export type Os = "windows" | "macos" | "linux";

export const RELEASE = "0.11.0";

const BASE = `https://github.com/NikodemNowak/loquara/releases/download/v${RELEASE}/`;

export const PRIMARY: Record<
  Os,
  { labelEn: string; labelPl: string; href: string; file: string; size: string }
> = {
  windows: {
    labelEn: "Download for Windows",
    labelPl: "Pobierz dla Windows",
    href: `${BASE}Loquara_${RELEASE}_x64-setup.exe`,
    file: `Loquara_${RELEASE}_x64-setup.exe`,
    size: "9.9 MB",
  },
  macos: {
    labelEn: "Download for macOS",
    labelPl: "Pobierz dla macOS",
    href: `${BASE}Loquara_${RELEASE}_aarch64.dmg`,
    file: `Loquara_${RELEASE}_aarch64.dmg`,
    size: "14.6 MB",
  },
  linux: {
    labelEn: "Download for Linux",
    labelPl: "Pobierz dla Linuksa",
    href: `${BASE}Loquara_${RELEASE}_amd64.deb`,
    file: `Loquara_${RELEASE}_amd64.deb`,
    size: "17.9 MB",
  },
};

export function detectedOs(): Os | null {
  if (typeof navigator === "undefined") {
    return null;
  }

  const agent = navigator.userAgent;

  if (/iPhone|iPad|iPod|Android/i.test(agent)) {
    return null;
  }
  if (/Windows/i.test(agent)) {
    return "windows";
  }
  if (/Macintosh|Mac OS X/i.test(agent)) {
    return "macos";
  }
  if (/Linux|X11/i.test(agent)) {
    return "linux";
  }
  return null;
}
