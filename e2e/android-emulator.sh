#!/usr/bin/env bash
# G1 and G2 emulator checks (docs/superpowers/plans/2026-11-29-android-apk.md), run
# by the android workflow inside android-emulator-runner. Needs PKG_A,
# PKG_B, PKG_C and PKG_D from webwrap-apk's spike example, and its APKs in out/.
set -euo pipefail

# logcat on any failure, explicit exits included.
trap 'rc=$?; if [ "$rc" -ne 0 ]; then echo "::group::logcat"; adb logcat -d | tail -300; echo "::endgroup::"; fi' EXIT

# The whole dump first: grep -m1 on the pipe would SIGPIPE dumpsys under pipefail.
field() { # <package> <pattern>
  local dump
  dump=$(adb shell dumpsys package "$1" | tr -d '\r')
  grep -m1 "$2" <<<"$dump"
}

# Wait up to 60 s for a `webwrap:` logcat line matching an ERE.
logged() { # <pattern> <what>
  local log
  for _ in $(seq 60); do
    log=$(adb logcat -d -s webwrap | tr -d '\r')
    if grep -qE "$1" <<<"$log"; then echo "ok: $2"; return; fi
    sleep 1
  done
  echo "FAIL: $2"
  tail -20 <<<"$log"
  exit 1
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

# A big buffer, so Google services' chatter cannot rotate our lines out
# before `logged` reads them; then only this run's lines count.
adb logcat -G 16M
adb logcat -c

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

echo "== G2: each app reads its own spec and opens its own site"
logged "spec-ok ${PKG_A#app.webwrap.a}" "A accepted its spec"
logged "loaded https://example.com/" "A loaded https://example.com/"
logged "spec-ok ${PKG_B#app.webwrap.a}" "B accepted its spec"
logged "loaded https://example.org/" "B loaded https://example.org/"

echo "== G2: specs the runtime must refuse"
adb install out/c.apk
adb shell am start -W -n "$PKG_C/dev.webwrap.runtime.MainActivity"
logged "spec-invalid its configuration is invalid" "C (http launchUrl) refused (gate 14)"
logged "loaded https://tauri.localhost/index.html#This%20app%20cannot%20start" "C shows the failure on its page"
adb install out/d.apk
adb shell am start -W -n "$PKG_D/dev.webwrap.runtime.MainActivity"
logged "spec-invalid this app is $PKG_D, but its configuration belongs to $PKG_A" "D (A's spec, another package) refused"
sleep 5
log=$(adb logcat -d -s webwrap | tr -d '\r')
if grep -q "loaded http://" <<<"$log"; then echo "FAIL: an http page loaded"; exit 1; fi
echo "ok: no http page loaded"

echo "== gate 2: each app keeps its WebView data in its own sandbox"
# Android isolates by application ID: different IDs give different users and
# data folders. This shows the two apps really got different sandboxes and
# that each WebView's data lives in its own.
adb root >/dev/null
adb wait-for-device
sleep 2
uid_a=$(adb shell stat -c %u "/data/data/$PKG_A" | tr -d '\r')
uid_b=$(adb shell stat -c %u "/data/data/$PKG_B" | tr -d '\r')
[ -n "$uid_a" ] && [ "$uid_a" != "$uid_b" ] || { echo "FAIL: A and B share uid $uid_a"; exit 1; }
dirs=$(adb shell ls -d "/data/data/$PKG_A/app_webview" "/data/data/$PKG_B/app_webview" 2>&1 | tr -d '\r')
for pkg in "$PKG_A" "$PKG_B"; do
  grep -qx "/data/data/$pkg/app_webview" <<<"$dirs" || { echo "FAIL: no app_webview for $pkg: $dirs"; exit 1; }
done
echo "ok: A runs as uid $uid_a, B as uid $uid_b, each with its own app_webview"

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

