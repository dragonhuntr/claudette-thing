#!/bin/sh
set -eu

PLIST_PATH="$HOME/Library/LaunchAgents/com.claudette-thing.clawd-bridge.plist"
LABEL="com.claudette-thing.clawd-bridge"

launchctl bootout "gui/$(id -u)" "$PLIST_PATH" >/dev/null 2>&1 || true
rm -f "$PLIST_PATH"

echo "Removed launch agent: $LABEL"
