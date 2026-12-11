//! Procedural bone widget shapes (kernel parity K-RIG20): unit-space
//! widget meshes in bone space (origin at the bone head, +Y along the
//! bone, spanning y∈[0,1] unless noted), transformed into place by the
//! bone's rest frame + per-bone widget scale/offset. Assigned through
//! `RigBone::custom_shape` canonical names (`WGT-oct`, `WGT-box`, …).

use crate::core::graph::skeleton::RigSkeleton;
use crate::core::generate::rigify::WidgetKind as RigifyWidgetKind;
use geometry::core::PolyMesh;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Bone widget shape kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BoneWidgetKind {
    Octahedron,
    Box,
    Sphere,
    Cone,
    Cylinder,
    Diamond,
    Arrow,
}

impl BoneWidgetKind {
    /// Canonical widget object name (Rigify `WGT-*` convention).
    pub fn canonical_name(self) -> &'static str {
        match self {
            BoneWidgetKind::Octahedron => "WGT-oct",
            BoneWidgetKind::Box => "WGT-box",
            BoneWidgetKind::Sphere => "WGT-sphere",
            BoneWidgetKind::Cone => "WGT-cone",
            BoneWidgetKind::Cylinder => "WGT-cylinder",
            BoneWidgetKind::Diamond => "WGT-diamond",
            BoneWidgetKind::Arrow => "WGT-arrow",
        }
    }

    pub fn from_canonical_name(name: &str) -> Option<Self> {
        match name {
            "WGT-oct" => Some(BoneWidgetKind::Octahedron),
            "WGT-box" => Some(BoneWidgetKind::Box),
            "WGT-sphere" => Some(BoneWidgetKind::Sphere),
            "WGT-cone" => Some(BoneWidgetKind::Cone),
            "WGT-cylinder" => Some(BoneWidgetKind::Cylinder),
            "WGT-diamond" => Some(BoneWidgetKind::Diamond),
            "WGT-arrow" => Some(BoneWidgetKind::Arrow),
            _ => None,
        }
    }

    pub fn from_rigify_kind(kind: RigifyWidgetKind) -> Self {
        match kind {
            RigifyWidgetKind::Box => BoneWidgetKind::Box,
            RigifyWidgetKind::Sphere => BoneWidgetKind::Sphere,
            RigifyWidgetKind::Octahedron => BoneWidgetKind::Octahedron,
        }
    }
}

fn add_vert(mesh: &mut PolyMesh, p: Vec3) -> usize {
    mesh.add_vert(geometry::core::math::Vec3::new(p.x as f64, p.y as f64, p.z as f64))
}

fn tri(mesh: &mut PolyMesh, a: usize, b: usize, c: usize) {
    mesh.add_face(&[a, b, c][..], 1, None);
}

fn ring_verts(mesh: &mut PolyMesh, y: f32, radius: f32, segs: usize) -> Vec<usize> {
    (0..segs)
        .map(|i| {
            let t = i as f32 / segs as f32 * std::f32::consts::TAU;
            add_vert(mesh, Vec3::new(t.cos() * radius, y, t.sin() * radius))
        })
        .collect()
}

fn octahedron_mesh(mid_radius: f32, top_y: f32, bot_y: f32) -> PolyMesh {
    let mut m = PolyMesh::new();
    let top = add_vert(&mut m, Vec3::new(0.0, top_y, 0.0));
    let bot = add_vert(&mut m, Vec3::new(0.0, bot_y, 0.0));
    let mid_y = (top_y + bot_y) * 0.5;
    let ring = [
        add_vert(&mut m, Vec3::new(mid_radius, mid_y, 0.0)),
        add_vert(&mut m, Vec3::new(0.0, mid_y, mid_radius)),
        add_vert(&mut m, Vec3::new(-mid_radius, mid_y, 0.0)),
        add_vert(&mut m, Vec3::new(0.0, mid_y, -mid_radius)),
    ];
    for i in 0..4 {
        let (a, b) = (ring[i], ring[(i + 1) % 4]);
        tri(&mut m, top, b, a);
        tri(&mut m, bot, a, b);
    }
    m
}

fn box_mesh() -> PolyMesh {
    let mut m = PolyMesh::new();
    let mut idx = [0usize; 8];
    for (i, &(x, y, z)) in [
        (-0.5, 0.0, -0.5),
        (0.5, 0.0, -0.5),
        (0.5, 0.0, 0.5),
        (-0.5, 0.0, 0.5),
        (-0.5, 1.0, -0.5),
        (0.5, 1.0, -0.5),
        (0.5, 1.0, 0.5),
        (-0.5, 1.0, 0.5),
    ]
    .iter()
    .enumerate()
    {
        idx[i] = add_vert(&mut m, Vec3::new(x, y, z));
    }
    let faces: [[usize; 3]; 12] = [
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
    for f in faces {
        tri(&mut m, idx[f[0]], idx[f[1]], idx[f[2]]);
    }
    m
}

fn sphere_mesh() -> PolyMesh {
    let mut m = PolyMesh::new();
    let segs = 8usize;
    let rings_y = [-0.35f32, -0.12, 0.12, 0.35];
    let top = add_vert(&mut m, Vec3::new(0.0, 1.0, 0.0));
    let bottom = add_vert(&mut m, Vec3::new(0.0, 0.0, 0.0));
    let mut rings: Vec<Vec<usize>> = Vec::new();
    for &ly in &rings_y {
        let y = 0.5 + ly;
        let r = (0.25 - ly * ly).max(0.0).sqrt();
        rings.push(ring_verts(&mut m, y, r, segs));
    }
    for i in 0..segs {
        let j = (i + 1) % segs;
        tri(&mut m, top, rings[3][j], rings[3][i]);
        tri(&mut m, bottom, rings[0][i], rings[0][j]);
    }
    for r in 0..rings.len() - 1 {
        for i in 0..segs {
            let j = (i + 1) % segs;
            tri(&mut m, rings[r][i], rings[r][j], rings[r + 1][j]);
            tri(&mut m, rings[r][i], rings[r + 1][j], rings[r + 1][i]);
        }
    }
    m
}

fn cone_mesh() -> PolyMesh {
    let mut m = PolyMesh::new();
    let apex = add_vert(&mut m, Vec3::new(0.0, 1.0, 0.0));
    let center = add_vert(&mut m, Vec3::new(0.0, 0.0, 0.0));
    let ring = ring_verts(&mut m, 0.0, 0.5, 8);
    for i in 0..8 {
        let j = (i + 1) % 8;
        tri(&mut m, apex, ring[j], ring[i]);
        tri(&mut m, center, ring[i], ring[j]);
    }
    m
}

fn cylinder_mesh(segs: usize) -> PolyMesh {
    let mut m = PolyMesh::new();
    let bot_c = add_vert(&mut m, Vec3::new(0.0, 0.0, 0.0));
    let top_c = add_vert(&mut m, Vec3::new(0.0, 1.0, 0.0));
    let bot = ring_verts(&mut m, 0.0, 0.5, segs);
    let top = ring_verts(&mut m, 1.0, 0.5, segs);
    for i in 0..segs {
        let j = (i + 1) % segs;
        tri(&mut m, bot[i], bot[j], top[j]);
        tri(&mut m, bot[i], top[j], top[i]);
        tri(&mut m, bot_c, bot[j], bot[i]);
        tri(&mut m, top_c, top[i], top[j]);
    }
    m
}

fn arrow_mesh() -> PolyMesh {
    // Shaft cylinder y 0..0.6 r=0.15 + cone head y 0.6..1 r=0.4.
    let mut m = PolyMesh::new();
    let segs = 8usize;
    let bot_c = add_vert(&mut m, Vec3::new(0.0, 0.0, 0.0));
    let bot = ring_verts(&mut m, 0.0, 0.15, segs);
    let mid_a = ring_verts(&mut m, 0.6, 0.15, segs);
    let mid_b = ring_verts(&mut m, 0.6, 0.4, segs);
    let apex = add_vert(&mut m, Vec3::new(0.0, 1.0, 0.0));
    for i in 0..segs {
        let j = (i + 1) % segs;
        tri(&mut m, bot[i], bot[j], mid_a[j]);
        tri(&mut m, bot[i], mid_a[j], mid_a[i]);
        tri(&mut m, bot_c, bot[j], bot[i]);
        tri(&mut m, mid_a[i], mid_a[j], mid_b[j]);
        tri(&mut m, mid_a[i], mid_b[j], mid_b[i]);
        tri(&mut m, apex, mid_b[j], mid_b[i]);
    }
    m
}

/// Generates a unit bone-widget mesh in bone space (origin at bone head,
/// +Y along the bone; authored extents documented per kind).
pub fn generate_widget_mesh(kind: BoneWidgetKind) -> PolyMesh {
    match kind {
        BoneWidgetKind::Octahedron => octahedron_mesh(0.5, 1.0, 0.0),
        BoneWidgetKind::Box => box_mesh(),
        BoneWidgetKind::Sphere => sphere_mesh(),
        BoneWidgetKind::Cone => cone_mesh(),
        BoneWidgetKind::Cylinder => cylinder_mesh(8),
        // Elongated octahedron extending past both bone ends.
        BoneWidgetKind::Diamond => octahedron_mesh(0.35, 1.25, -0.25),
        BoneWidgetKind::Arrow => arrow_mesh(),
    }
}

/// Builds the widget mesh for one bone in world rest space:
/// `head + R_rest * (widget_scale * p * scale + widget_offset)`.
pub fn widget_mesh_for_bone(
    skel: &RigSkeleton,
    bone_id: &str,
    kind: BoneWidgetKind,
    scale: f32,
) -> Result<PolyMesh, String> {
    let bone = skel
        .bones
        .get(bone_id)
        .ok_or_else(|| format!("[CHECK] widget_mesh_for_bone: bone '{bone_id}' not found"))?;
    let rest_rot = glam::Mat3::from_quat(bone.rest_orientation());
    let mut mesh = generate_widget_mesh(kind);
    for v in &mut mesh.verts {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let scaled = Vec3::new(
            p.x * bone.widget_scale.x,
            p.y * bone.widget_scale.y,
            p.z * bone.widget_scale.z,
        ) * scale
            + bone.widget_offset;
        let w = bone.head + rest_rot * scaled;
        v.x = w.x as f64;
        v.y = w.y as f64;
        v.z = w.z as f64;
    }
    Ok(mesh)
}

/// Assigns canonical widget names from Rigify widget specs onto bones
/// (`custom_shape = "WGT-…"`). Returns the number of bones assigned.
pub fn assign_widget_shapes(
    skel: &mut RigSkeleton,
    specs: &[crate::core::generate::rigify::RigifyWidgetSpec],
) -> usize {
    let mut assigned = 0usize;
    for spec in specs {
        if let Some(b) = skel.bones.get_mut(&spec.bone) {
            b.custom_shape = Some(BoneWidgetKind::from_rigify_kind(spec.kind).canonical_name().to_string());
            assigned += 1;
        }
    }
    assigned
}

/// Collects placed widget meshes for every bone with a canonical
/// `custom_shape` name (unknown names are skipped).
pub fn collect_widget_meshes(
    skel: &RigSkeleton,
    scale: f32,
) -> BTreeMap<String, PolyMesh> {
    let mut out = BTreeMap::new();
    for (id, bone) in &skel.bones {
        let Some(name) = &bone.custom_shape else {
            continue;
        };
        let Some(kind) = BoneWidgetKind::from_canonical_name(name) else {
            continue;
        };
        if let Ok(mesh) = widget_mesh_for_bone(skel, id, kind, scale) {
            out.insert(id.clone(), mesh);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::RigBone;

    fn verts_of(m: &PolyMesh) -> Vec<Vec3> {
        m.verts
            .iter()
            .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
            .collect()
    }

    #[test]
    fn widget_generators_shapes() {
        for kind in [
            BoneWidgetKind::Octahedron,
            BoneWidgetKind::Box,
            BoneWidgetKind::Sphere,
            BoneWidgetKind::Cone,
            BoneWidgetKind::Cylinder,
            BoneWidgetKind::Diamond,
            BoneWidgetKind::Arrow,
        ] {
            let m = generate_widget_mesh(kind);
            assert!(!m.verts.is_empty() && !m.faces.is_empty(), "{kind:?} non-empty");
        }
        let oct = generate_widget_mesh(BoneWidgetKind::Octahedron);
        assert_eq!(oct.verts.len(), 6);
        assert_eq!(oct.faces.len(), 8);
        let octa = verts_of(&oct);
        let ys: Vec<f32> = octa.iter().map(|v| v.y).collect();
        assert!((ys.iter().copied().fold(f32::INFINITY, f32::min) - 0.0).abs() < 1e-6);
        assert!((ys.iter().copied().fold(f32::NEG_INFINITY, f32::max) - 1.0).abs() < 1e-6);
        let dia = generate_widget_mesh(BoneWidgetKind::Diamond);
        let dv = verts_of(&dia);
        let dmax = dv.iter().map(|v| v.y).fold(f32::NEG_INFINITY, f32::max);
        let dmin = dv.iter().map(|v| v.y).fold(f32::INFINITY, f32::min);
        assert!(dmax > 1.0 && dmin < 0.0, "diamond overshoots bone ends: {dmin}..{dmax}");
        let cone = generate_widget_mesh(BoneWidgetKind::Cone);
        assert!(verts_of(&cone).iter().any(|v| (v - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6), "cone apex");
        let bx = generate_widget_mesh(BoneWidgetKind::Box);
        assert_eq!(bx.verts.len(), 8);
        assert_eq!(bx.faces.len(), 12);
    }

    #[test]
    fn widget_placement_and_assignment() {
        let mut skel = RigSkeleton::new();
        // Bone along +X: rest frame maps widget +Y to world +X.
        let mut b = RigBone::new("spine", None, Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0));
        b.custom_shape = Some("WGT-oct".into());
        skel.add_bone(b).unwrap();
        let mesh = widget_mesh_for_bone(&skel, "spine", BoneWidgetKind::Octahedron, 1.0).unwrap();
        let vs = verts_of(&mesh);
        let xmax = vs.iter().map(|v| v.x).fold(f32::NEG_INFINITY, f32::max);
        assert!((xmax - 1.0).abs() < 1e-5, "widget top reaches bone mid/end: xmax={xmax}");
        assert!(vs.iter().all(|v| v.x.abs() <= 1.0 + 1e-6));

        // Per-bone widget scale applies in bone space (x2 along bone Y).
        skel.bones.get_mut("spine").unwrap().widget_scale = Vec3::new(1.0, 2.0, 1.0);
        let mesh2 = widget_mesh_for_bone(&skel, "spine", BoneWidgetKind::Octahedron, 1.0).unwrap();
        let xmax2 = verts_of(&mesh2).iter().map(|v| v.x).fold(f32::NEG_INFINITY, f32::max);
        assert!((xmax2 - 2.0).abs() < 1e-5, "widget_scale doubles reach: {xmax2}");

        // Assignment from Rigify specs + collection.
        let mut skel2 = RigSkeleton::new();
        skel2
            .add_bone(RigBone::new("ctrl", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
            .unwrap();
        let specs = vec![crate::core::generate::rigify::RigifyWidgetSpec {
            bone: "ctrl".into(),
            kind: crate::core::generate::rigify::WidgetKind::Sphere,
        }];
        assert_eq!(assign_widget_shapes(&mut skel2, &specs), 1);
        assert_eq!(skel2.bones["ctrl"].custom_shape.as_deref(), Some("WGT-sphere"));
        let collected = collect_widget_meshes(&skel2, 1.0);
        assert!(collected.contains_key("ctrl"));
        assert!(collected["ctrl"].faces.len() > 8, "sphere has more than octa faces");
        // Canonical name roundtrip.
        for kind in [
            BoneWidgetKind::Octahedron,
            BoneWidgetKind::Box,
            BoneWidgetKind::Sphere,
            BoneWidgetKind::Cone,
            BoneWidgetKind::Cylinder,
            BoneWidgetKind::Diamond,
            BoneWidgetKind::Arrow,
        ] {
            assert_eq!(BoneWidgetKind::from_canonical_name(kind.canonical_name()), Some(kind));
        }
        assert!(widget_mesh_for_bone(&skel2, "nope", BoneWidgetKind::Box, 1.0).is_err());
    }
}
