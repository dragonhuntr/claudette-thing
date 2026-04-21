#!/bin/sh
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

ADB_BIN=${CLAWD_ADB_BIN:-adb}
BRIDGE_BIN=${CLAWD_BRIDGE_BIN:-$SCRIPT_DIR/clawd-bridge}
DEVICE_BIN=${CLAWD_DEVICE_BIN:-$SCRIPT_DIR/clawd-device}
DEVICE_START_SCRIPT=${CLAWD_DEVICE_START_SCRIPT:-$SCRIPT_DIR/device-start-clawd.sh}
WATCHDOG_INTERVAL=${CLAWD_WATCHDOG_INTERVAL:-5}

REMOTE_DIR=${CLAWD_REMOTE_DIR:-/var/lib/clawd}
REMOTE_BIN=${CLAWD_REMOTE_BIN:-$REMOTE_DIR/clawd}
REMOTE_START=${CLAWD_REMOTE_START:-$REMOTE_DIR/start-clawd.sh}
UI_URL=${CLAWD_UI_URL:-http://127.0.0.1:3847/}

if [ ! -x "$BRIDGE_BIN" ]; then
  echo "missing host bridge binary: $BRIDGE_BIN" >&2
  exit 1
fi

if [ ! -f "$DEVICE_BIN" ]; then
  echo "missing device binary: $DEVICE_BIN" >&2
  exit 1
fi

if [ ! -f "$DEVICE_START_SCRIPT" ]; then
  echo "missing device start script: $DEVICE_START_SCRIPT" >&2
  exit 1
fi

install_device_artifacts() {
  "$ADB_BIN" wait-for-device
  "$ADB_BIN" shell mkdir -p "$REMOTE_DIR" /var/log
  "$ADB_BIN" push "$DEVICE_BIN" "$REMOTE_BIN" >/dev/null
  "$ADB_BIN" push "$DEVICE_START_SCRIPT" "$REMOTE_START" >/dev/null
  "$ADB_BIN" shell chmod +x "$REMOTE_BIN" "$REMOTE_START"
}

device_ui_ready() {
  curl --silent --fail --max-time 2 "$UI_URL" >/dev/null 2>&1
}

wait_for_device_ui() {
  attempts=0
  while [ "$attempts" -lt 15 ]; do
    if device_ui_ready; then
      return 0
    fi
    attempts=$((attempts + 1))
    sleep 1
  done
  return 1
}

ensure_device_runtime() {
  "$ADB_BIN" wait-for-device
  "$ADB_BIN" forward tcp:47821 tcp:47821 >/dev/null
  "$ADB_BIN" forward tcp:3847 tcp:3847 >/dev/null

  if ! "$ADB_BIN" shell sh -lc "[ -x '$REMOTE_BIN' ] && [ -x '$REMOTE_START' ]" >/dev/null 2>&1; then
    install_device_artifacts
  fi

  if ! device_ui_ready; then
    "$ADB_BIN" shell "$REMOTE_START"
    wait_for_device_ui || true
  fi
}

watchdog_loop() {
  while :; do
    ensure_device_runtime || true
    sleep "$WATCHDOG_INTERVAL"
  done
}

install_device_artifacts
ensure_device_runtime

watchdog_loop &
WATCHDOG_PID=$!
trap 'kill "$WATCHDOG_PID" >/dev/null 2>&1 || true' EXIT INT TERM

"$BRIDGE_BIN" --no-adb-forward
