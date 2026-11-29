# Android APK plan (sub-project G)

Spec: [`../specs/2026-11-29-android-apk-design.md`](../specs/2026-11-29-android-apk-design.md). One phase per branch, merged after CI. G2-G4 are planned once the G1 verdict is in.

## G1 spike: branch `feat/android-spike`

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
