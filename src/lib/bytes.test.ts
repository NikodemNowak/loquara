import { expect, test } from "bun:test";

import { formatBytes } from "./bytes";

test.each([
  [999, "999 B"],
  [1_000, "1.0 KB"],
  [9_940_000, "9.9 MB"],
  [528_400_000, "528 MB"],
  [2_410_000_000, "2.4 GB"],
])("%d bytes read as %s", (bytes, text) => {
  expect(formatBytes(bytes)).toBe(text);
});

test("an unknown size shows the fallback", () => {
  expect(formatBytes(null, "?")).toBe("?");
  expect(formatBytes(0)).toBe("");
});
