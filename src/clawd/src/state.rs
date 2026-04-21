#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use tokio::sync::watch;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notification {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub body: String,
    pub workspace_id: String,
    pub surface_id: Option<String>,
    pub is_read: bool,
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub bridge_connected: bool,
    pub cmux_connected: bool,
    pub notifications: Vec<Notification>,
}

pub type StateTx = watch::Sender<State>;
pub type StateRx = watch::Receiver<State>;

pub fn channel() -> (StateTx, StateRx) {
    watch::channel(State::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn watch_channel_delivers_updates() {
        let (tx, mut rx) = channel();
        tx.send_modify(|s| s.bridge_connected = true);
        assert!(rx.changed().await.is_ok());
        assert!(rx.borrow().bridge_connected);
    }
}
