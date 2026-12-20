import "@testing-library/jest-dom";
import { afterEach } from "bun:test";
import { cleanup } from "@testing-library/react";
import { setCurrentLang } from "../lib/i18n/lang";

afterEach(() => {
  cleanup();
  setCurrentLang("pl");
});

/* happy-dom implements neither pointer capture nor scrollIntoView cleanly for
 * Radix Select's open sequence. Stub them once so dropdown tests run cleanly. */
if (typeof Element !== "undefined") {
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => undefined;
  Element.prototype.releasePointerCapture ??= () => undefined;
  Element.prototype.scrollIntoView ??= () => undefined;
}
