// Signs releases, so that Loquara installs only updates made by whoever holds the key.
//   node tools/release-key.mjs new           makes the key and writes its public half to the source
//   node tools/release-key.mjs sign v0.16.0  signs the SHA256SUMS of a release on GitHub
// The key stays in ~/LoquaraKlucze (or LOQUARA_KEY), locked with a password.
import { execFileSync } from "node:child_process";
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";

const repo = "NikodemNowak/loquara";
const keyFile = process.env.LOQUARA_KEY ?? path.join(os.homedir(), "LoquaraKlucze", "loquara-updates.pem");
const publicFile = process.env.LOQUARA_PUBLIC_KEY
    ?? fileURLToPath(new URL("../native/packaging/update-key.txt", import.meta.url));

function fail(reason) {
    console.error(reason);
    process.exit(1);
}

/** Asks without showing what is typed. */
function ask(question) {
    return new Promise((resolve) => {
        const input = readline.createInterface({ input: process.stdin, output: process.stdout, terminal: true });
        input.question(question, (answer) => {
            input.close();
            process.stdout.write("\n");
            resolve(answer);
        });
        input._writeToOutput = () => {};
    });
}

const rawPublic = (key) => createPublicKey(key).export({ format: "der", type: "spki" }).subarray(-32).toString("hex");

/** What is signed: the tag too, so that an old release cannot be passed off as a new one. */
const message = (tag, sums) => Buffer.concat([Buffer.from(`loquara release ${tag}\n`), sums]);

async function make() {
    if (fs.existsSync(keyFile)) fail(`There is a key already: ${keyFile}`);
    const password = await ask("New password (at least 10 characters): ");
    if (password.length < 10) fail("Too short. Nothing was made.");
    if (await ask("The same password again: ") !== password) fail("The passwords differ. Nothing was made.");
    const { privateKey } = generateKeyPairSync("ed25519");
    fs.mkdirSync(path.dirname(keyFile), { recursive: true });
    const pem = privateKey.export({ type: "pkcs8", format: "pem", cipher: "aes-256-cbc", passphrase: password });
    fs.writeFileSync(keyFile, pem, { flag: "wx", mode: 0o600 });
    fs.writeFileSync(publicFile, `${rawPublic(privateKey)}\n`);
    console.log(`Key: ${keyFile}\nKeep a copy of this file and the password somewhere safe.`);
}

/** The newest commit on main, which has to be the version to sign: an older build must not pass for a new one. */
function commitOf(tag) {
    const api = (...args) => execFileSync("gh", ["api", ...args], { encoding: "utf8" }).trim();
    const commit = api(`repos/${repo}/commits/main`, "-q", ".sha");
    if (!/^[0-9a-f]{40}$/.test(commit)) fail("Cannot tell the newest commit on main.");
    const manifest = api(`repos/${repo}/contents/native/Cargo.toml?ref=${commit}`, "-H", "Accept: application/vnd.github.raw");
    if (`v${/^version = "(.+)"$/m.exec(manifest)?.[1]}` !== tag) fail(`main is not at ${tag}.`);
    return commit;
}

/** Every file has to be the one in the list, and made by the release workflow from that commit. */
function check(folder, sums, commit) {
    const files = fs.readdirSync(folder).filter((name) => !name.startsWith("SHA256SUMS"));
    const listed = new Map();
    for (const line of sums.toString("utf8").split("\n").filter(Boolean)) {
        const [, hash, name] = /^([0-9a-f]{64}) [ *](Loquara-[A-Za-z0-9._-]+)$/.exec(line) ?? [];
        if (!name || listed.has(name)) fail("SHA256SUMS has a line that does not belong there.");
        listed.set(name, hash);
    }
    if (!files.length || files.length !== listed.size) fail("SHA256SUMS lists other files than the release has.");
    for (const name of files) {
        const file = path.join(folder, name);
        const hash = createHash("sha256").update(fs.readFileSync(file)).digest("hex");
        if (listed.get(name) !== hash) fail(`${name} is not the file in SHA256SUMS.`);
        const workflow = `${repo}/.github/workflows/release.yml`;
        const proof = execFileSync("gh", ["attestation", "verify", file, "-R", repo, "--signer-workflow", workflow,
            "--source-ref", "refs/heads/main", "--source-digest", commit, "--deny-self-hosted-runners",
            "--format", "json"], { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
        const made = JSON.parse(proof).flatMap((one) => one.verificationResult.statement.subject);
        if (!made.some((one) => one.name === name && one.digest.sha256 === hash)) fail(`${name} was made under another name.`);
        console.log(`ok  ${hash}  ${name}`);
    }
}

async function signRelease(tag) {
    if (!/^v\d+\.\d+\.\d+$/.test(tag ?? "")) fail("Which release? For example: sign v0.16.0");
    if (!fs.existsSync(keyFile)) fail(`No key in ${keyFile}`);
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), "loquara-sign-"));
    try {
        execFileSync("gh", ["release", "download", tag, "-R", repo, "-D", folder]);
        const sums = fs.readFileSync(path.join(folder, "SHA256SUMS"));
        console.log(`Loquara ${tag}`);
        check(folder, sums, commitOf(tag));
        const password = await ask("Password of the key: ");
        let key;
        try {
            key = createPrivateKey({ key: fs.readFileSync(keyFile), passphrase: password });
        } catch {
            fail("Wrong password.");
        }
        if (rawPublic(key) !== fs.readFileSync(publicFile, "utf8").trim()) fail("The app expects another key.");
        const signature = sign(null, message(tag, sums), key);
        if (!verify(null, message(tag, sums), createPublicKey(key), signature)) fail("The signature is wrong.");
        const file = path.join(folder, "SHA256SUMS.sig");
        fs.writeFileSync(file, `${signature.toString("hex")}\n`);
        execFileSync("gh", ["release", "upload", tag, file, "-R", repo, "--clobber"], { stdio: "inherit" });
        console.log("Signed.");
    } finally {
        fs.rmSync(folder, { recursive: true, force: true });
    }
}

const [command, tag] = process.argv.slice(2);
if (command === "new") await make();
else if (command === "sign") await signRelease(tag);
else fail("usage: release-key.mjs new | sign <tag>");
// A terminal can keep the process alive after a question.
process.exit(0);
