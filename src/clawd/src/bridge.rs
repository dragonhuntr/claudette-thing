use std::collections::HashSet;

use anyhow::{Context, Result};
use futures::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        handshake::server::{ErrorResponse, Request, Response},
        http::StatusCode,
        Message,
    },
    WebSocketStream,
};
use uuid::Uuid;

use crate::protocol::{self, InboundMessage};
use crate::state::StateTx;

const LISTEN_ADDR: &str = "127.0.0.1:47821";

#[derive(Debug)]
pub enum BridgeCommand {
    ClearNotifications,
}

pub async fn run(state_tx: StateTx, mut cmd_rx: mpsc::Receiver<BridgeCommand>) -> Result<()> {
    let listener = TcpListener::bind(LISTEN_ADDR)
        .await
        .with_context(|| format!("bind device bridge on {LISTEN_ADDR}"))?;
    tracing::info!("device bridge listening on ws://{LISTEN_ADDR}/ws");

    loop {
        let (stream, addr) = listener.accept().await.context("accept host bridge")?;
        tracing::info!("host bridge connected from {addr}");

        match accept_device_ws(stream).await {
            Ok(socket) => {
                state_tx.send_modify(|state| state.bridge_connected = true);

                if let Err(err) = run_connection(socket, state_tx.clone(), &mut cmd_rx).await {
                    tracing::warn!("host bridge disconnected: {err}");
                }

                state_tx.send_modify(|state| {
                    state.bridge_connected = false;
                    state.cmux_connected = false;
                });
            }
            Err(err) => tracing::warn!("host bridge handshake failed: {err}"),
        }
    }
}

async fn accept_device_ws(stream: TcpStream) -> Result<WebSocketStream<TcpStream>> {
    accept_hdr_async(stream, |request: &Request, response: Response| {
        if request.uri().path() == "/ws" {
            Ok(response)
        } else {
            let mut error = ErrorResponse::new(Some("not found".to_string()));
            *error.status_mut() = StatusCode::NOT_FOUND;
            Err(error)
        }
    })
    .await
    .context("accept websocket")
}

async fn run_connection(
    socket: WebSocketStream<TcpStream>,
    state_tx: StateTx,
    cmd_rx: &mut mpsc::Receiver<BridgeCommand>,
) -> Result<()> {
    let (mut write, mut read) = socket.split();
    let mut pending_clears = HashSet::new();

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(BridgeCommand::ClearNotifications) => {
                        let id = Uuid::new_v4().to_string();
                        let payload = protocol::clear_notifications_request(&id);
                        write
                            .send(Message::Text(payload.into()))
                            .await
                            .context("send notification.clear to host bridge")?;
                        pending_clears.insert(id);
                    }
                    None => return Ok(()),
                }
            }
            message = read.next() => {
                let message = match message {
                    Some(message) => message.context("read websocket frame")?,
                    None => anyhow::bail!("host bridge closed websocket"),
                };

                match message {
                    Message::Text(text) => match protocol::parse_message(text.as_ref()) {
                        Some(InboundMessage::Event(event)) => {
                            state_tx.send_modify(|state| protocol::apply_event(event, state));
                        }
                        Some(InboundMessage::Response(response)) => {
                            if pending_clears.remove(&response.id) && response.ok {
                                state_tx.send_modify(|state| state.notifications.clear());
                            }
                            if !response.ok {
                                let detail = response
                                    .error
                                    .as_ref()
                                    .map(|error| format!("{}: {}", error.code, error.message))
                                    .unwrap_or_else(|| "unknown error".to_string());
                                tracing::warn!("host bridge command failed: {detail}");
                            }
                        }
                        None => tracing::debug!("ignored unknown host bridge payload"),
                    },
                    Message::Ping(payload) => {
                        write
                            .send(Message::Pong(payload))
                            .await
                            .context("send websocket pong")?;
                    }
                    Message::Close(frame) => {
                        let reason = frame
                            .map(|frame| frame.reason.to_string())
                            .filter(|reason| !reason.is_empty())
                            .unwrap_or_else(|| "remote close".to_string());
                        anyhow::bail!(reason);
                    }
                    Message::Binary(_) | Message::Pong(_) | Message::Frame(_) => {}
                }
            }
        }
    }
}
