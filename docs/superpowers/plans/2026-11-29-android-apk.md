# Android APK plan (sub-project G)

Spec: [`../specs/2026-11-29-android-apk-design.md`](../specs/2026-11-29-android-apk-design.md). One phase per branch, merged after CI. G1 is done with a **go**. G2-G4, below, were planned from its verdict and approved by the user on 2026-11-30.

## G1 spike: branch `feat/android-spike`

**Done 2026-11-30**, merged in `8197381`. Verdict: [`../../spikes/2026-11-29-android-template-rewrite.md`](../../spikes/2026-11-29-android-template-rewrite.md). It deviated from the plan below in four ways:

- the key file stores the certificate with the PKCS#8 key;
- the CLI runs through npm;
- `gen/android` is generated in CI;
- 16 KB pages come from `RUSTFLAGS`.

### Decisions made here

- **Signer: written here first.** `apksig-rs` 1.0.2 is about 43,000 lines, three weeks old, and pulls in cloud-KMS and big-integer crates. Reviewing it would take longer than writing a v2 signer, which is a few hundred lines: chunked SHA-256 digests of the three zip sections, the signed-data block, and a signature.
  - The key is **ECDSA P-256**, made and used with `ring`, which is already in `Cargo.lock`. v2 has accepted ECDSA since API 18, and `ring` cannot generate RSA keys.
  - The certificate is a minimal self-signed X.509 in DER, written by hand. No new dependency is needed.
  - `apksig-rs` stays the fallback if `apksigner verify` rejects ours and the cause can't be found.
- **Manifest editor: written here.** A decoder/encoder for Android binary XML, built on a string-valued tree.
  - The encoder builds a fresh string pool. Attribute names that have resource IDs come first, in the order of the resource map it writes, which is the rule Android's parser relies on.
  - Adding attributes such as `android:mimeType` to the new intent filters therefore needs no index bookkeeping.
  - The AXML crates found earlier (pyaxml-rs, libaxml, apk-info-axml) decode only, or are unmaintained.
- **Where the code lives:** `crates/webwrap-apk`, a library that G3's pack will call, plus a `webwrap-apk-spike` binary.
  - The library has no Windows code, so `cargo test -p webwrap-apk` runs on Linux.
- **Template app:** `android/template/`, a minimal Tauri 2.11.5 app with no plugins (the runtime uses none). Its own `[workspace]` keeps it out of the main workspace.
  - Identifier `dev.webwrap.runtime`, so the Kotlin namespace matches what G2 will ship.
  - `gen/android` is committed, with `applicationId = "app.webwrap.template"` in `app/build.gradle.kts`.
  - `.cargo/config.toml` adds `-C link-arg=-Wl,-z,max-page-size=16384` for both Android targets, so `.so` segments are 16 KB-aligned whatever NDK the runner has.

### Steps

1. **Template build in CI** (`.github/workflows/android.yml`, on `ubuntu-latest`; triggers as in `windows.yml`).
   - Toolchain: Java 17, `rustup target add aarch64-linux-android x86_64-linux-android`, and the preinstalled SDK and NDK.
   - Build with `npx -y @tauri-apps/cli@2.11.5 android build --apk --target aarch64 x86_64` in `android/template`.
   - Upload the unsigned universal release APK as an artifact.
   - Record its size and its `aapt2 dump badging` and `aapt2 dump xmltree` output in the job log.
2. **`webwrap-apk` library.**
   - `axml`: decode to a tree and encode it back. Unit test: the template's manifest decodes and re-encodes to the same element tree.
   - `rewrite(template, Edit { application_id, label, version_code, version_name, associations, icon_png, spec_json })`:
     - edits the manifest (`package`, every string containing the placeholder, every `android:label`, version, and one `VIEW`/`SEND` filter per association on `MainActivity`);
     - replaces `assets/webwrap-spec.json` and the launcher PNGs. In the spike these are just resized to each PNG's own size; the masks and safe zone come in G3;
     - copies everything else raw, re-padding stored entries (`.so` to 16 KB, others to 4).
   - `sign(apk, key)`: v2 only. `Key::generate()` and PKCS#8 load and save.
   - Linux tests, against a small committed fixture APK built once from the template:
     - no entry still contains `app.webwrap.template`;
     - alignment;
     - the signature block parses, and its digests match a recomputation.
3. **Spike binary and checks** (a second CI job that needs the template artifact):
   - It writes `a.apk` (site A, version 1), `a2.apk` (A, version 2), `b.apk` (site B), and `a-otherkey.apk` (A, version 3, a second key).
   - Static checks:
     - `apksigner verify --verbose --min-sdk-version 24` on each file;
     - `zipalign -c -P 16 4`;
     - `aapt2 dump badging`: the package, label, version and filters;
     - `readelf -lW` on each `.so`: every `LOAD` segment aligned to `0x4000`;
     - a byte scan of every entry, plus `aapt2 dump resources`, for the placeholder.
   - Emulator checks, using `reactivecircus/android-emulator-runner` with KVM enabled, an x86_64 image, API 35:
     - install `a.apk` and `b.apk`, and see both packages listed (gate 2);
     - `am start` on each, and check its process is alive after 5 s;
     - install `a2.apk` with `-r`, which succeeds with the same first-install time (gate 3);
     - reinstalling `a.apk` fails with `INSTALL_FAILED_VERSION_DOWNGRADE`;
     - `a-otherkey.apk` fails with `INSTALL_FAILED_UPDATE_INCOMPATIBLE`.
4. **Verdict** in `docs/spikes/2026-11-29-android-template-rewrite.md`. It records:
   - each check's result;
   - the template's size, which goes into the generator;
   - whether the resource table needed its package name patched;
   - any placeholder hits in dex;
   - the go/no-go.

   On a no-go, stop and take it back to the user, as the spec says.

### Done when

- CI's Android job is green.
- The verdict is written, and `HANDOVER.md` says what G2 starts from.

## G2 Android runtime: branch `feat/android-runtime`

**Done 2026-12-01.** Evidence: [`../../evidence/2026-12-01-android-runtime.md`](../../evidence/2026-12-01-android-runtime.md).

- Pop-ups reach the browser through the `MainActivity` delegate, measured with Chrome. API 24-25 keeps Android's default.
- Two things were added in review: pop-ups need a user gesture, and the bundled origins are refused once the site opens.
- The test apps are now webwrap-apk's `spike` example.

Starts from the G1 verdict ([`../../spikes/2026-11-29-android-template-rewrite.md`](../../spikes/2026-11-29-android-template-rewrite.md)). Gates 2 and 14 (Android half).

### Decisions made here

- **The runtime replaces the template app in place.** `android/template` keeps its path, crate name, `.so` name, namespace `dev.webwrap.runtime` and placeholder ID. The G1 rewrite and CI then keep working unchanged.
  - It gains `webwrap-spec` as a path dependency (`../../crates/webwrap-spec`). Its own `[workspace]` stays.
  - `crates/webwrap-runtime` stays Windows-only. Only `webwrap-spec` is shared: validation, `nav_verdict` and `is_trusted_origin`.
- **`gen/android` is committed.** `MainActivity.kt` needs code (below).
  - CI stops running `android init`.
  - The `applicationId` placeholder lives in the committed `app/build.gradle.kts`.
  - The files Tauri regenerates on every build are ignored: wry's Kotlin under `app/src/main/java/dev/webwrap/runtime/generated/`, `tauri.properties`, and `jniLibs`.
- **Reading the spec.**
  - The window opens on the bundled `ui/index.html`, which says "Loading…" and is where startup errors appear.
  - Rust then reads `assets/webwrap-spec.json` through JNI: `WebviewWindow::with_webview`, then `jni_handle().exec`, then `activity.getAssets().open(...)`. This uses `jni` `=0.21.1`, already in `Cargo.lock` through wry.
  - The spec is validated with `AppSpec::from_slice`. The runtime also requires `activity.getPackageName() == "app.webwrap.a" + app_id`, so a spec copied into another app's APK is refused.
  - Then the window navigates to `launch_url`.
  - A rewritten APK cannot embed the spec in the `.so` the way the PE resource works on Windows: the frontend assets are compiled into the `.so`.
- **Navigation:** `on_navigation(|url| nav_verdict(url, NavEvent::TopLevel).is_allow())`, as on Windows. wry routes `shouldOverrideUrlLoading` through it.
- **Pop-ups.** Tauri's `on_new_window` is not supported on Android (its docs), and wry's `RustWebChromeClient` is a final class.
  - `MainActivity.onWebViewCreate` turns on `setSupportMultipleWindows(true)`.
  - It installs a chrome client that forwards wry's 11 overridden methods to a `RustWebChromeClient`, and adds `onCreateWindow`. That catches the pop-up's first URL in a throwaway `WebView`, and opens http(s) URLs with `ACTION_VIEW` in the browser. Any other URL is dropped.
  - **Step 1 measures this first.** If the delegate cannot be installed, the fallback is Android's default, which loads the pop-up in place under the navigation policy. That fallback differs from the spec ("sends pop-ups to the browser"), so it goes back to the user.
- **Logging:** `webwrap: <event>` lines, the Android twin of the Windows stderr lines, go to logcat through `__android_log_write`. That is one `extern "C"` declaration; `liblog` is already linked. Events:
  - `spec-ok <app_id>`;
  - `spec-invalid <reason>`;
  - `loaded <url>` (from `on_page_load`);
  - `blocked <url>`;
  - `popup-browser <url>`.
- **Isolation needs no code.** Android gives each application ID its own UID and `/data/data/<id>`.

### Steps

1. **Measure pop-ups.** Add the `MainActivity.kt` delegate. On a temporary commit, reverted after measuring, the bundled page calls `window.open` and has a `target=_blank` link. In the emulator, record from logcat what each does, then write it into the evidence doc.
2. **Runtime code** in `android/template/src/lib.rs`, split into `spec.rs` and `log.rs` if it passes about 200 lines. Unit tests (host, `cargo test` in `android/template`) cover the spec and package-name check as a pure function, `check(spec_bytes, package) -> Result<AppSpec, String>`.
3. **The spike binary writes real specs** through `webwrap_pack::build_spec`. Spike apps: A `https://example.com/`, B `https://example.org/`, both stable IANA pages. Add `c.apk`, whose spec has an http `launchUrl`, written as raw JSON because `build_spec` refuses it.
4. **E2E additions** to `e2e/android-emulator.sh`:
   - after launch, logcat shows `spec-ok` and `loaded https://example.com/` for A, and `.org` for B;
   - `c.apk` logs `spec-invalid` and no `loaded` (gate 14);
   - gate 2: `adb root`, then the two packages run under different UIDs with separate `/data/data/<id>/app_webview` folders;
   - pop-ups on live sites, and observable cookie isolation (log in to a site in A, B stays logged out), are phone checks, queued in G3.
5. **Evidence** in `docs/evidence/<date>-android-runtime.md`, plus HANDOVER. No phone checks yet: they are queued once G3 can generate APKs.

### Done when

- The android workflow is green with the new checks.
- The evidence and HANDOVER are written.

## G3 Generator output: branch `feat/android-generator`

**Done 2026-12-01.** Evidence: [`../../evidence/2026-12-01-android-generator.md`](../../evidence/2026-12-01-android-generator.md). It differs from the plan below in five ways:

- **one state file** (key and version codes) instead of two, so a restore is one rename;
- **after a restore, apps the backup never listed wait too**, because the backup may be stale;
- **`generate` takes `Option<Templates>` and `Option<Android>`**, which made APK-only generation possible on Linux;
- **the CLI stores its key unsealed;**
- **the phone checks joined the Windows run queue** as Z1-Z6, instead of `docs/phone-runs/`: the generator runs on the PC anyway.

Gates 1 (APK half), 3, 9 and 10.

### Decisions made here

- **Building the template for the Windows workflow.** The `template` job moves into a reusable workflow, `.github/workflows/android-template.yml` (`on: workflow_call`). `android.yml` and `windows.yml` both call it, because artifacts do not cross workflow runs. The template is built twice per push, about 7 minutes on Linux, in parallel.
- **Embedding.** `webwrap-generate` and `webwrap-generator` embed it from `WEBWRAP_TEMPLATE_APK`, as `build.rs` does for the exe templates. It is stored raw, about 21 MB; the size of each generator goes into the evidence. Compression waits until someone minds the size.
- **`webwrap-pack` writes the APK** as a third output of the same transaction, `<slug>.apk`:
  - `Templates` gains `apk: Option<&[u8]>`;
  - `generate` gains `android: Option<Android<'_>>`, with `key: &webwrap_apk::Key` and `versions: &mut Versions`;
  - `existing()` learns APKs: an APK whose `assets/webwrap-spec.json` parses as an `AppSpec` is a generated app (same or other). Anything else is refused, as with exe files;
  - `verify()` re-reads the staged APK: the zip parses, the spec bytes match, the v2 digest recomputes, and the manifest's package, version code and label are right. It uses `webwrap_apk::sign::verify` and `webwrap_apk::inspect`, moved out of the tests;
  - publishing renames the APK after the two exe files, extending `PartialPublish`.
- **Icons per spec.** The rewrite renders each launcher PNG by its resource name: `ic_launcher` square, `ic_launcher_round` masked to a circle, and `ic_launcher_foreground` with the icon scaled into the central 66/108. `arsc::launcher_icons` returns `(file, name)` for this.
- **Signing key:** `%LOCALAPPDATA%\WebWrap\generator\android\signing-key`, in `Key::save`'s format, created on the first APK. It is encrypted with DPAPI, user scope (`CryptProtectData`), in the generator crate. `webwrap-pack` stays plain Rust and takes a `&Key`.
- **Version codes:** `...\android\versions.json`, `{ "<app_id>": { "last": u32, "floorVerified": bool } }`, in `webwrap-pack` (`versions.rs`, plain Rust, tested on Linux).
  - `reserve(app_id)` writes `last + 1` durably (temp file, `sync_all`, rename) **before** signing. Codes start at 1 and stop at 2,100,000,000.
  - An interrupted build leaves a gap and never a reuse.
  - `versionName` is the code itself, so Android's App info page shows the number the user may be asked for.
- **Backup and restore.** One file, `webwrap-android-backup.json`, holds the key (base64) and the versions map. It is written through the save dialog, and the page warns that the file is a secret.
  - Restore validates the whole file first, then replaces both files: temp files first, then renames.
  - It marks every identity `floorVerified: false`.
- **An unverified floor blocks only the APK.** The exe files still generate. To unblock:
  - if `<slug>.apk` in the output folder is this app and signed by this key, its version code becomes the floor, automatically;
  - otherwise the Android card asks for the installed version, read from Android's App info.
  - The next code is reserved above the floor.
- **UI:** an Android result card beside the two exe cards, the floor prompt, and Back up and Restore buttons for the signing key.

### Steps

1. `versions.rs` with tests:
   - durable reservation;
   - no reuse across a simulated crash (reserve, drop, reserve again);
   - restore marks the floors unverified;
   - floor from an APK;
   - a refusal above 2,100,000,000.
2. Icon rendering in `webwrap-apk`, with tests: the round icon's corners are transparent, and the foreground's content stays inside the safe zone.
3. The pack integration: `generate` with an APK, `existing` for APKs, and `verify`.
   - Tests on Linux: a generated and verified APK; refusing a foreign `.apk`; replacing another generated app; regenerating gives a higher version code.
   - The template comes from `WEBWRAP_TEMPLATE_APK`, skipped when unset. CI sets it.
4. The reusable template workflow, and embedding in both generators.
5. Generator commands and page: the key's lifecycle and DPAPI, backup and restore commands through the dialogs, the Android card and the floor prompt.
   - `e2e/generator-page.mjs` covers the new card with stubbed commands.
   - `e2e/generator.mjs` checks that `<slug>.apk` exists and passes `apksigner verify`. The Windows runners' preinstalled Android SDK has `apksigner`.
6. **The emulator gets the generator's own APK.** The android workflow builds `webwrap-generate` on Linux with only the APK template. It generates site A twice and site B, then reruns G1's install, update and refusal checks on those files.
7. **The phone queue.** Create `docs/phone-runs/README.md` (the prompt, like `docs/windows-runs/README.md`) and `NEXT.md`, with the spec's checks:
   - install from a file manager after allowing unknown sources;
   - two sites side by side;
   - regenerating updates without uninstalling;
   - observable state isolation.
8. Evidence, HANDOVER, and the gate notes.

### Done when

- Both workflows are green.
- The generator writes `<slug>.apk` beside the two exe files.
- The phone checks are queued.

## G4 Files: branch `feat/android-files`

**Built and CI-checked 2026-12-01.** Evidence: [`../../evidence/2026-12-01-android-files.md`](../../evidence/2026-12-01-android-files.md). Z7 ran on the user's tablet: Open with grants write, and Share grants read only. G closes when Z8 passes. It differs from the plan below in four ways:

- **Step 1 measured a go on the emulator:** the Files app grants write, and `"wt"` works. It also found that Android types `.psd` as `image/x-photoshop`, so association filters list Android's type too. No `pathPattern` filter was needed.
- **No URI scheme for opening.** Bytes cross as acknowledged `ArrayBuffer` chunks both ways, because a site's service worker would hide a fetch from `shouldInterceptRequest`.
- **Tokens live in `Files.kt`, not `webwrap-bridge`,** under D1's rules.
- **Generic sites get tier 3 only:** Android's WebView has no File System Access API.

**Downloads, added before v1 (2026-12-01):** the page's `blob:` and `data:` downloads now go to Android's picker. Photopea's File › Export as is included, and a web download goes to the browser after the user is asked. See section 5 of the evidence.

The Android half of gate 4. vscode.dev on Android stays best effort (base design non-goal).

### Decisions made here

- **Measure before building.** This is the base design's Photopea content-URI spike, done as G4's first step, because two Android facts decide the design:
  1. whether file managers grant **write** with `VIEW` or `SEND` (`FLAG_GRANT_WRITE_URI_PERMISSION`), or only read. Tested with the emulator's Files app (DocumentsUI) in CI, and on the user's phone with its own file manager, through the phone queue;
  2. how a large PSD best reaches the page: a custom URI scheme read by `fetch` (wry serves it from `shouldInterceptRequest`, which streams), or IPC. Android's `shouldInterceptRequest` cannot see request bodies, so **save** must use IPC. The test is the 151 MB PSD from D3: open and save times, and peak memory.
- **Receiving files.** `MainActivity` (`launchMode` singleTask, already) keeps each incoming `VIEW` or `SEND` URI, from `onCreate` and `onNewIntent`, in a queue. Rust drains the queue through JNI at startup, and again whenever `onNewIntent` calls a native method that the runtime registers with `RegisterNatives`.
  - This is the Android twin of D1's second-instance forwarding: one running app gets every later file.
  - Tokens and their state machine come from `webwrap-bridge`, which is cross-platform already.
- **Photopea shell.** The same shell page and `photopea.js` as Windows. Only the transport changes: the URI scheme for opening, and IPC for saving. Saving writes through `ContentResolver.openOutputStream(uri, "wt")`. If the grant is read-only, the save reports that it cannot write back, never a silent success (base design, "Failure handling"), and offers Save as through `ACTION_CREATE_DOCUMENT`.
- **The association filters** stay one per association (G1). If step 1 finds that file managers send `application/octet-stream` for `.psd`, a second filter with `pathPattern` for the extension is added in `edit_manifest`.

### Steps

1. **The measurement spike** (emulator and phone): grants per file manager, transport times for 151 MB, and save through the content resolver. Write the results into the evidence doc.
   - If write grants turn out to be unavailable from common file managers, stop and take the save-back design back to the user, as the spec requires for a no-go.
2. Intent queue and JNI drain.
3. Transport: the URI scheme for open, and IPC for save.
4. The Photopea adapter on Android.
5. The generic tiers (D4) where they carry over: `launchQueue` with a `File`, and the upload box.
6. E2E in the emulator: open a PSD through `am start -a VIEW -d content://...` with `--grant-read-uri-permission`, then save back where write was granted.
7. Phone checks: Open with for `.psd` into Photopea, then Ctrl+S or Photopea's own save, back to the original.
8. Evidence and HANDOVER. G closes when the phone checks pass.
