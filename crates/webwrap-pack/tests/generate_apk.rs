//! `<slug>.apk` from the real template (G3): gates 1 (APK half), 3, 9, 10.
//! Needs WEBWRAP_APK_TEMPLATE; skips without it (the android workflow sets
//! it; the Windows runners have no template APK).

mod common;

use std::path::Path;

use common::{png, snapshot, temp_dir};
use webwrap_apk::{inspect, Key};
use webwrap_pack::{
    apk_floor, generate, Android, AndroidState, AppInput, Generated, PackError, Replaced,
};
use webwrap_spec::{android_application_id, Adapter, Assoc};

fn template() -> Option<Vec<u8>> {
    let path = std::env::var_os("WEBWRAP_APK_TEMPLATE")?;
    Some(std::fs::read(path).expect("WEBWRAP_APK_TEMPLATE is readable"))
}

fn input(url: &str, name: &str) -> AppInput {
    AppInput {
        url: url.into(),
        display_name: name.into(),
        slug: None,
        adapter: Adapter::None,
        file_associations: vec![Assoc {
            extension: ".psd".into(),
            mime_type: "image/vnd.adobe.photoshop".into(),
            description: "Photoshop image".into(),
        }],
    }
}

struct Bench {
    template: Vec<u8>,
    key: Key,
    state: AndroidState,
    state_path: std::path::PathBuf,
    dir: std::path::PathBuf,
}

impl Bench {
    fn new(template: Vec<u8>) -> Bench {
        let root = temp_dir("apk");
        let key = Key::generate().unwrap();
        let state_path = root.join("state.json");
        let state = AndroidState::create(&state_path, key.save()).unwrap();
        let dir = root.join("out");
        std::fs::create_dir(&dir).unwrap();
        Bench {
            template,
            key,
            state,
            state_path,
            dir,
        }
    }

    fn generate(&mut self, input: &AppInput) -> Result<Generated, PackError> {
        let android = Android {
            template: &self.template,
            key: &self.key,
            state: &mut self.state,
        };
        generate(
            input,
            &png(256, [30, 120, 220, 255]),
            &self.dir,
            None,
            Some(android),
        )
    }
}

fn report(path: &Path) -> webwrap_apk::Inspection {
    inspect(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn apks_are_single_files_that_update_and_never_touch_foreign_files() {
    let Some(template) = template() else {
        eprintln!("WEBWRAP_APK_TEMPLATE is not set; skipping");
        return;
    };
    let mut bench = Bench::new(template);
    let example = input("example.com", "Example");

    // Gate 1 (APK half) and gate 9: one file, with the right identity.
    let first = bench.generate(&example).unwrap();
    assert!(first.outputs.is_empty());
    let apk = first.apk.unwrap();
    assert_eq!(apk.path, bench.dir.join("example.apk"));
    assert_eq!((apk.replaced, apk.version_code), (Replaced::None, 1));
    assert_eq!(
        snapshot(&bench.dir).into_keys().collect::<Vec<_>>(),
        ["example.apk"]
    );
    let id = android_application_id(&first.app_id);
    let r = report(&apk.path);
    assert_eq!(
        (r.package.as_str(), r.version_code, r.label.as_deref()),
        (id.as_str(), 1, Some("Example"))
    );
    assert_eq!(r.certificate, bench.key.certificate());

    // Gate 3: regenerating updates it, with a higher version code.
    let again = bench.generate(&example).unwrap().apk.unwrap();
    assert_eq!((again.replaced, again.version_code), (Replaced::SameApp, 2));
    assert_eq!(report(&again.path).version_code, 2);

    // Another website with the same file name replaces it (pack's rule).
    let other = bench
        .generate(&input("example.com/other", "Other"))
        .unwrap();
    assert_eq!(other.apk.unwrap().replaced, Replaced::OtherApp);

    // A file the generator did not make is refused, untouched, and no
    // version code is spent on it.
    let foreign = bench.dir.join("example.apk");
    std::fs::write(&foreign, b"not an apk").unwrap();
    let before = snapshot(&bench.dir);
    let floor = bench.state.floor(&first.app_id);
    assert!(matches!(
        bench.generate(&example),
        Err(PackError::Foreign(_))
    ));
    assert_eq!(snapshot(&bench.dir), before);
    assert_eq!(bench.state.floor(&first.app_id), floor);
}

#[test]
fn after_a_restore_the_latest_apk_gives_the_floor() {
    let Some(template) = template() else {
        eprintln!("WEBWRAP_APK_TEMPLATE is not set; skipping");
        return;
    };
    let mut bench = Bench::new(template);
    let example = input("example.com", "Example");
    let app_id = bench.generate(&example).unwrap().app_id;
    let backup = bench.state.backup(&bench.key.save());
    for _ in 0..2 {
        bench.generate(&example).unwrap(); // built after the backup: now at 3
    }

    bench.state = AndroidState::restore(&bench.state_path, &backup, |k| Ok(k.to_vec())).unwrap();
    let before = snapshot(&bench.dir);
    assert!(matches!(
        bench.generate(&example),
        Err(PackError::UnverifiedFloor { .. })
    ));
    assert_eq!(
        snapshot(&bench.dir),
        before,
        "an unverified floor writes nothing"
    );

    let apk = bench.dir.join("example.apk");
    assert_eq!(
        apk_floor(&apk, &Key::generate().unwrap(), &app_id),
        None,
        "another key's APK says nothing"
    );
    assert_eq!(
        apk_floor(&apk, &bench.key, "0000000000000000"),
        None,
        "another app's APK says nothing"
    );
    let floor = apk_floor(&apk, &bench.key, &app_id).unwrap();
    assert_eq!(floor, 3);
    bench.state.verify_floor(&app_id, floor).unwrap();
    assert_eq!(
        bench.generate(&example).unwrap().apk.unwrap().version_code,
        4
    );
}
