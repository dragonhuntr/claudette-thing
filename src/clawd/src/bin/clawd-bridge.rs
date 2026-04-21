use std::env;
use std::path::PathBuf;
use std::process::Command as SyncCommand;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
#[cfg(unix)]
use tokio::net::UnixStream;
use tokio_tungstenite::{
    connect_async,
    tungstenite::Message,
    MaybeTlsStream, WebSocketStream,
};
use tracing_subscriber::EnvFilter;
use url::Url;
use uuid::Uuid;

const DEFAULT_DEVICE_URL: &str = "ws://127.0.0.1:47821/ws";
const DEFAULT_POLL_MS: u64 = 1_000;
const PROTOCOL_VERSION: u32 = 1;

type DeviceSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type DeviceWrite = futures::stream::SplitSink<DeviceSocket, Message>;

#[derive(Clone, Debug)]
struct Config {
    device_url: Url,
    adb_bin: String,
    cmux_bin: String,
    cmux_socket_path: PathBuf,
    cmux_socket_password: String,
    poll_interval: Duration,
    no_adb_forward: bool,
}

impl Config {
    fn from_args() -> Result<Self> {
        let mut device_url = Url::parse(DEFAULT_DEVICE_URL).unwrap();
        let mut adb_bin = env::var("CLAWD_ADB_BIN").unwrap_or_else(|_| "adb".to_string());
        let mut cmux_bin = env::var("CLAWD_CMUX_BIN").unwrap_or_else(|_| "cmux".to_string());
        let mut cmux_socket_path = detect_socket_path();
        let mut cmux_socket_password = env::var("CLAWD_CMUX_SOCKET_PASSWORD")
            .or_else(|_| env::var("CMUX_SOCKET_PASSWORD"))
            .unwrap_or_default();
        let mut poll_interval = Duration::from_millis(DEFAULT_POLL_MS);
        let mut no_adb_forward = false;

        let mut args = env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--device-url" => {
                    let value = args.next().context("missing value for --device-url")?;
                    device_url = Url::parse(&value).context("parse --device-url")?;
                }
                "--adb-bin" => {
                    adb_bin = args.next().context("missing value for --adb-bin")?;
                }
                "--cmux-bin" => {
                    cmux_bin = args.next().context("missing value for --cmux-bin")?;
                }
                "--cmux-socket-path" => {
                    let value = args.next().context("missing value for --cmux-socket-path")?;
                    cmux_socket_path = PathBuf::from(value);
                }
                "--cmux-socket-password" => {
                    cmux_socket_password = args
                        .next()
                        .context("missing value for --cmux-socket-password")?;
                }
                "--poll-ms" => {
                    let value = args.next().context("missing value for --poll-ms")?;
                    poll_interval = Duration::from_millis(
                        value.parse::<u64>().context("parse --poll-ms as integer")?,
                    );
                }
                "--no-adb-forward" => {
                    no_adb_forward = true;
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                other => bail!("unknown argument: {other}"),
            }
        }

        Ok(Self {
            device_url,
            adb_bin,
            cmux_bin,
            cmux_socket_path,
            cmux_socket_password,
            poll_interval,
            no_adb_forward,
        })
    }

    fn device_port(&self) -> Result<u16> {
        self.device_url
            .port_or_known_default()
            .context("device URL missing port")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Notification {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    workspace_id: String,
    surface_id: Option<String>,
    #[serde(default)]
    is_read: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct NotificationListResponse {
    notifications: Vec<Notification>,
}

#[derive(Debug, Deserialize)]
struct AuthErrorResponse {
    ok: bool,
    error: Option<RpcError>,
}

#[derive(Debug, Deserialize)]
struct RpcResponse {
    ok: bool,
    result: Option<serde_json::Value>,
    error: Option<RpcError>,
}

#[derive(Debug, Deserialize)]
struct RpcError {
    code: String,
    message: String,
}

#[derive(Debug, Clone, Deserialize)]
struct DeviceCommandRequest {
    id: String,
    method: String,
}

#[derive(Debug, Clone, Serialize)]
struct BridgeEnvelope<T> {
    r#type: &'static str,
    data: T,
}

#[derive(Debug, Clone, Serialize)]
struct ConnectedData<'a> {
    bridge_version: &'a str,
    cmux_connected: bool,
    protocol_version: u32,
}

#[derive(Debug, Clone, Serialize)]
struct CmuxConnectedData<'a> {
    bridge_version: &'a str,
}

#[derive(Debug, Clone, Serialize)]
struct CmuxDisconnectedData<'a> {
    reason: &'a str,
}

#[derive(Debug, Clone, Serialize)]
struct CommandResponse<'a> {
    id: &'a str,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<ResponseError<'a>>,
}

#[derive(Debug, Clone, Serialize)]
struct ResponseError<'a> {
    code: &'a str,
    message: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BridgeState {
    cmux_connected: bool,
    notifications: Vec<Notification>,
}

#[cfg(unix)]
struct CmuxClient {
    socket_path: PathBuf,
    password: String,
    stream: Option<BufReader<UnixStream>>,
}

#[cfg(unix)]
impl CmuxClient {
    fn new(socket_path: PathBuf, password: String) -> Self {
        Self {
            socket_path,
            password,
            stream: None,
        }
    }

    async fn send(&mut self, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
        self.ensure_connected().await?;

        let request = json!({
            "id": Uuid::new_v4().simple().to_string(),
            "method": method,
            "params": params,
        });
        let payload = serde_json::to_vec(&request).context("serialize cmux request")?;

        let result = async {
            let stream = self.stream.as_mut().context("cmux stream not connected")?;
            stream
                .get_mut()
                .write_all(&payload)
                .await
                .context("write cmux request")?;
            stream
                .get_mut()
                .write_all(b"\n")
                .await
                .context("write cmux newline")?;
            stream.get_mut().flush().await.context("flush cmux request")?;

            let mut line = String::new();
            let n = stream
                .read_line(&mut line)
                .await
                .context("read cmux response")?;
            if n == 0 {
                bail!("cmux socket closed");
            }

            let trimmed = line.trim();
            if !trimmed.starts_with('{') && trimmed.contains("only processes started inside cmux can connect") {
                bail!("cmux denied external socket access; configure CMUX_SOCKET_PASSWORD or start the bridge inside cmux");
            }
            let response = serde_json::from_str::<RpcResponse>(trimmed)
                .with_context(|| format!("parse cmux response: {trimmed}"))?;
            if !response.ok {
                if let Some(error) = response.error {
                    bail!("[{}] {}", error.code, error.message);
                }
                bail!("cmux returned error")
            }

            response.result.context("missing cmux result")
        }
        .await;

        if result.is_err() {
            self.stream = None;
        }

        result
    }

    async fn ensure_connected(&mut self) -> Result<()> {
        if self.stream.is_some() {
            return Ok(());
        }

        let stream = UnixStream::connect(&self.socket_path)
            .await
            .with_context(|| format!("connect {}", self.socket_path.display()))?;
        let mut reader = BufReader::new(stream);

        if !self.password.is_empty() {
            authenticate(&mut reader, &self.password).await?;
        }

        self.stream = Some(reader);
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::from_args()?;
    let bridge_version = detect_bridge_version(&config.cmux_bin).await;
    #[cfg(unix)]
    let mut cmux_client = CmuxClient::new(
        config.cmux_socket_path.clone(),
        config.cmux_socket_password.clone(),
    );

    tracing::info!("device url: {}", config.device_url);
    tracing::info!("cmux socket: {}", config.cmux_socket_path.display());
    if !config.no_adb_forward {
        ensure_adb_forward(&config)?;
    }

    let mut backoff = Duration::from_secs(1);
    let max_backoff = Duration::from_secs(10);

    loop {
        match connect_async(config.device_url.as_str()).await {
            Ok((socket, _)) => {
                tracing::info!("connected to device bridge");
                backoff = Duration::from_secs(1);
                if let Err(err) = run_device_connection(socket, &config, &bridge_version, &mut cmux_client).await {
                    tracing::warn!("device bridge connection ended: {err}");
                }
            }
            Err(err) => {
                tracing::warn!("device bridge connect failed: {err}");
            }
        }

        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(max_backoff);
    }
}

fn ensure_adb_forward(config: &Config) -> Result<()> {
    let port = config.device_port()?;
    let output = SyncCommand::new(&config.adb_bin)
        .args(["forward", &format!("tcp:{port}"), &format!("tcp:{port}")])
        .output()
        .with_context(|| format!("run {} forward tcp:{port} tcp:{port}", config.adb_bin))?;
    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if !stderr.is_empty() { stderr } else { stdout };
    bail!(detail)
}

async fn run_device_connection(
    socket: DeviceSocket,
    config: &Config,
    bridge_version: &str,
    cmux_client: &mut CmuxClient,
) -> Result<()> {
    let (mut write, mut read) = socket.split();
    let mut state = initial_state(cmux_client).await;
    write_initial_snapshot(&mut write, &state, bridge_version).await?;

    let mut poll_interval = tokio::time::interval(config.poll_interval);

    loop {
        tokio::select! {
            _ = poll_interval.tick() => {
                match fetch_notifications(cmux_client).await {
                    Ok(notifications) => {
                        if !state.cmux_connected {
                            state.cmux_connected = true;
                            write.send(Message::Text(json_message(&BridgeEnvelope {
                                r#type: "cmux.connected",
                                data: CmuxConnectedData { bridge_version },
                            })?.into())).await?;
                        }

                        if state.notifications != notifications {
                            if !state.notifications.is_empty() || !notifications.is_empty() {
                                write.send(Message::Text(notification_cleared_message().into())).await?;
                                for notification in &notifications {
                                    write.send(Message::Text(notification_created_message(notification)?.into())).await?;
                                }
                            }
                            state.notifications = notifications;
                        }
                    }
                    Err(err) => {
                        tracing::warn!("cmux poll failed: {err:#}");
                        if state.cmux_connected {
                            state.cmux_connected = false;
                            state.notifications.clear();
                            write.send(Message::Text(notification_cleared_message().into())).await?;
                            write.send(Message::Text(json_message(&BridgeEnvelope {
                                r#type: "cmux.disconnected",
                                data: CmuxDisconnectedData { reason: "cmux poll failed" },
                            })?.into())).await?;
                        }
                    }
                }
            }
            message = read.next() => {
                let message = match message {
                    Some(message) => message.context("read device websocket frame")?,
                    None => anyhow::bail!("device bridge closed websocket"),
                };

                match message {
                    Message::Text(text) => {
                        handle_device_command(&text, cmux_client, &mut state, &mut write).await?;
                    }
                    Message::Ping(payload) => {
                        write.send(Message::Pong(payload)).await?;
                    }
                    Message::Close(frame) => {
                        let reason = frame
                            .map(|frame| frame.reason.to_string())
                            .filter(|reason| !reason.is_empty())
                            .unwrap_or_else(|| "device close".to_string());
                        anyhow::bail!(reason);
                    }
                    Message::Binary(_) | Message::Pong(_) | Message::Frame(_) => {}
                }
            }
        }
    }
}

async fn write_initial_snapshot(
    write: &mut DeviceWrite,
    state: &BridgeState,
    bridge_version: &str,
) -> Result<()> {
    write.send(Message::Text(json_message(&BridgeEnvelope {
        r#type: "connected",
        data: ConnectedData {
            bridge_version,
            cmux_connected: state.cmux_connected,
            protocol_version: PROTOCOL_VERSION,
        },
    })?.into())).await?;

    for notification in &state.notifications {
        write.send(Message::Text(notification_created_message(notification)?.into())).await?;
    }

    Ok(())
}

async fn initial_state(cmux_client: &mut CmuxClient) -> BridgeState {
    match fetch_notifications(cmux_client).await {
        Ok(notifications) => BridgeState {
            cmux_connected: true,
            notifications,
        },
        Err(err) => {
            tracing::warn!("initial cmux poll failed: {err:#}");
            BridgeState {
                cmux_connected: false,
                notifications: Vec::new(),
            }
        }
    }
}

async fn handle_device_command(
    text: &str,
    cmux_client: &mut CmuxClient,
    state: &mut BridgeState,
    write: &mut DeviceWrite,
) -> Result<()> {
    let request = serde_json::from_str::<DeviceCommandRequest>(text).context("parse device request")?;
    match request.method.as_str() {
        "notification.clear" => {
            match cmux_client.send("notification.clear", json!({})).await {
                Ok(_) => {
                    state.notifications.clear();
                    write.send(Message::Text(notification_cleared_message().into())).await?;
                    write.send(Message::Text(json_message(&CommandResponse {
                        id: &request.id,
                        ok: true,
                        error: None,
                    })?.into())).await?;
                }
                Err(err) => {
                    let detail = err.to_string();
                    write.send(Message::Text(json_message(&CommandResponse {
                        id: &request.id,
                        ok: false,
                        error: Some(ResponseError {
                            code: "cmux_error",
                            message: &detail,
                        }),
                    })?.into())).await?;
                }
            }
        }
        _ => {
            write.send(Message::Text(json_message(&CommandResponse {
                id: &request.id,
                ok: false,
                error: Some(ResponseError {
                    code: "unsupported_method",
                    message: "unsupported method",
                }),
            })?.into())).await?;
        }
    }

    Ok(())
}

async fn fetch_notifications(cmux_client: &mut CmuxClient) -> Result<Vec<Notification>> {
    let output = cmux_client.send("notification.list", json!({})).await?;
    let parsed = serde_json::from_value::<NotificationListResponse>(output)
        .context("parse notification.list response")?;
    Ok(parsed.notifications)
}

async fn detect_bridge_version(cmux_bin: &str) -> String {
    match run_cmux_sync(cmux_bin.to_string(), vec!["version".to_string()]).await {
        Ok(output) if output.status.success() => {
            let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
            format!("clawd-bridge {} ({version})", env!("CARGO_PKG_VERSION"))
        }
        _ => format!("clawd-bridge {}", env!("CARGO_PKG_VERSION")),
    }
}

async fn run_cmux_sync(cmux_bin: String, args: Vec<String>) -> Result<std::process::Output> {
    tokio::task::spawn_blocking(move || {
        SyncCommand::new(&cmux_bin)
            .args(&args)
            .output()
            .with_context(|| format!("spawn {} {}", cmux_bin, args.join(" ")))
    })
    .await
    .context("join cmux subprocess task")?
}

fn detect_socket_path() -> PathBuf {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let app_support = home.join("Library/Application Support/cmux");
    let last_socket_path = app_support.join("last-socket-path");

    if let Ok(path) = std::fs::read_to_string(&last_socket_path) {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    let stable = app_support.join("cmux.sock");
    if stable.exists() {
        return stable;
    }

    PathBuf::from("/tmp/cmux.sock")
}

#[cfg(unix)]
async fn authenticate(stream: &mut BufReader<UnixStream>, password: &str) -> Result<()> {
    let payload = serde_json::to_vec(&json!({
        "id": Uuid::new_v4().simple().to_string(),
        "method": "auth.login",
        "params": { "password": password },
    }))
    .context("serialize auth.login request")?;

    stream
        .get_mut()
        .write_all(&payload)
        .await
        .context("write auth.login request")?;
    stream
        .get_mut()
        .write_all(b"\n")
        .await
        .context("write auth.login newline")?;
    stream.get_mut().flush().await.context("flush auth.login request")?;

    let mut line = String::new();
    let n = stream
        .read_line(&mut line)
        .await
        .context("read auth.login response")?;
    if n == 0 {
        bail!("cmux socket closed during auth")
    }

    let trimmed = line.trim();
    if !trimmed.starts_with('{') && trimmed.contains("only processes started inside cmux can connect") {
        bail!("cmux denied external socket access; configure CMUX_SOCKET_PASSWORD");
    }
    let response = serde_json::from_str::<AuthErrorResponse>(trimmed)
        .with_context(|| format!("parse auth.login response: {trimmed}"))?;
    if !response.ok {
        if let Some(error) = response.error {
            bail!("[{}] {}", error.code, error.message);
        }
        bail!("cmux authentication failed")
    }

    Ok(())
}

fn notification_created_message(notification: &Notification) -> Result<String> {
    json_message(&BridgeEnvelope {
        r#type: "notification.created",
        data: notification,
    })
}

fn notification_cleared_message() -> String {
    r#"{"type":"notification.cleared","data":{}}"#.to_string()
}

fn json_message<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).context("serialize bridge message")
}

fn print_help() {
    println!(
        "clawd-bridge\n\nUsage:\n  clawd-bridge [options]\n\nOptions:\n  --device-url <url>            Device WebSocket URL, default ws://127.0.0.1:47821/ws\n  --adb-bin <path>              adb binary path, default from $CLAWD_ADB_BIN or adb\n  --cmux-bin <path>             cmux binary path for version only, default from $CLAWD_CMUX_BIN or cmux\n  --cmux-socket-path <path>     cmux Unix socket path, default from last-socket-path or cmux.sock\n  --cmux-socket-password <pw>   cmux Unix socket password, default from $CLAWD_CMUX_SOCKET_PASSWORD or $CMUX_SOCKET_PASSWORD\n  --poll-ms <ms>                Notification poll interval, default 1000\n  --no-adb-forward              Skip automatic adb forward setup\n  --help                        Show this help\n"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_notification_list_response() {
        let parsed = serde_json::from_str::<NotificationListResponse>(
            r#"{"notifications":[{"id":"n1","title":"Claude Code","subtitle":"Waiting","body":"Claude is waiting","workspace_id":"w1","surface_id":"s1","is_read":true}]}"#,
        )
        .unwrap();

        assert_eq!(parsed.notifications.len(), 1);
        assert_eq!(parsed.notifications[0].id, "n1");
        assert_eq!(parsed.notifications[0].surface_id.as_deref(), Some("s1"));
    }

    #[test]
    fn parse_device_url_port() {
        let url = Url::parse("ws://127.0.0.1:47821/ws").unwrap();
        assert_eq!(url.port_or_known_default(), Some(47821));
    }

    #[test]
    fn parses_device_command() {
        let command = serde_json::from_str::<DeviceCommandRequest>(
            r#"{"id":"1","method":"notification.clear","params":{}}"#,
        )
        .unwrap();
        assert_eq!(command.id, "1");
        assert_eq!(command.method, "notification.clear");
    }
}
