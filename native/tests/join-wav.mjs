// Joins 16-bit mono 16 kHz PCM WAV files (44-byte header) with silence between them.
// Usage: node tests/join-wav.mjs <out.wav> <pause-seconds> <in1.wav> <in2.wav> ...
import fs from "node:fs";

const [out, pauseText, ...inputs] = process.argv.slice(2);
if (!out || !pauseText || inputs.length === 0) {
    console.error("usage: node tests/join-wav.mjs <out.wav> <pause-seconds> <in.wav>...");
    process.exit(1);
}

const rate = 16000;
const pause = Buffer.alloc(Math.round(Number(pauseText) * rate) * 2);
const chunks = [];
for (const [i, file] of inputs.entries()) {
    if (i > 0 && pause.length > 0) chunks.push(pause);
    chunks.push(fs.readFileSync(file).subarray(44));
}
const data = Buffer.concat(chunks);
const header = Buffer.alloc(44);
header.write("RIFF", 0);
header.writeUInt32LE(36 + data.length, 4);
header.write("WAVE", 8);
header.write("fmt ", 12);
header.writeUInt32LE(16, 16);
header.writeUInt16LE(1, 20);
header.writeUInt16LE(1, 22);
header.writeUInt32LE(rate, 24);
header.writeUInt32LE(rate * 2, 28);
header.writeUInt16LE(2, 32);
header.writeUInt16LE(16, 34);
header.write("data", 36);
header.writeUInt32LE(data.length, 40);
fs.writeFileSync(out, Buffer.concat([header, data]));
