//! Baked texture map export and PNG encoding bridge.
use crate::io::prelude::*;

pub(crate) fn encode_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    encode_png_rgb(rgb, width, height)
}

pub fn export_normal_png(asset: &AssetState) -> Result<Vec<u8>, String> {
    asset
        .bake_report
        .as_ref()
        .map(|b| b.normal_png.clone())
        .ok_or_else(|| "no baked normal map (run `| bake_maps()` first)".into())
}

pub fn export_ao_png(asset: &AssetState) -> Result<Vec<u8>, String> {
    asset
        .bake_report
        .as_ref()
        .map(|b| b.ao_png.clone())
        .ok_or_else(|| "no baked AO map (run `| bake_maps()` first)".into())
}

pub fn export_albedo_png(asset: &AssetState) -> Result<Vec<u8>, String> {
    asset
        .bake_report
        .as_ref()
        .and_then(|b| b.albedo_png.clone())
        .ok_or_else(|| "no baked albedo map (requires multi-material, texture, or vertex colors + `| bake_maps()`)".into())
}

pub fn export_orm_png(asset: &AssetState) -> Result<Vec<u8>, String> {
    asset
        .bake_report
        .as_ref()
        .and_then(|b| b.orm_png.clone())
        .ok_or_else(|| "no baked ORM map (run `| bake_maps()` first)".into())
}
