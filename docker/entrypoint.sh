#!/bin/sh
# Container entrypoint for the Codifa web/server edition.
#
# The binary is the desktop binary with the window stripped, but Tauri still
# initializes GTK on startup and GTK refuses to run without a display:
#
#   [panic] Failed to initialize gtk backend!: "Failed to initialize GTK"
#
# So a container needs an X server even though nothing is ever drawn. Xvfb is
# started explicitly here rather than through `xvfb-run -a`, because the `-a`
# probe reuses whatever display number it finds free and could not tell a live
# server from a stale /tmp/.X11-unix socket left by a previous run — the
# process then died silently with an empty log.
set -eu

: "${DISPLAY_NUM:=99}"
: "${CODIFA_SERVE_PORT:=8787}"

# A container RESTART keeps /tmp, so both the socket AND the lock file from the
# previous run survive. Removing only the socket is not enough: Xvfb refuses
# with `Fatal server error: Server is already active for display 99` because it
# checks the lock first, and the container then never comes back up (fatal with
# `restart: unless-stopped`, where no human is watching).
rm -f "/tmp/.X${DISPLAY_NUM}-lock" "/tmp/.X11-unix/X${DISPLAY_NUM}"

Xvfb ":${DISPLAY_NUM}" -screen 0 1280x800x24 -nolisten tcp >/tmp/xvfb.log 2>&1 &
XVFB_PID=$!

# Wait for the socket instead of sleeping a fixed time: on a slow or emulated
# host Xvfb can take seconds to come up, and the binary panics if it connects
# too early.
i=0
while [ ! -S "/tmp/.X11-unix/X${DISPLAY_NUM}" ]; do
  i=$((i + 1))
  if [ "$i" -gt 100 ]; then
    echo "[entrypoint] Xvfb did not start; see /tmp/xvfb.log" >&2
    cat /tmp/xvfb.log >&2 || true
    exit 1
  fi
  # Bail out early if Xvfb already died instead of waiting the full budget.
  if ! kill -0 "$XVFB_PID" 2>/dev/null; then
    echo "[entrypoint] Xvfb exited during startup:" >&2
    cat /tmp/xvfb.log >&2 || true
    exit 1
  fi
  sleep 0.1
done

export DISPLAY=":${DISPLAY_NUM}"

# `exec` so the server becomes the foreground process and receives SIGTERM
# directly; `serve` without --foreground would daemonize and orphan itself.
exec /opt/codifa/codifa serve --foreground --host "${CODIFA_SERVE_HOST:-0.0.0.0}" --port "${CODIFA_SERVE_PORT}"
