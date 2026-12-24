use super::*;

pub fn cage_mean_value_weights(
    p: Vec3,
    cage_verts: &[Vec3],
    cage_faces: &[[usize; 3]],
) -> Vec<f32> {
    let n = cage_verts.len();
    let mut neighbors: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); n];
    for f in cage_faces {
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            if a < n && b < n && a != b {
                neighbors[a].insert(b);
                neighbors[b].insert(a);
            }
        }
    }
    let mut w = vec![0.0f64; n];
    for j in 0..n {
        let cj = cage_verts[j];
        let r = (p - cj).length() as f64;
        if r < 1e-12 {
            let mut unit = vec![0.0f32; n];
            unit[j] = 1.0;
            return unit;
        }
        let mut sum = 0.0f64;
        for &k in &neighbors[j] {
            let v1 = cj - p;
            let v2 = cage_verts[k] - p;
            let l1 = v1.length() as f64;
            let l2 = v2.length() as f64;
            if l1 < 1e-12 || l2 < 1e-12 {
                continue;
            }
            let cos_t = ((v1.dot(v2) as f64) / (l1 * l2)).clamp(-1.0, 1.0);
            let theta = cos_t.acos();
            sum += 2.0 * (theta * 0.5).tan();
        }
        w[j] = sum / r;
    }
    let total: f64 = w.iter().sum();
    if total.abs() > 1e-18 {
        for wi in &mut w {
            *wi /= total;
        }
    }
    w.into_iter().map(|v| v as f32).collect()
}

pub fn bounding_box_cage(mesh: &PolyMesh, margin: f32) -> (Vec<Vec3>, Vec<[usize; 3]>) {
    let mut mn = Vec3::splat(f32::INFINITY);
    let mut mx = Vec3::splat(f32::NEG_INFINITY);
    for v in &mesh.verts {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        mn = mn.min(p);
        mx = mx.max(p);
    }
    if !mn.is_finite() {
        mn = Vec3::ZERO;
        mx = Vec3::ONE;
    }
    let m = Vec3::splat(margin.max(0.0));
    let (mn, mx) = (mn - m, mx + m);
    let verts = vec![
        Vec3::new(mn.x, mn.y, mn.z),
        Vec3::new(mx.x, mn.y, mn.z),
        Vec3::new(mx.x, mx.y, mn.z),
        Vec3::new(mn.x, mx.y, mn.z),
        Vec3::new(mn.x, mn.y, mx.z),
        Vec3::new(mx.x, mn.y, mx.z),
        Vec3::new(mx.x, mx.y, mx.z),
        Vec3::new(mn.x, mx.y, mx.z),
    ];
    let faces = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [1, 2, 6],
        [1, 6, 5],
        [0, 4, 7],
        [0, 7, 3],
    ];
    (verts, faces)
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeshDeformBinding {
    pub cage_verts: Vec<Vec3>,
    pub cage_faces: Vec<[usize; 3]>,
    pub weights: Vec<Vec<f32>>,
}

pub fn bind_mesh_deform(
    mesh: &PolyMesh,
    cage_verts: &[Vec3],
    cage_faces: &[[usize; 3]],
) -> Result<MeshDeformBinding, String> {
    if cage_verts.len() < 4 || cage_faces.is_empty() {
        return Err("[CHECK] mesh deform: cage needs verts and faces".into());
    }
    let weights = mesh
        .verts
        .iter()
        .map(|v| {
            cage_mean_value_weights(
                Vec3::new(v.x as f32, v.y as f32, v.z as f32),
                cage_verts,
                cage_faces,
            )
        })
        .collect();
    Ok(MeshDeformBinding {
        cage_verts: cage_verts.to_vec(),
        cage_faces: cage_faces.to_vec(),
        weights,
    })
}

pub fn evaluate_mesh_deform(
    mesh: &PolyMesh,
    binding: &MeshDeformBinding,
    cage_posed: &[Vec3],
) -> Result<Vec<Vec3>, String> {
    if cage_posed.len() != binding.cage_verts.len() {
        return Err("[CHECK] mesh deform: posed cage size mismatch".into());
    }
    if binding.weights.len() != mesh.verts.len() {
        return Err("[CHECK] mesh deform: binding vertex count mismatch".into());
    }
    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let mut posed = Vec3::ZERO;
        let mut rest_blend = Vec3::ZERO;
        for (j, &w) in binding.weights[vi].iter().enumerate() {
            posed += cage_posed[j] * w;
            rest_blend += binding.cage_verts[j] * w;
        }
        out.push(posed + (p - rest_blend));
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceDeformPin {
    pub tri: [usize; 3],
    pub bary: [f32; 3],
}

fn closest_point_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f32; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = if d1 - d3 != 0.0 { d1 / (d1 - d3) } else { 0.0 };
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = if d2 - d6 != 0.0 { d2 / (d2 - d6) } else { 0.0 };
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = if (d4 - d3) - (d5 - d6) != 0.0 {
            (d4 - d3) / ((d4 - d3) - (d5 - d6))
        } else {
            0.0
        };
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

pub fn bind_surface_deform(
    mesh: &PolyMesh,
    target_verts: &[Vec3],
    target_faces: &[[usize; 3]],
) -> Result<Vec<SurfaceDeformPin>, String> {
    if target_faces.is_empty() {
        return Err("[CHECK] surface deform: target has no faces".into());
    }
    let mut out = Vec::with_capacity(mesh.verts.len());
    for v in &mesh.verts {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let mut best: Option<(f32, [usize; 3], [f32; 3])> = None;
        for tri in target_faces {
            let (a, b, c) = (
                target_verts[tri[0]],
                target_verts[tri[1]],
                target_verts[tri[2]],
            );
            let (closest, bary) = closest_point_triangle(p, a, b, c);
            let d = (p - closest).length_squared();
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, *tri, bary));
            }
        }
        if let Some((_, tri, bary)) = best {
            out.push(SurfaceDeformPin { tri, bary });
        }
    }
    Ok(out)
}

pub fn evaluate_surface_deform(
    mesh: &PolyMesh,
    pins: &[SurfaceDeformPin],
    target_rest: &[Vec3],
    target_posed: &[Vec3],
) -> Result<Vec<Vec3>, String> {
    if pins.len() != mesh.verts.len() || target_rest.len() != target_posed.len() {
        return Err("[CHECK] surface deform: pin/rest/posed size mismatch".into());
    }
    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, pin) in pins.iter().enumerate() {
        let p = Vec3::new(
            mesh.verts[vi].x as f32,
            mesh.verts[vi].y as f32,
            mesh.verts[vi].z as f32,
        );
        let mut posed = Vec3::ZERO;
        let mut rest = Vec3::ZERO;
        for k in 0..3 {
            posed += target_posed[pin.tri[k]] * pin.bary[k];
            rest += target_rest[pin.tri[k]] * pin.bary[k];
        }
        out.push(posed + (p - rest));
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightEditFalloff {
    Linear,
    Smooth,
}

pub fn weight_vg_edit(
    binding: &mut SkinBinding,
    min_w: f32,
    max_w: f32,
    falloff: WeightEditFalloff,
) {
    let span = (max_w - min_w).max(1e-9);
    for vw in &mut binding.vertex_weights {
        for w in &mut vw.weights {
            let t = ((*w - min_w) / span).clamp(0.0, 1.0);
            *w = match falloff {
                WeightEditFalloff::Linear => t,
                WeightEditFalloff::Smooth => t * t * (3.0 - 2.0 * t),
            };
        }
        let sum: f32 = vw.weights.iter().sum();
        if sum > 1e-9 {
            for w in &mut vw.weights {
                *w /= sum;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightMixMode {
    Add,
    Subtract,
    Multiply,
    Average,
}

pub fn weight_vg_mix(
    binding: &mut SkinBinding,
    other: &SkinBinding,
    factor: f32,
    mode: WeightMixMode,
) -> Result<(), String> {
    if binding.bone_names != other.bone_names
        || binding.vertex_weights.len() != other.vertex_weights.len()
    {
        return Err("[CHECK] weight_vg_mix: bone lists or vertex counts differ".into());
    }
    let f = factor.clamp(0.0, 1.0);
    for (a, b) in binding
        .vertex_weights
        .iter_mut()
        .zip(&other.vertex_weights)
    {
        let mut dense = vec![0.0f32; binding.bone_names.len()];
        for slot in 0..4 {
            if a.weights[slot] > 1e-9 {
                dense[a.bones[slot] as usize] = a.weights[slot];
            }
        }
        for slot in 0..4 {
            let ob_w = b.weights[slot];
            if ob_w <= 1e-9 && mode != WeightMixMode::Multiply {
                continue;
            }
            let ob = b.bones[slot] as usize;
            let cur = dense[ob];
            dense[ob] = match mode {
                WeightMixMode::Add => cur + ob_w * f,
                WeightMixMode::Subtract => cur - ob_w * f,
                WeightMixMode::Multiply => cur * (1.0 + (ob_w - 1.0) * f),
                WeightMixMode::Average => cur + (ob_w - cur) * f,
            };
        }
        *a = factors_to_vertex_weights(&dense);
    }
    Ok(())
}

pub fn weight_vg_proximity(
    binding: &mut SkinBinding,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    range: f32,
) -> Result<(), String> {
    let bones: Vec<&crate::core::skeleton::RigBone> = binding
        .bone_names
        .iter()
        .map(|id| {
            skel.bones
                .get(id)
                .ok_or_else(|| format!("[CHECK] weight_vg_proximity: missing bone '{id}'"))
        })
        .collect::<Result<_, _>>()?;
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let factors: Vec<f32> = bones
            .iter()
            .map(|b| bone_envelope_weight(p, b.head, b.tail, 0.0, 0.0, range))
            .collect();
        if let Some(vw) = binding.vertex_weights.get_mut(vi) {
            *vw = factors_to_vertex_weights(&factors);
        }
    }
    Ok(())
}

pub fn bone_weight_mask(binding: &SkinBinding, bone_name: &str) -> Result<Vec<f32>, String> {
    let Some(slot) = binding.bone_names.iter().position(|n| n == bone_name) else {
        return Err(format!("[CHECK] bone_weight_mask: bone '{bone_name}' not in binding"));
    };
    Ok(binding
        .vertex_weights
        .iter()
        .map(|vw| {
            let mut s = 0.0f32;
            for k in 0..4 {
                if vw.bones[k] == slot {
                    s += vw.weights[k];
                }
            }
            s
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightFalloff {
    Sphere,
    Linear,
    Smooth,
    Constant,
}

impl WeightFalloff {
    pub fn evaluate(self, u: f32) -> f32 {
        let u = u.clamp(0.0, 1.0);
        match self {
            WeightFalloff::Sphere => (1.0 - u * u).max(0.0).sqrt(),
            WeightFalloff::Linear => 1.0 - u,
            WeightFalloff::Smooth => {
                let t = 1.0 - u;
                t * t * (3.0 - 2.0 * t)
            }
            WeightFalloff::Constant => 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightBrushMode {
    Mix,
    Add,
    Subtract,
    Blur,
    Average,
    Smear,
    GradientLinear,
}

fn vertex_normals_of(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; mesh.verts.len()];
    let pos: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    for fi in 0..mesh.faces.len() {
        for tri in mesh.triangulate_face_corners(fi) {
            let f = &mesh.faces[fi].verts;
            let (a, b, c) = (pos[f[tri[0]]], pos[f[tri[1]]], pos[f[tri[2]]]);
            let n = (b - a).cross(c - a);
            normals[f[tri[0]]] += n;
            normals[f[tri[1]]] += n;
            normals[f[tri[2]]] += n;
        }
    }
    normals.iter().map(|n| n.normalize_or_zero()).collect()
}

fn mesh_adjacency(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let (a, b) = (face.verts[i], face.verts[(i + 1) % m]);
            if a < adj.len() && b < adj.len() && a != b {
                if !adj[a].contains(&b) {
                    adj[a].push(b);
                }
                if !adj[b].contains(&a) {
                    adj[b].push(a);
                }
            }
        }
    }
    adj
}

fn dense_weights_of(vw: &VertexWeights, bone_slot: usize) -> f32 {
    let mut s = 0.0f32;
    for k in 0..4 {
        if vw.bones[k] == bone_slot {
            s += vw.weights[k];
        }
    }
    s
}

fn set_dense_weight(vw: &mut VertexWeights, bone_slot: usize, value: f32, bone_count: usize) {
    let mut dense = vec![0.0f32; bone_count];
    for k in 0..4 {
        if vw.weights[k] > 0.0 {
            dense[vw.bones[k] as usize] += vw.weights[k];
        }
    }
    dense[bone_slot] = value.clamp(0.0, 1.0);
    *vw = factors_to_vertex_weights(&dense);
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub fn weight_paint_stroke(
    binding: &mut SkinBinding,
    mesh: &PolyMesh,
    stroke: &[Vec3],
    radius: f32,
    falloff: WeightFalloff,
    mode: WeightBrushMode,
    bone_slot: usize,
    strength: f32,
    view_dir: Option<Vec3>,
    vertex_mask: Option<&[bool]>,
) -> Result<(), String> {
    if stroke.is_empty() {
        return Err("[CHECK] weight_paint_stroke: stroke path is empty".into());
    }
    if !(radius > 0.0) || !radius.is_finite() {
        return Err(format!("[CHECK] weight_paint_stroke: radius must be > 0 (got {radius})"));
    }
    if bone_slot >= binding.bone_names.len() {
        return Err("[CHECK] weight_paint_stroke: bone slot out of range".into());
    }
    if let Some(mask) = vertex_mask {
        if mask.len() != mesh.verts.len() {
            return Err("[CHECK] weight_paint_stroke: vertex mask length mismatch".into());
        }
    }
    let normals = if view_dir.is_some() {
        vertex_normals_of(mesh)
    } else {
        Vec::new()
    };
    let adjacency = if matches!(mode, WeightBrushMode::Blur | WeightBrushMode::Average | WeightBrushMode::Smear) {
        mesh_adjacency(mesh)
    } else {
        Vec::new()
    };
    let stroke_dir = if stroke.len() >= 2 {
        (stroke[stroke.len() - 1] - stroke[0]).normalize_or_zero()
    } else {
        Vec3::X
    };
    let origin = stroke[0];
    let grad_axis = if stroke_dir.length_squared() > 1e-12 {
        stroke_dir
    } else {
        Vec3::X
    };
    let bone_count = binding.bone_names.len();
    let old_weights: Vec<f32> = binding
        .vertex_weights
        .iter()
        .map(|vw| dense_weights_of(vw, bone_slot))
        .collect();
    for vi in 0..mesh.verts.len() {
        if vertex_mask.is_some_and(|m| !m[vi]) {
            continue;
        }
        if let Some(vd) = view_dir {
            if normals[vi].dot(vd.normalize_or_zero()) < 0.0 {
                continue;
            }
        }
        let p = Vec3::new(
            mesh.verts[vi].x as f32,
            mesh.verts[vi].y as f32,
            mesh.verts[vi].z as f32,
        );
        let dist = if stroke.len() == 1 {
            (p - stroke[0]).length()
        } else {
            stroke
                .windows(2)
                .map(|w| point_segment_distance(p, w[0], w[1]))
                .fold(f32::INFINITY, f32::min)
        };
        if dist >= radius {
            continue;
        }
        let f = falloff.evaluate(dist / radius);
        let cur = old_weights[vi];
        let new_w = match mode {
            WeightBrushMode::Mix => cur + (strength - cur) * f,
            WeightBrushMode::Add => (cur + strength * f).clamp(0.0, 1.0),
            WeightBrushMode::Subtract => (cur - strength * f).clamp(0.0, 1.0),
            WeightBrushMode::Blur | WeightBrushMode::Average => {
                let neigh = &adjacency[vi];
                if neigh.is_empty() {
                    cur
                } else {
                    let avg: f32 =
                        neigh.iter().map(|&ni| old_weights[ni]).sum::<f32>() / neigh.len() as f32;
                    cur + (avg - cur) * (f * strength.clamp(0.0, 1.0))
                }
            }
            WeightBrushMode::Smear => {
                let neigh = &adjacency[vi];
                if neigh.is_empty() {
                    cur
                } else {
                    let src_point = p - grad_axis * radius * 0.5;
                    let best = neigh
                        .iter()
                        .min_by_key(|&&ni| {
                            let q = Vec3::new(
                                mesh.verts[ni].x as f32,
                                mesh.verts[ni].y as f32,
                                mesh.verts[ni].z as f32,
                            );
                            ((q - src_point).length_squared() * 1e6) as i64
                        })
                        .copied();
                    match best {
                        Some(ni) => cur + (old_weights[ni] - cur) * (f * strength.clamp(0.0, 1.0)),
                        None => cur,
                    }
                }
            }
            WeightBrushMode::GradientLinear => {
                let t = ((p - origin).dot(grad_axis) / radius).clamp(0.0, 1.0);
                cur + (strength * t - cur) * f
            }
        };
        set_dense_weight(&mut binding.vertex_weights[vi], bone_slot, new_w, bone_count);
    }
    Ok(())
}

pub fn selection_mask_from_faces(mesh: &PolyMesh, face_ids: &[usize]) -> Vec<bool> {
    let mut mask = vec![false; mesh.verts.len()];
    for &fi in face_ids {
        if let Some(face) = mesh.faces.get(fi) {
            for &v in &face.verts {
                if v < mask.len() {
                    mask[v] = true;
                }
            }
        }
    }
    mask
}

pub fn normalize_all_weights(binding: &mut SkinBinding) {
    for vw in &mut binding.vertex_weights {
        let sum: f32 = vw.weights.iter().sum();
        if sum > 1e-9 {
            for w in &mut vw.weights {
                *w /= sum;
            }
        } else {
            vw.bones = [0; 4];
            vw.weights = [1.0, 0.0, 0.0, 0.0];
        }
    }
}

pub fn clean_weights(binding: &mut SkinBinding, threshold: f32) {
    for vw in &mut binding.vertex_weights {
        for w in &mut vw.weights {
            if *w < threshold {
                *w = 0.0;
            }
        }
    }
    normalize_all_weights(binding);
}

pub fn limit_total_weights(binding: &mut SkinBinding, max_influences: usize) {
    let keep = max_influences.clamp(1, 4);
    let nb = binding.bone_names.len();
    for vw in &mut binding.vertex_weights {
        let mut dense = vec![0.0f32; nb];
        for k in 0..4 {
            if vw.weights[k] > 0.0 {
                dense[vw.bones[k] as usize] += vw.weights[k];
            }
        }
        let mut idx: Vec<usize> = (0..nb).filter(|&i| dense[i] > 0.0).collect();
        idx.sort_by(|&a, &b| dense[b].total_cmp(&dense[a]));
        idx.truncate(keep);
        let sum: f32 = idx.iter().map(|&i| dense[i]).sum();
        let mut out = VertexWeights {
            bones: [0; 4],
            weights: [0.0; 4],
        };
        if sum > 1e-9 {
            for (slot, &bi) in idx.iter().enumerate() {
                out.bones[slot] = bi;
                out.weights[slot] = dense[bi] / sum;
            }
        } else {
            out.weights[0] = 1.0;
        }
        *vw = out;
    }
}

pub fn quantize_weights(binding: &mut SkinBinding, steps: u32) {
    let steps = steps.max(1) as f32;
    for vw in &mut binding.vertex_weights {
        for w in &mut vw.weights {
            *w = (*w * steps).round() / steps;
        }
    }
    normalize_all_weights(binding);
}

pub fn levels_weights(
    binding: &mut SkinBinding,
    min_in: f32,
    max_in: f32,
    gamma: f32,
    min_out: f32,
    max_out: f32,
) {
    let span = (max_in - min_in).max(1e-9);
    let g = gamma.clamp(0.01, 10.0);
    for vw in &mut binding.vertex_weights {
        for w in &mut vw.weights {
            let t = ((*w - min_in) / span).clamp(0.0, 1.0);
            *w = min_out + (max_out - min_out) * t.powf(1.0 / g);
        }
    }
    normalize_all_weights(binding);
}

pub fn prune_bone_weights(binding: &mut SkinBinding, bone_name: &str, threshold: f32) {
    let Some(slot) = binding.bone_names.iter().position(|n| n == bone_name) else {
        return;
    };
    for vw in &mut binding.vertex_weights {
        for k in 0..4 {
            if vw.bones[k] == slot && vw.weights[k] < threshold {
                vw.weights[k] = 0.0;
            }
        }
    }
    normalize_all_weights(binding);
}

pub fn compute_mirror_pairs(mesh: &PolyMesh, axis: char, tolerance: f32) -> std::collections::BTreeMap<usize, usize> {
    let axis = axis.to_ascii_lowercase();
    let mirror = |p: Vec3| -> Vec3 {
        match axis {
            'x' => Vec3::new(-p.x, p.y, p.z),
            'y' => Vec3::new(p.x, -p.y, p.z),
            _ => Vec3::new(p.x, p.y, -p.z),
        }
    };
    let positions: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let mut pairs = std::collections::BTreeMap::new();
    for (i, &p) in positions.iter().enumerate() {
        let target = mirror(p);
        let mut best: Option<(usize, f32)> = None;
        for (j, &q) in positions.iter().enumerate() {
            let d = (q - target).length();
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((j, d));
            }
        }
        if let Some((j, d)) = best {
            if d <= tolerance && j != i {
                pairs.insert(i, j);
            }
        }
    }
    pairs
}

pub fn mirror_weights(
    binding: &mut SkinBinding,
    pairs: &std::collections::BTreeMap<usize, usize>,
    src_bone: &str,
    dst_bone: &str,
) -> Result<(), String> {
    let src_slot = binding
        .bone_names
        .iter()
        .position(|n| n == src_bone)
        .ok_or_else(|| format!("[CHECK] mirror_weights: bone '{src_bone}' not in binding"))?;
    let dst_slot = binding
        .bone_names
        .iter()
        .position(|n| n == dst_bone)
        .ok_or_else(|| format!("[CHECK] mirror_weights: bone '{dst_bone}' not in binding"))?;
    let nb = binding.bone_names.len();
    let snapshot: Vec<f32> = binding
        .vertex_weights
        .iter()
        .map(|vw| dense_weights_of(vw, src_slot))
        .collect();
    for (&src_vi, &dst_vi) in pairs {
        if src_vi >= snapshot.len() || dst_vi >= binding.vertex_weights.len() {
            continue;
        }
        let value = snapshot[src_vi];
        set_dense_weight(&mut binding.vertex_weights[dst_vi], dst_slot, value, nb);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightTransferMode {
    NearestVertex,
    NearestFaceInterpolated,
    Projected,
    Topology,
}

pub fn transfer_weights(
    src_mesh: &PolyMesh,
    src_binding: &SkinBinding,
    dst_mesh: &PolyMesh,
    dst_bone_names: &[String],
    mode: WeightTransferMode,
) -> Result<SkinBinding, String> {
    if src_binding.vertex_weights.len() != src_mesh.verts.len() {
        return Err("[CHECK] transfer_weights: source binding/mesh size mismatch".into());
    }
    if dst_bone_names.is_empty() {
        return Err("[CHECK] transfer_weights: destination bone list is empty".into());
    }
    let src_slot_of: Vec<Option<usize>> = dst_bone_names
        .iter()
        .map(|name| src_binding.bone_names.iter().position(|n| n == name))
        .collect();
    let src_dense = |vi: usize| -> Vec<f32> {
        src_slot_of
            .iter()
            .map(|slot| match slot {
                Some(si) => dense_weights_of(&src_binding.vertex_weights[vi], *si),
                None => 0.0,
            })
            .collect()
    };
    let src_pos: Vec<Vec3> = src_mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let dst_pos: Vec<Vec3> = dst_mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let mut src_tris: Vec<[usize; 3]> = Vec::new();
    for fi in 0..src_mesh.faces.len() {
        for tri in src_mesh.triangulate_face_corners(fi) {
            let f = &src_mesh.faces[fi].verts;
            src_tris.push([f[tri[0]], f[tri[1]], f[tri[2]]]);
        }
    }
    let dst_normals = vertex_normals_of(dst_mesh);

    let mut dense_out: Vec<Vec<f32>> = Vec::with_capacity(dst_pos.len());
    match mode {
        WeightTransferMode::Topology => {
            if src_pos.len() != dst_pos.len() {
                return Err(format!(
                    "[CHECK] transfer_weights: topology mode needs equal vertex counts ({} vs {})",
                    src_pos.len(),
                    dst_pos.len()
                ));
            }
            for vi in 0..dst_pos.len() {
                dense_out.push(src_dense(vi));
            }
        }
        WeightTransferMode::NearestVertex => {
            for &p in &dst_pos {
                let mut best = (usize::MAX, f32::INFINITY);
                for (si, &q) in src_pos.iter().enumerate() {
                    let d = (p - q).length_squared();
                    if d < best.1 {
                        best = (si, d);
                    }
                }
                dense_out.push(if best.0 == usize::MAX {
                    src_dense(0)
                } else {
                    src_dense(best.0)
                });
            }
        }
        WeightTransferMode::NearestFaceInterpolated | WeightTransferMode::Projected => {
            for (vi, &p) in dst_pos.iter().enumerate() {
                let mut best: Option<(f32, [f32; 3], [usize; 3])> = None;
                for tri in &src_tris {
                    let (a, b, c) = (src_pos[tri[0]], src_pos[tri[1]], src_pos[tri[2]]);
                    let (closest, bary) = closest_point_triangle(p, a, b, c);
                    let d = (p - closest).length_squared();
                    if best.is_none_or(|(bd, _, _)| d < bd) {
                        best = Some((d, bary, *tri));
                    }
                }
                let mut chosen = best;
                if mode == WeightTransferMode::Projected {
                    let n = dst_normals[vi];
                    if n.length_squared() > 1e-9 {
                        let mut ray_best: Option<(f32, [f32; 3], [usize; 3])> = None;
                        for tri in &src_tris {
                            for sgn in [1.0f32, -1.0f32] {
                                let dir = n * sgn;
                                let (a, b, c) =
                                    (src_pos[tri[0]], src_pos[tri[1]], src_pos[tri[2]]);
                                let denom = dir.dot((b - a).cross(c - a));
                                if denom.abs() < 1e-12 {
                                    continue;
                                }
                                let t = (a - p).dot((b - a).cross(c - a)) / denom;
                                if t < 0.0 {
                                    continue;
                                }
                                let hit = p + dir * t;
                                let (_, bary) = closest_point_triangle(hit, a, b, c);
                                let rec = a * bary[0] + b * bary[1] + c * bary[2];
                                if (hit - rec).length_squared() > 1e-6 {
                                    continue;
                                }
                                if ray_best.is_none_or(|(bd, _, _)| t < bd) {
                                    ray_best = Some((t, bary, *tri));
                                }
                            }
                        }
                        if ray_best.is_some() {
                            chosen = ray_best;
                        }
                    }
                }
                match chosen {
                    Some((_, bary, tri)) => {
                        let mut dense = vec![0.0f32; dst_bone_names.len()];
                        for k in 0..3 {
                            let sd = src_dense(tri[k]);
                            for (di, &slot) in src_slot_of.iter().enumerate() {
                                if slot.is_some() {
                                    dense[di] += sd[di] * bary[k];
                                }
                            }
                        }
                        dense_out.push(dense);
                    }
                    None => dense_out.push(vec![0.0; dst_bone_names.len()]),
                }
            }
        }
    }
    Ok(SkinBinding {
        part_name: src_binding.part_name.clone(),
        bone_names: dst_bone_names.to_vec(),
        vertex_weights: dense_out.iter().map(|f| factors_to_vertex_weights(f)).collect(),
    })
}

pub fn bake_twist_bones_for_mesh(
    skel: &mut RigSkeleton,
    bindings: &mut [SkinBinding],
    mesh: &PolyMesh,
    bone: &str,
    count: usize,
) -> Result<Vec<String>, String> {
    let k = count.clamp(1, 6);
    let twist_ids = bake_twist_bones_insert_only(skel, bone, k)?;
    let (head, tail) = {
        let b = &skel.bones[bone];
        (b.head, b.tail)
    };
    let axis = tail - head;
    let len = axis.length().max(1e-9);
    let dir = axis / len;
    for binding in bindings.iter_mut() {
        let Some(limb_slot) = binding.bone_names.iter().position(|n| n == bone) else {
            continue;
        };
        for tid in &twist_ids {
            if !binding.bone_names.contains(tid) {
                binding.bone_names.push(tid.clone());
            }
        }
        let twist_slots: Vec<usize> = twist_ids
            .iter()
            .filter_map(|tid| binding.bone_names.iter().position(|n| n == tid))
            .collect();
        for (vi, vw) in binding.vertex_weights.iter_mut().enumerate() {
            let Some(slot) = (0..4).find(|&s| vw.bones[s] == limb_slot && vw.weights[s] > 1e-9) else {
                continue;
            };
            let w = vw.weights[slot];
            let p = Vec3::new(
                mesh.verts[vi].x as f32,
                mesh.verts[vi].y as f32,
                mesh.verts[vi].z as f32,
            );
            let u = ((p - head).dot(dir) / len).clamp(0.0, 0.9999);
            let bin = ((u * k as f32).floor() as usize).min(k - 1);
            vw.bones[slot] = twist_slots[bin];
            let _ = w;
        }
    }
    Ok(twist_ids)
}

fn bake_twist_bones_insert_only(
    skel: &mut RigSkeleton,
    bone: &str,
    k: usize,
) -> Result<Vec<String>, String> {
    let limb = skel
        .bones
        .get(bone)
        .ok_or_else(|| format!("[CHECK] bake_twist_bones: bone '{bone}' does not exist"))?
        .clone();
    let (head, tail) = (limb.head, limb.tail);
    let children: Vec<String> = skel
        .bones
        .values()
        .filter(|b| b.parent.as_deref() == Some(bone))
        .map(|b| b.id.clone())
        .collect();
    let mut twist_ids: Vec<String> = Vec::with_capacity(k);
    let mut parent = bone.to_string();
    for i in 0..k {
        let id = format!("{bone}_twist_{}", i + 1);
        if skel.bones.contains_key(&id) {
            return Err(format!("[CHECK] bake_twist_bones: twist bone '{id}' already exists"));
        }
        let h = head.lerp(tail, i as f32 / k as f32);
        let t = head.lerp(tail, (i + 1) as f32 / k as f32);
        let mut nb = RigBone::new(id.clone(), Some(parent.clone()), h, t);
        nb.connected = true;
        skel.add_bone(nb)?;
        twist_ids.push(id.clone());
        parent = id;
    }
    if let Some(last) = twist_ids.last() {
        for child_id in &children {
            if let Some(cb) = skel.bones.get_mut(child_id) {
                cb.parent = Some(last.clone());
            }
        }
    }
    Ok(twist_ids)
}

fn swing_twist(q: Quat, axis: Vec3) -> (Quat, Quat) {
    let a = axis.normalize_or_zero();
    if a.length_squared() <= 1e-12 {
        return (q, Quat::IDENTITY);
    }
    let swing = Quat::from_rotation_arc(a, (q * a).normalize_or_zero());
    let twist = swing.inverse() * q;
    (swing, twist)
}

pub fn distribute_twist_pose(
    skel: &mut RigSkeleton,
    bone: &str,
    twist_ids: &[String],
) -> Result<usize, String> {
    if twist_ids.is_empty() {
        return Ok(0);
    }
    let poses = skel.evaluate_world_poses()?;
    let bone_ref = skel
        .bones
        .get(bone)
        .ok_or_else(|| format!("[CHECK] distribute_twist: bone '{bone}' does not exist"))?
        .clone();
    let bone_pose = poses
        .get(bone)
        .ok_or_else(|| format!("[CHECK] distribute_twist: bone '{bone}' has no pose"))?;
    let parent_wr = bone_ref
        .parent
        .as_ref()
        .and_then(|p| poses.get(p))
        .map(|pw| pw.world_rot)
        .unwrap_or(Quat::IDENTITY);
    let delta_local = (parent_wr.inverse() * bone_pose.world_rot).normalize();
    let axis_local = bone_ref.rest_dir();
    let (swing, twist) = swing_twist(delta_local, axis_local);
    if let Some(b) = skel.bones.get_mut(bone) {
        b.set_local_rotation(swing);
    }
    let (twist_axis, twist_angle) = twist.to_axis_angle();
    let share = twist_angle / twist_ids.len() as f32;
    let step_q = Quat::from_axis_angle(twist_axis, share);
    for tid in twist_ids {
        if let Some(b) = skel.bones.get_mut(tid) {
            b.set_local_rotation(step_q);
        }
    }
    Ok(twist_ids.len())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinAutoTuneReport {
    pub initial_edge_strain_p95: f64,
    pub final_edge_strain_p95: f64,
    pub initial_log_area_change: f64,
    pub final_log_area_change: f64,
    pub smoothing_passes_applied: usize,
    pub passed_gate: bool,
}

impl SkinBinding {
    pub fn smooth_weights(&mut self, mesh: &PolyMesh, iterations: usize, blend_alpha: f32) {
        let nv = self.vertex_weights.len().min(mesh.verts.len());
        let nb = self.bone_names.len();
        if nv == 0 || nb == 0 || iterations == 0 {
            return;
        }
        let alpha = blend_alpha.clamp(0.05, 0.75);
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for f in &mesh.faces {
            let m = f.verts.len();
            for i in 0..m {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % m];
                if a < nv && b < nv && a != b {
                    if !adj[a].contains(&b) {
                        adj[a].push(b);
                    }
                    if !adj[b].contains(&a) {
                        adj[b].push(a);
                    }
                }
            }
        }

        let mut dense = vec![0.0f32; nv * nb];
        let mut next = vec![0.0f32; nv * nb];
        for (vi, vw) in self.vertex_weights.iter().take(nv).enumerate() {
            for slot in 0..4 {
                if vw.weights[slot] > 0.0 && vw.bones[slot] < nb {
                    dense[vi * nb + vw.bones[slot]] += vw.weights[slot];
                }
            }
        }

        for _ in 0..iterations {
            for vi in 0..nv {
                let nbrs = &adj[vi];
                if nbrs.is_empty() {
                    next[vi * nb..(vi + 1) * nb].copy_from_slice(&dense[vi * nb..(vi + 1) * nb]);
                    continue;
                }
                let inv_k = 1.0 / nbrs.len() as f32;
                for bi in 0..nb {
                    let mut avg = 0.0f32;
                    for &nj in nbrs {
                        avg += dense[nj * nb + bi];
                    }
                    avg *= inv_k;
                    let cur = dense[vi * nb + bi];
                    next[vi * nb + bi] = (cur * (1.0 - alpha) + avg * alpha).max(0.0);
                }
            }
            core::mem::swap(&mut dense, &mut next);
        }

        let mut scratch: Vec<(usize, f32)> = Vec::with_capacity(nb);
        for vi in 0..nv {
            scratch.clear();
            for bi in 0..nb {
                let w = dense[vi * nb + bi];
                if w > 1e-4 {
                    scratch.push((bi, w));
                }
            }
            scratch.sort_by(|a, b| b.1.total_cmp(&a.1));
            scratch.truncate(4);
            let sum: f32 = scratch.iter().map(|p| p.1).sum();
            let mut vw = VertexWeights {
                bones: [0; 4],
                weights: [0.0; 4],
            };
            if sum > 1e-6 {
                for (slot, &(bi, w)) in scratch.iter().enumerate() {
                    vw.bones[slot] = bi;
                    vw.weights[slot] = w / sum;
                }
            } else {
                vw.weights[0] = 1.0;
            }
            self.vertex_weights[vi] = vw;
        }
    }
}

pub fn auto_tune_skin_gate(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    binding: &mut SkinBinding,
    strain_threshold: f64,
    max_passes: usize,
) -> Result<SkinAutoTuneReport, String> {
    use crate::bind::skin_metrics::surface_metrics;
    use crate::core::Vec3 as BVec3;

    let rest: Vec<BVec3> = mesh.verts.iter().map(|v| BVec3::new(v.x, v.y, v.z)).collect();
    let mut tris = Vec::new();
    for fi in 0..mesh.faces.len() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            tris.push([a as u32, b as u32, c as u32]);
        }
    }

    let eval_extreme_metrics = |b: &SkinBinding| -> Result<crate::bind::skin_metrics::SurfaceMetrics, String> {
        let mut posed = Vec::new();
        let test_axes = [
            Quat::from_rotation_x(45.0_f32.to_radians()),
            Quat::from_rotation_z(-45.0_f32.to_radians()),
        ];
        for q in test_axes {
            let mut sk = skel.clone();
            for bone_id in b.bone_names.iter().skip(1).take(4) {
                if let Some(bone) = sk.bones.get_mut(bone_id) {
                    bone.local_rot = q;
                }
            }
            let poses = sk.evaluate_world_poses()?;
            let def = evaluate_dqs_skinning(mesh, &sk, &poses, b)?;
            posed.push(
                def.into_iter()
                    .map(|p| BVec3::new(p.x as f64, p.y as f64, p.z as f64))
                    .collect(),
            );
        }
        Ok(surface_metrics(&rest, &tris, &posed))
    };

    let init_m = eval_extreme_metrics(binding)?;
    let mut cur_m = init_m;
    let mut applied = 0usize;
    let thresh = strain_threshold.max(0.05);
    while cur_m.edge_strain_p95 > thresh && applied < max_passes {
        let mut candidate = binding.clone();
        candidate.smooth_weights(mesh, 1, 0.35);
        let cand_m = eval_extreme_metrics(&candidate)?;
        if cand_m.edge_strain_p95 <= cur_m.edge_strain_p95 + 1e-4 {
            *binding = candidate;
            cur_m = cand_m;
            applied += 1;
        } else {
            break;
        }
    }

    Ok(SkinAutoTuneReport {
        initial_edge_strain_p95: init_m.edge_strain_p95,
        final_edge_strain_p95: cur_m.edge_strain_p95,
        initial_log_area_change: init_m.log_area_change,
        final_log_area_change: cur_m.log_area_change,
        smoothing_passes_applied: applied,
        passed_gate: cur_m.edge_strain_p95 <= thresh,
    })
}


