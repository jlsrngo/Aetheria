//! Blender-Lite Pillar 2: Unified single-skinned 22-bone anime character mesh + shape-key morphs.
//!
//! Replaces segmented ball-and-capsule primitives with continuous seam-welded DQS-skinned torso/limbs,
//! morph-driven sculpted anime head (`headRatio`, `cheekFullness`, `chinSharpness`, `jawWidth`, `faceLength`),
//! spherical shading normals + front planar face UV `[0,1]` for NprV2 360° SDF face shadow curves.

use crate::auto_weight::{
    compute_auto_skin_weights_geodesic, precompute_cor_centers_general,
    skin_mesh_cor_general_with_centers,
};
use crate::character_presets::CharacterStyle;
use crate::decal_paint::{paint_to_rgba, PaintOp, PaintSpec};
use crate::mesh::MeshData;
use crate::parametric::forma_bridge::{poly_mesh_to_mesh_data, y_up_to_z_up};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::derive_cel_shadow;
use crate::skeleton::{BoneId, RigProportions, SkeletonPose, WorldSkeleton, BONE_COUNT};
use crate::skin25d::BoneInfluence;
use forma_core::math::Vec3 as FVec3;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeMorphSpec {
    #[serde(default = "default_one", alias = "head_ratio")]
    pub head_ratio: f32,
    #[serde(default = "default_cheek", alias = "cheek_fullness")]
    pub cheek_fullness: f32,
    #[serde(default = "default_chin", alias = "chin_sharpness")]
    pub chin_sharpness: f32,
    #[serde(default = "default_one", alias = "jaw_width")]
    pub jaw_width: f32,
    #[serde(default = "default_one", alias = "face_length")]
    pub face_length: f32,
    #[serde(default = "default_one", alias = "shoulder_width")]
    pub shoulder_width: f32,
    #[serde(default = "default_one", alias = "limb_slimness")]
    pub limb_slimness: f32,
    #[serde(default, alias = "iris_color")]
    pub iris_color: Option<String>,
    #[serde(default, alias = "mouth_shape")]
    pub mouth_shape: Option<String>,
    #[serde(default, alias = "eye_style")]
    pub eye_style: Option<String>,
}

fn default_one() -> f32 {
    1.0
}
fn default_cheek() -> f32 {
    0.15
}
fn default_chin() -> f32 {
    0.45
}

impl Default for AnimeMorphSpec {
    fn default() -> Self {
        Self {
            head_ratio: 1.0,
            cheek_fullness: 0.15,
            chin_sharpness: 0.45,
            jaw_width: 1.0,
            face_length: 1.0,
            shoulder_width: 1.0,
            limb_slimness: 1.0,
            iris_color: None,
            mouth_shape: None,
            eye_style: None,
        }
    }
}

impl AnimeMorphSpec {
    pub fn validate(&self, ctx: &str) -> Result<(), String> {
        let checks = [
            ("headRatio", self.head_ratio, 0.55, 1.5),
            ("cheekFullness", self.cheek_fullness, -0.5, 0.8),
            ("chinSharpness", self.chin_sharpness, 0.0, 1.0),
            ("jawWidth", self.jaw_width, 0.6, 1.4),
            ("faceLength", self.face_length, 0.75, 1.3),
            ("shoulderWidth", self.shoulder_width, 0.65, 1.4),
            ("limbSlimness", self.limb_slimness, 0.65, 1.35),
        ];
        for (name, val, lo, hi) in checks {
            if !val.is_finite() || val < lo || val > hi {
                return Err(format!(
                    "[CHECK] {}.{name} must be within [{lo}..={hi}] (got {val})",
                    ctx
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceTint {
    Skin,
    Shirt,
    Pants,
    Shoes,
    Hair,
}

#[derive(Debug, Clone)]
struct SkinnedSurface {
    tag: &'static str,
    mesh: MeshData,
    weights: Vec<Vec<BoneInfluence>>,
    cor_centers: Vec<Vec3>,
    tint: SurfaceTint,
    is_head_face: bool,
}

#[derive(Debug, Clone)]
pub struct UnifiedAnimeRig {
    props: RigProportions,
    rest_mats: Vec<Mat4>,
    surfaces: Vec<SkinnedSurface>,
    face_tex_key: u64,
    face_rgba: Vec<u8>,
}

fn fnv1a_u64(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn rest_bone_segments_22(rest: &WorldSkeleton) -> Vec<(Vec3, Vec3)> {
    let mut segs = Vec::with_capacity(BONE_COUNT);
    for b in BoneId::ALL {
        let p = rest.bone_pos(b);
        let tip = match b {
            BoneId::Root => p + Vec3::new(0.0, 0.05, 0.0),
            BoneId::Pelvis => rest.bone_pos(BoneId::SpineLower),
            BoneId::SpineLower => rest.bone_pos(BoneId::SpineUpper),
            BoneId::SpineUpper => rest.bone_pos(BoneId::Neck),
            BoneId::Neck => rest.bone_pos(BoneId::Head),
            BoneId::Head => p + Vec3::new(0.0, rest.props.head_radius * 1.6 * rest.scale, 0.0),
            BoneId::ClavicleL => rest.bone_pos(BoneId::UpperArmL),
            BoneId::UpperArmL => rest.bone_pos(BoneId::ForeArmL),
            BoneId::ForeArmL => rest.bone_pos(BoneId::HandL),
            BoneId::HandL => p + Vec3::new(0.0, -0.07 * rest.scale, 0.0),
            BoneId::ClavicleR => rest.bone_pos(BoneId::UpperArmR),
            BoneId::UpperArmR => rest.bone_pos(BoneId::ForeArmR),
            BoneId::ForeArmR => rest.bone_pos(BoneId::HandR),
            BoneId::HandR => p + Vec3::new(0.0, -0.07 * rest.scale, 0.0),
            BoneId::ThighL => rest.bone_pos(BoneId::ShinL),
            BoneId::ShinL => rest.bone_pos(BoneId::FootL),
            BoneId::FootL => rest.bone_pos(BoneId::ToeL),
            BoneId::ToeL => p + Vec3::new(0.0, 0.0, 0.05 * rest.scale),
            BoneId::ThighR => rest.bone_pos(BoneId::ShinR),
            BoneId::ShinR => rest.bone_pos(BoneId::FootR),
            BoneId::FootR => rest.bone_pos(BoneId::ToeR),
            BoneId::ToeR => p + Vec3::new(0.0, 0.0, 0.05 * rest.scale),
        };
        segs.push((p, tip));
    }
    segs
}

fn push_loft_tube(
    rings: &[(Vec3, f32, f32)],
    segs: usize,
    _cap_bottom: bool,
    _cap_top: bool,
) -> MeshData {
    use crate::parametric::forma_bridge::poly_mesh_to_mesh_data;

    let n_segs = segs.clamp(8, 64);
    let sections: Vec<(f64, Vec<(f64, f64)>)> = rings
        .iter()
        .map(|&(center, rx, rz)| {
            let pts = (0..n_segs)
                .map(|s| {
                    let a = (s as f64 / n_segs as f64) * std::f64::consts::TAU;
                    let (sa, ca) = a.sin_cos();
                    let fx = center.x as f64 + ca * rx as f64;
                    let fy = -(center.z as f64 + sa * rz as f64);
                    (fx, fy)
                })
                .collect();
            (center.y as f64, pts)
        })
        .collect();

    let (poly, _) = forma_core::primitives::make_loft_ext_profiled(
        &sections,
        n_segs,
        0.0,
        true,
        1,
        forma_core::KernelProfile::Enhanced,
        32_768,
    )
    .expect("forma_core loft tube");
    let mut mesh = poly_mesh_to_mesh_data(&poly);
    mesh.compute_welded_smooth_normals();
    mesh
}

fn push_limb_tube(points: &[(Vec3, f32)], segs: usize) -> MeshData {
    use crate::parametric::forma_bridge::{poly_mesh_to_mesh_data, y_up_to_z_up};

    let n_segs = segs.clamp(8, 64);
    let unit_circle: Vec<(f64, f64)> = (0..n_segs)
        .map(|s| {
            let a = (s as f64 / n_segs as f64) * std::f64::consts::TAU;
            (a.cos(), a.sin())
        })
        .collect();
    let path: Vec<forma_core::math::Vec3> = points
        .iter()
        .map(|&(p, _)| y_up_to_z_up(p.to_array()))
        .collect();
    let denom = (points.len().saturating_sub(1)).max(1) as f64;
    let scale_keys: Vec<(f64, f64)> = points
        .iter()
        .enumerate()
        .map(|(i, &(_, r))| (i as f64 / denom, (r as f64).max(0.005)))
        .collect();

    let poly = forma_core::enhanced::sweep::make_tapered_curve_sweep(
        &unit_circle,
        &path,
        &scale_keys,
        0.0,
        false,
        1,
    )
    .expect("forma_core tapered limb sweep");
    let mut mesh = poly_mesh_to_mesh_data(&poly);
    mesh.compute_welded_smooth_normals();
    mesh
}

fn build_sculpted_anime_head(
    rest: &WorldSkeleton,
    morphs: &AnimeMorphSpec,
) -> (MeshData, MeshData) {
    let head_p = rest.bone_pos(BoneId::Head);
    let r_base = rest.props.head_radius * morphs.head_ratio * rest.scale;
    let center = head_p + Vec3::new(0.0, r_base * 0.88, 0.0);
    let center_z = y_up_to_z_up(center.to_array());

    // 1. Anime head sculpted 100% via `forma_core` declarative geometry & deformer ops (Z-up: -Y is forward, +Z is up)
    let mut head_poly = forma_core::primitives::make_sphere(1.0, 28, 22, 1);
    head_poly.scale(FVec3::new(
        morphs.jaw_width.clamp(0.7, 1.35) as f64,
        1.0,
        morphs.face_length.clamp(0.75, 1.35) as f64,
    ));
    // Taper jaw/chin subtly along +Z (narrower chin at z=-1, fuller cranium at z=+1)
    if let Ok(tapered) = forma_core::deform::deform_simple(
        &head_poly,
        "taper",
        'z',
        0.0,
        (morphs.chin_sharpness * 0.28).clamp(0.0, 0.45) as f64,
        0,
        2,
    ) {
        head_poly = tapered;
    }
    // Declarative cheek fullness sculpt (left & right)
    let cheek_s = (morphs.cheek_fullness * 0.08).clamp(-0.08, 0.12) as f64;
    if cheek_s.abs() > 1e-4 {
        for side in [-1.0f64, 1.0f64] {
            if let Ok(sculpted) = forma_core::deform::deform_sculpt(
                &head_poly,
                forma_core::deform::SculptMode::Inflate,
                FVec3::new(side * 0.48, -0.68, -0.22),
                0.42,
                cheek_s,
                FVec3::new(side * 0.6, -0.8, 0.0),
                0,
                3,
            ) {
                head_poly = sculpted;
            }
        }
    }
    // Subtle optical eye socket concave recesses on front hemisphere (-Y in Forma Z-up)
    for side in [-1.0f64, 1.0f64] {
        head_poly = forma_core::enhanced::surfaces::deform_ellipsoid_recess(
            &head_poly,
            FVec3::new(side * 0.36, -0.86, 0.03),
            FVec3::new(0.24, 0.32, 0.22),
            FVec3::new(0.0, 1.0, 0.0),
            0.055,
        );
    }
    forma_core::enhanced::surfaces::apply_planar_front_uvs(
        &mut head_poly,
        FVec3::ZERO,
        0.92,
        -0.96,
        0.96,
        [0.02, 0.02],
    );
    head_poly.scale(FVec3::new(r_base as f64, r_base as f64, r_base as f64));
    head_poly.translate(center_z);
    let head = poly_mesh_to_mesh_data(&head_poly);

    // 2. Layered hair volume shell sculpted 100% via `forma_core` halfspace opening + flare
    let mut hair_poly = forma_core::primitives::make_sphere(1.0, 24, 18, 4);
    hair_poly = forma_core::enhanced::surfaces::deform_halfspace_profile(
        &hair_poly,
        FVec3::ZERO,
        FVec3::new(0.0, -1.0, 0.0), // front face window along -Y (Y-up +Z)
        0.22,
        0.14,
        FVec3::new(1.08, 1.05, 1.24),
    );
    forma_core::enhanced::surfaces::apply_spherical_uvs(&mut hair_poly);
    let hr = (r_base * 1.10) as f64;
    hair_poly.scale(FVec3::new(hr, hr, hr));
    hair_poly.translate(center_z);
    let hair = poly_mesh_to_mesh_data(&hair_poly);
    (head, hair)
}

impl UnifiedAnimeRig {
    pub fn build(actor_id: &str, props: RigProportions, morphs: &AnimeMorphSpec) -> Self {
        let rest = WorldSkeleton::solve(&SkeletonPose::default(), props, 1.0);
        let rest_mats: Vec<Mat4> = BoneId::ALL
            .iter()
            .map(|&b| Mat4::from_rotation_translation(rest.bone_rot(b), rest.bone_pos(b)))
            .collect();
        let segs = rest_bone_segments_22(&rest);

        let pelvis = rest.bone_pos(BoneId::Pelvis);
        let sp_low = rest.bone_pos(BoneId::SpineLower);
        let sp_up = rest.bone_pos(BoneId::SpineUpper);
        let neck = rest.bone_pos(BoneId::Neck);
        let head = rest.bone_pos(BoneId::Head);
        let sw = morphs.shoulder_width;
        let ls = morphs.limb_slimness;

        let torso = push_loft_tube(
            &[
                (pelvis + Vec3::new(0.0, -0.04, 0.0), 0.115 * ls, 0.088 * ls),
                (sp_low, 0.095 * ls, 0.075 * ls),
                (sp_up, 0.135 * sw, 0.092 * ls),
                (neck, 0.056 * ls, 0.054 * ls),
            ],
            18,
            true,
            true,
        );
        let neck_tube = push_loft_tube(
            &[
                (neck + Vec3::new(0.0, -0.02, 0.0), 0.048 * ls, 0.046 * ls),
                (head + Vec3::new(0.0, 0.04, 0.0), 0.042 * ls, 0.042 * ls),
            ],
            14,
            true,
            true,
        );
        let leg_l = push_limb_tube(
            &[
                (rest.bone_pos(BoneId::ThighL), 0.072 * ls),
                (
                    (rest.bone_pos(BoneId::ThighL) + rest.bone_pos(BoneId::ShinL)) * 0.5,
                    0.062 * ls,
                ),
                (rest.bone_pos(BoneId::ShinL), 0.052 * ls),
                (rest.bone_pos(BoneId::FootL), 0.040 * ls),
            ],
            14,
        );
        let leg_r = push_limb_tube(
            &[
                (rest.bone_pos(BoneId::ThighR), 0.072 * ls),
                (
                    (rest.bone_pos(BoneId::ThighR) + rest.bone_pos(BoneId::ShinR)) * 0.5,
                    0.062 * ls,
                ),
                (rest.bone_pos(BoneId::ShinR), 0.052 * ls),
                (rest.bone_pos(BoneId::FootR), 0.040 * ls),
            ],
            14,
        );
        let arm_l = push_limb_tube(
            &[
                (rest.bone_pos(BoneId::UpperArmL), 0.050 * ls),
                (rest.bone_pos(BoneId::ForeArmL), 0.042 * ls),
                (rest.bone_pos(BoneId::HandL), 0.034 * ls),
                (
                    rest.bone_pos(BoneId::HandL) + Vec3::new(0.0, -0.065, 0.0),
                    0.024 * ls,
                ),
            ],
            12,
        );
        let arm_r = push_limb_tube(
            &[
                (rest.bone_pos(BoneId::UpperArmR), 0.050 * ls),
                (rest.bone_pos(BoneId::ForeArmR), 0.042 * ls),
                (rest.bone_pos(BoneId::HandR), 0.034 * ls),
                (
                    rest.bone_pos(BoneId::HandR) + Vec3::new(0.0, -0.065, 0.0),
                    0.024 * ls,
                ),
            ],
            12,
        );
        let shoe_l = push_loft_tube(
            &[
                (
                    rest.bone_pos(BoneId::FootL) + Vec3::new(0.0, -0.045, 0.035),
                    0.052 * ls,
                    0.095,
                ),
                (
                    rest.bone_pos(BoneId::FootL) + Vec3::new(0.0, 0.015, 0.015),
                    0.044 * ls,
                    0.070,
                ),
            ],
            14,
            true,
            true,
        );
        let shoe_r = push_loft_tube(
            &[
                (
                    rest.bone_pos(BoneId::FootR) + Vec3::new(0.0, -0.045, 0.035),
                    0.052 * ls,
                    0.095,
                ),
                (
                    rest.bone_pos(BoneId::FootR) + Vec3::new(0.0, 0.015, 0.015),
                    0.044 * ls,
                    0.070,
                ),
            ],
            14,
            true,
            true,
        );
        let (head_mesh, hair_mesh) = build_sculpted_anime_head(&rest, morphs);

        let raw_parts: [(&'static str, MeshData, SurfaceTint, bool); 10] = [
            ("torso", torso, SurfaceTint::Shirt, false),
            ("neck", neck_tube, SurfaceTint::Skin, false),
            ("arm_l", arm_l, SurfaceTint::Skin, false),
            ("arm_r", arm_r, SurfaceTint::Skin, false),
            ("leg_l", leg_l, SurfaceTint::Pants, false),
            ("leg_r", leg_r, SurfaceTint::Pants, false),
            ("shoe_l", shoe_l, SurfaceTint::Shoes, false),
            ("shoe_r", shoe_r, SurfaceTint::Shoes, false),
            ("head", head_mesh, SurfaceTint::Skin, true),
            ("hair", hair_mesh, SurfaceTint::Hair, false),
        ];

        let all_22: Vec<usize> = (0..BONE_COUNT).collect();
        let surfaces = raw_parts
            .into_iter()
            .map(|(tag, mesh, tint, is_head_face)| {
                let weights = if is_head_face || tag == "hair" {
                    vec![
                        vec![BoneInfluence {
                            bone_idx: BoneId::Head.idx(),
                            weight: 1.0
                        }];
                        mesh.vertices.len()
                    ]
                } else {
                    compute_auto_skin_weights_geodesic(&mesh, &segs, &all_22, 20)
                };
                let cor_centers = precompute_cor_centers_general(&mesh, &weights, &rest_mats);
                SkinnedSurface {
                    tag,
                    mesh,
                    weights,
                    cor_centers,
                    tint,
                    is_head_face,
                }
            })
            .collect();

        let paint_spec = PaintSpec {
            version: 1,
            size: [256, 256],
            ops: vec![
                PaintOp::Fill {
                    color: "#FFFFFF".into(),
                },
                PaintOp::FacePreset {
                    eye_style: morphs.eye_style.clone().unwrap_or_else(|| "anime".into()),
                    iris_color: morphs
                        .iris_color
                        .clone()
                        .unwrap_or_else(|| "#355c9a".into()),
                    lash_weight: 1.15,
                    blush_strength: 0.45,
                    brow_angle: 0.0,
                    mouth_shape: morphs.mouth_shape.clone().unwrap_or_else(|| "smile".into()),
                    face_look: None,
                },
            ],
        };
        let face_rgba = paint_to_rgba(&paint_spec).unwrap_or_else(|_| vec![255u8; 256 * 256 * 4]);
        let face_tex_key = fnv1a_u64(&format!(
            "uface:{}:{}:{}:{}",
            actor_id,
            morphs.iris_color.as_deref().unwrap_or(""),
            morphs.mouth_shape.as_deref().unwrap_or(""),
            morphs.eye_style.as_deref().unwrap_or("")
        ));

        Self {
            props,
            rest_mats,
            surfaces,
            face_tex_key,
            face_rgba,
        }
    }

    pub fn emit_draw_items(
        &self,
        actor_id: &str,
        skel: &WorldSkeleton,
        style: &CharacterStyle,
        hide: [bool; 4],
        renderer: &mut RigRenderer,
        out: &mut Vec<DrawItem>,
    ) {
        if !renderer.has_texture(self.face_tex_key) {
            renderer.upload_rgba_texture(self.face_tex_key, 256, 256, &self.face_rgba);
        }
        let posed_mats: Vec<Mat4> = BoneId::ALL
            .iter()
            .map(|&b| Mat4::from_rotation_translation(skel.bone_rot(b), skel.bone_pos(b)))
            .collect();
        let head_fwd = (skel.bone_rot(BoneId::Head) * Vec3::Z).normalize_or_zero();
        let scale_mat = Mat4::from_scale(Vec3::splat(skel.scale.max(0.2)));
        let _ = (self.props, &scale_mat);

        for surf in &self.surfaces {
            // Blueprint garment/hair parts replace the mannequin surface; hidden
            // shirt/pants fall back to skin so the body reads as a crop top/shorts gap.
            let tint = match surf.tint {
                SurfaceTint::Shirt if hide[0] => SurfaceTint::Skin,
                SurfaceTint::Pants if hide[1] => SurfaceTint::Skin,
                t => t,
            };
            if (surf.tint == SurfaceTint::Hair && hide[2])
                || (surf.tint == SurfaceTint::Shoes && hide[3])
            {
                continue;
            }
            let deformed = skin_mesh_cor_general_with_centers(
                &surf.mesh,
                &surf.weights,
                &self.rest_mats,
                &posed_mats,
                &surf.cor_centers,
            );
            let mesh_key = fnv1a_u64(&format!("unified:{}:{}", actor_id, surf.tag));
            renderer.upload_mesh(mesh_key, &deformed);
            let base_color = match tint {
                SurfaceTint::Skin => style.skin,
                SurfaceTint::Shirt => style.shirt,
                SurfaceTint::Pants => style.pants,
                SurfaceTint::Shoes => style.shoes,
                SurfaceTint::Hair => style.hair,
            };
            if surf.is_head_face {
                out.push(DrawItem {
                    mesh_key,
                    model: Mat4::IDENTITY,
                    base_color,
                    shadow_color: derive_cel_shadow(base_color),
                    outline_color: style.outline,
                    outline_width: 0.011,
                    rim_strength: 0.55,
                    fog_strength: 0.15,
                    texture_key: Some(self.face_tex_key),
                    kind: DrawKind::MToon,
                    mtoon_params: [head_fwd.x, head_fwd.z, 0.0, 2.0],
                    ..Default::default()
                });
            } else {
                out.push(DrawItem {
                    mesh_key,
                    model: Mat4::IDENTITY,
                    base_color,
                    shadow_color: derive_cel_shadow(base_color),
                    outline_color: style.outline,
                    outline_width: 0.012,
                    rim_strength: 0.52,
                    fog_strength: 0.15,
                    texture_key: None,
                    kind: DrawKind::Toon,
                    ..Default::default()
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_presets::resolve_character_style;

    #[test]
    fn unified_anime_rig_builds_deforms_and_rejects_bad_morphs() {
        let mut bad = AnimeMorphSpec::default();
        bad.head_ratio = 3.2;
        assert!(bad.validate("actor").unwrap_err().contains("[CHECK]"));

        let morphs = AnimeMorphSpec {
            head_ratio: 1.05,
            cheek_fullness: 0.3,
            chin_sharpness: 0.7,
            ..Default::default()
        };
        morphs.validate("actor").expect("valid morphs");

        let rig = UnifiedAnimeRig::build("aria", RigProportions::anime_hero(), &morphs);
        let style = resolve_character_style("aria", None).expect("aria style");
        let skel =
            WorldSkeleton::solve(&SkeletonPose::default(), RigProportions::anime_hero(), 1.0);
        let mut renderer = RigRenderer::new().expect("renderer");
        let mut items = Vec::new();
        rig.emit_draw_items("aria", &skel, &style, [false; 4], &mut renderer, &mut items);
        assert_eq!(items.len(), 10);
        assert!(items
            .iter()
            .any(|d| d.mtoon_params[3] > 1.5 && d.texture_key.is_some()));
    }
}
