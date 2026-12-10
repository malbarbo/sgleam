# Embutir o wasmtime no sgleam nativo

Status: reviewed, by three subagents on 2026-11-14

Resposta à Q1 de `plans/003-wasm-sgleam.md`. Este plano troca o executável `wasmtime`
pela crate `wasmtime` no `sgleam wasm` e no `sgleam wasm-test`. O programa
compilado continua o mesmo. O módulo de ambiente `sgleam` (imagens, worlds)
vem depois, num plano próprio, mas as escolhas daqui têm de servir a ele.

Nada aqui muda o compilador nem a stdlib.

Três revisores leram a primeira versão em 2026-11-14 e testaram a API do
wasmtime 48.0.3 num projeto à parte. As correções deles já estão no texto.

## Hoje

- `run_wasmtime` (`cli/src/main.rs`) grava `program.wasm` num diretório
  temporário e roda o executável `wasmtime` com
  `-W gc,function-references,tail-call,exceptions` e
  `-W max-wasm-stack=1073741824`.
- O CLI instala um handler de Ctrl-C que manda SIGINT ao filho. O wasmtime
  morre, mesmo bloqueado lendo stdin, e o sgleam sai com 1 sem mensagem. O
  caminho do wasm não chama `host::init`.
- O código de saída do filho vira o do sgleam. Uma `Trap` sai com 134, com a
  mensagem e o backtrace do wasmtime no stderr. A falta de memória do GC não
  é uma `Trap` e sai com 1.
- Todo erro de execução que o pacote formata (panic, `let assert`, overflow
  de `Int`, o "Stack overflow" do `_stack_limit`) vai para o stdout, como no
  QuickJS (R5).
- A feature `wasmtime` da crate `sgleam` liga os testes que precisam do
  executável. O CI instala o wasmtime mais recente para `make test-wasmtime`.
- O programa importa só sete funções de `wasi_snapshot_preview1`
  (`lib/sgleam/wasi.gleam`): `args_sizes_get`, `args_get`, `random_get`,
  `clock_time_get`, `fd_read`, `fd_write` e `proc_exit`.
- Tempo de um hello world no wasmtime de hoje: 0,01 s com o cache de
  compilação em `~/.cache/wasmtime`, e 0,07 a 0,14 s sem ele.

## Proposta

### Onde fica

Um módulo novo, `engine/src/wasmtime.rs`, só fora do `wasm32`. Ele fica no
engine porque o módulo `sgleam` do próximo plano precisa do `Host`, que é
`pub(crate)`. O nome não colide com a crate: na edição 2024, `use wasmtime::`
dentro do módulo resolve para a crate externa, e o `quickjs.rs` já segue o
mesmo padrão. A dependência é só de `cfg(not(target_arch = "wasm32"))`, então
o clippy do `wasm32` no `make check` não a vê.

O CLI chama `engine::wasmtime::run(program: &[u8], args: &[String])`, que
devolve `Result<i32, SgleamError>`. O `i32` é o código do `proc_exit`, ou 0.
O CLI sai com ele.

### Dependências

- `wasmtime` 48 com `default-features = false` e as features `cranelift`,
  `gc`, `gc-drc` e `runtime`. O `cranelift` liga o `std`. As exceções só
  precisam do `gc`.
- Sem `wasmtime-wasi`. A feature `p1` dela liga `component-model`, `async`
  e um runtime do tokio, soma uns 2,2 MB, e o `add_to_linker_sync` pede que
  os dados do `Store` sejam `Send`, o que o `Host` não é. O sgleam escreve as
  sete funções com `Linker::func_wrap`. São poucas linhas, e o próximo plano
  já vai escrever as funções do módulo `sgleam` do mesmo jeito.
- A feature `parallel-compilation` entra se a medição do passo 1 mostrar
  ganho. No wasmtime de hoje ela corta o tempo de compilação pela metade.
- Medido num projeto à parte (x86_64, release, lto, sem símbolos): o
  wasmtime com essas features soma 8,7 MB ao binário. Uma compilação limpa
  em release leva quase 4 minutos a mais.

### As funções WASI

- `args_sizes_get` e `args_get` dão `program.wasm` como `argv[0]`, seguido
  dos argumentos do usuário, como hoje.
- `random_get` usa a mesma fonte de aleatoriedade que o host nativo já usa
  para a semente.
- `clock_time_get` atende o relógio de tempo real e o monotônico.
- `fd_read` lê só o fd 0, e `fd_write` escreve só nos fd 1 e 2. Outro fd
  devolve `EBADF`. O `fd_write` escreve direto, sem buffer, como hoje.
- `proc_exit(n)` termina a chamada com um erro próprio do runner, que leva
  `n`. O `run` devolve `Ok(n)`. Um `n` fora de `0..=255` vira 1. O launcher
  só usa 0 e 1.
- A memória do programa é a exportada `memory`, como para o wasmtime de hoje.

### A pilha

- `max_wasm_stack` de 1 GiB, como hoje, e `async_stack_size` um pouco
  acima. O `Engine::new` recusa um `max_wasm_stack` maior que o
  `async_stack_size` mesmo sem `async`. O valor só é reservado numa chamada
  assíncrona, que o sgleam não faz.
- No modo síncrono o wasm usa a pilha da thread que chama. O programa roda
  na thread principal, porque o macOS só abre janela nela (comentário em
  `main()`), e os worlds do próximo plano vão abrir janelas a partir do wasm.
  A chamada fica dentro de `stacker::grow(1 GiB + margem, ...)`, como o
  QuickJS já faz em `quickjs.rs`.
- Um revisor desaconselhou chamar o wasm dentro do `stacker::grow`, porque o
  limite da pilha do wasm vem da pilha da thread. O wasmtime calcula o
  limite a partir do ponteiro de pilha na entrada, e no `stacker::grow` esse
  ponteiro está no segmento novo, de mais de 1 GiB. O passo 1 testa isso com
  1.000.000 de chamadas e com uma recursão infinita, que tem de dar
  `Trap::StackOverflow`, e não um crash. Se falhar, a alternativa é uma
  fibra do próprio wasmtime (`call_async` com um executor trivial), também na
  thread principal.
- No Windows o `stacker` usa uma fibra. É um risco a conferir no CI.

### A interrupção

- O runner chama `host::init()`, como o QuickJS, e o handler de Ctrl-C do
  engine passa a valer no wasm. O handler do CLI sai.
- O `host` não conhece o `Engine` do wasmtime. Enquanto o programa roda, uma
  thread do runner verifica `check_interrupt()` a cada 10 ms e chama
  `Engine::increment_epoch`. O `Store` tem prazo de 1 *epoch*, e o callback
  do prazo devolve `UpdateDeadline::Interrupt` quando `check_interrupt()` é
  verdadeiro, ou `Continue(1)` no caso contrário. Como o callback roda a cada
  10 ms, um Ctrl-C que chega durante a compilação também para o programa na
  primeira verificação.
- O *epoch* só é visto dentro do código wasm. Um programa bloqueado em
  `fd_read` não volta sem uma linha ou um EOF. Hoje o SIGINT mata o
  wasmtime, então isso seria uma regressão. A mesma thread resolve: se o
  programa não parar até 200 ms depois do Ctrl-C, ela mostra o erro
  `SgleamError::Interrupted` com o `show_error` de sempre e chama
  `std::process::exit(1)`.
- O sgleam passa a mostrar "Interrupted." no Ctrl-C do wasm, como no
  QuickJS. Hoje o wasm não mostra nada. É uma mudança deliberada.
- O `sgleam run` do QuickJS tem o mesmo problema com o stdin (um Ctrl-C
  durante uma leitura não para o programa). Isso fica fora deste plano e vai
  como pendência para o `TODO.md`.

### O resultado

O runner separa o erro da chamada pelo tipo:

- **O erro do `proc_exit`:** `Ok(n)`.
- **`Trap::Interrupt`:** `Err(SgleamError::Interrupted)`.
- **`Trap::StackOverflow`:** "Stack overflow". O `_stack_limit` pega quase
  todos os casos antes, e então a mensagem é a do pacote.
- **`GcHeapOutOfMemory` e `Trap::AllocationTooLarge`:** "Out of memory".
  Não existe `Trap::OutOfMemory`.
- **As outras `Trap`** (`NullReference`, `ArrayOutOfBounds`, `CastFailure`,
  `UnreachableCodeReached` e o resto): "WebAssembly trap: " seguido da
  descrição do wasmtime. Elas indicam um defeito do compilador ou da stdlib,
  como o `ArrayOutOfBounds` de uma string dobrada 40 vezes.
- **`ThrownException`**, uma exceção que nenhum `catch` pegou: "Uncaught
  WebAssembly exception". O `sgleam/run.start` captura as falhas do
  programa, então isso também indica um defeito.

Essas mensagens vão para o stdout, como os outros erros de execução (R5). A
cor passa por `color_stdout`. Depois da mensagem o `run` devolve
`Err(SgleamError::UserProgramFailed)`, que sai com 1 sem mostrar mais nada,
como o QuickJS.

A mensagem não leva a pilha de chamadas. O backtrace do wasmtime às vezes
tem os nomes das funções do aluno, mas o *name section* também dá nomes
errados (`float`, R12). Mostrar `  at f (arquivo.gleam)` a partir do
`WasmBacktrace` fica para um commit próprio, depois de os nomes estarem
certos.

Na compilação e na instanciação:

- **Um import que o sgleam não fornece** é um erro do usuário. Um
  `@external(webassembly, "foo", "bar")` do aluno chega aqui. A mensagem diz
  o módulo e o nome do import.
- **Qualquer outra falha** é um defeito do sgleam e sai como
  `SgleamError::Other`.

### O CLI

O `run_wasmtime`, o `WASMTIME`, o `INTERRUPTED`, o
`stop_wasmtime_on_interrupt`, o diretório temporário e a mensagem
"wasmtime was not found" saem. `ctrlc` e `tempfile` saem das dependências do
CLI (o `tempfile` fica nas de desenvolvimento), e os imports de `AtomicBool`
e `AtomicU32` também saem.

### Os testes

- **No engine:** testes do runner sobre módulos escritos à mão, com a crate
  `wat` só como dependência de desenvolvimento. Cobrem `proc_exit`, uma
  trap, um import que falta e o estouro de pilha. O stdout do runner fica
  injetável, para o teste ver o que foi escrito.
- **Na troca do CLI:** `wasm_without_wasmtime` sai.
  `wasmtime_interrupt_removes_the_program` vira
  `wasm_interrupt_stops_the_program`. O programa escreve uma linha, o teste a
  lê e manda SIGINT, e então confere o código 1 e "Interrupted.". Um segundo
  teste faz o mesmo com o programa lendo stdin.
- **Os snapshots `run_wasm` e `test_wasm`** passam a rodar em todo
  `cargo test`. São uns 45 programas, e o cranelift sem otimização levou de
  2 a 12 s por programa. Por isso `[profile.dev.package]` liga `opt-level =
  3` para `cranelift-codegen`, `regalloc2`, `wasmtime` e
  `wasmtime-internal-*`, antes de os testes virarem padrão.
- **O código de saída nos snapshots** (R17) é uma mudança em todos os
  snapshots e fica para um commit próprio, fora deste plano.

## Custos e riscos

- **O binário:** 8,7 MB a mais. Uma feature da crate `sgleam`, ligada por
  padrão, pode deixar um build sem o backend se isso pesar.
- **O tempo por execução:** sem cache, entre 0,1 e 0,25 s a mais num build
  release, contra 0,01 s do wasmtime de hoje com cache. Se incomodar, um
  cache em disco do módulo compilado vem depois.
- **O tempo de build:** quase 4 minutos a mais numa compilação limpa em
  release, e o relink com lto também fica mais lento.
- **Os alvos:** o cranelift tem backend nativo para os cinco alvos do
  release. O musl não está na lista de primeira linha do wasmtime, e uma
  pilha de 1 GiB falha com `vm.overcommit_memory=2`. Os dois se conferem no
  CI.
- **O `make release` e o `release-small`** tiram o `.eh_frame` com
  `objcopy` e usam `-no-pie`. O passo 1 confere uma trap e uma interrupção
  nesses binários, e não só no `cargo build --release`.
- **Os sinais:** o wasmtime instala handlers de SIGSEGV, SIGILL, SIGFPE e
  SIGBUS e repassa aos anteriores o que não vem do wasm. O `ctrlc` usa o
  SIGINT e o `stacker` não instala handler. Os revisores não acharam
  conflito.

## Ordem dos commits

1. `engine: add a wasmtime runner for the webassembly backend`, com o
   módulo, as sete funções WASI, a pilha, a separação dos erros e os testes
   do engine. A mensagem traz o tamanho do binário e os tempos medidos, em
   debug e em release.
2. `engine: stop the wasmtime runner on an interrupt`, com a thread do
   *epoch*, a saída depois de 200 ms e um teste do engine.
3. `all: build cranelift with optimizations in the dev profile`.
4. `cli: run wasm and wasm-test on the embedded wasmtime`, que troca o
   `run_wasmtime`, apaga o código do processo externo e as dependências
   dele, apaga `wasm_without_wasmtime` e reescreve o teste da interrupção.
5. `all: remove the wasmtime feature of the sgleam crate`, que também apaga
   o `test-wasmtime` do `Makefile`, a instalação do wasmtime no CI, o
   `#[cfg(feature = "wasmtime")]` do `cli/build.rs` e as menções no
   `AGENTS.md`, no `WASM.md` e no comentário de `cli/tests/integration.rs`.
6. `docs: note in TODO.md that Ctrl-C does not stop a read of stdin`, a
   pendência do QuickJS.

Cada commit compila e passa no `make check` e no `make test-rs` sozinho. Os
commits 1 e 2 não mudam nada que o usuário vê, e o 4 só entra com a
interrupção pronta.

## Fora deste plano

- O módulo de ambiente `sgleam` (R13, R15, R16), Q2 e C3.
- O fd 1 através do `Host` para os worlds (R15).
- `--players`, `-d` e o `sgleam server` no `sgleam wasm` (R18).
- A pilha de chamadas na mensagem de uma trap.
- O código de saída nos snapshots (R17).
- O Ctrl-C durante uma leitura de stdin no QuickJS.
- Os resíduos 12 e 15 da revisão, que são do compilador e da stdlib.
