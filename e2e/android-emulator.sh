#!/usr/bin/env bash
# G1 emulator checks (docs/superpowers/plans/2026-11-29-android-apk.md), run
# by the android workflow inside android-emulator-runner. Needs PKG_A and
# PKG_B from webwrap-apk-spike, and its APKs in out/.
set -euo pipefail

# logcat on any failure, explicit exits included.
trap 'rc=$?; if [ "$rc" -ne 0 ]; then echo "::group::logcat"; adb logcat -d | tail -300; echo "::endgroup::"; fi' EXIT

# The whole dump first: grep -m1 on the pipe would SIGPIPE dumpsys under pipefail.
field() { # <package> <pattern>
  local dump
  dump=$(adb shell dumpsys package "$1" | tr -d '\r')
  grep -m1 "$2" <<<"$dump"
}

refused() { # <expected error> <apk>
  local out
  if out=$(adb install -r "$2" 2>&1); then
    echo "FAIL: $2 installed, expected $1"
    exit 1
  fi
  echo "$out"
  grep -q "$1" <<<"$out" || { echo "FAIL: $2 was refused, but not with $1"; exit 1; }
  echo "ok: $2 refused with $1"
}

echo "== gate 2: two apps side by side"
adb install out/a.apk
adb install out/b.apk
packages=$(adb shell pm list packages | tr -d '\r')
grep -x "package:$PKG_A" <<<"$packages"
grep -x "package:$PKG_B" <<<"$packages"

echo "== launch each"
for pkg in "$PKG_A" "$PKG_B"; do
  adb shell am start -W -n "$pkg/dev.webwrap.runtime.MainActivity"
  sleep 5
  pid=$(adb shell pidof "$pkg" | tr -d '\r') || true
  [ -n "$pid" ] || { echo "FAIL: $pkg is not running 5 s after launch"; exit 1; }
  echo "ok: $pkg running as pid $pid"
done

echo "== gate 3: a higher version updates in place"
first=$(field "$PKG_A" firstInstallTime)
adb install -r out/a2.apk
field "$PKG_A" 'versionCode=2 ' || { echo "FAIL: $PKG_A is not at version 2"; exit 1; }
[ "$(field "$PKG_A" firstInstallTime)" = "$first" ] || { echo "FAIL: the update reinstalled"; exit 1; }
echo "ok: updated, $first kept"

echo "== refusals"
refused INSTALL_FAILED_VERSION_DOWNGRADE out/a.apk
refused INSTALL_FAILED_UPDATE_INCOMPATIBLE out/a-otherkey.apk

echo "all emulator checks passed"

# TEMPORARY (G2 step 1): measure pop-ups from the bundled test page. Not a gate.
echo "== pop-up measurement"
adb logcat -c
size=$(adb shell wm size | tr -d '\r' | awk '{print $NF}')
w=${size%x*}; h=${size#*x}
adb shell am start -W -n "$PKG_B/dev.webwrap.runtime.MainActivity"; sleep 3
adb shell input tap $((w / 2)) $((h / 4)); sleep 4
adb shell am start -W -n "$PKG_B/dev.webwrap.runtime.MainActivity"; sleep 3
adb shell input tap $((w / 2)) $((h * 3 / 4)); sleep 4
adb shell am start -W -n "$PKG_B/dev.webwrap.runtime.MainActivity"; sleep 2
echo "-- webwrap lines"; adb logcat -d -s webwrap | tr -d '\r' || true
echo "-- VIEW starts"; adb logcat -d | tr -d '\r' | grep -E 'START u0 .*act=android.intent.action.VIEW' | cut -c1-300 || true
