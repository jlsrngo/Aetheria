//! Shared Reusable Visual Understanding (Fase 2 — `unify-image-to-3d`).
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
use serde::{Deserialize, Serialize};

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
    /// Normalized `[min_x, min_y, max_x, max_y]` in primary foreground space (`[0, 1]`, top-down Y).
    pub bounds_norm: [f32; 4],
    pub centroid_norm: [f32; 2],
    /// Estimated Y-up dimensions `[width_x, height_y, depth_z]` in metres.
    pub dimensions_m: [f32; 3],
    pub material: UnderstoodMaterial,
    pub spatial_relation: String,
    pub visibility: GeometryVisibility,
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_semantics: Option<ComponentRigSemantics>,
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
    pub image_width: u32,
    pub image_height: u32,
    pub has_multi_view: bool,
    pub views: Vec<IdentifiedView>,
    pub palette: Vec<UnderstoodMaterial>,
    pub components: Vec<UnderstoodComponent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anatomical_proportions: Option<AnatomicalProportions>,
    #[serde(default)]
    pub uncertainty_notes: Vec<String>,
}

struct PanelProfile {
    sym_x: f32,
    fill: f32,
    center_x_norm: f32,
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

fn decompose_character_components(
    primary: &IdentifiedView,
    profile: &PanelProfile,
    palette: &[UnderstoodMaterial],
    has_multi_view: bool,
    uncertainty_notes: &mut Vec<String>,
) -> (Vec<UnderstoodComponent>, AnatomicalProportions) {
    let total_h = 1.66f32;
    let body_w = (primary.aspect_ratio * total_h * profile.shoulder_w_frac).clamp(0.32, 0.58);
    let depth_conf = if has_multi_view { 0.88 } else { 0.46 };
    let depth_vis = if has_multi_view {
        GeometryVisibility::Visible
    } else {
        GeometryVisibility::Inferred
    };
    let back_note = (!has_multi_view).then(|| {
        "Depth Z and rear surface inferred from single view with symmetry/canonical proportion prior.".to_string()
    });
    if !has_multi_view {
        uncertainty_notes.push(
            "Single-view character input: back geometry, hair back-mass, and Z-thickness are explicitly inferred (not directly observed)."
                .into(),
        );
    }

    let skin_mat = find_material(palette, &["skin", "primary"], 0);
    let hair_mat = find_material(palette, &["hair", "secondary", "accent"], 1);
    let primary_mat = find_material(palette, &["primary", "outfit", "other"], 0);
    let secondary_mat = find_material(palette, &["secondary", "accent", "other"], 2);
    let accent_mat = find_material(palette, &["accent", "metal", "secondary"], 3);

    let head_h = (total_h * 0.145).clamp(0.19, 0.27);
    let head_w = (head_h * 0.88 * (0.85 + 0.35 * profile.head_w_frac)).clamp(0.17, 0.25);
    let torso_w = (body_w * 0.56).clamp(0.22, 0.36);
    let torso_d = (torso_w * (0.58 + 0.12 * profile.fill)).clamp(0.14, 0.24);
    let pelvis_w = (torso_w * (profile.hip_w_frac / profile.shoulder_w_frac.max(0.2)).clamp(0.78, 1.15)).clamp(0.20, 0.36);
    let has_skirt = profile.hip_w_frac > profile.waist_w_frac * 1.10
        || (profile.hip_w_frac > profile.lower_w_frac * 1.35 && profile.hip_w_frac > 0.60);

    let prop = AnatomicalProportions {
        total_height_m: total_h,
        head_to_body_ratio: total_h / head_h,
        shoulder_to_hip_ratio: profile.shoulder_w_frac / profile.hip_w_frac.max(0.1),
        torso_fraction: 0.32,
        leg_fraction: 0.48,
        waist_center_x_norm: profile.center_x_norm,
    };

    let mut comps = vec![
        UnderstoodComponent {
            id: "pelvis".into(),
            parent_id: None,
            role: "anatomy_root".into(),
            semantic_identity: "pelvis".into(),
            bounds_norm: [0.35, 0.48, 0.65, 0.58],
            centroid_norm: [0.5, 0.53],
            dimensions_m: [pelvis_w, 0.16, torso_d],
            material: primary_mat.clone(),
            spatial_relation: "root_grounded_via_legs".into(),
            visibility: GeometryVisibility::Visible,
            confidence: 0.90,
            uncertainty_note: None,
            rig_semantics: Some(ComponentRigSemantics {
                bone: "Hips".into(),
                symmetry_pair: None,
                clothing_layer: Some(1),
            }),
        },
        UnderstoodComponent {
            id: "torso".into(),
            parent_id: Some("pelvis".into()),
            role: "anatomy_torso".into(),
            semantic_identity: "torso_chest".into(),
            bounds_norm: [0.32, 0.22, 0.68, 0.48],
            centroid_norm: [0.5, 0.35],
            dimensions_m: [torso_w, 0.44, torso_d],
            material: primary_mat.clone(),
            spatial_relation: "above pelvis".into(),
            visibility: if has_multi_view { GeometryVisibility::Visible } else { GeometryVisibility::PartiallyOccluded },
            confidence: if has_multi_view { 0.92 } else { 0.72 },
            uncertainty_note: back_note.clone(),
            rig_semantics: Some(ComponentRigSemantics {
                bone: "SpineUpper".into(),
                symmetry_pair: None,
                clothing_layer: Some(1),
            }),
        },
        UnderstoodComponent {
            id: "head".into(),
            parent_id: Some("torso".into()),
            role: "anatomy_head_face".into(),
            semantic_identity: "head_and_facial_region".into(),
            bounds_norm: [0.38, 0.03, 0.62, 0.21],
            centroid_norm: [0.5, 0.12],
            dimensions_m: [head_w, head_h, head_w * 0.96],
            material: skin_mat,
            spatial_relation: "above torso".into(),
            visibility: GeometryVisibility::Visible,
            confidence: 0.94,
            uncertainty_note: None,
            rig_semantics: Some(ComponentRigSemantics {
                bone: "Head".into(),
                symmetry_pair: None,
                clothing_layer: Some(0),
            }),
        },
        UnderstoodComponent {
            id: "hair_crown".into(),
            parent_id: Some("head".into()),
            role: "hair_section".into(),
            semantic_identity: "hair_front_and_crown".into(),
            bounds_norm: [0.34, 0.01, 0.66, 0.18],
            centroid_norm: [0.5, 0.09],
            dimensions_m: [head_w * 1.14, head_h * 0.92, head_w * 1.10],
            material: hair_mat.clone(),
            spatial_relation: "attached_to head".into(),
            visibility: GeometryVisibility::Visible,
            confidence: 0.88,
            uncertainty_note: None,
            rig_semantics: Some(ComponentRigSemantics {
                bone: "Head".into(),
                symmetry_pair: None,
                clothing_layer: Some(1),
            }),
        },
        UnderstoodComponent {
            id: "hair_back".into(),
            parent_id: Some("head".into()),
            role: "hair_section_back".into(),
            semantic_identity: "hair_back_drape".into(),
            bounds_norm: [0.33, 0.06, 0.67, 0.34],
            centroid_norm: [0.5, 0.20],
            dimensions_m: [head_w * 1.18, head_h * 1.35, head_w * 0.45],
            material: hair_mat,
            spatial_relation: "behind head".into(),
            visibility: depth_vis,
            confidence: depth_conf,
            uncertainty_note: back_note.clone(),
            rig_semantics: Some(ComponentRigSemantics {
                bone: "Head".into(),
                symmetry_pair: None,
                clothing_layer: Some(1),
            }),
        },
    ];

    for (side, dir, bone_u, bone_h) in [
        ("l", -1.0f32, "UpperArmL", "HandL"),
        ("r", 1.0f32, "UpperArmR", "HandR"),
    ] {
        let pair = if side == "l" { "arm_r" } else { "arm_l" };
        let h_pair = if side == "l" { "hand_r" } else { "hand_l" };
        let ax = if dir < 0.0 { 0.22 } else { 0.78 };
        comps.push(UnderstoodComponent {
            id: format!("arm_{side}"),
            parent_id: Some("torso".into()),
            role: "anatomy_limb".into(),
            semantic_identity: format!("arm_{side}"),
            bounds_norm: [ax - 0.06, 0.24, ax + 0.06, 0.48],
            centroid_norm: [ax, 0.36],
            dimensions_m: [0.095, 0.46, 0.095],
            material: secondary_mat.clone(),
            spatial_relation: format!("attached_to torso ({side})"),
            visibility: GeometryVisibility::Visible,
            confidence: 0.85,
            uncertainty_note: None,
            rig_semantics: Some(ComponentRigSemantics {
                bone: bone_u.into(),
                symmetry_pair: Some(pair.into()),
                clothing_layer: Some(1),
            }),
        });
        comps.push(UnderstoodComponent {
            id: format!("hand_{side}"),
            parent_id: Some(format!("arm_{side}")),
            role: "anatomy_hand".into(),
            semantic_identity: format!("hand_{side}"),
            bounds_norm: [ax - 0.04, 0.48, ax + 0.04, 0.54],
            centroid_norm: [ax, 0.51],
            dimensions_m: [0.07, 0.09, 0.06],
            material: find_material(palette, &["skin"], 0),
            spatial_relation: format!("below arm_{side}"),
            visibility: GeometryVisibility::PartiallyOccluded,
            confidence: 0.70,
            uncertainty_note: Some("Finger articulation summarized to hand envelope.".into()),
            rig_semantics: Some(ComponentRigSemantics {
                bone: bone_h.into(),
                symmetry_pair: Some(h_pair.into()),
                clothing_layer: Some(0),
            }),
        });
    }

    for (side, dir, bone_l, bone_f) in [
        ("l", -1.0f32, "ThighL", "FootL"),
        ("r", 1.0f32, "ThighR", "FootR"),
    ] {
        let pair = if side == "l" { "leg_r" } else { "leg_l" };
        let f_pair = if side == "l" { "foot_r" } else { "foot_l" };
        let lx = if dir < 0.0 { 0.41 } else { 0.59 };
        comps.push(UnderstoodComponent {
            id: format!("leg_{side}"),
            parent_id: Some("pelvis".into()),
            role: "anatomy_leg".into(),
            semantic_identity: format!("leg_{side}"),
            bounds_norm: [lx - 0.06, 0.56, lx + 0.06, 0.92],
            centroid_norm: [lx, 0.74],
            dimensions_m: [0.125, 0.76, 0.125],
            material: primary_mat.clone(),
            spatial_relation: "below pelvis".into(),
            visibility: if has_skirt { GeometryVisibility::PartiallyOccluded } else { GeometryVisibility::Visible },
            confidence: if has_skirt && !has_multi_view { 0.58 } else { 0.88 },
            uncertainty_note: has_skirt.then(|| "Upper thigh partially occluded by skirt/lower garment layer.".into()),
            rig_semantics: Some(ComponentRigSemantics {
                bone: bone_l.into(),
                symmetry_pair: Some(pair.into()),
                clothing_layer: Some(0),
            }),
        });
        comps.push(UnderstoodComponent {
            id: format!("foot_{side}"),
            parent_id: Some(format!("leg_{side}")),
            role: "anatomy_foot".into(),
            semantic_identity: format!("foot_{side}"),
            bounds_norm: [lx - 0.06, 0.92, lx + 0.06, 1.0],
            centroid_norm: [lx, 0.96],
            dimensions_m: [0.095, 0.075, 0.19],
            material: accent_mat.clone(),
            spatial_relation: format!("below leg_{side} grounded y=0"),
            visibility: GeometryVisibility::Visible,
            confidence: 0.86,
            uncertainty_note: None,
            rig_semantics: Some(ComponentRigSemantics {
                bone: bone_f.into(),
                symmetry_pair: Some(f_pair.into()),
                clothing_layer: Some(1),
            }),
        });
    }

    if has_skirt {
        comps.push(UnderstoodComponent {
            id: "clothing_skirt".into(),
            parent_id: Some("pelvis".into()),
            role: "clothing_layer".into(),
            semantic_identity: "pleated_or_flared_skirt".into(),
            bounds_norm: [0.30, 0.52, 0.70, 0.74],
            centroid_norm: [0.50, 0.63],
            dimensions_m: [pelvis_w * 1.48, 0.34, pelvis_w * 1.38],
            material: secondary_mat,
            spatial_relation: "attached_to pelvis outer layer".into(),
            visibility: depth_vis,
            confidence: if has_multi_view { 0.86 } else { 0.62 },
            uncertainty_note: back_note,
            rig_semantics: Some(ComponentRigSemantics {
                bone: "Hips".into(),
                symmetry_pair: None,
                clothing_layer: Some(2),
            }),
        });
    }

    if palette.iter().any(|p| p.slot == "accent" || p.slot == "metal") {
        comps.push(UnderstoodComponent {
            id: "accessory_crest".into(),
            parent_id: Some("torso".into()),
            role: "accessory".into(),
            semantic_identity: "chest_accessory_badge".into(),
            bounds_norm: [0.46, 0.25, 0.54, 0.32],
            centroid_norm: [0.50, 0.285],
            dimensions_m: [0.10, 0.10, 0.05],
            material: accent_mat,
            spatial_relation: "attached_to torso front".into(),
            visibility: GeometryVisibility::Visible,
            confidence: 0.76,
            uncertainty_note: None,
            rig_semantics: Some(ComponentRigSemantics {
                bone: "Chest".into(),
                symmetry_pair: None,
                clothing_layer: Some(3),
            }),
        });
    }

    (comps, prop)
}

fn decompose_non_character_components(
    category: AssetCategory,
    primary: &IdentifiedView,
    profile: &PanelProfile,
    palette: &[UnderstoodMaterial],
    has_multi_view: bool,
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
    let z_conf = if has_multi_view { 0.88 } else { 0.48 };

    match category {
        AssetCategory::Vehicle => {
            let len_x = (3.6 * primary.aspect_ratio.clamp(1.1, 2.5) / 1.8).clamp(2.8, 4.8);
            let h_y = 1.45;
            let w_z = 1.75;
            vec![
                UnderstoodComponent {
                    id: "chassis".into(),
                    parent_id: None,
                    role: "primary_body".into(),
                    semantic_identity: "vehicle_lower_chassis".into(),
                    bounds_norm: [0.05, 0.38, 0.95, 0.78],
                    centroid_norm: [0.5, 0.58],
                    dimensions_m: [len_x, h_y * 0.42, w_z],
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
                    bounds_norm: [0.22, 0.14, 0.74, 0.42],
                    centroid_norm: [0.48, 0.28],
                    dimensions_m: [len_x * 0.55, h_y * 0.38, w_z * 0.86],
                    material: m2,
                    spatial_relation: "above chassis".into(),
                    visibility: vis_hidden,
                    confidence: z_conf,
                    uncertainty_note: (!has_multi_view).then(|| "Rear cabin taper inferred from single angle.".into()),
                    rig_semantics: None,
                },
                UnderstoodComponent {
                    id: "wheel_front_l".into(),
                    parent_id: Some("chassis".into()),
                    role: "wheel".into(),
                    semantic_identity: "front_wheel".into(),
                    bounds_norm: [0.16, 0.62, 0.34, 0.96],
                    centroid_norm: [0.25, 0.79],
                    dimensions_m: [0.64, 0.64, 0.24],
                    material: m1.clone(),
                    spatial_relation: "attached_to chassis axle front".into(),
                    visibility: GeometryVisibility::Visible,
                    confidence: 0.86,
                    uncertainty_note: None,
                    rig_semantics: None,
                },
                UnderstoodComponent {
                    id: "wheel_rear_l".into(),
                    parent_id: Some("chassis".into()),
                    role: "wheel".into(),
                    semantic_identity: "rear_wheel".into(),
                    bounds_norm: [0.66, 0.62, 0.84, 0.96],
                    centroid_norm: [0.75, 0.79],
                    dimensions_m: [0.64, 0.64, 0.24],
                    material: m1,
                    spatial_relation: "attached_to chassis axle rear".into(),
                    visibility: vis_hidden,
                    confidence: z_conf,
                    uncertainty_note: (!has_multi_view).then(|| "Far-side symmetrical wheels inferred by bilateral symmetry.".into()),
                    rig_semantics: None,
                },
            ]
        }
        AssetCategory::Building => {
            let w = (4.0 * profile.hip_w_frac.clamp(0.5, 1.0)).clamp(2.4, 6.0);
            let h = (5.0 / primary.aspect_ratio.clamp(0.5, 1.8)).clamp(3.0, 9.0);
            vec![
                UnderstoodComponent {
                    id: "plinth".into(),
                    parent_id: None,
                    role: "foundation".into(),
                    semantic_identity: "grounded_building_plinth".into(),
                    bounds_norm: [0.10, 0.84, 0.90, 1.0],
                    centroid_norm: [0.5, 0.92],
                    dimensions_m: [w * 1.08, h * 0.12, w * 1.08],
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
                    bounds_norm: [0.14, 0.22, 0.86, 0.84],
                    centroid_norm: [0.5, 0.53],
                    dimensions_m: [w, h * 0.68, w * 0.85],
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
                    bounds_norm: [0.08, 0.04, 0.92, 0.24],
                    centroid_norm: [0.5, 0.14],
                    dimensions_m: [w * 1.12, h * 0.20, w * 0.95],
                    material: m2,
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
                bounds_norm: [0.15, 0.35, 0.85, 1.0],
                centroid_norm: [0.5, 0.67],
                dimensions_m: [1.10, 0.70, 0.66],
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
                bounds_norm: [0.08, 0.25, 0.92, 0.38],
                centroid_norm: [0.5, 0.31],
                dimensions_m: [1.35, 0.08, 0.80],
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
                bounds_norm: [0.15, 0.20, 0.85, 0.90],
                centroid_norm: [0.5, 0.55],
                dimensions_m: [1.60, 0.80, 1.20],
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
                bounds_norm: [0.35, 0.05, 0.65, 0.25],
                centroid_norm: [0.5, 0.15],
                dimensions_m: [0.52, 0.42, 0.52],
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
                bounds_norm: [0.18, 0.68, 0.82, 1.0],
                centroid_norm: [0.5, 0.84],
                dimensions_m: [1.20, 0.28, 1.20],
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
                bounds_norm: [0.22, 0.14, 0.78, 0.70],
                centroid_norm: [0.5, 0.42],
                dimensions_m: [0.95 * profile.shoulder_w_frac.max(0.4), 0.90, 0.85],
                material: m0,
                spatial_relation: "above base_plinth".into(),
                visibility: vis_hidden,
                confidence: z_conf,
                uncertainty_note: (!has_multi_view).then(|| "Rear surface geometry inferred from single silhouette.".into()),
                rig_semantics: None,
            },
        ],
    }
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
    let rules = PaletteSlotRules::load_embedded()?;
    let palette_entries = extract_oklab_palette(&rgba, w, h, &mask, &rules);
    let palette = palette_to_materials(&palette_entries);
    let asset_category =
        AssetCategory::from_hints(category_hint, workflow_hint, prompt_hint, primary.aspect_ratio);

    let mut uncertainty_notes = Vec::new();
    let (components, anatomical_proportions) = if asset_category == AssetCategory::Character {
        let (c, prop) =
            decompose_character_components(primary, primary_prof, &palette, has_multi_view, &mut uncertainty_notes);
        (c, Some(prop))
    } else {
        (
            decompose_non_character_components(
                asset_category,
                primary,
                primary_prof,
                &palette,
                has_multi_view,
                &mut uncertainty_notes,
            ),
            None,
        )
    };

    Ok(VisualUnderstandingReport {
        schema: "aetheria.visual-understanding/v1".into(),
        asset_category,
        image_width: w,
        image_height: h,
        has_multi_view,
        views,
        palette,
        components,
        anatomical_proportions,
        uncertainty_notes,
    })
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
