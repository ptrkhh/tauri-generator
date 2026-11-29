# Android APK Design (sub-project G, phase 2)

Date: 2026-11-29. Status: draft, awaiting user approval. Plan: not yet written.

## Summary

G makes the generator also write `<slug>.apk`: a self-contained Android app for the same website, with its own identity, icon and file associations. Regenerating the same site updates the installed app, and different sites install side by side.

The base design built each APK with Gradle, from a packaging kit (a JDK, the Android SDK and Gradle, about 1 GB) downloaded to the user's PC. G replaces that with the approach that worked on Windows:

- **CI** builds one template APK.
- **The generator** rewrites a copy in Rust and signs it with its persistent key. It writes a new binary manifest and swaps the icon and the spec asset.

No JDK, SDK or Gradle reaches the user's PC, and an APK takes seconds. G1 is a go/no-go spike for exactly this. If it fails, the base design's kit is the fallback, and this spec goes back to the user.

## Decisions

| Question | Decision | Source |
| --- | --- | --- |
| How APKs are made | Rewrite a CI-built template and sign it in Rust. The packaging kit is the fallback only if the G1 spike fails | User, 2026-11-29 (replaces the base design's kit) |
| ABIs | `arm64-v8a` (phones) and `x86_64` (CI's emulator) | User, 2026-11-29 |
| Hands-on checks | On the user's phone, through a queue like `docs/windows-runs/NEXT.md` | User, 2026-11-29 |
| Application ID | `app.webwrap.a<app-id>` from the existing identity hash. The runtime's Kotlin namespace stays fixed; only the manifest's `package` changes | Base design ("URL identity") |
| Minimum Android | API 24 (Android 7.0), Tauri 2's own minimum | Tauri default |
| Signing | One persistent key per generator, created on first APK, in the generator's data folder, with v2 and v3 signatures (v1 is not needed at API 24+) | Base design ("Signing-key lifecycle") |
| Version code | Reserved durably per app identity before signing, never reused. Backup and restore of the key and the version-code state are transactional, and a restore marks version floors as unverified | Base design, unchanged |
| Output | `<slug>.apk` beside the two `.exe` files in the chosen folder. Pack's rules apply: it replaces this app or another generated one, and refuses anything else | C; base design |

## How the rewrite works

The template is a real Tauri Android build of the runtime, made in CI with the placeholder application ID `app.webwrap.template`. The generator:

1. **Writes a new `AndroidManifest.xml`** in Android's binary XML from a text template it owns, rather than editing the compiled one. It sets:
   - `package` to the app's application ID;
   - the label, as a literal string, so `resources.arsc` is untouched;
   - the version code and name;
   - one `VIEW`/`SEND` intent filter per file association.

   Every component uses its full class name, because a relative `.MainActivity` would resolve against the new package. **Every string that embeds the application ID is rewritten**, not just `package`. That covers provider authorities such as AndroidX startup's `<id>.androidx-startup`, and permissions such as `<id>.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`. Two apps declaring the same authority cannot both be installed, which is exactly gate 2.
2. **Replaces the launcher icon PNGs** in place, at the template's own paths and sizes. They are scaled from the same 256x256 PNG the Windows outputs get, and `resources.arsc` is unchanged.
3. **Replaces `assets/webwrap-spec.json`** with the app's validated spec. On Windows the spec is a PE resource; on Android the runtime reads this asset.
4. **Copies every other entry raw**, keeping its compression and alignment. Native libraries and `resources.arsc` stay stored and aligned: `.so` files to 16 KB pages for Android 15's 16 KB devices, other stored entries to 4 bytes.
5. **Signs** with v2 and v3 using `apksig-rs`, a port of AOSP `apksig`, unless G1 finds it unfit. Then pack's existing stage, verify and publish publishes `<slug>.apk`.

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
   - `apksigner verify --verbose` (v2 and v3), `zipalign -c -P 16 4`, and `aapt2 dump badging`, which shows the package, label, version code and intent filters;
   - in an x86_64 emulator (KVM), installing both side by side (gate 2);
   - launching each;
   - installing a rewrite of the first with a higher version code, which updates it in place;
   - a lower version code, or a different key, being refused.
4. **A written verdict** in `docs/spikes/`, which decides whether G2 onward proceeds.

## Testing

- **Linux unit tests:** the manifest writer round-trips through `aapt2 dump xmltree`; every template string with the old ID is rewritten; entries keep their alignment.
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

- **Binary XML written by us.** A mistake shows up as an install failure, not a crash. `aapt2 dump` and real installs in the emulator are the check. If `apksig-rs` or our writer proves unreliable, the fallback is the base design's kit.
- **Template drift.** A Tauri or AndroidX update can add components or authorities. The CI job fails if any string in the template contains `app.webwrap.template` and the rewrite misses it.
- **Play Protect** may warn about an unknown developer when the APK is installed. That is expected for sideloading, and no Play publishing is planned (base design non-goal).
- **Generator size.** Embedding the template adds its size, probably about 15-25 MB for two ABIs. G1 measures it.
