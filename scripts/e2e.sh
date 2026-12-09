#!/usr/bin/env bash
# End-to-end test of the INSTALLED Speak All on a live GNOME session.
# It plays a few seconds of speech and replaces the PRIMARY selection with test text.
# Hotkeys are changed and restored. Run from a terminal window (it is the focused app).
#   scripts/e2e.sh            all checks
#   scripts/e2e.sh --release  also check the GitHub release asset against the installed package
set -uo pipefail
CLI=/usr/bin/speak-all
REPO=$(cd "$(dirname "$0")/.." && pwd)
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"; "$CLI" stop >/dev/null 2>&1' EXIT
pass=0 fail=0
ok()   { echo "  ✓ $1"; pass=$((pass+1)); }
bad()  { echo "  ✗ $1${2:+ — $2}"; fail=$((fail+1)); }
check() { local name=$1; shift; if out=$("$@" 2>&1); then ok "$name"; else bad "$name" "$(echo "$out" | tail -1)"; fi; }
# Wait up to $1 seconds for the first line of `status` to match the regex $2.
wait_status() { local end=$((SECONDS+$1)); while [ $SECONDS -lt $end ]; do "$CLI" status 2>/dev/null | head -1 | grep -qE "$2" && return 0; sleep 0.3; done; return 1; }
section() { echo; echo "$1"; }

section "Package"
ver=$(dpkg-query -W -f='${Version}' speak-all 2>/dev/null)
[ -n "$ver" ] && ok "installed: speak-all $ver" || bad "speak-all package installed"
[ "$("$CLI" --version | awk '{print $2}')" = "$ver" ] && ok "CLI version matches package" || bad "CLI version matches package" "$("$CLI" --version)"
for f in /usr/bin/speak-all /usr/bin/speak-all-gui /usr/share/speak-all/helpers/atspi_helper.py \
         /usr/lib/systemd/user/speak-all.service "/usr/share/applications/Speak All.desktop"; do
  [ -e "$f" ] && ok "file $f" || bad "file $f"
done
cmp -s "$REPO/helpers/atspi_helper.py" /usr/share/speak-all/helpers/atspi_helper.py \
  && ok "installed capture helper matches the source" || bad "installed capture helper matches the source"

if [ "${1:-}" = "--release" ]; then
  section "GitHub release v$ver"
  if gh release download "v$ver" --repo emeeran/speak-all --pattern '*.deb' --dir "$TMP" >/dev/null 2>&1; then
    deb=$(ls "$TMP"/*.deb)
    ok "downloaded $(basename "$deb")"
    want=$(gh release view "v$ver" --repo emeeran/speak-all --json body --jq .body | grep -oE '[0-9a-f]{64}')
    [ "$(sha256sum "$deb" | cut -d' ' -f1)" = "$want" ] && ok "SHA-256 matches the release notes" || bad "SHA-256 matches the release notes"
    [ "$(dpkg-deb -f "$deb" Version)" = "$ver" ] && ok "release version = installed version" || bad "release version = installed version"
    mkdir "$TMP/x" && dpkg-deb -x "$deb" "$TMP/x"
    for f in usr/bin/speak-all usr/bin/speak-all-gui usr/share/speak-all/helpers/atspi_helper.py; do
      cmp -s "$TMP/x/$f" "/$f" && ok "installed /$f is the released one" || bad "installed /$f is the released one"
    done
  else
    bad "download release asset"
  fi
fi

section "Daemon"
[ "$(systemctl --user is-active speak-all.service)" = active ] && ok "systemd service active" || bad "systemd service active"
n=$(pgrep -cf "^/usr/bin/speak-all daemon")
[ "$n" = 1 ] && ok "exactly one daemon running" || bad "exactly one daemon running" "found $n"
restarts=$(systemctl --user show speak-all.service -p NRestarts --value)
[ "${restarts:-0}" -lt 5 ] && ok "no restart loop (NRestarts=$restarts)" || bad "no restart loop" "NRestarts=$restarts"
check "a second daemon exits cleanly" "$CLI" daemon
[ -S "${XDG_RUNTIME_DIR:-/run/user/$UID}/speak-all.sock" ] && ok "socket present" || bad "socket present"
check "doctor" "$CLI" doctor

section "Speech and playback controls"
"$CLI" stop >/dev/null 2>&1
check "say" "$CLI" say "Speak All end to end test. Sentence two follows here. And this is sentence three. Sentence four ends the test."
wait_status 15 "^▶" && ok "status shows reading" || bad "status shows reading" "$("$CLI" status)"
check "pause" "$CLI" pause
wait_status 3 "^⏸" && ok "status shows paused" || bad "status shows paused" "$("$CLI" status)"
check "resume" "$CLI" resume
check "faster" "$CLI" faster
check "slower" "$CLI" slower
check "rate 1.0" "$CLI" rate 1.0
"$CLI" status | grep -q "1.00×" && ok "speed back at 1.00×" || bad "speed back at 1.00×" "$("$CLI" status)"
check "next" "$CLI" next
check "prev" "$CLI" prev
check "stop" "$CLI" stop
wait_status 3 "^Idle" && ok "idle after stop" || bad "idle after stop" "$("$CLI" status)"

section "Documents"
printf '# E2E heading\n\nThis markdown file is read by the end to end test. It has **bold** text and a [link](https://example.com).\n' > "$TMP/t.md"
printf 'Plain text document for the end to end test.\n' > "$TMP/t.txt"
for f in t.md t.txt; do
  check "open $f" "$CLI" open "$TMP/$f"
  wait_status 15 "^[▶⏸]" && ok "reading $f" || bad "reading $f"
  "$CLI" stop >/dev/null
done

section "Capture"
focus=$(python3 /usr/share/speak-all/helpers/atspi_helper.py focus)
if ! echo "$focus" | grep -q '"role": "terminal"'; then
  echo "  - skipped: the focused window is not a terminal ($focus). Keep this terminal focused while the test runs."
else
if command -v wl-copy >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ]; then
  # Unique per run: Speak All won't re-read a selection that hasn't changed since the last read.
  wl-copy --primary "Primary selection test sentence for Speak All, run $RANDOM$RANDOM."
  sleep 0.5
  probe=$("$CLI" capture-probe 2>&1)
  echo "$probe" | grep -q "Primary selection test sentence" && ok "capture-probe sees the PRIMARY selection" || bad "capture-probe sees the PRIMARY selection"
  check "read-selection" "$CLI" read-selection
  wait_status 15 "^[▶⏸]" && ok "reading the selection" || bad "reading the selection"
  "$CLI" stop >/dev/null
  # Smart read in a terminal: AT-SPI sees no highlighted text, so the leftover PRIMARY text is
  # ignored and it reads from the cursor, which a terminal refuses without a selection.
  msg=$("$CLI" read 2>&1)
  echo "$msg" | grep -qi "terminal's cursor" && ok "smart read: terminal asks for a selection" || bad "smart read: terminal asks for a selection" "$msg"
  "$CLI" stop >/dev/null
else
  echo "  - skipped (needs wl-copy on Wayland)"
fi
sel=$(python3 /usr/share/speak-all/helpers/atspi_helper.py selection)
echo "$sel" | grep -q '"error": "no selection"' && ok "helper: definite no-selection in the terminal" || bad "helper: definite no-selection in the terminal" "$sel"
cur=$(python3 /usr/share/speak-all/helpers/atspi_helper.py cursor)
echo "$cur" | grep -q "terminal-needs-selection" && ok "helper: terminal cursor needs a selection" || bad "helper: terminal cursor needs a selection" "$cur"
fi

section "WebKitGTK safety"
gui_started=false
if ! pgrep -x speak-all-gui >/dev/null; then setsid /usr/bin/speak-all-gui >/dev/null 2>&1 </dev/null & gui_started=true; sleep 3; fi
r=$(python3 - <<'EOF'
import sys
sys.argv = ["x", "none"]
exec(open("/usr/share/speak-all/helpers/atspi_helper.py").read().split("if __name__ ==")[0])
apps = {app_name(a): is_webkit_app(a) for a in children(Atspi.get_desktop(0))}
print(apps.get("speak-all-gui"), apps.get("ptyxis", apps.get("gnome-terminal-server")), apps.get("Google Chrome"))
EOF
)
set -- $r
[ "$1" = True ] && ok "WebKit app detected (speak-all-gui)" || bad "WebKit app detected (speak-all-gui)" "$r"
[ "${2:-}" != True ] && ok "terminal is not treated as WebKit" || bad "terminal is not treated as WebKit"
[ "${3:-}" != True ] && ok "Chrome is not treated as WebKit" || bad "Chrome is not treated as WebKit"
web=$(pgrep -P "$(pgrep -xo speak-all-gui)" -f WebKitWebProcess | head -1)
[ -n "$web" ] && ok "app page process alive (pid $web)" || bad "app page process alive"
$gui_started && pkill -x speak-all-gui

section "Shortcuts"
before=$("$CLI" hotkeys --json)
echo "$before" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert any(a["id"]=="read" for a in d["actions"])' \
  && ok "hotkeys --json lists the actions" || bad "hotkeys --json lists the actions"
conf=$(echo "$before" | python3 -c 'import json,sys; print(sum(len(a["conflicts"]) for a in json.load(sys.stdin)["actions"]))')
[ "$conf" = 0 ] && ok "no conflicts with desktop shortcuts" || bad "no conflicts with desktop shortcuts" "$conf"
reg=$(gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings)
read_key=$(echo "$before" | python3 -c 'import json,sys; print(next(a["keys"] for a in json.load(sys.stdin)["actions"] if a["id"]=="read"))')
found=false
for p in $(echo "$reg" | tr -d "[]'," ); do
  s="org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:$p"
  [ "$(gsettings get "$s" command)" = "'/usr/bin/speak-all read'" ] && [ "$(gsettings get "$s" binding)" = "'$read_key'" ] && found=true
done
$found && ok "GNOME has Read registered on $read_key" || bad "GNOME has Read registered on $read_key"
old=$(echo "$before" | python3 -c 'import json,sys; print(next(a["keys"] for a in json.load(sys.stdin)["actions"] if a["id"]=="read-selection"))')
check "hotkeys set read-selection Super+Alt+F9" "$CLI" hotkeys set read-selection Super+Alt+F9
"$CLI" hotkeys --json | grep -q '"previous":"'"$old"'"' && ok "previous binding recorded" || bad "previous binding recorded"
check "hotkeys undo read-selection" "$CLI" hotkeys undo read-selection
now=$("$CLI" hotkeys --json | python3 -c 'import json,sys; print(next(a["keys"] for a in json.load(sys.stdin)["actions"] if a["id"]=="read-selection"))')
[ "$now" = "$old" ] && ok "undo restored '$old'" || bad "undo restored '$old'" "now '$now'"

section "Online only / local only"
check "online-only on" "$CLI" online-only on
"$CLI" status | grep -q "online voices only" && ok "status shows online voices only" || bad "status shows online voices only" "$("$CLI" status | head -1)"
"$CLI" local-only on >/dev/null
"$CLI" config | grep -qE '^online_only = false' && ok "local-only turns online-only off" || bad "local-only turns online-only off"
"$CLI" local-only off >/dev/null
check "online-only off" "$CLI" online-only off

section "Chrome right-click (native messaging host)"
host() { python3 - "$1" "$2" <<'PY'
import json, struct, subprocess, sys
b = sys.argv[2].encode()
p = subprocess.run(["/usr/bin/speak-all", sys.argv[1]], input=struct.pack("=I", len(b)) + b, capture_output=True, timeout=15)
n = struct.unpack("=I", p.stdout[:4])[0]
print(json.loads(p.stdout[4:4 + n])["ok"])
PY
}
EXT="chrome-extension://nijhhbeppbnhjciaiaanjhmnhapkmgba/"
[ "$(host "$EXT" '{"action":"say","text":"Chrome right click test."}')" = True ] && ok "host: say" || bad "host: say"
wait_status 15 "^[▶⏸]" && ok "reading text from the extension" || bad "reading text from the extension"
[ "$(host "$EXT" '{"action":"stop"}')" = True ] && ok "host: stop" || bad "host: stop"
[ "$(host "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/" '{"action":"stop"}')" = False ] && ok "host refuses other extensions" || bad "host refuses other extensions"
reg=0
for d in google-chrome chromium BraveSoftware/Brave-Browser microsoft-edge vivaldi; do
  [ -d "$HOME/.config/$d" ] || continue
  f="$HOME/.config/$d/NativeMessagingHosts/com.speakall.host.json"
  grep -q '"/usr/bin/speak-all"' "$f" 2>/dev/null && reg=$((reg+1)) || bad "host registered for $d"
done
[ $reg -gt 0 ] && ok "host registered for $reg browser(s)"
[ -f /usr/share/speak-all/chrome-extension/manifest.json ] && ok "extension files installed" || bad "extension files installed"

section "Context menus"
check "Speak menu pops up" bash -c "'$CLI' menu && for i in \$(seq 20); do pgrep -f 'speak-all-gui --menu' >/dev/null && exit 0; sleep 0.25; done; exit 1"
pkill -f "speak-all-gui --menu"
[ -e /usr/share/nautilus-python/extensions/speak_all.py ] && ok "Files extension installed" || bad "Files extension installed"
if python3 -c 'import gi; gi.require_version("Nautilus","4.1")' 2>/dev/null || python3 -c 'import gi; gi.require_version("Nautilus","4.0")' 2>/dev/null; then
  ok "nautilus-python available"
else
  [ -x "$HOME/.local/share/nautilus/scripts/Read aloud with Speak All" ] && ok "Files script fallback installed" || bad "Files right-click available"
fi

echo
echo "$pass passed, $fail failed"
[ "$fail" = 0 ]
