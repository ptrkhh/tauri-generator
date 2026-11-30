//! The generator's Android state (G3): its signing key and one version-code
//! counter per app identity.
//!
//! Both live in one file, so every change, a restore included, is a single
//! atomic rename. Codes are reserved durably before signing and never
//! reused, so an interrupted build leaves a harmless gap (gate 10). A
//! backup may be stale, so after a restore every app's floor is unverified,
//! apps the backup never saw included, and reserving for one waits until
//! its floor is verified from its APK or from the user (base design,
//! "Signing-key lifecycle").

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use webwrap_apk::Key;

use crate::PackError;

/// Android's highest version code.
pub const MAX_VERSION_CODE: u32 = 2_100_000_000;
const BACKUP_FORMAT: &str = "webwrap-android-backup-1";

/// The highest code reserved for an app, and whether that is known to be at
/// least the installed app's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Floor {
    pub last: u32,
    pub verified: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StateFile {
    /// Hex of the key as the caller stores it (the generator seals it).
    key: String,
    versions: BTreeMap<String, Floor>,
    /// From a backup: an app it does not list may still have been built
    /// after it, so that app's floor is unverified too.
    #[serde(default)]
    restored: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BackupFile {
    format: String,
    /// Hex of `Key::save()`: the backup must restore on another machine.
    key: String,
    versions: BTreeMap<String, Floor>,
}

pub struct AndroidState {
    path: PathBuf,
    /// The stored key, as the caller sealed it.
    pub sealed_key: Vec<u8>,
    versions: BTreeMap<String, Floor>,
    restored: bool,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

fn damaged(path: &Path, reason: impl ToString) -> PackError {
    PackError::Io {
        path: path.to_path_buf(),
        action: "read",
        error: io::Error::new(io::ErrorKind::InvalidData, reason.to_string()),
    }
}

/// Write through a synced temporary file of its own, so the file is always
/// either the old state or the new one. Without `replace`, an existing file
/// is never replaced: a hard link, not a rename, puts the new one in place.
fn write_durably(path: &Path, bytes: &[u8], replace: bool) -> Result<(), PackError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let io_error = |action| {
        move |error| PackError::Io {
            path: path.to_path_buf(),
            action,
            error,
        }
    };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(io_error("create the folder of"))?;
    }
    let temp = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = fs::File::create(&temp)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .map_err(io_error("write"))
        .and_then(|()| {
            // ponytail: the folder itself is not synced (std has no portable
            // way on Windows); NTFS journals the rename. Add FlushFileBuffers
            // on the directory handle if a crash ever loses one.
            if replace {
                fs::rename(&temp, path).map_err(io_error("replace"))
            } else {
                fs::hard_link(&temp, path).map_err(io_error("create"))
            }
        });
    let _ = fs::remove_file(&temp);
    result
}

impl AndroidState {
    /// The state at `path`, or `None` before the first APK.
    pub fn open(path: &Path) -> Result<Option<AndroidState>, PackError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(PackError::Io {
                    path: path.to_path_buf(),
                    action: "read",
                    error,
                })
            }
        };
        let file: StateFile = serde_json::from_slice(&bytes).map_err(|e| damaged(path, e))?;
        let sealed_key = unhex(&file.key).ok_or_else(|| damaged(path, "the key is not hex"))?;
        Ok(Some(AndroidState {
            path: path.to_path_buf(),
            sealed_key,
            versions: file.versions,
            restored: file.restored,
        }))
    }

    /// The first state, holding a new key. Never replaces an existing one,
    /// not even one another process writes at the same moment: losing the
    /// key would make every installed app impossible to update.
    pub fn create(path: &Path, sealed_key: Vec<u8>) -> Result<AndroidState, PackError> {
        let state = AndroidState {
            path: path.to_path_buf(),
            sealed_key,
            versions: BTreeMap::new(),
            restored: false,
        };
        write_durably(path, &state.to_bytes(), false).map_err(|error| match error {
            PackError::Io { error, .. } if error.kind() == io::ErrorKind::AlreadyExists => {
                damaged(path, "a signing key already exists")
            }
            other => other,
        })?;
        Ok(state)
    }

    fn to_bytes(&self) -> Vec<u8> {
        let file = StateFile {
            key: hex(&self.sealed_key),
            versions: self.versions.clone(),
            restored: self.restored,
        };
        serde_json::to_vec_pretty(&file).expect("serializes")
    }

    fn save(&self) -> Result<(), PackError> {
        write_durably(&self.path, &self.to_bytes(), true)
    }

    pub fn floor(&self, app_id: &str) -> Option<Floor> {
        self.versions.get(app_id).copied()
    }

    /// Whether the app's installed version must be verified before its next
    /// APK: its floor came from a backup, or a backup never listed it.
    pub fn needs_floor(&self, app_id: &str) -> bool {
        match self.floor(app_id) {
            Some(floor) => !floor.verified,
            None => self.restored,
        }
    }

    /// Reserve the app's next version code, durably, before it is used.
    pub fn reserve(&mut self, app_id: &str) -> Result<u32, PackError> {
        if self.needs_floor(app_id) {
            return Err(PackError::UnverifiedFloor {
                app_id: app_id.into(),
            });
        }
        let last = self.floor(app_id).map_or(0, |floor| floor.last);
        let next = last
            .checked_add(1)
            .filter(|&code| code <= MAX_VERSION_CODE)
            .ok_or_else(|| PackError::Input {
                field: "version code",
                reason: format!("app {app_id} has used every Android version code"),
            })?;
        self.versions.insert(
            app_id.into(),
            Floor {
                last: next,
                verified: true,
            },
        );
        self.save()?;
        Ok(next)
    }

    /// The installed app, or the latest APK, has `installed` (0: none is
    /// installed): later codes continue above it, and above anything
    /// reserved already.
    pub fn verify_floor(&mut self, app_id: &str, installed: u32) -> Result<(), PackError> {
        if installed >= MAX_VERSION_CODE {
            return Err(PackError::Input {
                field: "version code",
                reason: format!("{installed} is not below Android's limit, {MAX_VERSION_CODE}"),
            });
        }
        let last = self.floor(app_id).map_or(0, |f| f.last).max(installed);
        self.versions.insert(
            app_id.into(),
            Floor {
                last,
                verified: true,
            },
        );
        self.save()
    }

    /// A backup of the key and the version state. `key` is `Key::save()`,
    /// unsealed, because the backup must restore on another machine.
    pub fn backup(&self, key: &[u8]) -> Vec<u8> {
        let file = BackupFile {
            format: BACKUP_FORMAT.into(),
            key: hex(key),
            versions: self.versions.clone(),
        };
        serde_json::to_vec_pretty(&file).expect("serializes")
    }

    /// Replace the state at `path` with a backup, in one rename. Every
    /// app's floor becomes unverified, listed or not: the backup may be
    /// stale. The replaced state is first kept beside it, as
    /// `state.before-restore-<unix seconds>.json`, so a mistaken restore
    /// loses no key. `seal` turns the backup's key into what is stored.
    pub fn restore(
        path: &Path,
        backup: &[u8],
        seal: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>,
    ) -> Result<AndroidState, PackError> {
        let bad = |reason: String| PackError::Input {
            field: "backup",
            reason,
        };
        let file: BackupFile = serde_json::from_slice(backup)
            .map_err(|e| bad(format!("not a WebWrap Android backup: {e}")))?;
        if file.format != BACKUP_FORMAT {
            return Err(bad(format!("unknown backup format {}", file.format)));
        }
        let key = unhex(&file.key).ok_or_else(|| bad("its key is damaged".into()))?;
        Key::load(&key).map_err(|e| bad(format!("its key is damaged: {e}")))?;
        let mut versions = file.versions;
        for floor in versions.values_mut() {
            floor.verified = false;
        }
        let state = AndroidState {
            path: path.to_path_buf(),
            sealed_key: seal(&key).map_err(bad)?,
            versions,
            restored: true,
        };
        if path.exists() {
            let seconds = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let kept = path.with_file_name(format!("state.before-restore-{seconds}.json"));
            fs::copy(path, &kept).map_err(|error| PackError::Io {
                path: kept,
                action: "keep a copy of the current state as",
                error,
            })?;
        }
        state.save()?;
        Ok(state)
    }
}
