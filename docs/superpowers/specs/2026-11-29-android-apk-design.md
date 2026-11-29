# Android APK Design (sub-project G, phase 2)

Date: 2026-11-29. Status: approved 2026-11-29. Plan: not yet written.

## Summary

G makes the generator also write `<slug>.apk`: a self-contained Android app for the same website, with its own identity, icon and file associations. Regenerating the same site updates the installed app, and different sites install side by side.

The base design built each APK with Gradle, from a packaging kit (a JDK, the Android SDK and Gradle, about 1 GB) downloaded to the user's PC. G replaces that with the approach that worked on Windows:

- **CI** builds one template APK.
- **The generator** rewrites a copy in Rust and signs it with its persistent key. It edits the compiled binary manifest and swaps the icon and the spec asset.

No JDK, SDK or Gradle reaches the user's PC, and an APK takes seconds. G1 is a go/no-go spike for exactly this. If it fails, the base design's kit is the fallback, and this spec goes back to the user.

## Decisions

| Question | Decision | Source |
| --- | --- | --- |
| How APKs are made | Rewrite a CI-built template and sign it in Rust. The packaging kit is the fallback only if the G1 spike fails | User, 2026-11-29 (replaces the base design's kit) |
| ABIs | `arm64-v8a` (phones) and `x86_64` (CI's emulator) | User, 2026-11-29 |
| Hands-on checks | On the user's phone, through a queue like `docs/windows-runs/NEXT.md` | User, 2026-11-29 |
| Application ID | `app.webwrap.a<app-id>` from the existing identity hash. The runtime's Kotlin namespace stays fixed; only the manifest's `package` changes | Base design ("URL identity") |
| Minimum Android | API 24 (Android 7.0), Tauri 2's own minimum | Tauri default |
| Signing | One persistent key per generator, created on first APK, in the generator's data folder, with a v2 signature. v1 is not needed at API 24+, and v3 only adds key rotation, which the base design rules out | Base design ("Signing-key lifecycle") |
| Version code | Reserved durably per app identity before signing, never reused. Backup and restore of the key and the version-code state are transactional, and a restore marks version floors as unverified | Base design, unchanged |
| Output | `<slug>.apk` beside the two `.exe` files in the chosen folder. Pack's rules apply: it replaces this app or another generated one, and refuses anything else | C; base design |

## How the rewrite works

The template is a real Tauri Android release build of the runtime (`tauri android build --apk`), made in CI. Its Kotlin namespace stays the runtime's identifier, `dev.webwrap.runtime`; the committed `gen/android` build file overrides only `applicationId`, to the placeholder `app.webwrap.template`. Because the two differ, any occurrence of the placeholder in the APK is a real use of the application ID. (A debug build would not do: Tauri's debug type turns on cleartext traffic and `debuggable`.) The generator:

1. **Edits the template's compiled `AndroidManifest.xml`**: it decodes Android's binary XML into a tree, edits it, and encodes it again. It does not write one from a text template. The compiled manifest already holds the merged AndroidX components, the resource IDs (`@mipmap/ic_launcher`, the theme, `@xml/file_paths`) and the typed values (`configChanges` flags, `launchMode`). A text template would have to copy those by hand and reimplement aapt2's compilation of them. The edit sets:
   - `package` to the app's application ID;
   - the label, as a literal string, on `<application>` and on every element that has `android:label`. Tauri's `MainActivity` has its own `@string/main_activity_title`, and the launcher shows that label;
   - the version code and name;
   - one `VIEW`/`SEND` intent filter per file association, added to `MainActivity`.

   Component names stay as compiled: the manifest merger already wrote full class names, so they still resolve after `package` changes. **Every string that embeds the application ID is rewritten**, not just `package`. That covers provider authorities such as Tauri's `<id>.fileprovider` and AndroidX startup's `<id>.androidx-startup`, and permissions such as `<id>.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`. Two apps declaring the same authority cannot both be installed, which is exactly gate 2.
2. **Replaces the launcher icon PNGs** in place, at the template's own paths and sizes, so `resources.arsc` keeps pointing at them. Each is made from the same 256x256 PNG the Windows outputs get, the way `tauri icon` makes that file: `ic_launcher` square, `ic_launcher_round` masked to a circle, and the adaptive `ic_launcher_foreground` centred in the 66/108 safe zone, so the API 26+ mask does not crop it. The adaptive background stays the template's colour. The template is built without a monochrome layer, so Android 13's themed icons cannot show the template's own icon.
3. **Replaces `assets/webwrap-spec.json`** with the app's validated spec. On Windows the spec is a PE resource; on Android the runtime reads this asset.
4. **Copies every other entry raw**, keeping its compression. Offsets move, so stored entries are padded again: `.so` files to 16 KB pages for Android 15's 16 KB devices, and other stored entries, `resources.arsc` among them, to 4 bytes. The one change outside these steps: if G1 finds the placeholder as `resources.arsc`'s package name, the generator overwrites that fixed-size field in place, so the entry keeps its size.
5. **Signs** with v2. G1 chooses the signer. One option is `apksig-rs`, a port of AOSP `apksig`, pinned and source-reviewed, because it handles the generator's private key and was first published on 2026-11-03. The other is a small v2 signer written here on `sha2` and `ring`, which are already in `Cargo.lock`. Either way `apksigner verify` is the check. Then pack's existing stage, verify and publish publishes `<slug>.apk`.

## Phases

| Phase | Content | Gates |
| --- | --- | --- |
| **G1** Spike (go/no-go) | Explained below | Evidence for 2, 3, 9 |
| **G2** Android runtime | The runtime on Android. It reads the spec asset, applies the existing navigation policy (`webwrap-spec`), sends pop-ups to the browser, and has no file bridge yet. Isolation comes from the application ID | 2, 14 |
| **G3** Generator output | Pack writes `<slug>.apk` through the G1 code. The generator gets an Android result card, the signing key, the version-code store, and backup and restore | 1 (APK half), 3, 9, 10 |
| **G4** Files | Open from Android's share and open intents, content URIs, and Photopea save back through the content resolver. That is the base design's Photopea content-URI spike, done as a phase. vscode.dev on Android stays best effort (base design non-goal) | Android half of 4 |

### The G1 spike

It needs no runtime work: it uses a minimal Tauri Android app with the same plugins as the runtime.

1. **CI** (`ubuntu-latest`, with the preinstalled SDK and NDK) builds the template APK for both ABIs.
2. **A spike binary on Linux** rewrites it twice, for two made-up sites, and signs both.
3. **Checks:**
   - `apksigner verify --verbose` (v2), `zipalign -c -P 16 4`, and `aapt2 dump badging`, which shows the package, label, version code and intent filters;
   - `readelf -lW` on each `.so`: every `LOAD` segment is aligned to 16 KB (`0x4000`). Zip alignment alone does not make a 4 KB-linked library load on a 16 KB device, and Rust's Android targets do not set this themselves;
   - a scan of every entry (`classes*.dex`, `resources.arsc`, the `.so` files) for `app.webwrap.template`, with `aapt2 dump resources` for the resource package name. Each hit outside the manifest is either covered by the rewrite, or it stops the spike;
   - in an x86_64 emulator (KVM), installing both side by side (gate 2);
   - launching each;
   - installing a rewrite of the first with a higher version code, which updates it in place;
   - a lower version code, or a different key, being refused.
4. **A written verdict** in `docs/spikes/`, which decides whether G2 onward proceeds.

## Testing

- **Linux unit tests:** the manifest editor's output round-trips through `aapt2 dump xmltree`; no entry of the output still contains the placeholder ID; entries keep their alignment.
- **CI Android job:** the emulator checks from G1, kept as a standing e2e, plus G2's page loading and isolation.
- **Phone checks**, queued once G3 exists:
  - install the generated APK from a file manager, after allowing unknown sources;
  - two sites side by side;
  - regenerate, which updates without uninstalling;
  - after G4, Open with for `.psd` into Photopea and Ctrl+S, or Photopea's own save, back to the original.

## Release gates

G closes, when its phases and phone checks pass:

- 1 (APK half): single-file APK output;
- 2: two apps installed side by side with isolated state;
- 3 (Android half): regenerating updates only that app;
- 9: `apksigner verify` and the manifest's ID, label, version code and filters;
- 10: version codes across interrupted builds, and restore.

The Android half of gate 4 comes with G4. Gates 12 and 13 (custom DNS) stay with the DNS sub-project.

## Accepted risks and open items

- **Binary XML edited by us.** A mistake shows up as an install failure, not a crash. `aapt2 dump` and real installs in the emulator are the check. If the editor proves unreliable, the fallback is the base design's kit. A signer problem only changes the G1 signer choice.
- **Template drift.** A Tauri or AndroidX update can add components, authorities, or code that uses the application ID. The edit keeps whatever the new template declares, and the CI job fails if any entry of a generated APK still contains `app.webwrap.template`.
- **Play Protect** may warn about an unknown developer when the APK is installed. That is expected for sideloading, and no Play publishing is planned (base design non-goal).
- **Generator size.** Embedding the template adds its size, probably about 15-25 MB for two ABIs. G1 measures it.
