//! Pure-Rust mm-scaled Deflate `.3mf` (with Bambu/Orca/Prusa slicer metadata and
//! 256x256 studio thumbnail) and mm-scaled faceted AP214 `.step` exporter.
mod deflate;
mod document;
mod zip;

#[cfg(test)]
pub(crate) mod tests;

pub use document::{
    export_3mf_bytes, export_3mf_scene_bytes, export_step_mm_bytes, export_step_scaled_mm_bytes,
    Export3mfOptions,
};

#[cfg(test)]
pub(crate) use deflate::deflate_rfc1951;
#[cfg(test)]
pub(crate) use zip::zip_crc32;
