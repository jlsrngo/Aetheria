//! Aetheria Universal Material, Surface Graph IR, Geometry-Aware Evaluator & SDF Lighting Kernel (`core/material-core`).
//!
//! Pure-CPU, deterministic, WASM-safe crate with zero GPU dependencies:
//! - `noise3d`: Deterministic 3D object-space Value, Perlin, Ridged, and Worley noise fields.
//! - `ir`: Versioned declarative `MaterialGraph` IR with static DAG validation.
//! - `evaluator`: Compiled per-surface evaluator consuming full `SurfaceSample` context.
//! - `presets`: Data-driven JSON preset registry (`presets/*.json`) supporting composition & runtime loading.
//! - `procedural`: Uniform planar swatch evaluator over compiled IR graphs.
//! - `image_buf`: RGBA/Gray texture buffers, PNG encoding, and UV gutter dilation.
//! - `facial_surface`: Anchored preset adapter.

pub mod core;
pub mod lang;

pub use core::{
    bake, blend, color_math, colorspace, evaluator, facial_surface, filters, generators, image_buf,
    invariants, ir, layers, maps, micro_detail, noise3d, pack, paint, pbr_map, presets, procedural,
    tile,
};

pub use core::bake::{
    bake_material, bake_material_pass, choose_bake_resolution, compute_mesh_tangents,
    linear_to_srgb, BakeParams, BakePassFilter, BakePassType, BakedMaterialMaps, SurfaceLobeSummary,
};
pub use core::blend::{blend1, blend3, lum, mix3, rnm, BlendMode};
pub use core::evaluator::{CompiledGraph, EvalResult, SurfaceSample};
pub use core::facial_surface::{
    bake_anchored_visage_on_mesh, compile_anchored_visage, synthesize_facial_surface_png,
    synthesize_facial_surface_rgba, FacialExpression, FacialSurfaceParams, FacialSurfaceStyle,
};
pub use core::generators::{
    box_blur_scalar_3pass, compute_dripping_field, compute_uv_border_distance, evaluate_generator,
    sample_projection, GeneratorKind, ProjectionKind, WearInputs, WearParams,
};
pub use core::image_buf::{
    diffuse_f32_pull_push, diffuse_rgba_pull_push, dilate_gray_gutters, dilate_rgba_gutters,
    fbm_2d, worley_2d, DilationMap, TextureGray, TextureRgba,
};
pub use core::invariants::{evaluate_material_invariants, MaterialQualityReport};
pub use core::ir::{
    attr_kind_from_name, validate_graph, AttrKind, CameraOutput, CellMode, ColorMode, CoordSpace,
    EnvProjection, GaborType, GeometryOutput, GradientStop, GradientTextureKind, ImageExtension,
    ImageInterp, ImageProjection, ImageTextureData, LayerWeightOutput, LightPathOutput,
    MapRangeInterp, MaterialGraph, MaterialRef, MathOp, NodeInput, NodeOp, NoiseKind,
    GlossyDistribution, LightFalloffKind, LightInfoOutput, MappingType, NormalMapSpace,
    ObjectInfoOutput, OutputSlots, ParamValue, ParticleInfoOutput, PointInfoOutput, RampInterp, RaycastOutput, RepeatMode, SdfFrame,
    SdfShape, ShaderContext, SkyModel, SurfaceShaderMode, TangentAxis, TexCoordOutput,
    TextureColorOrFac, ToonKind, ToonOverride, VectorMathOp, VectorRotateMode, VolumeInfoOutput,
    WaveDirection, WaveProfile, WaveType, MATERIAL_IR_VERSION,
};
pub use core::wgsl::{
    compile_graph_wgsl, compile_graph_wgsl_with_textures, CompiledWgslMaterial, WgslTextureBinding,
};
pub use core::shader_math::{
    eval_blackbody, eval_bright_contrast, eval_gamma, eval_hsv_adjust, eval_map_range, eval_math,
    eval_mix_rotation, eval_rgb_to_bw, eval_vector_math, eval_vector_rotate, eval_wavelength,
};
pub use core::layers::{
    bake_smart_material, bake_smart_material_with_cache, evaluate_smart_mask,
    evaluate_smart_mask_with_anchors, AnchorStageMap, BelowCache, BelowCacheEntry, MaskEffectDef,
    MaskStepDef, SmartMaskDef, SmartMaterialDef, SmartMaterialLayer,
};
pub use core::maps::{
    bake_anime_matcap_sphere, bake_anime_sdf_shadow_map, bake_mesh_maps, bake_mesh_maps_udim,
    bake_mesh_maps_with_cage, curvature_from_normal, fix_uv_seams_f32, udim_local_uv,
    udim_tile_for_uv, vertex_colors_from_maps, write_vertex_colors, BakeTracer, BakedMeshMaps,
    CpuBakeTracer, MarginMode, MeshMapKind, MeshMapSettings, NormalSpace,
};
pub use core::noise3d::{
    brick_2d, fbm_3d, gabor_2d, perlin_noise_3d, triplanar_sample_scalar, triplanar_weights,
    value_noise_3d, wave_3d, worley_3d,
};
pub use core::paint::{
    bleed_seams, commit_paint_onto_maps, flood_fill, gradient_fill, rasterize_3d_project_image,
    rasterize_3d_stamp, rasterize_3d_stroke_advanced, rasterize_uv_stamp, sharpen_uv_stamp,
    soften_sharpen_3d_stamp, soften_uv_stamp, BrushStamp, PaintCanvas, PaintLayer, PaintSlot,
    PaintStack, ProjectImageTransform, StrokeConfig, Symmetry, UdimPaintSet,
};
pub use core::presets::PresetRegistry;
pub use core::procedural::{evaluate_swatch_bundle, MaterialBundle};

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
    fn builtin_json_presets_compile_and_evaluate_cleanly() {
        let reg = PresetRegistry::builtin();
        assert_eq!(reg.preset_names().len(), 12);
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
