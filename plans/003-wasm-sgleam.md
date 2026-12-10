# O pacote sgleam no alvo WebAssembly

Status: reviewed, by three subagents (compiler, needs, simplicity)

Proposta, revista por três revisores (compilador, necessidades, simplicidade).
Nada foi implementado.

O pacote `sgleam` (`lib/sgleam/*.gleam`) continua com a implementação
JavaScript e ganha uma implementação WebAssembly. Cada `@external` de
JavaScript ganha ao lado um `@external(webassembly, ...)` ou um corpo em
Gleam. O documento lista o que o pacote precisa no WebAssembly e, para cada
necessidade, a camada que a resolve.

## Princípio

Cada item é marcado com a camada que muda:

- **[compilador]**: o fork do Gleam, incluindo `builtins-wasm` e o runtime
  em Gleam que vêm dentro dele;
- **[stdlib]**: o fork do stdlib;
- **[pacote]**: `lib/sgleam/*.gleam`;
- **[CLI]**: o sgleam em Rust (`engine/`, `cli/`), que gera o launcher e roda
  o programa;
- **[host]**: quem instancia o `.wasm` e fornece o módulo de ambiente
  `sgleam`.

Regras para o compilador:

1. Só recursos genéricos. Nada no compilador cita `sgleam`.
2. Só valores Gleam atravessam o recurso. Endereços, tamanhos, buffers e
   codificações ficam no pacote, com `gleam/wasm/memory`.
3. Sem configuração, o programa compila, roda e se comporta como hoje.
4. A configuração fica no `[webassembly]` do `gleam.toml` do pacote raiz,
   que é o único que a geração do programa enxerga
   (`build/project_compiler.rs:655`). O sgleam escreve `lib/sgleam` dentro do
   pacote do usuário (`engine/src/lib.rs:36`) e monta essa configuração em
   `engine/src/gleam.rs`. O compilador valida a configuração uma vez, no
   início da geração, com um erro que aponta para o `gleam.toml`.

## O que já existe

- **[compilador, feito]** Imports do ambiente: números, `Bool`, `String`
  como parâmetro, `Nil` como resultado.
- **[stdlib, feito]** `gleam/wasm` e `gleam/wasm/memory`.
- **[compilador, já existente]** Ganchos por tipo no backend wasm:
  `Hooks { equal, hash, inspect }` (`webassembly/runtime.rs:64`),
  `type_hooks` (`webassembly.rs:1561`) e `code_repr_hook`. Hoje só o runtime
  os usa.
- **[compilador, já existente]** O caminho do host JS (os externals `.mjs` e
  `.js`, o `gleam:js`). Serve a quem roda o wasm num host JS e chama APIs JS
  passando valores Gleam. Fica no compilador, e o sgleam não o usa. O
  problema dele é de desenho: todo tipo sem construtores fora do stdlib vira
  `externref` (`webassembly.rs:1400`), e `type_hooks`
  manda `==`, `hash` e `inspect` desse tipo para os ganchos de `JsValue`, que
  importam `gleam:js`. Ou seja, "tipo externo" e "valor JS" viraram a mesma
  coisa. Hoje isso não afeta um programa WASI, porque os imports do ambiente
  recusam esse tipo, e um valor dele só nasce de um `.mjs` (testado). O C3
  separa as duas coisas.
- **[compilador, só JS, específico do sgleam]**
  - `sgleam/check` recebe os argumentos como thunks e o local da chamada, e
    uma referência sem chamada recebe o local da referência;
  - o gancho `gleam_echo_location` muda o caminho que o `echo` mostra;
  - o gancho `gleam_inspect` muda o texto de um tipo.
- **[CLI, já existente]**
  - O `sgleam wasm` gera o launcher `sgleam/launcher` só para um `smain`. Um
    `main` roda sem ele.
  - O stdin, os argumentos, a semente e a hora vão embutidos no código do
    launcher.
  - O programa roda com o executável `wasmtime`, sem os argumentos do
    programa.

## As necessidades

| # | Necessidade | No JS hoje | No wasm | Camada |
|---|---|---|---|---|
| R1 | `math` | `Math.*` | funções `Float -> Float` do stdlib sobre `libm` | C5 [compilador], [stdlib] |
| R2 | `random_step` | FFI | o corpo Gleam que já existe | nada |
| R3 | Chamar `main` ou `smain` e mostrar o resultado | `try_main` | o launcher para todo ponto de entrada; escolhe a forma de mostrar pelo tipo estático | [CLI] |
| R4 | stdin, argumentos, semente, hora | `sgleam.*` | WASI (`fd_read`, `args_get`, `random_get`, `clock_time_get`) com `gleam/wasm/memory` | [pacote], [CLI] passa os argumentos |
| R5 | Erros no formato do sgleam, **no stdout**; continuar depois de um erro num teste ou num check | `try`/`catch`, `show_error` | `failure.catch`, formatação em Gleam | C1, [pacote] |
| R6 | `echo` com o caminho do usuário, sem cor, no stdout | gancho; o QuickJS usa `console.log` | função configurada | C2 |
| R7 | Texto próprio: `color.red`, `//world` | gancho `gleam_inspect` | o printer do pacote, com `view` | C2, C8 |
| R8 | `check.eq`, `same`, `true`, `false`, `approx`: local e argumentos atrasados, também como valor | caso especial no backend JS | chamadas com local | C4 |
| R9 | Rodar os `_examples` em ordem alfabética, com o rótulo `módulo.gleam`, o recuo de 4 espaços nas falhas, a linha de resumo, e nada quando não há exemplos | o engine lista os exports | o launcher lista estaticamente; runner em Gleam | [CLI], [pacote] |
| R10 | Contadores dos testes e o teste corrente | `globalThis.successes`, `running` | estado mutável global | C6 |
| R11 | `Int` grande: o JS usa `BigInt` salvo com `-n` | `__sgleam_bigint` | o wasm só tem `I32` e `I64`; `fact(25)` estoura | C9 |
| R12 | Estouro de pilha: dentro de um check conta como erro e o teste segue; o trace mostra nome e linha | QuickJS e source maps | uma trap derruba a instância; os nomes do *name section* estão errados (`float`, `__float128`) | C7, [host] |
| R13 | Imagens: `image_to_svg`, `same_pixels`, `text_metrics`, `load_image`, `path_box`, `show_image`, `print_image`, `prints_images`, `draw_svg` | Rust via `sgleam.*` | módulo de ambiente `sgleam` | [host], [pacote] |
| R14 | Imagem numa falha de check: o JS desenha (`is_image` em tempo de execução) | FFI | o pacote, ao formatar o `Failure`, reconhece a imagem pelo tipo que `view` dá | C1, C8 |
| R15 | Worlds: `wait_event`, `sleep`, `elapsed_ms`, `open_mworld`, `show_player_image`, `close_display`; o stdout passa pelo `Host` para não estragar o quadro do terminal | Rust via `sgleam.*` | módulo `sgleam`; o host embutido intercepta o fd 1 | [host], [pacote] |
| R16 | Uma função do host que falha (`show_image`, `same_pixels`, ...) vira erro do programa | exceção JS | o import devolve um status, e o pacote faz `panic` | [pacote] |
| R17 | Códigos de saída: 1 para erro e testes que falham; "Interrupted." no Ctrl-C | `error.rs` | uma trap sai com 134 no wasmtime | [host]; os testes de integração passam a conferir o código |
| R18 | Comandos e opções: modo de teste, `-d`, `--players`, `-n`, `sgleam server` (sessão nos fd 3 e 4) | CLI | o `sgleam wasm` não tem nenhum deles | [CLI], [host] |
| R19 | REPL | QuickJS | fora do escopo | — |

## Mudanças no compilador

### C1. Capturar uma falha

Uma falha é um `panic`, um `todo`, um `let assert` que não casa ou um
`assert` falso. Os quatro chamam a função gerada `_panic`. Com C7 e C9, um
estouro de pilha ou de `Int` também é uma falha.

**Hoje.** No WASI, `_panic` imprime no stderr e chama `proc_exit(1)`. Num
host JS, lança o `Error` do alvo JS. Nenhum código Gleam continua depois de
uma falha, e os detalhes (valores, operandos) só são montados para o host
JS.

**Proposta [compilador].** Uma opção explícita:

```toml
[webassembly]
failure = "exception"   # o padrão é "exit", o comportamento de hoje
```

- Com `"exception"`, o compilador declara uma tag de exceção do wasm, e
  `_panic` sempre lança a tag. Não há estado global para saber se alguém
  vai capturar.
- O `_start` gerado chama `main` dentro de um `catch` que faz o que `_panic`
  faz hoje: imprime e sai com 1. Um programa que só usa `main` mostra a
  mesma mensagem de hoje.
- Uma falha não capturada que sai por outra função exportada chega ao host
  como exceção do wasm, sem a mensagem do Gleam (o wasmtime mostra "thrown
  Wasm exception"). Quem liga a opção e exporta outras funções põe o próprio
  `catch` nelas. O sgleam põe o `catch` no launcher, e formata a falha no
  formato dele.
- Depois de uma falha que escapa sem `catch`, a instância não serve mais:
  a profundidade do C7 e o arena não voltam ao valor anterior. O host deve
  descartá-la. O compilador não envolve os exports.
- `catch` guarda a marca do arena (`_arena_mark`) na entrada
  e a libera (`_arena_release`) quando captura. Várias funções do runtime
  e `memory.scope` usam o arena entre a marca e a liberação, e uma falha no
  meio deixaria a memória presa.
- Com o contador de profundidade do C7, `catch` também guarda a
  profundidade na entrada e a restaura quando captura, porque a exceção
  pula as subtrações das funções que atravessa.
- `catch` captura só a tag do compilador. Uma exceção de outra tag segue
  adiante (`catch_all_ref` e `throw_ref`), também liberando o arena.
- Uma falha dentro de `catch` dentro de outro `catch` vai para o mais
  interno. Uma falha numa função chamada por `run`, em qualquer
  profundidade, vai para o `catch` ativo mais próximo na pilha.
- Os detalhes passam a ser montados com `"exception"` em qualquer host (hoje
  só no host JS, `panic.rs:146`). Cada expressão leva também o seu
  código-fonte e se ela é um literal. O gerador hoje só recebe os números das
  linhas de cada módulo, e passa a receber também o fonte.
- O `wasm-opt` recebe `--enable-exception-handling` (`codegen.rs:484`).
- **Os quadros.** Com `"exception"`, cada função que pode falhar atualiza um
  local com a linha antes de cada chamada, e o corpo fica num `try_table`.
  Quando a exceção passa, a função acrescenta um quadro `{função, linha}` ao
  `Failure` e relança com `throw_ref`, como no spython
  (`plano-backend-wasmgc.md`). O `throw_ref` relança a mesma exceção, então
  a lista de quadros fica num campo mutável do payload (testado no wasmtime
  e no node). O quadro é montado ali mesmo, com `struct.new`, sem chamar
  outra função. Uma chamada em cauda não deixa quadro, como não deixa na
  pilha: um `return_call` dentro de um `try_table` é válido e descarta o
  `try_table` (testado no wasmtime, no V8 e depois do `wasm-opt -O2`). Num estouro de pilha
  (C7), os quadros são a cadeia inteira, e o pacote extrai dela o ciclo da
  recursão que o sgleam mostra hoje no JS. Sem `"exception"`, nada disso é
  gerado.
- **Custo medido** num `.wasm` escrito à mão, `fib(35)` recursivo, em ns por
  chamada:

  | | base | contador (C7) | quadros | os dois |
  |---|---|---|---|---|
  | node 24 | 2,01 | 3,31 | 1,87 | 3,28 |
  | deno 2.9 | 1,35 | 3,16 | 1,54 | 3,37 |
  | wasmtime 48 | 3,52 | 4,59 | 4,35 | 5,83 |

  No V8 o `try_table` é quase de graça. O custo maior é o contador do C7.
  `fib` é o pior caso, porque quase não faz nada além de chamar.
- Usar `failure.catch` sem `failure = "exception"` é erro de compilação:
  "`gleam/wasm/failure.catch` needs `failure = "exception"` in
  `[webassembly]`". O teste é por alcançabilidade, porque o módulo da stdlib
  sempre se refere à função interna. Apontar o erro para a chamada do
  usuário, e não para a stdlib, exige trabalho extra.
- Uma trap (estouro de pilha, falta de memória) não é uma exceção, e
  `catch` não a captura. Veja C7.
- Os motores precisam do exception handling com `exnref`: o wasmtime 48 (o
  sgleam já liga `exceptions`), V8 recente, Firefox 131 e Safari 18.4. Os
  testes do fork passam a ligar `-W exceptions=y`.

**Proposta [stdlib], além do módulo novo.** A documentação de
`memory.scope` diz que um panic dentro de `f` mantém a memória tomada. Com
`catch`, a memória volta ao ponto da entrada de `catch`. Um endereço tomado
dentro de `run` e guardado fora dele (no estado global do C6, por exemplo)
fica inválido depois de uma falha capturada.

**Proposta [stdlib].** O módulo `gleam/wasm/failure`. A função `catch` é
escrita em Gleam sobre uma função interna do runtime, que devolve os campos
crus. O formato desses campos é um acordo interno entre o compilador e a
stdlib, e o pacote só vê os tipos abaixo.

```gleam
pub type Failure {
  Failure(
    kind: Kind,
    file: String,
    module: String,
    function: String,
    line: Int,
    message: Option(String),
    frames: List(Frame),
  )
}

/// A call that the failure went through, the innermost first.
pub type Frame {
  Frame(file: String, module: String, function: String, line: Int)
}

pub type Kind {
  Panic
  Todo
  LetAssert(pattern: String, value: Evaluated(Dynamic))
  Assert(code: String, assertion: Assertion)
  /// With `int_overflow = "fail"` (C9).
  IntOverflow
  /// With `stack_overflow = "fail"` (C7).
  StackOverflow
}

pub type Assertion {
  Equal(left: Evaluated(Dynamic), right: Evaluated(Dynamic))
  NotEqual(left: Evaluated(Dynamic), right: Evaluated(Dynamic))
  IntComparison(
    operator: Comparison,
    left: Evaluated(Int),
    right: Evaluated(Int),
  )
  FloatComparison(
    operator: Comparison,
    left: Evaluated(Float),
    right: Evaluated(Float),
  )
  And(left: Code, right: Code, false_side: Side)
  Or(left: Code, right: Code)
  FunctionCall(arguments: List(Evaluated(Dynamic)))
  Expression
}

pub type Code {
  Code(text: String, literal: Bool)
}

pub type Evaluated(a) {
  Evaluated(code: Code, value: a)
}

pub type Comparison {
  LessThan
  LessThanOrEqual
  GreaterThan
  GreaterThanOrEqual
}

pub type Side {
  Left
  Right
}

/// The message of the JavaScript target for a failure without one.
pub fn default_message(kind: Kind) -> String

pub fn catch(run: fn() -> a) -> Result(a, Failure)
```

- `message` é `None` quando o programa não deu mensagem. `default_message`
  dá o texto padrão do alvo JS, para que todo pacote mostre o mesmo. Para
  `IntOverflow` e `StackOverflow`, que o JS não tem, o texto é "Integer
  overflow." e "Stack overflow.".
- `file` é relativo à raiz do pacote (`src/a.gleam`), sem nada da máquina
  que compilou.
- `function` é a função de topo que contém a falha. Uma falha dentro de uma
  `fn` anônima em `f` diz `f`, como no JS.
- `line` é a linha onde a expressão começa. Num `assert` de várias linhas, é
  a linha do `assert`.
- `Assert.code` é a expressão inteira, sem o `assert` e sem o `as`.
- `LetAssert.pattern` é o código do padrão, e `value` é a expressão do lado
  direito com o valor que não casou.
- `And` e `Or` só guardam o código dos lados (com `literal`, para
  `assert True && f(x)`), porque os valores decorrem da falha. `a || b` falha só com os dois `False`. `a && b` falha com `a`
  `False` e `b` sem avaliar (`Left`), ou com `a` `True` e `b` `False`
  (`Right`).
- `Expression` não tem valor, porque é sempre `False`. `assert False` também
  cai aqui.
- O `Dynamic` do wasm guarda um `UtfCodepoint` como `Int` e um `StringTree`
  como `String`, então o texto difere nesses dois tipos.

**Mensagens que o sgleam montaria.** O formato fica para depois. Estes
exemplos mostram que as informações bastam.

```
assert soma(1, 2) == 4            Error at a.gleam (soma_examples:7)
                                    Assertion failed.
                                    assert soma(1, 2) == 4
                                      soma(1, 2) = 3

assert par(n) && n > 0  (n = 3)   Error at a.gleam (f:2)
                                    Assertion failed.
                                    assert par(n) && n > 0
                                      par(n) = False
                                      n > 0 was not evaluated

assert list.contains(nomes, "ana")
                                  Error at a.gleam (f:8)
                                    Assertion failed.
                                    assert list.contains(nomes, "ana")
                                      nomes = ["bia", "caio"]

let assert Ok(n) = int.parse(texto)
                                  Error at a.gleam (f:4)
                                    Pattern match failed, no pattern matched the value.
                                    let assert Ok(n) = int.parse(texto)
                                      int.parse(texto) = Error(Nil)
```

**Limitação.** Como no JS, só os lados do operador de cima têm valor. Em
`assert vazia(l) || tamanho(l) > 10`, o valor de `tamanho(l)` não aparece.

**Fora do escopo agora (Q4).** O mesmo `catch` no alvo JS.

### C2. `echo` chama uma função do pacote

**Hoje.** O compilador escreve `\e[90msrc/a.gleam:6\e[39m` e o valor no
stderr, sempre com cor. O sgleam com JS escreve `a.gleam:6` e o valor no
stdout, sem cor (snapshots de `echo_float.gleam`). O pacote não muda nada
disso, porque o código do `echo` é gerado inteiro.

**Proposta [compilador].** O `echo` entrega o valor, como `Dynamic`, a uma
função do pacote. A notação imita a do `@external`, que identifica uma
função pelo módulo e pelo nome:

```toml
[webassembly]
echo = { module = "sgleam/debug", function = "print_echo" }
```

```gleam
pub fn print_echo(
  file: String,
  line: Int,
  message: Option(String),
  value: Dynamic,
) -> Nil
```

- O compilador confere a assinatura e dá erro de compilação se ela não
  bater.
- `echo` é palavra reservada e não serve como nome de módulo nem de função
  (testado: "This is a reserved word").
- Com o valor em `Dynamic` e a reflexão de C8, o printer do pacote também
  decide o texto de cada tipo, em qualquer profundidade.
- Sem a configuração, nada muda.

**`string.inspect` também [compilador].** Com a mesma notação:

```toml
[webassembly]
inspect = { module = "sgleam/debug", function = "inspect" }
```

```gleam
pub fn inspect(value: Dynamic) -> String
```

- `string.inspect(x)`, em qualquer pacote do programa, passa a chamar
  `inspect(dynamic(x))`. Com C8, criar o `Dynamic` custa O(1).
- Sem `echo` configurado, o `echo` padrão usa esse `inspect` para o texto do
  valor.
- O runtime continua usando o próprio `inspect` por dentro, por exemplo
  para as chaves de um dict. Quem quer recursão com os casos especiais usa
  `view`.
- [stdlib] Um printer padrão que nunca chama a função configurada, para o
  printer do pacote usar nos casos que não trata. Sem ele, um printer que
  chamasse `string.inspect` como último caso entraria em recursão infinita.

**Uso no sgleam [pacote].** A função troca `src/a.gleam` pelo caminho do
usuário, que o launcher conhece, decide a cor e escreve no stdout.

### C3. Igualdade e hash por tipo

**Hoje.** Os ganchos `equal`, `hash` e `inspect` existem, mas só o runtime os
define. O texto de um tipo deixa de ser assunto deste item, porque o printer
do C2 com o `view` do C8 já o decide.

**Proposta [compilador].** Uma tabela por tipo, lida por `type_hooks`, só
para `equal` e `hash`. O gancho genérico já é monomorfizado por
`function_hook`. As funções ficam no módulo do tipo, para não criar ciclo de
import.

```toml
[[webassembly.types]]
module = "sgleam/image"
type = "Image"
equal = "equal"
hash = "hash"
```

```gleam
pub fn equal(a: Image, b: Image) -> Bool
pub fn hash(image: Image) -> Int
```

O compilador confere as assinaturas. As duas precisam ser coerentes entre
si, e isso fica a cargo do pacote. Como toda configuração, a tabela vale
para todos os pacotes e fica no `gleam.toml` do pacote raiz, que o sgleam
[CLI] gera.

**O tipo sem construtores [compilador].** Hoje ele é sempre um valor JS: os ganchos
vêm de `JsValue` e importam `gleam:js`. Proposta: ele é uma referência
opaca do host, de qualquer host, e os ganchos vêm da tabela acima. O desvio
para `JsValue` fica só para os tipos usados nas assinaturas de externals
`.mjs`. O critério tem que ser pelo tipo, porque `type_hooks` escolhe os
ganchos pelo tipo estático, e nada no valor diz de onde ele veio. Sem gancho, `==` ou
`hash` dá um panic que nomeia o tipo. A outra opção é um erro de compilação,
mas ele apontaria para dentro do stdlib (`dict.insert`, `list.contains`). O
`view` do C8 dá `External(type_)`, e o printer decide o texto. O `inspect`
do runtime, sem printer, mostra `//external(módulo.Tipo)`.

**Os imports [compilador].** `is_environment_param` e `is_environment_result` passam a
aceitar um tipo sem construtores, que vira `externref`. Não há atributo novo
no tipo.

**Uso no sgleam [pacote].** Só se as imagens forem valores do host (Q2 com
`plans/001-image.md`), e então para `Image` e `Loaded`: `equal` e `hash` são funções
do pacote que chamam o host.

### C4. Cada `assert` numa função

**A necessidade.** Num teste com vários `assert`, o primeiro que falha
interrompe os outros. Um `panic` ao calcular a expressão de um `assert` (em
`soma(1, 2)`) também interrompe o teste inteiro. A lib não consegue
continuar sozinha.

**Hoje, só no JS.** O compilador reconhece `sgleam/check` pelo nome, passa
os argumentos como thunks e acrescenta o local. Esta proposta não usa isso.

**Proposta [compilador].** Uma opção:

```toml
[webassembly]
assert = { module = "sgleam/check", function = "run" }
```

```gleam
pub fn run(assertion: fn() -> Nil) -> Nil
```

Com ela, o compilador troca cada `assert soma(1, 2) == 3` por
`check.run(fn() { assert soma(1, 2) == 3 })`. Dentro da função, o `assert`
se comporta como sempre e lança o `Failure` do C1 se falhar. O compilador
confere a assinatura. Sem a opção, nada muda.

- **Quais `assert`s.** Só os dos módulos do pacote raiz, menos o módulo da
  função configurada. Um `assert` nesse módulo, ou em algo que `run` chama,
  chamaria `run` de novo sem fim. Os `assert`s da stdlib e das dependências
  não são testes do usuário.
- **Exige o C1.** `assert = ...` sem `failure = "exception"` é erro de
  compilação, com uma mensagem que diz a causa.
- **Onde a troca acontece.** Numa cópia do `TypedModule`, reescrita antes
  de `Generator::new` (`webassembly.rs:346`). A cópia precisa viver tanto
  quanto o gerador, que a empresta. Cada módulo compila a partir dos seus
  imports, então a reescrita acrescenta o import do módulo configurado, e
  esse módulo entra no build mesmo que o usuário não o importe. A `fn` nova
  precisa de um `SrcSpan` único, porque o nome da closure vem da posição.
  O `assert` de dentro mantém as posições originais, então a linha, o
  código e o campo `function` do `Failure` (a função de topo) não mudam.
- **O `assert` só aparece como instrução** (`Statement::Assert`), nunca
  dentro de uma expressão, numa constante ou numa guarda. A troca por uma
  chamada é sempre bem definida. A mensagem `as` continua sendo calculada
  só na falha.
- **Só o `assert`.** Um `let assert`, `panic` ou `todo` fora de um `assert`
  encerra só aquela função de exemplos, capturado pelo `catch` do launcher,
  e as outras rodam. Dentro de um `assert`, conta só para ele. É o que o
  sgleam faz hoje com os checks (`check_todo_panic_stackoverflow.gleam`,
  `check_error_in_examples.gleam`). Envolver os outros não é possível: o
  `let assert` define variáveis das linhas seguintes, e `panic` e `todo`
  não têm valor.
- **Custo.** Uma `fn` sem capturas é um global. Com capturas, aloca uma
  closure por `assert` executado, mais o bloco do `catch`. Só com a opção
  ligada.
- **É açúcar.** Com o C1 sozinho, o usuário poderia escrever
  `check.run(fn() { assert ... })`. O C4 existe para que o aluno escreva só
  `assert`.

**O resto fica na lib [pacote].**

```gleam
pub fn run(assertion: fn() -> Nil) -> Nil {
  case failure.catch(assertion) {
    Ok(Nil) -> count_passed()
    Error(failure) -> record(failure)
  }
}
```

- Continuar depois de um `assert` falso: `run` captura e retorna `Nil`.
- Um `panic` na expressão do `assert` conta só para aquele `assert`.
- Contar os que passaram: `run` vê o `Ok`. O contador usa o estado global
  do C6.
- O local, o código e os valores vêm no `Failure`.
- Fora de um teste, `run` só chama `assertion()`. Saber se há um teste
  rodando é estado global que o launcher liga (C6).
- A qual teste um `assert` pertence também vem desse estado, porque
  `Failure.function` diz a função auxiliar quando o `assert` está numa.

**Coletar os testes [CLI].** O launcher gerado lista as funções
`_examples` de cada módulo e chama cada uma dentro de `catch`.

**No sgleam [pacote].** Os exemplos passam a ser escritos com `assert`:
`assert soma(1, 2) == 3`, `assert check.approx(media(xs), 7.5)`.

### C5. Funções de `libm`

**Proposta [compilador e stdlib].**

- `builtins-wasm` ganha `sin`, `cos`, `atan2` e `hypot` de `libm`.
- O stdlib expõe funções `Float -> Float`, com `sqrt`. Só o stdlib pode
  declarar `"builtins"` (`webassembly.rs:1714`). O módulo fica a decidir:
  `gleam/wasm/math`, só wasm, ou um módulo para todos os alvos.

**Ressalva.** O crate `libm` traz as funções do fdlibm, e o QuickJS nativo
usa a `libm` da glibc. Elas diferem no último bit em alguns casos, como já
aconteceu com `pow` (`builtins-wasm/src/pow.rs:5`). É
preciso medir nos snapshots de imagem. Um import do host seria pior, porque
um programa que só faz contas passaria a precisar do host.

### C6. Estado mutável global

**Hoje.** Não existe. O JS usa `globalThis`.

**Por que é necessário.** Os checks somam sucessos, falhas e erros, e sabem
qual teste está rodando. As funções `_examples` descartam o `Bool` de cada
check, e o código do aluno não passa nada ao `eq_at`.

**Opções.**

- **(a) [compilador e stdlib].** Células globais com chave:

  ```gleam
  pub fn set(key: String, value: Dynamic) -> Nil
  pub fn get(key: String) -> Result(Dynamic, Nil)
  ```

  Ficam num `Dict` guardado num global do wasm. É o mais genérico.
- **(b) [stdlib].** Posições fixas reservadas em `gleam/wasm/memory`, só
  para números.
- **(c) [host].** Imports `sgleam.count_*`. Eles exigem o módulo `sgleam`
  até para testes só com texto.

**Recomendação.** (a).

### C7. Trap dentro de um teste

**Hoje.** Uma trap derruba a instância. No JS, um estouro de pilha dentro de
um check conta como erro, e os checks seguintes do teste ainda rodam
(`check_todo_panic_stackoverflow`).

**Proposta [compilador].** Uma opção, no padrão do `int_overflow`:

```toml
[webassembly]
stack_overflow = "fail"   # o padrão é "trap", o comportamento de hoje
stack_limit = 100000      # opcional, o valor inicial
```

- Cada função compilada do fonte Gleam soma 1 a um global de profundidade
  na entrada e subtrai 1 na saída. Passando do limite, a chamada é uma falha
  comum, com o local da chamada, antes de a pilha real acabar.
- As funções do runtime, `_panic` e as que montam os detalhes não contam.
  Se contassem, a falha no limite estouraria de novo ao ser montada. A pilha
  real precisa de folga para esse trabalho.
- A falha produz o `Kind` `StackOverflow` do C1. O `catch` a captura, e o `assert` do
  C4 a isola, como os checks no JS.
- O `catch` guarda a profundidade na entrada e a restaura quando captura
  (C1).
- Uma função subtrai 1 antes de um `return_call`, e a função chamada soma 1
  na entrada. Assim uma chamada em cauda não aumenta a profundidade, como
  não aumenta a pilha.
- A opção não depende do C1. Sem `failure = "exception"`, o estouro sai do
  programa como um `panic` de hoje, com a mensagem em vez da trap.
- O custo é uma soma, uma comparação e uma subtração por chamada, só com a
  opção ligada.
- O limite conta chamadas, não bytes, e precisa ficar abaixo da pilha real
  do motor, que varia. É uma aproximação.
- **Medição.** Programas Gleam compilados pelo `sgleam wasm` de hoje, no
  wasmtime 48, com `--invoke` e `max-wasm-stack` variando. Os bytes por
  quadro não mudam com o tamanho da pilha.

  | função | bytes por quadro |
  |---|---|
  | `len(rest)` sobre uma lista | 16 |
  | `n + sum(n - 1)` | 32 |
  | `[n, ..build(n - 1)]` | 32 |
  | `insert` numa árvore | 48 |
  | `s <> words(n - 1)` | 48 |
  | `f(n) + apply(f, n - 1)`, com closure | 64 |
  | 10 `let`s vivos depois da chamada | 112 |

  Com os 512 KiB padrão, `sum` cai em 16375 chamadas e a função grande em
  cerca de 4600. O sgleam de hoje (QuickJS, release) aguenta 88479
  chamadas de `sum`.
- **O limite é um global exportado.** O compilador exporta um global
  mutável `_stack_limit`, com o valor de `stack_limit` como valor inicial.
  Quem instancia pode trocá-lo antes de chamar o programa, porque a pilha
  disponível depende do motor e do host. O executável `wasmtime` não troca
  nada e usa o valor inicial.
- **No wasmtime [CLI].** `stack_limit = 100000`, perto do JS de hoje, e o
  sgleam passa `-W max-wasm-stack=67108864` (64 MiB) ao wasmtime. Isso dá 671
  bytes por quadro, seis vezes o maior medido. Com 64 MiB, `sum(1000000)`
  roda no wasmtime 48 (testado).
- **Na página [host].** A pilha é a do motor JS, que a página não configura.
  Medido no Chrome 150, em chamadas até estourar (frio é a primeira
  execução, com o Liftoff; quente é depois do TurboFan):

  | | `sum` frio | `sum` quente | grande frio | grande quente |
  |---|---|---|---|---|
  | thread principal | 13892 | 69464 | 4311 | 10870 |
  | Web Worker | 35464 | 35464 | 5548 | 5548 |
  | JSPI | 67119 | 67119 | 10503 | 10503 |

  Um programa de aluno roda uma vez, então vale o frio. A página põe cerca
  de 10000 com JSPI (`WebAssembly.promising`) e 4000 sem. O JSPI custa
  cerca de 1 µs por entrada no wasm, deixa a entrada assíncrona e não muda
  o compilador. Ele também permite que `wait_event` e `sleep` suspendam o
  wasm (`WebAssembly.Suspending`). Chrome e Edge o têm desde a 137. Firefox
  e Safari ainda não têm por padrão. A escolha fica para o passo do host.

**Alternativa descartada [host].** O host chama cada teste separadamente e
continua depois da trap. Só funciona num host próprio, e o estado da
instância fica inconsistente.

**Bug à parte [compilador].** Os nomes do *name section* estão errados (`f`
aparece como `float`), e não há tabela de linhas. Corrigir os nomes é
pequeno. As linhas no trace são outra mudança.

### C8. `Dynamic` lazy e reflexão

**Hoje.** Criar um `Dynamic` converte listas, tuplas e dicts inteiros na
hora (`dynamic_list_with`, `dynamic_dict_with`): uma lista de mil registros
vira mil `DOther` e uma lista nova, e um dict é reconstruído. Um registro
vira `DOther(valor, tabela)`, que é lazy, mas a tabela é alocada a cada
conversão. A tabela só dá o texto pronto: não há como ler o construtor e os
campos de um registro, e um `UtfCodepoint` vira `Int`.

**Proposta [compilador].**

- Todo valor tipado vira `DOther(valor, tabela)` com custo constante,
  inclusive listas, tuplas e dicts. A tabela é um global por tipo.
- A tabela ganha uma função que abre um nível do valor. Para um registro,
  dá o tipo, o construtor e os campos, cada campo como `Dynamic`, também
  lazy. Para uma lista, uma célula por vez. Para um dict, um par por vez,
  com um cursor sobre o CHAMP (uma pilha de quadros nó/índice, sem copiar a
  árvore). A ordem do dict é a do hash.
- `UtfCodepoint` ganha uma variante própria.
- `DInt`, `DList`, `DDict` etc. continuam para os valores montados à mão com
  `dynamic.list`, `dynamic.int` etc.

**Proposta [stdlib].** `view` abre um nível. Os nomes são provisórios.

```gleam
pub type Value {
  Int(Int)
  Float(Float)
  String(String)
  Bool(Bool)
  Nil
  BitArray(BitArray)
  Codepoint(UtfCodepoint)
  Tuple(List(Dynamic))
  Empty
  Cons(first: Dynamic, rest: Dynamic)
  EmptyDict
  Entry(key: Dynamic, value: Dynamic, rest: Dynamic)
  Record(type_: Type, constructor: String, fields: List(Field), opaque: Bool)
  Function(arity: Int)
  External(type_: Type)
}

pub type Type {
  Type(module: String, name: String)
}

pub type Field {
  Field(label: Option(String), value: Dynamic)
}

pub fn view(value: Dynamic) -> Value
```

- `view` abre também os tipos opacos e marca `opaque: True`. O
  `string.inspect` e o `echo` já mostram o interior deles no Erlang, no JS e
  no wasm (testado), então um printer feito com `view` consegue reproduzi-los.
- O `decode` passa a usar `view`. O custo é o de hoje, mas na leitura.
- A igualdade e o hash de `Dynamic` comparam via `view` quando um valor
  convertido encontra um montado à mão.
- Um printer que queira o dict ordenado, como o `inspect`, lê todos os pares
  antes de ordenar.

### C9. Operações de `Int` verificadas

**Hoje.** Com `int = "I64"`, um estouro passa do limite sem aviso e dá um
valor errado. O sgleam já compila com `I64` (`engine/src/gleam.rs:227`).

**Proposta [compilador].** Uma opção que vale para `I32` e `I64`:

```toml
[webassembly]
int = "I64"
int_overflow = "fail"   # o padrão é "wrap", o comportamento de hoje
```

- Com `"fail"`, uma operação de `Int` cujo resultado não cabe no tipo é uma
  falha, com o local da operação, como um `panic`. Com o C1, ela pode ser
  capturada.
- As operações verificadas são `+`, `-`, `*`, a negação, e `/` no caso
  `menor / -1`. O resto (`%`) não estoura. As operações bit a bit (`int.
  bitwise_*`) continuam modulares, porque é isso que elas pedem.
- A falha produz o `Kind` `IntOverflow` do C1.
- O wasm não tem operações verificadas. A soma e a subtração conferem o
  sinal do resultado. A multiplicação confere ali mesmo: com `I32`, calcula
  em 64 bits e compara; com `I64`, divide o resultado de volta.
- As variantes verificadas são chamadas só nos lugares que compilam uma
  operação do programa: os operadores binários, a negação, a aritmética das
  guardas, os tamanhos de segmentos de bit array, a divisão e as conversões
  de `Float`. Os auxiliares `int_add`, `int_sub` e `int_mul`
  (`instructions.rs:1016`) também calculam valores internos, como
  deslocamentos, e continuam como estão.
- As conversões de `Float` para `Int` (`float.round` e `float.truncate`)
  são funções internas do compilador e hoje saturam (`I64TruncSSatF64`,
  `instructions.rs:966`). Com `"fail"`, falham fora do limite.
- A opção não depende do C1. Sem `failure = "exception"`, o estouro sai do
  programa como um `panic` de hoje.

**No sgleam [CLI].** `int = "I64"` com `int_overflow = "fail"`. O `-n` não
tem efeito no wasm.

## O host e o módulo `sgleam`

**Hoje.**

- O executável `wasmtime` só fornece o WASI e recusa um import `sgleam.*`.
- Os imports gerados são os alcançáveis a partir das funções públicas do
  módulo raiz. Para o launcher, que só tem `main`, isso é o que o programa
  usa (testado).
- Um programa sem imagens e sem worlds não importa nada de `sgleam`.

**O contrato do módulo `sgleam` [pacote e host].** São as funções de
`sgleam.*` de hoje, com números e `String` como parâmetros:

- **Um registro ou uma lista como parâmetro** (o `Font` de `text_metrics`,
  a `List(PathCmd)` de `path_box`) vira campos separados ou bytes
  codificados pelo pacote. `path_box` pode também ser portado para Gleam.
- **Um resultado de tamanho variável** (`wait_event`, `open_mworld`,
  `image_to_svg`) vem em duas chamadas. A primeira devolve o tamanho, o
  pacote reserva um buffer com `memory.alloc`, e a segunda o preenche.
- **Uma falha do host** vem como status, e o pacote faz `panic` (R16).
- **As imagens** ficam para Q2:
  - **(a)** com `plans/001-image.md`, a imagem é do host (`externref`) e usa os
    ganchos de C3;
  - **(b)** sem `plans/001-image.md`, o pacote codifica a árvore Gleam em bytes, e o
    host a decodifica numa `Scene`. Para `Loaded`, basta um `Int` que o host
    interna pelo conteúdo, e então `==` funciona.

**Quem fornece.**

- **O sgleam nativo, se embutir o wasmtime (Q1).** Fornece o WASI, o módulo
  `sgleam`, a interrupção por *epoch*, o fd 1 através do `Host` (R15), a
  trap no formato do sgleam e o código de saída 1 (R17), e os fd 3 e 4 do
  `sgleam server`.
- **A página.** Fornece o mesmo módulo, com o Rust do engine.

## Ordem sugerida

1. **[CLI] e [pacote].**
   - O launcher para todo ponto de entrada.
   - O CLI passa os argumentos.
   - A camada WASI do pacote (stdin, argumentos, hora, semente).

   Sem compilador.
2. **C1, C6 e C4.** Com eles vêm, no [pacote], a formatação dos erros em
   Gleam, o runner e os checks. Também entram uma família de snapshots
   `test_wasm` e a conferência do código de saída.
3. **C7 e C9**, que produzem `StackOverflow` e `IntOverflow`.
4. **C8 e depois C2**, porque o printer do C2 usa o `view` do C8. Depois
   deles, as diferenças que sobram nos snapshots de texto precisam estar
   listadas e explicadas:
   - `float_infinity` mostra `//js(Infinity)` no JS e `Infinity.0` no wasm;
   - um NaN aparece como `//js(NaN)` no JS e `NaN.0` no wasm;
   - `main_erlang` cita o alvo;
   - o `Int` grande, que no JS é `BigInt` e no wasm é uma falha (C9).
5. **C5**, medindo os snapshots.
6. **[host], C3, as imagens e os worlds**, depois de Q1 e Q2.

## Questões

1. Embutir o wasmtime no sgleam nativo, ou manter o executável `wasmtime` e
   recusar imagens e worlds no `sgleam wasm`? **Embutir (2026-11-14). O
   plano está em `plans/004-wasmtime.md`.**
2. As imagens no wasm esperam o `plans/001-image.md` (valores do host), ou viram bytes
   codificados pelo pacote? **Decidir no passo do host.**
3. O caminho do host JS (`.mjs`, `gleam:js`) fica no compilador, ou sai?
   **Fica. O sgleam não o usa, e o C3 separa o tipo sem construtores do
   valor JS.**
4. Um mecanismo por recurso nos dois backends? Ou seja, `failure.catch` em
   todos os alvos, e o JS trocando o caso fixo de `sgleam/check` e os ganchos
   `globalThis` pelas mesmas tabelas. Nesse caso a configuração não se
   chamaria `[webassembly]`. **Fora do escopo agora.**
5. O `Int`: o wasm não tem inteiro grande. **`I64` com as operações
   verificadas (C9). O `-n` não tem efeito no wasm.**
6. C7: contador de profundidade, um export por teste, ou aceitar a diferença?
   **Contador de profundidade, com `stack_overflow = "fail"`.**
