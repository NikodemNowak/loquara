// Signs releases, so that Loquara installs only updates made by whoever holds the key.
//   node tools/release-key.mjs new           makes the key and writes its public half to the source
//   node tools/release-key.mjs sign v0.16.0  signs the SHA256SUMS of a release on GitHub
// The key stays in ~/LoquaraKlucze (or LOQUARA_KEY), locked with a password.
import { execFileSync } from "node:child_process";
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from "node:crypto";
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

async function signRelease(tag) {
    if (!/^v\d+\.\d+\.\d+$/.test(tag ?? "")) fail("Which release? For example: sign v0.16.0");
    if (!fs.existsSync(keyFile)) fail(`No key in ${keyFile}`);
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), "loquara-sign-"));
    try {
        execFileSync("gh", ["release", "download", tag, "-R", repo, "-p", "SHA256SUMS", "-D", folder]);
        const sums = fs.readFileSync(path.join(folder, "SHA256SUMS"));
        console.log(`Loquara ${tag}\n${sums}`);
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
