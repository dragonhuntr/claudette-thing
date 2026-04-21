use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Serialize;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use crate::bridge::BridgeCommand;
use crate::input::InputEvent;
use crate::state::{State, StateRx};

const BIND_ADDR: &str = "127.0.0.1:3847";

fn static_asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    let (bytes, ct): (&'static [u8], &str) = match path {
        "/fonts/Kinder-Child.ttf" => (include_bytes!("../assets/fonts/Kinder-Child.ttf"), "font/ttf"),
        "/bg.jpg" => (include_bytes!("../assets/bg.jpg"), "image/jpeg"),
        "/lib/cubismcore.js" => (include_bytes!("../assets/lib/cubismcore.min.js"), "application/javascript"),
        "/lib/pixi.js" => (include_bytes!("../assets/lib/pixi.min.js"), "application/javascript"),
        "/lib/live2d.js" => (include_bytes!("../assets/lib/live2d.min.js"), "application/javascript"),
        "/model/Canon.model3.json" => (include_bytes!("../assets/model/Canon.model3.json"), "application/json"),
        "/model/Canon.moc3" => (include_bytes!("../assets/model/Canon.moc3"), "application/octet-stream"),
        "/model/Canon.physics3.json" => (include_bytes!("../assets/model/Canon.physics3.json"), "application/json"),
        "/model/Canon.cdi3.json" => (include_bytes!("../assets/model/Canon.cdi3.json"), "application/json"),
        "/model/Canon.2048/texture_00.png" => (include_bytes!("../assets/model/Canon.2048/texture_00.png"), "image/png"),
        "/model/Motion/Angry.motion3.json" => (include_bytes!("../assets/model/Motion/Angry.motion3.json"), "application/json"),
        "/model/Motion/Calm.motion3.json" => (include_bytes!("../assets/model/Motion/Calm.motion3.json"), "application/json"),
        "/model/Motion/Discharge.motion3.json" => (include_bytes!("../assets/model/Motion/Discharge.motion3.json"), "application/json"),
        "/model/Motion/Discharge_idle.motion3.json" => (include_bytes!("../assets/model/Motion/Discharge_idle.motion3.json"), "application/json"),
        "/model/Motion/Flustered.motion3.json" => (include_bytes!("../assets/model/Motion/Flustered.motion3.json"), "application/json"),
        "/model/Motion/Frustrated.motion3.json" => (include_bytes!("../assets/model/Motion/Frustrated.motion3.json"), "application/json"),
        "/model/Motion/Lovestruck.motion3.json" => (include_bytes!("../assets/model/Motion/Lovestruck.motion3.json"), "application/json"),
        "/model/Motion/Pleased.motion3.json" => (include_bytes!("../assets/model/Motion/Pleased.motion3.json"), "application/json"),
        "/model/Motion/Recharge.motion3.json" => (include_bytes!("../assets/model/Motion/Recharge.motion3.json"), "application/json"),
        "/model/Motion/Sad.motion3.json" => (include_bytes!("../assets/model/Motion/Sad.motion3.json"), "application/json"),
        "/model/Motion/Surprised.motion3.json" => (include_bytes!("../assets/model/Motion/Surprised.motion3.json"), "application/json"),
        _ => return None,
    };
    Some((bytes, ct))
}

const INDEX_HTML: &str = r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<title>clawd</title>
<style>
  @font-face{
    font-family:"Kinder";
    src:url("/fonts/Kinder-Child.ttf") format("truetype");
    font-display:block;
  }
  *{margin:0;padding:0;box-sizing:border-box}
  html,body{width:100%;height:100%;overflow:hidden;background:#140a1e;color:#2b1f13;user-select:none;font-family:"Kinder","Comic Sans MS",system-ui,sans-serif}
  #canvas{position:absolute;left:0;top:0;width:100%;height:100%;display:block;z-index:1}
  #bubble{
    position:absolute;left:52%;right:22px;top:26px;bottom:26px;z-index:2;
    padding:22px 26px 22px 30px;
    background:linear-gradient(155deg,#fffdf6 0%,#f7ecd2 55%,#ead5a6 100%);
    border-radius:36px 36px 38px 14px;
    box-shadow:
      inset 0 3px 0 rgba(255,255,255,.95),
      inset 0 -3px 0 rgba(100,60,20,.14),
      0 14px 0 -8px rgba(0,0,0,.15),
      0 28px 40px rgba(0,0,0,.55),
      0 8px 18px rgba(0,0,0,.35);
    transform:scale(.15) translate(-30px,20px) rotate(-18deg);
    transform-origin:0 60%;
    opacity:0;
    transition:transform .28s cubic-bezier(.7,0,.84,0), opacity .22s ease-in;
    pointer-events:none;
    display:flex;flex-direction:column;gap:10px;
  }
  #bubble.show{
    transform:scale(1) translate(0,0) rotate(0);
    opacity:1;
    transition:transform .5s cubic-bezier(.34,1.7,.5,1), opacity .22s ease-out;
    pointer-events:auto;
    cursor:pointer;
  }
  #bubble.show:active{
    transform:scale(.97) translate(0,0) rotate(0);
    transition:transform .08s ease-in;
  }
  /* speech tail: two ovals pointing at the character */
  #bubble::before{
    content:"";position:absolute;left:-18px;top:62%;width:36px;height:26px;
    background:linear-gradient(155deg,#fffdf6,#f7ecd2);
    border-radius:60% 40% 40% 60% / 58% 42% 58% 42%;
    transform:rotate(-28deg);
    box-shadow:inset 0 2px 0 rgba(255,255,255,.9),-3px 8px 10px rgba(0,0,0,.28);
  }
  #bubble::after{
    content:"";position:absolute;left:-42px;top:78%;width:18px;height:14px;
    background:linear-gradient(155deg,#fffdf6,#f7ecd2);
    border-radius:50%;
    box-shadow:inset 0 1px 0 rgba(255,255,255,.9),-2px 4px 8px rgba(0,0,0,.22);
  }
  .shine{
    position:absolute;left:26px;right:36%;top:14px;height:7px;pointer-events:none;
    background:linear-gradient(90deg,rgba(255,255,255,.95),rgba(255,255,255,0));
    border-radius:4px;
  }
  #bub-name{
    font-size:40px;color:#9a3b6b;line-height:1;letter-spacing:.02em;
    padding-bottom:8px;
    border-bottom:2px dashed rgba(154,59,107,.22);
    flex:0 0 auto;
  }
  #bub-body{
    font-size:32px;line-height:1.2;color:#2b1f13;
    overflow:hidden;flex:1 1 auto;min-height:0;
  }
</style>
</head>
<body>
<canvas id="canvas"></canvas>
<div id="bubble">
  <div class="shine"></div>
  <div id="bub-name">Claudette</div>
  <div id="bub-body"></div>
</div>
<script src="/lib/cubismcore.js"></script>
<script src="/lib/pixi.js"></script>
<script src="/lib/live2d.js"></script>
<script>
(function(){
  var canvas = document.getElementById('canvas');
  var bubble = document.getElementById('bubble');
  var bubBody = document.getElementById('bub-body');

  // state → primary motion, with optional followup after 2.8s
  var STATE_MOTION = {
    connecting: 'Discharge_idle.motion3.json',
    waiting: 'Calm.motion3.json',
    connected: 'Pleased.motion3.json',
    notifications: 'Surprised.motion3.json'
  };
  var FOLLOWUP = { notifications: 'Flustered.motion3.json' };

  // chest-up portrait crop, offset onto the left half of the screen
  var FRAME = { zoom: 3.0, anchorX: 0.34, anchorY: 0.0 };

  var app = null, model = null, bgSprite = null, currentState = null;

  function boot(){
    app = new PIXI.Application({
      view: canvas, autoStart: true, resizeTo: window,
      backgroundColor: 0x140a1e, antialias: true, powerPreference: 'low-power'
    });

    var bgTex = PIXI.Texture.from('/bg.jpg');
    bgSprite = new PIXI.Sprite(bgTex);
    app.stage.addChild(bgSprite);
    bgTex.baseTexture.on('loaded', fitBg);
    bgTex.baseTexture.on('update', fitBg);
    fitBg();

    PIXI.live2d.Live2DModel.from('/model/Canon.model3.json').then(function(m){
      model = m;
      app.stage.addChild(model);
      fit();
      fitBg();
      window.addEventListener('resize', function(){ fit(); fitBg(); });
      if(currentState) playState(currentState);
      app.ticker.add(tickLipSync);
    });
  }

  // irregular mouth flap while bubble is visible — no audio, just reads as talking
  var lipValue = 0, lipTarget = 0, lipCooldown = 0;
  function tickLipSync(){
    if(!model) return;
    if(currentState === 'notifications'){
      if(lipCooldown-- <= 0){
        lipTarget = 0.15 + Math.random() * 0.75;
        lipCooldown = 5 + (Math.random() * 6) | 0;
      }
    } else {
      lipTarget = 0;
    }
    lipValue += (lipTarget - lipValue) * 0.35;
    try { model.internalModel.coreModel.setParameterValueById('ParamMouthOpenY', lipValue); } catch(_){}
  }

  function fitBg(){
    if(!bgSprite || !app) return;
    var W = window.innerWidth, H = window.innerHeight;
    var tex = bgSprite.texture;
    if(!tex.width || !tex.height) return;
    var scale = Math.max(W / tex.width, H / tex.height);
    bgSprite.scale.set(scale);
    bgSprite.x = (W - tex.width * scale) / 2;
    bgSprite.y = (H - tex.height * scale) / 2;
  }

  function fit(){
    if(!model || !app) return;
    var W = window.innerWidth, H = window.innerHeight;
    model.scale.set(1);
    if(!model.width || !model.height) return;
    var scale = Math.min(W / model.width, H / model.height) * FRAME.zoom;
    model.scale.set(scale);
    model.x = W * FRAME.anchorX - model.width / 2;
    model.y = H * FRAME.anchorY;
  }

  function playState(name){
    if(!model) return;
    var primary = STATE_MOTION[name];
    if(primary) model.motion(primary, 0, 3);
    var followup = FOLLOWUP[name];
    if(followup){
      setTimeout(function(){
        if(currentState === name) model.motion(followup, 0, 3);
      }, 2800);
    }
  }

  function setState(name){
    if(name === currentState) return;
    currentState = name;
    if(model) playState(name);
  }

  function dismiss(){
    if(currentState === 'notifications') fetch('/api/clear-notifications', {method:'POST'});
  }

  bubble.addEventListener('click', dismiss);
  document.addEventListener('keydown', function(e){
    if(e.key === 'Enter' || e.key === 'Escape' || e.key === ' '){ e.preventDefault(); dismiss(); }
  });

  var src = new EventSource('/events');
  src.onmessage = function(ev){
    var data = JSON.parse(ev.data);
    setState(data.screen);
    var n = data.notification;
    if(data.screen === 'notifications' && n){
      bubBody.textContent = n.body || n.subtitle || n.title || '';
      bubble.classList.add('show');
    } else {
      bubble.classList.remove('show');
    }
  };

  boot();
})();
</script>
</body>
</html>
"#;

pub async fn run(
    state_rx: StateRx,
    input_rx: mpsc::Receiver<InputEvent>,
    tx_out: mpsc::Sender<BridgeCommand>,
) -> Result<()> {
    let listener = bind_listener(BIND_ADDR)
        .with_context(|| format!("bind webui on {BIND_ADDR}"))?;
    tracing::info!("web UI listening on http://{BIND_ADDR}");

    tokio::spawn(handle_input(state_rx.clone(), input_rx, tx_out.clone()));

    if let Err(err) = launch_chromium() {
        tracing::warn!("chromium launch: {err}");
    }

    loop {
        let (stream, _) = listener.accept().await.context("accept connection")?;
        let state_rx = state_rx.clone();
        let tx_out = tx_out.clone();
        tokio::spawn(async move {
            if let Err(err) = handle_connection(stream, state_rx, tx_out).await {
                tracing::debug!("webui connection: {err}");
            }
        });
    }
}

fn bind_listener(addr: &str) -> Result<TcpListener> {
    let addr = addr.parse::<std::net::SocketAddr>()?;
    let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
    socket.set_reuse_address(true)?;
    socket.bind(&addr.into())?;
    socket.listen(128)?;
    socket.set_nonblocking(true)?;
    Ok(TcpListener::from_std(socket.into())?)
}

async fn handle_connection(
    mut stream: TcpStream,
    state_rx: StateRx,
    tx_out: mpsc::Sender<BridgeCommand>,
) -> Result<()> {
    let mut buf = Vec::with_capacity(4096);
    loop {
        let mut chunk = [0_u8; 2048];
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if find_header_end(&buf).is_some() {
            break;
        }
        if buf.len() > 64 * 1024 {
            return Err(anyhow::anyhow!("request too large"));
        }
    }

    let head = String::from_utf8_lossy(&buf);
    let request_line = head.split("\r\n").next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or("/");

    match (method, path) {
        ("GET", "/") => {
            write_response(&mut stream, "200 OK", "text/html; charset=utf-8", INDEX_HTML.as_bytes())
                .await
        }
        ("GET", "/events") => stream_events(stream, state_rx).await,
        ("POST", "/api/clear-notifications") => {
            let _ = tx_out.send(BridgeCommand::ClearNotifications).await;
            write_response(&mut stream, "204 No Content", "text/plain", b"").await
        }
        ("GET", p) => match static_asset(p) {
            Some((bytes, ct)) => write_response(&mut stream, "200 OK", ct, bytes).await,
            None => write_response(&mut stream, "404 Not Found", "text/plain", b"not found").await,
        },
        _ => write_response(&mut stream, "404 Not Found", "text/plain", b"not found").await,
    }
}

async fn stream_events(mut stream: TcpStream, mut state_rx: StateRx) -> Result<()> {
    let header = concat!(
        "HTTP/1.1 200 OK\r\n",
        "Content-Type: text/event-stream\r\n",
        "Cache-Control: no-store\r\n",
        "Connection: keep-alive\r\n\r\n"
    );
    stream.write_all(header.as_bytes()).await?;
    stream
        .write_all(format!("data: {}\n\n", state_payload(&state_rx.borrow())?).as_bytes())
        .await?;
    stream.flush().await?;

    let mut heartbeat = tokio::time::interval(Duration::from_secs(10));
    loop {
        tokio::select! {
            changed = state_rx.changed() => {
                changed?;
                let data = state_payload(&state_rx.borrow())?;
                stream.write_all(format!("data: {data}\n\n").as_bytes()).await?;
                stream.flush().await?;
            }
            _ = heartbeat.tick() => {
                stream.write_all(b": keepalive\n\n").await?;
                stream.flush().await?;
            }
        }
    }
}

async fn handle_input(
    state_rx: StateRx,
    mut input_rx: mpsc::Receiver<InputEvent>,
    tx_out: mpsc::Sender<BridgeCommand>,
) {
    while input_rx.recv().await.is_some() {
        if !state_rx.borrow().notifications.is_empty() {
            let _ = tx_out.send(BridgeCommand::ClearNotifications).await;
        }
    }
}

fn launch_chromium() -> Result<()> {
    if std::env::var_os("CLAWD_NO_CHROMIUM").is_some() {
        return Ok(());
    }

    if !std::path::Path::new("/run/wayland/wayland-0").exists() {
        tracing::warn!("wayland runtime not present; skipping chromium launch");
        return Ok(());
    }

    let _ = Command::new("supervisorctl")
        .args(["stop", "superbird", "chromium"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("killall")
        .arg("chrome")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    Command::new("/usr/bin/chromium-browser/chrome")
        .env("XDG_RUNTIME_DIR", "/run/wayland")
        .env("WAYLAND_DISPLAY", "wayland-0")
        .env("XDG_CACHE_HOME", "/var/cache")
        .env("BREAKPAD_DUMP_LOCATION", "/var/cache/chrome_storage/Crash Reports")
        .env("CHROME_HEADLESS", "1")
        .env("GOOGLE_API_KEY", "no")
        .env("GOOGLE_DEFAULT_CLIENT_ID", "no")
        .env("GOOGLE_DEFAULT_CLIENT_SECRET", "no")
        .args([
            "--no-sandbox",
            "--in-process-gpu",
            "--remote-debugging-port=2222",
            "--app=http://127.0.0.1:3847",
            "--kiosk",
            "--noerrdialogs",
            "--disable-session-crashed-bubble",
            "--disable-infobars",
            "--disable-pinch",
            "--overscroll-history-navigation=0",
            "--allow-file-access-from-files",
            "--user-data-dir=/var/cache/chrome_storage",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("spawn chromium app")?;

    tracing::info!("launched chromium app against http://{BIND_ADDR}");
    Ok(())
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|window| window == b"\r\n\r\n")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiNotification<'a> {
    title: &'a str,
    subtitle: &'a str,
    body: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiState<'a> {
    screen: &'static str,
    notification: Option<UiNotification<'a>>,
}

fn state_payload(state: &State) -> Result<String> {
    let screen = if !state.bridge_connected {
        "connecting"
    } else if !state.notifications.is_empty() {
        "notifications"
    } else if !state.cmux_connected {
        "waiting"
    } else {
        "connected"
    };

    serde_json::to_string(&UiState {
        screen,
        notification: state.notifications.first().map(|n| UiNotification {
            title: &n.title,
            subtitle: &n.subtitle,
            body: &n.body,
        }),
    })
    .context("serialize web UI state")
}
