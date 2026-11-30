//! Version codes and the signing key's state (G3, gate 10).

mod common;

use common::temp_dir;
use webwrap_apk::Key;
use webwrap_pack::{AndroidState, Floor, PackError, MAX_VERSION_CODE};

const A: &str = "0f115db062b7c0dd";
const B: &str = "8198d1bac40a1033";

fn state() -> (std::path::PathBuf, AndroidState) {
    let path = temp_dir("android").join("android").join("state.json");
    let state = AndroidState::create(&path, b"sealed key".to_vec()).unwrap();
    (path, state)
}

#[test]
fn codes_count_up_per_app_and_survive_reopening() {
    let (path, mut state) = state();
    assert_eq!(state.reserve(A).unwrap(), 1);
    assert_eq!(state.reserve(A).unwrap(), 2);
    assert_eq!(state.reserve(B).unwrap(), 1);
    let mut again = AndroidState::open(&path).unwrap().unwrap();
    assert_eq!(again.sealed_key, b"sealed key");
    assert_eq!(again.reserve(A).unwrap(), 3);
}

#[test]
fn an_interrupted_build_never_reuses_its_code() {
    let (path, mut state) = state();
    let used = state.reserve(A).unwrap();
    // The build dies after reserving: nothing else is written.
    drop(state);
    let mut after = AndroidState::open(&path).unwrap().unwrap();
    assert!(after.reserve(A).unwrap() > used);
}

#[test]
fn no_temporary_files_are_left() {
    let (path, mut state) = state();
    state.reserve(A).unwrap();
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["state.json"]);
}

#[test]
fn the_first_state_is_never_replaced() {
    let (path, _) = state();
    assert!(AndroidState::create(&path, b"another key".to_vec()).is_err());
    assert_eq!(
        AndroidState::open(&path).unwrap().unwrap().sealed_key,
        b"sealed key"
    );
    let missing = temp_dir("android-none").join("state.json");
    assert!(AndroidState::open(&missing).unwrap().is_none());
}

#[test]
fn a_restore_blocks_each_app_until_its_floor_is_verified() {
    let (path, mut state) = state();
    for _ in 0..4 {
        state.reserve(A).unwrap();
    }
    let key = Key::generate().unwrap();
    let backup = state.backup(&key.save());

    let mut restored =
        AndroidState::restore(&path, &backup, |k| Ok([b"sealed:", k].concat())).unwrap();
    assert_eq!(restored.sealed_key, [b"sealed:", &key.save()[..]].concat());
    assert_eq!(
        restored.floor(A),
        Some(Floor {
            last: 4,
            verified: false
        })
    );
    assert!(matches!(
        restored.reserve(A),
        Err(PackError::UnverifiedFloor { .. })
    ));
    // An app the backup never saw may have been built after it: it waits too.
    assert!(matches!(
        restored.reserve(B),
        Err(PackError::UnverifiedFloor { .. })
    ));
    assert!(restored.needs_floor(B));
    restored.verify_floor(B, 0).unwrap(); // not installed anywhere
    assert_eq!(restored.reserve(B).unwrap(), 1);

    // The installed app turns out to be at 9 (built after the backup).
    restored.verify_floor(A, 9).unwrap();
    assert_eq!(restored.reserve(A).unwrap(), 10);
    // A floor below what was reserved keeps the higher number.
    restored.verify_floor(A, 2).unwrap();
    assert_eq!(restored.reserve(A).unwrap(), 11);

    // All of it is on disk, the restored flag included, and the state the
    // restore replaced was kept beside it.
    let reopened = AndroidState::open(&path).unwrap().unwrap();
    assert!(reopened.needs_floor("0000000000000000"));
    let kept: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("state.before-restore-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        reopened.floor(A),
        Some(Floor {
            last: 11,
            verified: true
        })
    );
}

#[test]
fn a_bad_backup_changes_nothing() {
    let (path, mut state) = state();
    state.reserve(A).unwrap();
    let before = std::fs::read(&path).unwrap();
    let good = state.backup(&Key::generate().unwrap().save());
    let wrong_key = String::from_utf8(good.clone())
        .unwrap()
        .replace("\"key\": \"30", "\"key\": \"31");
    for backup in [b"not json".to_vec(), b"{}".to_vec(), wrong_key.into_bytes()] {
        assert!(matches!(
            AndroidState::restore(&path, &backup, |k| Ok(k.to_vec())),
            Err(PackError::Input {
                field: "backup",
                ..
            })
        ));
    }
    assert!(AndroidState::restore(&path, &good, |_| Err("no DPAPI".into())).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn codes_stop_at_androids_limit() {
    let (_, mut state) = state();
    assert!(state.verify_floor(A, MAX_VERSION_CODE).is_err());
    state.verify_floor(A, MAX_VERSION_CODE - 1).unwrap();
    assert_eq!(state.reserve(A).unwrap(), MAX_VERSION_CODE);
    assert!(state.reserve(A).is_err());
}
