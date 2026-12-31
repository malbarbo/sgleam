# Imagens

O módulo `sgleam/image`{.gleam} permite criar, combinar e transformar imagens. As imagens são renderizadas como SVG.


## Importações

```gleam
import sgleam/image
import sgleam/fill
import sgleam/stroke
import sgleam/style
```


## Formas básicas

### Retângulos e quadrados

```gleam
image.rectangle(100, 50, fill.blue)
```

![](img:rectangle)

```gleam
image.square(80, fill.red)
```

![](img:square)

### Círculos e elipses

```gleam
image.circle(40, fill.green)
```

![](img:circle)

```gleam
image.ellipse(60, 30, fill.yellow)
```

![](img:ellipse)

### Triângulos

```gleam
image.triangle(80, fill.orange)
```

![](img:triangle)

```gleam
image.right_triangle(60, 40, fill.purple)
```

![](img:right_triangle)

### Outras formas

```gleam
image.rhombus(60, 45, fill.red)
```

![](img:rhombus)

```gleam
image.regular_polygon(40, 6, fill.blue)  // hexágono
```

![](img:hexagon)

```gleam
image.star(50, fill.gold)
```

![](img:star)

```gleam
image.radial_star(5, 20, 50, fill.orange)
```

![](img:radial_star)


## Variantes Int e Float

Todas as funções que recebem dimensões possuem duas versões:

- Versão `Int`{.gleam}: `image.circle(40, fill.red)`{.gleam}
- Versão `Float`{.gleam} (sufixo `f`): `image.circlef(40.5, fill.red)`{.gleam}


## Medidas inválidas

As funções de forma não falham. Uma medida negativa conta como 0, então `image.rectangle(-10, 20, fill.blue)`{.gleam} é um retângulo de largura 0 e altura 20. Um ângulo fora da faixa segue a trigonometria, então `image.wedge(40, -90, fill.red)`{.gleam} desenha o setor no sentido horário. Quando as medidas não formam a figura, o resultado é a imagem vazia, de largura e altura 0. Isso acontece com lados como 1, 1 e 10 em `image.triangle_sss`{.gleam}, com um ângulo negativo, ou dois ângulos que somam 180 ou mais, em `image.triangle_aas`{.gleam} e com um polígono de menos de 3 lados.


## Texto

```gleam
image.text("Hello!", 24, fill.black)
```

![](img:text)


## Estilização

### Preenchimento (fill)

```gleam
fill.red                    // cor nomeada
fill.rgb(255, 128, 0)       // cor RGB
fill.rgba(0, 0, 255, 0.5)   // cor com transparência
fill.none                   // sem preenchimento
```

### Contorno (stroke)

```gleam
stroke.black                  // cor nomeada
stroke.width(3)               // largura do contorno
stroke.rgb(255, 0, 0)         // cor RGB
stroke.dash_array([5, 3])     // linha tracejada
stroke.dash_arrayf([4.5, 2.5]) // linha tracejada com medidas Float
stroke.none                   // sem contorno
```

### Combinando estilos

Use `style.join`{.gleam} para combinar preenchimento e contorno:

```gleam
image.circle(40, style.join([fill.red, stroke.black, stroke.width(2)]))
```

![](img:style_join)


## Combinando imagens

### Lado a lado (beside)

```gleam
image.beside(
  image.square(40, fill.red),
  image.square(40, fill.blue),
)
```

![](img:beside)

### Empilhadas (above)

```gleam
image.above(
  image.square(40, fill.red),
  image.square(40, fill.blue),
)
```

![](img:above)

### Sobrepostas (overlay)

```gleam
image.overlay(
  image.circle(20, fill.red),
  image.square(60, fill.blue),
)
```

![](img:overlay)

### Combinando uma lista de imagens

```gleam
image.combine(
  [image.square(40, fill.red), image.square(40, fill.blue), image.square(40, fill.green)],
  image.beside,
)
```


## Cenas

Cenas são imagens com um sistema de coordenadas fixo. O eixo y cresce para baixo.

```gleam
image.empty_scene(200, 200)
|> image.place_image(100, 100, image.circle(20, fill.red))
```

![](img:scene)

A função `place_image`{.gleam} posiciona uma imagem pelo seu centro. Use `place_image_align`{.gleam} para controlar o alinhamento.


## Transformações

```gleam
image.rotate(img, 45)            // rotacionar 45 graus
image.scale(img, 2)              // dobrar o tamanho
image.scale_xy(img, 2, 1)        // escalar diferente em x e y
image.flip_horizontal(img)       // espelhar horizontalmente
image.flip_vertical(img)         // espelhar verticalmente
image.crop(img, 10, 10, 80, 80)  // recortar
```


## Propriedades

```gleam
image.width(img)      // largura (Int)
image.height(img)     // altura (Int)
image.dimension(img)  // #(largura, altura)
image.center(img)     // #(x, y) do centro
```

## Comparação de imagens

O operador `==` compara como duas imagens foram construídas, então um
retângulo girado em 90 graus não é `==` ao retângulo com os lados trocados,
embora os dois pareçam iguais. `image.same` compara o que as imagens
desenham, pixel a pixel, e num teste `check.same` faz o mesmo:

```gleam
let r = image.rectangle(20, 10, fill.red)
image.rotate(r, 90) == image.rectangle(10, 20, fill.red)          // False
image.same(image.rotate(r, 90), image.rectangle(10, 20, fill.red)) // True
check.same(image.rotate(r, 90), image.rectangle(10, 20, fill.red))
```

Quando as imagens são diferentes, `check.same` desenha as duas, e `check.eq` as
mostra como texto.


## Sistema de coordenadas

No sgleam, o sistema de coordenadas segue a convenção padrão de telas:

- O ponto (0, 0) fica no canto superior esquerdo
- O eixo x cresce para a direita
- O eixo y cresce para baixo
