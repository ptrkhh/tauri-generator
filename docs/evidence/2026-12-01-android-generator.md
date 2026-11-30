# Evidence: the generator writes the APK (sub-project G, phase G3)

Date: 2026-12-01. Branch `feat/android-generator`. Spec: `docs/superpowers/specs/2026-11-29-android-apk-design.md`. Plan: `docs/superpowers/plans/2026-11-29-android-apk.md` (section G3). Base design: `docs/superpowers/specs/2026-09-14-tauri-web-app-generator-design.md` ("Signing-key lifecycle").

**What it closes, from CI and the emulator:**

- gate 1, APK half: `<slug>.apk` is a single file beside the two exe files;
- gate 3: regenerating updates that app only, with a higher version code;
- gate 9: `apksigner verify` passes, and the manifest's ID, label, version code and filters are right;
- gate 10: version codes are never reused across interrupted builds, and after a restore the APK waits for a verified floor.

Gates 1-3 and 10 still have phone checks, Z1-Z6 in `docs/windows-runs/NEXT.md`.

**What it does not prove:**

- installing from a phone's file manager, and Play Protect's warning;
- the backup and restore dialogs driven by a person (Z6). The state logic is tested, and the dialogs share their code with the folder picker that CI drives.

## 1. What was built

- **`webwrap_pack::AndroidState`** (`crates/webwrap-pack/src/android.rs`) holds the sealed signing key and one version-code floor per app in one JSON file. Every change is a single atomic write: a synced temporary file of its own, then a rename.
  - `create` never replaces a key, even one another process writes at that moment (a hard link, not a rename).
  - `reserve` durably writes the next code before signing, up to 2,100,000,000.
  - `backup` carries the key unsealed, so it restores on another PC.
  - `restore` first keeps the replaced state as `state.before-restore-<seconds>.json`. It then marks every floor unverified, including apps the backup never listed (a persisted `restored` flag), because a backup may be stale.
  - `verify_floor` takes the installed version (0: not installed).
- **`webwrap_pack::generate`** takes `Option<Templates>` and `Option<Android>` (template, key, state), so it can also run APK-only on Linux.
  - It reserves the code, rewrites and signs.
  - It reads the staged APK back with `webwrap_apk::inspect`: signature, package, version code, label, spec and signer.
  - It publishes the APK after the exe files.
  - An existing `<slug>.apk` is replaced only if it carries a spec asset; anything else is refused as foreign, and no code is spent on it.
  - `apk_floor` reads an APK's version code when it is this app, signed by this key.
- **`webwrap-apk`** now:
  - renders the launcher icons by kind: `ic_launcher` square, `ic_launcher_round` circle-masked, and `ic_launcher_foreground` in the 66/108 safe zone;
  - has `sign::verify`, `inspect` and `Entry::content_up_to`, which read APKs found in output folders without panicking or allocating without bound.
- **The generator window** (`crates/webwrap-generator`):
  - the key is sealed with DPAPI, current user, in `%LOCALAPPDATA%\WebWrap\generator\android\state.json`, and made on first use;
  - after a restore, the floor is the higher of the typed version and this app's latest APK in the folder. Without either, the exe files are still written and the page asks for the version;
  - Back up and Restore use the Windows save and open dialogs, and Restore asks first;
  - one lock serializes generation, backup and restore.
- **`webwrap-generate`** gains `--android <state.json>`, `--template-apk` and `--no-exe`, and `inspect` reads APKs (signature verified). The CLI stores its key unsealed: it is a CI and development tool.
- **CI.** `android-template.yml` is reusable: `android.yml` and `windows.yml` each build the template, because artifacts do not cross runs.
  - Both generators embed it (`WEBWRAP_TEMPLATE_APK`).
  - Pack's APK tests run on Linux and on both Windows runners.
  - The emulator installs and updates APKs written by the CLI built on Linux.

## 2. Automated results

| Check | Where | Result |
| --- | --- | --- |
| `android_state` (7 tests): codes count up and survive reopening; an interrupted build never reuses its code; the first key is never replaced; a restore blocks listed and unlisted apps until verified, keeps the old state, and continues above the floor; a bad backup changes nothing; codes stop at Android's limit; no temporary files are left | Linux; Windows x64 and ARM64 | pass |
| `generate_apk` (2 tests, the real template): one `example.apk`, version 1, the right package, label and signer; regenerating gives version 2 (`sameApp`); another site with the same name gives `otherApp`; a foreign `example.apk` is refused, untouched, and no code is spent; after a restore the APK waits, writing nothing, until `apk_floor` (3, only for this app and this key) verifies the floor, then gives 4 | Linux; Windows x64 and ARM64 (run 46482475973) | pass |
| `webwrap-apk` (13 tests): icons (round corners transparent, foreground only inside the safe zone), `verify` (accepts its own, refuses tampering, unsigned and RSA, never panics on truncations), `inspect` on the real template | Linux, android workflow | pass |
| Emulator: the CLI's `a.apk` and `b.apk` install side by side, run, and load their sites; its `a2.apk` updates in place to version 2; the spike example's other-key and downgrade APKs are refused | android workflow, run 46482475698 | pass |
| The generator window's e2e: `localhost.apk: created (Android version 1)` with the two exe files; `inspect` gives the label, version 1 and the package `app.webwrap.a<appId>`; regenerating gives `updated` three times and version 2 | windows workflow, run 46484043458, both runners | pass |
| The page (stubbed): the APK line with its version; after a restore, the prompt, and a second `generate` with `installedVersion` 41 in the same folder, without asking for a folder again; Back up and Restore call their commands, and a declined Restore does not | windows workflow, run 46484043458, both runners | pass |

## 3. Facts measured

- **A start race in the runtime (G2's code):** on one emulator run, C's error page never appeared. Its navigation had been sent while the bundled page's first load was still running. A and B also logged `blocked https://tauri.localhost/`, that first load landing after the site was marked open. The runtime now starts reading the spec only when the bundled page first finishes loading.
- **Logcat's ring buffer** lost the runtime's lines on one run, under Google services' chatter. The script now sets `adb logcat -G 16M` before clearing.
- **`ring` 0.17.14 builds natively on `windows-11-arm`**, so the signer needs no fallback (`aws-lc-rs` was the plan B).

## 4. Sizes

`tauri_generator-arm64.exe` is 29,274,624 bytes and `tauri_generator-x64.exe` 31,265,280 (run 46482475973). They carry both exe templates (7.5 and 8.9 MB) and the 21.1 MB template APK, stored raw. Compressing the embedded template can wait until someone minds the size.

## 5. Review

An independent review of the branch found 3 bugs, 6 risks and 2 questions. All but one question were fixed before merging:

- **Gate 10:** after a restore, apps the backup never listed could restart at 1. They now wait like the rest.
- **Untrusted APKs:** `axml` took capacities from untrusted counts, and `zip` copied overlapping entries without bound. Both are now bounded.
- **The key:**
  - two processes creating the first state could each make a key; `create` now never replaces one;
  - a generation running during a restore could write the old state back; one lock now serializes them;
  - a restore kept no copy of the key it replaced; it now does.
- **The floor** took the typed version over a higher one from the folder's APK. It now takes the higher.
- **CI checks that could not fail:** the chrome-client drift check with empty lists, a missing template APK on Windows, and more than one built APK. Each now fails.
- **The question left as is:** a missing `state.json` makes a new key silently. That is the first run. On a reinstalled PC, the backup is the remedy, and the window says so beside the buttons.

## 6. Phone checks

Queued in `docs/windows-runs/NEXT.md` as Z1-Z6:

- install from the phone;
- two apps side by side;
- regenerate as an update;
- state isolation;
- pop-ups to the browser;
- back up, restore, and the version prompt.
