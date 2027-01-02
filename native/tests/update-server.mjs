// Serves one fake GitHub release from a local loopback port for update tests:
// node tests/update-server.mjs <file> <tag> <asset-name>
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";

const [file, tag, asset] = process.argv.slice(2);
if (!file || !tag || !asset) {
    console.error("usage: update-server.mjs <file> <tag> <asset-name>");
    process.exit(2);
}

const body = readFileSync(file);
const hash = createHash("sha256").update(body).digest("hex");
const sums = `${hash}  ${asset}\n`;
const { privateKey, publicKey } = generateKeyPairSync("ed25519");
const signature = sign(null, Buffer.from(`loquara release ${tag}\n${sums}`), privateKey).toString("hex");
const key = publicKey.export({ format: "der", type: "spki" }).subarray(-32).toString("hex");
const prefix = `/NikodemNowak/loquara/releases/download/${tag}`;

const server = createServer((req, res) => {
    const addr = server.address();
    const base = `http://127.0.0.1:${addr.port}`;
    if (req.url === "/repos/NikodemNowak/loquara/releases/latest") {
        const json = JSON.stringify({
            tag_name: tag,
            draft: false,
            prerelease: false,
            assets: [
                { name: "SHA256SUMS", browser_download_url: `${base}${prefix}/SHA256SUMS` },
                { name: "SHA256SUMS.sig", browser_download_url: `${base}${prefix}/SHA256SUMS.sig` },
                { name: asset, browser_download_url: `${base}${prefix}/${asset}` },
            ],
        });
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(json);
    } else if (req.url === `${prefix}/SHA256SUMS`) {
        res.writeHead(200, { "Content-Type": "text/plain" });
        res.end(sums);
    } else if (req.url === `${prefix}/SHA256SUMS.sig`) {
        res.end(`${signature}\n`);
    } else if (req.url === "/key") {
        res.end(key);
    } else if (req.url === `${prefix}/${asset}`) {
        res.writeHead(200, { "Content-Type": "application/octet-stream", "Content-Length": body.length });
        res.end(body);
    } else {
        res.writeHead(404);
        res.end("not found");
    }
});

server.listen(0, "127.0.0.1", () => {
    console.log(`http://127.0.0.1:${server.address().port}`);
});
