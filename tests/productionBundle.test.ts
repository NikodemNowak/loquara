import { expect, test } from "bun:test";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");

test("the installed app carries neither the preview nor its sample data", async () => {
  const output = await mkdtemp(join(tmpdir(), "loquara-bundle-"));
  try {
    const build = Bun.spawn(
      [
        process.execPath,
        "x",
        "vite",
        "build",
        "--outDir",
        output,
        "--emptyOutDir",
        "--logLevel",
        "error",
      ],
      { cwd: root, env: { ...process.env, NODE_ENV: "production" }, stderr: "pipe" },
    );
    expect(await build.exited, await new Response(build.stderr).text()).toBe(0);

    const files = await readdir(output, { recursive: true });
    const scripts = files.filter((file) => file.endsWith(".js"));
    const code = (
      await Promise.all(scripts.map((file) => Bun.file(join(output, file)).text()))
    ).join();

    expect(files.filter((file) => file.includes("preview"))).toEqual([]);
    expect(code).toContain("get_app_snapshot");
    for (const sample of ["Preview scene", "RTX 5080", "koher"]) expect(code).not.toContain(sample);
  } finally {
    await rm(output, { recursive: true, force: true });
  }
}, 60_000);
