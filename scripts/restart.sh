#!/usr/bin/env bash
# Restart Speak All: stop the daemon and the app, re-register the shortcuts, start both again.
# Use after installing a new .deb so nothing keeps running the old binaries.
#   scripts/restart.sh           restart daemon + app
#   scripts/restart.sh --no-gui  restart only the daemon
set -euo pipefail
CLI=${SPEAK_ALL:-$(command -v speak-all || echo /usr/bin/speak-all)}
GUI=$(command -v speak-all-gui || true)

"$CLI" shutdown >/dev/null 2>&1 || true
for _ in $(seq 30); do pgrep -f "speak-all daemon" >/dev/null || break; sleep 0.2; done
pkill -f "speak-all daemon" 2>/dev/null || true

gui_was_running=false
if pgrep -x speak-all-gui >/dev/null; then
  gui_was_running=true
  pkill -x speak-all-gui || true
  for _ in $(seq 30); do pgrep -x speak-all-gui >/dev/null || break; sleep 0.2; done
fi

"$CLI" setup-hotkeys --apply >/dev/null
# Prefer the systemd user service, so it owns the daemon (a daemon started any other way
# leaves the service unable to start).
if systemctl --user cat speak-all.service >/dev/null 2>&1; then
  systemctl --user reset-failed speak-all.service 2>/dev/null || true
  systemctl --user restart speak-all.service
  for _ in $(seq 25); do "$CLI" status >/dev/null 2>&1 && break; sleep 0.2; done
else
  "$CLI" status >/dev/null 2>&1 || true # starts the daemon
fi

if [[ "${1:-}" != "--no-gui" && -n "$GUI" ]]; then
  setsid "$GUI" >/dev/null 2>&1 < /dev/null &
fi

sleep 1
echo "$("$CLI" --version) restarted"
pgrep -af "speak-all daemon" >/dev/null && echo "  daemon: running" || echo "  daemon: NOT running"
if [[ "${1:-}" != "--no-gui" && -n "$GUI" ]]; then
  pgrep -x speak-all-gui >/dev/null && echo "  app: running" || echo "  app: NOT running"
elif $gui_was_running; then
  echo "  app: stopped (--no-gui)"
fi
"$CLI" hotkeys | sed 's/^/  /'
