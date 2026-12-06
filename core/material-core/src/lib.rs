//! Aetheria Universal Material, Surface Synthesis, SDF Lighting & Forma-Backed Groom Kernel (`core/material-core`).
//!
//! Pure-CPU, deterministic, WASM-safe crate with zero GPU dependencies:
//! - `image_buf`: RGBA/Gray texture buffers, PNG encoding, Potemkin3D UV gutter bleed, FBM/Worley noise.
//! - `profile`: Universal `SurfaceClass`, `LookdevProfile`, and `MaterialBundle` contracts.
//! - `sdf_lighting`: Analytical 360-degree SDF directional shadow threshold maps.
//! - `facial_surface`: Multi-style (`StylizedCel`, `SemiRealistic`, `Painted`) facial surface & eye synthesizer.
//! - `strand_tex`: Universal anisotropic strand albedo + highlight mask synthesizer (hair, fur, feathers, fibers).
//! - `procedural`: Universal procedural surface maps (cloth, cloak, leather, wood, stone, brushed metal, skin, foliage).
//! - `groom`: Universal declarative Strand/Groom Planner executing 100% through `forma-core`.

pub mod facial_surface;
pub mod groom;
pub mod image_buf;
pub mod procedural;
pub mod profile;
pub mod sdf_lighting;
pub mod strand_tex;

pub use facial_surface::{
    synthesize_facial_surface_png, synthesize_facial_surface_rgba, FacialExpression,
    FacialSurfaceParams, FacialSurfaceStyle,
};
pub use groom::{plan_and_build_groom, GroomSpec, StrandLayerSpec};
pub use image_buf::{dilate_rgba_gutters, fbm_2d, worley_2d, TextureGray, TextureRgba};
pub use procedural::{synthesize_surface_maps, ProceduralSurfaceKind, SurfaceMaterialSpec};
pub use profile::{classify_surface_class, LookdevProfile, MaterialBundle, SurfaceClass};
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
    fn sdf_lighting_map_lights_front_cleanly_and_sweeps_side_shadow() {
        let sdf = generate_face_sdf_shadow_map(128);
        assert_eq!(sdf.pixels.len(), 128 * 128);
        let left_front = sample_sdf_shadow_lit(&sdf, 0.25, 0.55, 0.0, 1.0, 0.03);
        let right_front = sample_sdf_shadow_lit(&sdf, 0.75, 0.55, 0.0, 1.0, 0.03);
        assert!(left_front > 0.95 && right_front > 0.95, "front={left_front},{right_front}");

        let left_side = sample_sdf_shadow_lit(&sdf, 0.20, 0.58, 1.0, 0.0, 0.03);
        let right_side = sample_sdf_shadow_lit(&sdf, 0.80, 0.58, 1.0, 0.0, 0.03);
        assert!(right_side > 0.90, "lit side should be bright: {right_side}");
        assert!(left_side < 0.15, "far side should be cleanly shadowed: {left_side}");
    }

    #[test]
    fn strand_textures_and_universal_procedural_surfaces_build_cleanly() {
        let sp = StrandTextureParams::from_base_rgb([0.16, 0.28, 0.68]);
        let (albedo, spec) = synthesize_strand_textures(&sp, 128);
        assert_eq!(albedo.pixels.len(), 128 * 128 * 4);
        let max_spec = spec.pixels.iter().copied().max().unwrap_or(0);
        assert!(max_spec > 120, "anisotropic highlight mask must be populated: {max_spec}");

        for kind in [
            ProceduralSurfaceKind::ClothPleated,
            ProceduralSurfaceKind::TunicHemTrim,
            ProceduralSurfaceKind::DrapedCloak,
            ProceduralSurfaceKind::Leather,
            ProceduralSurfaceKind::WoodGrain,
            ProceduralSurfaceKind::StoneMarble,
            ProceduralSurfaceKind::BrushedMetal,
            ProceduralSurfaceKind::SkinMatte,
            ProceduralSurfaceKind::Foliage,
        ] {
            let bundle = synthesize_surface_maps(&SurfaceMaterialSpec::new(kind, [0.5, 0.45, 0.4]), 64);
            assert_eq!(bundle.albedo.width, 64);
            assert!(bundle.normal.is_some());
            assert!(bundle.roughness_metallic.is_some());
        }
    }

    #[test]
    fn groom_planner_builds_watertight_forma_strands() {
        let spec = GroomSpec {
            layers: vec![
                StrandLayerSpec {
                    name: "front_fringe".into(),
                    origin: [0.0, 0.0, 1.48],
                    anchor_radius_xy: 0.10,
                    root_z_offset: 0.09,
                    azimuth_start_deg: -38.0,
                    azimuth_end_deg: 38.0,
                    strand_count: 5,
                    length: 0.14,
                    outward_flare: 0.025,
                    width: 0.036,
                    thickness: 0.014,
                    wave_amp: 0.006,
                    tip_scale: 0.12,
                    color: [0.18, 0.30, 0.72, 1.0],
                },
                StrandLayerSpec {
                    name: "rear_cascade".into(),
                    origin: [0.0, 0.0, 1.48],
                    anchor_radius_xy: 0.11,
                    root_z_offset: 0.06,
                    azimuth_start_deg: 115.0,
                    azimuth_end_deg: 245.0,
                    strand_count: 7,
                    length: 0.42,
                    outward_flare: 0.045,
                    width: 0.055,
                    thickness: 0.018,
                    wave_amp: 0.015,
                    tip_scale: 0.14,
                    color: [0.18, 0.30, 0.72, 1.0],
                },
            ],
            profile_segs: 8,
            curve_steps: 7,
        };
        let strands = plan_and_build_groom(&spec).expect("groom build");
        assert_eq!(strands.len(), 12);
        for (name, poly) in &strands {
            let inv = forma_core::invariants::MeshInvariants::compute(poly);
            assert!(inv.watertight, "strand {name} must be watertight via forma-core: {inv:?}");
        }
    }
}
