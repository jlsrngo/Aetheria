//! Blender-Lite Pillar 2: Unified single-skinned 22-bone anime character mesh + shape-key morphs.
//!
//! Replaces segmented ball-and-capsule primitives with continuous seam-welded DQS-skinned torso/limbs,
//! morph-driven sculpted anime head (`headRatio`, `cheekFullness`, `chinSharpness`, `jawWidth`, `faceLength`),
//! spherical shading normals + front planar face UV `[0,1]` for NprV2 360° SDF face shadow curves.

use crate::auto_weight::{compute_auto_skin_weights, skin_mesh_dqs_general, AutoWeightMode};
use crate::character_presets::CharacterStyle;
use crate::decal_paint::{paint_to_rgba, PaintOp, PaintSpec};
use crate::mesh::{MeshData, Vertex};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::derive_cel_shadow;
use crate::skeleton::{BoneId, RigProportions, SkeletonPose, WorldSkeleton, BONE_COUNT};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use crate::skin25d::BoneInfluence;
use std::f32::consts::TAU;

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

fn default_one() -> f32 { 1.0 }
fn default_cheek() -> f32 { 0.15 }
fn default_chin() -> f32 { 0.45 }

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
                    "[PERIKSA] {}.{name} harus dalam rentang [{lo}..={hi}] (dapat {val})",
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
    cap_bottom: bool,
    cap_top: bool,
) -> MeshData {
    let mut vertices = Vec::with_capacity(rings.len() * segs + 2);
    let mut indices = Vec::with_capacity(rings.len() * segs * 6);
    for (r_idx, &(center, rx, rz)) in rings.iter().enumerate() {
        let v = if rings.len() > 1 { r_idx as f32 / (rings.len() - 1) as f32 } else { 0.0 };
        for s in 0..segs {
            let a = (s as f32 / segs as f32) * TAU;
            let (sa, ca) = a.sin_cos();
            let pos = Vec3::new(center.x + ca * rx, center.y, center.z + sa * rz);
            let n = Vec3::new(ca / rx.max(1e-4), 0.15, sa / rz.max(1e-4)).normalize();
            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [s as f32 / segs as f32, v],
            });
        }
    }
    for r in 0..rings.len().saturating_sub(1) {
        let row0 = (r * segs) as u32;
        let row1 = ((r + 1) * segs) as u32;
        for s in 0..segs {
            let s1 = (s + 1) % segs;
            let i00 = row0 + s as u32;
            let i01 = row0 + s1 as u32;
            let i10 = row1 + s as u32;
            let i11 = row1 + s1 as u32;
            indices.extend_from_slice(&[i00, i01, i11, i00, i11, i10]);
        }
    }
    if cap_bottom && !rings.is_empty() {
        let c_idx = vertices.len() as u32;
        let c = rings[0].0;
        vertices.push(Vertex {
            pos: c.to_array(),
            normal: [0.0, -1.0, 0.0],
            smooth_normal: [0.0, -1.0, 0.0],
            uv: [0.5, 0.0],
        });
        for s in 0..segs {
            let s1 = (s + 1) % segs;
            indices.extend_from_slice(&[c_idx, s1 as u32, s as u32]);
        }
    }
    if cap_top && !rings.is_empty() {
        let top_row = ((rings.len() - 1) * segs) as u32;
        let c_idx = vertices.len() as u32;
        let c = rings[rings.len() - 1].0;
        vertices.push(Vertex {
            pos: c.to_array(),
            normal: [0.0, 1.0, 0.0],
            smooth_normal: [0.0, 1.0, 0.0],
            uv: [0.5, 1.0],
        });
        for s in 0..segs {
            let s1 = (s + 1) % segs;
            indices.extend_from_slice(&[c_idx, top_row + s as u32, top_row + s1 as u32]);
        }
    }
    let mut mesh = MeshData { vertices, indices };
    mesh.compute_welded_smooth_normals();
    mesh
}

fn push_limb_tube(points: &[(Vec3, f32)], segs: usize) -> MeshData {
    let mut vertices = Vec::with_capacity(points.len() * segs + 2);
    let mut indices = Vec::with_capacity(points.len() * segs * 6);
    for (r_idx, &(p, rad)) in points.iter().enumerate() {
        let tangent = if r_idx + 1 < points.len() {
            (points[r_idx + 1].0 - p).normalize_or_zero()
        } else {
            (p - points[r_idx - 1].0).normalize_or_zero()
        };
        let t = if tangent.length_squared() < 1e-6 { Vec3::Y } else { tangent };
        let up_ref = if t.x.abs() < 0.85 { Vec3::X } else { Vec3::Z };
        let b1 = t.cross(up_ref).normalize();
        let b2 = t.cross(b1).normalize();
        let v = if points.len() > 1 { r_idx as f32 / (points.len() - 1) as f32 } else { 0.0 };
        for s in 0..segs {
            let a = (s as f32 / segs as f32) * TAU;
            let (sa, ca) = a.sin_cos();
            let dir = b1 * ca + b2 * sa;
            let pos = p + dir * rad;
            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: dir.to_array(),
                smooth_normal: dir.to_array(),
                uv: [s as f32 / segs as f32, v],
            });
        }
    }
    for r in 0..points.len().saturating_sub(1) {
        let row0 = (r * segs) as u32;
        let row1 = ((r + 1) * segs) as u32;
        for s in 0..segs {
            let s1 = (s + 1) % segs;
            indices.extend_from_slice(&[
                row0 + s as u32, row0 + s1 as u32, row1 + s1 as u32,
                row0 + s as u32, row1 + s1 as u32, row1 + s as u32,
            ]);
        }
    }
    let last_row = ((points.len() - 1) * segs) as u32;
    let c0 = vertices.len() as u32;
    vertices.push(Vertex { pos: points[0].0.to_array(), normal: [0.0, 1.0, 0.0], smooth_normal: [0.0, 1.0, 0.0], uv: [0.5, 0.0] });
    let c1 = vertices.len() as u32;
    vertices.push(Vertex { pos: points[points.len() - 1].0.to_array(), normal: [0.0, -1.0, 0.0], smooth_normal: [0.0, -1.0, 0.0], uv: [0.5, 1.0] });
    for s in 0..segs {
        let s1 = (s + 1) % segs;
        indices.extend_from_slice(&[c0, s1 as u32, s as u32]);
        indices.extend_from_slice(&[c1, last_row + s as u32, last_row + s1 as u32]);
    }
    let mut mesh = MeshData { vertices, indices };
    mesh.compute_welded_smooth_normals();
    mesh
}

fn build_sculpted_anime_head(rest: &WorldSkeleton, morphs: &AnimeMorphSpec) -> (MeshData, MeshData) {
    let head_p = rest.bone_pos(BoneId::Head);
    let r_base = rest.props.head_radius * morphs.head_ratio * rest.scale;
    let center = head_p + Vec3::new(0.0, r_base * 0.88, 0.0);

    let mut head = crate::mesh::uv_sphere(1.0, 22, 28);
    for v in &mut head.vertices {
        let mut p = Vec3::from(v.pos);
        // Morph-key anime jaw taper, cheek fullness, chin sharpness & optical eye indentations
        if p.y < 0.0 {
            let low = (-p.y).clamp(0.0, 1.0);
            p.x *= morphs.jaw_width * (1.0 - morphs.chin_sharpness * 0.42 * low);
            p.y *= morphs.face_length;
            p.z *= 1.0 - 0.14 * low * morphs.chin_sharpness;
            if p.z > 0.15 {
                let cheek = (1.0 - (p.y + 0.22).abs() * 2.5).clamp(0.0, 1.0) * (p.x.abs() * 1.4).clamp(0.0, 1.0);
                p.x += p.x.signum() * morphs.cheek_fullness * 0.12 * cheek;
                p.z += morphs.cheek_fullness * 0.08 * cheek;
            }
        }
        // Subtle optical eye socket concave sculpting on front hemisphere
        if p.z > 0.45 && p.y > -0.18 && p.y < 0.24 {
            let ex = p.x.abs();
            if ex > 0.16 && ex < 0.56 {
                let d_eye = ((ex - 0.36).powi(2) * 8.0 + (p.y - 0.03).powi(2) * 14.0).clamp(0.0, 1.0);
                p.z -= (1.0 - d_eye) * 0.055;
            }
        }
        // Planar front UV [0,1] for clean 2D FacePreset sheet, outer back mapped to blank skin margin
        let u = if p.z > 0.1 { (p.x * 0.55 + 0.5).clamp(0.06, 0.94) } else { 0.02 };
        let uv_v = if p.z > 0.1 { (0.52 - p.y * 0.52).clamp(0.06, 0.94) } else { 0.02 };
        let sphere_n = p.normalize_or_zero();
        v.pos = (center + p * r_base).to_array();
        v.uv = [u, uv_v];
        v.normal = sphere_n.to_array();
        v.smooth_normal = sphere_n.to_array();
    }

    // Layered sculpted hair volume shell (back + crown + side locks)
    let mut hair = crate::mesh::uv_sphere(1.0, 18, 24);
    for v in &mut hair.vertices {
        let mut p = Vec3::from(v.pos);
        if p.z > 0.22 && p.y < 0.32 {
            // Pull open face window; leave tapered sideburn fringes
            let fringe = if p.x.abs() > 0.62 { 0.96 } else { 0.18 };
            p.z = p.z.min(fringe);
        }
        if p.y < -0.1 && p.z < 0.1 {
            p.y *= 1.35; // anime back hair silhouette flare
            p.x *= 1.08;
        }
        p *= r_base * 1.10;
        let world_p = center + p;
        v.pos = world_p.to_array();
    }
    hair.compute_welded_smooth_normals();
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
                ((rest.bone_pos(BoneId::ThighL) + rest.bone_pos(BoneId::ShinL)) * 0.5, 0.062 * ls),
                (rest.bone_pos(BoneId::ShinL), 0.052 * ls),
                (rest.bone_pos(BoneId::FootL), 0.040 * ls),
            ],
            14,
        );
        let leg_r = push_limb_tube(
            &[
                (rest.bone_pos(BoneId::ThighR), 0.072 * ls),
                ((rest.bone_pos(BoneId::ThighR) + rest.bone_pos(BoneId::ShinR)) * 0.5, 0.062 * ls),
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
                (rest.bone_pos(BoneId::HandL) + Vec3::new(0.0, -0.065, 0.0), 0.024 * ls),
            ],
            12,
        );
        let arm_r = push_limb_tube(
            &[
                (rest.bone_pos(BoneId::UpperArmR), 0.050 * ls),
                (rest.bone_pos(BoneId::ForeArmR), 0.042 * ls),
                (rest.bone_pos(BoneId::HandR), 0.034 * ls),
                (rest.bone_pos(BoneId::HandR) + Vec3::new(0.0, -0.065, 0.0), 0.024 * ls),
            ],
            12,
        );
        let shoe_l = push_loft_tube(
            &[
                (rest.bone_pos(BoneId::FootL) + Vec3::new(0.0, -0.045, 0.035), 0.052 * ls, 0.095),
                (rest.bone_pos(BoneId::FootL) + Vec3::new(0.0, 0.015, 0.015), 0.044 * ls, 0.070),
            ],
            14,
            true,
            true,
        );
        let shoe_r = push_loft_tube(
            &[
                (rest.bone_pos(BoneId::FootR) + Vec3::new(0.0, -0.045, 0.035), 0.052 * ls, 0.095),
                (rest.bone_pos(BoneId::FootR) + Vec3::new(0.0, 0.015, 0.015), 0.044 * ls, 0.070),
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
                    vec![vec![BoneInfluence { bone_idx: BoneId::Head.idx(), weight: 1.0 }]; mesh.vertices.len()]
                } else {
                    compute_auto_skin_weights(&mesh.vertices, &segs, &all_22, AutoWeightMode::Heat)
                };
                SkinnedSurface { tag, mesh, weights, tint, is_head_face }
            })
            .collect();

        let paint_spec = PaintSpec {
            version: 1,
            size: [256, 256],
            ops: vec![
                PaintOp::Fill { color: "#FFFFFF".into() },
                PaintOp::FacePreset {
                    eye_style: morphs.eye_style.clone().unwrap_or_else(|| "anime".into()),
                    iris_color: morphs.iris_color.clone().unwrap_or_else(|| "#355c9a".into()),
                    lash_weight: 1.15,
                    blush_strength: 0.45,
                    brow_angle: 0.0,
                    mouth_shape: morphs.mouth_shape.clone().unwrap_or_else(|| "smile".into()),
                },
            ],
        };
        let face_rgba = paint_to_rgba(&paint_spec)
            .unwrap_or_else(|_| vec![255u8; 256 * 256 * 4]);
        let face_tex_key = fnv1a_u64(&format!(
            "uface:{}:{}:{}:{}",
            actor_id,
            morphs.iris_color.as_deref().unwrap_or(""),
            morphs.mouth_shape.as_deref().unwrap_or(""),
            morphs.eye_style.as_deref().unwrap_or("")
        ));

        Self { props, rest_mats, surfaces, face_tex_key, face_rgba }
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
            let deformed = skin_mesh_dqs_general(&surf.mesh, &surf.weights, &self.rest_mats, &posed_mats);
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
        assert!(bad.validate("actor").unwrap_err().contains("[PERIKSA]"));

        let morphs = AnimeMorphSpec { head_ratio: 1.05, cheek_fullness: 0.3, chin_sharpness: 0.7, ..Default::default() };
        morphs.validate("actor").expect("valid morphs");

        let rig = UnifiedAnimeRig::build("aria", RigProportions::anime_hero(), &morphs);
        let style = resolve_character_style("aria", None).expect("aria style");
        let skel = WorldSkeleton::solve(&SkeletonPose::default(), RigProportions::anime_hero(), 1.0);
        let mut renderer = RigRenderer::new().expect("renderer");
        let mut items = Vec::new();
        rig.emit_draw_items("aria", &skel, &style, [false; 4], &mut renderer, &mut items);
        assert_eq!(items.len(), 10);
        assert!(items.iter().any(|d| d.mtoon_params[3] > 1.5 && d.texture_key.is_some()));
    }
}
