//! One photo to one file at a chosen size, format and colour profile: what an
//! export panel needs (Index's), next to [`crate::optimize`], which applies one
//! batch-wide setting to every file.

use libvips::VipsImage;
use libvips::ops::{self, Angle, Size, ThumbnailBufferOptions, ThumbnailOptions};
use serde::Deserialize;

use crate::encode::{PNG_QUICK, save_image_as};
use crate::error::OptimizerResult;
use crate::raster::{NO_LIMIT, to_profile, to_srgb_if_profiled, vips_err};
use crate::types::ImageFormat;

/// Where the pixels come from.
pub enum Source<'a> {
    /// A file libvips can read: JPEG, PNG, WebP, AVIF, TIFF, GIF…
    File(&'a str),
    /// An encoded image in memory, such as the JPEG preview inside a DNG.
    Bytes(&'a [u8]),
}

/// How big the output is, measured on the upright photo. It never comes out
/// larger than the source.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum Fit {
    Full,
    /// A factor of the source's size: 0.5 is half.
    Scale(f64),
    Width(u32),
    Height(u32),
    /// The long edge, in pixels.
    Edge(u32),
}

/// The colour profile of the output.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    /// Converted to sRGB (and tagged so): what the web and most apps assume.
    #[default]
    Srgb,
    /// Converted to Display P3, a wider gamut, which is embedded.
    P3,
    /// The source's own colours, with its profile embedded.
    Keep,
}

/// One output file's settings.
pub struct Output {
    pub fit: Fit,
    pub format: ImageFormat,
    /// 1–100; 100 is the best the format can do (lossless WebP and PNG).
    pub quality: u8,
    pub profile: Profile,
}

/// Writes `src` to `path` as `out` asks: upright, with no metadata but the
/// colour profile (none for `Keep` of a source without one). The format comes from `out`, whatever `path`'s extension.
///
/// `orientation` (EXIF numbering) is for a source that carries none of its own,
/// like a DNG's preview: 3, 6 and 8 turn it, and any tag in the source is
/// ignored. `None` lets libvips apply the source's own EXIF orientation.
pub fn export(src: &Source, orientation: Option<u32>, out: &Output, path: &str) -> OptimizerResult<()> {
    let (w, h) = fit_box(out.fit, || long_edge(src))?;
    // The box is meant for the upright photo; thumbnail sees it as stored.
    let (w, h) = if matches!(orientation, Some(6 | 8)) { (h, w) } else { (w, h) };
    let image = thumbnail(src, w, h, orientation.is_some())?;
    let angle = match orientation {
        Some(3) => Some(Angle::D180),
        Some(6) => Some(Angle::D90),
        Some(8) => Some(Angle::D270),
        _ => None,
    };
    let image = match angle {
        // rot reads out of order, and thumbnail loads for sequential reads only.
        Some(angle) => VipsImage::image_copy_memory(image)
            .and_then(|whole| ops::rot(&whole, angle))
            .map_err(|_| vips_err("Rotate failed"))?,
        None => image,
    };
    let (image, profile) = match out.profile {
        Profile::Srgb => (to_srgb_if_profiled(image)?, "sRGB"),
        Profile::P3 => (to_profile(&image, "p3")?, "p3"),
        Profile::Keep => (image, ""),
    };
    save_image_as(&image, path, out.format, out.quality, profile, PNG_QUICK)
}

/// The box `thumbnail` fits the upright photo into. Only `Scale` needs the
/// source's size, so only it reads the header first.
fn fit_box(fit: Fit, long_edge: impl FnOnce() -> OptimizerResult<i32>) -> OptimizerResult<(i32, i32)> {
    let px = |n: u32| n.clamp(1, NO_LIMIT as u32) as i32;
    Ok(match fit {
        Fit::Full => (NO_LIMIT, NO_LIMIT),
        Fit::Width(n) => (px(n), NO_LIMIT),
        Fit::Height(n) => (NO_LIMIT, px(n)),
        Fit::Edge(n) => (px(n), px(n)),
        Fit::Scale(f) if f >= 1.0 => (NO_LIMIT, NO_LIMIT),
        Fit::Scale(f) => {
            let n = (long_edge()? as f64 * f).round().max(1.0) as i32;
            (n, n)
        }
    })
}

fn long_edge(src: &Source) -> OptimizerResult<i32> {
    let header = match src {
        Source::File(path) => VipsImage::new_from_file(path),
        Source::Bytes(bytes) => VipsImage::new_from_buffer(bytes, ""),
    }
    .map_err(|_| vips_err("Failed to read the image size"))?;
    Ok(header.get_width().max(header.get_height()))
}

/// Loads and shrinks in one step (shrink-on-load for JPEG), never enlarging.
fn thumbnail(src: &Source, w: i32, h: i32, no_rotate: bool) -> OptimizerResult<VipsImage> {
    match src {
        Source::File(path) => ops::thumbnail_with_opts(
            path,
            w,
            &ThumbnailOptions {
                height: h,
                size: Size::Down,
                no_rotate,
                import_profile: "sRGB".to_string(),
                ..ThumbnailOptions::default()
            },
        ),
        Source::Bytes(bytes) => ops::thumbnail_buffer_with_opts(
            bytes,
            w,
            &ThumbnailBufferOptions {
                height: h,
                size: Size::Down,
                no_rotate,
                import_profile: "sRGB".to_string(),
                ..ThumbnailBufferOptions::default()
            },
        ),
    }
    .map_err(|_| vips_err("Failed to load"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VipsRuntime;
    use std::path::{Path, PathBuf};

    /// libvips may only be initialised once per process and tests run in
    /// parallel threads, so initialise it once and never shut it down.
    fn init_vips() {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| std::mem::forget(VipsRuntime::init()));
    }

    fn unique_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vips-pipeline-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A black `w`×`h` JPEG, as bytes.
    fn jpeg(w: i32, h: i32) -> Vec<u8> {
        ops::jpegsave_buffer(&ops::black(w, h).unwrap()).unwrap()
    }

    fn out(fit: Fit, format: ImageFormat, profile: Profile) -> Output {
        Output { fit, format, quality: 90, profile }
    }

    fn size(path: &Path) -> (i32, i32) {
        let img = VipsImage::new_from_file(path.to_str().unwrap()).unwrap();
        (img.get_width(), img.get_height())
    }

    /// The name of the profile a JPEG is tagged with ("sRGB", or "sP3C" for
    /// libvips' built-in P3), from the UTF-16 description it holds uncompressed.
    fn tag(path: &Path) -> Option<String> {
        let bytes = std::fs::read(path).unwrap();
        let icc = bytes.windows(11).position(|w| w == b"ICC_PROFILE")?;
        let desc = icc + bytes[icc..].windows(4).position(|w| w == b"mluc")? + 28;
        Some(bytes[desc..desc + 8].iter().filter(|&&b| b != 0).map(|&b| b as char).collect())
    }

    /// The average red, green and blue of an image file.
    fn rgb(path: &Path) -> [u8; 3] {
        let img = VipsImage::new_from_file(path.to_str().unwrap()).unwrap();
        [0, 1, 2].map(|b| ops::avg(&ops::extract_band(&img, b).unwrap()).unwrap().round() as u8)
    }

    /// A pure red `w`×`h` JPEG (sRGB, no profile), as bytes.
    fn red(w: i32, h: i32) -> Vec<u8> {
        let black = ops::black_with_opts(w, h, &ops::BlackOptions { bands: 3 }).unwrap();
        let red = VipsImage::new_from_image(&ops::cast(&black, ops::BandFormat::Uchar).unwrap(), &[255.0, 0.0, 0.0]).unwrap();
        ops::jpegsave_buffer_with_opts(&red, &ops::JpegsaveBufferOptions { q: 100, ..Default::default() }).unwrap()
    }

    #[test]
    fn boxes_follow_the_fit() {
        let no_header = || -> OptimizerResult<i32> { panic!("only Scale reads the header") };
        assert_eq!(fit_box(Fit::Width(800), no_header).unwrap(), (800, NO_LIMIT));
        assert_eq!(fit_box(Fit::Height(800), no_header).unwrap(), (NO_LIMIT, 800));
        assert_eq!(fit_box(Fit::Edge(800), no_header).unwrap(), (800, 800));
        assert_eq!(fit_box(Fit::Full, no_header).unwrap(), (NO_LIMIT, NO_LIMIT));
        assert_eq!(fit_box(Fit::Scale(2.0), no_header).unwrap(), (NO_LIMIT, NO_LIMIT));
        assert_eq!(fit_box(Fit::Scale(0.25), || Ok(6000)).unwrap(), (1500, 1500));
    }

    #[test]
    fn scale_halves_and_never_enlarges() {
        init_vips();
        let dir = unique_dir("scale");
        let src = jpeg(64, 48);
        let half = dir.join("half.webp");
        let double = dir.join("double.png");
        export(&Source::Bytes(&src), None, &out(Fit::Scale(0.5), ImageFormat::WebP, Profile::Srgb), half.to_str().unwrap()).unwrap();
        export(&Source::Bytes(&src), None, &out(Fit::Scale(2.0), ImageFormat::Png, Profile::Srgb), double.to_str().unwrap()).unwrap();
        assert_eq!(size(&half), (32, 24));
        assert_eq!(size(&double), (64, 48));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A DNG preview is stored sideways with the turn in the DNG: the width asked
    /// for is the upright photo's, so the box swaps before the turn.
    #[test]
    fn orientation_6_turns_and_fits_the_upright_photo() {
        init_vips();
        let dir = unique_dir("turn");
        let src = jpeg(40, 20); // displays as 20×40
        let path = dir.join("turned.avif");
        export(&Source::Bytes(&src), Some(6), &out(Fit::Width(10), ImageFormat::Avif, Profile::Srgb), path.to_str().unwrap()).unwrap();
        assert_eq!(size(&path), (10, 20));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A camera-sized preview, turned at full size: the turn reads the photo
    /// out of order, which a sequentially loaded image can't serve.
    #[test]
    fn a_full_size_preview_turns_every_way() {
        init_vips();
        let dir = unique_dir("turn-full");
        let src = jpeg(6016, 4016);
        for o in [3, 6, 8] {
            let path = dir.join(format!("turned-{o}.png"));
            export(&Source::Bytes(&src), Some(o), &out(Fit::Full, ImageFormat::Png, Profile::Srgb), path.to_str().unwrap()).unwrap();
            assert_eq!(size(&path), if o == 3 { (6016, 4016) } else { (4016, 6016) });
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// sRGB red is (234, 51, 35) in Display P3: the pixels are converted and
    /// tagged, and sRGB converts them back.
    #[test]
    fn profiles_convert_the_pixels_and_tag_them() {
        init_vips();
        let dir = unique_dir("profiles");
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 4);
        let [p3, srgb, kept] = ["p3.jpg", "srgb.jpg", "kept.jpg"].map(|n| dir.join(n));
        export(&Source::Bytes(&red(16, 12)), None, &out(Fit::Full, ImageFormat::Jpeg, Profile::P3), p3.to_str().unwrap()).unwrap();
        let from_p3 = |profile, to: &PathBuf| {
            export(&Source::File(p3.to_str().unwrap()), None, &out(Fit::Edge(8), ImageFormat::Jpeg, profile), to.to_str().unwrap()).unwrap()
        };
        from_p3(Profile::Srgb, &srgb);
        from_p3(Profile::Keep, &kept);

        assert_eq!(tag(&p3).as_deref(), Some("sP3C"));
        assert!(near(rgb(&p3), [234, 51, 35]), "{:?}", rgb(&p3));
        assert_eq!(tag(&srgb).as_deref(), Some("sRGB"));
        assert!(near(rgb(&srgb), [255, 0, 0]), "{:?}", rgb(&srgb));
        assert_eq!(tag(&kept).as_deref(), Some("sP3C"), "Keep embeds the source's profile");
        assert!(near(rgb(&kept), [234, 51, 35]), "{:?}", rgb(&kept));
        assert_eq!(size(&kept), (8, 6));
        std::fs::remove_dir_all(&dir).ok();
    }
}
