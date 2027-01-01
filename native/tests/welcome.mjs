// Goes through the first start like somebody who has just installed Loquara, only with the keyboard:
// node tests/welcome.mjs <rehearsal build> <folder with speech-en.wav and speech-pl.wav>
// The model comes from a server of its own that fails in the usual ways, and once from the real one.
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";

const [program, sounds] = process.argv.slice(2).map((name) => path.resolve(name));
const system = { win32: "windows", darwin: "macos", linux: "linux" }[process.platform];
const MODELS =
  "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models";
const work = fs.mkdtempSync(path.join(os.tmpdir(), "loquara-welcome-"));

function assert(is, what) {
  if (!is) throw new Error(what);
}
async function until(what, test, seconds = 30) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(100)) {
    const found = await test();
    if (found) return found;
  }
  throw new Error(`waited ${seconds} s in vain: ${what}`);
}

// Hands and eyes

let hands;
if (system === "windows") {
  const shell = spawn("pwsh", ["-NoProfile", "-File", path.resolve("tests/hands.ps1")], { stdio: ["pipe", "pipe", "inherit"] });
  const lines = createInterface({ input: shell.stdout })[Symbol.asyncIterator]();
  hands = async (...words) => {
    shell.stdin.write(words.join(" ") + "\n");
    return (await lines.next()).value;
  };
  hands.end = () => shell.stdin.end();
} else if (system === "macos") {
  const tool = path.join(work, "hands");
  execFileSync("swiftc", ["-o", tool, "tests/macos.swift"]);
  hands = async (command, file) => {
    if (command === "picture") return execFileSync("screencapture", ["-x", file]);
    const answer = execFileSync(tool, [command]).toString().trim();
    return command === "overlay" ? String(answer !== "") : answer;
  };
} else {
  const run = (tool, ...words) => execFileSync(tool, words, { stdio: ["ignore", "pipe", "ignore"] }).toString();
  const keys = { return: "Return", "shift-tab": "shift+Tab", shortcut: "ctrl+space" };
  hands = async (command, file) => {
    if (command === "picture") return run("import", "-window", "root", file);
    if (keys[command]) return run("xdotool", "key", keys[command]);
    try {
      return String(run("xdotool", "search", "--onlyvisible", "--name", "^Loquara overlay$") !== "");
    } catch {
      return "false";
    }
  };
}
let pictures = 0;
let window;
async function picture(language, name) {
  await sleep(700);
  if (system === "macos") {
    // Without the menu bar and its clock. No two steps look alike.
    const file = path.join(work, "window.bmp");
    execFileSync("screencapture", ["-x", "-t", "bmp", "-R", "150,60,700,540", file]);
    const now = createHash("sha256").update(fs.readFileSync(file)).digest("hex");
    assert(now !== window, `nothing was painted for ${name}`);
    window = now;
  }
  const number = String(++pictures).padStart(2, "0");
  await hands("picture", path.resolve(`${system}-welcome-${language}-${number}-${name}.png`));
}

// The server

/** How it answers: "down", "whole", "damaged", or how many bytes come before the connection breaks. */
let mood = "whole";
const asked = [];
const files = new Map();
const server = http.createServer(async (request, response) => {
  const now = mood;
  const from = Number(/bytes=(\d+)-/.exec(request.headers.range ?? "")?.[1] ?? 0);
  asked.push({ file: request.url, from, mood: now });
  if (now === "down") return request.socket.destroy();
  if (!files.has(request.url)) {
    files.set(request.url, fetch(MODELS + request.url).then(async (answer) => {
      assert(answer.ok, `${request.url}: ${answer.status}`);
      return Buffer.from(await answer.arrayBuffer());
    }));
  }
  const whole = await files.get(request.url);
  const rest = Buffer.from(whole.subarray(from));
  if (now === "damaged") rest.fill(7, rest.length >> 1, (rest.length >> 1) + 999);
  const range = from ? { "content-range": `bytes ${from}-${whole.length - 1}/${whole.length}` } : {};
  response.writeHead(from ? 206 : 200, { "content-length": rest.length, ...range });
  if (typeof now !== "number") return response.end(rest);
  response.write(rest.subarray(0, now), () => setTimeout(() => request.socket.destroy(), 300));
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const mirror = `http://127.0.0.1:${server.address().port}`;

// Loquara

/** One person with an empty computer. */
class Person {
  constructor(name, language, { home = path.join(work, name), usesMirror = true } = {}) {
    Object.assign(this, { name, language, home });
    const base = system === "macos" ? path.join(home, "Library/Application Support") : home;
    this.data = path.join(base, "io.loquara.native");
    this.access = path.join(work, `${name}.access`);
    fs.mkdirSync(home, { recursive: true });
    // Only macOS asks for both. Windows has a switch for the microphone, and Linux has nothing.
    this.allow({ windows: "no-microphone typing", macos: "", linux: "microphone typing" }[system]);
    this.environment = {
      ...process.env,
      LOQUARA_SOUND: path.join(sounds, `speech-${language}.wav`),
      LOQUARA_ACCESS: this.access,
      ...(usesMirror ? { LOQUARA_MIRROR: mirror } : {}),
      ...{
        windows: { LOCALAPPDATA: home },
        macos: { HOME: home },
        linux: {
          XDG_DATA_HOME: home,
          XDG_CONFIG_HOME: home,
          LANG: language === "pl" ? "pl_PL.UTF-8" : "en_US.UTF-8",
          WINIT_X11_SCALE_FACTOR: "1",
        },
      }[system],
    };
    this.log = "";
  }
  start() {
    // macOS takes the language from here before it looks into its settings.
    const words = system === "macos" ? ["-AppleLanguages", `(${this.language})`] : [];
    this.log = "";
    this.app = spawn(program, words, { env: this.environment, stdio: ["ignore", "ignore", "pipe"] });
    this.app.stderr.on("data", (text) => {
      this.log += text;
      process.stdout.write(text);
    });
    this.isInFront = system !== "windows";
    this.gone = new Promise((gone) => this.app.on("exit", gone));
  }
  async kill() {
    this.app.kill("SIGKILL");
    await this.gone;
  }
  get settings() {
    return JSON.parse(fs.readFileSync(path.join(this.data, "settings.json"), "utf8"));
  }
  get notes() {
    const file = path.join(this.data, "notes.jsonl");
    return fs.existsSync(file) ? fs.readFileSync(file, "utf8").trim().split("\n").map((line) => JSON.parse(line)) : [];
  }
  /** Files of the models with this ending. */
  models(ending) {
    const folder = path.join(this.data, "models");
    if (!fs.existsSync(folder)) return [];
    const all = fs.readdirSync(folder, { recursive: true }).map((name) => path.join(folder, name));
    return all.filter((name) => name.endsWith(ending));
  }
  get shown() {
    const line = this.log.split("\n").slice(0, -1).filter((line) => line.startsWith("welcome: ")).at(-1) ?? "";
    const [, step, fetching, hearing, keys, trial, typing, percent] = line.trim().split(" ");
    return { step, fetching, hearing, keys, trial, typing, percent: Number(percent) };
  }
  async sees(wanted, seconds) {
    await until(`${JSON.stringify(wanted)}, but there is ${JSON.stringify(this.shown)}`, () => {
      const { shown } = this;
      return Object.entries(wanted).every(([name, value]) => shown[name] === value);
    }, seconds).catch((reason) => {
      throw new Error(`${reason.message}; now ${JSON.stringify(this.shown)}`);
    });
    if (!this.isInFront) {
      await sleep(500);
      const answer = await hands("front");
      assert(answer !== "False", "the window does not come to the front");
      this.isInFront = true;
    }
  }
  allow(words) {
    fs.writeFileSync(this.access, words);
  }
  autostarts() {
    if (system === "windows") {
      try {
        execFileSync("reg", ["query", "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run", "/v", "io.loquara.rehearsal"], { stdio: "ignore" });
        return true;
      } catch {
        return false;
      }
    }
    const file = { macos: "Library/LaunchAgents/io.loquara.native.plist", linux: "autostart/io.loquara.native.desktop" }[system];
    return fs.existsSync(path.join(this.home, file));
  }
}

function speak(language) {
  if (system !== "windows") return;
  const tag = language === "pl" ? "pl-PL" : "en-US";
  execFileSync("powershell", ["-NoProfile", "-Command", `Set-WinUserLanguageList ${tag} -Force; Set-Culture ${tag}`], { stdio: "inherit" });
}

async function wholeWay(language) {
  console.log(`- everything goes wrong once (${language})`);
  speak(language);
  asked.length = 0;
  mood = "down";
  const person = new Person(`whole-${language}`, language);
  if (person.autostarts() && system === "windows") {
    // The registry is shared with the run before.
    execFileSync("reg", ["delete", "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run", "/v", "io.loquara.rehearsal", "/f"], { stdio: "ignore" });
  }
  person.start();
  await person.sees({ step: "Hello" });
  await picture(language, "hello");
  await hands("return");
  await person.sees({ step: "Languages" });
  await picture(language, "languages");
  assert(asked.length === 0, "something was downloaded before anybody said yes");
  await hands("return");
  await person.sees({ step: "Microphone", fetching: "Offline" });
  assert(person.settings.languages.join() === language, `languages: ${person.settings.languages}`);
  if (system === "macos") await person.sees({ hearing: "Unasked" });
  if (system !== "linux") await picture(language, `microphone-${person.shown.hearing.toLowerCase()}-offline`);

  console.log("- the connection comes back and breaks half way");
  mood = 9_000_000;
  await until("a part of the model", () => person.models(".gz.part").some((file) => fs.statSync(file).size >= 9_000_000), 90);
  await person.sees({ fetching: "Offline" });
  mood = "down";

  if (system !== "linux") {
    console.log("- the microphone is refused, then allowed");
    person.allow("no-microphone");
    await person.sees({ hearing: "Refused" });
    await picture(language, "microphone-refused");
    // Somebody is in the system settings now.
    if (system === "macos") execFileSync("open", ["-a", "TextEdit"]);
    if (system === "macos") await sleep(3000);
    person.allow(system === "macos" ? "microphone" : "microphone typing");
  }
  await person.sees({ hearing: "Heard" });
  await picture(language, "microphone-heard");
  if (system === "macos") {
    execFileSync("killall", ["TextEdit"]);
    await hands("return");
    await person.sees({ step: "Typing", typing: "asks" });
    await picture(language, "typing");
    person.allow("microphone typing");
    await person.sees({ typing: "types" });
    await picture(language, "typing-given");
  }
  await hands("return");
  await person.sees({ step: "Shortcut", keys: "Untried" });
  await picture(language, "shortcut");
  await hands("shortcut");
  await person.sees({ keys: "Tried", trial: "Idle" });
  await picture(language, "shortcut-tried");

  console.log("- closed in the middle");
  await person.kill();
  const kept = fs.statSync(person.models(".gz.part")[0]).size;
  asked.length = 0;
  person.start();
  await person.sees({ step: "Shortcut", fetching: "Offline" });
  assert(asked[0].from === kept, `went on at ${asked[0].from} instead of ${kept}`);
  await hands("return");
  await person.sees({ step: "Start" });
  await picture(language, "start");
  assert(!person.autostarts(), "starts with the computer before anybody said yes");
  await hands("return");
  await person.sees({ step: "Trial" });
  assert(person.autostarts(), "does not start with the computer");
  await picture(language, "trial-waits");
  mood = "whole";
  // By itself, without a key.
  await person.sees({ fetching: "Ready" }, 90);
  assert(asked.filter(({ from }) => from > 0).every(({ from }) => from === kept), "began again");
  await picture(language, "trial-ready");

  console.log("- the trial");
  await hands("shortcut");
  await person.sees({ trial: "Listening" });
  await sleep(6500);
  assert((await hands("overlay")) === "true", "the dictation window is not there");
  await picture(language, "trial-listening");
  await hands("shortcut");
  await person.sees({ trial: "Written" });
  await picture(language, "trial-written");
  assert(person.notes.length === 1 && person.notes[0].text.split(" ").length > 4, "no text");
  console.log(`  ${person.notes[0].text}`);
  await hands("return");
  await until("the end", () => person.settings.welcome === null);
  await picture(language, "notes");

  console.log("- another start does not show it again");
  await person.kill();
  person.start();
  await sleep(4000);
  assert(!person.log.includes("welcome: "), "it came again");
  await person.kill();
  return person;
}

async function damaged(person) {
  console.log("- a model that was damaged on the disk is brought again");
  const model = person.models("model.tzf")[0];
  const hash = () => createHash("sha256").update(fs.readFileSync(model)).digest("hex");
  const right = hash();
  const file = fs.openSync(model, "r+");
  fs.writeSync(file, Buffer.alloc(65536, 7), 0, 65536, 0);
  fs.closeSync(file);
  asked.length = 0;
  person.start();
  await sleep(3000);
  await hands("shortcut");
  await until("a new download", () => asked.length > 0);
  await until("the right model", () => fs.existsSync(model) && hash() === right);
  await person.kill();
}

async function skipped() {
  console.log("- skipped at once, and the download arrives damaged");
  mood = "damaged";
  asked.length = 0;
  const person = new Person("skipped", "en");
  person.start();
  await person.sees({ step: "Hello" });
  await sleep(700);
  await hands("shift-tab");
  await hands("return");
  await until("the end", () => person.settings.welcome === null);
  assert(person.settings.languages.join() === "en", "no language");
  await until("the second attempt", () => asked.length >= 2);
  await until("a word about it", () => person.log.includes("not the expected file"));
  assert(person.models("model.tzf").length === 0, "a damaged model was kept");
  await person.kill();
}

async function taken() {
  console.log("- another app has the shortcut");
  mood = "down";
  let other;
  if (system === "windows") {
    assert((await hands("take")) === "True", "the shortcut is taken already");
  } else {
    other = new Person("other", "en");
    fs.mkdirSync(other.data, { recursive: true });
    fs.writeFileSync(path.join(other.data, "settings.json"), '{"languages":["en"]}');
    other.start();
    await sleep(3000);
  }
  const person = new Person("taken", "en");
  person.allow("microphone typing");
  person.start();
  for (const step of ["Hello", "Languages", "Microphone"]) {
    await person.sees({ step });
    await sleep(500);
    await hands("return");
  }
  await person.sees({ step: "Shortcut", keys: "Replaced" });
  await picture("en", "shortcut-replaced");
  assert(person.settings.shortcut === "Ctrl+Shift+Space", person.settings.shortcut);
  await person.kill();
  if (other) await other.kill();
  else await hands("give");
}

async function full() {
  console.log("- the disk is full");
  mood = "whole";
  const home = path.join(work, "small");
  fs.mkdirSync(home);
  const mount = (options) => execFileSync("sudo", ["mount", "-t", "tmpfs", "-o", `${options},uid=${process.getuid()}`, "tmpfs", home]);
  mount("size=20m");
  const person = new Person("full", "en", { home });
  person.allow("microphone typing");
  person.start();
  for (const step of ["Hello", "Languages"]) {
    await person.sees({ step });
    await sleep(500);
    await hands("return");
  }
  await person.sees({ fetching: "DiskFull" });
  await picture("en", "disk-full");
  mount("remount,size=300m");
  await until("the model", () => person.models("model.tzf.verified").length === 1, 90);
  await person.kill();
  execFileSync("sudo", ["umount", home]);
}

async function real() {
  console.log("- the real server, and killed while it downloads");
  const person = new Person("real", "en", { usesMirror: false });
  person.start();
  for (const step of ["Hello", "Languages"]) {
    await person.sees({ step });
    await sleep(500);
    await hands("return");
  }
  let kept = 0;
  for (const end = Date.now() + 60_000; kept < 1_000_000 && Date.now() < end; await sleep(5)) {
    const [part] = person.models("model.tzf.gz.part");
    if (part) kept = fs.statSync(part).size;
  }
  await person.kill();
  const [part] = person.models("model.tzf.gz.part");
  assert(part, "it was faster than the test");
  kept = fs.statSync(part).size;
  person.start();
  await until("some progress", () => person.shown.step);
  const { percent } = person.shown;
  console.log(`  killed after ${kept} bytes, went on at ${percent}%`);
  assert(percent >= Math.floor(kept / 500_000) - 1, "began again");
  await until("the model", () => person.models("model.tzf.verified").length === 1, 240);
  await until("all files", () => person.models(".verified").length === 4, 60);
  await person.kill();
}

try {
  if (system === "linux") spawn("openbox", { stdio: "ignore" }).unref();
  await sleep(1000);
  const person = await wholeWay("en");
  await damaged(person);
  await wholeWay("pl");
  speak("en");
  await skipped();
  // macOS lets several apps have the same one.
  if (system !== "macos") await taken();
  if (system === "linux") await full();
  await real();
  console.log("- done");
} catch (reason) {
  await hands("picture", path.resolve(`${system}-failed.png`));
  console.log(`FAILED: ${reason.stack}`);
  process.exit(1);
}
process.exit(0);
