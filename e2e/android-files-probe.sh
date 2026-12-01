#!/usr/bin/env bash
# G4 step 1 on the emulator (docs/superpowers/plans/2026-11-29-android-apk.md):
# open a 151 MB PSD from the Files app (DocumentsUI) into the probe, record
# what DocumentsUI grants, and let the probe time the open and a save-back
# of the same bytes. Measurements are reported, not asserted; it fails only
# when the steps themselves break. Run by the android workflow.
set -euo pipefail

APK=spikes/android-files-probe/app/build/outputs/apk/debug/app-debug.apk
FILE=/sdcard/Download/probe-autorun.psd
mkdir -p probe-out
trap 'rc=$?
  adb exec-out screencap -p > probe-out/last.png || true
  adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 && adb pull /sdcard/ui.xml probe-out/last.xml >/dev/null || true
  adb logcat -d > probe-out/logcat.txt || true
  if [ "$rc" -ne 0 ]; then tail -200 probe-out/logcat.txt; fi' EXIT

probe_log() { adb logcat -d -s webwrap-probe | tr -d '\r'; }

# Wait up to $2 s for a probe line matching an ERE.
probe_logged() { # <pattern> <seconds>
  for _ in $(seq "$2"); do
    if grep -qE "$1" <<<"$(probe_log)"; then return; fi
    sleep 1
  done
  return 1
}

# Tap the first on-screen node whose text is $1, waiting up to 20 s.
tap_text() { # <text>
  local xml match x1 y1 x2 y2
  for _ in $(seq 20); do
    adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 || true
    xml=$(adb shell cat /sdcard/ui.xml 2>/dev/null || true)
    match=$(grep -oE "text=\"$1\"[^>]*bounds=\"\[[0-9]+,[0-9]+\]\[[0-9]+,[0-9]+\]\"" <<<"$xml" || true)
    if [ -n "$match" ]; then
      read -r x1 y1 x2 y2 <<<"$(grep -oE '[0-9]+' <<<"${match##*bounds=}" | tr '\n' ' ')"
      adb shell input tap $(((x1 + x2) / 2)) $(((y1 + y2) / 2))
      echo "tapped \"$1\""
      return
    fi
    sleep 1
  done
  return 1
}

adb logcat -G 16M
adb logcat -c
adb install -r "$APK"
adb push probe-autorun.psd "$FILE"
before_hash=$(adb shell sha256sum "$FILE" | cut -d' ' -f1)
before_time=$(adb shell stat -c %Y "$FILE" | tr -d '\r')
sleep 2

documentsui=$(adb shell pm list packages documentsui | tr -d '\r' | sed -n 's/^package://p' | head -1)
echo "Files app: $documentsui"
adb shell am start -n "$documentsui/com.android.documentsui.files.FilesActivity" \
  -a android.intent.action.VIEW -t vnd.android.document/directory \
  -d 'content://com.android.externalstorage.documents/document/primary%3ADownload'
tap_text probe-autorun.psd || { echo "FAIL: the Files app does not show probe-autorun.psd"; exit 1; }

# With other handlers installed, Android asks which app: pick the probe, once.
if ! probe_logged ' intent ' 10; then
  tap_text 'WebWrap probe' || true
  tap_text 'Just once' || tap_text 'Once' || true
  probe_logged ' intent ' 20 || { echo "FAIL: the probe never received the file"; exit 1; }
fi

probe_logged 'result (done|error)|failed' 300 || { echo "FAIL: the probe did not finish"; exit 1; }
sleep 2

echo "::group::what the probe measured"
probe_log
echo "::endgroup::"

after_hash=$(adb shell sha256sum "$FILE" | cut -d' ' -f1)
after_time=$(adb shell stat -c %Y "$FILE" | tr -d '\r')
echo "file unchanged in content: $([ "$before_hash" = "$after_hash" ] && echo yes || echo NO)"
echo "file written (mtime moved): $([ "$before_time" != "$after_time" ] && echo yes || echo no)"
probe_log > probe-out/probe.txt
