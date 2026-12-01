# Evidence: files on Android (sub-project G, phase G4)

Date: 2026-12-01. Branch `feat/android-files`. Spec: `docs/superpowers/specs/2026-11-29-android-apk-design.md`. Plan: `docs/superpowers/plans/2026-11-29-android-apk.md` (section G4). D's design, which this ports: `docs/superpowers/specs/2026-11-20-file-bridge-and-adapters-design.md`.

**What it closes, from CI and the emulator:** the Android half of gate 4 as far as an emulator can show it. A PSD opened from the Files app reaches live Photopea, and Photopea's own save writes it back over the original. A second file reaches the running app. A site with no way to take a file is detected.

**What it does not prove:** that the app itself opens and saves on a phone. Z7, the probe, ran on the user's tablet (section 1). The Open with and save checks there (Z8) are queued in `docs/windows-runs/NEXT.md`, and G closes when they pass.

## 1. Step 1: the measurement

`spikes/android-files-probe` (deleted once Z7 was recorded; it is in history at `9089943`) was a 1.3 MB app that opens any file (VIEW and SEND for `*/*`), shows what it was granted, and times both transports. CI's `files-probe` job opens a 151 MB PSD from the emulator's Files app (`com.google.android.documentsui`, API 35, WebView 124) by tapping it, as a person would (run 46561050603):

| Measured | Result |
| --- | --- |
| Grant from the Files app's Open | read **and write** (`FLAG_GRANT_WRITE_URI_PERMISSION`; `checkCallingOrSelfUriPermission` agrees); not persistable |
| URI | `content://com.android.externalstorage.documents/document/primary%3ADownload%2Fprobe-autorun.psd`, a document URI whose flags allow write, delete, rename and move |
| MIME type sent for `.psd` | `image/x-photoshop`, Android's own, **not** `image/vnd.adobe.photoshop` |
| Open: the page fetching the file, streamed by `shouldInterceptRequest` from the content resolver | 151,230,040 bytes in 2.98 s (48 MB/s); the app process stayed at 71 MB |
| Save: the page posting 4 MiB `ArrayBuffer` chunks through a `WebMessageListener`, each acknowledged, into `openOutputStream(uri, "wt")` | 1.71 s natively, 1.85 s in the page; the app's peak 124 MB |
| The saved file | the same bytes (SHA-256 equal), and its modification time moved, so it was really written |

**Verdict: go.** The Files app grants write, `"wt"` works, and 151 MB crosses each way in seconds without large heaps.

**On the phone (Z7, 2026-12-01).** The user ran the probe on a Samsung Galaxy Tab S9+ (SM-X810, API 36, WebView 158.0.8127.92), with a 69,509,748-byte PSD in the file manager `com.droid.wayfinder`. They used **Open with** first, then **Share**:

| Measured | Open with (`VIEW`) | Share (`SEND`) |
| --- | --- | --- |
| URI | `content://com.droid.wayfinder.fileprovider/external/Download/…/MockUp_2.psd`: a `FileProvider` URI, not a document URI | same |
| MIME type sent and resolved | `image/x-photoshop` | same |
| Write granted by the intent (`flagWrite`) | **yes** | **no** |
| `canWrite` | true | true, but only because the earlier grant still applied. The probe is `singleTask`, so both intents reached one activity, which keeps the write grant it got from Open with |
| Provider columns | `_display_name`, `_size`, `mime_type`, `last_modified`, `flags` 2 (write supported) | same |
| Open: fetch | 2.51 s (26 MB/s); the app 141 MB | 2.30 s (29 MB/s); the app 148 MB |
| Save: 4 MiB chunks into `"wt"` | 0.38 s natively, 0.41 s in the page; peak 158 MB | 0.42 s natively, 0.44 s in the page; peak 169 MB |

Open with's save really wrote the file: `last_modified` had moved by the Share run, 70 s later.

**What Z7 changes: nothing.**
- Open with grants write, so the app saves back over the original.
- Share alone grants read only, so the app offers **Save a copy…** (Z8 step 4 accepts either outcome).
- The phone also types `.psd` as `image/x-photoshop`, so the second association filter matters there too.
- The runtime decides from the grant, not from which file manager sent the file. A file manager not measured here (Samsung's My Files, Files by Google) can at worst grant read only, which also ends in **Save a copy…**.

**Two design consequences:**

1. **Association filters** now also list Android's MIME type for the extension when it differs from the association's (`crates/webwrap-apk/src/android-mime.types`: AOSP's `mime.types` and `android.mime.types`, applied with libcore `MimeMap`'s precedence). Without it, the app was not offered for `.psd` at all.
2. **Opening uses messages too, not the measured fetch.** A fetch from a site with a service worker goes through the worker, which `WebViewClient.shouldInterceptRequest` never sees; Excalidraw has one. Chunks in both directions need no WebViewClient wrapper and no service-worker hook. The save measurement above is the same mechanism in the other direction.

## 2. What was built

- **`Files.kt`** (`android/template/gen/android/app/src/main/java/dev/webwrap/runtime/`) owns tokens and every resolver call:
  - VIEW and SEND URIs (`onCreate`, and `onNewIntent` under `singleTask`), and Photopea's File › Open (`ACTION_OPEN_DOCUMENT`), become random 128-bit tokens, delivered one at a time once the page says it is ready;
  - pages reach it through the injected `__webwrap` object, a `WebMessageListener` limited to the trusted origins and to main frames, so Photopea's frame and other sites never see it;
  - bytes cross as 4 MiB `ArrayBuffer` chunks, each acknowledged, both ways;
  - a save is staged in the cache and written over the original with `openOutputStream(uri, "wt")` only once every byte arrived. If that write fails, the staged bytes are offered as a copy;
  - a read-only grant, or a document with no file, offers **Save a copy…** (`ACTION_CREATE_DOCUMENT`); later saves of that document go to the copy. Android's WebView has no downloads, so this replaces Windows' download;
  - resolver calls run on two workers (reads, writes), since a cloud provider can block until its file has downloaded;
  - a failed save always shows a box naming the file and the reason; a successful one is silent, as on Windows.
- **`android-bridge.js`** gives `photopea.js` and `generic.js` the part of WebView2's `chrome.webview` they use, so both run unchanged; their only change is falling back to it. On Android, Photopea's shell also reports an opened file.
- **The runtime** (`android/template/src/lib.rs`) picks the plan from the spec: the Windows Photopea shell page (`https://tauri.localhost/photopea.html`, the one bundled page the site may reach) or the site with the generic script. It hands the script and origins to `MainActivity.enableFiles` over JNI before navigating, and calls `revokeFiles` when a top-level page starts on another origin (gate 8: pending deliveries are cancelled and every token revoked, as D1).
- **Association filters** gain Android's MIME type (section 1).
- **Photopea's frame** gets third-party cookies, so its sign-in and settings work inside the shell.
- **The runtime starts on every load of the bundled page**, not only the first, so an activity Android recreates (Back at the root on API 24-30) opens the site again with files on.
- **The site keeps clear of the system bars.** G2's template drew edge to edge (forced from Android 15), so pages lay under the status bar: Photopea's menu sat under the clock, and CI's tap on File hit the status bar. The content view is now padded by the system-bar, cutout and keyboard insets.

**Departures from the plan:**

- **Tokens live in Kotlin, not `webwrap-bridge`.** The intents, the resolver, the message listener and the pickers are all Kotlin; crossing JNI for each message would add code and no check. The rules are D1's: opaque tokens, trusted main frames only, revocation on leaving, one save at a time, at most 4 GiB.
- **No URI scheme for opening** (section 1, consequence 2).
- **Generic sites get tier 3 only** (the upload box or a drop). Android's WebView has neither `FileSystemFileHandle` nor `showOpenFilePicker`, so tiers 1 and 2 do not exist there.

## 3. Automated results

Final runs on `bfbb7e0`: android 46633523329, windows 46633522958. The emulator is API 35, x86_64, with Google's Files app and live Photopea; files are opened the way a person does, by tapping them in the Files app and choosing the app in Android's chooser.

| Check | Where | Result |
| --- | --- | --- |
| A generic app (example.com, `.psd` associated) is offered for a `.psd`, receives it, delivers it, and learns the page has no upload box or drop target (tier 4) | emulator | pass |
| The Photopea app is offered for a `.psd`, turns files on, receives it, and live Photopea opens it: 0.9 s from the shell loading to delivery, 3.2 s to `opened` | emulator | pass |
| Photopea's **File › Save** writes it back over the original: the file's time moved, it still begins `8BPS`, and nothing asked a question | emulator | pass |
| A second `.psd` opened while the app runs reaches it, same process (`singleTask`), opened 0.2 s after Android handed it over | emulator | pass |
| The association filter lists both `image/vnd.adobe.photoshop` and `image/x-photoshop` (`aapt2 dump xmltree`); `android_mime` never adds `application/octet-stream` | android workflow; `webwrap-apk` tests (14) | pass |
| `android-bridge.js` against a fake `Files.kt`: chunked files, a wrong size, a failed read, an oversized file and save buffer (aborted, not waiting), a save sent in acknowledged 4 MiB chunks before its commit, order kept | android workflow (`android-bridge.test.mjs`) | pass |
| Windows, unchanged: `photopea.js` and `generic.js` behave as before (all D1-D4 cases, live Photopea with 151 MB included) | windows workflow, both runners | pass |
| G1-G3's emulator checks still pass with the new runtime | android workflow | pass |

Ctrl+S sent with `adb shell input keycombination` never reached Photopea, on two runs; the menu works. Ctrl+S is left to the phone check.

**Not automated:** a read-only grant's **Save a copy…** and Photopea's **File › Open** both go through Android's system pickers, which the phone check Z8 drives. Revocation (gate 8) is covered by review, not by a test: the runtime's navigation policy leaves no way for a test page to reach an untrusted top level.

## 4. Review

An independent review of the branch found 3 bugs, 5 risks and 2 questions, plus one older issue. All were fixed before merging:

- **A transfer could wait forever:** a buffer too large for the page's memory threw in `android-bridge.js` and nothing was answered, so no later file or save went through. It now reports `webwrap-file-abort` or `webwrap-save-abort`, and files over 4 GB are refused up front.
- **Data loss:** `"wt"` empties the original before the copy, and a failed copy deleted the staged bytes, the only intact copy. They are now offered as a copy.
- **A save could end twice, or write into another save's file:** a revoke or reload while the Save a copy picker was open ended the save but left the dialog, and the picker's result went to whatever save was current. A save now ends once, the picker remembers its save, and ending a save closes its dialog.
- **Crashes and freezes:** a dialog shown while the activity finished, and resolver calls on the UI thread (an ANR with cloud files).
- **Gate 8:** a revoke requeued the transfer in flight; it now cancels it, as D1 says.
- **A revoke during a write** told the page "not saved" while the write finished. Writes now finish and report.
- **Photopea in a frame** lacked third-party cookies (sign-in, settings).
- **Flaky CI:** the save waited a fixed time after delivery; it now waits for Photopea's opened report.
- **Associations** with `.bin`-like extensions would have added `application/octet-stream`, taking every untyped file. Never added now.
- **Older:** G2's start-once flag left a recreated activity on "Loading…" without files. Every load of the bundled page now starts.

Not done: sending a save straight from the page's bytes, to skip the copy into the save buffer. Windows makes the same copy, and saved 151 MB through it (D3).

## 5. Downloads, added before v1 (2026-12-01)

Branch `feat/android-downloads`. Android's WebView has no downloads, and the template never added any. So a site's own downloads did nothing: Excalidraw's Save to disk and Export image, and Photopea's File › Export as. The user chose to fix this before v1.

**What was built:**

- **`android-bridge.js` catches download links.** A link with a `download` attribute and a `blob:` or `data:` URL is caught when it is clicked in the page (a capture listener on the window, shadow roots included) or clicked by script while never added to the page (`HTMLAnchorElement.prototype.click` and `dispatchEvent`).
- **It reads the bytes without fetching.** For a `blob:` link it reads the page's own `Blob`, remembered from `URL.createObjectURL`. A `data:` link it decodes itself. So neither the site's Content-Security-Policy nor a revoke straight after `click()` can lose the download. Only a `blob:` URL made elsewhere, such as in a worker, is fetched.
- **The bytes go to `Files.kt` as a `webwrap-download`.** That is a save with token `download` and no file, ending in `ACTION_CREATE_DOCUMENT` with the link's name. Downloads go one at a time. Cancelling or failing one drops any queued after it, so a page cannot open picker after picker. A refused download (another save running, empty, or over 4 GB) says so in a box.
- **Photopea's frame gets the bridge too**, through `Plan.frames` and the document-start script's origin rules, but not the `__webwrap` object. There it only passes its downloads to the shell page (`postMessage` to `https://tauri.localhost`). `photopea.js` accepts them from that frame alone, on Android only.
- **A download from the web** (`http(s)`, `Content-Disposition`) goes to the browser through a `DownloadListener`, after a box asks the user. Any frame can start one without a tap, an ad's included.

**Review:** an independent review found no protocol, JNI or Windows bug. It raised two risks and one silent failure, all fixed on the branch:
- an unasked browser hand-off from any frame;
- a `fetch` that the site's CSP could block;
- a refused download that said nothing.

Also fixed from the review: picker after picker from a looping page; a stray download buffer left the save open; links in shadow roots; and the emulator check now reads the exact file it saved.

**CI on `682d81f`:** android 46672749237 and windows 46672749721 both passed.

| Check | Where | Result |
| --- | --- | --- |
| Photopea's **File › Export as › PNG**, tapped in live Photopea, reaches the app as a download from Photopea's frame; Android's picker saves it; `second.png` is in Downloads and begins with the PNG signature | emulator | pass |
| `android-bridge.js`: a script click on a detached link with its blob revoked at once; a dispatched `data:` link (percent-encoded UTF-8); a base64 `data:` link; a link in a shadow root; a worker's blob (fetched); one at a time; a cancel drops the queue; a stray buffer is given back; links without `download`, web links and other events left alone; Photopea's frame posts to the shell, and a frame in any other page is left alone | android workflow (`android-bridge.test.mjs`) | pass |
| G1-G4's emulator checks with the new runtime, and Windows unchanged (`photopea.js` only gained an Android branch) | both workflows | pass |

One run failed before reaching the download step: Android's chooser rebuilt its list under the tap that picked the app. The check now taps again when the chooser is still open.

**Not automated:** the box before a web download, and a generic site's download on a real page. The top-frame catch is the same code that runs in Photopea's frame, and is unit-tested. The optional phone check Z9 covers both.
