//! Settings types: formats, resize and the batch-wide settings of Image Optimizer.

use serde::Deserialize;
use std::path::Path;

use crate::error::{OptimizerError, OptimizerResult};

/// Image formats the app can read. SVG is optimized without re-encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Jpeg,
    Png,
    WebP,
    Avif,
    Svg,
}

impl ImageFormat {
    /// Format for a file extension, case-insensitive (`jpg` and `jpeg` are both JPEG).
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_lowercase().as_str() {
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            "webp" => Some(Self::WebP),
            "avif" => Some(Self::Avif),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }

    /// Extension of files written in this format.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::WebP => "webp",
            Self::Avif => "avif",
            Self::Svg => "svg",
        }
    }

    /// Format of the file at `path`, judged by its extension.
    pub fn from_path(path: &str) -> OptimizerResult<Self> {
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .ok_or_else(|| OptimizerError::format(format!("File has no extension: {path}")))?;

        Self::from_extension(ext).ok_or_else(|| {
            OptimizerError::format(format!("Unsupported image format: {}", ext.to_lowercase()))
        })
    }
}

/// Format to write: keep each file's own format, or convert everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    Original,
    Jpeg,
    Png,
    Webp,
    Avif,
}

impl OutputFormat {
    /// The format to convert to, or `None` to keep each file's own format.
    pub fn target(self) -> Option<ImageFormat> {
        match self {
            Self::Original => None,
            Self::Jpeg => Some(ImageFormat::Jpeg),
            Self::Png => Some(ImageFormat::Png),
            Self::Webp => Some(ImageFormat::WebP),
            Self::Avif => Some(ImageFormat::Avif),
        }
    }
}

/// Which side the resize `size` applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResizeMode {
    None,
    Width,
    Height,
    Longest,
    Shortest,
}

/// Resize settings. Images are only ever shrunk, never enlarged.
#[derive(Debug, Clone, Deserialize)]
pub struct Resize {
    pub mode: ResizeMode,
    /// Target size in pixels for the side picked by `mode`
    pub size: Option<u32>,
}

impl Resize {
    /// True when a mode and a valid target size are both set.
    pub fn is_active(&self) -> bool {
        self.mode != ResizeMode::None && matches!(self.size, Some(s) if s > 0)
    }
}

/// Settings shared by every file of a batch.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSettings {
    /// Quality 1-100; 100 means lossless where the format allows it
    pub quality: u8,
    pub resize: Resize,
    pub output_format: OutputFormat,
}
