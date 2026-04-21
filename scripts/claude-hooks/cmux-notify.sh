#!/usr/bin/env bash
# Claude Code → cmux notification bridge.
# Fires on Stop (end of turn) and on Task subagent completion, with the
# actual assistant reply as the body instead of an intermediate preamble.

set -uo pipefail

# Only fire when cmux is running locally. Newer cmux builds write the active
# socket path to /tmp/cmux-last-socket-path (e.g. ~/Library/Application Support/
# cmux/cmux.sock on macOS); older builds used /tmp/cmux.sock directly.
cmux_socket=""
if [ -r /tmp/cmux-last-socket-path ]; then
  cmux_socket=$(cat /tmp/cmux-last-socket-path)
fi
[ -n "$cmux_socket" ] && [ -S "$cmux_socket" ] || [ -S /tmp/cmux.sock ] || exit 0

EVENT=$(cat)
EVENT_TYPE=$(printf '%s' "$EVENT" | jq -r '.hook_event_name // ""')
TRANSCRIPT=$(printf '%s' "$EVENT" | jq -r '.transcript_path // ""')

# Extract the full text of the most recent assistant message from the
# transcript JSONL. Two subtleties:
#   1. Claude Code flushes the current turn's final entry shortly AFTER Stop
#      fires, so a naive read returns the previous turn's text. Poll the
#      file size for up to ~1.5s to let the flush land.
#   2. Assistant entries whose content is tool_use-only have empty text; we
#      want the last entry that actually carries a text block.
last_assistant_text() {
  [ -n "$TRANSCRIPT" ] && [ -r "$TRANSCRIPT" ] || return 1

  local start_size cur_size i
  start_size=$(wc -c <"$TRANSCRIPT" 2>/dev/null || echo 0)
  for i in $(seq 1 15); do
    cur_size=$(wc -c <"$TRANSCRIPT" 2>/dev/null || echo 0)
    [ "$cur_size" != "$start_size" ] && break
    sleep 0.1
  done

  jq -rs '
    [ .[]
      | select(.type == "assistant")
      | ((.message.content // []) | map(select(.type=="text") | .text) | join("\n\n"))
    ]
    | map(select(. != ""))
    | last // ""
  ' "$TRANSCRIPT" 2>/dev/null
}

# Collapse whitespace and hard-cap so long replies still fit the bubble.
trim_for_bubble() {
  awk 'BEGIN{RS=""} {gsub(/[[:space:]]+/," "); print}' | cut -c1-240
}

notify() {
  local title="$1" body="$2"
  [ -n "$body" ] || return 0
  cmux notify --title "$title" --body "$body" >/dev/null 2>&1 || true
}

case "$EVENT_TYPE" in
  Stop)
    body=$(last_assistant_text | trim_for_bubble)
    notify "Claudette" "${body:-Session complete}"
    ;;
  SubagentStop)
    body=$(last_assistant_text | trim_for_bubble)
    notify "Claudette" "${body:-Agent finished}"
    ;;
  PostToolUse)
    tool=$(printf '%s' "$EVENT" | jq -r '.tool_name // ""')
    [ "$tool" = "Task" ] && notify "Claudette" "Agent finished"
    ;;
esac
