// Times the cases of engine/benches/image on the WASM binary, as the
// browser runs them. The binary compiles one module, so each case goes in
// together with the bench helper. `deno run --allow-read wasm/bench/image.ts
// scene` runs only the cases whose name holds `scene`. It needs the `run`
// export, which only `make wasm-test` builds.

import { runExport, type WasmExports, withSource } from "../tests/abi.ts";
import { makeWasi } from "../tests/wasi.ts";

const encoder = new TextEncoder();
const cases = new URL("../../engine/benches/image/", import.meta.url);
const wasm = new URL(
  "../../target/wasm-test/wasm32-wasip1/release-small/sgleam.wasm",
  import.meta.url,
);

function write(fd: number, text: string) {
  const out = fd === 2 ? Deno.stderr : Deno.stdout;
  const bytes = encoder.encode(text);
  let written = 0;
  while (written < bytes.length) {
    written += out.writeSync(bytes.subarray(written));
  }
}

// The case and the helper as one module. The imports of both go to the top
// once each, and `bench.run` becomes `run`.
function merge(helper: string, source: string): string {
  const imports = new Set<string>();
  const body: string[] = [];
  for (const text of [helper, source.replaceAll(/\bbench\./g, "")]) {
    for (const line of text.split("\n")) {
      if (line === "import bench") continue;
      if (line.startsWith("import ")) imports.add(line);
      else body.push(line);
    }
  }
  return [...imports, ...body].join("\n");
}

async function run(module: WebAssembly.Module, source: string) {
  let exports!: WasmExports;
  const wasi = makeWasi({
    getBuffer: () => exports.memory.buffer,
    write,
    readStdin: () => "",
    args: ["sgleam", "run"],
    env: [],
    isTty: false,
  });
  const env = {
    check_interrupt: () => 0,
    draw_svg: () => {},
  };
  const instance = await WebAssembly.instantiate(module, {
    env,
    wasi_snapshot_preview1: wasi,
  });
  exports = instance.exports as unknown as WasmExports;

  withSource(exports, source, "bigint=true", runExport(exports));
}

const filter = Deno.args;
const helper = await Deno.readTextFile(new URL("bench.gleam", cases));
const names = [...Deno.readDirSync(cases)]
  .map((entry) => entry.name)
  .filter((name) => name.endsWith(".gleam") && name !== "bench.gleam")
  .filter((name) => filter.length === 0 || filter.some((f) => name.includes(f)))
  .sort();
const module = await WebAssembly.compile(await Deno.readFile(wasm));

for (const name of names) {
  console.log(`# ${name}`);
  const source = await Deno.readTextFile(new URL(name, cases));
  try {
    await run(module, merge(helper, source));
  } catch (err) {
    // A stack overflow in WASM is a trap, which ends the instance.
    console.log(`${name} trapped: ${err}`);
  }
}
