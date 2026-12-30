import type { AppSettings, InputDeviceInfo, MicrophonePreferences } from "./types";

export function microphonePreferences(
  settings: AppSettings,
  devices: InputDeviceInfo[],
): MicrophonePreferences {
  if (settings.microphones) return settings.microphones;
  const matches = devices.filter(
    (device) => device.available && device.name === settings.inputDevice,
  );
  return {
    selection: "manual",
    selectedId: settings.inputDevice !== null && matches.length === 1 ? matches[0].id : null,
    favorites: [],
    hiddenIds: [],
    allowSystemDefaultFallback: false,
    unresolvedLegacyName:
      settings.inputDevice !== null && matches.length !== 1 ? settings.inputDevice : null,
  };
}

export function microphoneChoices(
  preferences: MicrophonePreferences,
  devices: InputDeviceInfo[],
): InputDeviceInfo[] {
  const result = [...devices];
  const saved = [
    ...preferences.favorites,
    ...preferences.hiddenIds.map((id) => ({ id, name: id })),
  ];
  for (const device of saved)
    if (!result.some((item) => item.id === device.id))
      result.push({ ...device, isDefault: false, available: false });
  return result;
}

export function resolveMicrophone(
  preferences: MicrophonePreferences,
  devices: InputDeviceInfo[],
): InputDeviceInfo {
  const available = devices.filter(
    (device) => device.available && !preferences.hiddenIds.includes(device.id),
  );
  const fallbackDefault = () => available.find((device) => device.isDefault) ?? available[0];
  if (preferences.unresolvedLegacyName) {
    const matches = available.filter((device) => device.name === preferences.unresolvedLegacyName);
    const chosen = matches.length === 1 ? matches[0] : fallbackDefault();
    if (!chosen) throw new Error("[microphone_unavailable] none of the microphones can be used");
    return chosen;
  }
  let chosen: InputDeviceInfo | undefined;
  if (preferences.selection === "manual") {
    chosen =
      preferences.selectedId === null
        ? fallbackDefault()
        : (available.find((device) => device.id === preferences.selectedId) ?? fallbackDefault());
  } else {
    for (const favorite of preferences.favorites) {
      chosen = available.find((device) => device.id === favorite.id);
      if (chosen) break;
    }
    if (!chosen && preferences.allowSystemDefaultFallback) chosen = fallbackDefault();
  }
  if (!chosen) throw new Error("[microphone_unavailable] none of the microphones can be used");
  return chosen;
}
