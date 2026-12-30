import { expect, test } from "bun:test";

const read = (path: string) => Bun.file(new URL(`../${path}`, import.meta.url)).text();

test("every command the interface calls is registered in Rust", async () => {
  const interfaceCode = (await read("src/lib/tauri.ts")) + (await read("src/lib/locale.ts"));
  const called = [...interfaceCode.matchAll(/invoke(?:<[^(]*>)?\(\s*"(\w+)"/g)].map(
    ([, name]) => name,
  );
  const handlers =
    (await read("src-tauri/src/lib.rs")).match(/generate_handler!\[([^\]]*)\]/)?.[1] ?? "";
  const registered = new Set([...handlers.matchAll(/::(\w+)/g)].map(([, name]) => name));

  expect(called.length).toBeGreaterThan(30);
  expect(called.filter((name) => !registered.has(name))).toEqual([]);
});
