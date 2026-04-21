#!/bin/sh
set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
APP_SUPPORT_DIR="$HOME/Library/Application Support/clawd"
BIN_DIR="$APP_SUPPORT_DIR/bin"
LOG_DIR="$HOME/Library/Logs"
PLIST_PATH="$HOME/Library/LaunchAgents/com.claudette-thing.clawd-bridge.plist"
LABEL="com.claudette-thing.clawd-bridge"
ADB_BIN=$(command -v adb || true)
CMUX_BIN=$(command -v cmux || true)
CMUX_SOCKET_PATH="$HOME/Library/Application Support/cmux/cmux.sock"
CMUX_SOCKET_PASSWORD_VALUE=${CLAWD_CMUX_SOCKET_PASSWORD:-${CMUX_SOCKET_PASSWORD:-}}

HOST_BUILD_BIN="$REPO_ROOT/target/release/clawd-bridge"
DEVICE_BUILD_BIN="$REPO_ROOT/target/armv7-unknown-linux-gnueabihf/release/clawd"
HOST_INSTALLED_BIN="$BIN_DIR/clawd-bridge"
DEVICE_INSTALLED_BIN="$BIN_DIR/clawd-device"
SESSION_SCRIPT="$BIN_DIR/host-usb-session.sh"
DEVICE_START_SCRIPT="$BIN_DIR/device-start-clawd.sh"

mkdir -p "$BIN_DIR" "$LOG_DIR" "$HOME/Library/LaunchAgents"

if [ -z "$ADB_BIN" ]; then
  echo "adb not found in PATH" >&2
  exit 1
fi

if [ -z "$CMUX_BIN" ]; then
  echo "cmux not found in PATH" >&2
  exit 1
fi

cargo build -p clawd --release --bin clawd-bridge

DEFAULT_TOOLCHAIN_BIN="$HOME/.rustup/toolchains/1.94.0-aarch64-apple-darwin/bin"
CARGO_BIN=${CLAWD_CARGO_BIN:-$DEFAULT_TOOLCHAIN_BIN/cargo}
RUSTC_BIN=${CLAWD_RUSTC_BIN:-$DEFAULT_TOOLCHAIN_BIN/rustc}

if [ ! -x "$CARGO_BIN" ]; then
  CARGO_BIN=${CLAWD_CARGO_BIN:-cargo}
fi

if [ ! -x "$RUSTC_BIN" ]; then
  RUSTC_BIN=${CLAWD_RUSTC_BIN:-rustc}
fi

RUSTC="$RUSTC_BIN" \
  CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER="$REPO_ROOT/zig-armv7-linux-gnueabihf-cc" \
  "$CARGO_BIN" build -p clawd --release --target armv7-unknown-linux-gnueabihf

cp "$HOST_BUILD_BIN" "$HOST_INSTALLED_BIN"
cp "$DEVICE_BUILD_BIN" "$DEVICE_INSTALLED_BIN"
cp "$REPO_ROOT/scripts/host-usb-session.sh" "$SESSION_SCRIPT"
cp "$REPO_ROOT/scripts/device-start-clawd.sh" "$DEVICE_START_SCRIPT"
chmod +x "$HOST_INSTALLED_BIN" "$DEVICE_INSTALLED_BIN" "$SESSION_SCRIPT" "$DEVICE_START_SCRIPT"

cat > "$PLIST_PATH" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>$LABEL</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/bin/env</string>
    <string>-i</string>
    <string>HOME=$HOME</string>
    <string>PATH=/usr/bin:/bin:/usr/sbin:/sbin</string>
    <string>CLAWD_BRIDGE_BIN=$HOST_INSTALLED_BIN</string>
    <string>CLAWD_DEVICE_BIN=$DEVICE_INSTALLED_BIN</string>
    <string>CLAWD_DEVICE_START_SCRIPT=$DEVICE_START_SCRIPT</string>
    <string>CLAWD_ADB_BIN=$ADB_BIN</string>
    <string>CLAWD_CMUX_BIN=$CMUX_BIN</string>
    <string>CMUX_SOCKET_PATH=$CMUX_SOCKET_PATH</string>
EOF

if [ -n "$CMUX_SOCKET_PASSWORD_VALUE" ]; then
cat >> "$PLIST_PATH" <<EOF
    <string>CLAWD_CMUX_SOCKET_PASSWORD=$CMUX_SOCKET_PASSWORD_VALUE</string>
EOF
fi

cat >> "$PLIST_PATH" <<EOF
    <string>$SESSION_SCRIPT</string>
  </array>
  <key>KeepAlive</key>
  <true/>
  <key>RunAtLoad</key>
  <true/>
  <key>StandardOutPath</key>
  <string>$LOG_DIR/clawd-bridge.log</string>
  <key>StandardErrorPath</key>
  <string>$LOG_DIR/clawd-bridge.err.log</string>
</dict>
</plist>
EOF

launchctl bootout "gui/$(id -u)" "$PLIST_PATH" >/dev/null 2>&1 || true
rm -f "$LOG_DIR/clawd-bridge.log" "$LOG_DIR/clawd-bridge.err.log"
launchctl bootstrap "gui/$(id -u)" "$PLIST_PATH"
launchctl enable "gui/$(id -u)/$LABEL"
launchctl kickstart -k "gui/$(id -u)/$LABEL"

echo "Installed launch agent: $PLIST_PATH"
echo "Host bridge binary: $HOST_INSTALLED_BIN"
echo "Device binary: $DEVICE_INSTALLED_BIN"
