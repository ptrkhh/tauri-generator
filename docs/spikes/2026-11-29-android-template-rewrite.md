# Android template-rewrite spike (G1)

Date: 2026-11-30
Verdict: **go** (see "Verdict" at the end). G2 onward proceeds with the template rewrite; the base design's packaging kit is not needed.

Spec: [`../superpowers/specs/2026-11-29-android-apk-design.md`](../superpowers/specs/2026-11-29-android-apk-design.md). Plan: [`../superpowers/plans/2026-11-29-android-apk.md`](../superpowers/plans/2026-11-29-android-apk.md). Branch `feat/android-spike`.

The question was whether the generator can make a per-site Android app without a JDK, SDK or Gradle: take one CI-built template APK, edit its compiled manifest, swap its icon and spec asset, and sign it in Rust. Every check below ran in GitHub Actions (`.github/workflows/android.yml`, jobs `template` and `spike`), which is the authority for platform behaviour.

## What was built

- **The template** (`android/template`): a minimal Tauri 2.11.5 app, identifier `dev.webwrap.runtime`, built by `tauri android build --apk --target aarch64 x86_64` with the pinned CLI (`@tauri-apps/cli` 2.11.4 in `package-lock.json`). CI runs `android init` and sets `applicationId = "app.webwrap.template"` in the generated Gradle file.
- **`crates/webwrap-apk`**, plain Rust that is tested on Linux:
  - `axml`: decodes the compiled manifest into events, then encodes it with a fresh string pool. Names that have resource IDs lead the pool, in resource-map order.
  - `arsc`: patches the resource table's package name in place and finds the launcher PNGs by resource name.
  - `zip`: reads the central directory. It writes fresh headers and pads stored entries with the `0xd935` extra field: `.so` files to 16 KB, the rest to 4 bytes.
  - `rewrite(template, Edit)`: makes the manifest edit, swaps the spec asset and the icon PNGs, and copies every other entry raw.
  - `sign`: APK Signature Scheme v2 with ECDSA P-256 via `ring` 0.17.14, and a hand-made self-signed X.509 certificate. `Key::generate`, `save` and `load` handle the key.
- **`webwrap-apk-spike`** writes these, for sites A (`https://www.photopea.com/`, `.psd`) and B (`https://vscode.dev/`, `.md`), with application IDs `app.webwrap.a<app-id>` from the existing identity hash:
  - `a.apk` (A, version 1);
  - `a2.apk` (A, version 2);
  - `b.apk` (B, version 1);
  - `a-otherkey.apk` (A, version 3, signed with a second key).
- **`e2e/android-emulator.sh`** runs the emulator checks through `reactivecircus/android-emulator-runner` (API 35, x86_64, `google_apis`, KVM).

## What the template contains

Evidence runs:

- `template` job: run 46444761958 (commit `1dc33f5`);
- `spike` job: run 46456154125 (commit `01fd9f4`), whose static and emulator checks all passed.

From the `template` job (run 46444761958, commit `1dc33f5`; Gradle 8.14.3, NDK 30.0.16248370, build-tools 37.0.0):

| Question | Answer |
| --- | --- |
| Size | 21,147,859 bytes. The two `.so` files are stored (9.47 MB arm64, 9.06 MB x86_64); `classes.dex` is 0.96 MB compressed. Rewritten APKs are about 20.98 MB |
| Placeholder hits | `AndroidManifest.xml` (4 strings, UTF-16) and `resources.arsc` (1). **None in `classes.dex`** or any other entry |
| Manifest uses of the ID | `package`, the `DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION` permission and its `uses-permission`, and the `.fileprovider` and `.androidx-startup` authorities, as the spec predicted |
| `resources.arsc` package name | **`app.webwrap.template`**, the only hit in the table. The rewrite overwrites that fixed 128-unit field in place |
| Resource paths | Shortened by the release build (`res/9w.png`). The launcher icons are found through `resources.arsc`: 15 PNGs (`ic_launcher`, `_round` and `_foreground` at 5 densities). There is no adaptive XML or monochrome layer |
| Labels | `application` uses `@string/app_name` and `MainActivity` uses `@string/main_activity_title`. Both become literal strings |
| ELF alignment | Every `LOAD` segment of both `.so` files is `0x4000`, with `-C link-arg=-Wl,-z,max-page-size=16384` |
| Type chunks | Dense (`flags` 0). `arsc` refuses sparse or compact layouts, so drift fails loudly |

## Checks

| Check | Result | Where |
| --- | --- | --- |
| `cargo test -p webwrap-apk` (10 tests, the real template included), clippy `-D warnings` | pass | `spike` job; locally too |
| v2 content digest matches AOSP's `v2-only-rsa-sha256.apk` (from `apksig-rs` 1.0.2's test data) | pass | unit test |
| `apksigner verify --verbose --print-certs --min-sdk-version 24` on all 4 | pass: "Verified using v2 scheme: true" | `spike` job |
| Same signer certificate for `a`, `a2`, `b` (saved and reloaded key); a different one for `a-otherkey` | pass | `spike` job |
| `zipalign -c -P 16 -v 4` on all 4 | pass | `spike` job |
| `aapt2 dump badging`: package, label (`Photopea`, `VS Code`), version code 1/2/3, `native-code: 'arm64-v8a' 'x86_64'` | pass | `spike` job |
| `aapt2 dump xmltree`: the VIEW/SEND filter with `mimeType` on `MainActivity`, before the launcher filter | pass | `spike` job |
| `aapt2 dump resources`: `Package name=app.webwrap.a873756fbe97a1384` | pass | `spike` job |
| No entry of any output contains `app.webwrap.template` (UTF-8 or UTF-16) | pass | `spike` job and unit test |
| `readelf -lW`: every `LOAD` aligned to `0x4000` | pass | `spike` job |
| Emulator: `a.apk` and `b.apk` install side by side, both listed (gate 2) | pass | `spike` job |
| Emulator: `am start` on each, process alive after 5 s | pass | `spike` job |
| Emulator: `a2.apk` with `-r` updates in place, same `firstInstallTime`, `versionCode=2` (gate 3) | pass: `firstInstallTime=2026-11-30 16:06:02` kept, `versionCode=2` | `spike` job |
| Emulator: `a.apk` over version 2 refused with `INSTALL_FAILED_VERSION_DOWNGRADE` | pass: "Update version code 1 is older than current 2" | `spike` job |
| Emulator: `a-otherkey.apk` refused with `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | pass: "signatures do not match newer version" | `spike` job |

## Decisions and deviations

- **The key file holds the certificate too.** `Key::save` writes the PKCS#8 key followed by the certificate, both DER. A certificate remade on each load would not work: its ECDSA signature is randomised, and Android compares signer certificates byte for byte, so every update would fail as incompatible. `Key::load` checks that the certificate carries the key's public key.
- **The Tauri CLI runs through npm, not `npx`.** `android init` records how the CLI was started, and Gradle's `rustBuild` task calls it back as `npm run -- tauri ...`. Under `npx` there was no `package.json`, so the first two template runs failed with `ENOENT`. `android/template/package.json` and `package-lock.json` now pin the CLI.
- **`gen/android` is generated in CI, not committed.** The plan said to commit it; `android init --ci` plus a one-line `sed` of `applicationId` is enough while the template has no Kotlin of its own. G2 commits it once the runtime adds Kotlin.
- **16 KB pages come from `RUSTFLAGS`** in the workflow, not from `.cargo/config.toml`.
- **The icons are only resized**, Lanczos3, to each template PNG's size. G3 adds the round mask and the 66/108 safe zone for `ic_launcher_foreground`.
- **The association filter** is one `intent-filter` per association: `VIEW` and `SEND`, `DEFAULT`, and `data mimeType`. With no scheme, it matches `content:` and `file:` URIs. Extension matching (`pathPattern`) and `SEND`'s `EXTRA_STREAM` handling are G4's.

## Review

An independent review of the branch found eight issues, and seven were fixed before merging:

- The static step's certificate comparison could not fail: bash `-e` ignores a failure inside an `&&` list or after `!`. The emulator's update and different-key checks proved the same facts independently.
- A truncated key file panicked instead of returning an error.
- A resource table whose package is not the placeholder was copied silently. It is now refused.
- `<application>` now always gets the label, even if the template ever drops its own.
- `arsc` read type-chunk header bytes without a bounds check.
- The emulator script now dumps logcat on every failure, including its explicit exits.
- The emulator action is pinned to its commit SHA, not a tag.

The eighth, a `find | head` in the template step, cannot fire there: that step runs without `pipefail`.

## Sizes for the generator

Embedding the template adds about 21 MB to `tauri_generator.exe`. The `.so` files are stored, so compressing the embedded template would save some of that; G3 can measure it. The spike binary rewrote and signed all four APKs in 0.73 s, with a peak of 87 MB. That was a release build on the Linux development machine (WSL2, 6 cores).

## Verdict

**Go.** Every G1 check passed:

- the template rewrite installs, launches and updates like a Gradle-built app;
- apps for different sites install side by side;
- Android itself refuses a downgrade and a foreign key.

The one patch outside the manifest, the resource table's package name, was predicted by the spec. It is a same-size overwrite. Nothing in the dex uses the application ID, so no dex rewriting is needed.

What G2 starts from:

- the runtime replaces the template app in `android/template`, which keeps the `dev.webwrap.runtime` namespace and the `app.webwrap.template` placeholder;
- `gen/android` gets committed once the runtime has Kotlin;
- the spike job's checks stay as the standing e2e, and G2 adds page loading and isolation to them.

## Known limits

- The template is trusted input. The parsers return errors on malformed data instead of panicking, but they are not hardened against hostile APKs.
- Zip64, data descriptors on output, and v1/v3 signatures are not supported or needed. A template that is already signed is refused.
- Phone checks wait for G3 (spec, "Testing").
