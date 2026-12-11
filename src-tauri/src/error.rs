//! Error type for the image optimizer: the shared pipeline's, re-exported so
//! `crate::error` keeps working.

pub use vips_pipeline::error::{OptimizerError, OptimizerResult};
