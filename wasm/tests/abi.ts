// The exports of wasm/src/lib.rs that the Deno scripts call, and how a
// string crosses into and out of the memory of the wasm.

export interface WasmExports {
  memory: WebAssembly.Memory;
  repl_new(
    code_ptr: number,
    code_len: number,
    config_ptr: number,
    config_len: number,
  ): number;
  // Only the binary with the feature `wasm-backend` has `run`, `test` and
  // `check`.
  run?(code_ptr: number, code_len: number): number;
  test?(code_ptr: number, code_len: number): number;
  check?(code_ptr: number, code_len: number): number;
  repl_run(repl: number, ptr: number, len: number): number;
  repl_ready(repl: number, ptr: number, len: number, cursor: number): number;
  repl_complete(
    repl: number,
    ptr: number,
    len: number,
    cursor_pos: number,
  ): number;
  repl_coverage(repl: number): number;
  repl_destroy(repl: number): void;
  string_allocate(size: number): number;
  string_deallocate(ptr: number, size: number): void;
  format(ptr: number, len: number): number;
  cstr_deallocate(ptr: number): void;
  version(): number;
  font_face(i: number): number;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

// Copies `text` into a string the wasm allocates, which the caller frees
// with `string_deallocate`.
export function encodeString(
  exports: WasmExports,
  text: string,
): [number, number] {
  const encoded = encoder.encode(text);
  const ptr = exports.string_allocate(encoded.length);
  new Uint8Array(exports.memory.buffer, ptr, encoded.length).set(encoded);
  return [ptr, encoded.length];
}

function readCstr(exports: WasmExports, ptr: number): string {
  const buffer = new Uint8Array(exports.memory.buffer);
  let end = ptr;
  while (buffer[end] !== 0) end++;
  return decoder.decode(buffer.slice(ptr, end));
}

// The C string at `ptr`, which this frees.
export function takeCstr(exports: WasmExports, ptr: number): string {
  const text = readCstr(exports, ptr);
  exports.cstr_deallocate(ptr);
  return text;
}

// Calls `repl_new` with `source` and `config`, and frees both strings after it.
export function openRepl(
  exports: WasmExports,
  source: string,
  config: string,
): number {
  const [codePtr, codeLen] = encodeString(exports, source);
  const [cfgPtr, cfgLen] = encodeString(exports, config);
  const result = exports.repl_new(codePtr, codeLen, cfgPtr, cfgLen);
  exports.string_deallocate(codePtr, codeLen);
  exports.string_deallocate(cfgPtr, cfgLen);
  return result;
}

// Gives `source` to the export `command`, which only `make wasm-test` builds, and
// returns its exit code.
export function runCommand(
  exports: WasmExports,
  command: "run" | "test" | "check",
  source: string,
): number {
  const entry = exports[command];
  if (!entry) {
    throw new Error(
      `the binary has no \`${command}\` export: build it with \`make wasm-test\``,
    );
  }
  const [ptr, len] = encodeString(exports, source);
  const code = entry(ptr, len);
  exports.string_deallocate(ptr, len);
  return code;
}
