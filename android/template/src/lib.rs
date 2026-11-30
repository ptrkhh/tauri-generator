//! The WebWrap Android runtime (sub-project G2), and the template the
//! generator rewrites (`crates/webwrap-apk`).
//!
//! It opens on the bundled page, reads `webwrap-spec.json` from the APK's
//! assets, checks the spec belongs to this package, then loads the site
//! under the navigation policy the Windows runtime uses. Pop-ups go to the
//! browser from `MainActivity.kt`. Isolation comes from the application ID.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::webview::PageLoadEvent;
use tauri::{Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use webwrap_spec::{nav_verdict, NavEvent};

/// Where `use_https_scheme` serves the bundled page on Android.
const BUNDLED: &str = "https://tauri.localhost/index.html";

/// Set just before the site opens. From then on the bundled origins are
/// off limits, so the site cannot navigate to the app's own pages and IPC.
static SITE_OPENED: AtomicBool = AtomicBool::new(false);

/// Set when the bundled page first finishes loading and the start begins.
static STARTED: AtomicBool = AtomicBool::new(false);

fn allow_navigation(url: &Url) -> bool {
    match url.host_str() {
        Some("tauri.localhost" | "ipc.localhost") => !SITE_OPENED.load(Ordering::SeqCst),
        _ => nav_verdict(url.as_str(), NavEvent::TopLevel).is_allow(),
    }
}

/// `webwrap: <event>` lines, the twin of the Windows runtime's stderr lines.
pub fn log(line: &str) {
    #[cfg(target_os = "android")]
    {
        use std::ffi::{c_char, c_int, CString};
        extern "C" {
            fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
        }
        const INFO: c_int = 4;
        let text = CString::new(line.replace('\0', " ")).expect("NULs were replaced");
        // SAFETY: both pointers are NUL-terminated strings that outlive the call.
        unsafe { __android_log_write(INFO, c"webwrap".as_ptr(), text.as_ptr()) };
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("webwrap: {line}");
}

/// Show a startup failure on the bundled page: Android has no message box.
/// The message travels in the URL's fragment, which the page shows as text,
/// so it does not depend on the page having loaded yet.
fn show_error(window: &WebviewWindow, message: &str) {
    let mut url: Url = BUNDLED.parse().expect("a fixed, valid URL");
    url.set_fragment(Some(&format!("This app cannot start: {message}")));
    if let Err(error) = window.navigate(url) {
        log(&format!("error-not-shown {error}"));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                // The bundled page is https://tauri.localhost.
                .use_https_scheme(true)
                .on_navigation(|url| {
                    let allow = allow_navigation(url);
                    if !allow {
                        log(&format!("blocked {url}"));
                    }
                    allow
                })
                .on_page_load(|window, payload| {
                    if payload.event() != PageLoadEvent::Finished {
                        return;
                    }
                    log(&format!("loaded {}", payload.url()));
                    // Start once the bundled page has loaded: a navigation
                    // to the site or to the error message, sent while that
                    // first load was still running, was lost on a run.
                    if payload.url().host_str() == Some("tauri.localhost")
                        && !STARTED.swap(true, Ordering::SeqCst)
                    {
                        #[cfg(target_os = "android")]
                        android::start(window);
                        #[cfg(not(target_os = "android"))]
                        show_error(&window, "this runtime runs only on Android");
                    }
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the app failed to start");
}

#[cfg(target_os = "android")]
mod android {
    use jni::objects::{JByteArray, JObject, JString};
    use jni::JNIEnv;
    use tauri::WebviewWindow;
    use webwrap_spec::{android_application_id, AppSpec, MAX_SPEC_BYTES};

    use super::{log, show_error};

    const ASSET: &str = "webwrap-spec.json";

    /// Read the spec on the WebView's thread, check it, then open the site.
    pub fn start(window: WebviewWindow) {
        let target = window.clone();
        let sent = window.with_webview(move |webview| {
            webview.jni_handle().exec(move |env, activity, _| {
                let read = read(env, activity);
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_clear();
                }
                match read.and_then(|(bytes, package)| check(&bytes, &package)) {
                    Ok(spec) => {
                        log(&format!("spec-ok {}", spec.app_id));
                        super::SITE_OPENED.store(true, std::sync::atomic::Ordering::SeqCst);
                        let url = spec
                            .launch_url
                            .parse()
                            .expect("launchUrl was validated as a URL");
                        if let Err(error) = target.navigate(url) {
                            show_error(&target, &format!("the site could not be opened: {error}"));
                        }
                    }
                    Err(error) => {
                        log(&format!("spec-invalid {error}"));
                        show_error(&target, &error);
                    }
                }
            })
        });
        if let Err(error) = sent {
            show_error(
                &window,
                &format!("the configuration could not be read: {error}"),
            );
        }
    }

    /// The spec must validate and belong to this package, so a spec copied
    /// into another app's APK is refused.
    fn check(bytes: &[u8], package: &str) -> Result<AppSpec, String> {
        let spec = AppSpec::from_slice(bytes)
            .map_err(|error| format!("its configuration is invalid: {error}"))?;
        let expected = android_application_id(&spec.app_id);
        if package != expected {
            return Err(format!(
                "this app is {package}, but its configuration belongs to {expected}"
            ));
        }
        Ok(spec)
    }

    fn fail(what: &'static str) -> impl Fn(jni::errors::Error) -> String {
        move |error| format!("{what}: {error}")
    }

    /// The spec asset's bytes (at most one byte past the limit, so an
    /// oversized one is still refused as too large) and the package name.
    fn read(env: &mut JNIEnv, activity: &JObject) -> Result<(Vec<u8>, String), String> {
        let package: JString = env
            .call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])
            .and_then(|v| v.l())
            .map_err(fail("package name"))?
            .into();
        let package: String = env
            .get_string(&package)
            .map_err(fail("package name"))?
            .into();
        let assets = env
            .call_method(
                activity,
                "getAssets",
                "()Landroid/content/res/AssetManager;",
                &[],
            )
            .and_then(|v| v.l())
            .map_err(fail("assets"))?;
        let name = env.new_string(ASSET).map_err(fail(ASSET))?;
        let stream = env
            .call_method(
                &assets,
                "open",
                "(Ljava/lang/String;)Ljava/io/InputStream;",
                &[(&name).into()],
            )
            .and_then(|v| v.l())
            .map_err(fail(ASSET))?;
        let mut bytes = Vec::new();
        let mut read_all = || -> Result<(), String> {
            let buffer: JByteArray = env.new_byte_array(8192).map_err(fail(ASSET))?;
            while bytes.len() <= MAX_SPEC_BYTES {
                let n = env
                    .call_method(&stream, "read", "([B)I", &[(&buffer).into()])
                    .and_then(|v| v.i())
                    .map_err(fail(ASSET))?;
                if n < 0 {
                    break;
                }
                let mut chunk = vec![0i8; n as usize];
                env.get_byte_array_region(&buffer, 0, &mut chunk)
                    .map_err(fail(ASSET))?;
                bytes.extend(chunk.iter().map(|&b| b as u8));
            }
            Ok(())
        };
        let result = read_all();
        // Close on every path; a pending Java exception must be cleared first.
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        let _ = env.call_method(&stream, "close", "()V", &[]);
        result.map(|()| (bytes, package))
    }
}
