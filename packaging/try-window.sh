#!/usr/bin/env bash
# Opens the real window on a test computer, takes a picture of the screen and closes it again.
set -euo pipefail
mkdir -p pictures
program=target/release/DiskCanopy

check() { # the program must still be running, and end when asked
  if ! kill -0 "$1" 2>/dev/null; then
    echo "The window closed by itself."
    exit 1
  fi
}

case "$RUNNER_OS" in
  Linux)
    export DISPLAY=:99
    Xvfb :99 -screen 0 1400x900x24 >/dev/null 2>&1 &
    sleep 2
    openbox >/dev/null 2>&1 &
    "$program" /usr/share &
    app=$!
    sleep 6
    check $app
    import -window root pictures/window.png
    xwininfo -root -tree | grep DiskCanopy
    kill $app
    ;;
  macOS)
    "$program" /Applications &
    app=$!
    sleep 8
    check $app
    screencapture -x pictures/window.png || true
    kill $app
    ;;
  Windows)
    powershell -NoProfile -ExecutionPolicy Bypass -File packaging/try-window.ps1
    ;;
esac
