//! Android APKs from the CI-built template (sub-project G, phase G1): edit
//! the template's compiled manifest, swap the icon and the spec asset, copy
//! every other entry raw with its alignment, and sign with v2.

pub mod arsc;
pub mod axml;
pub mod icon;
pub mod sign;
pub mod zip;

use std::io::Cursor;

use axml::{Attr, Event, Value};
use image::ImageFormat;
pub use sign::{sign, Key};
pub use webwrap_spec::Assoc;

/// The template's application ID. Any occurrence in the APK is a real use
/// of the ID, because the runtime's Kotlin namespace differs.
pub const PLACEHOLDER: &str = "app.webwrap.template";
const MANIFEST: &str = "AndroidManifest.xml";
const SPEC: &str = "assets/webwrap-spec.json";
const ANDROID: &str = "http://schemas.android.com/apk/res/android";
const LABEL: u32 = 0x0101_0001;
const NAME: u32 = 0x0101_0003;
const MIME_TYPE: u32 = 0x0101_0026;
const VERSION_CODE: u32 = 0x0101_021b;
const VERSION_NAME: u32 = 0x0101_021c;

pub struct Edit {
    pub application_id: String,
    pub label: String,
    pub version_code: u32,
    pub version_name: String,
    pub associations: Vec<Assoc>,
    /// The 256x256 PNG the Windows outputs get.
    pub icon_png: Vec<u8>,
    pub spec_json: Vec<u8>,
}

/// A Java package name of two or more segments, as Android requires.
fn valid_application_id(id: &str) -> bool {
    id.len() < 128
        && id.split('.').count() >= 2
        && id.split('.').all(|s| {
            s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// The unsigned, aligned APK for one app.
pub fn rewrite(template: &[u8], edit: &Edit) -> Result<Vec<u8>, String> {
    if !valid_application_id(&edit.application_id) {
        return Err(format!(
            "{} is not a valid application ID",
            edit.application_id
        ));
    }
    let mut entries = zip::read(template)?;
    let arsc = entries
        .iter()
        .find(|e| e.name == "resources.arsc")
        .ok_or("the template has no resources.arsc")?;
    let mut table = arsc.content()?;
    let icons = arsc::launcher_icons(&table)?;
    if icons.is_empty() {
        return Err("the template has no launcher icons".into());
    }
    // The template's table carries the placeholder; anything else is drift
    // that would leave it disagreeing with the manifest's package.
    match arsc::package_name(&table)? {
        name if name == PLACEHOLDER => arsc::set_package_name(&mut table, &edit.application_id)?,
        name => {
            return Err(format!(
                "resources.arsc's package is {name}, not {PLACEHOLDER}"
            ))
        }
    }
    let icon = image::load_from_memory_with_format(&edit.icon_png, ImageFormat::Png)
        .map_err(|e| format!("the icon is not a PNG: {e}"))?
        .to_rgba8();
    let (mut manifest, mut spec) = (false, false);
    for e in &mut entries {
        if e.name == MANIFEST {
            let xml = edit_manifest(&e.content()?, edit)?;
            e.put(&xml);
            manifest = true;
        } else if e.name == SPEC {
            e.put(&edit.spec_json);
            spec = true;
        } else if e.name == "resources.arsc" {
            e.put(&table);
        } else if let Some((_, kind)) = icons.iter().find(|(file, _)| *file == e.name) {
            // Each at the template's own size, so resources.arsc still fits.
            let (w, h) = image::load_from_memory(&e.content()?)
                .map_err(|err| format!("{}: {err}", e.name))?
                .to_rgba8()
                .dimensions();
            let mut png = Vec::new();
            icon::render(&icon, kind, w, h)
                .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
                .map_err(|err| err.to_string())?;
            e.put(&png);
        }
    }
    if !manifest || !spec {
        return Err(format!(
            "the template has no {}",
            if manifest { SPEC } else { MANIFEST }
        ));
    }
    zip::write(&entries)
}

/// What an APK says about itself, read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspection {
    pub package: String,
    pub version_code: u32,
    /// The application's label, when it is a literal string.
    pub label: Option<String>,
    /// `assets/webwrap-spec.json`.
    pub spec: Vec<u8>,
    /// The v2 signer's certificate, verified.
    pub certificate: Vec<u8>,
}

/// Read an APK back, its v2 signature verified first. Safe on any bytes:
/// the generator reads APKs it finds in output folders.
pub fn inspect(apk: &[u8]) -> Result<Inspection, String> {
    let certificate = sign::verify(apk)?;
    let entries = zip::read(apk)?;
    let get = |name: &str, max: usize| {
        entries
            .iter()
            .find(|e| e.name == name)
            .ok_or_else(|| format!("the APK has no {name}"))?
            .content_up_to(max)
    };
    let events = axml::decode(&get(MANIFEST, 1 << 20)?)?;
    let value = |tag: &str, res_id: Option<u32>, name: &str| {
        events.iter().find_map(|e| match e {
            Event::Start { name: n, attrs, .. } if n == tag => attrs
                .iter()
                .find(|a| a.res_id == res_id && a.name == name)
                .map(|a| a.value.clone()),
            _ => None,
        })
    };
    let Some(Value::Str(package)) = value("manifest", None, "package") else {
        return Err("the manifest has no package".into());
    };
    let Some(Value::Typed {
        data: version_code, ..
    }) = value("manifest", Some(VERSION_CODE), "versionCode")
    else {
        return Err("the manifest has no version code".into());
    };
    let label = match value("application", Some(LABEL), "label") {
        Some(Value::Str(label)) => Some(label),
        _ => None,
    };
    Ok(Inspection {
        package,
        version_code,
        label,
        spec: get(SPEC, webwrap_spec::MAX_SPEC_BYTES)?,
        certificate,
    })
}

fn android(name: &str, res_id: u32, value: Value) -> Attr {
    Attr {
        ns: Some(ANDROID.into()),
        name: name.into(),
        res_id: Some(res_id),
        raw: None,
        value,
    }
}

fn set(attrs: &mut Vec<Attr>, name: &str, res_id: u32, value: Value) {
    match attrs.iter_mut().find(|a| a.res_id == Some(res_id)) {
        Some(a) => {
            a.value = value;
            a.raw = None;
        }
        None => attrs.push(android(name, res_id, value)),
    }
}

/// `<tag android:name="value"/>` (or another android attribute).
fn leaf(line: u32, tag: &str, attr: Attr) -> [Event; 2] {
    [
        Event::Start {
            line,
            ns: None,
            name: tag.into(),
            attrs: vec![attr],
        },
        Event::End {
            line,
            ns: None,
            name: tag.into(),
        },
    ]
}

/// Android's own MIME type for an extension, which file managers send
/// (`image/x-photoshop` for `.psd`, measured in G4). Never
/// `application/octet-stream`: a filter for it would take every untyped file.
fn android_mime(extension: &str) -> Option<&'static str> {
    let extension = extension.trim_start_matches('.').to_ascii_lowercase();
    include_str!("android-mime.types")
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find_map(|(e, mime)| (e == extension).then_some(mime))
        .filter(|mime| *mime != "application/octet-stream")
}

/// One VIEW/SEND filter for a file association, as MainActivity's child:
/// the association's MIME type, and Android's for its extension if other.
fn intent_filter(line: u32, assoc: &Assoc) -> Vec<Event> {
    let name = |v: &str| android("name", NAME, Value::Str(v.into()));
    let mut events = vec![Event::Start {
        line,
        ns: None,
        name: "intent-filter".into(),
        attrs: Vec::new(),
    }];
    events.extend(leaf(line, "action", name("android.intent.action.VIEW")));
    events.extend(leaf(line, "action", name("android.intent.action.SEND")));
    events.extend(leaf(
        line,
        "category",
        name("android.intent.category.DEFAULT"),
    ));
    let mut mime_types = vec![assoc.mime_type.as_str()];
    mime_types.extend(android_mime(&assoc.extension).filter(|m| *m != assoc.mime_type));
    for mime_type in mime_types {
        events.extend(leaf(
            line,
            "data",
            android("mimeType", MIME_TYPE, Value::Str(mime_type.into())),
        ));
    }
    events.push(Event::End {
        line,
        ns: None,
        name: "intent-filter".into(),
    });
    events
}

/// The manifest edit: the application ID wherever it appears, every label,
/// the version, and the association filters on MainActivity.
pub fn edit_manifest(xml: &[u8], edit: &Edit) -> Result<Vec<u8>, String> {
    let mut events = axml::decode(xml)?;
    let mut main = None;
    for (i, event) in events.iter_mut().enumerate() {
        let Event::Start {
            line, name, attrs, ..
        } = event
        else {
            continue;
        };
        for a in attrs.iter_mut() {
            if let Value::Str(s) = &mut a.value {
                *s = s.replace(PLACEHOLDER, &edit.application_id);
            }
            if let Some(raw) = &mut a.raw {
                *raw = raw.replace(PLACEHOLDER, &edit.application_id);
            }
            if a.res_id == Some(LABEL) {
                a.value = Value::Str(edit.label.clone());
                a.raw = None;
            }
        }
        match name.as_str() {
            "application" => set(attrs, "label", LABEL, Value::Str(edit.label.clone())),
            "manifest" => {
                let code = Value::Typed {
                    data_type: axml::TYPE_INT_DEC,
                    data: edit.version_code,
                };
                set(attrs, "versionCode", VERSION_CODE, code);
                set(
                    attrs,
                    "versionName",
                    VERSION_NAME,
                    Value::Str(edit.version_name.clone()),
                );
            }
            "activity"
                if attrs.iter().any(|a| {
                    a.res_id == Some(NAME)
                        && matches!(&a.value, Value::Str(s) if s.ends_with(".MainActivity"))
                }) =>
            {
                main = Some((i, *line));
            }
            _ => {}
        }
    }
    let (at, line) = main.ok_or("the manifest has no MainActivity")?;
    let filters: Vec<Event> = edit
        .associations
        .iter()
        .flat_map(|a| intent_filter(line, a))
        .collect();
    events.splice(at + 1..at + 1, filters);
    Ok(axml::encode(&events))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CI template's compiled manifest (`aapt2 dump xmltree` in the
    /// android workflow's log shows it).
    const TEMPLATE_MANIFEST: &[u8] = include_bytes!("../tests/fixtures/template-manifest.axml");

    fn edit() -> Edit {
        Edit {
            application_id: "app.webwrap.a0123456789abcdef".into(),
            label: "Photopea".into(),
            version_code: 7,
            version_name: "1.2.3".into(),
            associations: vec![Assoc {
                extension: ".psd".into(),
                mime_type: "image/vnd.adobe.photoshop".into(),
                description: "Photoshop image".into(),
            }],
            icon_png: Vec::new(),
            spec_json: b"{}".to_vec(),
        }
    }

    fn strings(events: &[Event]) -> Vec<String> {
        events
            .iter()
            .flat_map(|e| match e {
                Event::Start { attrs, .. } => attrs
                    .iter()
                    .flat_map(|a| {
                        [
                            a.raw.clone(),
                            if let Value::Str(s) = &a.value {
                                Some(s.clone())
                            } else {
                                None
                            },
                        ]
                    })
                    .flatten()
                    .collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn attr<'a>(events: &'a [Event], tag: &str, res_id: Option<u32>, name: &str) -> Vec<&'a Value> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Start { name: n, attrs, .. } if n == tag => attrs
                    .iter()
                    .find(|a| a.res_id == res_id && a.name == name)
                    .map(|a| &a.value),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn edits_the_template_manifest() {
        let before = axml::decode(TEMPLATE_MANIFEST).unwrap();
        assert!(strings(&before).iter().any(|s| s.contains(PLACEHOLDER)));
        let events = axml::decode(&edit_manifest(TEMPLATE_MANIFEST, &edit()).unwrap()).unwrap();
        let id = "app.webwrap.a0123456789abcdef";
        assert!(strings(&events).iter().all(|s| !s.contains(PLACEHOLDER)));
        assert_eq!(
            attr(&events, "manifest", None, "package"),
            [&Value::Str(id.into())]
        );
        for authority in [".fileprovider", ".androidx-startup"] {
            let want = Value::Str(format!("{id}{authority}"));
            assert!(attr(&events, "provider", Some(0x0101_0018), "authorities").contains(&&want));
        }
        let label = Value::Str("Photopea".into());
        assert_eq!(attr(&events, "application", Some(LABEL), "label"), [&label]);
        assert_eq!(attr(&events, "activity", Some(LABEL), "label"), [&label]);
        assert_eq!(
            attr(&events, "manifest", Some(VERSION_CODE), "versionCode"),
            [&Value::Typed {
                data_type: axml::TYPE_INT_DEC,
                data: 7
            }]
        );
        assert_eq!(
            attr(&events, "manifest", Some(VERSION_NAME), "versionName"),
            [&Value::Str("1.2.3".into())]
        );
        assert_eq!(
            attr(&events, "data", Some(MIME_TYPE), "mimeType"),
            [
                &Value::Str("image/vnd.adobe.photoshop".into()),
                &Value::Str("image/x-photoshop".into())
            ]
        );
        // The new filter is MainActivity's first child; the launcher filter stays.
        let main = events
            .iter()
            .position(|e| matches!(e, Event::Start { name, .. } if name == "activity"))
            .unwrap();
        assert!(matches!(&events[main + 1], Event::Start { name, .. } if name == "intent-filter"));
        let actions = attr(&events, "action", Some(NAME), "name");
        for want in [
            "android.intent.action.VIEW",
            "android.intent.action.SEND",
            "android.intent.action.MAIN",
        ] {
            assert!(actions.contains(&&Value::Str(want.into())), "{want}");
        }
        // Every element and its other attributes survive.
        assert_eq!(events.len(), before.len() + 12);
    }

    #[test]
    fn refuses_a_bad_application_id() {
        for id in ["app", "app.1x", "app.web-wrap", "app..x", ""] {
            assert!(!valid_application_id(id), "{id}");
        }
        assert!(valid_application_id("app.webwrap.a0123456789abcdef"));
    }

    #[test]
    fn knows_android_mime_types() {
        assert_eq!(android_mime(".PSD"), Some("image/x-photoshop"));
        assert_eq!(android_mime("png"), Some("image/png"));
        assert_eq!(android_mime(".excalidraw"), None);
        assert_eq!(android_mime(".bin"), None);
    }

    /// The real template, when CI (or a local run) points at it:
    /// WEBWRAP_TEMPLATE_APK=path/to/template.apk cargo test -p webwrap-apk.
    #[test]
    fn rewrites_the_real_template() {
        let Ok(path) = std::env::var("WEBWRAP_TEMPLATE_APK") else {
            eprintln!("WEBWRAP_TEMPLATE_APK is not set; skipping the real template");
            return;
        };
        let template = std::fs::read(path).unwrap();
        let mut icon = Vec::new();
        image::RgbaImage::from_pixel(256, 256, image::Rgba([200, 30, 30, 255]))
            .write_to(&mut Cursor::new(&mut icon), ImageFormat::Png)
            .unwrap();
        let edit = Edit {
            icon_png: icon.clone(),
            ..edit()
        };
        let key = Key::generate().unwrap();
        let apk = sign(&rewrite(&template, &edit).unwrap(), &key).unwrap();

        let before = zip::read(&template).unwrap();
        let after = zip::read(&apk).unwrap();
        assert_eq!(
            before.iter().map(|e| &e.name).collect::<Vec<_>>(),
            after.iter().map(|e| &e.name).collect::<Vec<_>>()
        );
        let utf16: Vec<u8> = PLACEHOLDER
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for e in &after {
            let content = e.content().unwrap();
            for needle in [PLACEHOLDER.as_bytes(), &utf16] {
                assert!(
                    !content.windows(needle.len()).any(|w| w == needle),
                    "{} still has the placeholder",
                    e.name
                );
            }
        }
        for (name, at) in zip::data_offsets(&apk) {
            let e = after.iter().find(|e| e.name == name).unwrap();
            assert_eq!(at % zip::alignment(e), 0, "{name}");
        }
        let table = after
            .iter()
            .find(|e| e.name == "resources.arsc")
            .unwrap()
            .content()
            .unwrap();
        assert_eq!(arsc::package_name(&table).unwrap(), edit.application_id);
        let icons = arsc::launcher_icons(&table).unwrap();
        assert!(!icons.is_empty());
        for (name, _) in &icons {
            let old = before
                .iter()
                .find(|e| &e.name == name)
                .unwrap()
                .content()
                .unwrap();
            let new = after
                .iter()
                .find(|e| &e.name == name)
                .unwrap()
                .content()
                .unwrap();
            let (old, new) = (
                image::load_from_memory(&old).unwrap(),
                image::load_from_memory(&new).unwrap(),
            );
            assert_eq!(
                (old.width(), old.height()),
                (new.width(), new.height()),
                "{name}"
            );
            assert_eq!(
                new.to_rgba8()
                    .get_pixel(new.width() / 2, new.height() / 2)
                    .0,
                [200, 30, 30, 255]
            );
        }
        let report = inspect(&apk).unwrap();
        assert_eq!(report.package, edit.application_id);
        assert_eq!(report.version_code, 7);
        assert_eq!(report.label.as_deref(), Some("Photopea"));
        assert_eq!(report.spec, b"{}");
        assert_eq!(report.certificate, key.certificate());
        let v2 = sign::read_v2(&apk);
        assert_eq!(v2.digests[0].1, sign::recompute_digest(&apk, v2.block_at));
        eprintln!(
            "template {} bytes, {} launcher icons: {icons:?}",
            template.len(),
            icons.len()
        );
    }
}
