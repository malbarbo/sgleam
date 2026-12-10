# sgleam, plano da migração para sinteract::image

Status: draft

Passo 5 do projeto descrito em `~/projetos/sinteract/IMAGE.md`: o modelo de
imagem do sgleam passa a ser o `sinteract::image`, como já é no spython
(commits `7dcdb8b`, `67d0c72` e `75a3e1a` do spython). Este arquivo é só o
plano. Nada foi implementado.

## Como o sgleam está hoje

- `Image` (`lib/sgleam/image.gleam:146`), `PathCmd` (`:88`), `Style`
  (`style.gleam:6`) e `Color` (`color.gleam:4`) são tipos opacos. `Font`,
  `FontStyle`, `FontWeight`, `Point`, `Pointf`, `XPlace` e `YPlace` são
  públicos e o aluno os constrói.
- O Gleam roda no QuickJS no nativo e no navegador. O `sgleam_ffi.mjs` chama
  funções Rust no objeto global `sgleam.*`, que `add_sgleam`
  (`engine/src/quickjs.rs:249`) registra. O `engine/src/scene.rs` (805
  linhas) percorre a árvore JavaScript pelos nomes das classes e dos campos e
  monta a `Scene`, como o `_spython_scene` fazia.
- O sgleam nunca dá erro. Ele corrige a entrada ou devolve `empty` (tabela
  abaixo). Valores não finitos, que surgem por estouro como `1e308 *. 10.0`,
  não têm tratamento.
- `==` em imagens é estrutural sobre a árvore Gleam, e `check_image_trees.gleam`
  depende disso (9 asserções). O `isEqual` do prelude chama `equals` do
  protótipo quando existe, como o `Loaded` já faz.
- `variants()` (`image.gleam:177`) existe só para o FFI achar as classes das
  variantes e reconhecer uma imagem no REPL (`is_image`, ffi:157).
- O REPL mostra a imagem com o canvas mais 1 (`to_repl_svg`, `print_image`), o
  world sem o mais 1 (`show_image`), e `same` compara no canvas mais 1.
- 154 snapshots de imagem em `cli/tests/images`, mais `check_image_same`,
  `check_image_trees`, `bitmap_data_uri_invalid` e 8 testes em
  `wasm/tests/wasm_test.ts`.

### Constantes

`style.gleam`, `fill.gleam`, `stroke.gleam` e `color.gleam` têm cerca de 770
`pub const` de `Style` e `Color`, como `style.none`, `fill.red` e
`color.aliceblue`, e `image.gleam` tem `pub const empty`. Uma constante Gleam
só pode ser montada com construtores do próprio Gleam, nunca com o valor de
uma chamada ao FFI. Por isso `Style` e `Color` continuam tipos Gleam, e a
ligação os converte a cada chamada. Diferente do spython, não há um commit
que os torna nativos. O `empty` é a questão 2 abaixo.

## Decisões

1. As correções do sgleam ficam na ligação Rust (opção a, aprovada em
   14/out/2026). Cada argumento passa por um ajudante que converte para o
   tipo do núcleo e corrige ao mesmo tempo, como `length_or_zero` ou
   `opacity_clamped`, e o mesmo ajudante trata `NaN` e `inf`. O `image.gleam`
   fica só com as assinaturas e os `@external`. É o mesmo desenho do spython,
   em que a ligação decide o que fazer com cada regra do núcleo.

## Commits

1. `engine: pass an IdPrefix to the svg renderer`. O engine chama
   `with_id_prefix(&str)`, que não compila com o sinteract atual. Durante o
   trabalho, um `[patch."https://github.com/malbarbo/sinteract.git"]` com
   `path = "../sinteract"` no `Cargo.toml` da raiz, fora do stage, como no
   spython. O `Cargo.lock` entra por rebase depois do push do sinteract.
2. `lib: build Image on sinteract::image`. Um módulo Rust com classes rquickjs
   `Image` e `PathCmd` sobre os tipos do núcleo substitui o `scene.rs`. As
   funções de `image.gleam` viram `@external` que chamam `sgleam.*`. Saem a
   árvore Gleam, `variants()`, `path_box`, `text_metrics` e o percurso da
   árvore. `to_svg`, `print_image`, `show_image` e `same` usam `to_svg`,
   `to_repl_svg`, `canvas_size`, `repl_canvas_size`, `draw` e `same` do
   núcleo. `Style`, `Color` e `Font` são lidos a cada chamada.

Cada diferença de snapshot é mostrada antes de ser aceita. Uma diferença
pequena pode ser aceita.

## Correções, função por função

O que o sgleam faz hoje com entrada inválida, e a regra proposta para a
ligação. As linhas marcadas com (?) dependem das questões abaixo.

| Função | Hoje | Na ligação |
|---|---|---|
| rectangle, square, ellipse, circle, triangle, right_triangle | comprimento negativo vira 0 | igual |
| line | sem correção, `fix_position` | igual |
| isosceles_triangle, rhombus | lado negativo vira 0, ângulo livre | igual, o núcleo aceita qualquer ângulo finito |
| triangle_sss | lado negativo vira 0; lado maior que a soma dos outros dá `empty` | igual, `TooLong` dá `empty` |
| triangle_sas, ssa, ass | lado negativo vira 0; ângulo livre, cosseno limitado a [-1, 1] | ângulo fora de (0, 180) (?) |
| triangle_aas, asa, saa | ângulos negativos ou soma >= 180 dão `empty`; ângulo 0 é aceito | ângulo 0 (?) |
| regular_polygon, star_polygon | menos de 3 lados, passo < 1 ou mdc != 1 dão `empty` | igual |
| radial_star | menos de 2 pontas dá `empty` | igual |
| pulled_regular_polygon | menos de 3 lados dá `empty`; pull e ângulo livres | igual |
| wedge, place_wedge, add_wedge | raio negativo vira 0; ângulo 0 faz arco até o mesmo ponto; abs(ângulo) >= 360 é o círculo | ângulo 0 e abs(ângulo) > 360 (?) |
| text, textf, text_font | tamanho <= 0 ou não finito mede 0 por 0 | (?) |
| bitmap_data_uri | URI inválida ou tamanho 0 dá `empty` | igual |
| rotate | qualquer ângulo | igual |
| scale, scale_xy | fator <= 0 vira 0 e achata a imagem | (?) |
| crop, crop_align | tamanho negativo vira 0 | igual |
| place_images | para no fim da lista menor | igual |
| combine | lista vazia dá `empty` | igual, continua em Gleam |
| empty_scene | tamanho negativo vira 0 | igual |
| polygon e variantes | 0, 1, 2 ou 3+ pontos | igual, o núcleo faz o mesmo |
| fill/stroke opacity | limitada a [0, 1] | igual |
| stroke_width, stroke_dash_array | negativo vira 0 | igual |
| rgb, rgba | canais limitados a 0..255, alfa a [0, 1] | igual, em Gleam |

## Questões em aberto

Uma por vez, na ordem.

2. `image.empty` é `pub const`, e uma imagem nativa não pode ser constante.
   Uma saída é `pub opaque type Image { Empty  Native(NativeImage) }`, com a
   ligação trocando `Empty` por `Image::empty()` na entrada e devolvendo
   `Empty` quando o resultado é vazio, para o `==` continuar certo. A outra é
   trocar `pub const empty` por `pub fn empty()`, o que muda a API.
3. Valor não finito ou `Overflow` do núcleo: devolver `empty`, ou lançar um
   erro, que no Gleam aparece como um panic.
4. `scale` e `scale_xy` com fator <= 0. O núcleo exige fator positivo, e o
   sgleam hoje achata a imagem. Devolver `empty` muda a dimensão do
   resultado.
5. Ângulos dos `triangle_*`: fora de (0, 180) nos `sas`, `ssa` e `ass`, e
   ângulo 0 nos `aas`, `asa` e `saa`, que o núcleo recusa e o sgleam aceita.
6. `wedge` com ângulo 0, que o núcleo recusa, e com abs(ângulo) > 360, que o
   núcleo recusa e o sgleam desenha como círculo.
7. `text` com tamanho <= 0 ou não finito: hoje um nó 0 por 0, no núcleo o
   tamanho 0 já dá `empty`.
8. `==` e `inspect` de uma imagem nativa: `equals` no protótipo da classe
   com o `==` estrutural do núcleo, e o que `inspect`, `echo` e as mensagens
   de `check.eq` mostram, já que hoje mostram a árvore Gleam.
