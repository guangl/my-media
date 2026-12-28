//! Classify file hints separately from the codecs actually reported by ffprobe.
pub use subtitle::Subtitle;
pub use video::Container;

pub mod audio;
mod subtitle;
mod video;

#[cfg(test)]
#[path = "../../../tests/crates/media-format-core/tests.rs"]
mod tests;
