# Proposta: mapa de linhas das chamadas no wasm (2026-11-14)

Status: done, 2026-11-14, fork commit 1dc6620a5

Feita em 2026-11-14 (fork `1dc6620a5`), com duas mudanças sobre o texto
abaixo. Com `opt_level`, o compilador deixa a section de fora em vez de
recusar a opção. A section guarda o arquivo, como o `_panic`, e não o
módulo, pois o host já tira o `src/` do caminho, como o `sgleam/run`. A
section custa uns 7 KB num programa de 242 KB com a stdlib (3%).

Pendências B e C de `WASM.md`. O objetivo é que a pilha de um "Stack
overflow" no wasm mostre o que o JS mostra: a função e a linha da chamada
de cada quadro.

```
Stack overflow
  at f (main_stackoverflow_mutual.gleam:6)
  at g (main_stackoverflow_mutual.gleam:10)
  ...
```

Esta proposta cobre o mapa e o seu uso numa trap de pilha (C). O B usa o
mesmo mapa, mas depende de como o host captura a pilha de uma falha do
contador, o que fica para depois.

Dois revisores conferiram a primeira versão contra o código, um do lado do
compilador e outro do wasmtime, com experimentos. As correções deles estão
incorporadas abaixo, e a seção "Revisão" no fim diz o que mudou.

## O que existe hoje

- Numa trap, o erro do wasmtime traz um `WasmBacktrace`
  (`err.downcast_ref::<WasmBacktrace>()`), com a `config()` do sgleam como
  está. Cada quadro tem `func_index()`, que conta as funções importadas,
  `func_name()`, um nome mutilado do name section, e `func_offset()`, que
  conta do início do corpo depois do tamanho em LEB, incluindo as
  declarações dos locais. Não há arquivo nem linha, pois o compilador não
  gera DWARF.
- O offset de um quadro que chamou é o do início da instrução `call`. O
  quadro do topo de uma trap de pilha está no prólogo da função e não tem
  offset (`None`). Em outras traps o offset do topo é impreciso.
- O wasmtime guarda só os 20 quadros mais novos (`Config::
  wasm_backtrace_max_frames`, que se pode mudar). A pilha toda é percorrida
  de qualquer jeito, então mais quadros custam pouco.
- Uma função que entrou por `return_call` não tem quadro. O inlining do
  wasmtime está desligado por padrão, então nenhum quadro some. Se algum
  dia o sgleam ligar o inlining, o mapa deixa de valer.
- O compilador monta o módulo com o walrus. Cada instrução é um par
  `(Instr, InstrLocId)`. Com `ModuleConfig::preserve_code_transform(true)`,
  o walrus guarda o offset de cada instrução com `InstrLocId` não padrão
  (`CodeTransform::instruction_map`) e o intervalo de cada função
  (`function_ranges`), e chama `apply_code_transform` de cada custom
  section antes de `data`.
- `link::emit` emite o módulo do walrus e o reescreve com o `wasm_encoder`,
  trocando os stubs de builtins-wasm pelos corpos delas. Os outros corpos
  são copiados byte a byte, o índice de cada função não muda e as outras
  custom sections são copiadas. O offset dentro do corpo sobrevive.
- O JS mostra uma volta do ciclo que se repete até o fim da pilha, na menor
  rotação, e depois `...` (`first_cycle` e `smallest_rotation` em
  `lib/sgleam/sgleam_ffi.mjs`). São 1, 2 ou 3 quadros nos snapshots, e não
  um número fixo. O `sgleam/run` do wasm hoje mostra um quadro só.

## Proposta

### No compilador

1. Uma opção nova em `[webassembly]`, `call_lines = true`, desligada por
   padrão. O sgleam a liga. Sem ela nada muda. Com `opt_level` ligado, o
   compilador recusa a opção, pois o `wasm-opt` renumera as funções e move
   o código.
2. O walrus é criado com `Module::with_config`, com
   `preserve_code_transform` ligado quando a opção está ligada.
3. Dentro de uma função do programa ou da stdlib (não do runtime, conferido
   por `current_module_name` contra `self.runtime`), todo `call`,
   `call_ref` e `call_indirect` recebe um `InstrLocId` com um número
   sequencial único no `Generator`. Isso inclui as chamadas a funções do
   runtime, como hash, igualdade e `<>`, pois a pilha pode acabar dentro
   delas, e o quadro de quem chamou precisa da linha. Um `return_call` não
   recebe número, pois não deixa quadro.
4. O número aponta para uma entrada de uma tabela de chamadas: a linha da
   expressão que gerou a chamada. Para isso, `expression_call` e
   `function_literal_call` recebem a posição da `TypedExpr::Call`, e a
   linha sai de `source_location`. Uma chamada que não vem de uma
   `TypedExpr::Call` (um operador, por exemplo) usa a posição da expressão
   que o compilador está gerando.
5. `Instructions` ganha `call_at` e `call_ref_at`, que empurram a
   instrução e depois trocam o `InstrLocId` dela
   (`instrs_mut().last_mut()`).
6. Uma tabela de funções, por `FunctionId`, guarda o nome que o usuário vê
   (o nome Gleam, ou `<anonymous>` para uma função anônima, como no JS) e o
   módulo. Ela é preenchida onde cada cópia é gerada, pois uma
   especialização, uma cópia `@direct` e uma instância genérica são
   funções diferentes no wasm.
7. Uma custom section `gleam.lines`, registrada como a `IndexesSection` de
   `link.rs`. No `apply_code_transform` ela guarda o `instruction_map` e
   os `function_ranges`. No `data` ela percorre o que o walrus emitiu, e
   não as tabelas do `Generator`, pois o `gc` do linker remove funções, e
   `get_func_index` de uma função removida dá panic. Para cada chamada:
   - acha a função pelo intervalo (os `function_ranges` estão em ordem de
     `FunctionId`, não de offset);
   - calcula o início do corpo como `range.start + leb_len`, pois o
     intervalo começa no tamanho em LEB; `leb_len` é o `n` em que
     `uleb_size(range.end - range.start - n) == n`;
   - escreve `(índice da função, offset no corpo, linha)`.
   E para cada função com entrada: `(índice, nome, módulo)`. Strings numa
   tabela, números em LEB128.

### No sgleam

8. `failure` em `engine/src/wasmtime.rs` recebe também o `program`. Só numa
   `Trap::StackOverflow` ele procura `gleam.lines`, com o `wasmparser`, que
   já está no grafo de dependências e entra no `engine/Cargo.toml` sem
   crate nova. Uma execução normal não paga nada.
9. A `config()` sobe `wasm_backtrace_max_frames` para 100, pois achar um
   ciclo de período p pede 2p quadros.
10. Para cada quadro: um quadro sem offset é pulado, pois o topo de uma
    trap de pilha não tem offset e o de outras traps é impreciso. Um quadro
    de uma função sem entrada (runtime, adaptadores de closures) é pulado.
    Os outros viram `at nome (arquivo:linha)`, com o arquivo que o usuário
    deu, como o `echo` faz, a partir do módulo.
11. `first_cycle` e `smallest_rotation` são portadas para Rust, e o host
    escreve a volta do ciclo e depois `...`, como o JS.
12. Um snapshot novo com a recursão de muitos argumentos, que chega à trap
    antes do contador, e que deve ficar igual ao do JS.

### Depois (B)

O mesmo mapa serve à pilha de uma falha do contador, se o host capturar o
`WasmBacktrace` no `_panic`, por um import chamado antes de lançar a
exceção. Então os snapshots `run_wasm` de stackoverflow passam a ser iguais
aos do JS. Essa decisão fica fora desta proposta. No navegador, o host JS
leria `new Error().stack`, que dá offsets no módulo, e somaria o início do
corpo de cada função, que ele acha lendo a code section.

## Custos

- Nenhuma instrução a mais quando o programa roda.
- O módulo fica maior pela section, uns 4 a 6 bytes por chamada. É preciso
  medir num programa com a stdlib.
- A compilação faz o walrus montar o `instruction_map`, com uma entrada por
  chamada marcada.

## Revisão

O revisor do compilador confirmou que o walrus chama
`apply_code_transform` antes de `data`, que os passes depois da geração
(`liveness.rs`, o `gc` do linker) mantêm o `InstrLocId` de cada `call`, e
que `link.rs` preserva o offset no corpo e o índice das funções. Ele
corrigiu o cálculo do início do corpo, o `data` que daria panic depois do
`gc`, a chamada que faltava em `function_literal_call`, a tabela de funções
por cópia e o conflito com o `wasm-opt`. Pediu também que a section guarde o
módulo, e não o arquivo.

O revisor do wasmtime confirmou com um experimento que `func_offset()` e o
offset do walrus contam do mesmo ponto, que `func_index()` conta as
importadas e que o offset de quem chamou é o da instrução `call`. Ele
corrigiu o formato da saída, que é o ciclo do JS e não dois quadros fixos,
o tratamento do quadro do topo, o limite de 20 quadros, a leitura da
section só na trap, e a regra que deixava sem número as chamadas ao
runtime. O sgleam usa o wasmtime 48.0.8, e o código do backtrace é igual ao
do 49.
