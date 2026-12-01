#!/usr/bin/env bash
# G4 emulator checks (docs/superpowers/plans/2026-11-29-android-apk.md): files
# opened from the Files app (DocumentsUI) reach the site, Photopea's save
# writes back through the content resolver, and a download (Photopea's
# export) is saved where Android's picker points. Run by the android workflow after
# android-emulator.sh, with out/p.apk (the photopea adapter) and A (generic,
# example.com) installed, and small.psd and second.psd made.
set -euo pipefail

mkdir -p files-out
trap 'rc=$?
  adb exec-out screencap -p > files-out/last.png || true
  adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 && adb pull /sdcard/ui.xml files-out/last.xml >/dev/null || true
  adb logcat -d > files-out/logcat.txt || true
  if [ "$rc" -ne 0 ]; then echo "::group::webwrap log"; adb logcat -d -s webwrap | tail -100; echo "::endgroup::"; fi' EXIT

# Wait up to $3 s (default 60) for a `webwrap:` logcat line matching an ERE.
logged() { # <pattern> <what> [seconds]
  local log
  for _ in $(seq "${3:-60}"); do
    log=$(adb logcat -d -s webwrap | tr -d '\r')
    if grep -qE "$1" <<<"$log"; then echo "ok: $2"; return; fi
    sleep 1
  done
  echo "FAIL: $2"
  tail -20 <<<"$log"
  exit 1
}

# Tap the first visible node whose text is $1, waiting up to 20 s. Web
# pages also list hidden elements, with empty bounds: those are skipped.
tap_text() { # <text>
  local xml match x1 y1 x2 y2
  for _ in $(seq 20); do
    adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 || true
    xml=$(adb shell cat /sdcard/ui.xml 2>/dev/null || true)
    while read -r match; do
      [ -n "$match" ] || continue
      read -r x1 y1 x2 y2 <<<"$(grep -oE '[0-9]+' <<<"${match##*bounds=}" | tr '\n' ' ')"
      if [ "$x2" -gt "$x1" ] && [ "$y2" -gt "$y1" ]; then
        adb shell input tap $(((x1 + x2) / 2)) $(((y1 + y2) / 2))
        return
      fi
    done <<<"$(grep -oE "text=\"$1\"[^>]*bounds=\"\[[0-9]+,[0-9]+\]\[[0-9]+,[0-9]+\]\"" <<<"$xml" || true)"
    sleep 1
  done
  echo "no \"$1\" on screen"
  return 1
}

DOCS=$(adb shell pm list packages documentsui | tr -d '\r' | sed -n 's/^package://p' | head -1)
DIR=/sdcard/Download

# Open $1 from the Files app with the app labelled $2, as a person would.
open_with() { # <file> <app label>
  adb shell am start -n "$DOCS/com.android.documentsui.files.FilesActivity" \
    -a android.intent.action.VIEW -t vnd.android.document/directory \
    -d 'content://com.android.externalstorage.documents/document/primary%3ADownload' >/dev/null
  tap_text "$1" || { echo "FAIL: the Files app does not show $1"; exit 1; }
  # Every generated app takes .psd, so Android asks which: once. The chooser
  # can rebuild its list under a tap, leaving nothing chosen: then again.
  for _ in 1 2 3; do
    tap_text "$2" || { echo "FAIL: Android did not offer $2 for $1"; exit 1; }
    sleep 1
    tap_text 'Just once' || tap_text 'Once' || true
    sleep 2
    adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 || true
    adb shell cat /sdcard/ui.xml 2>/dev/null | grep -q 'text="Just once"' || return 0
  done
  echo "FAIL: Android's chooser never took $2"
  exit 1
}

adb logcat -c
adb install -r out/p.apk
adb push small.psd "$DIR/small.psd"
adb push second.psd "$DIR/second.psd"
before=$(adb shell stat -c %Y "$DIR/small.psd" | tr -d '\r')
sleep 2

echo "== generic site: a file the page has no upload box for"
open_with small.psd 'Example A'
logged 'received small.psd' 'A received small.psd from the Files app'
logged 'delivered small.psd' 'A delivered it to example.com'
logged 'open-failed' 'example.com did not accept it, and A knows'

echo "== Photopea: open from the Files app, save back with File > Save"
adb logcat -c
open_with small.psd Photopea
logged 'files-on photopea' 'the Photopea app turned files on'
logged 'received small.psd' 'it received small.psd'
logged 'delivered small.psd' 'live Photopea was ready and got the file' 240
logged 'opened small.psd' 'Photopea opened it' 120
# Photopea's own menu, as a person would (CI's Ctrl+S never reached it).
tap_text File || { echo "FAIL: no File menu"; exit 1; }
sleep 2
adb exec-out screencap -p > files-out/menu.png
tap_text Save || { echo "FAIL: no Save in the File menu"; exit 1; }
logged 'saved small.psd' 'File > Save saved small.psd back' 120
after=$(adb shell stat -c %Y "$DIR/small.psd" | tr -d '\r')
[ "$after" != "$before" ] || { echo "FAIL: small.psd was not written"; exit 1; }
magic=$(adb shell head -c 4 "$DIR/small.psd")
[ "$magic" = 8BPS ] || { echo "FAIL: small.psd is no longer a PSD: $magic"; exit 1; }
echo "ok: small.psd rewritten by Photopea, still a PSD"

echo "== a second file reaches the running app (singleTask)"
pid=$(adb shell pidof "$PKG_P" | tr -d '\r')
open_with second.psd Photopea
logged 'delivered second.psd' 'second.psd reached the running Photopea app'
[ "$(adb shell pidof "$PKG_P" | tr -d '\r')" = "$pid" ] || { echo "FAIL: the app restarted"; exit 1; }
echo "ok: same process, $pid"

echo "== a download: Photopea's File > Export as > PNG, saved with Android's picker"
adb logcat -c
tap_text File || { echo "FAIL: no File menu"; exit 1; }
tap_text 'Export as' || { echo "FAIL: no Export as in the File menu"; exit 1; }
tap_text PNG || { echo "FAIL: no PNG under Export as"; exit 1; }
sleep 2
adb exec-out screencap -p > files-out/export.png
tap_text Save || { echo "FAIL: no Save in Photopea's export window"; exit 1; }
logged 'download [^ ]+[.]png' "the export reached the app as a download"
sleep 2
adb exec-out screencap -p > files-out/picker.png
tap_text '(Save|SAVE)' || { echo "FAIL: no Save in Android's picker"; exit 1; }
logged 'saved [^ ]+[.]png' 'the app wrote it where the picker pointed'
png=$(adb logcat -d -s webwrap | tr -d '\r' | sed -n 's/.* saved \([^ ]*[.]png\)$/\1/p' | tail -1)
adb shell ls "$DIR/$png" >/dev/null 2>&1 || { echo "FAIL: no $png in $DIR"; adb shell ls -R /sdcard | grep '[.]png' || true; exit 1; }
magic=$(adb exec-out head -c 4 "$DIR/$png" | od -An -tx1 | tr -d ' \n')
[ "$magic" = 89504e47 ] || { echo "FAIL: $png is not a PNG: $magic"; exit 1; }
echo "ok: $png saved in $DIR, a PNG"

echo "all file checks passed"
