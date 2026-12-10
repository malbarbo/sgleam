# Protocolo Sarcade ↔ runtime

Este contrato liga o servidor do Sarcade ao runtime do sgleam (e do
spython). O formato das mensagens é o do crate `sinteract`, módulo `wire`,
e o schema em `sinteract/schema/*.capnp` é a fonte da verdade. As regras da
sala ficam em `sinteract::server::ServerCore`. Este documento diz como o
servidor usa os dois.

O servidor não precisa conhecer Cap'n Proto. Ele depende só do `sinteract`,
sem as features de tela, e chama o `ServerCore` para cada coisa que
acontece. O `ServerCore` não faz E/S e não tem relógio. A E/S e o timer
ficam com o Tokio.

```toml
sinteract = { git = "...", default-features = false }
```

## Os três lados

- A **engine** é o processo do jogo (`sgleam server jogo.gleam`). Ela roda o
  programa, lê a sessão no fd 3 e escreve os frames no fd 4. Do lado dela,
  o `sinteract` oferece o `Session`, que transforma os bytes do fd 3 nos
  eventos do jogo e escreve os frames com as imagens deles.
- A **view** é o navegador. Ela desenha os frames e manda a entrada pelo
  WebSocket.
- O **servidor** é o Sarcade. Ele é dono da sessão, faz o lobby, diz à
  engine quem joga e repassa a entrada de cada view com o número do
  jogador.

Cada lado escreve a sua própria mensagem raiz do schema `protocol.capnp`:

| quem escreve | raiz            | mágica | braços                                          |
|--------------|-----------------|--------|-------------------------------------------------|
| engine       | `EngineMessage` | `SIE1` | `hello`, `asset`, `frame`, `tickTaken`          |
| servidor     | `ServerMessage` | `SIS1` | `start`, `event`, `tick`, `lost`                |
| view         | `ViewMessage`   | —      | só o campo `event`                              |

O `EngineMessage` tem ainda o braço `forget`, que só o servidor escreve,
para a view. A view só fala pelo WebSocket, então não tem mágica.

Nenhuma mensagem encerra a sessão. O fim do fluxo encerra, o fim de um
pipe ou o close de um WebSocket, o que cobre também um lado que cai.

## Processo e ciclo de vida

Cada partida tem um processo de engine. O servidor cria dois pipes e os
entrega à engine como fd 3 e fd 4, com `SINTERACT_SESSION=1` no ambiente.
A engine lê as mensagens do servidor (`SIS1`) no fd 3 e escreve as suas
(`SIE1`) no fd 4. Os números são fixos, porque as permissões do Deno já
nomeiam `/dev/fd/3` e `/dev/fd/4`. O crate `command-fds` põe os pipes no
lugar. O `Command` guarda as pontas da engine, então o servidor o descarta
logo depois do `spawn`. Senão, o servidor guarda a ponta de escrita do fd 4
e nunca vê o fim dele.

O `stdin`, o `stdout` e o `stderr` ficam livres para o programa. Um `print`
do aluno não passa pelos pipes da sessão e não estraga a partida. O
servidor pode guardar o `stdout` e o `stderr` como log.

A engine não tem relógio. Cada passo do jogo começa com uma leitura
bloqueante do fd 3, e sem `tick` o jogo espera.

A sala passa por cinco fases:

1. Ela espera o `hello` da engine, a primeira mensagem do fd 4, que diz
   quantos jogadores o jogo aceita. Uma primeira mensagem que não é um
   `hello` encerra a sala (`EngineError::NoHello`).
2. Com o `hello`, ela espera o início. O lobby é do servidor, e o
   `ServerCore::players()` diz a faixa de jogadores que ele aceita.
3. O `start` começa o jogo com os jogadores do lobby. Os jogadores são os
   mesmos até o fim.
4. O `close` do servidor para de escrever no fd 3. O servidor fecha o
   fd 3, e o fim dele diz à engine que acabe. A engine ainda pode mandar os
   últimos frames.
5. A sala acaba (`is_over`) quando o fd 4 chega ao fim, ou quebra com um
   cabeçalho inválido ou com o fim no meio de uma mensagem.

A engine também pode sair sozinha, e o fim do fd 4 acaba a sala do mesmo
jeito. Quando a sala acaba, cada view recebe o último frame e depois
`Gone`, e o servidor fecha o WebSocket. O servidor espera um pouco e mata o
processo se ele não sair. Depois de um fluxo quebrado, a engine pode seguir
viva e bloqueada numa escrita, então o servidor fecha o fd 3 ou mata o
processo.

## Framing

Nos pipes, cada mensagem tem um cabeçalho de 8 bytes na frente do payload
Cap'n Proto:

```text
+-----------------+------------------+----------------+
| mágica: 4 bytes | tamanho: u32 LE  | payload        |
| SIE1 ou SIS1    | múltiplo de 8    | tamanho bytes  |
+-----------------+------------------+----------------+
```

O limite do tamanho é 64 MiB e é verificado antes da alocação. O
`ServerCore` faz o framing dos dois pipes. Ele escreve os cabeçalhos do
fd 3 e separa as mensagens do fd 4, então o servidor passa os bytes como
chegaram, em pedaços de qualquer tamanho.

No WebSocket não há cabeçalho. Cada mensagem binária do WebSocket é um
payload inteiro, e a versão vai no subprotocolo, `sinteract.v1`. O
payload da engine vai ao navegador como chegou, e o payload da view vai
ao `ServerCore` como chegou.

O `player` é o número do jogador na partida, a partir de 1, a posição dele
nos membros do `start`. Ele vai no primeiro campo do payload das mensagens
que falam de um jogador:

- o `event` do servidor leva o jogador;
- o `frame` da engine leva o jogador que o recebe, ou 0 para todos.

A view não diz quem é, porque o servidor sabe pela conexão.

## O `ServerCore`

```rust
use sinteract::server::{Conn, EngineError, Next, ServerCore};

let mut core = ServerCore::new();
let errors: Vec<EngineError> = core.from_engine(&bytes); // bytes do fd 4
core.players();                           // a faixa do hello, para o lobby
core.start(&nicknames)?;                  // o fim do lobby
let conn: Conn = core.connect(player)?;   // uma view com o token do jogador
core.from_view(conn, &payload)?;          // uma mensagem do WebSocket
core.tick();                              // pelo timer
core.take_engine_output(&mut buf);        // bytes para o fd 3, ou false
match core.next_for(conn) {               // o que mandar à view
    Next::Send(payload) => { /* uma mensagem binária */ }
    Next::Idle => { /* esperar */ }
    Next::Gone => { /* fechar o WebSocket */ }
}
core.leave(conn);                         // a conexão caiu
core.close();                             // o servidor encerra
core.engine_ended();                      // o fd 4 acabou
core.is_over();                           // a engine acabou
```

O core escreve as mensagens para a engine num buffer, na ordem das
chamadas. O `take_engine_output(&mut buf)` move tudo para o fim de `buf`,
e o servidor escreve `buf` no fd 3. Se uma task só leva a saída, a ordem no
fd 3 é a ordem do lock. Depois do `close`, ou no fim da sala, ele devolve
`false`, e a task fecha o fd 3.

### O lobby e os jogadores

- O core não tem lobby. Depois do `hello`, o `players()` devolve a faixa
  de jogadores do jogo, de 1 a 1024, e o lobby do servidor junta os
  apelidos.
- O `start(&nicknames)` numera os jogadores a partir de 1, na ordem da
  lista, e manda o `start` à engine. Ele recusa um número de jogadores
  fora da faixa, um `start` antes do `hello` e um segundo `start`
  (`StartError`).
- O `start` tira os caracteres de controle do apelido e o corta em 64
  bytes. O apelido vem do login ou do lobby, nunca da engine.
- Depois do `start`, o servidor dá a cada jogador um token, como 16 bytes
  aleatórios no link do jogador, e a página guarda o token no
  `sessionStorage`. O servidor confere o token e chama
  `connect(player)`, na primeira vez e depois de uma queda.
- O `connect` devolve um `Conn` novo. A conexão anterior do mesmo lugar
  recebe `Gone` e não muda mais nada, mesmo que para o servidor ela ainda
  pareça viva. O `connect` devolve `None` antes do `start`, para um
  jogador que não existe e no fim da sala.
- O `leave(conn)` diz que o WebSocket fechou. O lugar fica, e a engine
  continua vendo o jogador. Um segundo `leave`, ou o `leave` de uma
  conexão antiga, não faz nada.

### O ritmo e o fim

- O `tick` manda à engine a hora de desenhar os próximos frames, só no
  jogo. Um timer do servidor chama o `tick`, e o ritmo não sofre com o
  atraso do WebSocket de nenhum jogador.
- A engine responde a cada `tick` com um `tickTaken`, e o core só manda o
  próximo `tick` depois dele. Uma engine mais lenta que o timer não
  acumula `tick`. O `Session` escreve o `tickTaken` sozinho.
- O `close` para de escrever no fd 3 e descarta o que o servidor ainda não
  levou. O core segue lendo o fd 4, e os últimos frames ainda chegam às
  views.
- O `is_over` diz que a engine acabou. O timer e a task do fd 4 param aí.

### A view

- O `from_view` recusa um payload acima de 64 KiB (`MAX_VIEW_BYTES`), e
  devolve um `ViewError` para um payload que não decodifica. Um braço de
  um schema mais novo é descartado.
- Um `event` vai à engine com o número do jogador da conexão, e a view
  nunca escolhe em nome de quem joga. Antes do `start` e depois do
  `close`, a entrada é descartada, assim como a de uma conexão antiga.
- O core guarda as teclas e os botões que a view segura. Quando a view
  sai, ou quando outra conexão toma o lugar, a engine recebe um `Up` de
  cada um, e nenhuma tecla fica presa. Um `Down` de uma tecla nova com 32
  teclas seguras é descartado.

As raízes `ViewMessage` e `ServerMessage` são diferentes, então o core
decodifica e codifica de novo cada entrada. Isso custa pouco, e é o ponto
onde o número do jogador entra. Um evento de um braço que o `sinteract` do
servidor não conhece só passa depois que o servidor atualiza o
`sinteract`.

### A engine

O core olha o braço de cada mensagem do fd 4, o jogador de um frame e os
ids das imagens dele, sem decodificar o resto da cena:

- O **`hello`** vem primeiro e uma vez. Um segundo `hello` é descartado
  (`EngineError::SecondHello`).
- Um **`asset`** é uma imagem, PNG, JPEG, GIF ou WebP, que os frames
  seguintes desenham pelo `id`. Uma imagem de outro formato ou acima de
  2048×2048 pixels é recusada (`EngineError::Asset`), assim como um `id`
  que já nomeia um asset vivo (`EngineError::LiveId`).
- Um **`frame`** é uma cena inteira, para um jogador ou para todos. Vale só
  o mais novo. Enquanto o WebSocket de um jogador está ocupado, um frame
  novo substitui o que esperava, e uma conexão lenta pula frames sem
  atrasar as outras. O core guarda o último frame de cada jogador, e uma
  view que conecta começa por ele.
- Um frame para todos antes do `start` não chega a tela nenhuma e é
  descartado. Um frame para um jogador que não existe é um erro
  (`EngineError::NoSeat`).
- Um **`tickTaken`** libera o próximo `tick`.
- Um `forget` da engine é um erro (`EngineError::Forget`).
- Um payload que não decodifica volta como `EngineError::Payload`, e o
  fluxo segue. Um fluxo quebrado volta como `EngineError::Broken`, e a sala
  acaba.

### Os limites das imagens

Cada view decodifica um asset a 4 bytes por pixel, e o servidor guarda os
bytes de cada asset e os manda a cada view. Os assets vivos de uma sala
ficam abaixo de dois limites, 8 imagens de 2048×2048 pixels
(`MAX_LIVE_PIXELS`) e 48 MiB (`MAX_LIVE_BYTES`).

A cada frame, o core marca os assets que o frame desenha e, se a sala
passa dos limites, descarta os que os frames usaram há mais tempo, e os do
frame atual por último. Uma engine que cabe nos limites a cada frame nunca
perde uma imagem que desenha. O core não separa os jogadores, porque as
views de uma sala quase sempre desenham as mesmas imagens. A engine recebe
um `lost` para cada asset descartado. Um asset que não cabe ao lado dos que chegaram depois do último
frame é perdido na hora. Antes do `start`, os `lost` esperam o `start`.

A engine não cuida disso. O `Session::write_frame` manda cada imagem uma
vez, antes do primeiro frame que a desenha, e manda de novo, com outro `id`,
uma imagem que o servidor perdeu. Um frame cujas imagens juntas passam dos
limites não sai (`FrameError::Full`), porque o servidor perderia uma
delas a cada frame. O front end chama `asset::fit_image` quando carrega uma
imagem, e uma imagem acima de 2048×2048 pixels é reduzida.

### O que vai para cada view

O `next_for(conn)` devolve, em ordem:

1. um `forget` para cada asset que a view tem e que nem o frame na tela
   dela nem o próximo frame desenham;
2. os assets do próximo frame que a view ainda não tem;
3. o frame mais novo que a view ainda não recebeu;
4. no fim da sala, depois do último frame, e para uma conexão antiga,
   `Gone`, e `Idle` nos outros casos.

Os assets vêm antes do frame, então um asset chega antes do frame que o
usa. O frame guarda os assets que desenha como eram na chegada, então uma
view atrasada recebe os assets mesmo depois que o core os descartou. O
`forget` mantém a memória da view no limite, como o `lost` faz com a
engine. O `Next::Send` leva um `Arc<[u8]>`, e o frame para todos é um `Arc`
só. O `Bytes::from_owner` o põe numa mensagem do axum sem cópia.

### Como acordar as tasks

O core fica atrás de um `std::sync::Mutex`, e nenhuma chamada espera.

- A task do fd 3 acorda com um `Notify::notify_one` depois de toda
  chamada que deixa saída. O `notify_waiters` perde o aviso quando a task
  ainda não está esperando.
- As tasks das views acordam com um `watch` da sala toda, depois de
  `from_engine`, `engine_ended`, `leave` e `connect`. Cada task assina o
  `watch` antes do primeiro `next_for`.

O esboço abaixo acorda as duas depois de toda chamada, o que é simples e
correto.

## Conexão e queda

- A view manda um `resize` como primeiro evento de cada conexão, para que
  a engine saiba o tamanho dela.
- O servidor usa o ping e o pong do WebSocket. O navegador responde ao
  ping sozinho, até numa aba em segundo plano, então não há mensagem de
  keep-alive.
- Quando a conexão cai, o servidor chama `leave`. O jogador continua na
  partida, e a engine recebe o `Up` das teclas que ele segurava. Quem volta
  traz o mesmo token, o servidor chama `connect`, e a view recebe de novo
  os assets e o frame mais novo do jogador. A view também manda o `up` das
  teclas apertadas quando perde o foco.
- O que o servidor diz à view fora do jogo, como o motivo do fim, vai no
  código e no motivo do close do WebSocket, ou em mensagens de texto. As
  mensagens binárias são só da engine.

## Exemplo completo do servidor

Um esboço com axum que compila com `sinteract` sem features, `tokio`,
`axum` (feature `ws`), `bytes`, `futures`, `rand` e `command-fds` (feature
`tokio`). Ele tem uma task no fd 3, uma no fd 4, uma no timer do `tick` e
uma por WebSocket. O `POST /join?nick=` põe um apelido no lobby, o
`POST /start` começa a partida e devolve o link de cada jogador, e o
`GET /play?token=` abre o WebSocket.

```rust
use std::collections::HashMap;
use std::io;
use std::num::NonZeroU32;
use std::os::fd::OwnedFd;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message as Ws, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bytes::Bytes;
use command_fds::{CommandFdExt, FdMapping};
use futures::{SinkExt, StreamExt};
use sinteract::server::{MAX_VIEW_BYTES, Next, ServerCore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::pipe;
use tokio::process::{Child, Command};
use tokio::sync::{Notify, watch};
use tokio::time::MissedTickBehavior;

/// A sala: o core atrás de um Mutex, os dois jeitos de acordar as tasks, o
/// lobby e o token de cada jogador.
struct Room {
    core: Mutex<ServerCore>,
    /// Acorda a task que escreve no fd 3.
    to_engine: Notify,
    /// Acorda as tasks das views.
    views: watch::Sender<()>,
    /// Os apelidos de quem espera o início, na ordem de chegada.
    lobby: Mutex<Vec<String>>,
    /// O jogador de cada token, depois do início.
    tokens: Mutex<HashMap<String, NonZeroU32>>,
}

impl Room {
    /// Chama o core e acorda quem pode ter algo novo.
    fn with<T>(&self, f: impl FnOnce(&mut ServerCore) -> T) -> T {
        let out = f(&mut self.core.lock().unwrap());
        self.to_engine.notify_one();
        self.views.send_replace(());
        out
    }
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let (engine_reads, fd3) = io::pipe()?;
    let (fd4, engine_writes) = io::pipe()?;
    let child = {
        // O Command guarda as pontas da engine. Ele sai do escopo aqui, senão
        // o servidor nunca veria o fim do fd 4.
        let mut command = Command::new("sgleam");
        command
            .args(["server", "jogo.gleam"])
            .env("SINTERACT_SESSION", "1")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .fd_mappings(vec![
                FdMapping { parent_fd: OwnedFd::from(engine_reads), child_fd: 3 },
                FdMapping { parent_fd: OwnedFd::from(engine_writes), child_fd: 4 },
            ])
            .map_err(io::Error::other)?;
        command.spawn()?
    };
    let fd3 = pipe::Sender::from_owned_fd(OwnedFd::from(fd3))?;
    let fd4 = pipe::Receiver::from_owned_fd(OwnedFd::from(fd4))?;
    let room = Arc::new(Room {
        core: Mutex::default(),
        to_engine: Notify::new(),
        views: watch::channel(()).0,
        lobby: Mutex::default(),
        tokens: Mutex::default(),
    });
    tokio::spawn(write_engine(room.clone(), fd3));
    let reader = tokio::spawn(read_engine(room.clone(), fd4, child));
    tokio::spawn(tick(room.clone()));
    let app = Router::new()
        .route("/join", post(join))
        .route("/start", post(start))
        .route("/play", get(upgrade))
        .with_state(room.clone());
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await?;
    tokio::select! {
        r = axum::serve(listener, app) => r?,
        _ = tokio::signal::ctrl_c() => {
            room.with(ServerCore::close);
            let _ = reader.await; // a engine ainda manda a tela final
        }
    }
    Ok(())
}

/// Leva ao fd 3 o que o core escreveu para a engine, na ordem do lock.
async fn write_engine(room: Arc<Room>, mut fd3: pipe::Sender) {
    let mut buf = Vec::new();
    loop {
        if !room.core.lock().unwrap().take_engine_output(&mut buf) {
            return; // fecha o fd 3, e a engine lê o fim da sessão
        }
        if buf.is_empty() {
            room.to_engine.notified().await;
        } else if fd3.write_all(&buf).await.is_err() {
            return;
        } else {
            buf.clear();
        }
    }
}

/// Passa os bytes do fd 4 ao core até a sala acabar, e espera a engine sair.
async fn read_engine(room: Arc<Room>, mut fd4: pipe::Receiver, mut child: Child) {
    let mut buf = vec![0; 64 * 1024];
    while !room.with(|core| core.is_over()) {
        let errors = match fd4.read(&mut buf).await {
            Ok(0) | Err(_) => room.with(|core| core.engine_ended()).into_iter().collect(),
            Ok(n) => room.with(|core| core.from_engine(&buf[..n])),
        };
        for e in errors {
            eprintln!("engine: {e}");
        }
    }
    if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
}

/// O tick a 30 Hz. Um tick atrasado não vira rajada.
async fn tick(room: Arc<Room>) {
    let mut every = tokio::time::interval(Duration::from_millis(33));
    every.set_missed_tick_behavior(MissedTickBehavior::Skip);
    while !room.with(|core| core.is_over()) {
        every.tick().await;
        room.with(ServerCore::tick);
    }
}

/// Põe um apelido no lobby.
async fn join(Query(q): Query<HashMap<String, String>>, State(room): State<Arc<Room>>) {
    let nickname = q.get("nick").cloned().unwrap_or_default();
    room.lobby.lock().unwrap().push(nickname);
}

/// Começa a partida com quem está no lobby, e devolve o link de cada um.
async fn start(State(room): State<Arc<Room>>) -> Response {
    let lobby = std::mem::take(&mut *room.lobby.lock().unwrap());
    if let Err(e) = room.with(|core| core.start(&lobby)) {
        *room.lobby.lock().unwrap() = lobby;
        return (StatusCode::CONFLICT, e.to_string()).into_response();
    }
    let mut tokens = room.tokens.lock().unwrap();
    let mut links = String::new();
    for (player, nickname) in (1..).map_while(NonZeroU32::new).zip(&lobby) {
        let token = format!("{:032x}", rand::random::<u128>());
        links += &format!("{nickname}: /play?token={token}\n");
        tokens.insert(token, player);
    }
    links.into_response()
}

async fn upgrade(
    ws: WebSocketUpgrade,
    Query(q): Query<HashMap<String, String>>,
    State(room): State<Arc<Room>>,
) -> Response {
    let player = q.get("token").and_then(|t| room.tokens.lock().unwrap().get(t).copied());
    let Some(player) = player else {
        return StatusCode::FORBIDDEN.into_response();
    };
    ws.protocols(["sinteract.v1"])
        .max_message_size(MAX_VIEW_BYTES)
        .on_upgrade(move |socket| play(socket, room, player))
}

/// Uma view: manda o que o core tem para ela e passa a entrada ao core.
async fn play(socket: WebSocket, room: Arc<Room>, player: NonZeroU32) {
    let mut wake = room.views.subscribe(); // antes do primeiro next_for
    let Some(conn) = room.with(|core| core.connect(player)) else {
        return; // a sala acabou
    };
    let (mut sink, mut stream) = socket.split();
    let outgoing = async {
        loop {
            let next = room.core.lock().unwrap().next_for(conn);
            match next {
                Next::Send(payload) => {
                    if sink.send(Ws::Binary(Bytes::from_owner(payload))).await.is_err() {
                        return;
                    }
                }
                Next::Idle => {
                    if wake.changed().await.is_err() {
                        return;
                    }
                }
                Next::Gone => {
                    let _ = sink.close().await;
                    return;
                }
            }
        }
    };
    let incoming = async {
        while let Some(Ok(message)) = stream.next().await {
            let Ws::Binary(payload) = message else { continue };
            if let Err(e) = room.with(|core| core.from_view(conn, &payload)) {
                eprintln!("jogador {player}: {e}");
            }
        }
    };
    tokio::select! {
        _ = outgoing => {}
        _ = incoming => {}
    }
    room.with(|core| core.leave(conn));
}
```

O esboço deixa de fora:
- o ping do WebSocket;
- o `stdout` e o `stderr` da engine como log;
- quem pode chamar o `start`, e a faixa de `players()` no lobby.

## O lado da engine

A engine manda o `hello`, lê o fd 3 com o `Session` e escreve no fd 4 com
o `Session::write_frame`:

```rust
use sinteract::session::{Session, SessionEvent};
use sinteract::wire::to_view::{self, PlayerRange};

// SAFETY: SINTERACT_SESSION diz que o pai abriu o fd 3 e o fd 4.
let (mut from_server, to_view) = unsafe { (File::from_raw_fd(3), File::from_raw_fd(4)) };
let mut to_view = BufWriter::new(to_view);
to_view::write_hello(&mut to_view, PlayerRange::new(1, 4).unwrap())?;
let mut session = Session::new();
loop {
    match session.wait(&mut from_server, &mut to_view)? {
        SessionEvent::Start(nicknames) => mundo.start(nicknames), // o jogador 1 é o primeiro
        SessionEvent::Tick => {
            for p in mundo.jogadores() {
                session.write_frame(&mut to_view, Some(p), &mundo.cena_de(p))?;
            }
        }
        SessionEvent::Input { player, event } => mundo.on_input(player, event),
        SessionEvent::Error(e) => eprintln!("{e}"), // mensagem estragada, a sessão segue
        SessionEvent::End(_) => break,              // o fd 3 acabou
    }
}
```

O `Start` vem antes de qualquer outro evento, e uma vez. O `Tick` vem só
do `tick` do servidor, e o `Session::wait` escreve o `tickTaken` no fd 4
antes de entregar o `Tick`. Um movimento do mouse ou um `resize` que ainda
não foi lido é substituído pelo mais novo do mesmo jogador, sem passar por
cima da entrada de outro jogador. O `Session` guarda os `lost` do servidor
e manda de novo a imagem perdida no próximo `write_frame` que a desenha. O
`examples/engine.rs` do `sinteract` é uma engine completa.

## O que o navegador mostra

Os frames são cenas do `sinteract`, e não SVG. Há dois caminhos:

- o servidor converte a cena em SVG com o renderer `svg` do `sinteract` e
  manda o SVG ao navegador, que é o que o Sarcade já mostra hoje;
- o navegador decodifica a cena e desenha num canvas, com um decodificador
  JS ou com o `sinteract` em wasm, cujo `to_view::Reader` guarda as imagens
  dos assets e devolve cada frame como uma `Scene` com as imagens.

Essa decisão está em aberto.
