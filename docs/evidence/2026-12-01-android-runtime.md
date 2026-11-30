# Evidence: Android runtime (sub-project G, phase G2)

Date: 2026-12-01. Branch `feat/android-runtime`. Spec: `docs/superpowers/specs/2026-11-29-android-apk-design.md`. Plan: `docs/superpowers/plans/2026-11-29-android-apk.md` (section G2). Starts from the G1 verdict, `docs/spikes/2026-11-29-android-template-rewrite.md`.

**What it closes, from the emulator:**

- gate 2: apps for two sites install side by side, each loads its own site, and each runs in its own sandbox;
- the Android half of gate 14: an APK whose spec has an http `launchUrl` is refused, and no http page loads.

Both gates still have phone checks, queued with G3 (section 5).

**What it does not prove:**

- that a cookie set in one app is invisible to the other, as a person sees it. The emulator shows separate users and WebView data folders, which is how Android isolates apps;
- pop-ups on live sites. They were measured on a bundled test page (section 3);
- the look of the loading and error page.

## 1. What was built

- **`android/template` is the runtime.** The path, crate, `.so` name, namespace `dev.webwrap.runtime` and placeholder `app.webwrap.template` are all kept, so the G1 rewrite is unchanged. `crates/webwrap-runtime` stays Windows-only; only `webwrap-spec` is shared.
- **`gen/android` is committed.** It holds the placeholder `applicationId`, the empty spec asset and `MainActivity.kt`. CI no longer runs `android init`. `gen/schemas` and the files Tauri regenerates on every build are ignored.
- **`src/lib.rs`**:
  - opens on the bundled page (`use_https_scheme`, `https://tauri.localhost`), with a "Loading…" message;
  - reads `assets/webwrap-spec.json` through JNI on the WebView's thread (`with_webview`, then `jni_handle().exec`, `jni` 0.21.1, the version wry uses);
  - validates it with `AppSpec::from_slice`;
  - requires the package to be `android_application_id(app_id)`. That function is new in `webwrap-spec`, has a test vector, and is used by the test apps too;
  - then navigates to `launchUrl`.
- **Navigation:** `on_navigation` applies `nav_verdict(TopLevel)` as on Windows. Once the site is opened, it also refuses the bundled origins, `tauri.localhost` and `ipc.localhost`.
- **Startup failures** show on the bundled page. The message travels in the URL fragment and the page shows it as text. They are also logged as `webwrap: spec-invalid <reason>`.
- **Logging:** `webwrap: spec-ok <app_id>`, `loaded <url>`, `blocked <url>`, and from Kotlin `popup-browser <url>`. They go to logcat through `__android_log_write`.
- **Pop-ups** (`MainActivity.kt`). Tauri's `on_new_window` is not supported on Android, and wry's `RustWebChromeClient` is a final class.
  - `onWebViewCreate` runs before wry sets its chrome client, so it posts a wrap: a chrome client that forwards wry's 10 overridden methods and adds `onCreateWindow`.
  - A pop-up's first URL arrives in a throwaway `WebView` and opens with `ACTION_VIEW`, http(s) only. It needs a user gesture, as on Windows (D1). The throwaway is destroyed once the URL is known, or after 10 s.
  - On API 24-25 a WebView's chrome client cannot be read back, so there pop-ups load in place, under the navigation policy.
  - A CI step fails if the forwarded methods stop matching what wry's generated `RustWebChromeClient.kt` overrides.
- **Test apps:** webwrap-apk's `spike` example, which replaces the `webwrap-apk-spike` binary. It builds real specs with `webwrap_pack::build_spec`, a dev-dependency because pack will depend on webwrap-apk in G3.
  - A is `https://example.com/` (versions 1, 2, and 3 with a second key) and B is `https://example.org/`.
  - C has an http `launchUrl`, and D is A's spec in a package of its own.

## 2. Automated results

GitHub Actions, `android` workflow, run 46471729608 at `30dbeea`: the emulator is API 35, x86_64, `google_apis`, KVM. The review fixes (section 4) are checked by the run on this document's commit.

| Check | Result |
| --- | --- |
| Static checks from G1 (apksigner v2, zipalign -P 16, badging, xmltree, resources, placeholder scan, readelf), with the labels `Example A` and `Example B` | pass |
| A and B install side by side and run 5 s after launch | pass |
| A logs `spec-ok 0f115db062b7c0dd`, then `loaded https://example.com/` | pass |
| B logs `spec-ok 8198d1bac40a1033`, then `loaded https://example.org/` | pass |
| C (http `launchUrl`) logs `spec-invalid its configuration is invalid…` (gate 14) | pass |
| D (A's spec) logs `spec-invalid this app is app.webwrap.ad00d…, but its configuration belongs to app.webwrap.a0f115…` | pass |
| No `loaded http://` line from any app | pass |
| A runs as uid 10209 and B as uid 10210, each with `/data/data/<id>/app_webview` (gate 2) | pass |
| `a2.apk` updates in place, the same `firstInstallTime`, `versionCode=2` | pass |
| Downgrade and other-key installs refused | pass |
| `cargo clippy --target x86_64-linux-android -D warnings` for the runtime (local) | pass |
| `cargo test -p webwrap-spec` (the `android_application_id` vector), clippy for webwrap-apk and webwrap-spec | pass |

## 3. Facts measured

- **Pop-ups.** Run 46469100357 at `7ca084d` used a temporary bundled page with a `target=_blank` link and a `window.open` button, both tapped with `adb shell input tap`. Both logged `popup-browser <url>`, and Activity Manager started `com.android.chrome/...IntentDispatcher` with `act=android.intent.action.VIEW cat=[BROWSABLE]` for each. The user-gesture check was added afterwards. A tap is a gesture, so this behaviour is unchanged.
- **wry's order on Android:** `setWebView`, which calls `onWebViewCreate`, then `loadUrl`, then `setWebViewClient`, then `setWebChromeClient` (`wry` 0.55.1, `src/android/main_pipe.rs`). A wrap installed directly in the hook would be overwritten.
- **`tauri android init` runs locally** with stub `JAVA_HOME` and NDK `source.properties`. The generated project is the same as CI's. `cargo check --target x86_64-linux-android` works locally too, so the runtime compiles without a CI round.

## 4. Review

An independent review found 6 risks and asked 2 questions. All were handled before merging:

- A site could navigate to `https://tauri.localhost/`, the app's own origin and its IPC. There are no commands or capabilities yet, but the bundled origins are now refused once the site is opened.
- The error message used `eval`, which could run before the page. It now travels in the URL fragment.
- The asset stream leaked on a read error. It is now closed on every path.
- Pop-ups ignored `isUserGesture`, and a pop-up that never navigates leaked its throwaway `WebView`. Pop-ups now need a gesture, as on Windows, and the throwaway has a 10 s timeout.
- The emulator script now clears logcat first and checks both `app_webview` folders explicitly. The uid comparison stays: it shows the two IDs got two sandboxes, which is the isolation the spec relies on.
- `adb root` works on `google_apis` images, as the run shows.

## 5. Phone checks (queued with G3)

- Two apps for two addresses of one site (for example `x.com` and `x.com/home`, which are different identities): log in in one, and the other stays logged out.
- A link that opens a new window on a live site goes to the browser.
- The loading and error page.
