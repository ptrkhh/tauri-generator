//! Launcher icons from the app's 256x256 PNG, the way `tauri icon` makes
//! them (spec, "How the rewrite works", step 2).

use image::imageops::{overlay, resize, FilterType};
use image::RgbaImage;

/// The launcher icon `kind` (`ic_launcher`, `ic_launcher_round` or
/// `ic_launcher_foreground`) at `w` x `h`.
pub fn render(icon: &RgbaImage, kind: &str, w: u32, h: u32) -> RgbaImage {
    match kind {
        // The adaptive icon's foreground: centred in the 66/108 safe zone,
        // so the launcher's mask (API 26+) never crops it.
        "ic_launcher_foreground" => {
            let (iw, ih) = (w * 66 / 108, h * 66 / 108);
            let mut out = RgbaImage::new(w, h);
            let x = i64::from((w - iw) / 2);
            let y = i64::from((h - ih) / 2);
            overlay(&mut out, &resize(icon, iw, ih, FilterType::Lanczos3), x, y);
            out
        }
        // Masked to a circle, with a one-pixel soft edge.
        "ic_launcher_round" => {
            let mut out = resize(icon, w, h, FilterType::Lanczos3);
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
            let r = w.min(h) as f32 / 2.0;
            for (x, y, p) in out.enumerate_pixels_mut() {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                p[3] = (f32::from(p[3]) * (r - d + 0.5).clamp(0.0, 1.0)).round() as u8;
            }
            out
        }
        _ => resize(icon, w, h, FilterType::Lanczos3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [200, 30, 30, 255];

    fn icon() -> RgbaImage {
        RgbaImage::from_pixel(256, 256, image::Rgba(RED))
    }

    #[test]
    fn square_fills_the_whole_icon() {
        let out = render(&icon(), "ic_launcher", 48, 48);
        assert_eq!(out.dimensions(), (48, 48));
        assert_eq!(out.get_pixel(0, 0).0, RED);
    }

    #[test]
    fn round_is_transparent_outside_the_circle() {
        let out = render(&icon(), "ic_launcher_round", 96, 96);
        assert_eq!(out.get_pixel(0, 0)[3], 0);
        assert_eq!(out.get_pixel(95, 95)[3], 0);
        assert_eq!(out.get_pixel(48, 48).0, RED);
        assert_eq!(out.get_pixel(48, 1)[3], 255, "the circle touches the edge");
    }

    #[test]
    fn foreground_stays_inside_the_safe_zone() {
        let (w, h) = (432, 432); // xxxhdpi: 108 dp at 4x
        let out = render(&icon(), "ic_launcher_foreground", w, h);
        let zone = w * 66 / 108;
        let start = (w - zone) / 2;
        for (x, y, p) in out.enumerate_pixels() {
            let inside = (start..start + zone).contains(&x) && (start..start + zone).contains(&y);
            assert_eq!(p[3] > 0, inside, "({x}, {y})");
        }
    }
}
