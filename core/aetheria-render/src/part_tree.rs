//! Hierarchical `PartTree`, multi-skin overlays (`SkinPreset`), and single-pass
//! perceptual OKLab `PaletteSwap` with `preserve_luma` and chroma-bisection gamut clamping (Pilar 4).

use crate::oklab::{oklab_dist_sq, oklab_to_gamut_srgb_u8, srgb_u8_to_oklab, Oklab};
use crate::part_attach::fnv1a_64;
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

pub const MAX_PART_TREE_DEPTH: usize = 8;

fn default_one_vec3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
fn default_true() -> bool {
    true
}
fn default_tolerance() -> f32 {
    0.04
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartTreeNodeSpec {
    pub id: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub slot: Option<String>,
    #[serde(default)]
    pub bone: Option<String>,
    #[serde(default, alias = "local_offset")]
    pub local_offset: [f32; 3],
    #[serde(default, alias = "local_rot_deg")]
    pub local_rot_deg: [f32; 3],
    #[serde(default = "default_one_vec3", alias = "local_scale")]
    pub local_scale: [f32; 3],
    #[serde(default, alias = "z_order")]
    pub z_order: i32,
    #[serde(default = "default_true")]
    pub visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinSlotOverrideSpec {
    pub slot: String,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub visible: Option<bool>,
    #[serde(default, alias = "z_order")]
    pub z_order: Option<i32>,
    #[serde(default)]
    pub offset: Option<[f32; 3]>,
    #[serde(default, alias = "rotation_deg")]
    pub rotation_deg: Option<f32>,
    #[serde(default)]
    pub tint: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutSkinSpec {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub overrides: Vec<SkinSlotOverrideSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteSwapEntry {
    pub from: String,
    pub to: String,
    #[serde(default = "default_tolerance")]
    pub tolerance: f32,
    #[serde(default = "default_true", alias = "preserve_luma")]
    pub preserve_luma: bool,
}

/// Accepts either `{ "entries": [...] }` or `[...]` seamlessly when deserializing JSON.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteSwapSpec {
    #[serde(default)]
    pub entries: Vec<PaletteSwapEntry>,
}

impl<'de> Deserialize<'de> for PaletteSwapSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Obj {
                #[serde(default)]
                entries: Vec<PaletteSwapEntry>,
            },
            Arr(Vec<PaletteSwapEntry>),
        }
        match Helper::deserialize(deserializer)? {
            Helper::Obj { entries } => Ok(Self { entries }),
            Helper::Arr(entries) => Ok(Self { entries }),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinPresetSpec {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub skins: Vec<String>,
    #[serde(default, alias = "palette_swap")]
    pub palette_swap: Option<PaletteSwapSpec>,
}

/// Parses `#RRGGBB` or `#RRGGBBAA` into `([r, g, b], alpha_u8)`.
pub fn parse_hex_rgba_u8(raw: &str) -> Result<([u8; 3], u8), String> {
    let s = raw.trim().trim_start_matches('#');
    let byte = |range: std::ops::Range<usize>| -> Result<u8, String> {
        let sub = s
            .get(range)
            .ok_or_else(|| format!("[PERIKSA] warna hex tidak valid '{}'", raw))?;
        u8::from_str_radix(sub, 16)
            .map_err(|_| format!("[PERIKSA] warna hex tidak valid '{}'", raw))
    };
    match s.len() {
        6 => Ok(([byte(0..2)?, byte(2..4)?, byte(4..6)?], 255)),
        8 => Ok(([byte(0..2)?, byte(2..4)?, byte(4..6)?], byte(6..8)?)),
        _ => Err(format!(
            "[PERIKSA] panjang warna hex tidak valid '{}' (gunakan #RRGGBB atau #RRGGBBAA)",
            raw
        )),
    }
}

pub fn validate_palette_swap(swap: &PaletteSwapSpec, owner: &str) -> Result<(), String> {
    for (idx, e) in swap.entries.iter().enumerate() {
        let _ = parse_hex_rgba_u8(&e.from)
            .map_err(|err| format!("{} entry[{}].from: {}", owner, idx, err))?;
        let _ = parse_hex_rgba_u8(&e.to)
            .map_err(|err| format!("{} entry[{}].to: {}", owner, idx, err))?;
        if !e.tolerance.is_finite() || !(0.0..=0.5).contains(&e.tolerance) {
            return Err(format!(
                "[PERIKSA] {} entry[{}].tolerance {} harus dalam 0.0..=0.5",
                owner, idx, e.tolerance
            ));
        }
    }
    Ok(())
}

/// Validates `PartTree`, `CutoutSkinSpec`, and `SkinPresetSpec`:
/// unique IDs, topological cycle check, max depth <= 8, known slots & referenced skins.
pub fn validate_part_tree_and_skins(
    nodes: &[PartTreeNodeSpec],
    extra_declared_slots: &[&str],
    skins: &[CutoutSkinSpec],
    presets: &[SkinPresetSpec],
) -> Result<(), String> {
    let mut node_map: HashMap<&str, &PartTreeNodeSpec> = HashMap::new();
    let mut declared_slots: HashSet<&str> = extra_declared_slots.iter().copied().collect();

    for n in nodes {
        let id = n.id.trim();
        if id.is_empty() {
            return Err("[PERIKSA] PartTreeNode id tidak boleh kosong".to_string());
        }
        if !node_map.contains_key(id) {
            node_map.insert(id, n);
        } else {
            return Err(format!("[PERIKSA] PartTree duplikat id '{}'", id));
        }
        if let Some(ref s) = n.slot {
            let st = s.trim();
            if !st.is_empty() {
                declared_slots.insert(st);
            }
        }
    }

    // Topological sort (Kahn) for cycle detection & depth verification <= MAX_PART_TREE_DEPTH
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut indegree: HashMap<&str, usize> = HashMap::new();
    for n in nodes {
        indegree.insert(n.id.trim(), 0);
    }
    for n in nodes {
        let id = n.id.trim();
        if let Some(ref p_raw) = n.parent {
            let pid = p_raw.trim();
            if !pid.is_empty() {
                if !node_map.contains_key(pid) {
                    return Err(format!(
                        "[PERIKSA] PartTree node '{}' merujuk parent '{}' yang tidak ada",
                        id, pid
                    ));
                }
                if pid == id {
                    return Err(format!(
                        "[PERIKSA] PartTree node '{}' siklus ke diri sendiri",
                        id
                    ));
                }
                children.entry(pid).or_default().push(id);
                *indegree.entry(id).or_insert(0) += 1;
            }
        }
    }

    let mut q: VecDeque<(&str, usize)> = VecDeque::new();
    for (&id, &deg) in &indegree {
        if deg == 0 {
            q.push_back((id, 1));
        }
    }
    let mut visited = 0usize;
    while let Some((id, depth)) = q.pop_front() {
        visited += 1;
        if depth > MAX_PART_TREE_DEPTH {
            return Err(format!(
                "[PERIKSA] PartTree node '{}' melebihi kedalaman maksimum {} ({})",
                id, MAX_PART_TREE_DEPTH, depth
            ));
        }
        if let Some(chs) = children.get(id) {
            for &ch in chs {
                if let Some(d) = indegree.get_mut(ch) {
                    *d = d.saturating_sub(1);
                    if *d == 0 {
                        q.push_back((ch, depth + 1));
                    }
                }
            }
        }
    }
    if visited != nodes.len() {
        return Err("[PERIKSA] PartTree mengandung siklus (cycle) parent-child".to_string());
    }

    let mut skin_ids: HashSet<&str> = HashSet::new();
    for sk in skins {
        let sid = sk.id.trim();
        if sid.is_empty() || !skin_ids.insert(sid) {
            return Err(format!(
                "[PERIKSA] CutoutSkin id kosong atau duplikat '{}'",
                sk.id
            ));
        }
        for ov in &sk.overrides {
            let slot = ov.slot.trim();
            if slot.is_empty() {
                return Err(format!("[PERIKSA] Skin '{}' memiliki slot kosong", sid));
            }
            if !declared_slots.is_empty() && !declared_slots.contains(slot) {
                return Err(format!(
                    "[PERIKSA] Skin '{}' merujuk slot '{}' yang tidak terdaftar",
                    sid, slot
                ));
            }
        }
    }

    let mut preset_ids: HashSet<&str> = HashSet::new();
    for pr in presets {
        let pid = pr.id.trim();
        if pid.is_empty() || !preset_ids.insert(pid) {
            return Err(format!(
                "[PERIKSA] SkinPreset id kosong atau duplikat '{}'",
                pr.id
            ));
        }
        for sk_ref in &pr.skins {
            let trimmed = sk_ref.trim();
            if !skin_ids.contains(trimmed) {
                return Err(format!(
                    "[PERIKSA] SkinPreset '{}' merujuk skin '{}' yang tidak dikenal",
                    pid, trimmed
                ));
            }
        }
        if let Some(ref sw) = pr.palette_swap {
            validate_palette_swap(sw, &format!("SkinPreset '{}'.palette_swap", pid))?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ResolvedPartNode {
    pub id: String,
    pub slot: Option<String>,
    pub bone: Option<String>,
    pub world_matrix: Mat4,
    pub total_offset: Vec3,
    pub total_z_order: i32,
    pub visible: bool,
}

/// Evaluates topological local-to-world matrices, z-order accumulation, and visibility inheritance
/// for every node in `part_tree`.
pub fn eval_part_tree_world(nodes: &[PartTreeNodeSpec]) -> HashMap<String, ResolvedPartNode> {
    let mut idx_by_id: HashMap<&str, usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        idx_by_id.insert(n.id.trim(), i);
    }
    let mut cache: HashMap<usize, ResolvedPartNode> = HashMap::new();

    fn resolve(
        idx: usize,
        nodes: &[PartTreeNodeSpec],
        idx_by_id: &HashMap<&str, usize>,
        visiting: &mut HashSet<usize>,
        cache: &mut HashMap<usize, ResolvedPartNode>,
    ) -> ResolvedPartNode {
        if let Some(existing) = cache.get(&idx) {
            return existing.clone();
        }
        let n = &nodes[idx];
        let local_rot = Quat::from_euler(
            EulerRot::XYZ,
            n.local_rot_deg[0].to_radians(),
            n.local_rot_deg[1].to_radians(),
            n.local_rot_deg[2].to_radians(),
        );
        let local_scale = Vec3::from_array(n.local_scale);
        let local_off = Vec3::from_array(n.local_offset);
        let local_m = Mat4::from_scale_rotation_translation(local_scale, local_rot, local_off);

        let resolved = if !visiting.contains(&idx) {
            visiting.insert(idx);
            let res = if let Some(ref p_raw) = n.parent {
                if let Some(&pi) = idx_by_id.get(p_raw.trim()) {
                    let parent = resolve(pi, nodes, idx_by_id, visiting, cache);
                    let wm = parent.world_matrix * local_m;
                    ResolvedPartNode {
                        id: n.id.clone(),
                        slot: n.slot.clone(),
                        bone: n.bone.clone().or(parent.bone),
                        world_matrix: wm,
                        total_offset: wm.w_axis.truncate(),
                        total_z_order: parent.total_z_order + n.z_order,
                        visible: parent.visible && n.visible,
                    }
                } else {
                    ResolvedPartNode {
                        id: n.id.clone(),
                        slot: n.slot.clone(),
                        bone: n.bone.clone(),
                        world_matrix: local_m,
                        total_offset: local_off,
                        total_z_order: n.z_order,
                        visible: n.visible,
                    }
                }
            } else {
                ResolvedPartNode {
                    id: n.id.clone(),
                    slot: n.slot.clone(),
                    bone: n.bone.clone(),
                    world_matrix: local_m,
                    total_offset: local_off,
                    total_z_order: n.z_order,
                    visible: n.visible,
                }
            };
            visiting.remove(&idx);
            res
        } else {
            ResolvedPartNode {
                id: n.id.clone(),
                slot: n.slot.clone(),
                bone: n.bone.clone(),
                world_matrix: local_m,
                total_offset: local_off,
                total_z_order: n.z_order,
                visible: n.visible,
            }
        };
        cache.insert(idx, resolved.clone());
        resolved
    }

    let mut visiting = HashSet::new();
    let mut out = HashMap::new();
    for i in 0..nodes.len() {
        let r = resolve(i, nodes, &idx_by_id, &mut visiting, &mut cache);
        out.insert(r.id.clone(), r);
    }
    out
}

#[derive(Debug, Clone)]
struct CompiledSwapRule {
    from_lab: Oklab,
    to_lab: Oklab,
    to_alpha: u8,
    tol_sq: f32,
    preserve_luma: bool,
}

fn compile_swap_rules(swap: &PaletteSwapSpec) -> Vec<CompiledSwapRule> {
    swap.entries
        .iter()
        .filter_map(|e| {
            let (frgb, _) = parse_hex_rgba_u8(&e.from).ok()?;
            let (trgb, ta) = parse_hex_rgba_u8(&e.to).ok()?;
            let tol = e.tolerance.clamp(0.0, 0.5);
            Some(CompiledSwapRule {
                from_lab: srgb_u8_to_oklab(frgb),
                to_lab: srgb_u8_to_oklab(trgb),
                to_alpha: ta,
                tol_sq: tol * tol + 1e-9,
                preserve_luma: e.preserve_luma,
            })
        })
        .collect()
}

/// Deterministic single-pass perceptual OKLab `PaletteSwap` on an RGBA8 image buffer.
/// All source pixels are matched strictly against the original pixel colors in a single pass
/// so swapped pairs `A <-> B` never chain or overwrite each other.
pub fn apply_palette_swap_rgba(rgba: &mut [u8], swap: &PaletteSwapSpec) -> usize {
    let rules = compile_swap_rules(swap);
    if rules.is_empty() {
        return 0;
    }
    let mut swapped_count = 0usize;
    for px in rgba.chunks_exact_mut(4) {
        if px[3] == 0 {
            continue;
        }
        let px_lab = srgb_u8_to_oklab([px[0], px[1], px[2]]);
        let mut best: Option<(usize, f32)> = None;
        for (ri, r) in rules.iter().enumerate() {
            let d2 = oklab_dist_sq(px_lab, r.from_lab);
            if d2 <= r.tol_sq && best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((ri, d2));
            }
        }
        if let Some((ri, _)) = best {
            let r = &rules[ri];
            if r.to_alpha == 0 {
                px[0] = 0;
                px[1] = 0;
                px[2] = 0;
                px[3] = 0;
            } else {
                let out_lab = if r.preserve_luma {
                    let dl = px_lab.l - r.from_lab.l;
                    Oklab::new((r.to_lab.l + dl).clamp(0.0, 1.0), r.to_lab.a, r.to_lab.b)
                } else {
                    r.to_lab
                };
                let [nr, ng, nb] = oklab_to_gamut_srgb_u8(out_lab);
                px[0] = nr;
                px[1] = ng;
                px[2] = nb;
                if r.to_alpha < 255 {
                    px[3] = ((px[3] as u16 * r.to_alpha as u16) / 255) as u8;
                }
            }
            swapped_count += 1;
        }
    }
    swapped_count
}

/// Applies `PaletteSwapSpec` in single pass to a normalized linear-sRGB `[r, g, b, a]` color
/// (used for procedural parts, 3D materials, and Blueprint shapes).
pub fn apply_palette_swap_rgba_f32(color: [f32; 4], swap: &PaletteSwapSpec) -> [f32; 4] {
    let mut px = [
        (color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ];
    if apply_palette_swap_rgba(&mut px, swap) == 0 {
        return color;
    }
    [
        px[0] as f32 / 255.0,
        px[1] as f32 / 255.0,
        px[2] as f32 / 255.0,
        px[3] as f32 / 255.0,
    ]
}

/// Deterministic 64-bit cache key for a merged `PaletteSwapSpec` (`0` when empty).
pub fn palette_swap_cache_hash(swap: Option<&PaletteSwapSpec>) -> u64 {
    let Some(sw) = swap else { return 0 };
    if sw.entries.is_empty() {
        return 0;
    }
    let mut buf = String::with_capacity(sw.entries.len() * 32);
    for e in &sw.entries {
        buf.push_str(&format!(
            "{}->{}:{:.4}:{};",
            e.from.trim().to_ascii_lowercase(),
            e.to.trim().to_ascii_lowercase(),
            e.tolerance,
            e.preserve_luma as u8
        ));
    }
    fnv1a_64(buf.as_bytes())
}

/// Combines preset overlays + optional override `PaletteSwapSpec` into per-slot overrides + merged swap.
pub fn resolve_skin_preset_and_swap<'a>(
    skins: &'a [CutoutSkinSpec],
    presets: &'a [SkinPresetSpec],
    preset_id: Option<&str>,
    override_swap: Option<&PaletteSwapSpec>,
) -> (HashMap<String, &'a SkinSlotOverrideSpec>, PaletteSwapSpec) {
    let mut slot_overrides: HashMap<String, &'a SkinSlotOverrideSpec> = HashMap::new();
    let mut merged_entries: Vec<PaletteSwapEntry> = Vec::new();

    if let Some(pid) = preset_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(pr) = presets.iter().find(|p| p.id == pid) {
            for sk_id in &pr.skins {
                if let Some(sk) = skins.iter().find(|s| s.id == sk_id.trim()) {
                    for ov in &sk.overrides {
                        slot_overrides.insert(ov.slot.clone(), ov);
                    }
                }
            }
            if let Some(ref sw) = pr.palette_swap {
                merged_entries.extend(sw.entries.clone());
            }
        }
    }
    if let Some(sw) = override_swap {
        merged_entries.extend(sw.entries.clone());
    }
    (
        slot_overrides,
        PaletteSwapSpec {
            entries: merged_entries,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_tree_rejects_cycles_and_excess_depth_with_periksa() {
        let cyclic = vec![
            PartTreeNodeSpec {
                id: "a".into(),
                parent: Some("b".into()),
                slot: None,
                bone: None,
                local_offset: [0.0; 3],
                local_rot_deg: [0.0; 3],
                local_scale: [1.0; 3],
                z_order: 0,
                visible: true,
            },
            PartTreeNodeSpec {
                id: "b".into(),
                parent: Some("a".into()),
                slot: None,
                bone: None,
                local_offset: [0.0; 3],
                local_rot_deg: [0.0; 3],
                local_scale: [1.0; 3],
                z_order: 0,
                visible: true,
            },
        ];
        let err = validate_part_tree_and_skins(&cyclic, &[], &[], &[]).unwrap_err();
        assert!(err.contains("[PERIKSA]"), "expected [PERIKSA], got {err}");

        // Chain of depth 9 (> MAX_PART_TREE_DEPTH = 8)
        let deep: Vec<PartTreeNodeSpec> = (0..9)
            .map(|i| PartTreeNodeSpec {
                id: format!("n{i}"),
                parent: (i > 0).then(|| format!("n{}", i - 1)),
                slot: None,
                bone: None,
                local_offset: [0.0; 3],
                local_rot_deg: [0.0; 3],
                local_scale: [1.0; 3],
                z_order: 1,
                visible: true,
            })
            .collect();
        let err_deep = validate_part_tree_and_skins(&deep, &[], &[], &[]).unwrap_err();
        assert!(
            err_deep.contains("[PERIKSA]"),
            "expected depth [PERIKSA], got {err_deep}"
        );
    }

    #[test]
    fn single_pass_palette_swap_avoids_chaining_preserves_luma_and_erases_alpha_zero() {
        // Pixel 0: #ff0000 (red)
        // Pixel 1: #0000ff (blue)
        // Pixel 2: slightly darker shaded red #cc0000 (within tolerance 0.14, tests preserve_luma)
        // Pixel 3: #00ff00 (green -> erased with #00000000)
        let mut rgba = vec![
            0xff, 0x00, 0x00, 255, 0x00, 0x00, 0xff, 255, 0xcc, 0x00, 0x00, 255, 0x00, 0xff, 0x00,
            255,
        ];
        let swap = PaletteSwapSpec {
            entries: vec![
                // Cross-swap red <-> blue simultaneously (must NOT chain into all-red or all-blue!)
                PaletteSwapEntry {
                    from: "#ff0000".into(),
                    to: "#0000ff".into(),
                    tolerance: 0.14,
                    preserve_luma: true,
                },
                PaletteSwapEntry {
                    from: "#0000ff".into(),
                    to: "#ff0000".into(),
                    tolerance: 0.05,
                    preserve_luma: false,
                },
                PaletteSwapEntry {
                    from: "#00ff00".into(),
                    to: "#00000000".into(),
                    tolerance: 0.04,
                    preserve_luma: false,
                },
            ],
        };
        let changed = apply_palette_swap_rgba(&mut rgba, &swap);
        assert_eq!(changed, 4);

        // Pixel 0 (was pure red) -> became blue-dominant (NOT chained back to red!)
        assert!(
            rgba[2] > 200 && rgba[0] < 40,
            "expected blue at px0, got {:?}",
            &rgba[0..4]
        );
        // Pixel 1 (was pure blue) -> became red-dominant
        assert!(
            rgba[4] > 200 && rgba[6] < 40,
            "expected red at px1, got {:?}",
            &rgba[4..8]
        );
        // Pixel 2 (darker red shadow) -> blue shadow darker than Pixel 0 blue thanks to preserve_luma!
        let l0 = srgb_u8_to_oklab([rgba[0], rgba[1], rgba[2]]).l;
        let l2 = srgb_u8_to_oklab([rgba[8], rgba[9], rgba[10]]).l;
        assert!(
            l2 < l0 - 0.03,
            "preserve_luma should keep shaded pixel darker: l2={l2:.3} l0={l0:.3}"
        );
        assert!(rgba[10] > rgba[8] + 60, "px2 should stay in blue hue");
        // Pixel 3 (green) -> erased alpha = 0
        assert_eq!(&rgba[12..16], &[0, 0, 0, 0]);
    }
}
