# Proposta: cobertura de código (2026-11-24)

Status: reviewed; part 1 done in 6f38d4c1c..6dab64f27, part 2 open

A geração dos dados está pronta, do `6f38d4c1c` ao `6dab64f27`, e o
`run_test_coverage` de `engine/src/run.rs` a expõe. A saída é a segunda
parte deste arquivo, "Parte 2: a saída", e ainda é só proposta. Três revisores leram a primeira versão e testaram as afirmações
dela, e a seção "Revisão" no fim diz o que mudou.
O aluno escreve os exemplos de uma função e quer saber se eles passam por
todo o código. Com a cobertura ligada, o sgleam roda os exemplos e anota
quais trechos do programa rodaram:

```gleam
import sgleam/check

pub fn sinal(n: Int) -> String {
  case n < 0 {
    True -> "negativo"
    False -> "positivo"
  }
}

pub fn sinal_examples() {
  check.eq(sinal(-3), "negativo")
}
```

Aqui o braço `False -> "positivo"` nunca rodou. O terminal e o simplecode
vão mostrar isso, cada um do seu jeito.

Esta proposta cobre só a geração dos dados: quais regiões existem e quais
rodaram. O formato da saída, que o simplecode precisa saber mostrar, fica
para uma proposta própria.

## Como outras ferramentas fazem

Há três níveis de detalhe:

- **Por linha ou por bloco.** É o caso do coverage.py, do `go cover`, do
  JaCoCo e do gcov. Um `a && b` numa linha só conta como uma coisa, e a
  ferramenta não diz se `b` rodou.
- **Por região.** É o caso do Istanbul, do V8, do LLVM e do DrRacket. O lado
  direito de um `&&` é uma região com contador próprio, e o relatório
  destaca a região que nunca rodou. O DrRacket, feito para alunos, pinta no
  editor cada expressão que nunca foi avaliada, sem contagens.
- **Por condição.** O LLVM e o GCC 14 dizem, para cada condição, se ela já
  foi verdadeira e se já foi falsa (MC/DC). Esse nível serve a normas de
  software crítico e é demais para um aluno.

Esta proposta usa o segundo nível, como o DrRacket.

## O QuickJS não mede cobertura

O nativo roda o JavaScript no QuickJS do `rquickjs-sys` 0.14, que não tem
gancho de cobertura nem de depurador. O interrupt handler roda de tempos em
tempos, não a cada linha. Por isso a contagem tem de estar no próprio
programa.

## A reescrita

O `engine` reescreve o texto Gleam de cada arquivo do aluno antes de
compilar. A reescrita põe uma chamada a `sgleam/coverage` no começo de cada
região, e cada número corresponde a um trecho do arquivo. O compilador e o
fork não mudam, e a mesma reescrita serve depois ao backend wasm.

### As regiões

O `engine` já usa o `parse_module` do `gleam-core`, que dá a posição de cada
nó. O Gleam não tem parênteses de agrupamento, e os comentários não entram
na árvore, então nenhum trecho deixa um `(` ou um comentário de fora. A
reescrita marca três tipos de região.

1. **O corpo de uma função, nomeada ou anônima.** A reescrita põe a chamada
   antes da primeira instrução:
   ```gleam
   fn dobro(x) { x * 2 }
   fn dobro(x) { sgleam_coverage.hit(1) x * 2 }
   ```
   A posição vem do início da primeira instrução, e não de uma busca pelo
   `{` no texto, que um comentário poderia enganar. Uma captura como
   `soma(_, 1)` também é um `UntypedExpr::Fn` no parser, mas não tem corpo,
   e a reescrita a deixa como está.
2. **A expressão de um braço de `case`.** A reescrita põe a expressão num
   bloco:
   ```gleam
   False -> "positivo"
   False -> { sgleam_coverage.hit(2) "positivo" }
   ```
3. **O lado direito de `&&` e de `||`.** A reescrita passa o operando a
   uma função que o devolve:
   ```gleam
   a && b
   a && sgleam_coverage.hit_bool(3, b)
   ```
   Um bloco também funcionaria, mas o JavaScript gerado faz do bloco uma
   função anônima. Em `x && { hit(3) all(r) }`, cada nível da recursão
   ganha um quadro a mais na pilha, a recursão estoura com 30.000 níveis em
   vez de 45.000, e a pilha do estouro mostra um `<anonymous>` que o aluno
   não escreveu. O `hit_bool` não acrescenta quadro, pois só é chamado
   depois que o operando termina. Pelo mesmo motivo, um operando que dá
   `panic` ou estoura a pilha nunca fica marcado, e a Parte 2 troca o
   `hit_bool` por uma marca antes do operando.

Alguns casos pedem um cuidado na reescrita:

- **Uma expressão que começa com `-`.** O parser junta `hit(1) -x` numa
  subtração, e a compilação falha. Quando a primeira instrução ou a
  expressão do braço começa com `-`, a reescrita põe o valor negado num
  bloco próprio: `hit(1) { -x } * 2`. O Gleam não tem `-.` unário, e um
  literal como `-1` também vai para o bloco, o que não muda nada.
- **Um corpo vazio.** Para `fn g() {}`, o parser cria um `todo` implícito.
  Uma chamada antes dele viraria o corpo inteiro, e a função passaria a
  devolver `Nil`. A reescrita não marca um corpo vazio, e o `todo` já avisa
  o aluno.
- **O fim do arquivo.** A reescrita põe uma quebra de linha antes do
  `import`, porque um arquivo que termina num comentário sem quebra de linha
  engoliria o `import`. Essa linha vem depois de todo o código do aluno e
  não muda a linha de nada.
- **O nome do módulo.** Um módulo local `sgleam_coverage.gleam`, ou um
  import com esse apelido, dá `Duplicate import`. A reescrita lê os imports
  do arquivo e escolhe um apelido livre, como `sgleam_coverage_1`.

O `import` vai no fim do arquivo, depois da última definição:

```gleam
import sgleam/coverage as sgleam_coverage
```

O Gleam aceita um `import` depois das definições, também num arquivo que só
tem imports. Um `@external` no lugar do import não serve, porque o caminho
do `.mjs` é relativo ao módulo e muda com a pasta do arquivo do aluno.

### As linhas não mudam

A reescrita só insere texto sem quebra de linha, exceto no fim do arquivo.
Por isso cada trecho continua na mesma linha. O `echo`, os erros em tempo de
execução e a pilha de um estouro passam pelo source map e mostram só a
linha, nunca a coluna, então o aluno vê as linhas do arquivo original. As
posições do parser são offsets de bytes nas fronteiras dos tokens, então a
inserção nunca cai no meio de um caractere com acento.

## As duas compilações

1. O sgleam compila os arquivos como hoje e mostra os erros e os warnings.
   Se houver um erro, o sgleam para aqui.
2. O sgleam reescreve os arquivos do aluno, grava a versão reescrita no
   mesmo caminho do sistema de arquivos em memória e compila de novo. Esta
   compilação descarta os warnings. Um erro nela é um bug do sgleam, e a
   mensagem diz isso, sem mostrar o texto reescrito nem um caminho dentro
   de `/src`.

Antes da segunda compilação, o sgleam apaga de `/build` o `.gleam` e o
`.cache_meta` de cada módulo reescrito. O `PackageCompiler` faz um hardlink
de cada `.gleam` em `/build`. Na segunda compilação, ele encontra o link e
chama `InMemoryFileSystem::is_same_file`, que é um `unreachable!()`
(`gleam-core` `bcafa94`, `build/package_compiler.rs:511` e
`io/memory.rs:328`). Um revisor reproduziu esse panic. Apagar o
`.cache_meta` também garante a recompilação quando o relógio tem pouca
resolução, como no shim de WASI dos testes do Deno.

Um revisor mediu, no build de release, 198 ms na primeira compilação, com 37
módulos. A segunda levou 45 ms e recompilou só os módulos do aluno, porque a
stdlib tem o mtime fixo da extração e vem do cache.

Os arquivos do aluno são todos os caminhos que `find_imports` devolve, que
já deixa de fora `gleam/*` e `sgleam/*`. O `user_files` do `run_test` não
serve, porque o `cli/src/main.rs:268` o monta só com o arquivo que o aluno
passou.

## A coleta

`lib/sgleam/coverage.gleam` declara `hit(n: Float) -> Nil` e
`hit_bool(n: Float, b: Bool) -> Bool` como externals de `sgleam_ffi.mjs`.
Os dois marcam a posição `n` de um array que o FFI também guarda em
`globalThis`, onde o `ctx.globals()` do Rust consegue ler. A marca é um
`Float`, e a reescrita escreve `hit(3.0)`. No modo padrão do sgleam, um
`Int` chega ao FFI como `BigInt`, e a conversão com `Number(n)` custava
mais que a própria chamada (ver "Custo").

Hoje o `run_test` cria o engine e roda os testes na mesma instrução
(`engine/src/run.rs:89`), e o `?` devolve o erro na hora. O engine passa
para uma variável local. O sgleam roda os testes, lê o conjunto e só depois
devolve o resultado. A leitura vale também quando um teste falha
(`TestsFailed`) ou um `panic` encerra a execução (`UserProgramFailed`),
pois o contexto continua vivo. Depois de um Ctrl-C (`Interrupted`), a
execução não devolve dados.

A leitura é um método de `QuickJsEngine`, e não do trait `Engine`. O
`run.rs` já usa o `QuickJsEngine` diretamente, e um método novo no trait
quebraria o `Recorder` de `engine/tests/repl_files.rs:24`.

## Os dados

O resultado de uma execução é uma lista de regiões, uma para cada marca que
a reescrita pôs. Cada região tem:

- o arquivo, com o caminho que o aluno deu;
- o tipo: corpo de função, braço de `case` ou operando de `&&` e `||`;
- o trecho, como offsets de bytes do texto original (`SrcSpan`);
- o nome da função onde a região está;
- se rodou ou não.

A lista tem todas as regiões, as que rodaram e as que não rodaram. O que
mostrar fica com a saída. Por exemplo, a saída pode deixar de fora uma
região dentro de outra que também não rodou, as funções `*_examples` e o
`main` e o `smain`, que nenhum exemplo chama. Os dados guardam o suficiente
para isso, pois cada região tem o trecho e o nome da função.

Um arquivo sem exemplos não roda nada e não tem dados.

O `engine` guarda o texto original de cada arquivo junto da lista. A saída
vai precisar dele para converter os offsets de bytes. O editor do simplecode
roda em JavaScript, onde uma posição conta unidades de UTF-16, e não bytes.
Essa conversão é parte da saída.

Para testar a geração, os testes de `engine/tests/` chamam o `engine` e
conferem a lista. Eles rodam no próprio processo e não precisam de um
formato de saída.

## O que fica para depois

- A cobertura do `sgleam run`. Sem os exemplos, nenhuma função
  `*_examples` roda, e um world termina quando o aluno fecha a janela ou
  aperta Ctrl-C. A cobertura só faz sentido junto dos exemplos.
- O corpo depois de um `use`. Um aluno de introdução quase não usa `use`, e
  um `use` sem nada depois dele tem um `todo` implícito que só o type
  checker cria.
- O REPL e o navegador. O `sgleam repl FILE` e o `repl_new` do `wasm/`
  guardam o `Project` da sessão, e a reescrita deixaria o texto reescrito
  nele. O simplecode carrega o arquivo por esse caminho, então os dados
  só chegam ao navegador quando o carregamento de um arquivo também os
  gerar.
- O backend wasm, que precisa de um external wasm em `sgleam/coverage`.

## Testes feitos

Com o `target/debug/sgleam` de `68cd2c4f7`, num diretório à parte:

- `{ hit(N) expr }` compila e mantém o tipo e a linha, inclusive com uma
  lista, um bit array, uma tupla, `!b`, `todo as`, `panic as` e `let assert`
  na expressão.
- Um `import` depois da última definição compila, também depois de um
  comentário com quebra de linha.
- A recursão de cauda continua de cauda. `conta(10_000_000, 0)` com as
  marcas no corpo e nos braços termina sem estourar a pilha.
- Um `case` fora da posição de cauda estoura na mesma profundidade com e
  sem o bloco do braço.
- No pior caso, um laço apertado, o tempo foi de 5,0 s para 9,2 s no build
  de debug, com uma função Gleam vazia no lugar do external. Falta medir
  com o external e no build de release.

## Limites

- A marca conta a região assim que a região começa. Se um `panic` encerra o
  corpo de uma função no meio, o resto do corpo aparece como executado.
- Uma função auxiliar que só outras funções chamam aparece como executada,
  mesmo sem exemplos próprios. O DrRacket faz o mesmo. A documentação deve
  dizer que uma cobertura completa não significa que toda função tem
  exemplos.
- Um guard de `case` não aceita chamadas de função, então o lado direito de
  um `&&` num guard fica sem marca. O braço do guard tem a marca própria.
- Um braço com vários padrões, como `1 | 2 -> x`, é uma região só.
- Um passo de um pipeline (`|>`) não é uma região.
- As constantes não têm marcas, pois não podem chamar funções.

## Passos

1. `engine: add the coverage rewrite of a Gleam source`. Uma função de
   texto para texto que também devolve a tabela das regiões, com testes de
   unidade para cada caso da reescrita.
2. `lib: add sgleam/coverage`, com os externals e o FFI.
3. `engine: add QuickJsEngine::coverage to read the hit set`.
4. `engine: compile the rewritten sources a second time`, com a remoção dos
   arquivos de `/build`.
5. `engine: return the coverage regions of a test run`, com testes em
   `engine/tests/`.

Os cinco passos têm um commit cada.

## Custo

Medido no build de release em 2026-11-24, com `sgleam test`:

- Um laço de cauda com 20 milhões de iterações e duas marcas por iteração
  levou 2,2 s sem marcas. Com a marca `Int` e um `Set` em `globalThis`,
  levou 15,8 s. Com a marca `Float` e um array local ao módulo, levou
  6,6 s. Um programa de aluno faz muito menos iterações, e a diferença
  some.
- No `qjs`, 40 milhões de chamadas a um external vazio custam 1,1 s além do
  laço. O `Number()` sobre um `BigInt` custa mais 2,3 s, o `Set` custa 3,5
  s e a busca em `globalThis` a cada chamada custa outros 3,5 s. O array com
  um número comum custa 0,8 s.
- A recursão `n > 0 && all(n - 1)` estoura com cerca de 88.800 níveis sem
  marcas e 85.900 com elas. O `hit_bool` só é chamado depois que a
  chamada recursiva volta, então não fica na pilha durante ela.

Depois, numa proposta própria: o formato da saída, para o terminal e para o
simplecode, e a opção `--coverage` do `sgleam test`.

## Revisão

Três revisores leram a primeira versão em 2026-11-24. Um testou a reescrita
contra o parser, outro conferiu a integração com o `engine`, e o terceiro
avaliou o que o aluno vê. O que mudou:

- A segunda compilação, como a primeira versão a descrevia, dava um panic
  no `is_same_file`. Agora o sgleam apaga os arquivos de `/build` antes.
- O lado direito de `&&` e de `||` passa a uma função em vez de ficar num
  bloco, por causa do quadro a mais na pilha.
- A reescrita trata o `-` no começo de uma expressão, o corpo vazio, o fim
  do arquivo sem quebra de linha e o apelido ocupado.
- Os arquivos do aluno vêm de `find_imports`, e não de `user_files`.
- A leitura do conjunto é um método de `QuickJsEngine` e acontece antes de
  devolver o erro de um teste.
- A cobertura do `sgleam run` e o corpo depois de um `use` ficam para
  depois.

Depois da revisão, a proposta passou a cobrir só a geração dos dados. Os
revisores sugeriram para a saída: deixar de fora `main`, `smain` e os
`*_examples`, sublinhar o braço inteiro e só a cabeça de uma função que
nunca rodou, e não mostrar contagens nem porcentagens. Essas sugestões
ficam para a proposta da saída, que também precisa servir ao simplecode.
- O motivo antigo para o external, o warning de valor não usado, não valia,
  pois a segunda compilação descarta os warnings. O motivo que fica é o
  conjunto que o FFI guarda e que o engine lê.


# Parte 2: a saída (proposta, 2026-11-24)

A primeira parte gera uma lista de regiões, cada uma com o trecho, o tipo,
a função e se rodou. Esta parte decide o que o aluno vê, no terminal e no
simplecode, e como os dados chegam ao simplecode. Três revisores leram a
primeira versão, e a seção "Revisão da Parte 2" no fim diz o que mudou.

## Antes da saída, uma correção na marca de `&&` e `||`

O `hit_bool(n, b)` recebe `b` já avaliado, porque o JavaScript avalia os
argumentos antes da chamada. Um operando que dá `panic`, chega a um `todo`
ou estoura a pilha nunca fica marcado. O aluno veria o erro dentro do
operando e, junto, o operando sublinhado como "nenhum exemplo rodou".

A marca passa a vir antes do operando, como mais um operando:

```gleam
a && b      a && sgleam_coverage.hit_true(3.0) && b
a || b      a || sgleam_coverage.hit_false(3.0) || b
```

`hit_true` marca e devolve `True`, e `hit_false` marca e devolve `False`. A
reescrita só insere texto antes do operando, sem fechar parênteses. A
precedência continua certa, pois `&&` e `||` associam à esquerda e `&&` liga
mais forte: `a || b && c` vira `a || hit_false(1.0) || b && hit_true(2.0) &&
c`. A chamada termina antes do operando começar e não fica na pilha. O
`hit_bool` sai do `sgleam/coverage` e do FFI.

## Um formato nosso, e não um padrão

- **LCOV** tem registros de linha, de função (`FN`, `FNDA`) e de branch
  (`BRDA`), mas nenhum tem coluna. Ele não consegue apontar o lado direito
  de um `&&`, nem uma função anônima numa linha que rodou.
- **O JSON do Istanbul** e o **export do llvm-cov** têm colunas, mas trazem
  contagens, mapas de comandos e regiões de lacuna que o simplecode montaria
  e desmontaria sem ganho.
- **Os `Diagnostic` do LSP** seriam o mais próximo, mas contam linha e
  unidades de UTF-16, e o `ENGINE.md` já fala em offsets de bytes no
  `repl_complete` e no `repl_ready`.
- **SARIF**, **Cobertura XML** e **V8 coverage** são para CI e para
  JavaScript.

Nenhum leitor pronto desses formatos roda no simplecode. Um formato pequeno
no `ENGINE.md` serve também aos outros engines (`spython`, `sc`, `expr`).
Uma exportação para LCOV, se um professor quiser CI, sai dos mesmos dados e
fica para depois.

## O que mostrar

O `engine` escolhe os trechos, e o terminal e o simplecode mostram os
mesmos. Cada `Region` ganha um campo `shown: SrcSpan`, o trecho a mostrar:

- a cabeça, para uma função nomeada, que é o `location` do `Function`, de
  `pub` até a anotação de retorno;
- a cabeça, para uma função anônima, que é o `head` de
  `FunctionLiteralKind::Anonymous`;
- o mesmo `span`, para um braço de `case` e para um operando.

A reescrita não cria regiões para `main`, `smain` e as funções que terminam
em `_examples`, pois nenhum exemplo as chama. Uma função com o nome errado,
como `sign_example`, aparece, o que ajuda o aluno a achar o erro. O
`run_test_coverage` reescreve só os arquivos do `user_files`. O `sgleam test
a.gleam` roda só os exemplos de `a.gleam`, e um `b.gleam` importado, com
exemplos próprios, apareceria inteiro como não executado.

Uma função nova, `coverage::not_run(&[File]) -> Vec<(&File, Vec<SrcSpan>)>`,
parte das regiões que não rodaram e deixa de fora uma região dentro de outra
que também não rodou. Uma função que nunca rodou aparece uma vez, e não uma
vez para cada braço dela. A função ordena as regiões por início e, no empate,
pelo fim maior, e então uma passada linear basta.

Uma região só roda se a região em volta rodou, pois a marca do corpo fica na
primeira instrução, a do braço no início da expressão e a do operando antes
dele. Depois do `not_run`, cada trecho que sobra está dentro de uma região que
rodou, ou no topo do arquivo. Os trechos saem em ordem e não se sobrepõem.

Não há contagens nem porcentagens. Um aluno que vê "87%" quer chegar a
100% e não sabe onde olhar. Uma lista do que não rodou diz onde olhar.

## No terminal

A cobertura vem ligada no `sgleam test FILE`, e `--no-coverage` a desliga.
Se a compilação com as marcas falhar, o que seria um bug do sgleam, os
exemplos rodam sem elas e o sgleam mostra o erro, sem mudar o código de
saída. Depois do resumo dos testes, o
sgleam mostra o que não rodou, arquivo por arquivo, com a linha e o trecho
sublinhado. Com `engine/tests/coverage/sign.gleam`, rodado de `engine/`,
o relatório mostra só o `sign.gleam`:

```
Running tests...
  tests/coverage/sign.gleam/sign_examples
1 test, 1 success, 0 failures and 0 errors.

Code that no example ran:

  tests/coverage/sign.gleam:7, in sign
    False -> "positive"
    ^^^^^^^^^^^^^^^^^^^ no example reaches this clause
```

Cada trecho tem uma entrada, com a função que o contém e o motivo. Uma
função de topo não repete o próprio nome. Os motivos são:

- `no example calls this function`, para uma função, nomeada ou anônima;
- `no example reaches this clause`, para um braço de `case`;
- `no example reaches this code`, para o código depois de um `use` cujo
  callback nenhum exemplo chamou;
- `n > 0 was never true`, para o lado direito de um `&&`, com o texto do
  lado esquerdo, ou `the left side` quando ele ocupa várias linhas;
- `n > 0 was never false`, para o lado direito de um `||`.

- O título diz que falta um exemplo, e não que o código está errado.
  Quando tudo rodou, a seção é uma linha só: `Every part of the code ran
  in some example.` Ela não diz "All the code ran", que um aluno lê como
  "tudo funcionou", logo abaixo de um resumo com erros.
- A linha aparece sem a indentação, e o `^` fica embaixo do trecho. Um
  trecho que continua na linha seguinte é sublinhado até o fim da primeira
  linha. Uma cabeça que o `gleam format` quebrou em várias linhas mostra só
  `pub fn f(`, que já tem o nome.
- Dois trechos na mesma linha são duas entradas, cada uma com o seu motivo.
- O sublinhado usa a largura de exibição do `unicode-width`, como os
  diagnósticos do compilador. Um tab antes do trecho vira um tab na linha
  do `^`. A linha sai de `str::lines()`, sem o `\r` de um arquivo do
  Windows. O número da linha vem do `LineNumbers`, como em
  `engine/src/source.rs:127`.
- O caminho é o mesmo das outras mensagens do `sgleam test`.
- O `^` sai na cor dos warnings quando `color_stdout` deixa, e não em
  vermelho. Código sem exemplo não é um erro.
- A saída vai para o stdout, como o resto do `sgleam test`. O código de
  saída não muda.
- Sem seção quando a compilação falha ou o aluno aperta Ctrl-C, pois não há
  dados.

O texto da seção sai de uma função do `engine`, e não do `cli`, para que o
REPL possa usá-la depois.

## No `wasm/`

O `repl_new` compila o código, roda os exemplos num `QuickJsEngine` próprio
(`wasm/src/lib.rs:135`) e cria o `Repl` com o mesmo `Project`. Com a chave
`coverage=true` e um programa com exemplos, ele:

1. compila como hoje, e para num erro;
2. reescreve, compila de novo e roda os exemplos com as marcas. Essa
   execução substitui a de hoje, para que os exemplos não rodem nem
   imprimam duas vezes;
3. lê as marcas e guarda os trechos na sessão;
4. grava de volta o código original com `Project::rewrite_source` antes do
   `Repl::new`.

O `Repl::new` já compila o projeto (`engine/src/repl.rs:178`), e essa
compilação refaz o módulo do aluno com o código original. Não há terceira
compilação. Sem o passo 4, o REPL rodaria o JavaScript com as marcas, e o
código e o source map em `/build` não seriam os que o aluno vê. Um revisor
fez os quatro passos num teste à parte: depois do `Repl::new`,
`/build/user.mjs` não tem marcas, e o warning de uma variável não usada
aparece uma vez só.

Sem a chave, ou sem exemplos, o `repl_new` faz o que faz hoje.

O `coverage::compile` pede um `Built`, que o `repl_new` não tem. Ele passa a
receber pares de caminho e `Module`. O `run.rs` monta os pares a partir do
`Built`, e o `wasm/` passa `[(USER_FILE, module)]`. O `module.code` é
exatamente o texto que o `repl_new` recebeu, então os offsets valem para
ele.

## O contrato no `ENGINE.md`

O texto do `ENGINE.md` é em inglês, no estilo do `AGENTS.md`.

- **A chave `coverage=true`** pede a cobertura ao `repl_new`. Todo engine
  ignora uma chave que não conhece (`wasm/src/lib.rs:87`, o `spython`, o
  `sc` e o `expr` conferidos), então o simplecode pode mandá-la a todos.
- **Uma exportação opcional nova:**

  > ### `repl_coverage(repl: i32) -> i32`
  >
  > The code that the examples of the last `repl_new` did not run, one
  > `<start> <end> <kind>` per line. `start` and `end` are byte offsets
  > into the code `repl_new` received, and `kind` is `function`, `clause`,
  > `use`, `and` or `or`. A reader ignores the fields after the ones it knows, so
  > a later version can add fields at the end. The spans are in order and
  > do not overlap, and an empty string means every part ran. The caller frees the string with
  > `cstr_deallocate`. Returns 0 when `repl_new` measured nothing: no
  > `coverage=true`, an empty program, a program with no examples, or a
  > Stop.

  As exportações que devolvem texto usam linhas, como o `repl_complete` e
  o `wasm_frames`, e não JSON. Um engine em C não precisa escrever JSON. O
  0 e o texto vazio são diferentes: um programa sem exemplos nunca fica
  pintado.
- A lista de textos que o `cstr_deallocate` libera, o "Memory protocol" e o
  `WasmExports` de `src/langs/config.ts` ganham a exportação nova.

## No simplecode

- **A chave.** O `buildConfig` (`src/model.ts:238`) põe `coverage=true`
  quando a cobertura está ligada. Quem monta a configuração é a página, e
  não o worker.
- **A leitura.** O worker chama o `repl_coverage` na mesma tarefa do
  `engine-load` (`src/worker.ts:302`), depois do `repl_new` que ficou, e não
  do que falhou e foi trocado por um vazio. Uma falha ali é uma queda como
  qualquer outra.
- **A conversão.** O worker converte os bytes em posições do CodeMirror no
  `load`, que ainda tem o código, no sentido inverso do que o `complete`
  faz (`src/worker.ts:233`). A página, o modelo e as gravações só veem
  posições do CodeMirror.
- **O caminho.** Os trechos vão na mensagem `loaded`, no Cmd `ready` e na
  mensagem `ready` da UI (`src/ui_channel.ts:74`). Não há mensagem nova nem
  linha nova na tabela `DISPATCH`.
- **O texto mudou.** O editor continua editável durante o Run, e o aluno
  pode digitar enquanto os exemplos rodam (`src/model.ts:90`). Se o texto do
  editor no `ready` não for o texto que o Run carregou, o que o modelo
  `dirty` já sabe (`src/dirty.ts:15`), a página descarta os trechos.
- **A decoração.** Um `StateEffect` põe ou tira as marcas, e um `StateField`
  as guarda, com `EditorView.decorations.from(field)` e uma classe no tema.
  Fica na lista de extensões de `src/editor.ts:96`, pelo `getCM()`, como os
  outros campos. Cada marca tem um `title`, traduzido, que sai do `kind`,
  com os mesmos motivos do terminal: "Nenhum exemplo chama esta função",
  "Nenhum exemplo chega a este braço", "Nenhum exemplo chega a este
  código" para o que vem depois de um `use`, e para `and` e `or` "O lado esquerdo
  nunca foi verdadeiro" ou "nunca foi falso".
- **Quando as marcas somem:**
  - na primeira edição do aluno, como no DrRacket, pois um braço reescrito
    ou um exemplo novo tornam a marca falsa;
  - no `formatted` de um novo Run, onde a transcrição recomeça
    (`src/model.ts:1036`), para que um Run que falha não deixe as marcas
    antigas;
  - num `ready` com `lost`, depois de uma queda;
  - num Stop, e ao abrir outro arquivo (`openCode`, `src/editor.ts:325`).

  O `ready` que vem de um `reloading`, depois de um `quit()`, não traz
  trechos e não apaga as marcas, pois o texto não mudou.
- **Gravações.** A gravação guarda o `ready` sem alguns campos
  (`src/recording.ts:102`). Os trechos entram nela sem mudar a versão, e
  uma gravação antiga continua tocando. O replay ignora os trechos por
  enquanto.

Recomendo ligar a cobertura por padrão, como o DrRacket faz nas linguagens
de ensino, com um jeito de desligar. Um programa sem exemplos não fica
pintado, e o `main` e o `smain` ficam de fora. Antes de decidir, falta medir
o `repl_new` com e sem a chave num programa com muitas imagens. A
compilação a mais levou 386 ms no build de debug do revisor.

## A mensagem de erro não muda

A reescrita mantém as linhas e muda as colunas, e o sgleam só mostra linhas
(ver "As linhas não mudam"). Um revisor rodou os 10 arquivos `check*` de
`cli/tests/inputs` com e sem a cobertura. O stdout foi o mesmo a menos das
linhas novas no fim, o stderr foi idêntico, e o código de saída também. O
`check_todo_panic_stackoverflow.gleam` mostra a mesma linha, pois o `sgleam
test` não imprime a pilha, e o bloco de um braço marcado vira instruções
comuns no JavaScript, sem função anônima.

Para manter isso, o `cli/build.rs` gera um teste para cada arquivo `check*`,
pelo mesmo `tests()` que já põe o `#[cfg(target_os = "linux")]` nos de
estouro de pilha. O teste roda `sgleam test --no-coverage` e `sgleam test`
e confere que:

- o stdout do segundo começa com o stdout inteiro do primeiro;
- o stderr é o mesmo;
- o código de saída é o mesmo.

O snapshot `run_tests@arquivo` guarda a saída inteira do `sgleam test`,
com a seção de cobertura.

## A documentação

O `docs/en/cli.md` e o `docs/pt-br/cli.md` descrevem a cobertura e o `--no-coverage`, e o
`web.md` das duas línguas descreve as marcas no editor. Os dois dizem:

- que uma cobertura completa não significa que toda função tem exemplos
  próprios, pois uma função auxiliar roda pelos exemplos de quem a chama;
- que uma cobertura completa não significa que o código está certo, pois
  um braço que só um exemplo que falha alcança conta como executado;
- o que um operando sublinhado quer dizer: o lado esquerdo de um `&&` nunca
  foi verdadeiro, ou o de um `||` nunca foi falso.

## Passos

No sgleam, um commit cada:

1. `engine: mark && and || operands before they run`, com `hit_true` e
   `hit_false` no lugar do `hit_bool`.
2. `engine: add the shown span to coverage::Region`.
3. `engine: add coverage::not_run`, com testes de unidade para as três
   regras.
4. `engine: add the text of the coverage report`, com testes de unidade
   para o sublinhado, a largura, o tab, o `\r` e dois trechos na mesma
   linha.
5. `cli: add --coverage to sgleam test`.
6. `cli: compare the output of test with and without --coverage`, os testes
   gerados pelo `cli/build.rs`.
7. `engine: change coverage::compile to receive the modules`.
8. `wasm: add repl_coverage and the coverage key of repl_new`, com um teste
   em `wasm/tests/`.
9. `docs: describe the coverage of sgleam test`.

No simplecode, depois do passo 8:

10. O `ENGINE.md` e o `WasmExports`, com a chave e a exportação.
11. O worker, a mensagem `ready` e a configuração.
12. A decoração no editor e o texto do `web.md`.

## Fora desta parte

- A cobertura no REPL do terminal (`sgleam repl FILE`), que poderia ser um
  comando `:coverage`.
- A exportação para LCOV.
- Contagens de execução, que a coleta não guarda.
- As marcas no replay de uma gravação.
- Um `sgleam test` num arquivo sem exemplos não imprime nada, com ou sem
  `--coverage`. Uma linha como `No examples to run.` ajudaria, mas é outra
  mudança.

## Revisão da Parte 2

Três revisores leram a primeira versão em 2026-11-24. Um testou o lado do
sgleam numa cópia da árvore, outro conferiu o simplecode e o `ENGINE.md`, e
o terceiro avaliou o que o aluno vê. O que mudou:

- O `hit_bool` marcava o operando só depois dele terminar. A marca passa a
  vir antes, com `hit_true` e `hit_false`.
- O relatório mostrava os módulos importados, cujos exemplos o `sgleam
  test` não roda. Agora mostra só o arquivo testado.
- O `repl_coverage` devolve linhas, e não JSON, como as outras exportações.
- A chave sai do `buildConfig` da página, e não do worker. O worker
  converte os offsets, e os trechos seguem no `ready`.
- O texto do editor pode não ser o que o Run carregou. A página descarta os
  trechos nesse caso, e as marcas somem na primeira edição, em vez de
  acompanhar o texto.
- O `repl_new` não compila uma terceira vez. Ele grava o original antes do
  `Repl::new`, que já compila.
- O título da seção diz que falta um exemplo, e o `^` usa a cor de warning.
- O sublinhado trata largura, tab e `\r`, e o exemplo usa os caminhos
  reais.
- O teste de saída confere também o código de saída, e o snapshot guarda só
  a seção nova.
- O argumento contra o LCOV estava errado. Ele tem registros de função e de
  branch, e o que falta nele é a coluna.
