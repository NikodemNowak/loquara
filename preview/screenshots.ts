/**
 * Photographs every preview scene: `bun run screenshots [label] [scene filter]`.
 *
 * Each label is a folder in screenshots/, and screenshots/index.html puts all
 * labels side by side, so `before` and `after` can be compared scene by scene.
 */
import { mkdir, readdir, rm } from "node:fs/promises";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Page } from "playwright-core";
import { createServer } from "vite";

import { scenes, type Scene } from "./scenes";
import { SIZES, sceneUrl } from "./sizes";

const WORKERS = 6;
const SETTLE_MS = 150;
const SETTLE_ATTEMPTS = 20;
const [label = "current", filter = ""] = process.argv.slice(2);
const root = resolve(import.meta.dir, "..");
const gallery = join(root, "screenshots");
const output = join(gallery, label);

interface Shot {
  scene: Scene;
  lang: "pl" | "en";
  theme: "dark" | "light";
  size: "default" | "minimum";
}

const shots = scenes
  .filter((scene) => scene.id.includes(filter))
  .flatMap((scene): Shot[] => [
    { scene, lang: "pl", theme: "dark", size: "default" },
    { scene, lang: "pl", theme: "light", size: "default" },
    { scene, lang: "en", theme: "dark", size: "default" },
    { scene, lang: "en", theme: "light", size: "default" },
    ...(scene.window === "main"
      ? [{ scene, lang: "pl", theme: "dark", size: "minimum" } as const]
      : []),
  ]);

/** The browser already on the machine; nothing is downloaded. */
async function launchBrowser(): Promise<Browser> {
  for (const channel of ["chrome", "msedge", "chromium"]) {
    try {
      return await chromium.launch({ channel });
    } catch {
      continue;
    }
  }
  throw new Error("Install Google Chrome or Microsoft Edge to take screenshots.");
}

/** Fonts, canvases and meters settle at their own pace, so wait for two equal pictures. */
async function settledScreenshot(page: Page) {
  let previous: Buffer | undefined;
  for (let attempt = 0; attempt < SETTLE_ATTEMPTS; attempt += 1) {
    await page.waitForTimeout(SETTLE_MS);
    const picture = await page.screenshot({ animations: "disabled", caret: "hide" });
    if (previous?.equals(picture)) return picture;
    previous = picture;
  }
  throw new Error("the picture never settled");
}

async function capture(browser: Browser, origin: string, shot: Shot) {
  const { scene, lang, theme, size } = shot;
  const viewport = { ...SIZES[scene.window][size] };
  if (scene.height && size === "default") viewport.height = scene.height;
  const context = await browser.newContext({
    viewport,
    deviceScaleFactor: scene.window === "overlay" ? 3 : 1,
    colorScheme: theme,
    reducedMotion: "reduce",
    locale: lang === "pl" ? "pl-PL" : "en-US",
    timezoneId: "Europe/Warsaw",
  });
  try {
    const page = await context.newPage();
    await page.goto(`${origin}${sceneUrl(scene.id, lang, theme)}&frozen`);
    await page.waitForSelector("html[data-scene]", { state: "attached" });
    if ((await page.getAttribute("html", "data-scene")) !== "ready") {
      throw new Error("the scene did not reach its state");
    }
    const suffix = size === "minimum" ? ".minimum" : "";
    await Bun.write(
      join(output, `${scene.id}.${lang}.${theme}${suffix}.png`),
      await settledScreenshot(page),
    );
  } finally {
    await context.close();
  }
}

async function writeComparison() {
  const entries = await readdir(gallery, { withFileTypes: true });
  const labels = entries.filter((entry) => entry.isDirectory()).map((entry) => entry.name);
  const files = new Set<string>();
  for (const name of labels) {
    for (const file of await readdir(join(gallery, name))) files.add(file);
  }
  const row = (cells: string[]) => `<tr>${cells.join("")}</tr>`;
  const rows = [...files]
    .sort()
    .map((file) =>
      row([
        `<th>${file.replace(".png", "")}</th>`,
        ...labels.map((name) => `<td><img loading="lazy" src="${name}/${file}" alt=""></td>`),
      ]),
    );
  const head = row(["<th></th>", ...labels.map((name) => `<th>${name}</th>`)]);
  await Bun.write(
    join(gallery, "index.html"),
    `<!doctype html><meta charset="utf-8"><title>Loquara screenshots</title>
<style>body{font:13px system-ui}th{text-align:left;vertical-align:top}img{max-width:46vw;border:1px solid #ccc}</style>
<table>${head}${rows.join("\n")}</table>`,
  );
}

if (!filter) await rm(output, { recursive: true, force: true });
await mkdir(output, { recursive: true });

const server = await createServer({
  root,
  server: { port: 0, strictPort: false },
  logLevel: "silent",
});
await server.listen();
const origin = server.resolvedUrls?.local[0]?.replace(/\/$/, "");
if (!origin) throw new Error("The preview server did not start.");
const browser = await launchBrowser();

const failures: string[] = [];
const queue = [...shots];
await Promise.all(
  Array.from({ length: WORKERS }, async () => {
    for (let shot = queue.shift(); shot; shot = queue.shift()) {
      try {
        await capture(browser, origin, shot);
      } catch (error) {
        failures.push(`${shot.scene.id} (${shot.lang}, ${shot.theme}): ${String(error)}`);
      }
    }
  }),
);

await browser.close();
await server.close();
await writeComparison();
console.log(`${shots.length - failures.length} of ${shots.length} screenshots in ${output}`);
if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
