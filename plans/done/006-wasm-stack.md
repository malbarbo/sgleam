# Proposta: estouro de pilha sem o contador (2026-11-14)

Status: done, 2026-11-14, 3d31ead77

Feita em 2026-11-14: fork `gleam` até `eccea31c0`, `gleam-stdlib` `665358d`,
sgleam `ccb72e9f4` a `3d31ead77` e simplecode `5ffdd6e` a `edaddc2`. O
`_try` recebe continuações (`run`, `ok`, `overflow`), como o `_catch`, em vez
de devolver um `Result`. Um estouro fora de um `assert` mostra `Stack
overflow` sob o nome do teste. No `main`, três dos cinco snapshots ficaram
iguais aos do JS. `_fold` não tem o quadro de `f`, que chama `list.fold` em
cauda, e `_wide` mostra a linha do início da chamada.

Hoje o sgleam liga `stack_overflow = "fail"`, com `stack_limit = 100_000`.
Cada função do programa soma 1 a um global na entrada e subtrai 1 na saída.
Passando do limite, a chamada vira uma falha comum (`StackOverflow`), que
`failure.catch` captura. Assim o `check` conta um estouro como erro de um
`assert`, e o teste continua, como no JS.

Esta proposta tira o contador. O estouro passa a ser sempre a trap do motor.
Dentro de um teste, o host a captura numa chamada aninhada. No `main`, a
trap chega ao host, que mostra o ciclo pelo `gleam.lines` (`plans/done/005-wasm-lines.md`),
o que resolve a pendência B de `WASM.md`.

Dois revisores conferiram a primeira versão, um do lado do compilador e
outro dos hosts, com experimentos. As correções deles estão incorporadas, e
a seção "Revisão" no fim diz o que mudou.

## Por que o contador não basta

- No navegador, a pilha não pode ser configurada. No V8, uma recursão com o
  código frio estoura entre 5.000 e 15.000 chamadas, muito antes das 100.000
  do contador. No Firefox e no JavaScriptCore a pilha é maior (108 mil e
  319 mil quadros de uma função pequena num worker), mas uma função com
  quadros grandes ainda estoura antes do limite. No navegador, o estouro já
  é uma trap, com ou sem o contador.
- Baixar o limite não resolve. O contador conta chamadas e o motor conta
  bytes. Um limite seguro precisa caber com o maior quadro, e o quadro de
  uma função com muitos argumentos passa de alguns KB. O limite cairia para
  centenas de chamadas.
- Então o caminho da trap precisa funcionar de qualquer jeito. Com ele
  funcionando, o contador no wasmtime só custa: `fib(35)` fica 30% mais
  lento no wasmtime e de 65% a 130% mais lento no V8 (`plans/003-wasm-sgleam.md`,
  "Custo medido").

## Experimentos

O módulo `m.wat` (scratchpad da sessão, `so/` e `review-stack-hosts/`) tem
uma recursão infinita, um `try_table (catch_all)` em volta dela e um laço
que chama o import `env.wasm_try(f: funcref, x: anyref) -> i32`. O host chama
`f(x)`, captura o erro e devolve 1. No fim, uma chamada normal grava 42
numa struct GC passada como `x`.

| Motor | `catch_all` do wasm | Host, chamada aninhada | Quadros | Por estouro |
|---|---|---|---|---|
| V8 (node 24, deno 2.9) | não captura | sim, o wasm continua | índice e offset no módulo | 0,8 a 1,3 ms |
| SpiderMonkey (Firefox) | não captura | sim | índice e offset no módulo, 128 quadros | 11 ms no worker |
| JavaScriptCore (WebKitGTK 2.52) | não captura | sim | só o nome e o índice | 75 a 83 ms |
| wasmtime 48, release | não captura | sim | índice e offset no corpo | 6,6 ms com 16 MiB |

- Nenhum motor deixa o wasm capturar uma trap. O host a captura numa chamada
  aninhada, o wasm de fora continua, e uma chamada normal depois funciona.
  Uma exceção wasm também atravessa o `wasm_try` nos quatro e chega ao
  `try_table` de fora.
- O offset de quem chamou é o da instrução `call` no V8, no Firefox e no
  wasmtime. O V8 e o Firefox dão o offset no módulo, e o wasmtime dá o
  offset no corpo: 0x9a − 0x8d (início do corpo) = 13. O quadro do topo é o
  início do corpo no V8 e no Firefox, e `None` no wasmtime. O `gleam.lines`
  serve aos três.
- O índice da função no V8 não é confiável. O deno 2.9 (V8 15.0) dá
  `wasm-function[0]` para todas. O engine acha a função pelo offset, lendo
  a seção de código.
- O formato do Firefox é `nome@url line 25 > WebAssembly.Module:wasm-function[3]:0xbe`,
  com espaços na url. Ele ignora `Error.stackTraceLimit`. O JavaScriptCore dá
  `nome@wasm-function[3]`, sem offset, também por `Error.captureStackTrace`.
  O Safari não foi testado.
- O custo no navegador vem da profundidade: o JavaScriptCore desce 319 mil
  quadros antes de estourar.
- O wasmtime 48 guarda todos os quadros do backtrace e só depois corta em
  `wasm_backtrace_max_frames` (`runtime/vm/traphandlers/backtrace.rs:89`,
  `runtime/trap.rs:331`). O custo, em ms por estouro de uma função pequena:

  | Pilha | Com backtrace | Sem backtrace |
  |---|---|---|
  | 1 MiB | 0,49 | 0,09 |
  | 16 MiB | 6,6 | 1,5 |
  | 64 MiB | 54 | 11 |
  | 1 GiB | 890 | 320 |

  O contador de hoje custa o mesmo que 16 MiB: um `throw` que atravessa 100
  mil quadros leva 6,4 ms. Um patch no wasmtime, que pararia a caminhada em
  `max_frames`, tiraria esse custo, mas não é necessário.

## Proposta

### No compilador e na stdlib do fork (muda o compilador)

1. O sgleam deixa de ligar `stack_overflow = "fail"`. O modo continua no
   compilador para quem quiser.
2. Um builtin novo, genérico, que só cuida da trap:

   ```gleam
   @external(webassembly, "builtins", "_try")
   fn try_(run: fn() -> a) -> Result(a, Nil)
   ```

   O compilador o trata como o `_catch` (`BuiltinFunction::Catch`,
   `panic.rs:556`), com um ramo em `validate_externals` e outro em
   `function_external`. Ele adiciona o import cru
   `env.wasm_try(f: funcref, x: anyref) -> i32` (`host_import`,
   `host.rs:1120`), como o `gleam:js.function` já passa um `ref.func`
   (`host.rs:1147`). Um external de `"env"` comum não serve, pois não aceita
   uma closure (`analyse.rs:938`). O `"env"` não conta em `imports_host()`,
   então o programa continua no modo WASI e o `_panic` continua imprimindo.
3. O código de `_try` marca a arena, chama o import com uma função `f` do
   módulo e a closure. `f` faz `ref.cast` da closure, a chama e grava o
   resultado numa célula, uma struct com um campo mutável. Se o import
   devolve 1, `_try` volta a arena à marca e o `__stack_pointer` do Rust ao
   valor inicial, e devolve `Error(Nil)`.
4. O `__stack_pointer` só existe depois do `link.rs`, e só se algum builtin
   alcançado o usa (`link.rs:288`, `509-532`). Os builtins nunca chamam o
   código gerado, então, com código Gleam rodando, o ponteiro está sempre no
   valor inicial (1 MiB). Basta uma função que o `link.rs` preenche com
   `i32.const` e `global.set`, ou deixa vazia quando o global não existe.
   Um ponteiro que não volta não corrompe dados, pois a pilha do Rust fica
   antes dos dados. Depois de muitas traps, porém, a pilha do Rust acabaria
   numa trap de memória.
5. Em `gleam/wasm/failure`, em Gleam:

   ```gleam
   pub fn isolate(run: fn() -> a) -> Result(a, Failure) {
     case try_(fn() { catch(run) }) {
       Ok(result) -> result
       Error(Nil) -> Error(stack_overflow())
     }
   }
   ```

   Nenhuma exceção wasm atravessa o host, pois o `catch` de dentro a pega.
   O compilador não sabe nada de falhas. `failure.catch` não muda.
6. A reescrita do `assert` (`asserts.rs`) passa a dar a `check.run` o
   arquivo, a função e a linha do `assert`, que são constantes da
   compilação. A assinatura conferida muda de `fn(fn() -> Nil) -> Nil`
   (`asserts.rs:47`) para
   `fn(String, String, Int, fn() -> Nil) -> Nil`, e `wrap_asserts` passa a
   receber os `LineNumbers`. É o mesmo local que o JS mostra
   (`Error at line 19`), e funciona em qualquer host, inclusive sem offsets.
7. O texto de `failure.gleam` que cita `stack_overflow = "fail"` muda.

### No sgleam

8. `check.run` e `check.run_tests` usam `failure.isolate`. Um estouro num
   `assert` diz `Maximum call stack size exceeded`, como o JS, no local que
   a reescrita deu. Um estouro num teste fora de um `assert` não tem local,
   e `run_tests` mostra o erro sob o nome do teste, sem `at`. É preciso
   conferir o que o JS mostra nesse caso.
9. `run.start` continua com `failure.catch`. Um estouro no `main` chega ao
   host como trap, e o host já mostra o ciclo (C de `WASM.md`). O ramo
   `StackOverflow` de `run.gleam` sai.
10. Todo `assert` do pacote do usuário passa por `check.run`, e a eliminação
    de código morto é estática. Então todo programa com um `assert`, mesmo
    só com `main`, importa `env.wasm_try`. Ele roda no sgleam e no
    simplecode, e não roda num wasmtime puro.
11. O host wasmtime dá `env.wasm_try` como função do host, que chama `f(x)`
    com `Func::call` sobre o `Caller`. Numa `Trap::StackOverflow` ela devolve
    1. Qualquer outro erro volta como está: `proc_exit` (`Exit`), a
    interrupção (`Trap::Interrupt`), outra trap, uma exceção wasm. O
    orçamento de `max_wasm_stack` é o mesmo da chamada de fora. Os quadros
    não são guardados. `check_imports` aceita `env.wasm_try`.
12. `MAX_WASM_STACK` cai de 1 GiB para 16 MiB. Uma recursão de quadros de
    32 bytes chega a cerca de 500 mil chamadas, contra 88 mil no sgleam
    nativo, e um estouro custa 6,6 ms, o mesmo que o contador. O teste
    `a_million_nested_calls_fit_in_the_stack` (`wasmtime.rs:622`) e o
    comentário de `MAX_WASM_STACK` mudam.
13. Um input novo em `cli/tests/inputs`, com um estouro dentro de um
    `assert` e um `assert` depois dele. O `check_todo_panic_stackoverflow`
    usa `check.eq`, que só existe no JS, e não roda no wasm.

### No simplecode (`ENGINE.md`, `src/wasm_host.ts`, `src/worker_channel.ts`)

14. Um padrão novo, genérico: `env.wasm_try(f: funcref, x: anyref) -> i32`.
    Chama `f(x)` e devolve 0. Num estouro de pilha devolve 1. Na ordem:
    - se `exit !== null`, relança sem limpar `exit`. O `proc_exit` compila
      um módulo para o `unreachable`, e perto do limite essa compilação
      estoura com `exit` já marcado (de 1 a 46 quadros antes do limite,
      conforme o motor). O módulo do `unreachable` passa a ser compilado
      uma vez só;
    - um `RangeError` ou `InternalError` de estouro devolve 1;
    - qualquer outra coisa (o Stop, que é um `RuntimeError` de
      `unreachable`, outra trap, uma exceção wasm) é relançada.
15. O `flush()` de `worker_channel.ts:353` zera `outText` e soma 1 a
    `outSent` antes do `workerPost`. Um estouro dentro do `postMessage`, que
    o `check_interrupt` chama nas entradas de função, perde a saída e deixa
    `outSent` à frente para sempre. Hoje o estouro encerra a chamada, e com
    `wasm_try` o programa continua. O `flush()` passa a mudar o estado só
    depois do `workerPost`.
16. `wasmFrames`, que serve à trap do `main`, passa a ler o formato do
    Firefox, com uma regex como
    `^(.*?)@.*:wasm-function\[\d+\]:0x([0-9a-f]+)$`, e o do JavaScriptCore,
    sem offset. O engine acha a função pelo offset, e não pelo índice.
17. Sem offset, o engine mostra só a função. Uma linha poderia sair do mapa
    quando uma função chama a seguinte por um único `call` direto, se o
    `gleam.lines` guardar a função chamada. Uma closure (`call_ref`) não
    deixa essa pista. Fica para depois.

## O que uma trap deixa para trás

Uma trap de pilha só acontece na entrada de uma função, no Cranelift e no V8
(400 traps num experimento com alocações GC grandes antes da chamada, todas
no início da função). Um trecho sem chamadas termina inteiro.

- O topo da arena (`arena.rs`, `TOP`) volta à marca do `_try`, o que cobre
  os `_catch` de dentro que a trap descartou.
- O `__stack_pointer` do Rust volta ao valor inicial (item 4).
- O `RNG` só é gravado depois da chamada a `random_get`, e `next_f64` não
  chama nada. `INT32` e `FLOAT32` só mudam em `_config`.
- As strings, os bit arrays e as constantes são criados no início. Os
  globais das closures são imutáveis. O `Dynamic` da stdlib muda num
  `global.set` só.
- Um import em JS que estoura no meio deixa o próprio estado pela metade
  (item 15). Isso vale com ou sem o contador, mas com `wasm_try` o programa
  continua depois.
- O alocador persistente do passo 5 de `WASM.md` (mundo, bitmaps) precisa
  ficar consistente se uma trap cair no meio de uma chamada.

## Custos e perdas

- Uma ida e volta ao host por `assert` e por teste.
- A profundidade passa a depender do tamanho dos quadros, como no QuickJS.
- No JavaScriptCore a pilha do `main` sai sem as linhas.
- Um programa com `assert` importa `env.wasm_try` (item 10).
- Muda o compilador (itens 2 a 4 e 6), a stdlib do fork (itens 5 e 7) e o
  simplecode (itens 14 a 16).

## Revisão

O revisor do compilador mostrou que um external de `"env"` não aceita uma
closure, e propôs o builtin `_try`, que só cuida da trap, com a falha em
Gleam. Mostrou que todo programa com `assert` passa a importar
`env.wasm_try`, que o ponteiro do Rust só precisa voltar ao valor inicial e
que um ponteiro perdido não corrompe dados. Mostrou também que só a linha
não basta para o local de um `assert`, e que o input citado não roda no
wasm. Ele confirmou que nenhum outro estado fica pela metade e que nada
mais depende do contador.

O revisor dos hosts corrigiu os offsets da tabela, o quadro do topo, o
índice da função no deno, o formato do Firefox e os custos do wasmtime.
Achou o `proc_exit` que um `wasm_try` ingênuo engoliria e o `flush()` do
simplecode que fica pela metade. Mostrou que o host genérico não tem como
entregar quadros ao módulo, então a linha de um `assert` vem da reescrita.
Ele confirmou no wasmtime a chamada aninhada com referências GC, o
`proc_exit`, a interrupção, o orçamento de pilha comum e o store usável
depois da trap.
