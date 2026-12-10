# Revisão da frente de wasm (2026-11-07)

Status: done, 2026-11-09

Revisão feita por um workflow de 9 agentes (6 revisores, 3 verificadores) sobre:

- compilador: `~/projetos/gleam-sgleam-wasm`, `sgleam-wasm`, `20e446988..7c1ca8787`;
- stdlib: `~/projetos/gleam-stdlib-sgleam-wasm`, `sgleam-wasm`, `4c9d3fc..af0771a`;
- sgleam: `wasm-gleam`, `a64661b28..e0bbeac5f`.

Os 22 itens têm commit desde 2026-11-09, todos no GitHub. O que sobrou está
em "Pendências" no `WASM.md`. Os programas que reproduzem cada caso estão em
`/tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review`
(pode sumir num reboot; o cenário de cada item basta para refazer).

## Estado em 2026-11-15

- Tudo no GitHub: compilador até `eccea31c0`, stdlib até `665358d`, sgleam
  `wasm-gleam` até `e397ecef6`.
- Os restos das decisões abaixo (itens 12, 15 e 18) foram fechados como as
  pendências C, D e E do `WASM.md`. O NaN e o Infinity continuam como
  `NaN.0` e `Infinity.0`, diferença aceita.
- C5 concluído. Medição: com `sin`, `cos`, `atan2` e `hypot` do crate `libm`
  no lugar da glibc (via `LD_PRELOAD` no QuickJS), os 162 snapshots de imagem
  não mudam; um erro de 1e-9 no `sin` quebra 11.
- Decisão adiada para o passo 5 do `WASM.md`: `image_to_svg` em Gleam ou no
  host. Em Gleam dá para a geometria, o recorte e o XML (havia um escritor
  em Gleam antes de `34e61b09b`), mas não para o texto como contorno de
  glifos, `load_image` e `same_pixels`, que continuam precisando do host
  (R13).
- Próximo passo: o passo 5 do `WASM.md`.

## Correções (2026-11-09)

Os 22 itens têm commit, com push em 2026-11-09. Compilador: `7c1ca8787..9897d29ed`
(12 commits). Stdlib: `af0771a..a57f280` (4 commits). sgleam: `e0bbeac5f..ab664e405`
(8 commits), mais a atualização do `gleam-core` e do hash da stdlib em
`engine/build.rs`.

Decisões que fogem do texto dos achados:

- Item 5: `float.truncate` e `float.round` falham na declaração em
  `gleam/float.gleam`, não na chamada, porque a função também é usada como valor.
- Item 9: o `stack_limit` padrão do compilador caiu de 10000 para 5000.
- Item 12: só as operações do tamanho do segmento são checadas. A leitura de
  `<<x:64-unsigned>>` ainda dá -1.
- Item 15: resolvido em `sgleam/debug.show`. `float.to_string(-0.0)` ainda dá
  `"-0.0"` no wasm, como no Erlang, e `NaN` ainda aparece como `NaN.0`.
- Item 18: a pilha do wasmtime foi para 1 GiB. Uma função com um quadro acima
  de 10 KiB ainda pode acabar numa trap.
- Item 19: só o SIGINT é tratado. Um SIGTERM ainda deixa o diretório.
  Resolvido em 2026-11-14 pelo wasmtime embutido, que não usa diretório.
- Extra: `gleam/wasm/math` não compilava em JavaScript com a stdlib como
  pacote raiz. As funções ganharam um corpo com `panic`.

## Achados confirmados

Ordenados por gravidade. Cada um foi reproduzido pelo verificador.

### 1. [CLI/pacote] high: `engine/src/run.rs:100`

tests_launcher lists every public `_examples` function from the AST without checking that it exists on the WebAssembly target. If one of them calls a JavaScript-only external (check.eq, check.approx, check.same, check.true, check.false, or image functions), the launcher's main cannot exist on wasm. The program then runs nothing, prints nothing and exits 0, even when other tests fail.

**Cenário.** c4.gleam:
  import sgleam/check
  pub fn a_examples() { assert 1 == 2 }
  pub fn b_examples() { assert check.approx(1.0, 2.0, 0.1) }
`sgleam wasm-test c4.gleam` prints only the compiler warning, no 'Running tests...', and exits 0. `sgleam test c4.gleam` (JS) reports the failures and exits 1. The plan asks students to write `assert check.approx(...)`, so a failing suite reports success.

**Evidência.** Reproduced with /home/malbarbo/projetos/sgleam/target/debug/sgleam wasm-test on /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/libr/c4.gleam. Output: only the 'Redundant comparison' warning, then `exit 0`. get_main is target-aware, but the filter in tests_launcher (run.rs:95-103) only checks publicity, arity and name suffix.

**Verificação.** Reproduced: c4.gleam with `a_examples() { assert 1 == 2 }` and `b_examples() { check.eq(1, 2) }`. `sgleam test` reports 1 failure and 1 error, exit 1. `sgleam wasm-test` prints only the warning, exit 0. tests_launcher (run.rs:94-103) filters only by publicity, arity and suffix, and build_webassembly_tests has no entry-point support check. build.rs excludes host-using check files from test_wasm, so no snapshot covers this.

### 2. [compilador] medium: `compiler-core/src/webassembly/environment.rs:27`

function_environment caches an environment import under the global name "{module}.{name}". A Gleam function of a module with that same plain name gets the same global name from imported_base_name, so whichever one is generated first stands in for the other.

**Cenário.** wasi_snapshot_preview1.gleam has `pub fn fd_write(x: String) -> String { x <> "!" }`. main.gleam has `import wasi_snapshot_preview1 as w` and `pub fn main() { echo w.fd_write("hi") Nil }`. On JS it prints "hi!". `sgleam wasm main.gleam` emits invalid wasm, and wasmtime rejects it: "type mismatch: expected (ref $type), found i32". sgleam/wasi's fd_write and the user's function share the name `wasi_snapshot_preview1.fd_write`. The same thing happens to any Gleam module named `env` that sits next to an `@external(webassembly, "env", ...)`.

**Evidência.** environment.rs:27 builds `eco_format!("{module}.{name}")` and returns the result of find_global for it. webassembly.rs:7235 imported_base_name builds the same `format!("{module}.{name}")` for module functions. Reproduced with the two-file program above in the scratchpad (cg/coll).

**Verificação.** Reproduced in cg/coll: sgleam wasm main.gleam fails validation with 'type mismatch: expected (ref $type), found i32'. environment.rs:27 and imported_base_name (webassembly.rs:7235) both build '{module}.{name}', so the environment import and the Gleam function share one global name.

### 3. [compilador] medium: `compiler-core/src/build/project_compiler.rs:262`

write_webassembly_dependency_program clears only `assert` and keeps the `echo`, `inspect` and `start` hooks of the root package. all_modules for a dependency program holds only the dependencies, so a hook that lives in the root package always gives UnknownHookFunction.

**Cenário.** Root package `app` has `[webassembly] start = { module = "app/run", function = "start" }` and depends on `dep`, which has `dep/hello.gleam` with `pub fn main() { 1 }`. `gleam run` works, but `gleam run -m dep/hello` fails with "error: Unknown hook function ... names the function `app/run.start`, but the program has no public function with this name." A root-package `echo` or `inspect` hook fails the same way.

**Evidência.** Reproduced with target/debug/gleam of the fork (built at HEAD) in scratchpad cg/proj. codegen.rs builds all_modules from `dependencies.iter().chain(modules)`, and in a DepsOnly compile both are dependency modules.

**Verificação.** Reproduced with the fork's gleam on a copy of the project: with `start = app/run.start` in the root gleam.toml, `gleam run` works and `gleam run -m dep/hello` fails with 'Unknown hook function ... app/run.start'. write_webassembly_dependency_program (project_compiler.rs:262) clears only `assert` and keeps start, echo and inspect.

### 4. [compilador] medium: `compiler-core/src/webassembly.rs:4300`

With stack_overflow = "fail", anonymous functions never count toward the call depth. `_function_local` builds the closure body with a plain `Function::new` and never calls `count_stack_depth` or `enter_stack_depth`. Recursion that runs only through closures therefore ends in an engine trap, not a StackOverflow failure. The module doc of stack.rs says "Each function of the program adds 1 to the depth", which is false for these functions. The plan also says every compiled function of the Gleam source counts.

**Cenário.** pub type F { F(run: fn(F, Int) -> Int) }
pub fn main() { let f = F(fn(self: F, n: Int) -> Int { case n { 0 -> 0 _ -> 1 + self.run(self, n - 1) } }); echo f.run(f, 10_000_000) }
`sgleam wasm` prints a wasmtime backtrace ("failed to invoke command default ... c!anonymous@72-173") and exits with 134. `sgleam` (JS) prints "Stack overflow\n  at <anonymous> (c.gleam:9)". A failure.catch or an sgleam check around this code cannot catch it either.

**Evidência.** /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/ov/c.gleam

**Verificação.** _function_local (webassembly.rs:4257) builds the closure body with Function::new and never calls count_stack_depth or enter_stack_depth, unlike the module-function path at lines 4158-4176. Reproduced with ov/c.gleam: wasm ends in a wasmtime trap with a backtrace where JS reports 'Stack overflow'. The plan says each compiled function of the Gleam source counts.

### 5. [compilador] medium: `compiler-core/src/webassembly/stdlib.rs:25`

With int_overflow = "fail", float.truncate and float.round still use the saturating conversion `float_to_int_sat`. A Float outside the Int range silently becomes max_int or min_int. The plan (plans/003-wasm-sgleam.md, C9) says these conversions fail outside the range under "fail", and the checked-operations list there includes "as conversões de Float".

**Cenário.** `echo float.truncate(1.0e30)` and `echo float.round(1.0e30)` print 9223372036854775807 on wasm, and `float.truncate(-1.0e19)` prints -9223372036854775808. Nothing fails. JS prints 1000000000000000019884624838656.

**Evidência.** /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/ov/b.gleam and g.gleam

**Verificação.** stdlib.rs maps FloatTruncate to float_to_int_sat with no int_overflow check. ov/b.gleam prints 9223372036854775807 for float.truncate(1.0e30) and float.round(1.0e30), and ov/g.gleam prints min_int for truncate(-1.0e19). Plan C9 says these conversions fail outside the range under "fail".

### 6. [CLI/pacote] medium: `lib/sgleam/debug.gleam:78`

items and entries in sgleam/debug are not tail recursive. They add one call frame per list item or dict entry, so echo or string.inspect of a long list hits the 100_000 nested-call limit on wasm. The user's program does no deep recursion here.

**Cenário.** import gleam/list
import gleam/string
pub fn main() { echo string.length(string.inspect(list.repeat(7, 150_000))) }
JavaScript prints 450000. sgleam wasm prints 'Stack overflow\n  at view (gleam/wasm/reflect.gleam:62)'. 40_000 items still work. entries (line 86) has the same problem for a large dict. The plan accepts different stack-overflow frames for deep user recursion, not a failure in printing a flat list. Building the lists with an accumulator and reversing at the end fixes it.

**Evidência.** /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/dyn/big.gleam

**Verificação.** Reproduced. 20_000 items print 60000 on both targets, but echo of string.inspect(list.repeat(7, 150_000)) on wasm gives 'Stack overflow at view'. items and entries in lib/sgleam/debug.gleam:78-90 are not tail recursive (they build [x, ..items(rest)]). This is a flat list, not deep user recursion.

### 7. [compilador] low: `compiler-core/src/webassembly/environment.rs:28`

The first declaration of an environment import decides its wasm type. A second external for the same module and name with other Gleam types gets the cached function, and the compiler emits invalid wasm with no diagnostic.

**Cenário.** In one file: `@external(webassembly, "env", "f") fn f1(x: Int) -> Int { x }` and `@external(webassembly, "env", "f") fn f2(x: Float) -> Float { x }`, with `main` calling both. `sgleam wasm` emits a module that fails validation: "type mismatch: expected i64, found f64". The compiler should either import each signature separately or report an error. The JS target runs it.

**Evidência.** function_environment returns `find_global(&global_name)` before it looks at the types of `function`. Reproduced with cg/env2.gleam.

**Verificação.** Reproduced with cg/env2.gleam: the module fails validation with 'expected i64, found f64'. function_environment returns the cached global before it looks at the types of `function`. Two externals that give one host import different signatures are unusual, so this is low, but the compiler emits invalid wasm with no diagnostic.

### 8. [compilador] low: `compiler-core/src/webassembly/stack.rs:49`

stack_limit is parsed as u32 but written into the global with `self.stack_limit as i32`. A limit above i32::MAX becomes negative, and `i32_gt_s` then fails the first call.

**Cenário.** gleam.toml has `stack_overflow = "fail"` and `stack_limit = 3000000000`, and the program is `pub fn main() { echo f(1) }`. The program fails at once with "stack_overflow at src/app.gleam:2 Stack overflow." The config should reject the value or the compiler should clamp it.

**Evidência.** Reproduced with the fork's gleam binary in cg/proj.

**Verificação.** Reproduced: with stack_limit = 3000000000, `gleam run -m dep/hello` fails at once with 'Stack overflow'. stack.rs writes the u32 through `self.stack_limit as i32`, so the limit becomes negative. Only an absurd config value triggers it.

### 9. [compilador] low: `compiler-core/src/config.rs:838`

With the default stack_limit of 10_000, Node (the host of `gleam run`) still overflows its own stack before the limit on a plain recursive function. stack_overflow = "fail" therefore gives a RangeError trap and not a Gleam failure, which goes against the stack.rs module doc ("a failure ... before the stack of the engine ends in a trap").

**Cenário.** gleam.toml has `stack_overflow = "fail"` and `int_overflow = "fail"`, with no stack_limit. The program is `pub fn f(n: Int) -> Int { case n { 0 -> 0 _ -> 1 + f(n - 1) } }` with `echo f(9000)` in main. `gleam run` crashes with "RangeError: Maximum call stack size exceeded at app._int_sub_checked". f(6000) still works. wasm_host.mjs does not lower `_stack_limit`. sgleam is not affected because it passes 100_000 together with a 64 MiB wasmtime stack.

**Evidência.** Reproduced with the fork's gleam binary in cg/proj.

**Verificação.** Reproduced: with stack_overflow = "fail" and the default limit of 10_000, f(9000) under `gleam run` on Node v24 ends in a RangeError trace through the wasm frames, not a Gleam failure. This contradicts the stack.rs module doc. The plan calls the limit an approximation, and sgleam passes its own limit, so sgleam is not affected.

### 10. [compilador] low: `compiler-core/src/webassembly.rs:116`

is_wasm_number accepts any named type called I32, I64, F32 or F64 that has no arguments, without checking its module or package. A user custom type with one of those names passes the analyser's check of environment params and results and crosses as a GC reference.

**Cenário.** `pub type I32 { I32(String) }` and `@external(webassembly, "env", "g") fn g(code: I32) -> I32 { code }`. The analyser accepts it, and the module imports env.g with an anyref param and result, although the diagnostic text promises wasm values only. For wasi_snapshot_preview1, validate_wasi_external catches it later, but only for the root module.

**Evidência.** cg/i32fake2.gleam compiles and fails only at instantiation (unknown import env::g). cg/i32fake.gleam shows that WASI catches it later, through the val types.

**Verificação.** is_wasm_number (added in this range, webassembly.rs:173) matches only the type name and the empty argument list, not the module. cg/i32fake2.gleam, which declares its own `I32` custom type, passes the analyser and compiles to an env.g import.

### 11. [compilador] low: `compiler-core/src/webassembly.rs:6856`

The doc comment of divisor_is_safe ("Whether `divisor` is a literal for which the wasm instruction ...") now sits on the new `impl Generator<'_>` block that holds checked_int_bin_op and guard_int_operation. It documents the wrong item, and divisor_is_safe has lost its doc.

**Cenário.** Read webassembly.rs around lines 6856-6907. The three `///` lines come right before `impl Generator<'_> {`, and `fn divisor_is_safe` follows the impl block with no comment.

**Evidência.** git diff 20e446988 7c1ca8787 -- compiler-core/src/webassembly.rs, hunk @@ -6185 +6856.

**Verificação.** Read webassembly.rs: the three `///` lines that describe divisor_is_safe sit right before `impl Generator<'_> {`, and `fn divisor_is_safe` follows that impl block with no doc. The comment documents the wrong item.

### 12. [compilador] low: `compiler-core/src/webassembly/overflow.rs:1`

With int_overflow = "fail", Int overflow in bit array code is not checked. A 64-bit unsigned segment read into an Int wraps to a negative value. A segment size times its unit wraps to 0. The plan lists "os tamanhos de segmentos de bit array" among the operations that must fail.

**Cenário.** `let assert <<x:64-unsigned>> = <<255,255,255,255,255,255,255,255>>  echo x` prints -1 on wasm, while JS prints 18446744073709551616. `let n = 4611686018427387904  echo <<1:size(n)-unit(4)>>` prints <<>> on wasm, while JS raises RangeError.

**Evidência.** /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/ov/g.gleam

**Verificação.** Reproduced with ov/g.gleam: `<<1:size(n)-unit(4)>>` with n = 2^62 prints <<>> on wasm with no failure. Plan C9 lists bit array segment sizes among the checked operations. The 64-unsigned read that gives -1 is a value conversion the plan does not list, and JS also warns about that segment, so the confirmed part is the segment size.

### 13. [stdlib] low: `src/gleam/wasm/memory.gleam:156`

`in_arena` computes `address + size` before any range check. Under int_overflow = "fail" (which applies to the stdlib), a large address raises an IntOverflow failure. The documented behaviour is to return Error(Nil) for an address outside the arena. This affects load_u32, load_i64, store_u32, store_i64 and read.

**Cenário.** `echo memory.load_u32(9223372036854775807)` stops the program with "Error at gleam/wasm/memory.gleam (in_arena:156)  Int overflow." The documented result is Error(Nil). `memory.read(9223372036854775800, 100)` fails the same way.

**Evidência.** /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/ov/e.gleam (first version)

**Verificação.** Reproduced: memory.load_u32(9223372036854775807) stops with 'Error at gleam/wasm/memory.gleam (in_arena:156) Int overflow.' and does not return Error(Nil). in_arena computes `address + size` before it checks the range, and the stdlib is compiled with int_overflow = "fail".

**Outro revisor achou o mesmo.** in_arena computes `address + size` with an ordinary Int addition. Under int_overflow = "fail" (the setting sgleam uses), a large address or size makes it fail with Int overflow, so read/load_u32/load_i64/store_u32/store_i64 never return the Error(Nil) their docs promise.

### 14. [compilador] low: `compiler-core/src/webassembly/runtime/dynamic.gleam:341`

dynamic_view on a DDict gets the rest of the dict with dict_delete(x, key). A key that is not equal to itself (a NaN Float) is never removed, so every view returns the same entry and the same dict, and inspecting such a dict recurses until the stack overflows.

**Cenário.** let inf = 1.0e308 *. 10.0
let nan = inf -. inf
echo dict.from_list([#(nan, 1), #(2.0, 3)])
On JavaScript this prints dict.from_list([#(2.0, 3), #(//js(NaN), 1)]). On wasm the run ends with 'Stack overflow at view (gleam/wasm/reflect.gleam:62)', because sgleam/debug.entries keeps getting Entry(nan, 1, <the same dict>). dict.size(d) is 2 on both targets, so only the view is wrong. Any library that walks a dict with reflect.view loops the same way. A fix is to get the rest by position, for example with a dict_first that also returns the dict without that slot, so the rest does not depend on key equality.

**Evidência.** /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/dyn/c.gleam: JS prints the dict. wasm prints 'Stack overflow\n  at view (gleam/wasm/reflect.gleam:62)'.

**Verificação.** Reproduced with dyn/c.gleam. JS prints the dict. wasm stops with 'Stack overflow at view (gleam/wasm/reflect.gleam:62)'. dynamic_view uses dict_delete(x, key), and a NaN key is never equal to itself, so it is never removed. Rated low because a NaN key needs inf - inf, which is rare in student code.

### 15. [compilador] low: `compiler-core/src/webassembly/runtime/dynamic.gleam:421`

On wasm, -0.0 shows as "-0.0" in echo, string.inspect, inside records, and with float.to_string. The JavaScript reference shows "0.0". The plan does not list this difference among the accepted ones (Infinity text, Int overflow, and so on).

**Cenário.** echo -0.0 and echo W(W(Some([P(1, -0.0)]))) print 0.0 / P(x: 1, y: 0.0) on JS and -0.0 / P(x: 1, y: -0.0) on wasm. string.inspect(-0.0) and float.to_string(-0.0) give "0.0" on JS and "-0.0" on wasm. A dict also keeps a different key: dict.from_list([#(0.0, 1), #(-0.0, 2)]) prints dict.from_list([#(0.0, 2)]) on JS and dict.from_list([#(-0.0, 2)]) on wasm. (NaN also differs: '//js(NaN)' on JS, 'NaN.0' on wasm. Only Infinity is listed in the plan.)

**Evidência.** /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/dyn/a.gleam, fl.gleam, z.gleam (diff of the JS and wasm output)

**Verificação.** Reproduced. `echo -0.0` prints 0.0 on JS and -0.0 on wasm, and z.gleam shows a different dict key (0.0 against -0.0). The accepted-difference list in plans/003-wasm-sgleam.md (around line 786) names only Infinity, main_erlang, and the big Int. It does not mention -0.0 or NaN.

**Outro revisor achou o mesmo.** On wasm, -0.0 shows as "-0.0" in echo, string.inspect and float.to_string. On the JavaScript target it shows as "0.0". debug.show falls back to reflect.inspect (builtins dynamic_inspect), and the plan does not list this difference.

### 16. [stdlib] low: `src/gleam/wasm/reflect.gleam:40`

The doc of reflect.Entry ('The entries come in the order of their hashes') and of dynamic_view (runtime/dynamic.gleam:311, 'its first entry in the order of the hashes') is false. dict_first returns entries[0] of a node before it goes into children[0], so an entry stored at the root comes before entries in a sub-node whose hash chunk is smaller. The order is the CHAMP traversal order (entries of a node, then its children), not the order of the hashes.

**Cenário.** Take a dict with key a stored as a root entry at bit position 5 and keys b and c that collide at position 0 and sit in a child node. view returns a first, then b and c, even though their hash chunks are smaller at the root level. A library that trusts the doc and expects hash order, for example to merge two dicts by walking them together, gets the wrong order. The runtime comment on dict_first ('trie order') is right. The two doc comments that cite it are not.

**Verificação.** The code path is unambiguous. first_node in runtime/dict.gleam returns entries[0] of a node before it goes into children[0], and in CHAMP a node keeps its entries and its children in separate arrays. So the order is entries before children, not hash order, and the doc comments on reflect.Entry and dynamic_view are false. Not reproduced at runtime.

### 17. [stdlib] low: `src/gleam/wasm/memory.gleam:47`

The scope doc says that an alloc outside any scope is given back when it runs inside a builtin's callback, "like a function given to list.map". list.map is plain Gleam code. Only the glue that takes an arena mark (the inspect repr hook and the js_string calls) releases memory, so memory taken inside list.map stays taken.

**Cenário.** `list.map([1, 2], fn(_) { let assert Ok(x) = memory.alloc(8) x })` returns [1114368, 1114376]. The next `memory.alloc(8)` returns 1114384, which shows the bytes taken inside list.map were not given back, contrary to the doc.

**Evidência.** Reproduced with /tmp/claude-1000/-home-malbarbo-projetos-sgleam/8ac4374f-6892-4b6f-8dec-cee227cfe298/scratchpad/review/stdlib/t3.gleam. ARENA_MARK/ARENA_RELEASE are used only in environment.rs, panic.rs (_catch), builtins.rs code_repr_hook and js_string.rs.

**Verificação.** list.map is ordinary Gleam code, and no arena mark or release wraps it. Only the glue in environment.rs, panic.rs, builtins.rs, and js_string.rs releases memory. The t3 run shows that an alloc after the list.map continues past the addresses taken inside it, so the doc example in scope's comment is false.

### 18. [CLI/pacote] low: `cli/src/main.rs:144`

The fixed 64 MiB max-wasm-stack does not cover stack_limit = 100_000 calls for every function. A recursive function with many live values runs out of wasm stack before the depth counter fires. The user then sees a raw wasmtime trap and backtrace, not 'Stack overflow', and the backtrace names the function 'float' and the file 'program.wasm'.

**Cenário.** A non-tail recursive `f(d, a1, ..., a34)` that adds all arguments and recurses with each +1, depth up to 1_000_000. On JS it prints 'Stack overflow\n  at f (so.gleam:8)\n  ...'. On wasm it prints 'Error: failed to run main module `program.wasm` ... 0: so!float ... wasm trap: call stack exhausted' to stderr. With 29 arguments the counter still fires first; from 34 arguments on the trap wins. The plan calls the 671-byte frame budget 'six times the largest measured', and this case shows the budget can be exceeded.

**Evidência.** so35.gleam to so50.gleam fail. so3.gleam to so30.gleam print the expected Stack overflow message.

**Verificação.** Reproduced with a 40-argument non-tail recursive f. `sgleam wasm` gives a raw wasmtime 'failed to run main module program.wasm' trap with a backtrace naming 'so!float', not 'Stack overflow'. The fixed max-wasm-stack=64MiB in run_wasmtime does not cover 100_000 frames of a large frame. This needs an unusual program.

### 19. [CLI/pacote] low: `cli/src/main.rs:136`

run_wasmtime writes to a predictable, shared directory `/tmp/sgleam-<pid>` with create_dir_all and fs::write, and removes it only on a normal return. An interrupted run (Ctrl-C on an infinite loop, or a timeout) leaves the directory and its program.wasm behind. On a shared machine such as a student lab, another user can pre-create the directory with a symlink named program.wasm or swap the file before wasmtime runs.

**Cenário.** Run `timeout -s INT 25 sgleam wasm inf.gleam` with `fn loop(n) { loop(n + 1) }`. Afterwards /tmp/sgleam-1528877/program.wasm is still there. Several other leftover /tmp/sgleam-* directories from killed runs were also present. A tempfile-style unique directory created with mode 0700 (and cleanup on signal) would avoid both problems.

**Evidência.** ls /tmp/sgleam-* showed leftover directories after interrupted runs.

**Verificação.** run_wasmtime uses the predictable path temp_dir()/sgleam-<pid> with create_dir_all and fs::write, and calls remove_dir_all only after a normal return. A signal kills the process with no cleanup. Leftover /tmp/sgleam-1528877, -4020857 and -4165220 directories exist. My own 5 s timeout run did not leave one, probably because it was still compiling when the timeout fired. The code path is unambiguous.

### 20. [CLI/pacote] low: `cli/src/main.rs:151`

When wasmtime is not on PATH, the spawn error goes through unchanged, so `sgleam wasm` prints only 'No such file or directory (os error 2)'. The message does not name wasmtime or say what is missing.

**Cenário.** `PATH=/usr/bin:/bin sgleam wasm h.gleam` prints 'No such file or directory (os error 2)' and exits 1. The user cannot tell that wasmtime is the missing file.

**Verificação.** Reproduced: `PATH=/usr/bin:/bin sgleam wasm h.gleam` prints only 'No such file or directory (os error 2)', exit 1. run_wasmtime maps the spawn error straight to SgleamError::Other and never names wasmtime.

### 21. [CLI/pacote] low: `engine/src/run.rs:168`

On wasm, an `smain` that calls a JavaScript-only function (for example `check.eq`) gives 'module does not have a main function'. That is false, because the module has an smain. The real cause is that the function is not available on the WebAssembly target.

**Cenário.** c2.gleam: `import sgleam/check\npub fn smain() { check.eq(1, 2) }`. `sgleam wasm c2.gleam` prints 'Error: Module does not have a main function ... Hint: Add a public `main` function to `c2.gleam`' and exits 1. The JS target runs it.

**Evidência.** Reproduced with the built binary. entry_point maps ModuleDoesNotHaveMainFunction from get_main(module, Target::WebAssembly) to NoMainFunction. That mapping hides the fact that smain exists but is JavaScript-only.

**Verificação.** Reproduced: `pub fn smain() { check.eq(1, 2) }` on wasm prints 'Module does not have a main function ... Add a public `main` function'. entry_point maps ModuleDoesNotHaveMainFunction from get_main(module, WebAssembly) to NoMainFunction. The message is misleading because smain exists but is JavaScript-only.

### 22. [CLI/pacote] low: `lib/sgleam/wasi.gleam:166`

`line` removes a trailing `\r` from every line, including the last line when no `\n` follows it. The JavaScript target removes `\r` only as part of `\r\n`, so the last line keeps its `\r` there.

**Cenário.** s1.gleam: `pub fn smain(lines: List(String)) { lines }`. `printf 'a\r\nb\n\nc\r' | sgleam s1.gleam` prints ["a", "b", "", "c\r"]. `printf 'a\r\nb\n\nc\r' | sgleam wasm s1.gleam` prints ["a", "b", "", "c"].

**Evidência.** Reproduced on both targets with the built binary. The doc comment says the lines are 'without the `\n` or `\r\n` that ends each one', so a lone final `\r` should stay.

**Verificação.** Reproduced: `printf 'a\r\nb\n\nc\r'` gives ["a","b","","c\r"] on JS and ["a","b","","c"] on wasm. The final-line branch of split_lines calls line(), which strips any trailing \r. This contradicts the doc comment, which mentions only `\n` or `\r\n`.

## Refutados

- `builtins-wasm/src/num.rs`: gleam/wasm/math (float_sin, float_atan2) goes through the libm crate, which gives results 1 ulp away from the JavaScript target and glibc for ordinary inputs. sgleam/math therefore prints different floats on wasm and on JS. The plan does not list this as an accepted difference.
  - Motivo: The plan accepts this. plans/003-wasm-sgleam.md section C5, under 'Ressalva', says the libm crate (fdlibm) and glibc differ in the last bit in some cases. The 1-ulp differences reproduce, but they are a known and documented trade-off.

- `engine/src/run.rs`: build_webassembly_tests never checks that the generated launcher's main supports the WebAssembly target. When any `_examples` function calls a JS-only function (for example check.eq, the usual student API), the compiler emits a module with no `_start`. wasmtime runs nothing and exits 0, so `sgleam wasm-test` reports success with no output.
  - Motivo: Duplicate of [4]: same defect, tests_launcher lists `_examples` functions without checking WebAssembly support, so the launcher has no main/_start and wasm-test exits 0 silently. Confirmed under [4].


## O que a revisão não cobriu

- o modo de `Int` de 32 bits rodando de verdade;
- o caminho do `_panic` no `wasm_host.mjs`;
- o alvo Erlang da stdlib;
- os testes e snapshots de `asserts.rs` em profundidade;
- as variantes `is_opaque` e `External` de `reflect.view` em tempo de execução.

Um revisor notou também uma diferença que vem do plano (C4), não de um
defeito: um `assert` falso dentro de uma closure auxiliar conta como uma
falha por `assert` no wasm, e no JS vira um erro que encerra o teste.
