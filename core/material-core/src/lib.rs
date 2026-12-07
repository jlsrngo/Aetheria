//! Aetheria Universal Material, Surface Graph IR, Geometry-Aware Evaluator & SDF Lighting Kernel (`core/material-core`).
//!
//! Pure-CPU, deterministic, WASM-safe crate with zero GPU dependencies:
//! - `noise3d`: Deterministic 3D object-space Value, Perlin, Ridged, and Worley noise fields.
//! - `ir`: Versioned declarative `MaterialGraph` IR with static DAG validation.
//! - `evaluator`: Compiled per-surface evaluator consuming full `SurfaceSample` context.
//! - `presets`: Data-driven JSON preset registry (`presets/*.json`) supporting composition & runtime loading.
//! - `procedural`: Uniform planar swatch evaluator over compiled IR graphs.
//! - `image_buf`: RGBA/Gray texture buffers, PNG encoding, and UV gutter dilation.
//! - `facial_surface` / `strand_tex` / `sdf_lighting`: Anchored preset adapter & deprecated transitional utilities.

pub mod bake;
pub mod blend;
pub mod color_math;
pub mod colorspace;
pub mod evaluator;
pub mod facial_surface;
pub mod filters;
pub mod generators;
pub mod image_buf;
pub mod invariants;
pub mod ir;
pub mod layers;
pub mod maps;
pub mod micro_detail;
pub mod noise3d;
pub mod pack;
pub mod paint;
pub mod pbr_map;
pub mod presets;
pub mod procedural;
pub mod sdf_lighting;
pub mod strand_tex;
pub mod tile;

pub use bake::{
    bake_material, choose_bake_resolution, compute_mesh_tangents, linear_to_srgb, BakeParams,
    BakedMaterialMaps,
};
pub use blend::{blend1, blend3, lum, mix3, rnm, BlendMode};
pub use evaluator::{CompiledGraph, EvalResult, SurfaceSample};
pub use facial_surface::{
    bake_anchored_visage_on_mesh, compile_anchored_visage, synthesize_facial_surface_png,
    synthesize_facial_surface_rgba, FacialExpression, FacialSurfaceParams, FacialSurfaceStyle,
};
pub use generators::{
    box_blur_scalar_3pass, compute_dripping_field, compute_uv_border_distance, evaluate_generator,
    sample_projection, GeneratorKind, ProjectionKind, WearInputs, WearParams,
};
pub use image_buf::{
    diffuse_f32_pull_push, diffuse_rgba_pull_push, dilate_gray_gutters, dilate_rgba_gutters,
    fbm_2d, worley_2d, DilationMap, TextureGray, TextureRgba,
};
pub use invariants::{evaluate_material_invariants, MaterialQualityReport};
pub use ir::{
    validate_graph, AttrKind, CellMode, CoordSpace, GradientStop, MaterialGraph, MaterialRef,
    NodeInput, NodeOp, NoiseKind, OutputSlots, ParamValue, RepeatMode, SdfFrame, SdfShape,
    SurfaceShaderMode, ToonOverride, MATERIAL_IR_VERSION,
};
pub use layers::{
    bake_smart_material, bake_smart_material_with_cache, evaluate_smart_mask,
    evaluate_smart_mask_with_anchors, AnchorStageMap, BelowCache, BelowCacheEntry, MaskEffectDef,
    MaskStepDef, SmartMaskDef, SmartMaterialDef, SmartMaterialLayer,
};
pub use maps::{
    bake_mesh_maps, curvature_from_normal, fix_uv_seams_f32, BakeTracer, BakedMeshMaps,
    CpuBakeTracer, MeshMapKind, MeshMapSettings,
};
pub use noise3d::{fbm_3d, perlin_noise_3d, value_noise_3d, worley_3d};
pub use paint::{
    commit_paint_onto_maps, rasterize_3d_stamp, rasterize_uv_stamp, BrushStamp, PaintCanvas,
};
pub use presets::PresetRegistry;
pub use procedural::{evaluate_swatch_bundle, MaterialBundle};
#[allow(deprecated)]
pub use sdf_lighting::{generate_face_sdf_shadow_map, sample_sdf_shadow_lit};
pub use strand_tex::{synthesize_strand_textures, StrandTextureParams};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facial_surface_synthesizer_is_deterministic_and_encodes_png() {
        let params = FacialSurfaceParams::default();
        let a = synthesize_facial_surface_rgba(&params, 256);
        let b = synthesize_facial_surface_rgba(&params, 256);
        assert_eq!(a, b, "facial surface synthesis must be bit-deterministic");
        let png = a.encode_png().expect("encode png");
        assert!(png.len() > 2_000, "png too small: {}", png.len());
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }

    #[test]
    #[allow(deprecated)]
    fn sdf_lighting_map_lights_front_cleanly_and_sweeps_side_shadow() {
        let sdf = generate_face_sdf_shadow_map(128);
        assert_eq!(sdf.pixels.len(), 128 * 128);
        let left_front = sample_sdf_shadow_lit(&sdf, 0.25, 0.55, 0.0, 1.0, 0.03);
        let right_front = sample_sdf_shadow_lit(&sdf, 0.75, 0.55, 0.0, 1.0, 0.03);
        assert!(
            left_front > 0.95 && right_front > 0.95,
            "front={left_front},{right_front}"
        );

        let left_side = sample_sdf_shadow_lit(&sdf, 0.20, 0.58, 1.0, 0.0, 0.03);
        let right_side = sample_sdf_shadow_lit(&sdf, 0.80, 0.58, 1.0, 0.0, 0.03);
        assert!(right_side > 0.90, "lit side should be bright: {right_side}");
        assert!(
            left_side < 0.15,
            "far side should be cleanly shadowed: {left_side}"
        );
    }

    #[test]
    fn builtin_json_presets_compile_and_evaluate_cleanly() {
        let reg = PresetRegistry::builtin();
        assert_eq!(reg.preset_names().len(), 11);
        for name in reg.preset_names() {
            let compiled = reg
                .compile_preset(&name, &Default::default())
                .expect("compile builtin preset");
            let bundle = evaluate_swatch_bundle(&compiled, 64);
            assert_eq!(bundle.albedo.width, 64);
            assert!(bundle.normal.is_some());
            assert!(bundle.roughness_metallic.is_some());
        }
    }
}
