// Instantiates the engine with what the page gives it.

import { makeWasmHost } from "srepl/wasm_host.ts";
import { WasmMemory } from "srepl/wasm_memory.ts";
import type { WasmExports } from "./abi.ts";
import { makeWasi, type WasiOptions } from "./wasi.ts";

export interface EngineEnv {
  // Returns `true` if the user pressed Stop, `false` otherwise.
  checkInterrupt?(): boolean;
  drawSvg?(svg: string): void;
}

const decoder = new TextDecoder();

export async function instantiate(
  module: WebAssembly.Module,
  options: Omit<WasiOptions, "getBuffer">,
  { checkInterrupt = () => false, drawSvg = () => {} }: EngineEnv = {},
): Promise<WasmExports> {
  let instance: WebAssembly.Instance;
  // A program of the WebAssembly target calls the same functions, over a
  // memory of its own.
  const wasi = makeWasi({ ...options, getBuffer: () => host.buffer() });
  const env = {
    draw_svg: (ptr: number, len: number): void => {
      const bytes = new Uint8Array(host.buffer());
      drawSvg(decoder.decode(bytes.slice(ptr, ptr + len)));
    },
  };
  const host = makeWasmHost({
    engine: () => instance,
    memory: new WasmMemory(() =>
      (instance.exports.memory as WebAssembly.Memory).buffer
    ),
    wasi: () => wasi,
    env: () => env,
    checkInterrupt,
  });
  instance = await WebAssembly.instantiate(module, {
    env: {
      ...env,
      ...host.env,
      check_interrupt: (): number => checkInterrupt() ? 1 : 0,
    },
    wasi_snapshot_preview1: wasi,
  });
  return instance.exports as unknown as WasmExports;
}
