//! G1 spike: rewrite the template for two made-up sites and sign them, for
//! the android workflow's static and emulator checks.
//!
//! Usage: webwrap-apk-spike <template.apk> <out-dir>
//!
//! Writes a.apk (site A, version 1), a2.apk (A, version 2), b.apk (site B)
//! and a-otherkey.apk (A, version 3, a second key). Prints PKG_A=... and
//! PKG_B=... for `$GITHUB_ENV`.

use std::io::Cursor;
use std::path::Path;

use webwrap_apk::{rewrite, sign, Assoc, Edit, Key};
use webwrap_spec::{android_application_id, app_identity, canonicalize_url};

struct Site {
    url: &'static str,
    label: &'static str,
    rgb: [u8; 3],
    assoc: (&'static str, &'static str),
}

fn icon(rgb: [u8; 3]) -> Vec<u8> {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(256, 256, image::Rgba([rgb[0], rgb[1], rgb[2], 255]))
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encoding a PNG in memory");
    png
}

fn edit(site: &Site, version_code: u32) -> Result<Edit, String> {
    let url = canonicalize_url(site.url).map_err(|e| e.to_string())?;
    let (extension, mime_type) = site.assoc;
    Ok(Edit {
        application_id: android_application_id(&app_identity(&url)),
        label: site.label.into(),
        version_code,
        version_name: format!("0.1.{version_code}"),
        associations: vec![Assoc {
            extension: extension.into(),
            mime_type: mime_type.into(),
            description: String::new(),
        }],
        icon_png: icon(site.rgb),
        spec_json: format!(r#"{{"launchUrl":"{url}","displayName":"{}"}}"#, site.label)
            .into_bytes(),
    })
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let [_, template, out] = &args[..] else {
        return Err("usage: webwrap-apk-spike <template.apk> <out-dir>".into());
    };
    let template = std::fs::read(template).map_err(|e| format!("{template}: {e}"))?;
    let out = Path::new(out);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let write = |name: &str, bytes: &[u8]| {
        std::fs::write(out.join(name), bytes).map_err(|e| format!("{name}: {e}"))
    };

    let a = Site {
        url: "https://www.photopea.com/",
        label: "Photopea",
        rgb: [30, 120, 220],
        assoc: ("psd", "image/vnd.adobe.photoshop"),
    };
    let b = Site {
        url: "https://vscode.dev/",
        label: "VS Code",
        rgb: [220, 90, 30],
        assoc: ("md", "text/markdown"),
    };

    // Key A goes through save and load, as the generator's persisted key will.
    write("key-a.bin", &Key::generate()?.save())?;
    let key = Key::load(&std::fs::read(out.join("key-a.bin")).map_err(|e| e.to_string())?)?;
    let other = Key::generate()?;

    let builds = [
        ("a.apk", &a, 1, &key),
        ("a2.apk", &a, 2, &key),
        ("b.apk", &b, 1, &key),
        ("a-otherkey.apk", &a, 3, &other),
    ];
    for (name, site, version, key) in builds {
        write(
            name,
            &sign(&rewrite(&template, &edit(site, version)?)?, key)?,
        )?;
    }
    println!("PKG_A={}", edit(&a, 1)?.application_id);
    println!("PKG_B={}", edit(&b, 1)?.application_id);
    Ok(())
}
