#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use serde::Deserialize;
use serde_json::json;

use crate::state::{Notification, State};

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ConnectedWire {
    pub bridge_version: String,
    pub cmux_connected: bool,
    pub protocol_version: u32,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct NotificationWire {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub workspace_id: String,
    pub surface_id: Option<String>,
    #[serde(default)]
    pub is_read: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct CmuxConnectedWire {
    pub bridge_version: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct CmuxDisconnectedWire {
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushEvent {
    Connected(ConnectedWire),
    NotificationCreated(NotificationWire),
    NotificationCleared,
    CmuxConnected(CmuxConnectedWire),
    CmuxDisconnected(CmuxDisconnectedWire),
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct RpcError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct CommandResponse {
    pub id: String,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboundMessage {
    Event(PushEvent),
    Response(CommandResponse),
}

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(default)]
    r#type: String,
}

pub fn parse_message(text: &str) -> Option<InboundMessage> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;

    if value.get("type").is_some() {
        let envelope: Envelope = serde_json::from_value(value.clone()).ok()?;
        let event = match envelope.r#type.as_str() {
            "connected" => {
                PushEvent::Connected(serde_json::from_value(value.get("data")?.clone()).ok()?)
            }
            "notification.created" => PushEvent::NotificationCreated(
                serde_json::from_value(value.get("data")?.clone()).ok()?,
            ),
            "notification.cleared" => PushEvent::NotificationCleared,
            "cmux.connected" => {
                PushEvent::CmuxConnected(serde_json::from_value(value.get("data")?.clone()).ok()?)
            }
            "cmux.disconnected" => PushEvent::CmuxDisconnected(
                serde_json::from_value(value.get("data")?.clone()).ok()?,
            ),
            _ => return None,
        };
        return Some(InboundMessage::Event(event));
    }

    if value.get("id").is_some() && value.get("ok").is_some() {
        return serde_json::from_value(value)
            .ok()
            .map(InboundMessage::Response);
    }

    None
}

pub fn apply_event(event: PushEvent, state: &mut State) {
    match event {
        PushEvent::Connected(connected) => {
            state.bridge_connected = true;
            state.cmux_connected = connected.cmux_connected;
        }
        PushEvent::NotificationCreated(n) => {
            // only show the latest — a new one replaces whatever was queued
            state.notifications = vec![Notification {
                id: n.id,
                title: n.title,
                subtitle: n.subtitle,
                body: n.body,
                workspace_id: n.workspace_id,
                surface_id: n.surface_id,
                is_read: n.is_read,
            }];
        }
        PushEvent::NotificationCleared => state.notifications.clear(),
        PushEvent::CmuxConnected(_) => {
            state.bridge_connected = true;
            state.cmux_connected = true;
        }
        PushEvent::CmuxDisconnected(_) => {
            state.bridge_connected = true;
            state.cmux_connected = false;
        }
    }
}

pub fn clear_notifications_request(id: &str) -> String {
    serde_json::to_string(&json!({
        "id": id,
        "method": "notification.clear",
        "params": {}
    }))
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_connected_event() {
        let parsed = parse_message(
            r#"{"type":"connected","data":{"bridge_version":"0.1.0","cmux_connected":true,"protocol_version":1}}"#,
        )
        .unwrap();

        assert_eq!(
            parsed,
            InboundMessage::Event(PushEvent::Connected(ConnectedWire {
                bridge_version: "0.1.0".into(),
                cmux_connected: true,
                protocol_version: 1,
            }))
        );
    }

    #[test]
    fn parses_notification_created_event() {
        let parsed = parse_message(
            r#"{"type":"notification.created","data":{"id":"n1","title":"Claude Code","subtitle":"Permission","body":"Approval needed","workspace_id":"w1","surface_id":"s1","is_read":false}}"#,
        )
        .unwrap();

        assert_eq!(
            parsed,
            InboundMessage::Event(PushEvent::NotificationCreated(NotificationWire {
                id: "n1".into(),
                title: "Claude Code".into(),
                subtitle: "Permission".into(),
                body: "Approval needed".into(),
                workspace_id: "w1".into(),
                surface_id: Some("s1".into()),
                is_read: false,
            }))
        );
    }

    #[test]
    fn parses_command_response() {
        let parsed = parse_message(
            r#"{"id":"1","ok":false,"error":{"code":"proxy_error","message":"failed"}}"#,
        )
        .unwrap();

        assert_eq!(
            parsed,
            InboundMessage::Response(CommandResponse {
                id: "1".into(),
                ok: false,
                error: Some(RpcError {
                    code: "proxy_error".into(),
                    message: "failed".into(),
                }),
            })
        );
    }

    #[test]
    fn apply_connected_event_updates_state() {
        let mut state = State::default();
        apply_event(
            PushEvent::Connected(ConnectedWire {
                bridge_version: "0.1.0".into(),
                cmux_connected: true,
                protocol_version: 1,
            }),
            &mut state,
        );

        assert!(state.bridge_connected);
        assert!(state.cmux_connected);
    }

    #[test]
    fn apply_notification_replaces_existing() {
        let mut state = State::default();
        state.notifications.push(Notification {
            id: "n1".into(),
            title: "old".into(),
            ..Notification::default()
        });

        apply_event(
            PushEvent::NotificationCreated(NotificationWire {
                id: "n1".into(),
                title: "new".into(),
                body: "body".into(),
                ..Default::default()
            }),
            &mut state,
        );

        assert_eq!(state.notifications.len(), 1);
        assert_eq!(state.notifications[0].title, "new");
    }

    #[test]
    fn new_notification_replaces_previous_one() {
        let mut state = State::default();
        state.notifications.push(Notification {
            id: "n1".into(),
            title: "first".into(),
            ..Notification::default()
        });

        apply_event(
            PushEvent::NotificationCreated(NotificationWire {
                id: "n2".into(),
                title: "second".into(),
                ..Default::default()
            }),
            &mut state,
        );

        assert_eq!(state.notifications.len(), 1);
        assert_eq!(state.notifications[0].id, "n2");
        assert_eq!(state.notifications[0].title, "second");
    }

    #[test]
    fn clears_notifications_with_rpc_request() {
        let json = clear_notifications_request("abc");
        assert_eq!(
            json,
            r#"{"id":"abc","method":"notification.clear","params":{}}"#
        );
    }
}
