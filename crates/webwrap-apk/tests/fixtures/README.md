# Fixtures

- `manifest.axml`: a compiled `AndroidManifest.xml`, from the `libaxml` 0.0.2 crate's
  `tests/assets/AndroidManifest.xml` (MIT licence).
- `v2-only-rsa-sha256.apk` (not committed yet; fetch it from the crate's `tests/data` before the signer tests): an APK signed with APK Signature Scheme v2 only, from the
  `apksig-rs` 1.0.2 crate's `tests/data` (Apache-2.0, originally from AOSP `apksig`).
  The tests recompute its v2 content digest and compare it with the signed one.
