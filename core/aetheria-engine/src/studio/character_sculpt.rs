//! Stylized character sculpting from a silhouette scan (Option A: pure-Rust image -> Forma).
//!
//! Maps measured face/hair/body/hand/prop strata from `image_contour` into organic Forma
//! construction hints (`organic_loft`, `revolve_profile`, curl-cluster spheres, emissive orb)
//! positioned in Y-up metres with the SAME image->world mapping used for the orthographic
//! texture projection, so the source illustration lines up exactly on the rigged `.glb`.

use crate::studio::image_contour::{shade_hex, BoxRaster, SilhouetteCharacterScan};
use crate::studio::visual_understanding::{
    AnatomicalProportions, ComponentRigSemantics, GeometryVisibility, TextureProjection,
    UnderstoodComponent, UnderstoodMaterial,
};
use std::collections::BTreeMap;

/// Linear mapping from normalized primary-box coordinates to Y-up metres.
#[derive(Debug, Clone, Copy)]
pub struct ImageToWorld {
    pub cx: f32,
    pub ground: f32,
    pub m_per_norm: f32,
    pub aspect: f32,
}

impl ImageToWorld {
    #[inline]
    pub fn x(&self, xn: f32) -> f32 {
        (xn - self.cx) * self.m_per_norm * self.aspect
    }
    #[inline]
    pub fn y(&self, yn: f32) -> f32 {
        (self.ground - yn) * self.m_per_norm
    }
    #[inline]
    pub fn lx(&self, dn: f32) -> f32 {
        dn * self.m_per_norm * self.aspect
    }
    #[inline]
    pub fn ly(&self, dn: f32) -> f32 {
        dn * self.m_per_norm
    }
    #[inline]
    fn xn(&self, x: f32) -> f32 {
        x / (self.m_per_norm * self.aspect).max(1e-6) + self.cx
    }
    #[inline]
    fn yn(&self, y: f32) -> f32 {
        self.ground - y / self.m_per_norm.max(1e-6)
    }
}

pub struct SculptInputs<'a> {
    pub scan: &'a SilhouetteCharacterScan,
    pub raster: &'a BoxRaster<'a>,
    pub aspect_w_over_h: f32,
    pub has_multi_view: bool,
    pub consistency: f32,
    pub has_skirt_hint: bool,
    pub prompt_hint: Option<&'a str>,
    pub skin_fallback: &'a UnderstoodMaterial,
    pub outfit_fallback: &'a UnderstoodMaterial,
    pub hair_fallback: &'a UnderstoodMaterial,
    pub accent_fallback: &'a UnderstoodMaterial,
}

pub struct SculptOutput {
    pub components: Vec<UnderstoodComponent>,
    pub proportions: AnatomicalProportions,
    pub projection: TextureProjection,
    pub style_detected: &'static str,
}

struct Ctx<'a> {
    map: ImageToWorld,
    out: Vec<UnderstoodComponent>,
    raster: &'a BoxRaster<'a>,
}

struct PartSpec<'s> {
    id: String,
    parent: Option<&'s str>,
    role: &'s str,
    shape: &'s str,
    center: [f32; 3],
    dims: [f32; 3],
    rot: [f32; 3],
    params: BTreeMap<String, f32>,
    color: String,
    metallic: f32,
    roughness: f32,
    bone: &'s str,
    layer: u8,
    vis: GeometryVisibility,
    conf: f32,
    note: Option<String>,
    sym: Option<String>,
}

impl<'s> PartSpec<'s> {
    fn new(id: impl Into<String>, role: &'s str, shape: &'s str, bone: &'s str) -> Self {
        Self {
            id: id.into(),
            parent: None,
            role,
            shape,
            center: [0.0; 3],
            dims: [0.1; 3],
            rot: [0.0; 3],
            params: BTreeMap::new(),
            color: "#8899aa".into(),
            metallic: 0.02,
            roughness: 0.62,
            bone,
            layer: 1,
            vis: GeometryVisibility::Visible,
            conf: 0.84,
            note: None,
            sym: None,
        }
    }
}

impl<'a> Ctx<'a> {
    fn sample(&self, win: [f32; 4], fallback: &str) -> String {
        self.raster.sample_hex(win).unwrap_or_else(|| fallback.to_string())
    }

    fn push(&mut self, p: PartSpec<'_>) {
        let m = self.map;
        let hw = p.dims[0] * 0.5;
        let hh = p.dims[1] * 0.5;
        let b = [
            m.xn(p.center[0] - hw).clamp(0.0, 1.0),
            m.yn(p.center[1] + hh).clamp(0.0, 1.0),
            m.xn(p.center[0] + hw).clamp(0.0, 1.0),
            m.yn(p.center[1] - hh).clamp(0.0, 1.0),
        ];
        self.out.push(UnderstoodComponent {
            id: p.id.clone(),
            parent_id: p.parent.map(str::to_string),
            role: p.role.to_string(),
            semantic_identity: p.id.clone(),
            shape_hint: p.shape.to_string(),
            bounds_norm: b,
            centroid_norm: [(b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5],
            dimensions_m: [p.dims[0].max(0.01), p.dims[1].max(0.01), p.dims[2].max(0.01)],
            center_m: p.center,
            rot_deg: p.rot,
            shape_params: p.params,
            material: UnderstoodMaterial {
                slot: format!("m_{}", p.id),
                color_hex: p.color,
                coverage: 0.05,
                metallic: p.metallic,
                roughness: p.roughness,
            },
            spatial_relation: p
                .parent
                .map(|pp| format!("attached_to {pp}"))
                .unwrap_or_else(|| "root_grounded".into()),
            visibility: p.vis,
            confidence: p.conf,
            uncertainty_note: p.note,
            rig_semantics: Some(ComponentRigSemantics {
                bone: p.bone.to_string(),
                symmetry_pair: p.sym,
                clothing_layer: Some(p.layer),
            }),
        });
    }
}

/// Converts loft rings given in metres (`[y_from_bottom, half_w, half_d, forward_offset]`) into
/// normalized `organic_loft` params + bounding dims. `kind` 0 = rounded, 1 = back crescent.
fn loft_params(rings: &[[f32; 4]], kind: u8, extra: &[(&str, f32)]) -> ([f32; 3], BTreeMap<String, f32>) {
    let h = rings.iter().map(|r| r[0]).fold(0.0f32, f32::max).max(0.01);
    let max_w = rings.iter().map(|r| r[1]).fold(0.0f32, f32::max).max(0.004);
    let max_d = rings.iter().map(|r| r[2] + r[3].abs()).fold(0.0f32, f32::max).max(0.004);
    let dims = [2.0 * max_w, h, 2.0 * max_d];
    let mut p = BTreeMap::new();
    p.insert("ringCount".into(), rings.len() as f32);
    p.insert("ringKind".into(), kind as f32);
    for (i, r) in rings.iter().enumerate() {
        p.insert(format!("r{i}y"), (r[0] / h - 0.5).clamp(-0.5, 0.5));
        p.insert(format!("r{i}w"), (r[1] / dims[0]).clamp(0.01, 0.5));
        p.insert(format!("r{i}d"), (r[2] / dims[2]).clamp(0.01, 0.5));
        p.insert(format!("r{i}oz"), (r[3] / dims[2]).clamp(-0.5, 0.5));
    }
    for (k, v) in extra {
        p.insert((*k).to_string(), *v);
    }
    (dims, p)
}

/// Places a limb-like part from `a` (top) to `b` (bottom end) in the XY plane, returning
/// `(center, length, rot_z_deg)` for a component whose local -Y axis points from `a` to `b`.
fn limb_between(a: [f32; 2], b: [f32; 2]) -> ([f32; 2], f32, f32) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = (dx * dx + dy * dy).sqrt().max(0.02);
    let rz = dx.atan2(-dy).to_degrees();
    ([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], len, rz)
}

fn hex_rgb01(hex: &str) -> [f32; 3] {
    let h = hex.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("80"), 16).unwrap_or(128) as f32 / 255.0;
    [p(0), p(2), p(4)]
}

pub fn sculpt_stylized_character(inp: &SculptInputs<'_>) -> SculptOutput {
    let s = inp.scan;
    let char_h = if s.chibi { 1.15 } else { 1.62 };
    let map = ImageToWorld {
        cx: s.face_center_x_norm,
        ground: s.ground_norm,
        m_per_norm: char_h / (s.ground_norm - s.head_top_norm).max(0.2),
        aspect: inp.aspect_w_over_h.clamp(0.15, 4.0),
    };
    let mut cx = Ctx { map, out: Vec::with_capacity(40), raster: inp.raster };

    let fw = map.lx(s.face_w_norm).clamp(0.10, 0.34);
    let head_top_y = map.y(s.head_top_norm);
    let chin_y = map.y(s.chin_norm);
    let head_h = (head_top_y - chin_y).max(0.12);
    let split_n = s
        .leg_split_norm
        .unwrap_or(s.chin_norm + 0.62 * (s.ground_norm - s.chin_norm))
        .clamp(s.chin_norm + 0.2, s.ground_norm - 0.04);
    let split_y = map.y(split_n).max(0.08);
    let waist_n = s.chin_norm + 0.24 * (split_n - s.chin_norm);
    let waist_y = map.y(waist_n);
    let shoulder_y = chin_y - 0.10 * (chin_y - waist_y);
    let fx = map.x(s.face_center_x_norm);
    let body_w_at = |yn: f32| -> f32 {
        let (l, r) = s.body_span_at(yn);
        map.lx((r - l).max(0.02))
    };

    let skin_hex = cx.sample(
        [s.face_center_x_norm - 0.02, s.chin_norm - 0.06, s.face_center_x_norm + 0.02, s.chin_norm - 0.03],
        &inp.skin_fallback.color_hex,
    );
    let hair_hex = s.hair_hex.clone().unwrap_or_else(|| inp.hair_fallback.color_hex.clone());
    let outfit_hex = cx.sample(
        [s.face_center_x_norm - 0.03, waist_n - 0.06, s.face_center_x_norm + 0.03, waist_n - 0.02],
        &inp.outfit_fallback.color_hex,
    );
    let skirt_hex = cx.sample(
        [s.face_center_x_norm - 0.05, split_n - 0.10, s.face_center_x_norm + 0.02, split_n - 0.05],
        &outfit_hex,
    );
    let back_note = (!inp.has_multi_view)
        .then(|| "Rear volume inferred from single front view with symmetry + stylized proportion prior.".to_string());
    let depth_vis = if inp.has_multi_view { GeometryVisibility::Visible } else { GeometryVisibility::Inferred };
    let depth_conf = if inp.has_multi_view { (0.78 + 0.16 * inp.consistency).clamp(0.78, 0.96) } else { 0.46 };

    // Pelvis (rig root)
    {
        let h = ((waist_y - split_y) * 0.55).clamp(0.05, 0.24);
        let mut p = PartSpec::new("pelvis", "anatomy_root", "sphere", "Hips");
        p.center = [fx, waist_y - h * 0.45, 0.0];
        p.dims = [fw * 0.98, h, fw * 0.62];
        p.color = skirt_hex.clone();
        p.conf = 0.88;
        cx.push(p);
    }
    // Torso: hourglass loft from waist to neck
    {
        let h = (chin_y + head_h * 0.06 - waist_y).max(0.08);
        let (dims, params) = loft_params(
            &[
                [0.0, fw * 0.42, fw * 0.29, 0.0],
                [h * 0.40, fw * 0.47, fw * 0.31, 0.0],
                [h * 0.74, fw * 0.55, fw * 0.30, 0.0],
                [h * 0.88, fw * 0.30, fw * 0.20, 0.0],
                [h, fw * 0.14, fw * 0.13, 0.0],
            ],
            0,
            &[("ringPow", 0.85)],
        );
        let mut p = PartSpec::new("torso", "anatomy_torso", "organic_loft", "SpineUpper");
        p.parent = Some("pelvis");
        p.center = [fx, waist_y + h * 0.5, 0.0];
        p.dims = dims;
        p.params = params;
        p.color = outfit_hex.clone();
        p.vis = if inp.has_multi_view { GeometryVisibility::Visible } else { GeometryVisibility::PartiallyOccluded };
        p.conf = if inp.has_multi_view { 0.9 } else { 0.74 };
        p.note = back_note.clone();
        cx.push(p);
    }
    // Head: smooth multi-ring organic_loft with tapered chibi chin & rounded cheeks (no pole creases)
    {
        let h = head_h * 0.94;
        let hw = fw * 0.56;
        let hd = fw * 0.52;
        let (dims, params) = loft_params(
            &[
                [0.0, hw * 0.26, hd * 0.24, 0.0],
                [h * 0.14, hw * 0.68, hd * 0.64, hd * 0.06],
                [h * 0.36, hw * 0.96, hd * 0.92, hd * 0.05],
                [h * 0.62, hw * 1.00, hd * 0.96, 0.0],
                [h * 0.86, hw * 0.82, hd * 0.80, -hd * 0.03],
                [h, hw * 0.30, hd * 0.30, -hd * 0.04],
            ],
            0,
            &[("ringPow", 0.92)],
        );
        let mut p = PartSpec::new("head", "anatomy_head_face", "organic_loft", "Head");
        p.parent = Some("torso");
        p.center = [fx, chin_y + head_h * 0.47, fw * 0.08];
        p.dims = dims;
        p.params = params;
        p.color = skin_hex.clone();
        p.roughness = 0.65;
        p.layer = 0;
        p.conf = 0.93;
        cx.push(p);
    }
    // Hair crown shell (tucked behind forehead plane so face eyes & cheeks remain unobstructed)
    {
        let mut p = PartSpec::new("hair_crown", "hair_section", "sphere", "Head");
        p.parent = Some("head");
        p.center = [fx, head_top_y - head_h * 0.26, -fw * 0.24];
        p.dims = [fw * 1.38, head_h * 0.62, fw * 1.18];
        p.color = hair_hex.clone();
        p.roughness = 0.5;
        p.conf = 0.88;
        cx.push(p);
    }
    // Hair back drape shaped directly from measured hair_rows width strata (one cohesive flowing mane)
    let below: Vec<&(f32, f32, f32)> = s.hair_rows.iter().filter(|r| r.0 > s.chin_norm).collect();
    {
        let bottom_n = below.iter().map(|r| r.0).fold(s.chin_norm - 0.03, f32::max);
        let bottom_y = map.y(bottom_n).min(chin_y + head_h * 0.15);
        let top_y = chin_y + head_h * 0.78;
        let h = (top_y - bottom_y).max(head_h * 0.45);
        let hair_w_at = |frac: f32, fallback: f32| -> f32 {
            let yn = bottom_n - frac * (bottom_n - s.head_top_norm).max(0.05);
            s.hair_rows
                .iter()
                .min_by(|a, b| (a.0 - yn).abs().total_cmp(&(b.0 - yn).abs()))
                .map(|r| map.lx(r.2 - r.1).clamp(fw * 0.85, fw * 2.8))
                .unwrap_or(fallback)
        };
        let w0 = hair_w_at(0.08, fw * 1.2) * 0.44;
        let w1 = hair_w_at(0.32, fw * 1.6) * 0.50;
        let w2 = hair_w_at(0.58, fw * 1.7) * 0.52;
        let w3 = hair_w_at(0.82, fw * 1.4) * 0.48;
        let mid_x = if below.is_empty() {
            fx
        } else {
            map.x(below.iter().map(|r| 0.5 * (r.1 + r.2)).sum::<f32>() / below.len() as f32)
        };
        let (dims, params) = loft_params(
            &[
                [0.0, (w0 * 0.68).max(fw * 0.30), fw * 0.22, -fw * 0.08],
                [h * 0.28, w1, fw * 0.36, -fw * 0.04],
                [h * 0.58, w2, fw * 0.44, -fw * 0.02],
                [h * 0.84, w3.max(fw * 0.62), fw * 0.48, 0.0],
                [h, fw * 0.46, fw * 0.38, 0.0],
            ],
            0,
            &[("ringPow", 0.95)],
        );
        let mut p = PartSpec::new("hair_back", "hair_section_back", "organic_loft", "Head");
        p.parent = Some("head");
        p.center = [(mid_x * 0.65 + fx * 0.35), bottom_y + h * 0.5, -fw * 0.30];
        p.dims = dims;
        p.params = params;
        p.color = shade_hex(&hair_hex, 0.94);
        p.vis = depth_vis;
        p.conf = depth_conf;
        p.note = back_note.clone();
        cx.push(p);
    }
    // Soft overlapping side hair locks tucked tightly beside cheeks/shoulders (zero detached floating spheres)
    {
        let face_l = s.face_center_x_norm - s.face_w_norm * 0.5;
        let face_r = s.face_center_x_norm + s.face_w_norm * 0.5;
        let mut curls = 0usize;
        let mut band = s.face_top_norm + 0.02;
        while band < s.chin_norm + 0.24 && curls < 6 {
            let rows: Vec<&(f32, f32, f32)> =
                s.hair_rows.iter().filter(|r| r.0 >= band && r.0 < band + 0.085).collect();
            band += 0.085;
            if rows.is_empty() {
                continue;
            }
            let yn = rows.iter().map(|r| r.0).sum::<f32>() / rows.len() as f32;
            let l = rows.iter().map(|r| r.1).fold(1.0f32, f32::min);
            let r = rows.iter().map(|r| r.2).fold(0.0f32, f32::max);
            for (side, gap, edge) in [(-1.0f32, face_l - l, l), (1.0f32, r - face_r, r)] {
                if gap < 0.03 || curls >= 6 {
                    continue;
                }
                let rad_n = (gap * 0.42).clamp(0.022, 0.062);
                // Tuck tightly inward so locks blend seamlessly into hair_back with no gap
                let cxn = edge - side * rad_n * 1.25;
                let rad = map.lx(rad_n);
                let y = map.y(yn);
                let below_chin = y < chin_y;
                let mut p = PartSpec::new(
                    format!("hair_curl_{}{}", if side < 0.0 { "l" } else { "r" }, curls),
                    "hair_section",
                    "sphere",
                    if below_chin { "SpineUpper" } else { "Head" },
                );
                p.parent = Some("hair_back");
                p.center = [map.x(cxn), y, if below_chin { -fw * 0.26 } else { -fw * 0.18 }];
                p.dims = [rad * 2.0, rad * 2.2, rad * 1.55];
                p.color = shade_hex(&hair_hex, if below_chin { 0.94 } else { 1.0 });
                p.roughness = 0.5;
                p.conf = 0.8;
                cx.push(p);
                curls += 1;
            }
        }
    }

    // Arms (bell sleeves) + hands: towards detected hands, else relaxed A-pose
    for (si, (side, sfx, upper, hand_bone)) in
        [(-1.0f32, "l", "UpperArmL", "HandL"), (1.0f32, "r", "UpperArmR", "HandR")].into_iter().enumerate()
    {
        let sh = [fx + side * fw * 0.50, shoulder_y];
        let hand = s.hands[si]
            .map(|h| [map.x(h[0]), map.y(h[1])])
            .unwrap_or([fx + side * fw * 0.78, waist_y - 0.25 * (waist_y - split_y)]);
        let hand_r = fw * 0.17;
        let (mid, len, rz) = limb_between(sh, hand);
        let sleeve_len = (len - hand_r * 0.7).max(0.05);
        let dir = [(hand[0] - sh[0]) / len, (hand[1] - sh[1]) / len];
        let (dims, params) = loft_params(
            &[
                [0.0, fw * 0.27, fw * 0.25, 0.0],
                [sleeve_len * 0.35, fw * 0.21, fw * 0.20, 0.0],
                [sleeve_len, fw * 0.16, fw * 0.16, 0.0],
            ],
            0,
            &[("ringPow", 1.0)],
        );
        let arm_mid_n = [
            s.hands[si].map(|h| (h[0] + map.xn(sh[0])) * 0.5).unwrap_or(map.xn(mid[0])),
            s.hands[si].map(|h| (h[1] + map.yn(sh[1])) * 0.5).unwrap_or(map.yn(mid[1])),
        ];
        let sleeve_hex = cx.sample(
            [arm_mid_n[0] - 0.015, arm_mid_n[1] - 0.015, arm_mid_n[0] + 0.015, arm_mid_n[1] + 0.015],
            &outfit_hex,
        );
        let mut p = PartSpec::new(format!("arm_{sfx}"), "anatomy_limb", "organic_loft", upper);
        p.parent = Some("torso");
        p.center = [sh[0] + dir[0] * sleeve_len * 0.5, sh[1] + dir[1] * sleeve_len * 0.5, 0.0];
        p.dims = dims;
        p.params = params;
        p.rot = [0.0, 0.0, rz];
        p.color = sleeve_hex;
        p.sym = Some(format!("arm_{}", if side < 0.0 { "r" } else { "l" }));
        cx.push(p);

        let mut h = PartSpec::new(format!("hand_{sfx}"), "anatomy_hand", "sphere", hand_bone);
        h.parent = Some(if side < 0.0 { "arm_l" } else { "arm_r" });
        h.center = [hand[0], hand[1], fw * 0.02];
        h.dims = [hand_r * 2.0, hand_r * 2.2, hand_r * 1.7];
        h.color = skin_hex.clone();
        h.layer = 0;
        h.vis = if s.hands[si].is_some() { GeometryVisibility::Visible } else { GeometryVisibility::PartiallyOccluded };
        h.conf = if s.hands[si].is_some() { 0.82 } else { 0.62 };
        h.sym = Some(format!("hand_{}", if side < 0.0 { "r" } else { "l" }));
        cx.push(h);
    }

    // Legs + boots
    let boot_h = (split_y * 0.62).clamp(0.05, 0.42);
    let leg_x = s
        .leg_centers_norm
        .map(|(l, r)| [map.x(l), map.x(r)])
        .unwrap_or([fx - fw * 0.30, fx + fw * 0.30]);
    for (si, (sfx, thigh, foot)) in [("l", "ThighL", "FootL"), ("r", "ThighR", "FootR")].into_iter().enumerate() {
        let lx = leg_x[si];
        let top = split_y + (waist_y - split_y) * 0.35;
        let bot = boot_h * 0.8;
        let h = (top - bot).max(0.04);
        let (dims, params) = loft_params(
            &[
                [0.0, fw * 0.17, fw * 0.17, 0.0],
                [h, fw * 0.24, fw * 0.23, 0.0],
            ],
            0,
            &[("ringPow", 1.0)],
        );
        let leg_n = map.xn(lx);
        let mut p = PartSpec::new(format!("leg_{sfx}"), "anatomy_leg", "organic_loft", thigh);
        p.parent = Some("pelvis");
        p.center = [lx, bot + h * 0.5, 0.0];
        p.dims = dims;
        p.params = params;
        p.color = cx.sample([leg_n - 0.01, split_n + 0.01, leg_n + 0.01, split_n + 0.03], &skirt_hex);
        p.layer = 0;
        p.vis = GeometryVisibility::PartiallyOccluded;
        p.conf = 0.7;
        p.sym = Some(format!("leg_{}", if si == 0 { "r" } else { "l" }));
        cx.push(p);

        let (bdims, bparams) = loft_params(
            &[
                [0.0, fw * 0.25, fw * 0.36, fw * 0.12],
                [boot_h * 0.28, fw * 0.25, fw * 0.30, fw * 0.07],
                [boot_h, fw * 0.22, fw * 0.23, 0.0],
            ],
            0,
            &[("ringPow", 0.9)],
        );
        let mut b = PartSpec::new(format!("foot_{sfx}"), "anatomy_foot", "organic_loft", foot);
        b.parent = Some(if si == 0 { "leg_l" } else { "leg_r" });
        b.center = [lx, boot_h * 0.5, fw * 0.04];
        b.dims = bdims;
        b.params = bparams;
        b.color = cx.sample(
            [leg_n - 0.01, s.ground_norm - 0.05, leg_n + 0.01, s.ground_norm - 0.03],
            &inp.accent_fallback.color_hex,
        );
        b.roughness = 0.55;
        b.sym = Some(format!("foot_{}", if si == 0 { "r" } else { "l" }));
        cx.push(b);
    }

    // Tunic / skirt flare
    let hem_w = body_w_at(split_n - 0.03).min(fw * 2.1).max(fw * 1.2);
    let wants_skirt = inp.has_skirt_hint || body_w_at(split_n - 0.05) > fw * 1.5;
    if wants_skirt {
        let h = (waist_y - split_y * 0.98).max(0.06);
        let (dims, params) = loft_params(
            &[
                [0.0, hem_w * 0.5, hem_w * 0.36, 0.0],
                [h * 0.55, (fw * 0.5 + hem_w * 0.5) * 0.5, hem_w * 0.27, 0.0],
                [h, fw * 0.46, fw * 0.32, 0.0],
            ],
            0,
            &[("ringPow", 1.0)],
        );
        let mut p = PartSpec::new("clothing_skirt", "clothing_layer", "organic_loft", "Hips");
        p.parent = Some("pelvis");
        p.center = [fx, split_y * 0.98 + h * 0.5, 0.0];
        p.dims = dims;
        p.params = params;
        p.color = skirt_hex.clone();
        p.layer = 2;
        p.vis = depth_vis;
        p.conf = if inp.has_multi_view { 0.86 } else { 0.64 };
        p.note = back_note.clone();
        cx.push(p);
    }

    // Belt band
    {
        let h = (head_h * 0.16).clamp(0.02, 0.07);
        let (dims, params) = loft_params(
            &[[0.0, fw * 0.48, fw * 0.34, 0.0], [h, fw * 0.48, fw * 0.34, 0.0]],
            0,
            &[("ringPow", 0.9)],
        );
        let mut p = PartSpec::new("belt", "accessory", "organic_loft", "Hips");
        p.parent = Some("pelvis");
        p.center = [fx, waist_y, 0.0];
        p.dims = dims;
        p.params = params;
        p.color = cx.sample(
            [s.face_center_x_norm - 0.03, waist_n - 0.01, s.face_center_x_norm + 0.03, waist_n + 0.01],
            &inp.accent_fallback.color_hex,
        );
        p.roughness = 0.5;
        p.layer = 3;
        cx.push(p);
    }

    // Back cloak (crescent loft) when the lower silhouette flares far beyond the tunic
    let flare_w = body_w_at(split_n - 0.04);
    let wants_cloak = flare_w > hem_w * 1.3
        || inp
            .prompt_hint
            .is_some_and(|p| ["cape", "cloak", "mantle", "jubah"].iter().any(|k| p.to_ascii_lowercase().contains(k)));
    if wants_cloak {
        let bottom = (split_y * 0.85).max(0.03);
        let h = (shoulder_y - bottom).max(0.1);
        let low_w = (flare_w * 0.5).clamp(fw * 0.9, fw * 2.6);
        let (dims, params) = loft_params(
            &[
                [0.0, low_w, (low_w * 0.42).max(fw * 0.5), -fw * 0.10],
                [h * 0.55, fw * 0.86, fw * 0.48, -fw * 0.06],
                [h, fw * 0.62, fw * 0.42, -fw * 0.04],
            ],
            1,
            &[("arcSpanDeg", 250.0), ("arcThick", 0.10), ("ringPow", 1.0)],
        );
        let (bl, _) = s.body_span_at(split_n - 0.06);
        let mut p = PartSpec::new("outer_cape_drape", "clothing_layer", "organic_loft", "SpineUpper");
        p.parent = Some("torso");
        p.center = [fx, bottom + h * 0.5, -fw * 0.02];
        p.dims = dims;
        p.params = params;
        p.color = cx.sample([bl + 0.01, split_n - 0.08, bl + 0.05, split_n - 0.04], "#2c4a4f");
        p.layer = 3;
        p.vis = GeometryVisibility::PartiallyOccluded;
        p.conf = if inp.has_multi_view { 0.82 } else { 0.55 };
        p.note = back_note.clone();
        cx.push(p);
    }

    // Chest brooch
    {
        let r = fw * 0.075;
        let bn = map.yn(shoulder_y - head_h * 0.10);
        let mut p = PartSpec::new("accessory_crest", "accessory", "sphere", "SpineUpper");
        p.parent = Some("torso");
        p.center = [fx, shoulder_y - head_h * 0.10, fw * 0.30];
        p.dims = [r * 2.0, r * 2.0, r * 1.4];
        p.color = cx.sample(
            [s.face_center_x_norm - 0.01, bn - 0.01, s.face_center_x_norm + 0.01, bn + 0.01],
            &inp.accent_fallback.color_hex,
        );
        p.metallic = 0.35;
        p.roughness = 0.3;
        p.layer = 3;
        p.conf = 0.7;
        cx.push(p);
    }

    // Prompt-driven overhead halo accessory
    if inp
        .prompt_hint
        .is_some_and(|p| p.to_ascii_lowercase().contains("halo"))
    {
        let mut h = PartSpec::new("headgear_halo", "accessory", "torus", "Head");
        h.parent = Some("head");
        h.center = [fx, head_top_y + head_h * 0.28, 0.0];
        h.dims = [fw * 1.15, 0.04, fw * 1.15];
        h.params.insert("majorR".into(), (fw * 0.52).clamp(0.06, 0.16));
        h.params.insert("minorR".into(), 0.018);
        h.color = inp.accent_fallback.color_hex.clone();
        h.metallic = 0.45;
        h.roughness = 0.25;
        h.layer = 3;
        h.conf = 0.82;
        cx.push(h);
    }

    // Held staff + glowing orb finial
    if let Some(st) = s.held_staff.as_ref() {
        let bone = if st.side_sign < 0.0 { "HandL" } else { "HandR" };
        let parent = if st.side_sign < 0.0 { "hand_l" } else { "hand_r" };
        let orb = st.orb.as_ref();
        let top_n = orb.map(|o| o.1 + o.2 * 0.5).unwrap_or(st.y_top_norm);
        let bot_n = st.y_bot_norm.min(s.ground_norm - 0.004);
        let a = [map.x(st.x_at(top_n)), map.y(top_n)];
        let b = [map.x(st.x_bot_norm), map.y(bot_n).max(0.004)];
        let (mid, len, rz) = limb_between(a, b);
        let rad = map.lx(st.pole_radius_norm).clamp(0.008, 0.03);
        let mut p = PartSpec::new("prop_staff", "held_prop", "cylinder", bone);
        p.parent = Some(parent);
        p.center = [mid[0], mid[1], fw * 0.02];
        p.dims = [rad * 2.0, len, rad * 2.0];
        p.rot = [0.0, 0.0, rz];
        p.color = st.pole_hex.clone();
        p.roughness = 0.55;
        p.layer = 3;
        p.conf = 0.8;
        cx.push(p);

        if let Some((ox, oy, orn, ohex)) = orb {
            let r = map.lx(*orn).clamp(0.02, 0.12);
            let c = [map.x(*ox), map.y(*oy), fw * 0.02];
            let mut o = PartSpec::new("prop_orb", "held_prop_emissive", "sphere", bone);
            o.parent = Some("prop_staff");
            o.center = c;
            o.dims = [r * 1.8, r * 1.8, r * 1.8];
            o.color = ohex.clone();
            o.roughness = 0.18;
            let e = hex_rgb01(ohex);
            o.params.insert("emissiveR".into(), e[0]);
            o.params.insert("emissiveG".into(), e[1]);
            o.params.insert("emissiveB".into(), e[2]);
            o.layer = 3;
            o.conf = 0.78;
            cx.push(o);

            let mut k = PartSpec::new("prop_staff_hook", "held_prop", "torus", bone);
            k.parent = Some("prop_staff");
            k.center = c;
            k.dims = [r * 2.9, r * 2.9, r * 0.6];
            k.rot = [90.0, 0.0, 0.0];
            k.params.insert("majorR".into(), r * 1.22);
            k.params.insert("minorR".into(), r * 0.24);
            k.color = shade_hex(&st.pole_hex, 0.85);
            k.layer = 3;
            k.conf = 0.7;
            cx.push(k);
        }
    }

    let head_dim_h = head_h * 0.94;
    SculptOutput {
        components: cx.out,
        proportions: AnatomicalProportions {
            total_height_m: char_h,
            head_to_body_ratio: char_h / head_dim_h,
            shoulder_to_hip_ratio: 1.0,
            torso_fraction: ((chin_y - waist_y) / char_h).clamp(0.05, 0.6),
            leg_fraction: (split_y / char_h).clamp(0.05, 0.7),
            waist_center_x_norm: s.face_center_x_norm,
        },
        projection: TextureProjection {
            bounds_m: [map.x(0.0), map.x(1.0), map.y(1.0), map.y(0.0)],
            back_uv: s
                .hair_sample_uv
                .unwrap_or([s.face_center_x_norm, (s.head_top_norm + 0.04).min(1.0)]),
        },
        style_detected: if s.chibi { "chibi" } else { "anime" },
    }
}
