use std::path::PathBuf;

use anyhow::Result;
use evdev::{Device, InputEventKind, Key, RelativeAxisType};
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub enum InputEvent {
    ScrollUp,
    ScrollDown,
    Confirm,
    Deny,
    Back,
}

pub async fn spawn_all() -> Result<mpsc::Receiver<InputEvent>> {
    let (tx, rx) = mpsc::channel(64);
    let devices: Vec<PathBuf> = std::fs::read_dir("/dev/input")
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("event"))
        })
        .collect();

    for path in devices {
        let tx = tx.clone();
        tokio::task::spawn_blocking(move || run_device(path, tx));
    }

    Ok(rx)
}

fn run_device(path: PathBuf, tx: mpsc::Sender<InputEvent>) {
    let Ok(mut dev) = Device::open(&path) else {
        tracing::debug!("input: cannot open {path:?}");
        return;
    };
    let name = dev.name().unwrap_or("unknown").to_string();
    tracing::info!("input: {name} @ {path:?}");

    loop {
        let events = match dev.fetch_events() {
            Ok(events) => events,
            Err(err) => {
                tracing::warn!("input: fetch_events: {err}");
                return;
            }
        };

        for event in events {
            if let Some(input) = map_event(&event) {
                if tx.blocking_send(input).is_err() {
                    return;
                }
            }
        }
    }
}

fn map_event(event: &evdev::InputEvent) -> Option<InputEvent> {
    match event.kind() {
        InputEventKind::Key(key) if event.value() == 1 => match key {
            Key::KEY_BACK => Some(InputEvent::Back),
            Key::KEY_LEFT | Key::KEY_RIGHT | Key::KEY_UP | Key::KEY_DOWN => Some(InputEvent::Deny),
            Key::KEY_ENTER | Key::BTN_MIDDLE => Some(InputEvent::Confirm),
            _ => None,
        },
        InputEventKind::RelAxis(RelativeAxisType::REL_WHEEL)
        | InputEventKind::RelAxis(RelativeAxisType::REL_HWHEEL) => {
            if event.value() > 0 {
                Some(InputEvent::ScrollUp)
            } else if event.value() < 0 {
                Some(InputEvent::ScrollDown)
            } else {
                None
            }
        }
        InputEventKind::AbsAxis(_) => None,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::EventType;

    #[test]
    fn maps_wheel_up_to_scroll_up() {
        let event = evdev::InputEvent::new(EventType::RELATIVE, 8, 1);
        assert!(matches!(map_event(&event), Some(InputEvent::ScrollUp)));
    }

    #[test]
    fn maps_back_key_to_back() {
        let event = evdev::InputEvent::new(EventType::KEY, Key::KEY_BACK.code(), 1);
        assert!(matches!(map_event(&event), Some(InputEvent::Back)));
    }
}
