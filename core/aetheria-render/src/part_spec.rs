//! M2 — Declarative 3D accessory part specification (`PartSetSpec`) & G2/G3 validator.

use crate::decal_paint::parse_hex_color;
use crate::mesh_modifiers::{validate_modifiers, ModifierSpec};
use crate::skeleton::BoneId;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

pub const MAX_PARTS_PER_CHAR: usize = 24;
pub const MIN_PART_DIM: f32 = 0.005;
pub const MAX_PART_DIM: f32 = 2.0;
pub const MAX_REL_DEPTH: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartSetSpec {
    pub version: u32,
    pub parts: Vec<PartSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartSpec {
    pub id: String,
    pub bone: String,
    pub prim: String, // "box" | "sphere" | "capsule" | "lathe" | "sweep"
    #[serde(default)]
    pub size: Option<[f32; 3]>,
    #[serde(default)]
    pub round: Option<f32>,
    #[serde(default)]
    pub profile: Option<Vec<[f32; 2]>>, // lathe: [height_y, radius]
    #[serde(default)]
    pub path: Option<Vec<[f32; 3]>>, // sweep: 3D control points
    #[serde(default)]
    pub radius_profile: Option<Vec<f32>>, // sweep: radii along path
    pub color: String,
    #[serde(default)]
    pub at: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default)]
    pub rel: Option<PartRelSpec>,
    #[serde(default)]
    pub decal: Option<PartDecalRef>,
    #[serde(default)]
    pub mirror_bone: Option<String>, // Creates separate CCW right/left mesh on mirror_bone (no negative scale!)
    #[serde(default)]
    pub modifiers: Vec<ModifierSpec>, // Optional Blender-Lite CPU modifiers (subsurf, solidify, cloth_folds)
    /// Optional secondary spring channel (`"hair"`, `"bowtie"`, `"secondary"`) adding deterministic world bounce.
    #[serde(default)]
    pub spring: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartRelSpec {
    #[serde(default)]
    pub place_on: Option<String>,
    #[serde(default)]
    pub face: Option<String>, // "+x" | "-x" | "+y" | "-y" | "+z" | "-z"
    #[serde(default)]
    pub gap: f32,
    #[serde(default)]
    pub align_axis: Option<String>,
    #[serde(default)]
    pub align_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartDecalRef {
    #[serde(default)]
    pub target_face: Option<String>,
    pub paint: String,
}

fn check_finite_vec3(v: [f32; 3], field: &str) -> Result<(), String> {
    for (i, &c) in v.iter().enumerate() {
        if !c.is_finite() {
            return Err(format!(
                "[PERIKSA] {}[{}] harus finite (dapat {:?})",
                field, i, c
            ));
        }
    }
    Ok(())
}

pub fn validate_safe_rel_path(rel: &str, field: &str) -> Result<(), String> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return Err(format!("[PERIKSA] field '{}' kosong", field));
    }
    let p = Path::new(trimmed);
    if p.is_absolute()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
    {
        return Err(format!(
            "[PERIKSA] field '{}' tidak boleh path absolut: '{}'",
            field, trimmed
        ));
    }
    for comp in p.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(format!(
                "[PERIKSA] field '{}' mengandung traversal terlarang: '{}'",
                field, trimmed
            ));
        }
    }
    Ok(())
}

pub fn validate_part_set(spec: &PartSetSpec) -> Result<(), String> {
    if spec.version != 1 {
        return Err(format!(
            "[PERIKSA] PartSetSpec.version harus 1 (dapat {})",
            spec.version
        ));
    }
    if spec.parts.is_empty() || spec.parts.len() > MAX_PARTS_PER_CHAR {
        return Err(format!(
            "[PERIKSA] parts jumlah {} harus dalam 1..={}",
            spec.parts.len(),
            MAX_PARTS_PER_CHAR
        ));
    }

    let mut id_map: HashMap<&str, usize> = HashMap::new();
    for (i, p) in spec.parts.iter().enumerate() {
        let pfx = format!("parts[{}]", i);
        if p.id.trim().is_empty() {
            return Err(format!("[PERIKSA] {}.id kosong", pfx));
        }
        if id_map.insert(p.id.as_str(), i).is_some() {
            return Err(format!("[PERIKSA] {}.id ganda: '{}'", pfx, p.id));
        }
        if BoneId::from_name(&p.bone).is_none() {
            return Err(format!(
                "[PERIKSA] {}.bone tidak dikenal: '{}'",
                pfx, p.bone
            ));
        }
        if let Some(mb) = p.mirror_bone.as_deref() {
            if BoneId::from_name(mb).is_none() {
                return Err(format!(
                    "[PERIKSA] {}.mirrorBone tidak dikenal: '{}'",
                    pfx, mb
                ));
            }
        }
        if let Some(slot) = p.color.trim().strip_prefix("@palette.") {
            if slot.trim().is_empty() {
                return Err(format!(
                    "[PERIKSA] {}.color '@palette.' wajib menyebut nama slot",
                    pfx
                ));
            }
        } else {
            parse_hex_color(&p.color, &format!("{}.color", pfx))?;
        }
        if let Some(ref sp) = p.spring {
            let s = sp.trim().to_ascii_lowercase();
            if !s.is_empty() && !matches!(s.as_str(), "hair" | "bowtie" | "secondary" | "none") {
                return Err(format!(
                    "[PERIKSA] {}.spring '{}' tidak dikenal (nilai valid: [hair, bowtie, secondary, none])",
                    pfx, sp
                ));
            }
        }
        check_finite_vec3(p.at, &format!("{}.at", pfx))?;
        check_finite_vec3(p.rot_deg, &format!("{}.rotDeg", pfx))?;
        for &c in &p.at {
            if c.abs() > 2.0 {
                return Err(format!("[PERIKSA] {}.at melebihi ±2.0 m", pfx));
            }
        }

        match p.prim.as_str() {
            "box" | "sphere" | "capsule" => {
                let sz = p.size.ok_or_else(|| {
                    format!("[PERIKSA] {}.size wajib untuk prim '{}'", pfx, p.prim)
                })?;
                check_finite_vec3(sz, &format!("{}.size", pfx))?;
                for (ai, &d) in sz.iter().enumerate() {
                    if d < MIN_PART_DIM || d > MAX_PART_DIM {
                        return Err(format!(
                            "[PERIKSA] {}.size[{}] = {} di luar [{}; {}] m",
                            pfx, ai, d, MIN_PART_DIM, MAX_PART_DIM
                        ));
                    }
                }
                if let Some(r) = p.round {
                    if !r.is_finite() || r < 0.0 || r > 0.5 {
                        return Err(format!("[PERIKSA] {}.round harus [0; 0.5]", pfx));
                    }
                }
            }
            "lathe" => {
                let prof = p
                    .profile
                    .as_ref()
                    .ok_or_else(|| format!("[PERIKSA] {}.profile wajib untuk lathe", pfx))?;
                if prof.len() < 2 || prof.len() > 48 {
                    return Err(format!("[PERIKSA] {}.profile harus 2..=48 titik", pfx));
                }
                for (pi, &[y, r]) in prof.iter().enumerate() {
                    if !y.is_finite()
                        || !r.is_finite()
                        || y.abs() > MAX_PART_DIM
                        || r < MIN_PART_DIM
                        || r > MAX_PART_DIM
                    {
                        return Err(format!(
                            "[PERIKSA] {}.profile[{}] tidak valid ([{}, {}])",
                            pfx, pi, y, r
                        ));
                    }
                }
            }
            "sweep" => {
                let path = p
                    .path
                    .as_ref()
                    .ok_or_else(|| format!("[PERIKSA] {}.path wajib untuk sweep", pfx))?;
                let radii = p
                    .radius_profile
                    .as_ref()
                    .ok_or_else(|| format!("[PERIKSA] {}.radiusProfile wajib untuk sweep", pfx))?;
                if path.len() < 2 || path.len() > 64 {
                    return Err(format!("[PERIKSA] {}.path harus 2..=64 titik", pfx));
                }
                if radii.is_empty() || radii.len() > 64 {
                    return Err(format!("[PERIKSA] {}.radiusProfile harus 1..=64", pfx));
                }
                for (pi, &pt) in path.iter().enumerate() {
                    check_finite_vec3(pt, &format!("{}.path[{}]", pfx, pi))?;
                    if pt[0].abs() > MAX_PART_DIM
                        || pt[1].abs() > MAX_PART_DIM
                        || pt[2].abs() > MAX_PART_DIM
                    {
                        return Err(format!(
                            "[PERIKSA] {}.path[{}] melebihi ±{} m",
                            pfx, pi, MAX_PART_DIM
                        ));
                    }
                }
                for (ri, &rad) in radii.iter().enumerate() {
                    if !rad.is_finite() || rad < MIN_PART_DIM || rad > MAX_PART_DIM {
                        return Err(format!(
                            "[PERIKSA] {}.radiusProfile[{}] di luar batas",
                            pfx, ri
                        ));
                    }
                }
            }
            other => {
                return Err(format!("[PERIKSA] {}.prim '{}' tidak dikenal", pfx, other));
            }
        }

        if let Some(decal) = &p.decal {
            validate_safe_rel_path(&decal.paint, &format!("{}.decal.paint", pfx))?;
        }
        if !p.modifiers.is_empty() {
            validate_modifiers(&p.modifiers, &pfx)?;
        }
    }

    // Validate relational references, cycle freedom, and max depth <= 4
    for (i, p) in spec.parts.iter().enumerate() {
        let Some(rel) = &p.rel else { continue };
        if !rel.gap.is_finite() || rel.gap.abs() > 1.0 {
            return Err(format!("[PERIKSA] parts[{}].rel.gap di luar [-1; 1]", i));
        }
        if let Some(face) = rel.face.as_deref() {
            if !matches!(face, "+x" | "-x" | "+y" | "-y" | "+z" | "-z") {
                return Err(format!(
                    "[PERIKSA] parts[{}].rel.face '{}' tidak valid",
                    i, face
                ));
            }
        }
        let mut cur = p.id.as_str();
        let mut visited = HashSet::new();
        let mut depth = 0usize;
        visited.insert(cur);
        while let Some(next_id) = spec.parts[id_map[cur]]
            .rel
            .as_ref()
            .and_then(|r| r.place_on.as_deref().or(r.align_to.as_deref()))
        {
            if !id_map.contains_key(next_id) {
                return Err(format!(
                    "[PERIKSA] parts[{}].rel merujuk target tak dikenal '{}'",
                    i, next_id
                ));
            }
            if !visited.insert(next_id) {
                return Err(format!(
                    "[PERIKSA] rujukan relasional siklik pada '{}'",
                    next_id
                ));
            }
            depth += 1;
            if depth > MAX_REL_DEPTH {
                return Err(format!(
                    "[PERIKSA] kedalaman rel melebihi batas {} pada '{}'",
                    MAX_REL_DEPTH, p.id
                ));
            }
            cur = next_id;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_box(id: &str, bone: &str) -> PartSpec {
        PartSpec {
            id: id.into(),
            bone: bone.into(),
            prim: "box".into(),
            size: Some([0.18, 0.14, 0.06]),
            round: Some(0.01),
            profile: None,
            path: None,
            radius_profile: None,
            color: "#6b4a2f".into(),
            at: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: None,
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        }
    }

    #[test]
    fn g2_rejects_bad_part_specs() {
        // 1. Unknown bone
        let s1 = PartSetSpec {
            version: 1,
            parts: vec![valid_box("a", "DragonWing")],
        };
        assert!(validate_part_set(&s1).unwrap_err().contains("[PERIKSA]"));

        // 2. Duplicate id
        let s2 = PartSetSpec {
            version: 1,
            parts: vec![valid_box("a", "Pelvis"), valid_box("a", "Pelvis")],
        };
        assert!(validate_part_set(&s2).unwrap_err().contains("[PERIKSA]"));

        // 3. Cyclic rel
        let mut a = valid_box("a", "Pelvis");
        a.rel = Some(PartRelSpec {
            place_on: Some("b".into()),
            face: Some("+y".into()),
            gap: 0.0,
            align_axis: None,
            align_to: None,
        });
        let mut b = valid_box("b", "Pelvis");
        b.rel = Some(PartRelSpec {
            place_on: Some("a".into()),
            face: Some("+y".into()),
            gap: 0.0,
            align_axis: None,
            align_to: None,
        });
        assert!(validate_part_set(&PartSetSpec {
            version: 1,
            parts: vec![a, b]
        })
        .unwrap_err()
        .contains("[PERIKSA]"));

        // 4. Path traversal in decal
        let mut p_bad = valid_box("p", "Pelvis");
        p_bad.decal = Some(PartDecalRef {
            target_face: Some("+z".into()),
            paint: "../secret.json".into(),
        });
        assert!(validate_part_set(&PartSetSpec {
            version: 1,
            parts: vec![p_bad]
        })
        .unwrap_err()
        .contains("[PERIKSA]"));

        // 5. Absolute path in decal
        let mut p_abs = valid_box("p", "Pelvis");
        p_abs.decal = Some(PartDecalRef {
            target_face: Some("+z".into()),
            paint: "C:/Windows/win.ini".into(),
        });
        assert!(validate_part_set(&PartSetSpec {
            version: 1,
            parts: vec![p_abs]
        })
        .unwrap_err()
        .contains("[PERIKSA]"));

        // 6. Rel depth > 4
        let mut chain = Vec::new();
        for i in 0..6 {
            let mut item = valid_box(&format!("p{}", i), "Pelvis");
            if i > 0 {
                item.rel = Some(PartRelSpec {
                    place_on: Some(format!("p{}", i - 1)),
                    face: Some("+y".into()),
                    gap: 0.0,
                    align_axis: None,
                    align_to: None,
                });
            }
            chain.push(item);
        }
        assert!(validate_part_set(&PartSetSpec {
            version: 1,
            parts: chain
        })
        .unwrap_err()
        .contains("[PERIKSA]"));

        // 7. Size <= 0 / > 2.0
        let mut p_zero = valid_box("z", "Pelvis");
        p_zero.size = Some([0.0, 0.1, 0.1]);
        assert!(validate_part_set(&PartSetSpec {
            version: 1,
            parts: vec![p_zero]
        })
        .unwrap_err()
        .contains("[PERIKSA]"));
        let mut p_huge = valid_box("h", "Pelvis");
        p_huge.size = Some([3.0, 0.1, 0.1]);
        assert!(validate_part_set(&PartSetSpec {
            version: 1,
            parts: vec![p_huge]
        })
        .unwrap_err()
        .contains("[PERIKSA]"));
    }
}
