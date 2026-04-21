#!/bin/sh
set -eu

REMOTE_DIR=${CLAWD_REMOTE_DIR:-/var/lib/clawd}
REMOTE_BIN=${CLAWD_REMOTE_BIN:-$REMOTE_DIR/clawd}
PIDFILE=${CLAWD_PIDFILE:-/var/run/clawd.pid}
LOGFILE=${CLAWD_LOGFILE:-/var/log/clawd.log}

mkdir -p "$REMOTE_DIR" /var/log

if pidof clawd >/dev/null 2>&1; then
  kill -9 $(pidof clawd)
  sleep 1
fi

exec start-stop-daemon -S -b -m -p "$PIDFILE" -x /bin/sh -- -lc "exec $REMOTE_BIN >$LOGFILE 2>&1"
