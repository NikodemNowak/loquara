import { describe, expect, test } from "bun:test";

import { microphoneChoices, microphonePreferences, resolveMicrophone } from "./microphones";
import type { InputDeviceInfo, MicrophonePreferences } from "./types";
import { settings } from "../test/fixtures";

const device = (id: string, overrides: Partial<InputDeviceInfo> = {}): InputDeviceInfo => ({
  id,
  name: id,
  isDefault: false,
  available: true,
  ...overrides,
});
const laptop = device("laptop", { isDefault: true });
const studio = device("studio");
const camera = device("camera");
const devices = [laptop, studio, camera];

const preferences = (overrides: Partial<MicrophonePreferences> = {}): MicrophonePreferences => ({
  selection: "manual",
  selectedId: null,
  favorites: [],
  hiddenIds: [],
  allowSystemDefaultFallback: false,
  unresolvedLegacyName: null,
  ...overrides,
});
const favorites = (...ids: string[]) => ids.map((id) => ({ id, name: id }));

describe("choosing the microphone", () => {
  test("no choice means the system default", () => {
    expect(resolveMicrophone(preferences(), devices)).toBe(laptop);
  });

  test("a chosen microphone that is unplugged gives way to the default", () => {
    const chosen = preferences({ selectedId: "studio" });
    expect(resolveMicrophone(chosen, devices)).toBe(studio);
    expect(resolveMicrophone(chosen, [laptop, camera])).toBe(laptop);
  });

  test("the first connected favourite wins", () => {
    const chosen = preferences({
      selection: "favorites",
      favorites: favorites("headset", "camera", "studio"),
    });
    expect(resolveMicrophone(chosen, devices)).toBe(camera);
  });

  test("without a connected favourite the default is used only when allowed", () => {
    const chosen = preferences({ selection: "favorites", favorites: favorites("headset") });
    expect(() => resolveMicrophone(chosen, devices)).toThrow("[microphone_unavailable]");
    expect(resolveMicrophone({ ...chosen, allowSystemDefaultFallback: true }, devices)).toBe(
      laptop,
    );
  });

  test("a hidden microphone is never used", () => {
    expect(resolveMicrophone(preferences({ hiddenIds: ["laptop"] }), devices)).toBe(studio);
  });
});

test("saved microphones stay on the list while unplugged", () => {
  const choices = microphoneChoices(
    preferences({ favorites: favorites("headset"), hiddenIds: ["old"] }),
    [laptop],
  );
  expect(choices.map(({ id, available }) => [id, available])).toEqual([
    ["laptop", true],
    ["headset", false],
    ["old", false],
  ]);
});

test("a microphone saved by name in an older version is matched only when unambiguous", () => {
  const old = { ...settings, microphones: undefined, inputDevice: "studio" };
  expect(microphonePreferences(old, devices)).toMatchObject({
    selectedId: "studio",
    unresolvedLegacyName: null,
  });
  expect(microphonePreferences(old, [studio, device("other", { name: "studio" })])).toMatchObject({
    selectedId: null,
    unresolvedLegacyName: "studio",
  });
});
