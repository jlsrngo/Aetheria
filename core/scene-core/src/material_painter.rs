//! Studio material surface synthesis adapter:
//! - Single-authority Material IR path (`material-lang` + `material-core` 3D baker via `MaterialSystem`)

use geometry::core::math::Vec3;
use geometry::core::mesh::PolyMesh;
use geometry::core::surface_signals::{compute_surface_signals, SurfaceSignalBudget};
use material::{
    bake_material, bake_mesh_maps, compile_graph_wgsl, BakeParams, BakedMaterialMaps,
    CompiledGraph, MaterialGraph, MeshMapKind, MeshMapSettings, ParamValue, PresetRegistry,
    ToonOverride,
};
use material::lang::{resolve_binding, MaterialSystem};
use std::collections::BTreeMap;

/// Derives a 3D front-surface anchor frame (`point`, `up`, `normal`, `scale`) directly from a
/// Forma Z-up `PolyMesh` bounding box so anchored SDF shapes lock onto geometry proportions.
pub fn compute_mesh_front_anchor(poly: &PolyMesh) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 2]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in &poly.verts {
        min[0] = min[0].min(v.x);
        min[1] = min[1].min(v.y);
        min[2] = min[2].min(v.z);
        max[0] = max[0].max(v.x);
        max[1] = max[1].max(v.y);
        max[2] = max[2].max(v.z);
    }
    if !min[0].is_finite() {
        return (
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
            [0.1, 0.1],
        );
    }
    let cx = 0.5 * (min[0] + max[0]);
    let cz = 0.5 * (min[2] + max[2]);
    let span_x = (max[0] - min[0]).max(1e-4);
    let span_z = (max[2] - min[2]).max(1e-4);
    (
        [cx as f32, min[1] as f32, cz as f32],
        [0.0, 0.0, 1.0],
        [0.0, -1.0, 0.0],
        [(span_x * 0.42) as f32, (span_z * 0.45) as f32],
    )
}

fn parse_hex_linear_rgb(hex: &str) -> Option<[f32; 3]> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()? as f32 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).ok()? as f32 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).ok()? as f32 / 255.0;
    let s2l = |c: f32| -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Some([s2l(r), s2l(g), s2l(b)])
}

/// Bakes geometry-aware [`BakedMaterialMaps`] onto an unwrapped Forma `PolyMesh` via explicit `MaterialSystem` bindings.
/// Returns `Ok(None)` if no selector matches `(mesh, part_name, group)` so unbound parts retain constant Forma material.
pub fn bake_part_with_material_system(
    part_name: &str,
    group: Option<&str>,
    poly: &PolyMesh,
    base_rgba: [f32; 4],
    sys: &MaterialSystem,
    registry: &PresetRegistry,
) -> Result<Option<(BakedMaterialMaps, Option<ToonOverride>)>, String> {
    bake_part_with_material_system_ext(part_name, group, poly, base_rgba, sys, registry, None)
}

/// Resolves an entity's bound [`MaterialGraph`] with anchor parameters & `FaceLook` overrides applied.
pub fn resolve_part_graph_with_material_system_ext(
    part_name: &str,
    group: Option<&str>,
    poly: &PolyMesh,
    base_rgba: [f32; 4],
    sys: &MaterialSystem,
    registry: &PresetRegistry,
    face_look: Option<&crate::style_pack::FaceLook>,
) -> Result<Option<(MaterialGraph, CompiledGraph)>, String> {
    let srgb_to_lin = |c: f32| -> f32 {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut fallback_overrides = BTreeMap::new();
    fallback_overrides.insert(
        "base_color".to_string(),
        ParamValue::Vec3([
            srgb_to_lin(base_rgba[0]),
            srgb_to_lin(base_rgba[1]),
            srgb_to_lin(base_rgba[2]),
        ]),
    );
    let Some(resolved) = resolve_binding(
        sys,
        registry,
        poly,
        Some(part_name),
        group,
        &fallback_overrides,
    )?
    else {
        return Ok(None);
    };
    if resolved.graph.params.contains_key("anchor_point") {
        let mut graph = resolved.graph.clone();
        let (pt, up, nrm, mut sc) = compute_mesh_front_anchor(poly);
        if let Some(fl) = face_look {
            if let Some(ew) = fl.eye_width_frac {
                sc[0] *= (ew / 0.21).clamp(0.75, 1.35);
            }
            if let Some(eh) = fl.eye_height_frac {
                sc[1] *= (eh / 0.16).clamp(0.75, 1.35);
            }
            if let Some(rgb) = fl.iris_hex.as_deref().and_then(parse_hex_linear_rgb) {
                if graph.params.contains_key("iris_color") {
                    graph.params.insert("iris_color".into(), ParamValue::Vec3(rgb));
                }
                if graph.params.contains_key("iris_dark") {
                    graph.params.insert(
                        "iris_dark".into(),
                        ParamValue::Vec3([rgb[0] * 0.35, rgb[1] * 0.35, rgb[2] * 0.35]),
                    );
                }
                if graph.params.contains_key("iris_glow") {
                    graph.params.insert(
                        "iris_glow".into(),
                        ParamValue::Vec3([
                            (rgb[0] + 0.35).min(1.0),
                            (rgb[1] + 0.35).min(1.0),
                            (rgb[2] + 0.35).min(1.0),
                        ]),
                    );
                }
            }
            if let Some(rgb) = fl.lid_ink_hex.as_deref().and_then(parse_hex_linear_rgb) {
                if graph.params.contains_key("lash_color") {
                    graph.params.insert("lash_color".into(), ParamValue::Vec3(rgb));
                }
                if graph.params.contains_key("brow_color") {
                    graph.params.insert("brow_color".into(), ParamValue::Vec3(rgb));
                }
            }
            if let Some(rgb) = fl.blush_hex.as_deref().and_then(parse_hex_linear_rgb) {
                if graph.params.contains_key("blush_color") {
                    graph.params.insert("blush_color".into(), ParamValue::Vec3(rgb));
                }
            }
            if let Some(bs) = fl.blush_strength {
                if graph.params.contains_key("blush_strength") {
                    graph
                        .params
                        .insert("blush_strength".into(), ParamValue::Scalar(bs.clamp(0.0, 1.0)));
                }
            }
        }
        graph
            .params
            .insert("anchor_point".into(), ParamValue::Vec3(pt));
        graph
            .params
            .insert("anchor_up".into(), ParamValue::Vec3(up));
        graph
            .params
            .insert("anchor_normal".into(), ParamValue::Vec3(nrm));
        graph
            .params
            .insert("anchor_scale".into(), ParamValue::Vec3([sc[0], sc[1], 1.0]));
        let compiled = CompiledGraph::compile(&graph, part_name)?;
        Ok(Some((graph, compiled)))
    } else {
        Ok(Some((resolved.graph, resolved.compiled)))
    }
}

/// Compiles a bound entity's [`MaterialGraph`] to WGSL via `compile_graph_wgsl` (`MAT-02`).
/// Returns `Ok(None)` when unbound or when the graph contains CPU-bake-only nodes (e.g. `Noise`/`Bump`).
pub fn compile_part_wgsl_with_material_system(
    part_name: &str,
    group: Option<&str>,
    poly: &PolyMesh,
    base_rgba: [f32; 4],
    sys: &MaterialSystem,
    registry: &PresetRegistry,
    face_look: Option<&crate::style_pack::FaceLook>,
) -> Result<Option<String>, String> {
    let Some((graph, _compiled)) = resolve_part_graph_with_material_system_ext(
        part_name, group, poly, base_rgba, sys, registry, face_look,
    )?
    else {
        return Ok(None);
    };
    Ok(compile_graph_wgsl(&graph).ok())
}

/// Extended baker wiring optional data-driven `FaceLook` (from `StylePack::face_style`) into anchored visage graphs.
pub fn bake_part_with_material_system_ext(
    part_name: &str,
    group: Option<&str>,
    poly: &PolyMesh,
    base_rgba: [f32; 4],
    sys: &MaterialSystem,
    registry: &PresetRegistry,
    face_look: Option<&crate::style_pack::FaceLook>,
) -> Result<Option<(BakedMaterialMaps, Option<ToonOverride>)>, String> {
    let Some((graph, compiled)) = resolve_part_graph_with_material_system_ext(
        part_name, group, poly, base_rgba, sys, registry, face_look,
    )?
    else {
        return Ok(None);
    };
    let signals = compute_surface_signals(poly, Vec3::Z, &SurfaceSignalBudget::default());
    let params = BakeParams {
        texels_per_meter: 384.0,
        min_res: 128,
        max_res: 512,
        padding: 8,
        normal_strength: 0.22,
    };
    let mut maps = bake_material(part_name, poly, &signals, &compiled, &params)?;
    enrich_baked_maps_with_mesh_maps(poly, &mut maps);
    Ok(Some((maps, graph.toon)))
}

fn poly_has_complete_uvs(poly: &PolyMesh) -> bool {
    !poly.faces.is_empty()
        && poly
            .faces
            .iter()
            .all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len())
}

/// Runs lean CPU raytraced mesh-map baking bounded to <=128px / 8 AO rays and transfers
/// raytraced AO onto [`BakedMaterialMaps`]. Auxiliary maps (`Thickness`, `BentNormal`,
/// `Position`, `Id`) are only raytraced when `include_aux` is true (F-18/F-21).
pub fn enrich_baked_maps_with_mesh_maps(poly: &PolyMesh, maps: &mut BakedMaterialMaps) {
    enrich_baked_maps_with_mesh_maps_ext(poly, maps, false);
}

/// Extended variant of [`enrich_baked_maps_with_mesh_maps`] with explicit opt-in for auxiliary maps.
pub fn enrich_baked_maps_with_mesh_maps_ext(
    poly: &PolyMesh,
    maps: &mut BakedMaterialMaps,
    include_aux: bool,
) {
    if !poly_has_complete_uvs(poly) || maps.width == 0 || maps.height == 0 {
        return;
    }
    let bake_res = maps.width.max(maps.height).min(128).max(16);
    let mut settings = MeshMapSettings::default();
    settings.resolution = bake_res;
    settings.ao_rays = 8;
    settings.thickness_rays = 6;
    settings.padding = 4;
    settings.pull_push_diffusion = false;
    settings.enabled = if include_aux {
        vec![
            MeshMapKind::AmbientOcclusion,
            MeshMapKind::Thickness,
            MeshMapKind::BentNormal,
            MeshMapKind::Position,
            MeshMapKind::Id,
        ]
    } else {
        vec![MeshMapKind::AmbientOcclusion]
    };
    let Ok(mesh_maps) = bake_mesh_maps(poly, None, &settings) else {
        return;
    };
    if include_aux {
        maps.thickness_map = mesh_maps.thickness;
        maps.bent_normal = mesh_maps.bent_normal;
        maps.position_map = mesh_maps.position;
        maps.id_map = mesh_maps.id;
    }

    if let Some(ref rt_ao) = mesh_maps.ao {
        let mw = maps.width.max(1) as usize;
        let mh = maps.height.max(1) as usize;
        let rw = rt_ao.width.max(1);
        let rh = rt_ao.height.max(1);
        let mut upscaled_pixels = vec![255u8; mw * mh];
        for y in 0..mh {
            let fy = ((y as f32 + 0.5) / mh as f32) * (rh as f32) - 0.5;
            let y0 = (fy.floor() as isize).clamp(0, rh as isize - 1) as usize;
            let y1 = (y0 + 1).min(rh as usize - 1);
            let wy = (fy - fy.floor()).clamp(0.0, 1.0);
            for x in 0..mw {
                let fx = ((x as f32 + 0.5) / mw as f32) * (rw as f32) - 0.5;
                let x0 = (fx.floor() as isize).clamp(0, rw as isize - 1) as usize;
                let x1 = (x0 + 1).min(rw as usize - 1);
                let wx = (fx - fx.floor()).clamp(0.0, 1.0);
                let s00 = rt_ao.pixels[y0 * rw as usize + x0] as f32;
                let s10 = rt_ao.pixels[y0 * rw as usize + x1] as f32;
                let s01 = rt_ao.pixels[y1 * rw as usize + x0] as f32;
                let s11 = rt_ao.pixels[y1 * rw as usize + x1] as f32;
                let top = s00 + (s10 - s00) * wx;
                let bot = s01 + (s11 - s01) * wx;
                let v = (top + (bot - top) * wy).round().clamp(0.0, 255.0) as u8;
                let o_idx = (y * mw + x) * 4;
                let combined = if o_idx < maps.orm.pixels.len() {
                    let c = maps.orm.pixels[o_idx].min(v);
                    maps.orm.pixels[o_idx] = c;
                    c
                } else {
                    v
                };
                upscaled_pixels[y * mw + x] = combined;
            }
        }
        maps.ao_map = Some(material::TextureGray {
            width: maps.width,
            height: maps.height,
            pixels: upscaled_pixels,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::core::primitives::make_box;
    use geometry::core::uv::unwrap_lscm;
    use material::lang::eval_material_doc;

    #[test]
    fn bake_part_with_material_system_populates_raytraced_mesh_maps() {
        let mut poly = make_box(0.5, 0.5, 0.5, 1);
        unwrap_lscm(&mut poly, 45.0, 0.02).unwrap();
        let reg = PresetRegistry::builtin();
        let mut sys = MaterialSystem::new();
        eval_material_doc(
            &mut sys,
            &reg,
            r#"{
                "version": 1,
                "materials": {
                    "m": { "preset": "woven_plain" }
                },
                "bindings": [
                    { "select": "all", "material": "m" }
                ]
            }"#,
        )
        .unwrap();
        let (mut maps, _) = bake_part_with_material_system(
            "skirt",
            None,
            &poly,
            [0.4, 0.5, 0.7, 1.0],
            &sys,
            &reg,
        )
        .unwrap()
        .expect("bound part should bake");
        // F-18/F-21: Default bake computes raytraced AO (merged into ORM) and skips unused aux maps.
        assert!(maps.ao_map.is_some());
        assert!(maps.thickness_map.is_none());
        assert!(maps.bent_normal.is_none());
        assert!(maps.position_map.is_none());
        assert!(maps.id_map.is_none());

        // Opt-in extended bake populates all 5 raytraced mesh maps when requested.
        enrich_baked_maps_with_mesh_maps_ext(&poly, &mut maps, true);
        assert!(maps.thickness_map.is_some());
        assert!(maps.bent_normal.is_some());
        assert!(maps.position_map.is_some());
        assert!(maps.id_map.is_some());
        assert!(maps.ao_map.is_some());
    }
}
