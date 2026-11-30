# Fixtures

- `manifest.axml`: a compiled `AndroidManifest.xml`, from the `libaxml` 0.0.2 crate's
  `tests/assets/AndroidManifest.xml` (MIT licence).
- `template-manifest.axml`: the compiled `AndroidManifest.xml` of the CI-built template APK
  (android workflow run 46444761958, commit 1dc33f5).
- `v2-only-rsa-sha256.apk`: an APK signed with APK Signature Scheme v2 only, from the
  `apksig-rs` 1.0.2 crate's `tests/data` (Apache-2.0, originally from AOSP `apksig`;
  SHA-256 `daf12ff8fcde3ae9ee80ceeb8282f5fa0cd71e8ae0b5099744d1b994ab8f268d`).
  The tests recompute its v2 content digest and compare it with the signed one.
