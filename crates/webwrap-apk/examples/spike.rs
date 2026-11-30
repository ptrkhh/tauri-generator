//! The android workflow's test apps: the template rewritten for made-up
//! sites and signed, for the static and emulator checks (G1, G2).
//!
//! Usage: cargo run -p webwrap-apk --example spike -- <template.apk> <out-dir>
//!
//! Writes:
//! - a.apk (example.com, version 1), a2.apk (version 2), a-otherkey.apk
//!   (version 3, a second key), b.apk (example.org);
//! - c.apk, whose spec has an http launchUrl, which the runtime refuses;
//! - d.apk, A's spec in a package of its own, which the runtime refuses.
//!
//! Prints PKG_A, PKG_B, PKG_C and PKG_D lines for `$GITHUB_ENV`.

use std::io::Cursor;
use std::path::Path;

use webwrap_apk::{rewrite, sign, Assoc, Edit, Key};
use webwrap_pack::{build_spec, AppInput};
use webwrap_spec::{android_application_id, Adapter};

fn icon(rgb: [u8; 3]) -> Vec<u8> {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(256, 256, image::Rgba([rgb[0], rgb[1], rgb[2], 255]))
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encoding a PNG in memory");
    png
}

/// The edit for a real site, with a spec from the generator's build_spec.
fn site(
    url: &str,
    label: &str,
    rgb: [u8; 3],
    assoc: (&str, &str),
    version_code: u32,
) -> Result<Edit, String> {
    let (extension, mime_type) = assoc;
    let associations = vec![Assoc {
        extension: extension.into(),
        mime_type: mime_type.into(),
        description: format!("{extension} file"),
    }];
    let (spec, spec_json) = build_spec(&AppInput {
        url: url.into(),
        display_name: label.into(),
        slug: None,
        adapter: Adapter::None,
        file_associations: associations.clone(),
    })
    .map_err(|e| format!("{e:?}"))?;
    Ok(Edit {
        application_id: android_application_id(&spec.app_id),
        label: label.into(),
        version_code,
        version_name: version_code.to_string(),
        associations,
        icon_png: icon(rgb),
        spec_json,
    })
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let [_, template, out] = &args[..] else {
        return Err("usage: spike <template.apk> <out-dir>".into());
    };
    let template = std::fs::read(template).map_err(|e| format!("{template}: {e}"))?;
    let out = Path::new(out);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let write = |name: &str, bytes: &[u8]| {
        std::fs::write(out.join(name), bytes).map_err(|e| format!("{name}: {e}"))
    };

    let a = |code| {
        site(
            "https://example.com/",
            "Example A",
            [30, 120, 220],
            (".psd", "image/vnd.adobe.photoshop"),
            code,
        )
    };
    let b = site(
        "https://example.org/",
        "Example B",
        [220, 90, 30],
        (".md", "text/markdown"),
        1,
    )?;
    // c: an http launchUrl, which build_spec refuses, so the JSON is written by hand.
    let c = Edit {
        application_id: "app.webwrap.ac0ffee00c0ffee00".into(),
        label: "Example C".into(),
        spec_json: String::from_utf8(b.spec_json.clone())
            .expect("the spec is UTF-8")
            .replace("https://example.org", "http://example.org")
            .into_bytes(),
        ..site(
            "https://example.org/",
            "Example C",
            [90, 90, 90],
            (".md", "text/markdown"),
            1,
        )?
    };
    // d: A's spec in another package.
    let d = Edit {
        application_id: "app.webwrap.ad00d00d00d00d00d".into(),
        label: "Example D".into(),
        ..a(1)?
    };

    // Key A goes through save and load, as the generator's persisted key will.
    write("key-a.bin", &Key::generate()?.save())?;
    let key = Key::load(&std::fs::read(out.join("key-a.bin")).map_err(|e| e.to_string())?)?;
    let other = Key::generate()?;

    let builds = [
        ("a.apk", a(1)?, &key),
        ("a2.apk", a(2)?, &key),
        ("a-otherkey.apk", a(3)?, &other),
        ("b.apk", b, &key),
        ("c.apk", c, &key),
        ("d.apk", d, &key),
    ];
    for (name, edit, key) in &builds {
        write(name, &sign(&rewrite(&template, edit)?, key)?)?;
    }
    for (var, build) in [("PKG_A", 0), ("PKG_B", 3), ("PKG_C", 4), ("PKG_D", 5)] {
        println!("{var}={}", builds[build].1.application_id);
    }
    Ok(())
}
