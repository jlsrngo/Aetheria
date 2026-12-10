//! Non-Destructive Procedural Modifier Stack (`geometry::modifiers`).
//!
//! Mirrors Blender's modifier stack architecture on top of [`crate::core::PolyMesh`]:
//! - Stores an ordered list of toggleable modifier descriptors (`Mirror`, `Subsurf`, `Bevel`,
//!   `Solidify`, `DeformSimple`, `Repair`).
//! - Evaluates deterministically over a base rest mesh without losing topological lineage
//!   or mutating the original base mesh.

use crate::core::attributes::GeometryAttributes;
use crate::core::boolean::{boolean_op, BoolOp};
use crate::core::deform::{deform_curve, deform_lattice, deform_simple, solidify_mesh, symmetrize_mesh};
use crate::core::math::Vec3;
use crate::core::ops::{array_linear, bevel_edges, mirror_mesh, subsurf_catmull_clark_creased};
use crate::core::repair::repair_topology;
use crate::core::selector::EdgeSelector;
use crate::core::PolyMesh;
use smallvec::smallvec;
use serde::{Deserialize, Serialize};

/// Mirror axis selector matching `geometry::core::ops::mirror_mesh`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorAxis {
    X,
    Y,
    Z,
}

impl MirrorAxis {
    pub fn as_char(self) -> char {
        match self {
            Self::X => 'x',
            Self::Y => 'y',
            Self::Z => 'z',
        }
    }
}

/// Non-linear bend/twist/taper modifier variants delegating to `deform_simple`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimpleDeformKind {
    Bend,
    Twist,
    Taper,
}

/// Single non-destructive modifier descriptor evaluated procedurally against a base [`PolyMesh`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModifierKind {
    Mirror {
        axis: MirrorAxis,
    },
    Subsurf {
        levels: u8,
        #[serde(default)]
        crease_sharp: bool,
    },
    Bevel {
        width: f64,
        #[serde(default = "default_bevel_segs")]
        segments: usize,
        #[serde(default = "default_bevel_selector")]
        selector: String,
    },
    Solidify {
        thickness: f64,
        #[serde(default = "default_solidify_offset")]
        offset: f64,
        #[serde(default)]
        open_top: bool,
    },
    DeformSimple {
        kind: SimpleDeformKind,
        amount: f64,
        #[serde(default = "default_axis_char")]
        axis: char,
    },
    Repair {
        #[serde(default = "default_weld_eps")]
        weld_eps: f64,
    },
    Array {
        count: usize,
        step: [f64; 3],
        #[serde(default)]
        union_all: bool,
    },
    Lattice {
        corners: [[f64; 3]; 8],
    },
    Curve {
        path: Vec<[f64; 3]>,
        #[serde(default = "default_axis_char")]
        axis: char,
    },
    Symmetrize {
        axis: MirrorAxis,
        #[serde(default = "default_enabled")]
        positive_to_negative: bool,
    },
    /// Revolve the mesh around an axis while advancing along it (Blender Screw).
    Screw {
        #[serde(default = "default_axis_char")]
        axis: char,
        #[serde(default = "default_screw_angle")]
        angle_deg: f64,
        #[serde(default = "default_screw_steps")]
        steps: usize,
        #[serde(default)]
        screw_offset: f64,
        #[serde(default)]
        merge_vertices: bool,
    },
    /// Project vertices toward a sphere surface (Blender Cast).
    Cast {
        #[serde(default = "default_one_f64")]
        factor: f64,
        #[serde(default)]
        radius: f64,
        #[serde(default = "default_enabled")]
        use_x: bool,
        #[serde(default = "default_enabled")]
        use_y: bool,
        #[serde(default = "default_enabled")]
        use_z: bool,
    },
    /// Laplacian smoothing (Blender Smooth).
    Smooth {
        #[serde(default = "default_half_f64")]
        factor: f64,
        #[serde(default = "default_smooth_iters")]
        iterations: usize,
    },
    /// Smoothing blended back toward the original shape (Blender CorrectiveSmooth, approximated).
    CorrectiveSmooth {
        #[serde(default = "default_half_f64")]
        factor: f64,
        #[serde(default = "default_smooth_iters")]
        iterations: usize,
    },
    /// Fan-triangulate every polygon face (Blender Triangulate).
    Triangulate,
    /// Traveling sine wave displacement along +Z (Blender Wave).
    Wave {
        #[serde(default = "default_wave_height")]
        height: f64,
        #[serde(default = "default_wave_width")]
        width: f64,
        #[serde(default)]
        speed: f64,
        #[serde(default)]
        time_offset: f64,
        #[serde(default)]
        center: [f64; 2],
    },
    /// Falloff-weighted translation hook (Blender Hook).
    Hook {
        center: [f64; 3],
        falloff_radius: f64,
        translation: [f64; 3],
    },
    /// Procedural texture displacement (Blender Displace, trig texture v1).
    Displace {
        #[serde(default = "default_one_f64")]
        strength: f64,
        #[serde(default = "default_half_f64")]
        mid_level: f64,
        #[serde(default = "default_displace_dir")]
        direction: String,
    },
    /// Splits vertices at sharp edges (Blender EdgeSplit).
    EdgeSplit {
        #[serde(default = "default_split_angle")]
        split_angle_deg: f64,
    },
    /// CSG boolean against an inline operand mesh (Blender Boolean).
    Boolean {
        other: Box<PolyMesh>,
        #[serde(default = "default_bool_op")]
        op: String,
    },
    /// Projects vertices onto a target mesh surface (Blender Shrinkwrap, nearest-point mode).
    Shrinkwrap {
        target: Box<PolyMesh>,
        #[serde(default)]
        offset: f64,
    },
    /// Replaces edges with beams (Blender Wireframe).
    Wireframe {
        #[serde(default = "default_wire_thickness")]
        thickness: f64,
        #[serde(default)]
        offset: f64,
    },
    /// Vertex-clustering decimation (Blender Decimate, collapse ratio kept).
    Decimate {
        #[serde(default = "default_one_f64")]
        ratio: f64,
    },
    /// Voxel remesh (Blender Remesh modifier, voxel mode).
    Remesh {
        voxel_size: f64,
    },
    /// Weighted-normal shading flag (Blender WeightedNormal).
    WeightedNormal {
        #[serde(default = "default_one_f64")]
        weight: f64,
    },
    /// Uniform scale build factor from centroid (Blender Build, static frame).
    Build {
        #[serde(default = "default_one_f64")]
        factor: f64,
    },
    /// Per-face explosion along face normals with deterministic per-face amounts (Blender Explode).
    Explode {
        #[serde(default = "default_one_f64")]
        factor: f64,
    },
    /// Rotates vertices around an arbitrary axis through a center with distance falloff (Blender Warp).
    Warp {
        center: [f64; 3],
        axis: [f64; 3],
        angle_deg: f64,
        falloff_radius: f64,
    },
    /// Planar XY UV projection (Blender UVProject, camera-less top projection).
    UVProject {
        #[serde(default = "default_one_f64")]
        scale: f64,
        #[serde(default)]
        offset: [f64; 2],
    },
    /// Blends toward a stored shape-key target mesh (Blender ShapeKey).
    ShapeKey {
        target: Box<PolyMesh>,
        #[serde(default = "default_one_f64")]
        factor: f64,
    },
    /// Copies nearest-face vertex colors from a source mesh (Blender DataTransfer, color subset).
    DataTransfer {
        source: Box<PolyMesh>,
    },
    /// Skin volume from edges + vertex spheres (Blender Skin, simplified).
    Skin {
        #[serde(default = "default_skin_radius")]
        radius: f64,
    },
    /// Loads vertex positions for `frame` from a JSON mesh-cache file (Blender MeshCache, JSON subset).
    MeshCache { path: String, frame: usize },
    /// Warps UVs by nearest source-mesh vertex UVs (Blender UVWarp, approximated).
    UVWarp { object: Box<PolyMesh> },
    /// Stores proximity weights as grayscale vertex colors (Blender WeightVGProximity, color-encoded).
    WeightVGProximity {
        center: [f64; 3],
        falloff_radius: f64,
    },
    /// Deletes faces whose centroid falls inside the falloff sphere (Blender Mask, inverted by default-off).
    Mask {
        center: [f64; 3],
        falloff_radius: f64,
        #[serde(default)]
        invert: bool,
    },
    /// Catmull-Clark subdivision levels with optional stored displacement
    /// layers from the evaluated container (parity G35). A layer whose
    /// displacement count mismatches the subdivided mesh is a `[CHECK]` error.
    Multires {
        levels: usize,
        #[serde(default = "default_one_f64")]
        strength: f64,
        #[serde(default = "default_enabled")]
        apply_displacements: bool,
    },
    /// Moves vertices toward the closest point on a target surface snapshot
    /// (supplied per evaluation by the caller) plus `offset` along the target
    /// face normal, blended by `factor` (parity G35).
    Surface {
        target: Box<PolyMesh>,
        #[serde(default)]
        offset: f64,
        #[serde(default = "default_one_f64")]
        factor: f64,
    },
    /// Computes per-corner custom normals into the evaluated container
    /// (mode: "radial" from `center`, "flatten" along `axis`, "face" = face
    /// normal); positions unchanged (parity G35).
    NormalEdit {
        #[serde(default = "default_normal_edit_mode")]
        mode: String,
        #[serde(default)]
        center: [f64; 3],
        #[serde(default = "default_z_axis")]
        axis: [f64; 3],
    },
}

fn default_normal_edit_mode() -> String {
    "radial".to_string()
}
fn default_z_axis() -> [f64; 3] {
    [0.0, 0.0, 1.0]
}

fn default_bevel_segs() -> usize {
    1
}
fn default_bevel_selector() -> String {
    "all".to_string()
}
fn default_solidify_offset() -> f64 {
    -1.0
}
fn default_axis_char() -> char {
    'z'
}
fn default_weld_eps() -> f64 {
    1e-4
}
fn default_one_f64() -> f64 {
    1.0
}
fn default_half_f64() -> f64 {
    0.5
}
fn default_screw_angle() -> f64 {
    360.0
}
fn default_screw_steps() -> usize {
    32
}
fn default_smooth_iters() -> usize {
    1
}
fn default_wave_height() -> f64 {
    0.5
}
fn default_wave_width() -> f64 {
    1.5
}
fn default_displace_dir() -> String {
    "normal".to_string()
}
fn default_split_angle() -> f64 {
    30.0
}
fn default_bool_op() -> String {
    "union".to_string()
}

impl PartialEq for ModifierKind {
    fn eq(&self, other: &Self) -> bool {
        use ModifierKind::*;
        match (self, other) {
            (Mirror { axis: a }, Mirror { axis: b }) => a == b,
            (Subsurf { levels: a, crease_sharp: b }, Subsurf { levels: c, crease_sharp: d }) => a == c && b == d,
            (Bevel { width: a, segments: b, selector: c }, Bevel { width: d, segments: e, selector: f }) => a == d && b == e && c == f,
            (Solidify { thickness: a, offset: b, open_top: c }, Solidify { thickness: d, offset: e, open_top: f }) => a == d && b == e && c == f,
            (DeformSimple { kind: a, amount: b, axis: c }, DeformSimple { kind: d, amount: e, axis: f }) => a == d && b == e && c == f,
            (Repair { weld_eps: a }, Repair { weld_eps: b }) => a == b,
            (Array { count: a, step: b, union_all: c }, Array { count: d, step: e, union_all: f }) => a == d && b == e && c == f,
            (Lattice { corners: a }, Lattice { corners: b }) => a == b,
            (Curve { path: a, axis: b }, Curve { path: c, axis: d }) => a == c && b == d,
            (
                Symmetrize { axis: a, positive_to_negative: b },
                Symmetrize { axis: c, positive_to_negative: d },
            ) => a == c && b == d,
            (
                Screw { axis: a, angle_deg: b, steps: c, screw_offset: d, merge_vertices: e },
                Screw { axis: f, angle_deg: g, steps: h, screw_offset: i, merge_vertices: j },
            ) => a == f && b == g && c == h && d == i && e == j,
            (
                Cast { factor: a, radius: b, use_x: c, use_y: d, use_z: e },
                Cast { factor: f, radius: g, use_x: h, use_y: i, use_z: j },
            ) => a == f && b == g && c == h && d == i && e == j,
            (Smooth { factor: a, iterations: b }, Smooth { factor: c, iterations: d }) => a == c && b == d,
            (
                CorrectiveSmooth { factor: a, iterations: b },
                CorrectiveSmooth { factor: c, iterations: d },
            ) => a == c && b == d,
            (Triangulate, Triangulate) => true,
            (
                Wave { height: a, width: b, speed: c, time_offset: d, center: e },
                Wave { height: f, width: g, speed: h, time_offset: i, center: j },
            ) => a == f && b == g && c == h && d == i && e == j,
            (
                Hook { center: a, falloff_radius: b, translation: c },
                Hook { center: d, falloff_radius: e, translation: f },
            ) => a == d && b == e && c == f,
            (
                Displace { strength: a, mid_level: b, direction: c },
                Displace { strength: d, mid_level: e, direction: f },
            ) => a == d && b == e && c == f,
            (EdgeSplit { split_angle_deg: a }, EdgeSplit { split_angle_deg: b }) => a == b,
            // Mesh payloads compare by topology size only (PolyMesh has no PartialEq).
            (
                Boolean { other: a, op: b },
                Boolean { other: c, op: d },
            ) => b == d && a.verts.len() == c.verts.len() && a.faces.len() == c.faces.len(),
            (
                Shrinkwrap { target: a, offset: b },
                Shrinkwrap { target: c, offset: d },
            ) => b == d && a.verts.len() == c.verts.len() && a.faces.len() == c.faces.len(),
            (Wireframe { thickness: a, offset: b }, Wireframe { thickness: c, offset: d }) => a == c && b == d,
            (Decimate { ratio: a }, Decimate { ratio: b }) => a == b,
            (Remesh { voxel_size: a }, Remesh { voxel_size: b }) => a == b,
            (WeightedNormal { weight: a }, WeightedNormal { weight: b }) => a == b,
            (Build { factor: a }, Build { factor: b }) => a == b,
            (Explode { factor: a }, Explode { factor: b }) => a == b,
            (
                Warp { center: a, axis: b, angle_deg: c, falloff_radius: d },
                Warp { center: e, axis: f, angle_deg: g, falloff_radius: h },
            ) => a == e && b == f && c == g && d == h,
            (
                UVProject { scale: a, offset: b },
                UVProject { scale: c, offset: d },
            ) => a == c && b == d,
            (
                ShapeKey { target: a, factor: b },
                ShapeKey { target: c, factor: d },
            ) => b == d && a.verts.len() == c.verts.len() && a.faces.len() == c.faces.len(),
            (
                DataTransfer { source: a },
                DataTransfer { source: c },
            ) => a.verts.len() == c.verts.len() && a.faces.len() == c.faces.len(),
            (Skin { radius: a }, Skin { radius: b }) => a == b,
            (MeshCache { path: a, frame: b }, MeshCache { path: c, frame: d }) => a == c && b == d,
            (
                UVWarp { object: a },
                UVWarp { object: c },
            ) => a.verts.len() == c.verts.len() && a.faces.len() == c.faces.len(),
            (
                WeightVGProximity { center: a, falloff_radius: b },
                WeightVGProximity { center: c, falloff_radius: d },
            ) => a == c && b == d,
            (
                Mask { center: a, falloff_radius: b, invert: c },
                Mask { center: d, falloff_radius: e, invert: f },
            ) => a == d && b == e && c == f,
            (
                Multires { levels: a, strength: b, apply_displacements: c },
                Multires { levels: d, strength: e, apply_displacements: f },
            ) => a == d && b == e && c == f,
            (
                Surface { target: a, offset: b, factor: c },
                Surface { target: d, offset: e, factor: f },
            ) => b == e && c == f && a.verts.len() == d.verts.len() && a.faces.len() == d.faces.len(),
            (
                NormalEdit { mode: a, center: b, axis: c },
                NormalEdit { mode: d, center: e, axis: f },
            ) => a == d && b == e && c == f,
            _ => false,
        }
    }
}
fn default_wire_thickness() -> f64 {
    0.01
}
fn default_skin_radius() -> f64 {
    0.1
}

/// Named, toggleable modifier entry in a [`ModifierStack`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifierEntry {
    pub id: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    pub kind: ModifierKind,
}

fn default_enabled() -> bool {
    true
}

/// One stored multires displacement layer (parity G35): per-vertex
/// displacements aligned to Catmull-Clark output at `level` (1..=3) computed
/// from the stack base mesh, in deterministic subdivided vertex order.
#[derive(Debug, Clone, PartialEq)]
pub struct MultiresLayer {
    pub level: usize,
    pub displacements: Vec<Vec3>,
}

/// Evaluated mesh flowing through the modifier stack (parity G35): the mesh
/// plus named attributes, per-corner custom normals, and multires
/// displacement layers — the custom-data container evaluated-mesh pipelines
/// carry through declarative modifier stacks. Topology-changing modifiers
/// drop custom data that no longer validates (corner normals whose length
/// no longer matches the corner count; multires layers when a
/// non-Subsurf/Multires modifier changes the vertex count).
#[derive(Debug, Clone, Default)]
pub struct EvaluatedMesh {
    pub mesh: PolyMesh,
    pub attributes: GeometryAttributes,
    pub corner_custom_normals: Option<Vec<Vec3>>,
    pub multires_layers: Vec<MultiresLayer>,
}

impl EvaluatedMesh {
    pub fn from_mesh(mesh: PolyMesh) -> Self {
        Self {
            mesh,
            ..Default::default()
        }
    }

    pub fn total_corners(&self) -> usize {
        self.mesh.faces.iter().map(|f| f.verts.len()).sum()
    }

    /// Stores (replacing) the displacement layer for `level`.
    pub fn set_multires_layer(&mut self, level: usize, displacements: Vec<Vec3>) {
        self.multires_layers.retain(|l| l.level != level);
        self.multires_layers.push(MultiresLayer { level, displacements });
    }
}

fn axis_unit(axis: char) -> Result<Vec3, String> {
    match axis.to_ascii_lowercase() {
        'x' => Ok(Vec3::X),
        'y' => Ok(Vec3::Y),
        'z' => Ok(Vec3::Z),
        other => Err(format!("[CHECK] modifier axis must be x, y, or z (got '{other}')")),
    }
}

fn rotate_about_axis(p: Vec3, axis: Vec3, angle_rad: f64) -> Vec3 {
    let (s, c) = angle_rad.sin_cos();
    p * c + axis.cross(p) * s + axis * (p.dot(axis) * (1.0 - c))
}

fn apply_screw(
    mesh: &PolyMesh,
    axis: char,
    angle_deg: f64,
    steps: usize,
    screw_offset: f64,
    merge_vertices: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] screw modifier needs a non-empty mesh".into());
    }
    if !angle_deg.is_finite() || !screw_offset.is_finite() {
        return Err("[CHECK] screw angle/offset must be finite".into());
    }
    let axis = axis_unit(axis)?;
    let steps = steps.clamp(1, 256);
    let total_angle = angle_deg.to_radians();
    let total_advance = screw_offset * (angle_deg / 360.0);
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    for s in 0..=steps {
        let frac = s as f64 / steps as f64;
        let angle = total_angle * frac;
        let shift = axis * (total_advance * frac);
        for v in &mesh.verts {
            out.verts.push(rotate_about_axis(*v, axis, angle) + shift);
        }
    }
    let n = mesh.verts.len();
    let at = |step: usize, vi: usize| step * n + vi;
    for step in 0..steps {
        for face in &mesh.faces {
            let m = face.verts.len();
            if m < 2 {
                continue;
            }
            for i in 0..m {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % m];
                let mut wall = face.clone();
                wall.verts = smallvec![at(step, a), at(step + 1, a), at(step + 1, b), at(step, b)];
                wall.op_id = op_id;
                out.faces.push(wall);
            }
        }
    }
    if merge_vertices {
        let (repaired, _rep) = repair_topology(&out, 1e-4, 0.02, true, op_id);
        Ok(repaired)
    } else {
        Ok(out)
    }
}

fn apply_cast(mesh: &PolyMesh, factor: f64, radius: f64, use_x: bool, use_y: bool, use_z: bool) -> PolyMesh {
    let mut out = mesh.clone();
    if mesh.verts.is_empty() {
        return out;
    }
    let centroid = mesh
        .verts
        .iter()
        .fold(Vec3::ZERO, |acc, v| acc + *v)
        * (1.0 / mesh.verts.len() as f64);
    let sphere_r = if radius > 0.0 && radius.is_finite() {
        radius
    } else {
        mesh.verts.iter().map(|v| (*v - centroid).len()).fold(0.0f64, f64::max)
    };
    let f = factor.clamp(-1.0, 1.0);
    for v in out.verts.iter_mut() {
        let rel = *v - centroid;
        let len = rel.len();
        if len <= 1e-12 {
            continue;
        }
        let target = centroid + rel * (sphere_r / len);
        if use_x {
            v.x += (target.x - v.x) * f;
        }
        if use_y {
            v.y += (target.y - v.y) * f;
        }
        if use_z {
            v.z += (target.z - v.z) * f;
        }
    }
    out
}

fn laplacian_positions(mesh: &PolyMesh, factor: f64, iterations: usize) -> Vec<Vec3> {
    let mut positions = mesh.verts.clone();
    if positions.is_empty() {
        return positions;
    }
    let mut neighbors: Vec<std::collections::BTreeSet<usize>> =
        vec![std::collections::BTreeSet::new(); positions.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < positions.len() && b < positions.len() {
                neighbors[a].insert(b);
                neighbors[b].insert(a);
            }
        }
    }
    let f = factor.clamp(0.0, 1.0);
    for _ in 0..iterations.max(1) {
        let prev = positions.clone();
        for (i, ns) in neighbors.iter().enumerate() {
            if ns.is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &ni in ns {
                avg = avg + prev[ni];
            }
            avg = avg * (1.0 / ns.len() as f64);
            positions[i] = prev[i] + (avg - prev[i]) * f;
        }
    }
    positions
}

fn apply_smooth(mesh: &PolyMesh, factor: f64, iterations: usize, original: Option<&PolyMesh>) -> PolyMesh {
    let mut out = mesh.clone();
    let smoothed = laplacian_positions(mesh, factor, iterations);
    if let Some(orig) = original {
        // Corrective: blend smoothed positions back toward the original shape.
        let keep = factor.clamp(0.0, 1.0);
        for (i, v) in out.verts.iter_mut().enumerate() {
            if let Some(o) = orig.verts.get(i) {
                *v = *o + (smoothed[i] - *o) * keep;
            }
        }
    } else {
        out.verts = smoothed;
    }
    out
}

fn apply_triangulate(mesh: &PolyMesh) -> PolyMesh {
    let mut out = mesh.clone();
    out.faces.clear();
    for face in &mesh.faces {
        if face.verts.len() <= 3 {
            out.faces.push(face.clone());
            continue;
        }
        for i in 1..face.verts.len() - 1 {
            let mut tri = face.clone();
            tri.verts = smallvec![face.verts[0], face.verts[i], face.verts[i + 1]];
            out.faces.push(tri);
        }
    }
    out
}

fn apply_wave(
    mesh: &PolyMesh,
    height: f64,
    width: f64,
    speed: f64,
    time_offset: f64,
    center: [f64; 2],
) -> Result<PolyMesh, String> {
    if !(width > 0.0 && width.is_finite()) || !height.is_finite() || !speed.is_finite() || !time_offset.is_finite() {
        return Err("[CHECK] wave modifier needs finite height/speed/time and width > 0".into());
    }
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        let dx = v.x - center[0];
        let dy = v.y - center[1];
        let dist = (dx * dx + dy * dy).sqrt();
        v.z += height * (dist / width * std::f64::consts::TAU - time_offset * speed).sin();
    }
    Ok(out)
}

fn apply_hook(
    mesh: &PolyMesh,
    center: [f64; 3],
    falloff_radius: f64,
    translation: [f64; 3],
) -> Result<PolyMesh, String> {
    if !(falloff_radius > 0.0 && falloff_radius.is_finite())
        || translation.iter().any(|v| !v.is_finite())
        || center.iter().any(|v| !v.is_finite())
    {
        return Err("[CHECK] hook modifier needs finite center/translation and falloff_radius > 0".into());
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    let t = Vec3::new(translation[0], translation[1], translation[2]);
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        let d = (*v - c).len();
        if d >= falloff_radius {
            continue;
        }
        let w = 0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius).cos());
        *v = *v + t * w;
    }
    Ok(out)
}

fn local_vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; mesh.verts.len()];
    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[face.verts[0]];
        let b = mesh.verts[face.verts[1]];
        let c = mesh.verts[face.verts[2]];
        let n = (b - a).cross(c - a);
        for &vi in &face.verts {
            normals[vi] = normals[vi] + n;
        }
    }
    normals
        .iter()
        .map(|n| {
            let len = n.len();
            if len > 1e-12 {
                *n * (1.0 / len)
            } else {
                Vec3::Z
            }
        })
        .collect()
}

fn apply_displace(mesh: &PolyMesh, strength: f64, mid_level: f64, direction: &str) -> Result<PolyMesh, String> {
    if !strength.is_finite() || !mid_level.is_finite() {
        return Err("[CHECK] displace strength/mid_level must be finite".into());
    }
    let dir_kind = direction.trim().to_ascii_lowercase();
    if !matches!(dir_kind.as_str(), "normal" | "x" | "y" | "z") {
        return Err(format!("[CHECK] displace direction '{direction}' must be normal/x/y/z"));
    }
    let normals = local_vertex_normals(mesh);
    let mut out = mesh.clone();
    for (i, v) in out.verts.iter_mut().enumerate() {
        let tex = (v.x * 2.1).sin() * (v.y * 1.7).sin() * (v.z * 1.3).sin() * 0.5 + 0.5;
        let amount = (tex - mid_level) * strength;
        let dir = match dir_kind.as_str() {
            "x" => Vec3::X,
            "y" => Vec3::Y,
            "z" => Vec3::Z,
            _ => normals[i],
        };
        *v = *v + dir * amount;
    }
    Ok(out)
}

fn apply_edge_split(mesh: &PolyMesh, split_angle_deg: f64) -> PolyMesh {
    let normals = local_vertex_normals(mesh);
    let face_normal = |fi: usize| -> Vec3 {
        let face = &mesh.faces[fi];
        if face.verts.len() < 3 {
            return Vec3::Z;
        }
        let a = mesh.verts[face.verts[0]];
        let b = mesh.verts[face.verts[1]];
        let c = mesh.verts[face.verts[2]];
        let n = (b - a).cross(c - a);
        let len = n.len();
        if len > 1e-12 {
            n * (1.0 / len)
        } else {
            Vec3::Z
        }
    };
    // Corner ids in face-major order.
    let mut corner_offset = Vec::with_capacity(mesh.faces.len() + 1);
    let mut total = 0usize;
    for face in &mesh.faces {
        corner_offset.push(total);
        total += face.verts.len();
    }
    corner_offset.push(total);
    let mut parent: Vec<usize> = (0..total).collect();
    fn find(parent: &mut [usize], mut a: usize) -> usize {
        while parent[a] != a {
            let next = parent[a];
            parent[a] = parent[next];
            a = next;
        }
        a
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    }
    // Map undirected edge -> corners at its endpoints.
    let mut edge_corners: std::collections::BTreeMap<(usize, usize), Vec<(usize, usize)>> =
        std::collections::BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        for ci in 0..m {
            let a = face.verts[ci];
            let b = face.verts[(ci + 1) % m];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_corners
                .entry(key)
                .or_default()
                .push((fi, corner_offset[fi] + ci));
        }
    }
    let threshold = split_angle_deg.to_radians().cos();
    for ((a, b), corners) in &edge_corners {
        if corners.len() != 2 {
            continue;
        }
        let (f1, c1) = corners[0];
        let (f2, c2) = corners[1];
        let dot = face_normal(f1).dot(face_normal(f2)).clamp(-1.0, 1.0);
        if dot >= threshold {
            // Smooth enough: weld the corner pairs at both endpoints.
            let next1 = corner_offset[f1] + (c1 - corner_offset[f1] + 1) % mesh.faces[f1].verts.len();
            let next2 = corner_offset[f2] + (c2 - corner_offset[f2] + 1) % mesh.faces[f2].verts.len();
            let _ = (a, b);
            union(&mut parent, c1, c2);
            union(&mut parent, next1, next2);
        }
    }
    let mut remap: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut out = mesh.clone();
    out.verts.clear();
    out.faces.clear();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let mut nf = face.clone();
        nf.verts = face
            .verts
            .iter()
            .enumerate()
            .map(|(ci, &vi)| {
                let corner = corner_offset[fi] + ci;
                let root = find(&mut parent, corner);
                *remap.entry(root).or_insert_with(|| {
                    verts.push(mesh.verts[vi]);
                    verts.len() - 1
                })
            })
            .collect();
        out.faces.push(nf);
    }
    out.verts = verts;
    let _ = normals;
    out
}

fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    // Ericson's ClosestPtPointTriangle.
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

fn closest_point_on_mesh(mesh: &PolyMesh, p: Vec3) -> Option<Vec3> {
    let mut best: Option<(f64, Vec3)> = None;
    for face in &mesh.faces {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        // Fan-triangulate the polygon for closest-point queries.
        for i in 1..m - 1 {
            let a = mesh.verts[face.verts[0]];
            let b = mesh.verts[face.verts[i]];
            let c = mesh.verts[face.verts[i + 1]];
            let cp = closest_point_on_triangle(p, a, b, c);
            let d = (p - cp).len();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, cp));
            }
        }
    }
    best.map(|(_, cp)| cp)
}

fn apply_shrinkwrap(mesh: &PolyMesh, target: &PolyMesh, offset: f64) -> PolyMesh {
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        if let Some(cp) = closest_point_on_mesh(target, *v) {
            let away = *v - cp;
            let dir = if away.len() > 1e-12 { away.normalized() } else { Vec3::Z };
            *v = cp + dir * offset.max(0.0);
        }
    }
    out
}

/// Multires with stored displacement layers (parity G35): Catmull-Clark to
/// `levels`, then add the matching layer's displacements × `strength`.
/// A layer whose length mismatches the subdivided vertex count is a
/// `[CHECK]` error (explicit failure for headless/LLM consumers, never silent).
fn apply_multires(
    mesh: &PolyMesh,
    layers: &[MultiresLayer],
    levels: usize,
    strength: f64,
    apply_displacements: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let lvl = levels.clamp(1, 3);
    let mut out = subsurf_catmull_clark_creased(mesh, lvl, None, op_id);
    if apply_displacements {
        if let Some(layer) = layers.iter().rev().find(|l| l.level == lvl) {
            if layer.displacements.len() != out.verts.len() {
                return Err(format!(
                    "[CHECK] Multires displacement layer level {lvl} has {} displacements but subdivided mesh has {} verts",
                    layer.displacements.len(),
                    out.verts.len()
                ));
            }
            let s = if strength.is_finite() { strength } else { 0.0 };
            for (v, d) in out.verts.iter_mut().zip(layer.displacements.iter()) {
                *v = *v + *d * s;
            }
        }
    }
    Ok(out)
}

/// Surface follow with a per-evaluation target snapshot (parity G35):
/// each vertex moves toward the closest point on the target surface plus
/// `offset` along that face's normal, blended by `factor` in [0, 1].
fn apply_surface(mesh: &PolyMesh, target: &PolyMesh, offset: f64, factor: f64) -> PolyMesh {
    let f = if factor.is_finite() {
        factor.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = mesh.clone();
    if f <= 0.0 {
        return out;
    }
    let off = if offset.is_finite() { offset } else { 0.0 };
    for v in out.verts.iter_mut() {
        let mut best: Option<(f64, Vec3, Vec3)> = None;
        for face in &target.faces {
            let m = face.verts.len();
            if m < 3 {
                continue;
            }
            let a0 = target.verts[face.verts[0]];
            let n_raw = (target.verts[face.verts[1]] - a0).cross(target.verts[face.verts[2]] - a0);
            let n = if n_raw.len() > 1e-15 {
                n_raw.normalized()
            } else {
                Vec3::Z
            };
            for i in 1..m - 1 {
                let a = target.verts[face.verts[0]];
                let b = target.verts[face.verts[i]];
                let c = target.verts[face.verts[i + 1]];
                let cp = closest_point_on_triangle(*v, a, b, c);
                let d = (*v - cp).len();
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, cp, n));
                }
            }
        }
        if let Some((_, cp, n)) = best {
            let desired = cp + n * off;
            *v = *v + (desired - *v) * f;
        }
    }
    out
}

/// Per-corner edited normals for NormalEdit modes (parity G35). Unknown
/// modes are a `[CHECK]` error; degenerate directions fall back to the
/// face normal (radial) or +Z (flatten axis).
fn normal_edit_corner_normals(
    mesh: &PolyMesh,
    mode: &str,
    center: [f64; 3],
    axis: [f64; 3],
) -> Result<Vec<Vec3>, String> {
    let mode_lc = mode.trim().to_ascii_lowercase();
    if !matches!(mode_lc.as_str(), "radial" | "flatten" | "face") {
        return Err(format!(
            "[CHECK] NormalEdit unknown mode '{mode}' (expected radial, flatten, or face)"
        ));
    }
    let axis_v = Vec3::new(axis[0], axis[1], axis[2]);
    let flat_dir = if axis_v.len() > 1e-15 {
        axis_v.normalized()
    } else {
        Vec3::Z
    };
    let center_v = Vec3::new(center[0], center[1], center[2]);
    let mut out = Vec::with_capacity(mesh.faces.iter().map(|f| f.verts.len()).sum());
    for face in &mesh.faces {
        let face_normal = if face.verts.len() >= 3 {
            let a = mesh.verts[face.verts[0]];
            let n = (mesh.verts[face.verts[1]] - a).cross(mesh.verts[face.verts[2]] - a);
            if n.len() > 1e-15 {
                n.normalized()
            } else {
                Vec3::Z
            }
        } else {
            Vec3::Z
        };
        for &vi in &face.verts {
            let n = match mode_lc.as_str() {
                "flatten" => flat_dir,
                "face" => face_normal,
                _ => {
                    let d = mesh.verts[vi] - center_v;
                    if d.len() > 1e-15 {
                        d.normalized()
                    } else {
                        face_normal
                    }
                }
            };
            out.push(n);
        }
    }
    Ok(out)
}

fn apply_wireframe(mesh: &PolyMesh, thickness: f64, offset: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(thickness > 0.0 && thickness.is_finite()) || !offset.is_finite() {
        return Err("[CHECK] wireframe thickness must be positive/finite and offset finite".into());
    }
    use crate::core::model::primitives::make_box;
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    let normals = local_vertex_normals(mesh);
    for (a, b) in crate::core::attributes::mesh_edge_list(mesh) {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let dir = pb - pa;
        let len = dir.len();
        if len <= 1e-12 {
            continue;
        }
        let diru = dir * (1.0 / len);
        let reference = if diru.z.abs() > 0.9 { Vec3::X } else { Vec3::Z };
        let u = diru.cross(reference).normalized();
        let v = diru.cross(u);
        let center = (pa + pb) * 0.5 + (normals[a] + normals[b]) * (offset * thickness * 0.5);
        let mut beam = make_box(len, thickness, thickness, op_id);
        for vert in beam.verts.iter_mut() {
            *vert = center + diru * vert.x + u * vert.y + v * vert.z;
        }
        out.append_mesh(&beam);
    }
    Ok(out)
}

fn apply_decimate(mesh: &PolyMesh, ratio: f64, op_id: u32) -> PolyMesh {
    if mesh.verts.is_empty() || !(ratio > 0.0) {
        return mesh.clone();
    }
    let ratio = ratio.clamp(0.0, 1.0);
    if ratio >= 1.0 {
        return mesh.clone();
    }
    let (min, max) = {
        let mut mn = mesh.verts[0];
        let mut mx = mesh.verts[0];
        for v in &mesh.verts {
            mn.x = mn.x.min(v.x);
            mn.y = mn.y.min(v.y);
            mn.z = mn.z.min(v.z);
            mx.x = mx.x.max(v.x);
            mx.y = mx.y.max(v.y);
            mx.z = mx.z.max(v.z);
        }
        (mn, mx)
    };
    let span = (max - min).len().max(1e-9);
    let target = ((mesh.verts.len() as f64 * ratio).floor() as usize).max(4);
    let cell = span / (target as f64).cbrt();
    let mut cells: std::collections::BTreeMap<(i64, i64, i64), Vec<Vec3>> = std::collections::BTreeMap::new();
    let mut cluster_of: Vec<usize> = Vec::with_capacity(mesh.verts.len());
    let mut cluster_index: std::collections::BTreeMap<(i64, i64, i64), usize> = std::collections::BTreeMap::new();
    for v in &mesh.verts {
        let key = (
            ((v.x - min.x) / cell).floor() as i64,
            ((v.y - min.y) / cell).floor() as i64,
            ((v.z - min.z) / cell).floor() as i64,
        );
        let idx = *cluster_index.entry(key).or_insert_with(|| {
            cells.insert(key, Vec::new());
            // Compute index from map size would drift; use entry insertion order via len before insert.
            cells.len() - 1
        });
        // BTreeMap entry API gives no order index; cluster ids come from insertion sequence:
        // (recomputed below by storing per-key vector; ids assigned in first-seen order here)
        cluster_of.push(idx);
        cells.get_mut(&key).unwrap().push(*v);
    }
    // NOTE: cluster ids from BTreeMap entry order are not first-seen sequential in all cases;
    // rebuild deterministically: remap keys sorted (BTreeMap iteration order) to sequential ids.
    let sorted_keys: Vec<(i64, i64, i64)> = cells.keys().copied().collect();
    let mut remap_key: std::collections::BTreeMap<(i64, i64, i64), usize> = std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    for (new_id, key) in sorted_keys.iter().enumerate() {
        remap_key.insert(*key, new_id);
        let members = &cells[key];
        let mut avg = Vec3::ZERO;
        for m in members {
            avg = avg + *m;
        }
        verts.push(avg * (1.0 / members.len() as f64));
    }
    // Recompute per-vertex cluster via the sorted remap.
    let cluster_of: Vec<usize> = mesh
        .verts
        .iter()
        .map(|v| {
            let key = (
                ((v.x - min.x) / cell).floor() as i64,
                ((v.y - min.y) / cell).floor() as i64,
                ((v.z - min.z) / cell).floor() as i64,
            );
            remap_key[&key]
        })
        .collect();
    let _ = cluster_of.len();

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.verts = verts;
    let mut seen_faces: std::collections::BTreeSet<Vec<usize>> = std::collections::BTreeSet::new();
    for face in &mesh.faces {
        let mut mapped: Vec<usize> = Vec::new();
        for &vi in &face.verts {
            let ci = cluster_of[vi];
            if mapped.last() != Some(&ci) {
                mapped.push(ci);
            }
        }
        if mapped.len() >= 3 {
            // Drop degenerate wrap duplicates.
            if mapped.first() == mapped.last() {
                mapped.pop();
            }
        }
        if mapped.len() < 3 {
            continue;
        }
        let mut signature = mapped.clone();
        signature.sort_unstable();
        signature.dedup();
        if signature.len() < 3 || !seen_faces.insert(mapped.clone()) {
            continue;
        }
        let mut nf = face.clone();
        nf.verts = mapped.into_iter().collect();
        nf.op_id = op_id;
        out.faces.push(nf);
    }
    out
}

fn apply_explode(mesh: &PolyMesh, factor: f64) -> PolyMesh {
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let (_, normal) = {
            let a = mesh.verts[face.verts[0]];
            let b = mesh.verts[face.verts[1.min(face.verts.len() - 1)]];
            let c = mesh.verts[face.verts[2.min(face.verts.len() - 1)]];
            let n = (b - a).cross(c - a);
            let len = n.len();
            (a, if len > 1e-12 { n * (1.0 / len) } else { Vec3::Z })
        };
        let hash = ((fi as u32).wrapping_mul(2654435761) % 1000) as f64 / 1000.0;
        let amount = factor * (0.25 + 0.75 * hash);
        let base = out.verts.len();
        let mut nf = face.clone();
        nf.verts = face
            .verts
            .iter()
            .map(|&vi| {
                out.verts.push(mesh.verts[vi] + normal * amount);
                base + out.verts.len() - base - 1
            })
            .collect();
        // Fix indices: pushed sequentially from base.
        let start = base;
        nf.verts = (0..face.verts.len()).map(|k| start + k).collect();
        out.faces.push(nf);
    }
    out
}

fn apply_warp(mesh: &PolyMesh, center: [f64; 3], axis: [f64; 3], angle_deg: f64, falloff_radius: f64) -> PolyMesh {
    let mut out = mesh.clone();
    let c = Vec3::new(center[0], center[1], center[2]);
    let a = Vec3::new(axis[0], axis[1], axis[2]);
    let a_len = a.len();
    if a_len <= 1e-12 || !(falloff_radius > 0.0) {
        return out;
    }
    let axis_u = a * (1.0 / a_len);
    for v in out.verts.iter_mut() {
        let rel = *v - c;
        let d = rel.len();
        let w = if d >= falloff_radius {
            0.0
        } else {
            0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius).cos())
        };
        *v = c + rotate_about_axis(rel, axis_u, angle_deg.to_radians() * w);
    }
    out
}

fn apply_uv_project(mesh: &PolyMesh, scale: f64, offset: [f64; 2]) -> PolyMesh {
    let mut out = mesh.clone();
    for face in &mut out.faces {
        face.uvs = face
            .verts
            .iter()
            .map(|&vi| {
                let v = mesh.verts[vi];
                [(v.x * scale + offset[0]) as f32, (v.y * scale + offset[1]) as f32]
            })
            .collect();
    }
    out
}

fn apply_shape_key(mesh: &PolyMesh, target: &PolyMesh, factor: f64) -> Result<PolyMesh, String> {
    if target.verts.len() != mesh.verts.len() {
        return Err(format!(
            "[CHECK] ShapeKey target vertex count {} != base {}",
            target.verts.len(),
            mesh.verts.len()
        ));
    }
    let f = factor.clamp(0.0, 1.0);
    let mut out = mesh.clone();
    for (v, t) in out.verts.iter_mut().zip(target.verts.iter()) {
        *v = *v + (*t - *v) * f;
    }
    Ok(out)
}

fn apply_data_transfer(mesh: &PolyMesh, source: &PolyMesh) -> PolyMesh {
    let mut out = mesh.clone();
    let src_colors: Vec<[f32; 4]> = source
        .faces
        .iter()
        .map(|f| f.colors.first().copied().unwrap_or([1.0, 1.0, 1.0, 1.0]))
        .collect();
    for (fi, face) in out.faces.iter_mut().enumerate() {
        let centroid = {
            let src_face = &mesh.faces[fi];
            src_face
                .verts
                .iter()
                .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
                * (1.0 / src_face.verts.len().max(1) as f64)
        };
        let mut best: Option<(f64, usize)> = None;
        for (si, sface) in source.faces.iter().enumerate() {
            if sface.verts.len() < 3 {
                continue;
            }
            let sc = sface
                .verts
                .iter()
                .fold(Vec3::ZERO, |acc, &vi| acc + source.verts[vi])
                * (1.0 / sface.verts.len() as f64);
            let d = (sc - centroid).len();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, si));
            }
        }
        let color = best
            .map(|(_, si)| src_colors[si])
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
        face.colors = vec![color; face.verts.len()];
    }
    out
}

fn apply_skin(mesh: &PolyMesh, radius: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(radius > 0.0 && radius.is_finite()) {
        return Err("[CHECK] skin radius must be positive and finite".into());
    }
    use crate::core::model::primitives::make_sphere;
    let beams = apply_wireframe(mesh, radius * 2.0, 0.0, op_id)?;
    let mut out = beams;
    for v in &mesh.verts {
        let mut joint = make_sphere(radius, 12, 8, op_id);
        for vert in joint.verts.iter_mut() {
            *vert = *vert + *v;
        }
        out.append_mesh(&joint);
    }
    Ok(out)
}

fn apply_mesh_cache(mesh: &PolyMesh, path: &str, frame: usize) -> Result<PolyMesh, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("[CHECK] MeshCache read '{path}' failed: {e}"))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("[CHECK] MeshCache parse '{path}' failed: {e}"))?;
    // Accept either {"frames": [[[x,y,z],...], ...]} or a bare [[x,y,z],...] single frame.
    let frames: Vec<Vec<[f64; 3]>> = if let Some(arr) = value.get("frames").and_then(|f| f.as_array()) {
        let mut out = Vec::with_capacity(arr.len());
        for (fi, frame_val) in arr.iter().enumerate() {
            let Some(points) = frame_val.as_array() else {
                return Err(format!("[CHECK] MeshCache frame {fi} is not an array"));
            };
            let mut pts = Vec::with_capacity(points.len());
            for p in points {
                let Somexyz = p.as_array();
                let Some(xyz) = Somexyz else {
                    return Err(format!("[CHECK] MeshCache frame {fi} point is not [x,y,z]"));
                };
                if xyz.len() != 3 {
                    return Err(format!("[CHECK] MeshCache frame {fi} point must have 3 components"));
                }
                pts.push([
                    xyz[0].as_f64().ok_or("[CHECK] MeshCache coordinate is not a number")?,
                    xyz[1].as_f64().ok_or("[CHECK] MeshCache coordinate is not a number")?,
                    xyz[2].as_f64().ok_or("[CHECK] MeshCache coordinate is not a number")?,
                ]);
            }
            out.push(pts);
        }
        out
    } else if let Some(points) = value.as_array() {
        let mut pts = Vec::with_capacity(points.len());
        for p in points {
            let Some(xyz) = p.as_array() else {
                return Err("[CHECK] MeshCache point is not [x,y,z]".into());
            };
            if xyz.len() != 3 {
                return Err("[CHECK] MeshCache point must have 3 components".into());
            }
            pts.push([
                xyz[0].as_f64().ok_or("[CHECK] MeshCache coordinate is not a number")?,
                xyz[1].as_f64().ok_or("[CHECK] MeshCache coordinate is not a number")?,
                xyz[2].as_f64().ok_or("[CHECK] MeshCache coordinate is not a number")?,
            ]);
        }
        vec![pts]
    } else {
        return Err("[CHECK] MeshCache file must contain a frames array or point array".into());
    };
    let Some(positions) = frames.get(frame) else {
        return Err(format!("[CHECK] MeshCache frame {frame} out of range ({} frames)", frames.len()));
    };
    if positions.len() != mesh.verts.len() {
        return Err(format!(
            "[CHECK] MeshCache frame {frame} has {} vertices, mesh has {}",
            positions.len(),
            mesh.verts.len()
        ));
    }
    let mut out = mesh.clone();
    for (v, p) in out.verts.iter_mut().zip(positions.iter()) {
        *v = Vec3::new(p[0], p[1], p[2]);
    }
    Ok(out)
}

fn apply_uv_warp(mesh: &PolyMesh, source: &PolyMesh) -> PolyMesh {
    // Average UV per source vertex (from face corners), fallback [0,0].
    let mut src_uv: Vec<[f32; 2]> = vec![[0.0, 0.0]; source.verts.len()];
    let mut counts = vec![0usize; source.verts.len()];
    for face in &source.faces {
        for (ci, &vi) in face.verts.iter().enumerate() {
            if let Some(uv) = face.uvs.get(ci) {
                src_uv[vi][0] += uv[0];
                src_uv[vi][1] += uv[1];
                counts[vi] += 1;
            }
        }
    }
    for (i, c) in counts.iter().enumerate() {
        if *c > 0 {
            src_uv[i][0] /= *c as f32;
            src_uv[i][1] /= *c as f32;
        }
    }
    let mut out = mesh.clone();
    for face in &mut out.faces {
        face.uvs = face
            .verts
            .iter()
            .map(|&vi| {
                let p = mesh.verts[vi];
                let mut best: Option<(f64, [f32; 2])> = None;
                for (si, sp) in source.verts.iter().enumerate() {
                    let d = (*sp - p).len();
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, src_uv[si]));
                    }
                }
                best.map(|(_, uv)| uv).unwrap_or([0.0, 0.0])
            })
            .collect();
    }
    out
}

fn apply_weight_proximity(mesh: &PolyMesh, center: [f64; 3], falloff_radius: f64) -> PolyMesh {
    let mut out = mesh.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    let weights: Vec<f32> = mesh
        .verts
        .iter()
        .map(|v| {
            let d = (*v - c).len();
            if d >= falloff_radius {
                0.0
            } else {
                (0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius).cos())) as f32
            }
        })
        .collect();
    for face in &mut out.faces {
        face.colors = face.verts.iter().map(|&vi| {
            let w = weights[vi];
            [w, w, w, 1.0]
        }).collect();
    }
    out
}

fn apply_mask(mesh: &PolyMesh, center: [f64; 3], falloff_radius: f64, invert: bool) -> PolyMesh {
    let mut out = mesh.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    out.faces.retain(|face| {
        let centroid = face
            .verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
            * (1.0 / face.verts.len().max(1) as f64);
        let inside = (centroid - c).len() < falloff_radius;
        inside == invert
    });
    out
}

/// Ordered non-destructive modifier stack evaluated cleanly against any base [`PolyMesh`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifierStack {
    pub modifiers: Vec<ModifierEntry>,
}

impl ModifierStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, id: impl Into<String>, kind: ModifierKind) {
        self.modifiers.push(ModifierEntry {
            id: id.into(),
            enabled: true,
            kind,
        });
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(m) = self.modifiers.iter_mut().find(|m| m.id == id) {
            m.enabled = enabled;
            true
        } else {
            false
        }
    }

    /// Evaluates every enabled modifier sequentially without mutating `base`.
    pub fn evaluate(&self, base: &PolyMesh, base_op_id: u32) -> Result<PolyMesh, String> {
        Ok(self
            .evaluate_evaluated(EvaluatedMesh::from_mesh(base.clone()), base_op_id)?
            .mesh)
    }

    /// Evaluates over an [`EvaluatedMesh`] (parity G35): attributes, corner
    /// custom normals, and multires displacement layers flow through the
    /// stack. After each step, custom data that no longer validates is
    /// dropped: corner normals whose length mismatches the new corner count,
    /// and multires layers when a non-Subsurf/Multires modifier changes the
    /// vertex count.
    pub fn evaluate_evaluated(
        &self,
        base: EvaluatedMesh,
        base_op_id: u32,
    ) -> Result<EvaluatedMesh, String> {
        let EvaluatedMesh {
            mesh: mut cur,
            attributes,
            mut corner_custom_normals,
            mut multires_layers,
        } = base;
        for (idx, entry) in self.modifiers.iter().enumerate() {
            if !entry.enabled {
                continue;
            }
            let op_id = base_op_id.saturating_add((idx as u32) + 1);
            let verts_before = cur.verts.len();
            cur = match &entry.kind {
                ModifierKind::Mirror { axis } => mirror_mesh(&cur, axis.as_char(), true, op_id)?,
                ModifierKind::Subsurf {
                    levels,
                    crease_sharp,
                } => subsurf_catmull_clark_creased(
                    &cur,
                    (*levels).clamp(1, 3) as usize,
                    crease_sharp.then_some(55.0),
                    op_id,
                ),
                ModifierKind::Bevel {
                    width,
                    segments,
                    selector,
                } => {
                    let sel = match selector.trim().to_ascii_lowercase().as_str() {
                        "top_rim" => EdgeSelector::TopRim,
                        "bottom_rim" => EdgeSelector::BottomRim,
                        "outer_rim" => EdgeSelector::OuterRim,
                        "vertical" => EdgeSelector::Vertical,
                        "sharp" => EdgeSelector::Sharp { min_deg: 35.0 },
                        _ => EdgeSelector::All,
                    };
                    bevel_edges(&cur, &sel, *width, (*segments).clamp(1, 8), op_id)?
                }
                ModifierKind::Solidify {
                    thickness,
                    offset,
                    open_top,
                } => solidify_mesh(&cur, *thickness, *offset, *open_top, op_id)?,
                ModifierKind::DeformSimple { kind, amount, axis } => {
                    let (mode_str, angle_deg, factor) = match kind {
                        SimpleDeformKind::Bend => ("bend", *amount, 0.0),
                        SimpleDeformKind::Twist => ("twist", *amount, 0.0),
                        SimpleDeformKind::Taper => ("taper", 0.0, *amount),
                    };
                    deform_simple(&cur, mode_str, *axis, angle_deg, factor, 6, op_id)?
                }
                ModifierKind::Repair { weld_eps } => {
                    let (repaired, _rep) =
                        repair_topology(&cur, *weld_eps, 0.02, true, op_id);
                    repaired
                }
                ModifierKind::Array {
                    count,
                    step,
                    union_all,
                } => array_linear(
                    &cur,
                    *count,
                    Vec3::new(step[0], step[1], step[2]),
                    *union_all,
                    op_id,
                )?,
                ModifierKind::Lattice { corners } => {
                    let pts: [Vec3; 8] = std::array::from_fn(|i| {
                        Vec3::new(corners[i][0], corners[i][1], corners[i][2])
                    });
                    deform_lattice(&cur, &pts, op_id)?
                }
                ModifierKind::Curve { path, axis } => {
                    let pts: Vec<Vec3> = path
                        .iter()
                        .map(|p| Vec3::new(p[0], p[1], p[2]))
                        .collect();
                    deform_curve(&cur, &pts, *axis, op_id)?
                }
                ModifierKind::Symmetrize {
                    axis,
                    positive_to_negative,
                } => symmetrize_mesh(&cur, axis.as_char(), *positive_to_negative, op_id)?,
                ModifierKind::Screw {
                    axis,
                    angle_deg,
                    steps,
                    screw_offset,
                    merge_vertices,
                } => apply_screw(&cur, *axis, *angle_deg, *steps, *screw_offset, *merge_vertices, op_id)?,
                ModifierKind::Cast {
                    factor,
                    radius,
                    use_x,
                    use_y,
                    use_z,
                } => apply_cast(&cur, *factor, *radius, *use_x, *use_y, *use_z),
                ModifierKind::Smooth { factor, iterations } => {
                    apply_smooth(&cur, *factor, *iterations, None)
                }
                ModifierKind::CorrectiveSmooth { factor, iterations } => {
                    apply_smooth(&cur, *factor, *iterations, Some(&cur))
                }
                ModifierKind::Triangulate => apply_triangulate(&cur),
                ModifierKind::Wave {
                    height,
                    width,
                    speed,
                    time_offset,
                    center,
                } => apply_wave(&cur, *height, *width, *speed, *time_offset, *center)?,
                ModifierKind::Hook {
                    center,
                    falloff_radius,
                    translation,
                } => apply_hook(&cur, *center, *falloff_radius, *translation)?,
                ModifierKind::Displace {
                    strength,
                    mid_level,
                    direction,
                } => apply_displace(&cur, *strength, *mid_level, direction)?,
                ModifierKind::EdgeSplit { split_angle_deg } => apply_edge_split(&cur, *split_angle_deg),
                ModifierKind::Boolean { other, op } => {
                    let kind = match op.trim().to_ascii_lowercase().as_str() {
                        "difference" | "diff" | "sub" => BoolOp::Difference,
                        "intersect" => BoolOp::Intersect,
                        _ => BoolOp::Union,
                    };
                    boolean_op(&cur, other, kind, Some("boolean"), op_id)?
                }
                ModifierKind::Shrinkwrap { target, offset } => apply_shrinkwrap(&cur, target, *offset),
                ModifierKind::Wireframe { thickness, offset } => {
                    apply_wireframe(&cur, *thickness, *offset, op_id)?
                }
                ModifierKind::Decimate { ratio } => apply_decimate(&cur, *ratio, op_id),
                ModifierKind::Remesh { voxel_size } => {
                    crate::core::remesh::remesh_voxel(&cur, *voxel_size, op_id)?
                }
                ModifierKind::WeightedNormal { weight } => {
                    let mut out = cur.clone();
                    if *weight > 0.0 {
                        out.weighted_normals = true;
                    }
                    out
                }
                ModifierKind::Build { factor } => {
                    let mut out = cur.clone();
                    if !out.verts.is_empty() {
                        let centroid = out
                            .verts
                            .iter()
                            .fold(Vec3::ZERO, |acc, v| acc + *v)
                            * (1.0 / out.verts.len() as f64);
                        for v in out.verts.iter_mut() {
                            *v = centroid + (*v - centroid) * *factor;
                        }
                    }
                    out
                }
                ModifierKind::Explode { factor } => apply_explode(&cur, *factor),
                ModifierKind::Warp {
                    center,
                    axis,
                    angle_deg,
                    falloff_radius,
                } => apply_warp(&cur, *center, *axis, *angle_deg, *falloff_radius),
                ModifierKind::UVProject { scale, offset } => {
                    apply_uv_project(&cur, *scale, *offset)
                }
                ModifierKind::ShapeKey { target, factor } => {
                    apply_shape_key(&cur, target, *factor)?
                }
                ModifierKind::DataTransfer { source } => apply_data_transfer(&cur, source),
                ModifierKind::Skin { radius } => apply_skin(&cur, *radius, op_id)?,
                ModifierKind::MeshCache { path, frame } => apply_mesh_cache(&cur, path, *frame)?,
                ModifierKind::UVWarp { object } => apply_uv_warp(&cur, object),
                ModifierKind::WeightVGProximity {
                    center,
                    falloff_radius,
                } => apply_weight_proximity(&cur, *center, *falloff_radius),
                ModifierKind::Mask {
                    center,
                    falloff_radius,
                    invert,
                } => apply_mask(&cur, *center, *falloff_radius, *invert),
                ModifierKind::Multires {
                    levels,
                    strength,
                    apply_displacements,
                } => apply_multires(
                    &cur,
                    &multires_layers,
                    *levels,
                    *strength,
                    *apply_displacements,
                    op_id,
                )?,
                ModifierKind::Surface { target, offset, factor } => {
                    apply_surface(&cur, target, *offset, *factor)
                }
                ModifierKind::NormalEdit { mode, center, axis } => {
                    corner_custom_normals =
                        Some(normal_edit_corner_normals(&cur, mode, *center, *axis)?);
                    cur.clone()
                }
            };
            if let Some(normals) = &corner_custom_normals {
                let corners_now: usize = cur.faces.iter().map(|f| f.verts.len()).sum();
                if normals.len() != corners_now {
                    corner_custom_normals = None;
                }
            }
            let preserves_layers = matches!(
                entry.kind,
                ModifierKind::Multires { .. } | ModifierKind::Subsurf { .. }
            );
            if !preserves_layers && cur.verts.len() != verts_before {
                multires_layers.clear();
            }
        }
        Ok(EvaluatedMesh {
            mesh: cur,
            attributes,
            corner_custom_normals,
            multires_layers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;
    use crate::core::verify::mesh_deterministic_hash;

    #[test]
    fn modifier_stack_evaluates_non_destructively_and_preserves_base_mesh() {
        let base = make_box(0.4, 0.4, 0.8, 1);
        let base_hash = mesh_deterministic_hash(&base);
        let mut stack = ModifierStack::new();
        stack.push(
            "bevel1",
            ModifierKind::Bevel {
                width: 0.02,
                segments: 1,
                selector: "all".into(),
            },
        );
        stack.push("subsurf1", ModifierKind::Subsurf { levels: 1, crease_sharp: false });

        let out = stack.evaluate(&base, 100).expect("modifier stack eval");
        assert!(out.faces.len() > base.faces.len());
        assert_eq!(mesh_deterministic_hash(&base), base_hash);

        // Toggling off subsurf evaluates cleanly back down to bevel-only topology.
        assert!(stack.set_enabled("subsurf1", false));
        let bevel_only = stack.evaluate(&base, 100).expect("bevel only eval");
        assert!(bevel_only.faces.len() < out.faces.len());
        assert!(bevel_only.faces.len() > base.faces.len());
    }

    #[test]
    fn array_curve_symmetrize_modifiers_garment_and_new_sculpt_brushes_work() {
        use crate::core::deform::{deform_sculpt, screw_profile, SculptMode};
        use crate::core::invariants::MeshInvariants;
        use crate::core::primitives::make_garment_panel;

        let base = make_box(0.3, 0.3, 0.6, 1);
        let mut stack = ModifierStack::new();
        stack.push(
            "arr",
            ModifierKind::Array {
                count: 2,
                step: [0.5, 0.0, 0.0],
                union_all: false,
            },
        );
        stack.push(
            "sym",
            ModifierKind::Symmetrize {
                axis: MirrorAxis::X,
                positive_to_negative: true,
            },
        );
        stack.push(
            "curve",
            ModifierKind::Curve {
                path: vec![[0.0, 0.0, 0.0], [0.0, 0.1, 0.5], [0.2, 0.15, 1.0]],
                axis: 'z',
            },
        );
        let out = stack.evaluate(&base, 200).expect("extended stack eval");
        assert!(out.faces.len() >= base.faces.len());

        let clay = deform_sculpt(&base, SculptMode::ClayStrips, Vec3::new(0.0, 0.0, 0.3), 0.35, 0.04, Vec3::ZERO, 0, 10).unwrap();
        let layer = deform_sculpt(&base, SculptMode::Layer, Vec3::new(0.0, 0.0, 0.3), 0.35, 0.03, Vec3::ZERO, 0, 11).unwrap();
        let fold = deform_sculpt(&base, SculptMode::ClothFold, Vec3::new(0.0, 0.0, 0.3), 0.35, 0.02, Vec3::Z, 0, 12).unwrap();
        let scrape = deform_sculpt(&base, SculptMode::MultiplaneScrape, Vec3::new(0.0, 0.0, 0.3), 0.35, 0.5, Vec3::X, 0, 13).unwrap();
        assert_eq!(clay.verts.len(), base.verts.len());
        assert_eq!(layer.verts.len(), base.verts.len());
        assert_eq!(fold.verts.len(), base.verts.len());
        assert_eq!(scrape.verts.len(), base.verts.len());

        let garment = make_garment_panel(0.8, 0.6, 0.015, 0.04, 4, 0.02, 50).expect("garment panel");
        let g_inv = MeshInvariants::compute(&garment);
        assert!(g_inv.watertight && g_inv.non_manifold_edges == 0, "garment panel must be watertight: {:?}", g_inv);

        let helix = screw_profile(&[(0.2, 0.0), (0.3, 0.0), (0.3, 0.08), (0.2, 0.08)], 16, 1.0, 0.3, 60).expect("screw profile");
        let h_inv = MeshInvariants::compute(&helix);
        assert!(h_inv.faces > 20 && h_inv.verts > 20);
    }

    #[test]
    fn extended_modifiers_screw_cast_smooth_triangulate_wave_hook_displace_edgesplit() {
        use crate::core::model::primitives::make_box;
        let base = make_box(2.0, 2.0, 2.0, 1);

        // Screw around Z by 360deg advancing 2 in Z: height grows, verts multiply.
        let mut stack = ModifierStack::new();
        stack.push("screw", ModifierKind::Screw {
            axis: 'z', angle_deg: 360.0, steps: 8, screw_offset: 2.0, merge_vertices: false,
        });
        let screwed = stack.evaluate(&base, 10).unwrap();
        assert!(screwed.verts.len() > base.verts.len() * 4);
        let z_span = screwed.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max)
            - screwed.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
        assert!(z_span > 3.5, "screw advance should extend Z span to ~4, got {z_span}");

        // Cast factor 1 onto sphere radius 5: every vertex lands near radius 5 from centroid (origin).
        let mut cast_stack = ModifierStack::new();
        cast_stack.push("cast", ModifierKind::Cast { factor: 1.0, radius: 5.0, use_x: true, use_y: true, use_z: true });
        let cast = cast_stack.evaluate(&base, 10).unwrap();
        for v in &cast.verts {
            assert!((v.len() - 5.0).abs() < 1e-6, "cast vertex radius {}", v.len());
        }

        // Smooth reduces a spiked vertex height; CorrectiveSmooth keeps some original.
        let mut spiked = base.clone();
        spiked.verts[0].z += 1.0;
        let mut smooth_stack = ModifierStack::new();
        smooth_stack.push("smooth", ModifierKind::Smooth { factor: 1.0, iterations: 3 });
        let smoothed = smooth_stack.evaluate(&spiked, 10).unwrap();
        assert!(smoothed.verts[0].z < spiked.verts[0].z);
        let mut corr_stack = ModifierStack::new();
        corr_stack.push("corr", ModifierKind::CorrectiveSmooth { factor: 0.25, iterations: 3 });
        let corrected = corr_stack.evaluate(&spiked, 10).unwrap();
        assert!(corrected.verts[0].z > smoothed.verts[0].z, "corrective keeps more original shape");

        // Triangulate: all faces have 3 verts.
        let mut tri_stack = ModifierStack::new();
        tri_stack.push("tri", ModifierKind::Triangulate);
        let tris = tri_stack.evaluate(&base, 10).unwrap();
        assert!(tris.faces.iter().all(|f| f.verts.len() == 3));
        assert!(tris.faces.len() > base.faces.len());

        // Wave displaces Z by a sine of XY distance.
        let mut wave_stack = ModifierStack::new();
        wave_stack.push("wave", ModifierKind::Wave { height: 0.5, width: 2.0, speed: 0.0, time_offset: 0.0, center: [0.0, 0.0] });
        let waved = wave_stack.evaluate(&base, 10).unwrap();
        assert!(waved.verts.iter().zip(base.verts.iter()).any(|(a, b)| (a.z - b.z).abs() > 1e-3));

        // Hook pulls center region toward +X.
        let mut hook_stack = ModifierStack::new();
        hook_stack.push("hook", ModifierKind::Hook { center: [0.0, 0.0, 1.0], falloff_radius: 3.0, translation: [0.5, 0.0, 0.0] });
        let hooked = hook_stack.evaluate(&base, 10).unwrap();
        assert!(hooked.verts.iter().zip(base.verts.iter()).all(|(a, b)| a.x >= b.x - 1e-9));
        assert!(hooked.verts.iter().zip(base.verts.iter()).any(|(a, b)| a.x > b.x + 0.05));

        // Displace along normals moves at least some vertices.
        let mut disp_stack = ModifierStack::new();
        disp_stack.push("disp", ModifierKind::Displace { strength: 0.4, mid_level: 0.5, direction: "normal".into() });
        let displaced = disp_stack.evaluate(&base, 10).unwrap();
        assert!(displaced.verts.iter().zip(base.verts.iter()).any(|(a, b)| (a.x - b.x).abs() > 1e-3 || (a.y - b.y).abs() > 1e-3 || (a.z - b.z).abs() > 1e-3));

        // EdgeSplit at 10 degrees splits box corners (90deg edges): more verts than base.
        let mut split_stack = ModifierStack::new();
        split_stack.push("split", ModifierKind::EdgeSplit { split_angle_deg: 10.0 });
        let split = split_stack.evaluate(&base, 10).unwrap();
        assert!(split.verts.len() > base.verts.len(), "sharp box edges must split verts: {} vs {}", split.verts.len(), base.verts.len());
        // At 120 degrees nothing splits (dihedral 90 <= 120 -> welded; verts may merge
        // the box's per-face duplicates, so compare against the split result instead).
        let mut nosplit_stack = ModifierStack::new();
        nosplit_stack.push("nosplit", ModifierKind::EdgeSplit { split_angle_deg: 120.0 });
        let nosplit = nosplit_stack.evaluate(&base, 10).unwrap();
        assert!(split.verts.len() > nosplit.verts.len(), "sharp split {} vs welded {}", split.verts.len(), nosplit.verts.len());
    }

    #[test]
    fn boolean_shrinkwrap_wireframe_decimate_remesh_weightednormal() {
        use crate::core::model::primitives::{make_box, make_sphere};

        // Boolean union of two overlapping boxes.
        let a = make_box(2.0, 2.0, 2.0, 1);
        let mut b = make_box(2.0, 2.0, 2.0, 2);
        for v in b.verts.iter_mut() {
            v.x += 1.0;
        }
        let mut bool_stack = ModifierStack::new();
        bool_stack.push("bool", ModifierKind::Boolean { other: Box::new(b.clone()), op: "union".into() });
        let united = bool_stack.evaluate(&a, 10).unwrap();
        assert!(!united.faces.is_empty());
        let max_x = united.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_x > 1.5, "union must extend to second box: max_x={max_x}");

        // Shrinkwrap: small box verts projected onto a big sphere surface (offset 0.1).
        let sphere = make_sphere(3.0, 24, 12, 5);
        let small = make_box(1.0, 1.0, 1.0, 1);
        let mut wrap_stack = ModifierStack::new();
        wrap_stack.push("wrap", ModifierKind::Shrinkwrap { target: Box::new(sphere.clone()), offset: 0.1 });
        let wrapped = wrap_stack.evaluate(&small, 10).unwrap();
        for v in &wrapped.verts {
            let r = v.len();
            assert!((r - 3.1).abs() < 0.3, "wrapped vert radius {r} should sit near sphere+offset");
        }

        // Wireframe: beams replace the surface (more verts/faces than base box).
        let mut wire_stack = ModifierStack::new();
        wire_stack.push("wire", ModifierKind::Wireframe { thickness: 0.1, offset: 0.0 });
        let wired = wire_stack.evaluate(&a, 10).unwrap();
        assert!(wired.verts.len() > a.verts.len() * 4);
        assert!(wired.faces.len() > a.faces.len());

        // Decimate ratio 0.25 reduces vertex count on a subdivided sphere-ish box.
        let dense = make_sphere(1.0, 24, 12, 1);
        let mut dec_stack = ModifierStack::new();
        dec_stack.push("dec", ModifierKind::Decimate { ratio: 0.25 });
        let decimated = dec_stack.evaluate(&dense, 10).unwrap();
        assert!(decimated.verts.len() < dense.verts.len(), "{} vs {}", decimated.verts.len(), dense.verts.len());
        assert!(!decimated.faces.is_empty());

        // Remesh voxel produces a watertight-ish finer mesh from a coarse box.
        let mut remesh_stack = ModifierStack::new();
        remesh_stack.push("remesh", ModifierKind::Remesh { voxel_size: 0.3 });
        let remeshed = remesh_stack.evaluate(&a, 10).unwrap();
        assert!(remeshed.verts.len() > a.verts.len());
        assert!(!remeshed.faces.is_empty());

        // WeightedNormal sets the flag only when weight > 0.
        let mut wn_stack = ModifierStack::new();
        wn_stack.push("wn", ModifierKind::WeightedNormal { weight: 1.0 });
        let wn = wn_stack.evaluate(&a, 10).unwrap();
        assert!(wn.weighted_normals);
    }

    #[test]
    fn build_explode_warp_uvproject_shapekey_datatransfer_skin() {
        use crate::core::model::primitives::{make_box, make_sphere};
        let base = make_box(2.0, 2.0, 2.0, 1);

        // Build scales from centroid.
        let mut build_stack = ModifierStack::new();
        build_stack.push("build", ModifierKind::Build { factor: 0.5 });
        let built = build_stack.evaluate(&base, 10).unwrap();
        let built_span = built.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max)
            - built.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        assert!((built_span - 1.0).abs() < 1e-9, "scaled span {built_span}");

        // Explode duplicates verts per face and moves faces apart.
        let mut explode_stack = ModifierStack::new();
        explode_stack.push("explode", ModifierKind::Explode { factor: 1.0 });
        let exploded = explode_stack.evaluate(&base, 10).unwrap();
        assert!(exploded.verts.len() > base.verts.len());
        assert_eq!(exploded.faces.len(), base.faces.len());

        // Warp rotates around Z through origin by 90deg: (1,0,0) -> (0,1,0) at center weight.
        let mut warp_stack = ModifierStack::new();
        warp_stack.push("warp", ModifierKind::Warp {
            center: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0], angle_deg: 90.0, falloff_radius: 10.0,
        });
        let probe = make_box(2.0, 2.0, 2.0, 1);
        let warped = warp_stack.evaluate(&probe, 10).unwrap();
        // A corner originally at +X extreme should now have its extreme on +Y instead.
        let max_x_warped = warped.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        let max_y_warped = warped.verts.iter().map(|v| v.y).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_y_warped > 0.9, "warped max_y={max_y_warped}");
        let _ = max_x_warped;
        assert!(
            warped.verts.iter().zip(probe.verts.iter()).any(|(a, b)| (a.x - b.x).abs() > 0.5 || (a.y - b.y).abs() > 0.5),
            "warp must move corner verts substantially"
        );

        // UVProject uses XY coordinates.
        let mut uv_stack = ModifierStack::new();
        uv_stack.push("uv", ModifierKind::UVProject { scale: 0.5, offset: [1.0, 2.0] });
        let uvp = uv_stack.evaluate(&base, 10).unwrap();
        assert!(uvp.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
        let first_uv = uvp.faces[0].uvs[0];
        assert!(first_uv[0].abs() <= 1.5 + 1e-6 && first_uv[1] >= 1.5);

        // ShapeKey blends toward target (doubled box).
        let target = make_box(4.0, 4.0, 4.0, 1);
        assert_eq!(target.verts.len(), base.verts.len());
        let mut shape_stack = ModifierStack::new();
        shape_stack.push("shape", ModifierKind::ShapeKey { target: Box::new(target.clone()), factor: 0.5 });
        let shaped = shape_stack.evaluate(&base, 10).unwrap();
        let mid_span = shaped.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max)
            - shaped.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        assert!((mid_span - 3.0).abs() < 1e-6, "half-blend span {mid_span}");
        let bad_shape = {
            let mut s = ModifierStack::new();
            s.push("shape", ModifierKind::ShapeKey { target: Box::new(make_sphere(1.0, 8, 6, 1)), factor: 0.5 });
            s
        };
        assert!(bad_shape.evaluate(&base, 10).is_err());

        // DataTransfer copies nearest source face colors.
        let mut source = make_box(4.0, 4.0, 4.0, 1);
        for f in &mut source.faces {
            f.colors = vec![[1.0, 0.0, 0.0, 1.0]; f.verts.len()];
        }
        let mut dt_stack = ModifierStack::new();
        dt_stack.push("dt", ModifierKind::DataTransfer { source: Box::new(source) });
        let transferred = dt_stack.evaluate(&base, 10).unwrap();
        assert!(transferred.faces.iter().all(|f| f.colors.first() == Some(&[1.0, 0.0, 0.0, 1.0])));

        // Skin grows beams + joint spheres beyond the base mesh.
        let mut skin_stack = ModifierStack::new();
        skin_stack.push("skin", ModifierKind::Skin { radius: 0.2 });
        let skinned = skin_stack.evaluate(&base, 10).unwrap();
        assert!(skinned.verts.len() > base.verts.len() * 4);
        assert!(!skinned.faces.is_empty());
    }

    #[test]
    fn meshcache_uvwarp_weightvg_mask_and_multires_work() {
        use crate::core::model::primitives::make_box;
        let base = make_box(2.0, 2.0, 2.0, 1);

        // MeshCache JSON: two frames, frame 1 doubles X.
        let dir = std::env::temp_dir();
        let path = dir.join(format!("aetheria_meshcache_test_{}.json", std::process::id()));
        let frame0: Vec<[f64; 3]> = base.verts.iter().map(|v| [v.x, v.y, v.z]).collect();
        let frame1: Vec<[f64; 3]> = base.verts.iter().map(|v| [v.x * 2.0, v.y, v.z]).collect();
        std::fs::write(&path, serde_json::json!({"frames": [frame0, frame1]}).to_string()).unwrap();
        let mut cache_stack = ModifierStack::new();
        cache_stack.push("cache", ModifierKind::MeshCache { path: path.to_string_lossy().into_owned(), frame: 1 });
        let cached = cache_stack.evaluate(&base, 10).unwrap();
        let span = cached.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max)
            - cached.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        assert!((span - 4.0).abs() < 1e-9, "cached frame span {span}");
        let mut bad_cache = ModifierStack::new();
        bad_cache.push("cache", ModifierKind::MeshCache { path: path.to_string_lossy().into_owned(), frame: 9 });
        assert!(bad_cache.evaluate(&base, 10).is_err());
        std::fs::remove_file(&path).ok();

        // UVWarp copies nearest source UVs (source box with constant UV 0.25/0.75).
        let mut source = make_box(2.0, 2.0, 2.0, 1);
        for f in &mut source.faces {
            f.uvs = vec![[0.25, 0.75]; f.verts.len()];
        }
        let mut warp_stack = ModifierStack::new();
        warp_stack.push("uvwarp", ModifierKind::UVWarp { object: Box::new(source) });
        let warped = warp_stack.evaluate(&base, 10).unwrap();
        assert!(warped.faces.iter().all(|f| f.uvs.iter().all(|uv| *uv == [0.25, 0.75])));

        // WeightVGProximity: center weight 1 at origin, 0 far away.
        let mut vg_stack = ModifierStack::new();
        vg_stack.push("vg", ModifierKind::WeightVGProximity { center: [1.0, 1.0, 1.0], falloff_radius: 2.0 });
        let weighted = vg_stack.evaluate(&base, 10).unwrap();
        let near = weighted.faces.iter().find(|f| f.colors.iter().any(|c| c[0] > 0.9));
        assert!(near.is_some(), "corner at center must carry full weight");

        // Mask drops faces whose centroid is inside the sphere (invert=false).
        let mut mask_stack = ModifierStack::new();
        mask_stack.push("mask", ModifierKind::Mask { center: [0.0, 0.0, 1.0], falloff_radius: 1.5, invert: false });
        let masked = mask_stack.evaluate(&base, 10).unwrap();
        assert!(masked.faces.len() < base.faces.len(), "top face region masked out: {} vs {}", masked.faces.len(), base.faces.len());

        // Multires subdivides.
        let mut mr_stack = ModifierStack::new();
        mr_stack.push("mr", ModifierKind::Multires { levels: 1, strength: 1.0, apply_displacements: true });
        let subdivided = mr_stack.evaluate(&base, 10).unwrap();
        assert!(subdivided.verts.len() > base.verts.len());
    }

    #[test]
    fn multires_layers_surface_and_normal_edit_work() {
        let base = make_box(2.0, 2.0, 2.0, 1);

        // Multires without layers = plain subdiv (legacy behavior preserved).
        let plain_stack = {
            let mut s = ModifierStack::new();
            s.push("mr", ModifierKind::Multires { levels: 1, strength: 1.0, apply_displacements: true });
            s
        };
        let plain = plain_stack.evaluate(&base, 10).unwrap();

        // With a level-1 layer displacing +Z by 0.5 (strength 1), every
        // subdivided vertex moves exactly +0.5 in Z vs plain subdiv.
        let layer = vec![Vec3::new(0.0, 0.0, 0.5); plain.verts.len()];
        let mut evaluated = EvaluatedMesh::from_mesh(base.clone());
        evaluated.set_multires_layer(1, layer);
        let displaced = plain_stack.evaluate_evaluated(evaluated, 10).unwrap();
        assert_eq!(displaced.mesh.verts.len(), plain.verts.len());
        for (a, b) in displaced.mesh.verts.iter().zip(plain.verts.iter()) {
            assert!((a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9 && (a.z - b.z - 0.5).abs() < 1e-9, "layer delta: {a:?} vs {b:?}");
        }
        assert_eq!(displaced.multires_layers.len(), 1, "layer survives its own Multires step");

        // Strength scales the displacement.
        let half_stack = {
            let mut s = ModifierStack::new();
            s.push("mr", ModifierKind::Multires { levels: 1, strength: 0.5, apply_displacements: true });
            s
        };
        let mut evaluated2 = EvaluatedMesh::from_mesh(base.clone());
        evaluated2.set_multires_layer(1, vec![Vec3::new(0.0, 0.0, 0.5); plain.verts.len()]);
        let halved = half_stack.evaluate_evaluated(evaluated2, 10).unwrap();
        for (a, b) in halved.mesh.verts.iter().zip(plain.verts.iter()) {
            assert!((a.z - b.z - 0.25).abs() < 1e-9, "half-strength delta: {a:?} vs {b:?}");
        }

        // Mismatched layer length is an explicit [CHECK] error.
        let mut bad = EvaluatedMesh::from_mesh(base.clone());
        bad.set_multires_layer(1, vec![Vec3::ZERO; 3]);
        assert!(plain_stack
            .evaluate_evaluated(bad, 10)
            .unwrap_err()
            .contains("[CHECK] Multires displacement layer"));

        // apply_displacements=false ignores layers entirely.
        let off_stack = {
            let mut s = ModifierStack::new();
            s.push("mr", ModifierKind::Multires { levels: 1, strength: 1.0, apply_displacements: false });
            s
        };
        let mut evaluated3 = EvaluatedMesh::from_mesh(base.clone());
        evaluated3.set_multires_layer(1, vec![Vec3::new(0.0, 0.0, 9.0); plain.verts.len()]);
        let ignored = off_stack.evaluate_evaluated(evaluated3, 10).unwrap();
        assert_eq!(ignored.mesh.verts, plain.verts);

        // NormalEdit radial: corner normals point outward from center; positions unchanged.
        let radial_stack = {
            let mut s = ModifierStack::new();
            s.push("ne", ModifierKind::NormalEdit { mode: "radial".into(), center: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0] });
            s
        };
        let edited = radial_stack
            .evaluate_evaluated(EvaluatedMesh::from_mesh(base.clone()), 10)
            .unwrap();
        assert_eq!(edited.mesh.verts, base.verts);
        let total_corners = edited.total_corners();
        let normals = edited.corner_custom_normals.expect("radial normals stored");
        assert_eq!(normals.len(), total_corners);
        let mut corner = 0usize;
        for face in &base.faces {
            for &vi in &face.verts {
                let p = base.verts[vi];
                let expected = p * (1.0 / p.len());
                let got = normals[corner];
                assert!((got - expected).len() < 1e-9, "corner {corner} radial normal {got:?} vs {expected:?}");
                corner += 1;
            }
        }

        // NormalEdit flatten: every corner normal equals the axis.
        let flat_stack = {
            let mut s = ModifierStack::new();
            s.push("ne", ModifierKind::NormalEdit { mode: "flatten".into(), center: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0] });
            s
        };
        let flattened = flat_stack
            .evaluate_evaluated(EvaluatedMesh::from_mesh(base.clone()), 10)
            .unwrap();
        assert!(flattened
            .corner_custom_normals
            .unwrap()
            .iter()
            .all(|n| (*n - Vec3::Z).len() < 1e-12));

        // NormalEdit unknown mode errors explicitly.
        let bad_stack = {
            let mut s = ModifierStack::new();
            s.push("ne", ModifierKind::NormalEdit { mode: "bogus".into(), center: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0] });
            s
        };
        assert!(bad_stack
            .evaluate_evaluated(EvaluatedMesh::from_mesh(base.clone()), 10)
            .unwrap_err()
            .contains("[CHECK] NormalEdit"));

        // Surface: base box (±1) onto target box (±2), factor 1 lands every
        // vertex on the target surface; factor 0.5 lands halfway.
        let target = make_box(4.0, 4.0, 4.0, 1);
        let surface_stack = {
            let mut s = ModifierStack::new();
            s.push("surf", ModifierKind::Surface { target: Box::new(target.clone()), offset: 0.0, factor: 1.0 });
            s
        };
        let surfaced = surface_stack.evaluate(&base, 10).unwrap();
        for v in &surfaced.verts {
            let m = v.x.abs().max(v.y.abs()).max(v.z.abs());
            assert!((m - 2.0).abs() < 1e-6, "surfaced vertex on target box: {v:?}");
        }
        let half_stack2 = {
            let mut s = ModifierStack::new();
            s.push("surf", ModifierKind::Surface { target: Box::new(target), offset: 0.0, factor: 0.5 });
            s
        };
        let halfway = half_stack2.evaluate(&base, 10).unwrap();
        for (a, b) in halfway.verts.iter().zip(base.verts.iter()) {
            let m = a.x.abs().max(a.y.abs()).max(a.z.abs());
            assert!((m - 1.5).abs() < 1e-6, "halfway vertex {a:?} (base {b:?})");
        }
    }
}
