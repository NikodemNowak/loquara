import { translate, type TranslationKey } from "../src/lib/i18n";

const CONTROLS =
  "button, summary, input, textarea, [role='tab'], [role='combobox'], [role='slider']";
const TIMEOUT_MS = 3000;

type Params = Record<string, string | number>;

function nameOf(element: Element) {
  const label = (element as HTMLInputElement).labels?.[0];
  return (
    element.getAttribute("aria-label") ??
    label?.textContent ??
    element.textContent ??
    ""
  ).trim();
}

async function waitFor<T>(what: string, find: () => T | undefined | null): Promise<T> {
  const deadline = performance.now() + TIMEOUT_MS;
  for (;;) {
    const found = find();
    if (found) return found;
    if (performance.now() > deadline) throw new Error(`Preview scene: ${what} did not appear.`);
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
}

function control(key: TranslationKey, params?: Params) {
  const name = translate(key, params);
  return waitFor(`control "${name}"`, () =>
    Array.from(document.querySelectorAll<HTMLElement>(CONTROLS)).find(
      (element) => nameOf(element) === name && !(element as HTMLButtonElement).disabled,
    ),
  );
}

/** Drives a scene to its state the way a person would: by the names of the controls. */
export const ui = {
  async click(key: TranslationKey, params?: Params) {
    (await control(key, params)).click();
  },
  async focus(key: TranslationKey, params?: Params) {
    (await control(key, params)).focus();
  },
  async openSelect(key: TranslationKey) {
    const trigger = await control(key);
    trigger.focus();
    trigger.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await waitFor("list of options", () => document.querySelector("[role='option']"));
  },
  async type(key: TranslationKey, text: string) {
    const field = await control(key);
    const prototype =
      field instanceof HTMLTextAreaElement
        ? HTMLTextAreaElement.prototype
        : HTMLInputElement.prototype;
    // React tracks the value through its own setter, so the native one is needed for it to notice.
    Object.getOwnPropertyDescriptor(prototype, "value")?.set?.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  },
  see(text: string) {
    return waitFor(`text "${text}"`, () => document.body.textContent?.includes(text));
  },
};
