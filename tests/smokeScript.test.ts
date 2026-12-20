import { describe, expect, it } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const repository = resolve(import.meta.dir, "..");

describe("smoke script contract", () => {
  it.skipIf(process.platform !== "win32")(
    "fails fast when executable is missing",
    () => {
      const hosts = ["pwsh", "powershell.exe"]
        .map((name) => Bun.which(name))
        .filter((host): host is string => Boolean(host));
      expect(hosts.length).toBeGreaterThan(0);

      const script = resolve(repository, "tests/smoke.ps1");
      for (const host of hosts) {
        const dir = mkdtempSync(join(tmpdir(), "loquara-smoke-"));
        try {
          const missing = join(dir, "missing", "loquara.exe");
          const result = Bun.spawnSync(
            [host, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-ExePath", missing],
            { cwd: repository, stdout: "pipe", stderr: "pipe" },
          );
          const output =
            new TextDecoder().decode(result.stdout) + new TextDecoder().decode(result.stderr);
          expect(result.exitCode).not.toBe(0);
          expect(output).toContain("Missing Loquara executable");
        } finally {
          rmSync(dir, { recursive: true, force: true });
        }
      }
    },
  );
});
