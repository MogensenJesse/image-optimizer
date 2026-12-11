//! The libvips image pipeline shared by Image Optimizer and Index: load (with
//! shrink-on-load resize), orient, convert colours, encode.
//!
//! - [`optimize`]: one file to one file, every setting from one [`ImageSettings`]
//! - [`export()`]: one photo to one file at a chosen size, format and colour profile
//! - `encode`: quality setting → format-specific save options

mod encode;
pub mod error;
mod export;
mod raster;
pub mod types;

use std::ffi::CStr;
use std::path::Path;
use tracing::debug;

pub use error::{OptimizerError, OptimizerResult};
pub use export::{Fit, Output, Profile, Source, export};
/// The bindings themselves, for code that makes test images.
pub use libvips;
pub use raster::optimize;
pub use types::{ImageFormat, ImageSettings, OutputFormat, Resize, ResizeMode};

// ── libvips runtime ───────────────────────────────────────────────────────────────────

/// Keeps libvips initialized for the whole app lifetime.
///
/// Register it with `App::manage` (or keep it in a static): libvips shuts down when it is dropped.
pub struct VipsRuntime(libvips::VipsApp);

// libvips is designed for concurrent use. Individual `VipsImage` values must
// not be shared between threads, but separate images can be created and
// processed on separate threads.
unsafe impl Send for VipsRuntime {}
unsafe impl Sync for VipsRuntime {}

impl VipsRuntime {
    pub fn init() -> Self {
        let vips = libvips::VipsApp::default("image-optimizer")
            .expect("Failed to initialize libvips");
        // 0 = let libvips decide based on available CPU cores
        // (each batch sets its own share, see `set_concurrency`)
        vips.concurrency_set(0);
        // Every file is opened once, so cached operations are never reused
        vips.cache_set_max(0);
        debug!("libvips initialized (concurrency: {})", vips.concurency_get());
        Self(vips)
    }
}

/// Sets how many threads libvips' own pool uses for each image. Batches that
/// run several images at once give each worker an even share of the cores.
pub fn set_concurrency(threads: usize) {
    // SAFETY: plain setter on libvips' global thread-pool size.
    unsafe { libvips::bindings::vips_concurrency_set(threads.max(1) as i32) };
}

/// Reads and clears the global libvips error buffer for diagnostic messages.
///
/// Clearing keeps one failure's text from showing up in the next failure's message.
fn vips_error_buffer_string() -> String {
    unsafe {
        let ptr = libvips::bindings::vips_error_buffer();
        let message = if ptr.is_null() {
            "unknown error".to_string()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().trim().to_string()
        };
        libvips::bindings::vips_error_clear();
        message
    }
}

pub fn extract_filename(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
}

/// Size result of one optimized file.
pub struct Outcome {
    pub original_bytes: u64,
    /// Negative when the output is larger than the input
    pub saved_bytes: i64,
}

impl Outcome {
    /// Computes the savings and logs them.
    pub fn new(file_name: &str, original_bytes: u64, optimized_bytes: u64) -> Self {
        let saved_bytes = original_bytes as i64 - optimized_bytes as i64;
        let percent = if original_bytes > 0 {
            saved_bytes as f64 / original_bytes as f64 * 100.0
        } else {
            0.0
        };
        debug!("'{file_name}' → {saved_bytes} bytes saved ({percent:.1}%)");
        Self { original_bytes, saved_bytes }
    }
}
