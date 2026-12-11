//! Types shared by the command and the optimizer: settings, progress and results.

use serde::Serialize;

// The settings live in the shared pipeline crate; re-exported so `crate::types` keeps working.
pub use vips_pipeline::types::{ImageFormat, ImageSettings};

/// Running totals of a batch, emitted as the `image_optimization_progress`
/// event after every finished file.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchProgress {
    /// Files finished so far, failed ones included
    pub completed: usize,
    /// Files in the batch
    pub total: usize,
    /// Files that could not be optimized
    pub failed: usize,
    /// Bytes saved by the successful files (negative if they grew)
    pub saved_bytes: i64,
    /// Combined original size of the successful files
    pub original_bytes: u64,
}

/// One file that could not be optimized.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileError {
    pub file_name: String,
    pub error: String,
}

/// Final outcome of a batch.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchSummary {
    #[serde(flatten)]
    pub progress: BatchProgress,
    /// Wall-clock time of the whole batch
    pub duration_ms: u64,
    /// The first failures (capped); `progress.failed` has the full count
    pub errors: Vec<FileError>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use vips_pipeline::{OutputFormat, Resize, ResizeMode};

    #[test]
    fn extensions_map_to_formats_case_insensitively() {
        assert_eq!(ImageFormat::from_extension("JPG"), Some(ImageFormat::Jpeg));
        assert_eq!(ImageFormat::from_extension("jpeg"), Some(ImageFormat::Jpeg));
        assert_eq!(ImageFormat::from_extension("WebP"), Some(ImageFormat::WebP));
        assert_eq!(ImageFormat::from_extension("txt"), None);
    }

    #[test]
    fn unsupported_and_missing_extensions_are_format_errors() {
        assert!(ImageFormat::from_path("/p/notes.txt").is_err());
        assert!(ImageFormat::from_path("/p/noext").is_err());
        assert_eq!(ImageFormat::from_path("/p/a.PNG").unwrap(), ImageFormat::Png);
    }

    #[test]
    fn frontend_settings_json_deserializes() {
        let json = r#"{"quality":90,"resize":{"mode":"longest","size":1600},"outputFormat":"webp"}"#;
        let settings: ImageSettings = serde_json::from_str(json).unwrap();
        assert_eq!(settings.quality, 90);
        assert_eq!(settings.resize.mode, ResizeMode::Longest);
        assert_eq!(settings.output_format, OutputFormat::Webp);
        assert!(settings.resize.is_active());
    }

    #[test]
    fn resize_needs_both_a_mode_and_a_size() {
        let none = Resize { mode: ResizeMode::None, size: Some(800) };
        let no_size = Resize { mode: ResizeMode::Width, size: None };
        let zero = Resize { mode: ResizeMode::Width, size: Some(0) };
        assert!(!none.is_active() && !no_size.is_active() && !zero.is_active());
    }
}
