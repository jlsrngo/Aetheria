//! Procedural articulated 5-finger hand emitter (palm + 2-phalanx thumb + 4 jointed fingers)
//! supporting declarative LLM hand poses (`relaxed`, `open`/`wave`, `fist`/`grip`, `point`,
//! `peace`, `clasp`) on top of the existing `MESH_SPHERE` & `MESH_LIMB_UNIT` cel-shaded meshes.

use crate::character::{MESH_LIMB_UNIT, MESH_SPHERE};
use crate::renderer::{DrawItem, DrawKind};
use crate::schema::derive_cel_shadow;
use crate::skeleton::WorldSkeleton;
use glam::{Mat3, Mat4, Quat, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HandPose {
    #[default]
    Relaxed,
    Open,
    Fist,
    Grip,
    Point,
    Peace,
    Clasp,
}

impl HandPose {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "relaxed" | "idle" | "default" | "natural" => Some(Self::Relaxed),
            "open" | "wave" | "spread" | "hi" | "sapa" => Some(Self::Open),
            "fist" | "punch" | "kepal" => Some(Self::Fist),
            "grip" | "hold" | "grab" | "genggam" => Some(Self::Grip),
            "point" | "tunjuk" => Some(Self::Point),
            "peace" | "victory" | "v" => Some(Self::Peace),
            "clasp" | "interlace" | "pray" | "genggam_dua" => Some(Self::Clasp),
            _ => None,
        }
    }
}

/// Resolves left & right `HandPose` from explicit beat fields, active upper-body gesture,
/// or proximity-based automatic hand clasping when both hands meet in front of the torso.
pub fn resolve_hand_poses(
    upper_action: Option<&str>,
    explicit_both: Option<&str>,
    explicit_l: Option<&str>,
    explicit_r: Option<&str>,
    hands_dist_m: f32,
    scale: f32,
) -> (HandPose, HandPose) {
    let both = explicit_both.and_then(HandPose::parse);
    let mut hl = explicit_l.and_then(HandPose::parse).or(both);
    let mut hr = explicit_r.and_then(HandPose::parse).or(both);

    if hl.is_none() && hr.is_none() && hands_dist_m < 0.135 * scale.max(0.2) {
        return (HandPose::Clasp, HandPose::Clasp);
    }

    if let Some(up) = upper_action.map(|u| u.trim().to_ascii_lowercase()) {
        match up.as_str() {
            "wave" => {
                hr.get_or_insert(HandPose::Open);
            }
            "point" => {
                hr.get_or_insert(HandPose::Point);
            }
            "hold_prop" => {
                hr.get_or_insert(HandPose::Grip);
            }
            "talk_gesture" | "shrug" => {
                hl.get_or_insert(HandPose::Open);
                hr.get_or_insert(HandPose::Open);
            }
            _ => {}
        }
    }

    (
        hl.unwrap_or(HandPose::Relaxed),
        hr.unwrap_or(HandPose::Relaxed),
    )
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct FingerAngles {
    pub splay: f32,
    pub curl_prox: f32,
    pub curl_dist: f32,
}

pub(crate) fn finger_profile(pose: HandPose) -> ([FingerAngles; 4], (f32, f32, f32)) {
    // Returns ([index, middle, ring, pinky], (thumb_abduct, thumb_curl_prox, thumb_curl_dist))
    match pose {
        HandPose::Open => (
            [
                FingerAngles {
                    splay: 0.19,
                    curl_prox: 0.08,
                    curl_dist: 0.08,
                },
                FingerAngles {
                    splay: 0.06,
                    curl_prox: 0.06,
                    curl_dist: 0.06,
                },
                FingerAngles {
                    splay: -0.06,
                    curl_prox: 0.08,
                    curl_dist: 0.08,
                },
                FingerAngles {
                    splay: -0.20,
                    curl_prox: 0.10,
                    curl_dist: 0.10,
                },
            ],
            (0.68, 0.12, 0.10),
        ),
        HandPose::Relaxed => (
            [
                FingerAngles {
                    splay: 0.06,
                    curl_prox: 0.34,
                    curl_dist: 0.36,
                },
                FingerAngles {
                    splay: 0.01,
                    curl_prox: 0.42,
                    curl_dist: 0.44,
                },
                FingerAngles {
                    splay: -0.03,
                    curl_prox: 0.50,
                    curl_dist: 0.52,
                },
                FingerAngles {
                    splay: -0.08,
                    curl_prox: 0.58,
                    curl_dist: 0.60,
                },
            ],
            (0.45, 0.38, 0.34),
        ),
        HandPose::Fist | HandPose::Grip => (
            [
                FingerAngles {
                    splay: 0.02,
                    curl_prox: 1.38,
                    curl_dist: 1.48,
                },
                FingerAngles {
                    splay: 0.0,
                    curl_prox: 1.42,
                    curl_dist: 1.52,
                },
                FingerAngles {
                    splay: -0.02,
                    curl_prox: 1.44,
                    curl_dist: 1.54,
                },
                FingerAngles {
                    splay: -0.05,
                    curl_prox: 1.46,
                    curl_dist: 1.56,
                },
            ],
            (0.18, 1.05, 1.15),
        ),
        HandPose::Clasp => (
            [
                FingerAngles {
                    splay: 0.09,
                    curl_prox: 0.88,
                    curl_dist: 0.96,
                },
                FingerAngles {
                    splay: 0.03,
                    curl_prox: 0.94,
                    curl_dist: 1.02,
                },
                FingerAngles {
                    splay: -0.03,
                    curl_prox: 0.98,
                    curl_dist: 1.06,
                },
                FingerAngles {
                    splay: -0.09,
                    curl_prox: 1.02,
                    curl_dist: 1.10,
                },
            ],
            (0.32, 0.72, 0.82),
        ),
        HandPose::Point => (
            [
                FingerAngles {
                    splay: 0.03,
                    curl_prox: 0.04,
                    curl_dist: 0.04,
                },
                FingerAngles {
                    splay: 0.0,
                    curl_prox: 1.40,
                    curl_dist: 1.48,
                },
                FingerAngles {
                    splay: -0.02,
                    curl_prox: 1.44,
                    curl_dist: 1.52,
                },
                FingerAngles {
                    splay: -0.05,
                    curl_prox: 1.48,
                    curl_dist: 1.56,
                },
            ],
            (0.15, 0.95, 1.05),
        ),
        HandPose::Peace => (
            [
                FingerAngles {
                    splay: 0.22,
                    curl_prox: 0.05,
                    curl_dist: 0.05,
                },
                FingerAngles {
                    splay: -0.16,
                    curl_prox: 0.05,
                    curl_dist: 0.05,
                },
                FingerAngles {
                    splay: -0.04,
                    curl_prox: 1.42,
                    curl_dist: 1.50,
                },
                FingerAngles {
                    splay: -0.08,
                    curl_prox: 1.46,
                    curl_dist: 1.54,
                },
            ],
            (0.16, 1.00, 1.10),
        ),
    }
}

fn hand_toon(mesh_key: u64, model: Mat4, skin: [f32; 4], ol: [f32; 4], ow: f32) -> DrawItem {
    DrawItem {
        mesh_key,
        model,
        base_color: skin,
        shadow_color: derive_cel_shadow(skin),
        outline_color: ol,
        outline_width: ow,
        rim_strength: 0.35,
        fog_strength: 0.0,
        texture_key: None,
        kind: DrawKind::Toon,
        ..Default::default()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HandEmitParams {
    pub elbow_pos: Vec3,
    pub wrist_pos: Vec3,
    pub side_sign: f32,
    pub pose: HandPose,
    pub char_fwd: Vec3,
    pub char_right: Vec3,
    pub skin: [f32; 4],
    pub outline: [f32; 4],
    pub outline_width: f32,
    pub scale: f32,
}

/// Emits a sculpted palm, opposable 2-segment thumb, and 4 articulated 2-segment fingers.
/// `side_sign`: `-1.0` for Left hand (`-X`), `+1.0` for Right hand (`+X`).
pub fn emit_articulated_hand(p: &HandEmitParams, out: &mut Vec<DrawItem>) {
    let HandEmitParams {
        elbow_pos: p_el,
        wrist_pos: p_wr,
        side_sign,
        pose,
        char_fwd,
        char_right,
        skin,
        outline: ol,
        outline_width: ow,
        scale: s,
    } = *p;
    let v_along = (p_wr - p_el).normalize_or_zero();
    let v_along = if v_along.length_squared() > 0.5 {
        v_along
    } else {
        Vec3::NEG_Y
    };

    // Choose natural palm-facing direction per pose (inward for relaxed/grip/clasp, forward for wave/peace)
    let inward = -side_sign * char_right;
    let desired_palm = match pose {
        HandPose::Open | HandPose::Peace | HandPose::Point => {
            (char_fwd * 0.85 + inward * 0.25).normalize()
        }
        HandPose::Clasp => (inward * 0.72 - char_fwd * 0.68).normalize(),
        HandPose::Relaxed | HandPose::Fist | HandPose::Grip => {
            (inward * 0.82 + char_fwd * 0.30).normalize()
        }
    };
    let mut n_palm = desired_palm - v_along * desired_palm.dot(v_along);
    if n_palm.length_squared() < 1e-4 {
        let fb = if v_along.z.abs() < 0.85 {
            char_fwd
        } else {
            inward
        };
        n_palm = fb - v_along * fb.dot(v_along);
    }
    n_palm = n_palm.normalize_or_zero();
    let u_lat = (n_palm.cross(v_along).normalize_or_zero() * side_sign).normalize_or_zero();
    // Rebuild orthogonal palm normal in case of tiny numerical drift
    let n_palm = (v_along.cross(u_lat * side_sign)).normalize_or_zero();

    // Basis matrix: X = u_lat (thumb side), Y = v_along (wrist->tip), Z = n_palm (palm normal)
    let hand_rot = Quat::from_mat3(&Mat3::from_cols(u_lat, v_along, n_palm)).normalize();

    // 1. Wrist joint cap + sculpted flattened palm
    out.push(hand_toon(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(Vec3::splat(0.030 * s), hand_rot, p_wr),
        skin,
        ol,
        ow * 0.35,
    ));
    let palm_center = p_wr + v_along * (0.044 * s);
    out.push(hand_toon(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(
            Vec3::new(0.045 * s, 0.048 * s, 0.022 * s),
            hand_rot,
            palm_center,
        ),
        skin,
        ol,
        ow * 0.55,
    ));

    let (fingers, (th_abd, th_c1, th_c2)) = finger_profile(pose);

    // 2. Four articulated 2-phalanx fingers (Index, Middle, Ring, Pinky)
    let lat_offsets = [0.029f32, 0.010, -0.010, -0.028];
    let lengths = [0.056f32, 0.063, 0.057, 0.045];
    let diams = [0.021f32, 0.021, 0.020, 0.018];

    for i in 0..4 {
        let f = fingers[i];
        let base = p_wr + v_along * (0.080 * s) + u_lat * (lat_offsets[i] * s);
        let len1 = lengths[i] * 0.56 * s;
        let len2 = lengths[i] * 0.44 * s;
        let d1 = diams[i] * s;
        let d2 = diams[i] * 0.86 * s;

        let dir1 = (v_along * f.curl_prox.cos() + n_palm * f.curl_prox.sin() + u_lat * f.splay)
            .normalize_or_zero();
        let mid = base + dir1 * len1;
        let total_curl = f.curl_prox + f.curl_dist;
        let dir2 =
            (v_along * total_curl.cos() + n_palm * total_curl.sin() + u_lat * (f.splay * 0.5))
                .normalize_or_zero();
        let tip = mid + dir2 * len2;

        out.push(hand_toon(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(base, mid, n_palm, d1),
            skin,
            ol,
            ow * 0.36,
        ));
        out.push(hand_toon(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(mid, tip, n_palm, d2),
            skin,
            ol,
            ow * 0.36,
        ));
        out.push(hand_toon(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(Vec3::splat(d2 * 0.48), hand_rot, tip),
            skin,
            ol,
            ow * 0.30,
        ));
    }

    // 3. Opposable 2-phalanx thumb on +u_lat side
    let th_base = p_wr + v_along * (0.036 * s) + u_lat * (0.038 * s) + n_palm * (0.010 * s);
    let th_out = (u_lat * th_abd.sin() + v_along * th_abd.cos()).normalize_or_zero();
    let th_dir1 = (th_out * th_c1.cos() + (n_palm * 0.85 - u_lat * 0.45).normalize() * th_c1.sin())
        .normalize_or_zero();
    let th_mid = th_base + th_dir1 * (0.032 * s);
    let th_dir2 = (th_out * (th_c1 + th_c2).cos()
        + (n_palm * 0.65 - u_lat * 0.75).normalize() * (th_c1 + th_c2).sin())
    .normalize_or_zero();
    let th_tip = th_mid + th_dir2 * (0.026 * s);

    out.push(hand_toon(
        MESH_LIMB_UNIT,
        WorldSkeleton::segment_matrix(th_base, th_mid, n_palm, 0.023 * s),
        skin,
        ol,
        ow * 0.38,
    ));
    out.push(hand_toon(
        MESH_LIMB_UNIT,
        WorldSkeleton::segment_matrix(th_mid, th_tip, n_palm, 0.020 * s),
        skin,
        ol,
        ow * 0.38,
    ));
    out.push(hand_toon(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(Vec3::splat(0.010 * s), hand_rot, th_tip),
        skin,
        ol,
        ow * 0.30,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_palm_and_five_articulated_fingers_for_each_pose() {
        for pose in [
            HandPose::Relaxed,
            HandPose::Open,
            HandPose::Fist,
            HandPose::Grip,
            HandPose::Point,
            HandPose::Peace,
            HandPose::Clasp,
        ] {
            let mut items = Vec::new();
            emit_articulated_hand(
                &HandEmitParams {
                    elbow_pos: Vec3::new(0.2, 0.8, 0.0),
                    wrist_pos: Vec3::new(0.25, 1.0, 0.05),
                    side_sign: 1.0,
                    pose,
                    char_fwd: Vec3::Z,
                    char_right: Vec3::X,
                    skin: [0.95, 0.80, 0.68, 1.0],
                    outline: [0.15, 0.12, 0.10, 1.0],
                    outline_width: 0.016,
                    scale: 1.0,
                },
                &mut items,
            );
            // 1 wrist + 1 palm + 4*(2 phalanges + 1 tip) + 1*(2 thumb + 1 tip) = 17 draw items
            assert_eq!(items.len(), 17);
            for it in &items {
                assert!(it.model.is_finite());
            }
        }
    }

    #[test]
    fn resolves_auto_clasp_wave_and_explicit_hand_poses() {
        assert_eq!(
            resolve_hand_poses(Some("wave"), None, None, None, 0.45, 1.0),
            (HandPose::Relaxed, HandPose::Open)
        );
        assert_eq!(
            resolve_hand_poses(None, None, None, None, 0.08, 1.0),
            (HandPose::Clasp, HandPose::Clasp)
        );
        assert_eq!(
            resolve_hand_poses(Some("wave"), None, Some("peace"), Some("fist"), 0.06, 1.0),
            (HandPose::Peace, HandPose::Fist)
        );
    }
}
