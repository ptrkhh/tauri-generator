//! `tauri_generator`: the window that turns a website into its two Windows
//! apps and its APK (sub-projects F and G3). Discovery is `webwrap-discover`,
//! generation is `webwrap_pack::generate`; this file is the window, its
//! commands, and the Android signing key's storage.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("webwrap-generator must be built and run on Windows");

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::webview::NewWindowResponse;
use tauri::{WebviewUrl, WebviewWindowBuilder};
use webwrap_apk::Key;
use webwrap_discover::Discovery;
use webwrap_pack::{apk_floor, build_spec, Android, AndroidState, AppInput, Templates};
use webwrap_spec::{Adapter, Assoc};
use windows::core::HSTRING;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{LocalFree, ERROR_CANCELLED, HLOCAL, HWND};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
    SHCreateItemFromParsingName, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

const TEMPLATE_X64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/template-x64.exe"));
const TEMPLATE_ARM64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/template-arm64.exe"));
const TEMPLATE_APK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/template.apk"));
/// A backup file is a few kilobytes per hundred apps; anything far larger
/// is not one.
const MAX_BACKUP_BYTES: u64 = 4 * 1024 * 1024;

/// The bundled page's origin, the only one the window may show.
const ORIGIN: &str = "https://tauri.localhost";

/// wry's own WebView2 arguments, which `additional_browser_args` replaces;
/// the same list as the runtime's `WRY_BROWSER_ARGS`.
const WRY_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
     --autoplay-policy=no-user-gesture-required";

/// `%LOCALAPPDATA%\WebWrap\generator`: WebView2 data and the last folder.
/// "generator" is not hex, so it can never be an app's folder.
fn data_dir() -> Result<PathBuf, String> {
    match std::env::var("LOCALAPPDATA") {
        Ok(local) if !local.is_empty() => {
            Ok(PathBuf::from(local).join("WebWrap").join("generator"))
        }
        _ => Err("LOCALAPPDATA is not set, so the generator has nowhere to keep its data".into()),
    }
}

/// Run `work` off the main thread: blocking reqwest panics inside an async
/// task, and a sync command would freeze the window.
async fn off_main<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn discover(url: String) -> Result<Discovery, String> {
    off_main(move || {
        let client = webwrap_discover::client(None)?;
        webwrap_discover::discover(&client, &url)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    url: String,
    name: String,
    slug: String,
    adapter: Adapter,
    associations: Vec<Assoc>,
    icon_png: Vec<u8>,
    out_dir: PathBuf,
    /// The installed Android version, when the page asked for it after a
    /// restore.
    installed_version: Option<u32>,
}

#[derive(Serialize)]
struct Written {
    path: String,
    replaced: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Generated {
    outputs: Vec<Written>,
    /// `<slug>.apk`, unless `needs_floor`.
    apk: Option<Written>,
    version_code: Option<u32>,
    /// The key was restored and this app's installed version is unknown:
    /// the page asks for it, and the APK waits.
    needs_floor: bool,
}

/// Held while the Android state is read and written: `generate` runs off the
/// main thread, the backup and restore commands on it.
static STATE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `<data>\android\state.json`: the signing key, sealed, and the version codes.
fn state_path() -> Result<PathBuf, String> {
    Ok(data_dir()?.join("android").join("state.json"))
}

/// DPAPI, current user: the key file is useless to another account or PC.
/// Backups carry the key unsealed, for exactly that reason.
fn dpapi(data: &[u8], seal: bool) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| "too large to seal")?,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let done = if seal {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        done.map_err(|error| {
            format!(
                "Windows could not {} the Android signing key: {}",
                if seal { "protect" } else { "unlock" },
                error.message()
            )
        })?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Ok(bytes)
    }
}

/// The state and its key, made on the first APK.
fn android_state() -> Result<(AndroidState, Key), String> {
    let path = state_path()?;
    let state = match AndroidState::open(&path).map_err(|e| e.to_string())? {
        Some(state) => state,
        None => {
            let key = Key::generate()?;
            AndroidState::create(&path, dpapi(&key.save(), true)?).map_err(|e| e.to_string())?
        }
    };
    let key = Key::load(&dpapi(&state.sealed_key, false)?)?;
    Ok((state, key))
}

#[tauri::command]
async fn generate(request: Request) -> Result<Generated, String> {
    off_main(move || {
        if TEMPLATE_X64.is_empty() || TEMPLATE_ARM64.is_empty() || TEMPLATE_APK.is_empty() {
            return Err("this generator was built without its app templates".into());
        }
        let input = AppInput {
            url: request.url,
            display_name: request.name,
            // Always the page's slug, from the host the user typed; pack
            // would otherwise derive it from the wrapped URL.
            slug: Some(request.slug),
            adapter: request.adapter,
            file_associations: request.associations,
        };
        let (spec, _) = build_spec(&input).map_err(|error| error.to_string())?;
        // One generation or key change at a time: a restore landing between
        // this read and the reservation would otherwise be written over.
        let _state_lock = STATE_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let (mut state, key) = android_state()?;
        // After a restore: the user's number and this app's latest APK in
        // the chosen folder each give a floor; the higher one counts.
        if state.needs_floor(&spec.app_id) {
            let apk = request.out_dir.join(format!("{}.apk", spec.slug));
            let found = apk_floor(&apk, &key, &spec.app_id);
            if let Some(code) = request.installed_version.max(found) {
                state
                    .verify_floor(&spec.app_id, code)
                    .map_err(|error| error.to_string())?;
            }
        }
        let needs_floor = state.needs_floor(&spec.app_id);
        let templates = Templates {
            x64: TEMPLATE_X64,
            arm64: TEMPLATE_ARM64,
        };
        let android = (!needs_floor).then_some(Android {
            template: TEMPLATE_APK,
            key: &key,
            state: &mut state,
        });
        let generated = webwrap_pack::generate(
            &input,
            &request.icon_png,
            &request.out_dir,
            Some(templates),
            android,
        )
        .map_err(|error| error.to_string())?;
        let written = |path: &std::path::Path, replaced: webwrap_pack::Replaced| Written {
            path: path.display().to_string(),
            replaced: replaced.as_str(),
        };
        Ok(Generated {
            outputs: generated
                .outputs
                .iter()
                .map(|output| written(&output.path, output.replaced))
                .collect(),
            version_code: generated.apk.as_ref().map(|apk| apk.version_code),
            apk: generated.apk.map(|apk| written(&apk.path, apk.replaced)),
            needs_floor,
        })
    })
    .await
}

/// Save a backup of the Android signing key and version codes where the
/// user chooses. A sync command: the dialog needs the window's COM thread.
#[tauri::command]
fn backup_android_key(window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    let owner = window.hwnd().map_err(|error| error.to_string())?;
    let _state_lock = STATE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let (state, key) = android_state()?;
    let Some(path) = choose_file(owner, true).map_err(|error| error.message())? else {
        return Ok(None);
    };
    std::fs::write(&path, state.backup(&key.save()))
        .map_err(|error| format!("could not write {path}: {error}"))?;
    Ok(Some(path))
}

/// Replace the Android key and version codes with a backup the user picks.
/// Every app's version then waits to be verified (base design).
#[tauri::command]
fn restore_android_key(window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    use std::io::Read;
    let owner = window.hwnd().map_err(|error| error.to_string())?;
    let Some(path) = choose_file(owner, false).map_err(|error| error.message())? else {
        return Ok(None);
    };
    let mut backup = Vec::new();
    std::fs::File::open(&path)
        .and_then(|file| file.take(MAX_BACKUP_BYTES).read_to_end(&mut backup))
        .map_err(|error| format!("could not read {path}: {error}"))?;
    let _state_lock = STATE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    AndroidState::restore(&state_path()?, &backup, |key| dpapi(key, true))
        .map_err(|error| error.to_string())?;
    Ok(Some(path))
}

/// The save (backup) or open (restore) dialog for a backup file.
fn choose_file(owner: HWND, save: bool) -> windows::core::Result<Option<String>> {
    unsafe {
        let dialog: IFileDialog = if save {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetFileName(&HSTRING::from("webwrap-android-backup.json"))?;
            dialog.SetTitle(&HSTRING::from(
                "Back up the Android signing key (keep this file private)",
            ))?;
            dialog.cast()?
        } else {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(&HSTRING::from("Restore the Android signing key"))?;
            dialog.cast()?
        };
        let extra = if save {
            FOS_OVERWRITEPROMPT
        } else {
            FOS_FILEMUSTEXIST
        };
        dialog
            .SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | extra)?;
        let (name, pattern) = (HSTRING::from("WebWrap backup"), HSTRING::from("*.json"));
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(pattern.as_ptr()),
        }])?;
        dialog.SetDefaultExtension(&HSTRING::from("json"))?;
        if let Err(error) = dialog.Show(Some(owner)) {
            return if error.code() == ERROR_CANCELLED.to_hresult() {
                Ok(None)
            } else {
                Err(error)
            };
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0 as *const _));
        Ok(Some(path.map_err(|_| windows::core::Error::empty())?))
    }
}

/// The Windows folder picker, opening at the last folder chosen. A sync
/// command, so it runs on the main thread, where the window's COM lives.
#[tauri::command]
fn pick_folder(window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    let owner = window.hwnd().map_err(|error| error.to_string())?;
    let remembered = data_dir().ok().map(|dir| dir.join("last-folder"));
    let start = remembered
        .as_ref()
        .and_then(|file| std::fs::read_to_string(file).ok());
    let picked = pick(owner, start.as_deref()).map_err(|error| error.message())?;
    if let (Some(folder), Some(file)) = (&picked, &remembered) {
        let _ = std::fs::write(file, folder);
    }
    Ok(picked)
}

fn pick(owner: HWND, start: Option<&str>) -> windows::core::Result<Option<String>> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
        )?;
        dialog.SetTitle(&HSTRING::from("Where should the apps go?"))?;
        if let Some(start) = start {
            // A folder that has gone simply leaves the dialog's own default.
            if let Ok(item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None)
            {
                let _ = dialog.SetFolder(&item);
            }
        }
        if let Err(error) = dialog.Show(Some(owner)) {
            return if error.code() == ERROR_CANCELLED.to_hresult() {
                Ok(None)
            } else {
                Err(error)
            };
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0 as *const _));
        Ok(Some(path.map_err(|_| windows::core::Error::empty())?))
    }
}

#[tauri::command]
fn show_in_folder(path: String) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // A Windows path cannot contain a quote, so this cannot break out of it.
    if path.contains('"') {
        return Err("not a file path".into());
    }
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()
        .map(drop)
        .map_err(|error| error.to_string())
}

fn fail(message: &str) -> ! {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            &HSTRING::from("WebWrap Generator"),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(1)
}

fn main() {
    let data = data_dir().unwrap_or_else(|error| fail(&error));
    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            discover,
            pick_folder,
            generate,
            show_in_folder,
            backup_android_key,
            restore_android_key
        ])
        .setup(move |app| {
            let mut builder =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("WebWrap Generator")
                    .inner_size(760.0, 860.0)
                    .data_directory(data.clone())
                    .use_https_scheme(true)
                    // Everything a fetched site supplies is shown in this page,
                    // which can write executables: it never leaves its origin.
                    .on_navigation(|url| url.origin().ascii_serialization() == ORIGIN)
                    .on_new_window(|_, _| NewWindowResponse::Deny);
            // For tests only, as in the runtime: a DevTools port.
            if let Ok(extra) = std::env::var("WEBWRAP_TEST_BROWSER_ARGUMENTS") {
                if !extra.trim().is_empty() {
                    builder = builder
                        .additional_browser_args(&format!("{WRY_BROWSER_ARGS} {}", extra.trim()));
                }
            }
            if let Err(error) = builder.build() {
                fail(&format!(
                    "the generator window could not be opened: {error}"
                ));
            }
            Ok(())
        })
        .run(tauri::generate_context!());
    if let Err(error) = result {
        fail(&format!("the generator could not start: {error}"));
    }
}
