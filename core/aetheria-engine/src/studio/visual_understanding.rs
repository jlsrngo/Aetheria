//! Shared Reusable Visual Understanding (Fase 2 â€” `unify-image-to-3d`).
//!
//! Analyzes single images or multi-view turnaround sheets across ALL asset categories
//! (`character`, `vehicle`, `building`, `furniture`, `mechanical`, `generic`) using
//! Aetheria's shadow-safe foreground matting, panel segmentation, and OKLab palette clustering.
//!
//! Character-specific anatomical knowledge lives strictly at the workflow/semantic layer
//! (mapping silhouette strata + palette slots to `BoneId` regions & layered garments),
//! NEVER inside the Forma geometry kernel. Hidden/back regions in single-view inputs
//! are explicitly marked `Inferred` / `PartiallyOccluded` with confidence < 1.0.

use aetheria_rig::sheet_ingest::{
    decode_sheet_image_checked, detect_sheet_panels, extract_oklab_palette,
    extract_shadow_safe_mask, MatteConfig, PaletteSlotRules, SheetPaletteEntry, SheetPanelSpec,
};
use crate::studio::character_sculpt::{sculpt_stylized_character, SculptInputs};
use crate::studio::image_contour::{
    build_projected_foreground_texture_png, scan_character_silhouette, BoxRaster,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetCategory {
    Character,
    Vehicle,
    Building,
    Furniture,
    Mechanical,
    Generic,
}

impl AssetCategory {
    pub fn from_hints(
        category_hint: Option<&str>,
        workflow_hint: Option<&str>,
        prompt_hint: Option<&str>,
        aspect_w_over_h: f32,
    ) -> Self {
        let combined = format!(
            "{} {} {}",
            category_hint.unwrap_or(""),
            workflow_hint.unwrap_or(""),
            prompt_hint.unwrap_or("")
        )
        .to_ascii_lowercase();

        if ["character", "humanoid", "anime", "avatar", "person", "girl", "boy", "hero", "karakter", "image_to_character"]
            .iter()
            .any(|k| combined.contains(k))
        {
            return Self::Character;
        }
        if ["vehicle", "car", "truck", "bike", "motorcycle", "mobil", "kendaraan", "image_to_vehicle"]
            .iter()
            .any(|k| combined.contains(k))
        {
            return Self::Vehicle;
        }
        if ["building", "house", "tower", "architecture", "gedung", "rumah", "bangunan", "image_to_building"]
            .iter()
            .any(|k| combined.contains(k))
        {
            return Self::Building;
        }
        if ["furniture", "chair", "table", "desk", "sofa", "shelf", "kursi", "meja", "image_to_furniture"]
            .iter()
            .any(|k| combined.contains(k))
        {
            return Self::Furniture;
        }
        if ["mechanical", "machine", "gear", "bracket", "flange", "enclosure", "valve", "pipe", "bolt", "robot", "mech", "image_to_mechanical"]
            .iter()
            .any(|k| combined.contains(k))
        {
            return Self::Mechanical;
        }
        if aspect_w_over_h > 1.45 {
            Self::Vehicle
        } else if aspect_w_over_h < 0.72 {
            Self::Character
        } else {
            Self::Generic
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Character => "character",
            Self::Vehicle => "vehicle",
            Self::Building => "building",
            Self::Furniture => "furniture",
            Self::Mechanical => "mechanical",
            Self::Generic => "generic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeometryVisibility {
    Visible,
    PartiallyOccluded,
    Inferred,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentifiedView {
    pub id: String,
    pub view_label: String,
    pub angle_deg: f32,
    pub bounds_px: [u32; 4],
    pub bounds_norm: [f32; 4],
    pub aspect_ratio: f32,
    pub fill_ratio: f32,
    pub symmetry_x: f32,
    pub center_x_norm: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnderstoodMaterial {
    pub slot: String,
    pub color_hex: String,
    pub coverage: f32,
    pub metallic: f32,
    pub roughness: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentRigSemantics {
    pub bone: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symmetry_pair: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clothing_layer: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnderstoodComponent {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub role: String,
    pub semantic_identity: String,
    /// Data-driven Forma geometry primitive/op hint (`"box"`, `"bevel_box"`, `"sphere"`, `"cylinder"`, `"cone"`, `"torus"`).
    #[serde(default = "default_shape_hint")]
    pub shape_hint: String,
    /// Normalized `[min_x, min_y, max_x, max_y]` in primary foreground space (`[0, 1]`, top-down Y).
    pub bounds_norm: [f32; 4],
    pub centroid_norm: [f32; 2],
    /// Estimated Y-up dimensions `[width_x, height_y, depth_z]` in metres.
    pub dimensions_m: [f32; 3],
    /// World Y-up center `[x, y, z]` in metres derived from silhouette/anatomy strata.
    #[serde(default)]
    pub center_m: [f32; 3],
    /// Local Euler rotation degrees `[rx, ry, rz]` in Y-up coordinates.
    #[serde(default)]
    pub rot_deg: [f32; 3],
    /// Additional data-driven Forma parameters (e.g. `topRatio`, `bevelFrac`, `segs`).
    #[serde(default)]
    pub shape_params: BTreeMap<String, f32>,
    pub material: UnderstoodMaterial,
    pub spatial_relation: String,
    pub visibility: GeometryVisibility,
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_semantics: Option<ComponentRigSemantics>,
}

fn default_shape_hint() -> String {
    "bevel_box".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnatomicalProportions {
    pub total_height_m: f32,
    pub head_to_body_ratio: f32,
    pub shoulder_to_hip_ratio: f32,
    pub torso_fraction: f32,
    pub leg_fraction: f32,
    pub waist_center_x_norm: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualUnderstandingReport {
    pub schema: String,
    pub asset_category: AssetCategory,
    pub recognition_backend: String,
    pub pose_orientation: String,
    pub image_width: u32,
    pub image_height: u32,
    pub has_multi_view: bool,
    pub multi_view_consistency: f32,
    pub views: Vec<IdentifiedView>,
    pub palette: Vec<UnderstoodMaterial>,
    pub components: Vec<UnderstoodComponent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anatomical_proportions: Option<AnatomicalProportions>,
    #[serde(default)]
    pub uncertainty_notes: Vec<String>,
    /// Orthographic front projection of the cleaned (edge-bled) source artwork onto Y-up metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_projection: Option<TextureProjection>,
    /// Stylization detected from silhouette strata (`chibi` / `anime`) when no explicit style hint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_style: Option<String>,
    /// Encoded PNG of the projected foreground texture (kept out of JSON reports).
    #[serde(skip)]
    pub projected_texture_png: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextureProjection {
    /// `[min_x, max_x, min_y, max_y]` Y-up metres covered by the texture (u: left->right, v: top->bottom).
    pub bounds_m: [f32; 4],
    /// UV used for back-facing head/hair vertices so faces never project onto the back of the head.
    pub back_uv: [f32; 2],
}

struct PanelProfile {
    sym_x: f32,
    fill: f32,
    center_x_norm: f32,
    #[allow(dead_code)]
    head_w_frac: f32,
    shoulder_w_frac: f32,
    waist_w_frac: f32,
    hip_w_frac: f32,
    lower_w_frac: f32,
}

fn measure_panel_profile(mask: &[bool], img_w: u32, box_px: [u32; 4]) -> PanelProfile {
    let x0 = box_px[0];
    let y0 = box_px[1];
    let x1 = box_px[2].max(x0);
    let y1 = box_px[3].max(y0);
    let bw = (x1 - x0 + 1).max(1);
    let bh = (y1 - y0 + 1).max(1);

    let mut fg_count = 0usize;
    let mut sum_x = 0.0f32;
    let mut match_count = 0usize;
    let mut union_count = 0usize;

    let mut band_widths = [0.0f32; 5];
    let mut band_rows = [0usize; 5];

    for y in y0..=y1 {
        let mut row_min = None;
        let mut row_max = 0u32;
        for x in x0..=x1 {
            let fg_l = mask[(y * img_w + x) as usize];
            let mirror_x = x0 + (x1 - x);
            let fg_r = mask[(y * img_w + mirror_x) as usize];
            if fg_l || fg_r {
                union_count += 1;
                if fg_l && fg_r {
                    match_count += 1;
                }
            }
            if fg_l {
                fg_count += 1;
                sum_x += (x - x0) as f32 / (bw as f32);
                if row_min.is_none() {
                    row_min = Some(x);
                }
                row_max = x;
            }
        }
        if let Some(rx0) = row_min {
            let ry_norm = (y - y0) as f32 / (bh as f32);
            let width_frac = (row_max - rx0 + 1) as f32 / (bw as f32);
            let band = if ry_norm < 0.18 {
                0
            } else if ry_norm < 0.37 {
                1
            } else if ry_norm < 0.49 {
                2
            } else if ry_norm < 0.72 {
                3
            } else {
                4
            };
            band_widths[band] += width_frac;
            band_rows[band] += 1;
        }
    }

    let avg = |i: usize, default_val: f32| -> f32 {
        if band_rows[i] > 0 {
            (band_widths[i] / (band_rows[i] as f32)).clamp(0.08, 1.0)
        } else {
            default_val
        }
    };

    let fill = (fg_count as f32) / ((bw * bh) as f32);
    let sym_x = if union_count > 0 {
        (match_count as f32) / (union_count as f32)
    } else {
        0.5
    };
    let center_x_norm = if fg_count > 0 {
        (sum_x / (fg_count as f32)).clamp(0.1, 0.9)
    } else {
        0.5
    };

    PanelProfile {
        sym_x,
        fill,
        center_x_norm,
        head_w_frac: avg(0, 0.42),
        shoulder_w_frac: avg(1, 0.78),
        waist_w_frac: avg(2, 0.46),
        hip_w_frac: avg(3, 0.56),
        lower_w_frac: avg(4, 0.48),
    }
}

fn classify_view_labels(panels: &[SheetPanelSpec], profiles: &[PanelProfile]) -> Vec<(String, f32)> {
    match panels.len() {
        0 => Vec::new(),
        1 => {
            let p = &profiles[0];
            if p.sym_x >= 0.72 {
                vec![("front".into(), 0.0)]
            } else if p.sym_x >= 0.45 {
                vec![("three_quarter_front".into(), 35.0)]
            } else {
                vec![("side".into(), 90.0)]
            }
        }
        2 => vec![("front".into(), 0.0), ("side".into(), 90.0)],
        3 => vec![
            ("front".into(), 0.0),
            ("side".into(), 90.0),
            ("back".into(), 180.0),
        ],
        4 => vec![
            ("front".into(), 0.0),
            ("three_quarter_front".into(), 45.0),
            ("side".into(), 90.0),
            ("back".into(), 180.0),
        ],
        _ => panels
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let deg = (i as f32) * (360.0 / (panels.len() as f32));
                (format!("view_{}", i), deg)
            })
            .collect(),
    }
}

fn palette_to_materials(entries: &[SheetPaletteEntry]) -> Vec<UnderstoodMaterial> {
    if entries.is_empty() {
        return vec![UnderstoodMaterial {
            slot: "primary".into(),
            color_hex: "#7892b0".into(),
            coverage: 1.0,
            metallic: 0.05,
            roughness: 0.55,
        }];
    }
    entries
        .iter()
        .map(|e| {
            let (metallic, roughness) = match e.slot.as_str() {
                "metal" | "armor" => (0.78, 0.32),
                "glass" => (0.10, 0.12),
                "skin" => (0.0, 0.65),
                "hair" => (0.04, 0.48),
                _ => (0.05, 0.62),
            };
            UnderstoodMaterial {
                slot: e.slot.clone(),
                color_hex: e.hex.clone(),
                coverage: e.coverage,
                metallic,
                roughness,
            }
        })
        .collect()
}

fn find_material<'a>(palette: &'a [UnderstoodMaterial], slots: &[&str], fallback_idx: usize) -> UnderstoodMaterial {
    for s in slots {
        if let Some(m) = palette.iter().find(|p| p.slot.eq_ignore_ascii_case(s)) {
            return m.clone();
        }
    }
    palette
        .get(fallback_idx % palette.len().max(1))
        .cloned()
        .unwrap_or_else(|| UnderstoodMaterial {
            slot: "primary".into(),
            color_hex: "#8899aa".into(),
            coverage: 1.0,
            metallic: 0.05,
            roughness: 0.58,
        })
}


fn compute_multi_view_consistency(views: &[IdentifiedView]) -> f32 {
    if views.len() < 2 {
        return 0.0;
    }
    let h0 = ((views[0].bounds_px[3] - views[0].bounds_px[1] + 1) as f32).max(1.0);
    let mut err_acc = 0.0f32;
    let mut pairs = 0usize;
    for v in &views[1..] {
        let hi = ((v.bounds_px[3] - v.bounds_px[1] + 1) as f32).max(1.0);
        let h_rel_err = ((hi - h0).abs() / h0.max(hi)).clamp(0.0, 1.0);
        let fill_diff = (v.fill_ratio - views[0].fill_ratio).abs().clamp(0.0, 1.0);
        err_acc += 0.65 * h_rel_err + 0.35 * fill_diff;
        pairs += 1;
    }
    (1.0 - err_acc / (pairs.max(1) as f32)).clamp(0.25, 0.99)
}

fn decompose_non_character_components(
    category: AssetCategory,
    primary: &IdentifiedView,
    profile: &PanelProfile,
    palette: &[UnderstoodMaterial],
    has_multi_view: bool,
    consistency: f32,
    prompt_hint: Option<&str>,
    uncertainty_notes: &mut Vec<String>,
) -> Vec<UnderstoodComponent> {
    let m0 = find_material(palette, &["primary", "metal", "wood"], 0);
    let m1 = find_material(palette, &["secondary", "accent", "metal"], 1);
    let m2 = find_material(palette, &["accent", "glass", "secondary"], 2);
    let vis_hidden = if has_multi_view {
        GeometryVisibility::Visible
    } else {
        uncertainty_notes.push(format!(
            "Single-view {} input: side/rear depth (Z) is inferred from aspect ratio and category symmetry prior.",
            category.as_str()
        ));
        GeometryVisibility::Inferred
    };
    let z_conf = if has_multi_view {
        (0.78 + 0.16 * consistency).clamp(0.78, 0.96)
    } else {
        0.48
    };

    let mut comps = match category {
        AssetCategory::Vehicle => {
            let len_x = (3.6 * primary.aspect_ratio.clamp(1.1, 2.5) / 1.8).clamp(2.8, 4.8);
            let h_y = 1.45;
            let w_z = 1.75;
            let chassis_y = 0.32 + (h_y * 0.42) * 0.5;
            let cabin_y = 0.32 + h_y * 0.42 + (h_y * 0.38) * 0.5;
            let mut v = vec![
                UnderstoodComponent {
                    id: "chassis".into(),
                    parent_id: None,
                    role: "primary_body".into(),
                    semantic_identity: "vehicle_lower_chassis".into(),
                    shape_hint: "bevel_box".into(),
                    bounds_norm: [0.05, 0.38, 0.95, 0.78],
                    centroid_norm: [0.5, 0.58],
                    dimensions_m: [len_x, h_y * 0.42, w_z],
                    center_m: [0.0, chassis_y, 0.0],
                    rot_deg: [0.0; 3],
                    shape_params: BTreeMap::from([("bevelFrac".into(), 0.06)]),
                    material: m0,
                    spatial_relation: "root chassis above ground clearance".into(),
                    visibility: GeometryVisibility::Visible,
                    confidence: 0.90,
                    uncertainty_note: None,
                    rig_semantics: None,
                },
                UnderstoodComponent {
                    id: "cabin".into(),
                    parent_id: Some("chassis".into()),
                    role: "upper_superstructure".into(),
                    semantic_identity: "vehicle_cabin".into(),
                    shape_hint: "bevel_box".into(),
                    bounds_norm: [0.22, 0.14, 0.74, 0.42],
                    centroid_norm: [0.48, 0.28],
                    dimensions_m: [len_x * 0.55, h_y * 0.38, w_z * 0.86],
                    center_m: [-0.1, cabin_y, 0.0],
                    rot_deg: [0.0; 3],
                    shape_params: BTreeMap::from([("bevelFrac".into(), 0.06)]),
                    material: m2.clone(),
                    spatial_relation: "above chassis".into(),
                    visibility: vis_hidden,
                    confidence: z_conf,
                    uncertainty_note: (!has_multi_view).then(|| "Rear cabin taper inferred from single angle.".into()),
                    rig_semantics: None,
                },
            ];
            for (wid, wx, wz, vis) in [
                ("wheel_front_l", -1.1, 0.82, GeometryVisibility::Visible),
                ("wheel_rear_l", 1.1, 0.82, GeometryVisibility::Visible),
                ("wheel_front_r", -1.1, -0.82, vis_hidden),
                ("wheel_rear_r", 1.1, -0.82, vis_hidden),
            ] {
                v.push(UnderstoodComponent {
                    id: wid.into(),
                    parent_id: Some("chassis".into()),
                    role: "wheel".into(),
                    semantic_identity: wid.into(),
                    shape_hint: "cylinder".into(),
                    bounds_norm: [0.16, 0.62, 0.84, 0.96],
                    centroid_norm: [0.5, 0.79],
                    dimensions_m: [0.64, 0.64, 0.24],
                    center_m: [wx, 0.32, wz],
                    rot_deg: [90.0, 0.0, 0.0],
                    shape_params: BTreeMap::new(),
                    material: m1.clone(),
                    spatial_relation: "attached_to chassis axle".into(),
                    visibility: vis,
                    confidence: if vis == GeometryVisibility::Visible { 0.88 } else { z_conf },
                    uncertainty_note: (vis != GeometryVisibility::Visible)
                        .then(|| "Far-side wheel inferred by bilateral vehicle symmetry.".into()),
                    rig_semantics: None,
                });
            }
            v
        }
        AssetCategory::Building => {
            let w = (4.0 * profile.hip_w_frac.clamp(0.5, 1.0)).clamp(2.4, 6.0);
            let h = (5.0 / primary.aspect_ratio.clamp(0.5, 1.8)).clamp(3.0, 9.0);
            let plinth_h = h * 0.12;
            let mass_h = h * 0.68;
            let roof_h = h * 0.20;
            vec![
                UnderstoodComponent {
                    id: "plinth".into(),
                    parent_id: None,
                    role: "foundation".into(),
                    semantic_identity: "grounded_building_plinth".into(),
                    shape_hint: "box".into(),
                    bounds_norm: [0.10, 0.84, 0.90, 1.0],
                    centroid_norm: [0.5, 0.92],
                    dimensions_m: [w * 1.08, plinth_h, w * 1.08],
                    center_m: [0.0, plinth_h * 0.5, 0.0],
                    rot_deg: [0.0; 3],
                    shape_params: BTreeMap::new(),
                    material: m1,
                    spatial_relation: "grounded y=0".into(),
                    visibility: GeometryVisibility::Visible,
                    confidence: 0.90,
                    uncertainty_note: None,
                    rig_semantics: None,
                },
                UnderstoodComponent {
                    id: "facade_mass".into(),
                    parent_id: Some("plinth".into()),
                    role: "primary_mass".into(),
                    semantic_identity: "main_architectural_mass".into(),
                    shape_hint: "box".into(),
                    bounds_norm: [0.14, 0.22, 0.86, 0.84],
                    centroid_norm: [0.5, 0.53],
                    dimensions_m: [w, mass_h, w * 0.85],
                    center_m: [0.0, plinth_h + mass_h * 0.5, 0.0],
                    rot_deg: [0.0; 3],
                    shape_params: BTreeMap::new(),
                    material: m0,
                    spatial_relation: "above plinth".into(),
                    visibility: vis_hidden,
                    confidence: z_conf,
                    uncertainty_note: (!has_multi_view).then(|| "Rear facade depth and back openings inferred.".into()),
                    rig_semantics: None,
                },
                UnderstoodComponent {
                    id: "roof_crown".into(),
                    parent_id: Some("facade_mass".into()),
                    role: "roof".into(),
                    semantic_identity: "tapered_roof_crown".into(),
                    shape_hint: "cone".into(),
                    bounds_norm: [0.08, 0.04, 0.92, 0.24],
                    centroid_norm: [0.5, 0.14],
                    dimensions_m: [w * 1.12, roof_h, w * 0.95],
                    center_m: [0.0, plinth_h + mass_h + roof_h * 0.5, 0.0],
                    rot_deg: [0.0; 3],
                    shape_params: BTreeMap::from([("topRatio".into(), 0.25)]),
                    material: m2.clone(),
                    spatial_relation: "above facade_mass".into(),
                    visibility: GeometryVisibility::Visible,
                    confidence: 0.84,
                    uncertainty_note: None,
                    rig_semantics: None,
                },
            ]
        }
        AssetCategory::Furniture => vec![
            UnderstoodComponent {
                id: "leg_base".into(),
                parent_id: None,
                role: "support_legs".into(),
                semantic_identity: "furniture_support_frame".into(),
                shape_hint: "box".into(),
                bounds_norm: [0.15, 0.35, 0.85, 1.0],
                centroid_norm: [0.5, 0.67],
                dimensions_m: [1.10, 0.70, 0.66],
                center_m: [0.0, 0.35, 0.0],
                rot_deg: [0.0; 3],
                shape_params: BTreeMap::new(),
                material: m1,
                spatial_relation: "grounded y=0".into(),
                visibility: vis_hidden,
                confidence: z_conf,
                uncertainty_note: (!has_multi_view).then(|| "Rear leg pairs inferred from front symmetry.".into()),
                rig_semantics: None,
            },
            UnderstoodComponent {
                id: "top_panel".into(),
                parent_id: Some("leg_base".into()),
                role: "primary_surface".into(),
                semantic_identity: "tabletop_or_seat_panel".into(),
                shape_hint: "bevel_box".into(),
                bounds_norm: [0.08, 0.25, 0.92, 0.38],
                centroid_norm: [0.5, 0.31],
                dimensions_m: [1.35, 0.08, 0.80],
                center_m: [0.0, 0.74, 0.0],
                rot_deg: [0.0; 3],
                shape_params: BTreeMap::from([("bevelFrac".into(), 0.06)]),
                material: m0,
                spatial_relation: "above leg_base".into(),
                visibility: GeometryVisibility::Visible,
                confidence: 0.91,
                uncertainty_note: None,
                rig_semantics: None,
            },
        ],
        AssetCategory::Mechanical => vec![
            UnderstoodComponent {
                id: "housing".into(),
                parent_id: None,
                role: "mechanical_body".into(),
                semantic_identity: "machined_enclosure_housing".into(),
                shape_hint: "bevel_box".into(),
                bounds_norm: [0.15, 0.20, 0.85, 0.90],
                centroid_norm: [0.5, 0.55],
                dimensions_m: [1.60, 0.80, 1.20],
                center_m: [0.0, 0.40, 0.0],
                rot_deg: [0.0; 3],
                shape_params: BTreeMap::from([("bevelFrac".into(), 0.06)]),
                material: m0,
                spatial_relation: "grounded y=0".into(),
                visibility: vis_hidden,
                confidence: z_conf,
                uncertainty_note: (!has_multi_view).then(|| "Internal bore depth / rear flange thickness inferred.".into()),
                rig_semantics: None,
            },
            UnderstoodComponent {
                id: "collar_shaft".into(),
                parent_id: Some("housing".into()),
                role: "mechanical_boss".into(),
                semantic_identity: "cylindrical_shaft_boss".into(),
                shape_hint: "cylinder".into(),
                bounds_norm: [0.35, 0.05, 0.65, 0.25],
                centroid_norm: [0.5, 0.15],
                dimensions_m: [0.52, 0.42, 0.52],
                center_m: [0.0, 1.01, 0.0],
                rot_deg: [0.0; 3],
                shape_params: BTreeMap::new(),
                material: m1,
                spatial_relation: "above housing".into(),
                visibility: GeometryVisibility::Visible,
                confidence: 0.88,
                uncertainty_note: None,
                rig_semantics: None,
            },
        ],
        AssetCategory::Generic | AssetCategory::Character => vec![
            UnderstoodComponent {
                id: "base_plinth".into(),
                parent_id: None,
                role: "base".into(),
                semantic_identity: "primary_support_base".into(),
                shape_hint: "box".into(),
                bounds_norm: [0.18, 0.68, 0.82, 1.0],
                centroid_norm: [0.5, 0.84],
                dimensions_m: [1.20, 0.28, 1.20],
                center_m: [0.0, 0.14, 0.0],
                rot_deg: [0.0; 3],
                shape_params: BTreeMap::new(),
                material: m1,
                spatial_relation: "grounded y=0".into(),
                visibility: GeometryVisibility::Visible,
                confidence: 0.86,
                uncertainty_note: None,
                rig_semantics: None,
            },
            UnderstoodComponent {
                id: "primary_mass".into(),
                parent_id: Some("base_plinth".into()),
                role: "primary_body".into(),
                semantic_identity: "main_silhouette_volume".into(),
                shape_hint: "bevel_box".into(),
                bounds_norm: [0.22, 0.14, 0.78, 0.70],
                centroid_norm: [0.5, 0.42],
                dimensions_m: [0.95 * profile.shoulder_w_frac.max(0.4), 0.90, 0.85],
                center_m: [0.0, 0.73, 0.0],
                rot_deg: [0.0; 3],
                shape_params: BTreeMap::from([("bevelFrac".into(), 0.06)]),
                material: m0,
                spatial_relation: "above base_plinth".into(),
                visibility: vis_hidden,
                confidence: z_conf,
                uncertainty_note: (!has_multi_view).then(|| "Rear surface geometry inferred from single silhouette.".into()),
                rig_semantics: None,
            },
        ],
    };

    if let Some(p_raw) = prompt_hint {
        let pl = p_raw.to_ascii_lowercase();
        if (pl.contains("antenna") || pl.contains("spoiler")) && !comps.is_empty() {
            let root_id = comps[0].id.clone();
            let top_y = comps.iter().map(|c| c.center_m[1] + c.dimensions_m[1] * 0.5).fold(0.5f32, f32::max);
            comps.push(UnderstoodComponent {
                id: if pl.contains("spoiler") { "rear_spoiler".into() } else { "top_antenna".into() },
                parent_id: Some(root_id),
                role: "accessory".into(),
                semantic_identity: if pl.contains("spoiler") { "aerodynamic_spoiler".into() } else { "mounted_antenna".into() },
                shape_hint: if pl.contains("spoiler") { "bevel_box".into() } else { "cylinder".into() },
                bounds_norm: [0.40, 0.02, 0.60, 0.16],
                centroid_norm: [0.50, 0.09],
                dimensions_m: if pl.contains("spoiler") { [0.22, 0.18, 1.35] } else { [0.06, 0.45, 0.06] },
                center_m: [0.0, top_y + 0.14, 0.0],
                rot_deg: [0.0; 3],
                shape_params: BTreeMap::new(),
                material: m2,
                spatial_relation: "mounted on superstructure".into(),
                visibility: GeometryVisibility::Visible,
                confidence: 0.78,
                uncertainty_note: None,
                rig_semantics: None,
            });
        }
    }

    comps
}

/// Reusable Visual Understanding analysis across single images or multi-view sheets.
pub fn analyze_image_for_3d(
    image_bytes: &[u8],
    category_hint: Option<&str>,
    workflow_hint: Option<&str>,
    prompt_hint: Option<&str>,
) -> Result<VisualUnderstandingReport, String> {
    let (rgba, w, h) = decode_sheet_image_checked(image_bytes)?;
    let matte_cfg = MatteConfig::default();
    let (mask, fg_bbox) = extract_shadow_safe_mask(&rgba, w, h, &matte_cfg);
    if fg_bbox == [0, 0, 0, 0] || !mask.iter().any(|&b| b) {
        return Err("[PERIKSA] Visual understanding menemukan foreground kosong pada gambar masukan.".into());
    }

    let mut panels = detect_sheet_panels(&rgba, w, h, &matte_cfg);
    if panels.is_empty() {
        panels.push(SheetPanelSpec {
            id: "view_0".into(),
            kind: "view".into(),
            yaw_deg: Some(0.0),
            authoritative: true,
            box_px: fg_bbox,
            ground_y: Some(fg_bbox[3]),
            engine_expr: None,
            crop_path: None,
            crop_sha256: None,
        });
    }

    // Keep primary view panels (up to 6)
    let view_panels: Vec<SheetPanelSpec> = panels
        .into_iter()
        .filter(|p| p.kind == "view")
        .take(6)
        .collect();
    let view_panels = if view_panels.is_empty() {
        vec![SheetPanelSpec {
            id: "view_0".into(),
            kind: "view".into(),
            yaw_deg: Some(0.0),
            authoritative: true,
            box_px: fg_bbox,
            ground_y: Some(fg_bbox[3]),
            engine_expr: None,
            crop_path: None,
            crop_sha256: None,
        }]
    } else {
        view_panels
    };

    let profiles: Vec<PanelProfile> = view_panels
        .iter()
        .map(|p| measure_panel_profile(&mask, w, p.box_px))
        .collect();
    let labels = classify_view_labels(&view_panels, &profiles);

    let views: Vec<IdentifiedView> = view_panels
        .iter()
        .zip(profiles.iter())
        .zip(labels.into_iter())
        .map(|((p, prof), (label, angle))| {
            let bw = (p.box_px[2] - p.box_px[0] + 1).max(1) as f32;
            let bh = (p.box_px[3] - p.box_px[1] + 1).max(1) as f32;
            IdentifiedView {
                id: p.id.clone(),
                view_label: label,
                angle_deg: angle,
                bounds_px: p.box_px,
                bounds_norm: [
                    p.box_px[0] as f32 / (w as f32),
                    p.box_px[1] as f32 / (h as f32),
                    (p.box_px[2] + 1) as f32 / (w as f32),
                    (p.box_px[3] + 1) as f32 / (h as f32),
                ],
                aspect_ratio: bw / bh,
                fill_ratio: prof.fill,
                symmetry_x: prof.sym_x,
                center_x_norm: prof.center_x_norm,
            }
        })
        .collect();

    let primary = &views[0];
    let primary_prof = &profiles[0];
    let has_multi_view = views.len() >= 2;
    let multi_view_consistency = compute_multi_view_consistency(&views);
    let pose_orientation = if has_multi_view {
        "multi_view_turnaround".to_string()
    } else {
        primary.view_label.clone()
    };
    let rules = PaletteSlotRules::load_embedded()?;
    let palette_entries = extract_oklab_palette(&rgba, w, h, &mask, &rules);
    let palette = palette_to_materials(&palette_entries);
    let asset_category =
        AssetCategory::from_hints(category_hint, workflow_hint, prompt_hint, primary.aspect_ratio);

    let mut uncertainty_notes = Vec::new();
    let mut texture_projection = None;
    let mut detected_style = None;
    let mut projected_texture_png = None;
    let (components, anatomical_proportions) = if asset_category == AssetCategory::Character {
        let scan = scan_character_silhouette(&rgba, w, h, &mask, primary.bounds_px);
        let raster = BoxRaster::new(&rgba, w, h, &mask, primary.bounds_px);
        let skin = find_material(&palette, &["skin", "primary"], 0);
        let outfit = find_material(&palette, &["primary", "outfit", "other"], 0);
        let hair = find_material(&palette, &["hair", "secondary", "accent"], 1);
        let accent = find_material(&palette, &["accent", "metal", "secondary"], 3);
        let p = primary_prof;
        let has_skirt_hint = p.hip_w_frac > p.waist_w_frac * 1.10
            || (p.hip_w_frac > p.lower_w_frac * 1.35 && p.hip_w_frac > 0.60);
        let sculpt = sculpt_stylized_character(&SculptInputs {
            scan: &scan,
            raster: &raster,
            aspect_w_over_h: primary.aspect_ratio,
            has_multi_view,
            consistency: multi_view_consistency,
            has_skirt_hint,
            prompt_hint,
            skin_fallback: &skin,
            outfit_fallback: &outfit,
            hair_fallback: &hair,
            accent_fallback: &accent,
        });
        if !has_multi_view {
            uncertainty_notes.push(
                "Single-view character input: back geometry, hair back-mass, and Z-thickness are explicitly inferred (not directly observed)."
                    .into(),
            );
        }
        match build_projected_foreground_texture_png(&rgba, w, h, &mask, primary.bounds_px) {
            Ok(png) => {
                projected_texture_png = Some(png);
                texture_projection = Some(sculpt.projection);
            }
            Err(e) => uncertainty_notes.push(format!("Texture projection skipped: {e}")),
        }
        detected_style = Some(sculpt.style_detected.to_string());
        (sculpt.components, Some(sculpt.proportions))
    } else {
        (
            decompose_non_character_components(
                asset_category,
                primary,
                primary_prof,
                &palette,
                has_multi_view,
                multi_view_consistency,
                prompt_hint,
                &mut uncertainty_notes,
            ),
            None,
        )
    };

    Ok(VisualUnderstandingReport {
        schema: "aetheria.visual-understanding/v1".into(),
        asset_category,
        recognition_backend: "heuristic_raster_oklab".into(),
        pose_orientation,
        image_width: w,
        image_height: h,
        has_multi_view,
        multi_view_consistency,
        views,
        palette,
        components,
        anatomical_proportions,
        uncertainty_notes,
        texture_projection,
        detected_style,
        projected_texture_png,
    })
}

/// Applies optional structured multimodal vision annotations emitted by an upstream
/// vision/chat turn onto `VisualUnderstandingReport`, updating materials, dimensions,
/// pose, or appending extra semantic components cleanly while preserving `heuristic_raster_oklab`
/// fallback provenance whenever omitted.
pub fn apply_vision_semantic_annotation(
    report: &mut VisualUnderstandingReport,
    ann: &serde_json::Value,
) {
    let Some(obj) = ann.as_object() else {
        return;
    };
    report.recognition_backend = obj
        .get("recognitionBackend")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("multimodal_vision_annotation")
        .to_string();
    if let Some(pose) = obj
        .get("poseOrientation")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        report.pose_orientation = pose.to_string();
    }
    if let Some(cat_str) = obj.get("category").and_then(serde_json::Value::as_str) {
        report.asset_category = AssetCategory::from_hints(Some(cat_str), None, None, 1.0);
    }
    if let Some(arr) = obj.get("components").and_then(serde_json::Value::as_array) {
        for item in arr {
            let Some(cid) = item.get("id").and_then(serde_json::Value::as_str).map(str::trim) else {
                continue;
            };
            if cid.is_empty() {
                continue;
            }
            if let Some(existing) = report.components.iter_mut().find(|c| c.id == cid) {
                if let Some(sh) = item.get("shapeHint").and_then(serde_json::Value::as_str) {
                    existing.shape_hint = sh.trim().to_string();
                }
                if let Some(col) = item.get("colorHex").and_then(serde_json::Value::as_str) {
                    existing.material.color_hex = col.trim().to_string();
                }
                if let Some(dims) = item.get("dimensionsM").and_then(serde_json::Value::as_array) {
                    if dims.len() == 3 {
                        existing.dimensions_m = [
                            dims[0].as_f64().unwrap_or(existing.dimensions_m[0] as f64) as f32,
                            dims[1].as_f64().unwrap_or(existing.dimensions_m[1] as f64) as f32,
                            dims[2].as_f64().unwrap_or(existing.dimensions_m[2] as f64) as f32,
                        ];
                    }
                }
                if let Some(ctr) = item.get("centerM").and_then(serde_json::Value::as_array) {
                    if ctr.len() == 3 {
                        existing.center_m = [
                            ctr[0].as_f64().unwrap_or(existing.center_m[0] as f64) as f32,
                            ctr[1].as_f64().unwrap_or(existing.center_m[1] as f64) as f32,
                            ctr[2].as_f64().unwrap_or(existing.center_m[2] as f64) as f32,
                        ];
                    }
                }
                if let Some(vis) = item.get("visibility").and_then(serde_json::Value::as_str) {
                    existing.visibility = match vis.trim().to_ascii_lowercase().as_str() {
                        "visible" => GeometryVisibility::Visible,
                        "partially_occluded" => GeometryVisibility::PartiallyOccluded,
                        "inferred" => GeometryVisibility::Inferred,
                        _ => GeometryVisibility::Unknown,
                    };
                }
            } else {
                let role = item
                    .get("role")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("prop_detail")
                    .to_string();
                let shape_hint = item
                    .get("shapeHint")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("cylinder")
                    .to_string();
                let color_hex = item
                    .get("colorHex")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("#d4af37")
                    .to_string();
                let dims = item
                    .get("dimensionsM")
                    .and_then(serde_json::Value::as_array)
                    .filter(|a| a.len() == 3)
                    .map(|a| {
                        [
                            a[0].as_f64().unwrap_or(0.18) as f32,
                            a[1].as_f64().unwrap_or(0.18) as f32,
                            a[2].as_f64().unwrap_or(0.18) as f32,
                        ]
                    })
                    .unwrap_or([0.18, 0.18, 0.18]);
                let ctr = item
                    .get("centerM")
                    .and_then(serde_json::Value::as_array)
                    .filter(|a| a.len() == 3)
                    .map(|a| {
                        [
                            a[0].as_f64().unwrap_or(0.0) as f32,
                            a[1].as_f64().unwrap_or(1.1) as f32,
                            a[2].as_f64().unwrap_or(0.0) as f32,
                        ]
                    })
                    .unwrap_or([0.0, 1.1, 0.0]);
                report.components.push(UnderstoodComponent {
                    id: cid.to_string(),
                    parent_id: item
                        .get("parentId")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string),
                    role,
                    semantic_identity: item
                        .get("semanticIdentity")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(cid)
                        .to_string(),
                    shape_hint,
                    bounds_norm: [0.4, 0.4, 0.6, 0.6],
                    centroid_norm: [0.5, 0.5],
                    dimensions_m: dims,
                    center_m: ctr,
                    rot_deg: [0.0, 0.0, 0.0],
                    shape_params: BTreeMap::new(),
                    material: UnderstoodMaterial {
                        slot: cid.to_string(),
                        color_hex,
                        coverage: 0.05,
                        metallic: 0.25,
                        roughness: 0.45,
                    },
                    spatial_relation: item
                        .get("spatialRelation")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("attached")
                        .to_string(),
                    visibility: GeometryVisibility::Visible,
                    confidence: 0.85,
                    uncertainty_note: None,
                    rig_semantics: item
                        .get("bone")
                        .and_then(serde_json::Value::as_str)
                        .map(|b| ComponentRigSemantics {
                            bone: b.to_string(),
                            symmetry_pair: None,
                            clothing_layer: None,
                        }),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw_rect(buf: &mut [u8], w: u32, x0: u32, y0: u32, x1: u32, y1: u32, rgba: [u8; 4]) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let i = ((y * w + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&rgba);
            }
        }
    }

    #[test]
    fn single_view_character_marks_hidden_regions_inferred_and_detects_anatomy() {
        let (w, h) = (128u32, 256u32);
        let mut buf = vec![245u8; (w * h * 4) as usize];
        // Head, hair, torso, skirt flare, arms, legs
        draw_rect(&mut buf, w, 48, 20, 80, 56, [245, 205, 180, 255]);
        draw_rect(&mut buf, w, 44, 16, 84, 30, [45, 65, 130, 255]);
        draw_rect(&mut buf, w, 34, 60, 94, 128, [160, 195, 235, 255]);
        draw_rect(&mut buf, w, 24, 128, 104, 178, [50, 75, 145, 255]);
        draw_rect(&mut buf, w, 46, 178, 58, 240, [245, 205, 180, 255]);
        draw_rect(&mut buf, w, 70, 178, 82, 240, [245, 205, 180, 255]);

        let png = aetheria_rig::encode_rgba_png(w, h, buf).expect("png");
        let rep = analyze_image_for_3d(&png, Some("character"), Some("image_to_character"), None)
            .expect("analyze");
        assert_eq!(rep.asset_category, AssetCategory::Character);
        assert!(!rep.has_multi_view);
        assert!(rep.anatomical_proportions.is_some());
        assert!(!rep.uncertainty_notes.is_empty());
        assert!(rep.components.iter().any(|c| c.id == "head" && c.visibility == GeometryVisibility::Visible));
        assert!(rep.components.iter().any(|c| c.id == "hair_back" && c.visibility == GeometryVisibility::Inferred));
        assert!(rep.components.iter().any(|c| c.id == "clothing_skirt"));
    }

    #[test]
    fn vehicle_category_reuses_visual_understanding_without_humanoid_hardcoding() {
        let (w, h) = (256u32, 128u32);
        let mut buf = vec![240u8; (w * h * 4) as usize];
        draw_rect(&mut buf, w, 24, 52, 232, 92, [190, 45, 45, 255]);
        draw_rect(&mut buf, w, 66, 26, 178, 54, [150, 195, 225, 255]);
        draw_rect(&mut buf, w, 46, 86, 76, 114, [35, 35, 40, 255]);
        draw_rect(&mut buf, w, 176, 86, 206, 114, [35, 35, 40, 255]);

        let png = aetheria_rig::encode_rgba_png(w, h, buf).expect("png");
        let rep = analyze_image_for_3d(&png, Some("vehicle"), Some("image_to_vehicle"), None)
            .expect("analyze vehicle");
        assert_eq!(rep.asset_category, AssetCategory::Vehicle);
        assert!(rep.anatomical_proportions.is_none());
        assert!(rep.components.iter().any(|c| c.id == "chassis"));
        assert!(rep.components.iter().any(|c| c.id == "cabin"));
        assert!(rep.components.iter().any(|c| c.role == "wheel"));
    }
}
