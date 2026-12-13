#!/bin/bash
# Starts the AirFrameXR client on the Steam Frame and keeps its log for bug reports:
#   ~/.local/state/airframexr/steamframe.log (the run before: steamframe.previous.log)
DIR="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
LOG_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/airframexr"
LOG="$LOG_DIR/steamframe.log"
mkdir -p "$LOG_DIR"
[ -f "$LOG" ] && mv -f "$LOG" "$LOG_DIR/steamframe.previous.log"

export RUST_LOG="${RUST_LOG:-info}"
export RUST_BACKTRACE="${RUST_BACKTRACE:-1}"

{
    echo "AirFrameXR Steam Frame client, started $(date -Is)"
    uname -a
    grep -h '^PRETTY_NAME' /etc/os-release 2>/dev/null
    ls -l /dev/video* 2>/dev/null
} > "$LOG"
exec "$DIR/airframexr-steamframe" "$@" >> "$LOG" 2>&1
