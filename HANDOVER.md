# WebWrap handover

Updated 2026-12-01. **v1 is released as `v1.0.0`**, on CI and emulator evidence (user decision, 2026-12-01). Sub-projects A-G are built and pass CI: Windows apps, the generator, and Android APKs with files and downloads. Custom DNS (gates 12 and 13) is deferred to a later version, and there is no code signing. The hands-on PC and phone checks in `docs/windows-runs/NEXT.md` were never run in full. They are optional follow-up, and what they find is fixed in v1.x. A fresh Codex/Claude session should start here:

- Work on `main` in the repository root. The `spike/photopea-windows-writeback` branch and its `.worktrees/photopea-windows-writeback` linked worktree were merged and removed; do not look for them.
- Current code HEAD: check `git log -1 --format=%H` rather than trusting a hash recorded here, which goes stale as soon as the next commit lands.
- Delegated workers had accidentally created duplicate PE commits on `main` on a parallel lineage. Those commits are preserved in history. The merge resolved its three add/add conflicts (`src/main.rs`, `src/pe.rs`, `tests/pe_specialization.rs`) to the reviewed branch lineage, so the merged tree is byte-identical to the branch tree. `main` was not reset or rewritten, and must not be.

## Product decisions already made

The eventual personal, non-commercial tool is a local `tauri_generator.exe`, not a hosted website or GitHub Actions service. It should accept a website such as `twitter.com` and produce self-contained `twitter-x64.exe`, `twitter-arm64.exe`, and `twitter.apk` files (no JSON/ICO sidecars). Regenerating the same URL updates that app. Since 2026-11-20, a different URL given the same file name overwrites the old app. Files the generator did not make are never overwritten. The generator asks for the output folder every time. Icon discovery is automatic with an optional gallery override.

Windows v1 must support file associations broadly, at minimum Photopea for `.psd` and vscode.dev (or a compatible alternative) for `.md`. Double-clicking a file should launch the matching generated app. Ctrl+S must write changes back to the original local file, and Ctrl+O should continue to work. Custom DNS is an optional generation setting: system DNS is the default; otherwise ask for a complete HTTPS DoH URL, never silently bypass it, and fail closed if it cannot be honored.

## Completed work

### Photopea/WebView2 write-back spike

This bounded spike is complete and documented in [`docs/spikes/2026-09-15-photopea-windows-writeback.md`](docs/spikes/2026-09-15-photopea-windows-writeback.md). It proves trusted local open/save routing, active-document source binding, atomic PSD replacement, and destination-preserving failures. Native verification covered 17 Photopea tests and 7 VS Code tests, plus a live executable/CDP save and source-mismatch probe. It does not implement the generator, packaging, associations, Android, DNS, or large-file transport.

Relevant commits: `b601cba`, `3aa5419`, `8a3526d`, `f4e8d5d`, `c15c083`, `554329e`.

### Windows PE specialization spike

Plan: [`docs/superpowers/plans/2026-09-15-windows-pe-specialization-spike.md`](docs/superpowers/plans/2026-09-15-windows-pe-specialization-spike.md). Ledger (ignored, local only): `.superpowers/sdd/2026-09-15-windows-pe-specialization-spike/progress.md`.

The spike is Windows x64 MSVC-only and uses `editpe` to copy a precompiled PE, embed a validated `WEBWRAP_APP_SPEC` `RT_RCDATA` resource, replace the main icon, update version strings, read everything back, and atomically publish one executable with `MoveFileExW`.

| Task | State | Commits |
| --- | --- | --- |
| 1. Scaffold/parser/validators | Complete; reviews passed | `271da38`, `41132ef`, `8e1f059` |
| 2. Spec/icon/version resources | Complete; review passed | `6226303`, `e689bbd` |
| 3. Staging/atomic publish/CLI | Complete; re-reviewed at `b4c537b` and passed (spec compliant, task quality approved, no Critical/Important findings) | `2fd88ee`, `cdf50d5`, `b4c537b` |
| 4. Windows acceptance evidence | Complete; acceptance probe ran on Windows and evidence is committed | `12e27b1`, `3423904` |

Current implementation files:

- `spikes/windows-pe-specialization/src/lib.rs` — public command parser/types and unit tests.
- `spikes/windows-pe-specialization/src/pe.rs` — validation, resource editing/read-back, staging, and Windows publication.
- `spikes/windows-pe-specialization/src/main.rs` — `specialize` and `inspect` JSON CLI.
- `spikes/windows-pe-specialization/tests/pe_specialization.rs` — PE round-trip and transaction tests.
- `spikes/windows-pe-specialization/tests/cli_exit_codes.rs` — CLI exit-code contract tests (usage errors exit 2, runtime failures exit 1).

Verification run on the merged result with the native MSVC environment:

- `cargo test --workspace`: 37 passed, 0 failed (17 Photopea + 7 VS Code + 3 PE unit + 4 CLI exit-code + 6 PE integration; two doctest targets have 0 tests).
- `cargo clippy -p windows-pe-specialization-spike --all-targets -- -D warnings`: passed.
- `cargo fmt --all -- --check` and `git diff --check`: passed.
- CLI specialize/inspect emit JSON with `specBytes`, `iconPresent`, `fileDescription`, and `productVersion`. Malformed spec content exits 2; a missing spec *file* exits 1 — that distinction is a fixed regression and is now pinned by `tests/cli_exit_codes.rs`.

## Where things stand

The follow-on work was brainstormed on 2026-09-16. The Windows track is split into six sub-projects, each with its own spec, plan, and implementation cycle. APK generation, custom DNS, and code signing are deferred to phase 2.

| | Sub-project | Content | Gates | State |
| --- | --- | --- | --- | --- |
| A | Core spec and identity | schema, validation, canonicalization, identity, nav policy | — | **done**, reviewed, 38 tests |
| B | Minimal wrapper runtime | resource self-read, data-dir isolation, nav policy, launch | 11, 14 | **done**, reviewed, 12 tests, Windows-verified |
| C | Generator packaging core | port `pe.rs`, embed template, specialize, atomic publish | 1 (Windows half), 3 | **done**, reviewed, Windows-verified in CI |
| D | File bridge and adapters | D1 runtime plumbing; D2 `vscode.dev`; D3 Photopea; D4 generic sites | 6, 7, 8, save half of 4 and 5 | **done**: D1 (6, 7, 8), D2 (save half of 5), D3 (save half of 4), D4 (generic sites), each reviewed and verified in CI, live sites included |
| E | Association registration | HKCU registration, "Open with", first-launch offer | double-click half of 4 and 5 | **implemented**, verified in CI (registry round trip, stored command); gates close on the PC checks T-V |
| F | Generator UI and discovery | Tauri shell, discovery chain and gallery, association editor | 1 | **implemented**, verified in CI on both architectures; PC checks W-Y queued |
| G | Android APK (phase 2) | G1 spike; G2 runtime; G3 generator output; G4 files | 1 (APK half), 2, 3, 9, 10, Android half of 4 | **G1 done** (go); **G2-G4 done in CI and the emulator** (gates 1-3, 9, 10, 14 and the Android half of 4); Z7 done on the tablet; downloads added for v1; phone checks Z1-Z6, Z8 and Z9 optional |

### Sub-project B, done 2026-11-20

Plan: [`docs/superpowers/plans/2026-09-16-webwrap-spec-and-minimal-runtime.md`](docs/superpowers/plans/2026-09-16-webwrap-spec-and-minimal-runtime.md). Evidence: [`docs/evidence/2026-09-16-webwrap-spec-and-minimal-runtime.md`](docs/evidence/2026-09-16-webwrap-spec-and-minimal-runtime.md). Branch `feat/webwrap-runtime`.

`crates/webwrap-runtime` is the precompiled template. It does four things:

- reads its `WEBWRAP_APP_SPEC` resource from the loaded image and revalidates it;
- isolates WebView2 storage under `%LOCALAPPDATA%\WebWrap\<appId>` via `WebviewWindowBuilder::data_directory`;
- enforces the navigation policy and sends http/https pop-ups to the system browser;
- shows the generator-embedded `MAINICON` on its window.

Every startup failure in run mode reaches a message box. The evidence doc lists four deviations from the plan, each verified against library source. It also lists four review findings handed to D: pop-ups without a user gesture, the wry navigation hook failing open on unparseable URLs, iframes and `LaunchingExternalUriScheme` not being covered, and a silent exit on a dropped file.

### Sub-project C, done 2026-11-20

Spec: [`docs/superpowers/specs/2026-11-20-generator-packaging-core-design.md`](docs/superpowers/specs/2026-11-20-generator-packaging-core-design.md). Plan: [`docs/superpowers/plans/2026-11-20-generator-packaging-core.md`](docs/superpowers/plans/2026-11-20-generator-packaging-core.md). Evidence: [`docs/evidence/2026-11-20-generator-packaging-core.md`](docs/evidence/2026-11-20-generator-packaging-core.md). Branch `feat/generator-packaging-core`.

- **`crates/webwrap-pack`** builds and validates the `AppSpec` and derives the slug from the host. It specializes both runtime templates in memory, stages and verifies them, then publishes `<slug>-x64.exe` and `<slug>-arm64.exe`.
  - It replaces generated apps, including a different website with the same name, per the user. It refuses anything else, plus running or read-only apps.
  - It is plain Rust, so its tests run on Linux.
- **`crates/webwrap-generate`** is the CLI generator, with both templates embedded when it is built with `WEBWRAP_TEMPLATE_X64` and `WEBWRAP_TEMPLATE_ARM64`. F wraps the same library in its UI.
- **`spikes/windows-pe-specialization` is gone.** B's tests specialize through `webwrap_pack::specialize_raw`.
- **Known limits** (evidence section 5):
  - a crafted executable at an output path can exhaust memory in `editpe`'s resource parser;
  - a killed generation leaves `.webwrap-*.tmp` files;
  - a file created in the instant before publishing can still be replaced.

### Sub-project D1, done 2026-11-20

Spec: [`docs/superpowers/specs/2026-11-20-file-bridge-and-adapters-design.md`](docs/superpowers/specs/2026-11-20-file-bridge-and-adapters-design.md) (D is four phases; this is D1). Plan: [`docs/superpowers/plans/2026-11-20-file-bridge-runtime-plumbing.md`](docs/superpowers/plans/2026-11-20-file-bridge-runtime-plumbing.md). Evidence: [`docs/evidence/2026-11-20-file-bridge-plumbing.md`](docs/evidence/2026-11-20-file-bridge-plumbing.md). Branch `feat/file-bridge-plumbing`.

- **`crates/webwrap-bridge`** (cross-platform, tested on Linux) holds:
  - the second-instance message codec;
  - path rules;
  - the token state machine: delivery only to a ready, trusted document; revocation on an untrusted document; one save per token, with a nonce.
- **The runtime:**
  - **Files and single instance.** Every non-`--inspect-self` argument is a file. A per-user, per-app named pipe makes the app single-instance, and a later launch forwards its files and brings the window forward.
  - **Moving bytes.** Files reach the page through WebView2 shared buffers, and saves come back the same way and are written with `ReplaceFileW`.
  - **Safety handlers.** They close B's four findings.
- **The page protocol** in the plan is the contract D2-D4 build on. Page-to-host messages are JSON text **posted as a string**: wry's own handler fails on objects.
- **CI end-to-end.** `e2e/bridge.mjs` drives two generated apps through the DevTools protocol and reads their `webwrap: <event>` stderr lines. The apps get their DevTools port from the test-only `WEBWRAP_TEST_BROWSER_ARGUMENTS`, because WebView2 ignores its own `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` once wry passes arguments.
- **Known limits:** evidence section 6.

### Sub-project D2, done 2026-11-20

Plan: [`docs/superpowers/plans/2026-11-20-vscode-dev-adapter.md`](docs/superpowers/plans/2026-11-20-vscode-dev-adapter.md). Evidence: [`docs/evidence/2026-11-20-vscode-dev-adapter.md`](docs/evidence/2026-11-20-vscode-dev-adapter.md). Branch `feat/vscode-adapter`. The spike `spikes/vscode-webview2-handle` is deleted.

- **How a file opens.** For `adapter: vscodeDev`:
  - the runtime posts a read-write `FileSystemFileHandle` instead of a shared buffer;
  - the page script `crates/webwrap-runtime/src/vscode.js` runs vscode.dev's own Open File and hands vscode.dev that handle;
  - vscode.dev's Ctrl+S writes through the handle.
- **The script uses constructed events only**, never typed input:
  - Ctrl+Shift+P, then setting the palette's value, then clicking the "Open File..." row;
  - a constructed Enter is ignored by vscode.dev;
  - the runtime sends no input at all.

  The spike's DevTools key events could type into the user's file, which the review found.
- **WebView2 refuses a site's handle** inside `%LOCALAPPDATA%` (including `%TEMP%`), `%APPDATA%`, and `%ProgramData%`, on network shares, and for paths of 260 characters or more. This was measured in CI, so the runtime refuses those files up front with a message.
  - **Test files for handles must live outside AppData.** `e2e/apps.mjs` exports `outside` for that.
  - A save through a handle does not keep the creation time.
- **Ctrl+O.** vscode.dev binds Ctrl+O to Open Folder too, and Open Folder wins, so the script catches a real Ctrl+O before vscode.dev and runs Open File through the palette instead; the keystroke's user activation lets WebView2's picker open (checked on live vscode.dev in Chromium, 2026-11-24).
- **Tests.**
  - `e2e/bridge.mjs` adds a local stand-in for vscode.dev, `bridge-c`.
  - `e2e/vscode-live.mjs` drives live vscode.dev in its own CI step, which also runs weekly (`schedule`).
- **Known limits:** evidence section 7.

### Sub-project D3, done 2026-11-20

Plan: [`docs/superpowers/plans/2026-11-20-photopea-adapter.md`](docs/superpowers/plans/2026-11-20-photopea-adapter.md). Evidence: [`docs/evidence/2026-11-20-photopea-adapter.md`](docs/evidence/2026-11-20-photopea-adapter.md). Branch `feat/photopea-adapter`. The spike `spikes/photopea-windows-writeback` is deleted, and so is the workspace's `spikes/*` entry.

- **The shell.** For `adapter: photopea`, the window shows `https://tauri.localhost/photopea.html`, a bundled asset served with `use_https_scheme(true)`. Its logic is the initialization script `crates/webwrap-runtime/src/photopea.js`.
  - The session trusts only that origin.
  - The shell talks to Photopea's frame, `trustedOrigins[0]`, with Photopea's Live Messaging API.
- **Files go through D1's shared buffers,** so `%TEMP%`, shares, and long paths all work here.
- **Each document is tagged** `source = webwrap:<token>`, but only if it is the newest one and still Photopea's fresh `file`.
- **Save:**
  - `customIO.save` reports the pressed document;
  - the shell activates it, because Photopea exports only the active document;
  - it exports in the file's own format;
  - the runtime checks the signature against the extension (`save_signature_ok`) before `ReplaceFileW`.
- **Ctrl+O** is `webwrap-pick-file`, which shows `IFileOpenDialog` after the WebView2 event returns.
- **Facts worth knowing:**
  - Photopea gives no reply at all to a buffer it cannot read.
  - DevTools Ctrl+S never reaches Photopea's Save hook, while File > Save does.
- **Tests.** `e2e/photopea.mjs` uses a stand-in Photopea (`bridge-d`). `e2e/photopea-live.mjs` uses live Photopea with a 151 MB PSD.
  - The stand-in test drives the real Windows Open dialog through its classic controls: the file-name box is id 1148 and Open is id 1.
  - UI Automation does not expose those two controls on the runners.
  - The same `pickInDialog` could also automate D2's Ctrl+O check, which is still a PC check.
- **Known limits:** evidence section 6.

### Sub-project D4, done 2026-11-21

Plan: [`docs/superpowers/plans/2026-11-21-generic-sites.md`](docs/superpowers/plans/2026-11-21-generic-sites.md). Evidence: [`docs/evidence/2026-11-21-generic-sites.md`](docs/evidence/2026-11-21-generic-sites.md). Branch `feat/generic-sites`.

- **Before D4, a file given to an app with no adapter was never delivered,** silently: no real site said `webwrap-ready`.
- **The page script `crates/webwrap-runtime/src/generic.js`** runs for `adapter: none` on trusted origins. It replaces `launchQueue` (and adds `LaunchParams`), then says ready with `want: handle` once the site sets a consumer, or `want: buffer` 10 s after `load`.
- **Tiers:**
  1. a handle to the consumer (D2's `post_handle`). A path WebView2 refuses handles for (`handle_refusal`) goes as a buffer instead;
  2. the site's own `showOpenFilePicker`, untouched;
  3. the bytes as a `File` in the one visible upload box, or a constructed drop the site cancels;
  4. otherwise `webwrap-open-failed`, and a box.

  The page reports tiers 1 and 3 with `webwrap-file-tier`, accepted only if it matches how the token was sent (`Session::file_tier`). The first tier 3 shows a one-time notice, remembered by `open-only-notice` in the data folder.
- **`--inspect-self`** reports `fileTier`: `verified` or `generic`.
- **Tests.** `e2e/generic.mjs` (app `bridge-e`, one page per tier) and `e2e/generic-live.mjs` (live Excalidraw, weekly: tier 1 open and Ctrl+S save both pass). `pickInDialog` moved to `e2e/apps.mjs` and finds WebView2's own picker too.
- **Known limits** (evidence section 6): tier 2 writing is a PC check, because a write through a picker handle gets no answer on the runners; hidden upload boxes are not filled.

### Sub-project E, implemented 2026-11-24

Spec: [`docs/superpowers/specs/2026-11-22-association-registration-design.md`](docs/superpowers/specs/2026-11-22-association-registration-design.md). Plan: [`docs/superpowers/plans/2026-11-24-association-registration.md`](docs/superpowers/plans/2026-11-24-association-registration.md). Branch `feat/association-registration`.

- **`crates/webwrap-runtime/src/assoc.rs`** registers ProgID `webwrap.<app-id>` under `HKCU\Software\Classes`, plus this ProgID's value in each extension's `Classes\.<ext>\OpenWithProgids`. The command is `"<exe>" "%1"`.
  - It never writes `UserChoice` or anything under Explorer's `FileExts`. Double-click opens the app only after the user picks it with **Always** in Windows' own prompt.
  - It calls `SHChangeNotify(SHCNE_ASSOCCHANGED)` after every change.
- **"Registered here"** means the command matches this exe's path (ignoring case) and every extension lists the ProgID. So a moved exe, or one regenerated with a new extension, offers again.
- **The offer** is a Yes/No box shown after `single_instance::serve` starts and before the window. No creates `<data_dir>\assoc-declined`, and the app never asks again.
  - **Tests must pre-decline it:** `e2e/apps.mjs` `launch` and the workflow's smoke launch both do. Otherwise its box holds back the window of any app that has associations.
- **Hidden flags:** `--register-associations` and `--unregister-associations`. `--inspect-self` reports `associations.registeredHere`.
- **CI** (`e2e/photopea.mjs`, Bridge D, `.psd`) does a registry round trip with a foreign `OpenWithProgids` value and a `UserChoice` seeded. It also runs the stored command with a file and sees the file delivered.
- **Gates 4 and 5** close only on the PC checks T-V.

### Sub-project F, implemented 2026-11-26

Spec: [`docs/superpowers/specs/2026-11-25-generator-ui-design.md`](docs/superpowers/specs/2026-11-25-generator-ui-design.md). Plan: [`docs/superpowers/plans/2026-11-26-generator-ui.md`](docs/superpowers/plans/2026-11-26-generator-ui.md). Branches `feat/generator-discovery` (F1) and `feat/generator-app` (F2-F4).

- **`crates/webwrap-discover`** (plain Rust, tested on Linux and natively in CI) finds:
  - the URL to wrap, following permanent redirects only;
  - the name, and up to 12 icons;
  - the manifest's `file_handlers`, plus the presets.

  Every request goes through one `fetch` that carries all the limits. It verifies against the Windows store. vscode.dev's manifest is linked only by script, so it is found through an adapter hint.
  - **Under Wine,** the tests that use a test root fail: the verifier's `hExclusiveRoot` is unsupported there. Native CI is the judge.
- **`crates/webwrap-generator`** builds `tauri_generator.exe`, shipped in `acceptance-<triple>` as `tauri_generator-<arch>.exe`. It has four commands:
  - `discover` and `generate`, on `spawn_blocking`;
  - `pick_folder`, a sync command, so it runs on the main thread, opening at the last folder used;
  - `show_in_folder`.

  The window stays on `https://tauri.localhost` and refuses new windows.
- **The page** (`ui/`, plain JavaScript with `// @ts-check`, checked by `tsc` in CI) decodes icons in WebView2 to 256x256 PNGs and draws the initials icon. Every site-supplied string goes in as text.
- **Tests:**
  - `e2e/generator-page.mjs`: headless Chrome or Edge, with the commands stubbed;
  - `e2e/generator.mjs`: the real generator, a local site trusted in `LocalMachine\Root`, the real folder picker, then inspecting the outputs and regenerating.
- **For future dialog automation:** `pickInDialog` drives the folder picker's "Folder:" box, which is control **1152**, a plain `Edit`, not 1148.
- **Gate 1:** F completes its Windows side for a person. Gate 1 as a whole still needs the phase-2 APK.

### Sub-project G1, done 2026-11-30

Spec: [`docs/superpowers/specs/2026-11-29-android-apk-design.md`](docs/superpowers/specs/2026-11-29-android-apk-design.md). Plan: [`docs/superpowers/plans/2026-11-29-android-apk.md`](docs/superpowers/plans/2026-11-29-android-apk.md). Verdict: [`docs/spikes/2026-11-29-android-template-rewrite.md`](docs/spikes/2026-11-29-android-template-rewrite.md). Branch `feat/android-spike`.

- **The template.** `android/template` is a minimal Tauri app, built by `.github/workflows/android.yml` (job `template`). Its namespace is `dev.webwrap.runtime`, and its application ID is the placeholder `app.webwrap.template`. It is built for arm64 and x86_64, and is 21.1 MB.
  - The pinned Tauri CLI runs through `npm ci` and `npm run tauri`, not `npx`. Gradle calls the CLI back the way `android init` saw it started.
  - The placeholder appears only in the manifest and as `resources.arsc`'s package name, never in dex.
- **`crates/webwrap-apk`** (plain Rust, tested on Linux) does the rewrite and signing:
  - `axml` and `arsc` edit the compiled manifest and the table's package name. The release build shortens resource paths, so `arsc` finds the 15 launcher PNGs by name.
  - `zip` aligns stored entries for `zipalign -P 16 4`.
  - `rewrite()` and `sign()` sign with v2, ECDSA P-256 via `ring`, and a hand-made certificate.
  - **`Key::save` stores the certificate with the PKCS#8 key.** Android compares signer certificates byte for byte, and ECDSA signatures are randomised, so the certificate must never be remade.
- **CI job `spike`** runs the unit tests against the real template (`WEBWRAP_TEMPLATE_APK`), then `webwrap-apk-spike`. It checks the four APKs with apksigner, zipalign, aapt2, readelf and a placeholder scan. Then an API 35 x86_64 emulator checks the side-by-side install, launch, in-place update, downgrade refusal and different-key refusal (`e2e/android-emulator.sh`). All pass.
- **Pushing workflow changes:** `gh`'s OAuth token lacks the `workflow` scope, so push over SSH (`git push git@github.com:ptrkhh/tauri-generator.git <branch>`).

### Sub-project G2, done 2026-12-01

Evidence: [`docs/evidence/2026-12-01-android-runtime.md`](docs/evidence/2026-12-01-android-runtime.md). Branch `feat/android-runtime`.

- **`android/template` is the Android runtime.** It is still the template that G1's rewrite edits. It opens on a bundled loading page and reads `assets/webwrap-spec.json` through JNI. It requires the package to be `webwrap_spec::android_application_id(app_id)`, then loads `launchUrl` under `nav_verdict`. Startup failures show on the page and in logcat.
- **Logcat lines** read `webwrap: <event>`: `spec-ok`, `spec-invalid`, `loaded`, `blocked` and `popup-browser`. The e2e reads them with `adb logcat -d -s webwrap`.
- **`gen/android` is committed.** `MainActivity.kt` wraps wry's chrome client to send pop-ups to the browser. A CI step guards the list of forwarded methods against wry drift.
- **Local Android builds:**
  - `cargo check --target x86_64-linux-android` works in `android/template` after copying the workspace `Cargo.lock` in.
  - `tauri android init` works with a stub `JAVA_HOME` and NDK `source.properties`, if `gen/android` ever needs regenerating.
- **The test APKs** come from `cargo run -p webwrap-apk --example spike -- template.apk out`.

### Sub-project G3, done 2026-12-01

Evidence: [`docs/evidence/2026-12-01-android-generator.md`](docs/evidence/2026-12-01-android-generator.md). Branch `feat/android-generator`.

- **The generator writes `<slug>.apk`** beside the two exe files, through `webwrap_pack::generate(input, icon, dir, Option<Templates>, Option<Android>)`. That function also runs APK-only, which the Linux CLI uses.
- **`webwrap_pack::AndroidState`** keeps the signing key and the version codes in one file:
  - in the window, `%LOCALAPPDATA%\WebWrap\generator\android\state.json`, with the key sealed by DPAPI;
  - in the CLI, wherever `--android` points, with the key unsealed.
- **The version-code rules:**
  - codes are reserved before signing and never reused;
  - a restore keeps the replaced state beside it, then makes every app, listed or not, wait for a verified floor;
  - the floor comes from the folder's APK (`apk_floor`) or from the version the user types, which Android's App info shows, since `versionName` is the code.
- **Embedding.** `WEBWRAP_TEMPLATE_APK` names the template for both generators' builds and for pack's and webwrap-apk's tests. `android-template.yml` is a reusable workflow that `android.yml` and `windows.yml` both call.
- **Reading APKs from output folders** goes through `webwrap_apk::inspect`, which verifies first and is bounded. `webwrap-generate inspect --input x.apk` uses it.
- **Local Windows builds** work in WSL with `cargo xwin` once clang-cl is on the path, which aws-lc-sys and ring need. Since 2026-12-01: `clang-18`, `lld-18` and `llvm-18` are installed, and `~/.local/bin` links `clang-cl` to `/usr/lib/llvm-18/bin/clang`, and `lld-link`, `llvm-lib`, `llvm-rc` and `llvm-dlltool` to their `llvm-18` tools. `cargo xwin build --release -p webwrap-generator --target x86_64-pc-windows-msvc` then builds in about 4 minutes. Without `WEBWRAP_TEMPLATE_*` its templates are empty and generating refuses, so the generator the user runs still comes from CI.

### Sub-project G4, built 2026-12-01

Evidence: [`docs/evidence/2026-12-01-android-files.md`](docs/evidence/2026-12-01-android-files.md). Merged as `9089943`. Z7 ran on the user's tablet: Open with grants write, and Share grants read only. G closes when Z1-Z6 and Z8 pass.

- **Measured first** (`spikes/android-files-probe`, CI job `files-probe`): the emulator's Files app grants write; `"wt"` works; 151 MB crosses each way in 2-3 s. Android types `.psd` as `image/x-photoshop`, so association filters also list Android's type (`crates/webwrap-apk/src/android-mime.types`). The spike and its job were deleted once Z7 was recorded; they are in history at `9089943`.
- **`Files.kt`** owns tokens and the content resolver: VIEW, SEND and the picker in; acknowledged `ArrayBuffer` chunks both ways through a `WebMessageListener` limited to trusted main frames; saves staged, then written with `"wt"`; Save a copy for read-only grants and for documents with no file.
- **`android-bridge.js`** makes `photopea.js` and `generic.js` run unchanged on Android. **Edit those two with both platforms in mind**: the windows workflow and the android workflow both run them.
- **The runtime** opens Photopea in the Windows shell page, starts on every bundled-page load, revokes files when the top level leaves the trusted origins, and pads the page clear of the system bars (edge to edge had put Photopea's menu under the clock).
- **CI drives Android's own UI** (`e2e/android-files.sh`): it taps the file in the Files app, picks the app in the chooser, and uses Photopea's File › Save through uiautomator. `adb shell input keycombination` never reached Photopea.
- **Downloads, added before v1** (evidence section 5): `android-bridge.js` catches `blob:` and `data:` download links, Photopea's frame included, and `Files.kt` saves them through Android's picker (token `download`). A web download goes to the browser after a box asks. CI exports a PNG from live Photopea and saves it through the picker.

## After v1

- **Optional hands-on run** (`docs/windows-runs/NEXT.md`): E's T-V, F's W-Y, F, J and L-S of D1-D4, and the phone checks Z1-Z6, Z8 and Z9. The 2026-11-21 run (`docs/windows-runs/2026-11-21-results.md`) passed A-E, G-I and K. Its F failure was the check, not the app. Its J failure was real and is fixed: vscode.dev binds Ctrl+O to Open Folder as well, so `vscode.js` now runs Open File, and `e2e/vscode-live.mjs` checks it in CI. Fix what the run finds in a v1.x release.
- **Custom DNS over HTTPS**, the next version: gates 12 and 13, the generator's DNS field, and the runtimes' DoH proxy (base design, "Per-app custom DNS"). It needs its own spec with the user.
- **Code signing** is not planned. Windows outputs are unsigned. APKs are signed with the generator's own key.
- **Releases:** tag `vX.Y.Z` on `main` and attach `tauri_generator-x64.exe` and `tauri_generator-arm64.exe` from that commit's windows run (`acceptance-<triple>` artifacts) to a GitHub release. The release notes list what changed and what is not in it.

## How work runs now (since 2026-11-19)

The user's Windows PC is a slow ARM64 laptop (Snapdragon X Plus), so it never compiles.

- **Linux session (this container, x86_64):** writes all code and cross-compiles both Windows targets:
  - `cargo xwin build|clippy|test --target x86_64-pc-windows-msvc|aarch64-pc-windows-msvc`, with `XWIN_ACCEPT_LICENSE=1`;
  - fast local test runs under Wine 11 (WineHQ). Wine 8 cannot load current Rust binaries: there is no `ProcessPrng` in `bcryptprimitives.dll`;
  - x64 only, and Wine has no WebView2, so nothing involving the window runs there.
- **GitHub Actions (`.github/workflows/windows.yml`):** the authority for Windows behaviour.
  - Runs fmt, both suites, and clippy `-D warnings` natively on `windows-latest` (x64) and `windows-11-arm` (ARM64).
  - Builds both release templates and the generator, generates the acceptance apps from `docs/windows-runs/fixtures/` icons, and uploads them, with the generator, as `acceptance-<triple>`.
  - Probes regenerating over a running app, and smoke-launches the native pair on real WebView2.
  - Runs the file-bridge end-to-end test (`e2e/bridge.mjs`, Node 22, no dependencies) against two generated apps on a local HTTPS test page. On failure it prints the apps' state and WebView2's command lines, and uploads a desktop screenshot.
- **The user's Windows PC:** hands-on checks only.
  - Paste the prompt in [`docs/windows-runs/README.md`](docs/windows-runs/README.md).
  - Queue a run by committing `docs/windows-runs/NEXT.md`. It reads that file, downloads the CI artifacts, asks the user what is on screen, and pushes `docs/windows-runs/<date>-results.md`.
  - With no `NEXT.md` it reports "nothing queued". Delete `NEXT.md` once its results are in.
- **Cargo 1.100 layout:** test binaries live under `target/<triple>/<profile>/build/<pkg>/<hash>/out/`, with no `deps/`. Locate built bins with `env!("CARGO_BIN_EXE_<name>")`, not from the test's own path.

## Resume guardrails

Read the full plan before editing. Continue the subagent-driven workflow with one implementer and a review checkpoint per task. Preserve the no-sidecar and failure-preservation invariants. v1 was declared on CI and emulator evidence: say so, rather than describing hand checks as passed when they were never run.

Sub-project A closes no release gate. B closed gates 11 and 14. C closed the Windows half of gate 1 (reworded to two files per app) and gate 3. D1 closed gates 6, 7, and 8. D2 closed the save half of gate 5, and D3 the save half of gate 4. D4 closes no gate. The "Open with" and double-click halves of gates 4 and 5 belong to E. E is implemented and CI-verified, but these halves must not be described as proven until the PC checks T-V pass. Gate 1 also needs F and the phase-2 APK.

One lesson from A's review worth carrying into B: every defect it found was a claim asserted in prose that no test asserted — a library behaviour taken on trust. The identity vectors and the documented `url`-crate behaviour, both of which *were* pinned by tests, held up under independent recomputation. When the plan states what a dependency does, make it an `assert`, not a note.
