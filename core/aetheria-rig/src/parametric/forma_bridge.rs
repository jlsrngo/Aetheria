//! Native Forma Geometry Kernel Bridge (`core/aetheria-rig/src/parametric/forma_bridge.rs`).
//!
//! Integrates `forma_core` (GPL-3.0-or-later, wrong-nebula/forma) directly into Aetheria's
//! native Geometry Toolkit without external CLI, Blender, or MCP runtime dependencies:
//! - Y-up (`MeshData`) <-> Z-up (`PolyMesh`) lossless bridge
//! - CSG booleans (`boolean_union`, `boolean_difference`, `boolean_intersect`)
//! - Polyhedral `bevel_edges`, `shell_solid`, `extrude_faces`, `inset_faces`, `subsurf_catmull_clark`
//! - Semantic `FaceSelector` / `EdgeSelector`
//! - Spatial clearance & contact classification
//! - Transactional `FormaSceneSession` with copy-on-write rollback
//! - Exact manifold/watertight `MeshInvariants` verification

use crate::mesh::{MeshData, Vertex};
use crate::parametric::generator::MAX_GENERATED_TRIS;
use forma_core::boolean::{boolean_op, BoolOp};
use forma_core::export::write_glb_bytes;
use forma_core::invariants::MeshInvariants;
use forma_core::math::Vec3 as FVec3;
use forma_core::mesh::PolyMesh;
use forma_core::ops::{
    array_linear_bounded, bevel_edges_with_warning, extrude_faces, inset_faces,
    mirror_mesh as forma_ops_mirror_mesh, shell_solid, subsurf_catmull_clark_creased,
};
use forma_core::scene::{Scene, SceneTransaction};
use forma_core::selector::{EdgeSelector, FaceSelector};
use forma_core::spatial::{clearance, classify_contact, ClearanceReport, ContactKind};

#[inline]
pub fn y_up_to_z_up(p: [f32; 3]) -> FVec3 {
    FVec3::new(p[0] as f64, (-p[2]) as f64, p[1] as f64)
}

#[inline]
pub fn z_up_to_y_up(v: FVec3) -> [f32; 3] {
    [v.x as f32, v.z as f32, (-v.y) as f32]
}

/// Converts an Aetheria Y-up `MeshData` into a welded, outward-wound Forma Z-up `PolyMesh`.
pub fn mesh_data_to_poly_mesh(mesh: &MeshData) -> PolyMesh {
    let mut poly = PolyMesh::new();
    for v in &mesh.vertices {
        poly.add_vert(y_up_to_z_up(v.pos));
    }
    for tri in mesh.indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        if i0 < poly.verts.len()
            && i1 < poly.verts.len()
            && i2 < poly.verts.len()
            && i0 != i1
            && i1 != i2
            && i0 != i2
        {
            poly.add_face([i0, i1, i2].as_slice(), 1, None);
        }
    }
    poly.weld_and_clean(1e-6);
    poly.ensure_outward_winding();
    poly
}

/// Converts a Forma Z-up `PolyMesh` into an Aetheria Y-up `MeshData` with smooth normals.
pub fn poly_mesh_to_mesh_data(poly: &PolyMesh) -> MeshData {
    let corner_normals = poly.compute_corner_normals();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (fi, face) in poly.faces.iter().enumerate() {
        let tris = poly.triangulate_face_corners(fi);
        if tris.is_empty() {
            continue;
        }
        let base_idx = vertices.len() as u32;
        let fnorm = poly.face_normal(fi);
        for (ci, &vi) in face.verts.iter().enumerate() {
            let pos = z_up_to_y_up(poly.verts[vi]);
            let n_raw = corner_normals
                .get(fi)
                .and_then(|cn| cn.get(ci))
                .copied()
                .unwrap_or(fnorm);
            let n = z_up_to_y_up(n_raw.normalized());
            let uv = face
                .uvs
                .get(ci)
                .copied()
                .map(|[u, v]| [u as f32, v as f32])
                .unwrap_or([0.0, 0.0]);
            vertices.push(Vertex {
                pos,
                normal: n,
                smooth_normal: n,
                uv,
            });
        }
        for [c0, c1, c2] in tris {
            indices.push(base_idx + c0 as u32);
            indices.push(base_idx + c1 as u32);
            indices.push(base_idx + c2 as u32);
        }
    }
    let mut out = MeshData { vertices, indices };
    out.compute_welded_smooth_normals();
    out
}

pub fn forma_boolean(a: &MeshData, b: &MeshData, op: BoolOp) -> Result<MeshData, String> {
    let pa = mesh_data_to_poly_mesh(a);
    let pb = mesh_data_to_poly_mesh(b);
    let res = boolean_op(&pa, &pb, op, None, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_bevel(
    mesh: &MeshData,
    selector: &str,
    width: f64,
    segments: usize,
) -> Result<MeshData, String> {
    if !width.is_finite() || width <= 0.0 {
        return Err(format!("[PERIKSA] bevel width must be > 0 (got {width})"));
    }
    let sel = EdgeSelector::parse_simple(selector).map_err(|e| format!("[PERIKSA] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let (res, _warn) =
        bevel_edges_with_warning(&poly, &sel, width, segments.clamp(1, 8), 2)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_shell(mesh: &MeshData, thickness: f64, open_top: bool) -> Result<MeshData, String> {
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = shell_solid(&poly, thickness, open_top, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_extrude_faces(
    mesh: &MeshData,
    selector: &str,
    dist: f64,
) -> Result<MeshData, String> {
    if !dist.is_finite() || dist.abs() <= 1e-7 {
        return Err(format!("[PERIKSA] extrude dist must be non-zero finite (got {dist})"));
    }
    let sel = FaceSelector::parse_simple(selector).map_err(|e| format!("[PERIKSA] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = extrude_faces(&poly, &sel, dist, None, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_inset_faces(
    mesh: &MeshData,
    selector: &str,
    amount: f64,
    depth: f64,
) -> Result<MeshData, String> {
    let sel = FaceSelector::parse_simple(selector).map_err(|e| format!("[PERIKSA] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = inset_faces(&poly, &sel, amount, depth, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_subsurf_catmull_clark(
    mesh: &MeshData,
    levels: usize,
    crease_deg: Option<f64>,
) -> Result<MeshData, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Err("[PERIKSA] cannot subdivide empty mesh".to_string());
    }
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = subsurf_catmull_clark_creased(&poly, levels.clamp(1, 3), crease_deg, 2);
    Ok(poly_mesh_to_mesh_data(&res))
}

/// 3D grid repetition powered by `forma_core::ops::array_linear_bounded`
/// (with AABB disjoint fast-path and bounded face budget).
pub fn forma_repeat_grid(
    mesh: &MeshData,
    counts: [usize; 3],
    spacing: [f32; 3],
) -> Result<MeshData, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Err("[PERIKSA] repeat_grid requires non-empty mesh".to_string());
    }
    let nx = counts[0].clamp(1, 32);
    let ny = counts[1].clamp(1, 32);
    let nz = counts[2].clamp(1, 32);
    if !spacing.iter().all(|v| v.is_finite()) {
        return Err("[PERIKSA] repeat_grid spacing must be finite".to_string());
    }

    let mut poly = mesh_data_to_poly_mesh(mesh);
    let ox = -0.5 * (nx as f64 - 1.0) * spacing[0] as f64;
    let oz = -0.5 * (nz as f64 - 1.0) * spacing[2] as f64;
    // Aetheria Y-up (x, 0, z) -> Forma Z-up (x, -z, 0)
    poly.translate(FVec3::new(ox, -oz, 0.0));

    if nx > 1 {
        poly = array_linear_bounded(
            &poly,
            nx,
            FVec3::new(spacing[0] as f64, 0.0, 0.0),
            false,
            MAX_GENERATED_TRIS,
            2,
        )
        .map_err(|e| format!("[PERIKSA] {e}"))?;
    }
    if nz > 1 {
        poly = array_linear_bounded(
            &poly,
            nz,
            FVec3::new(0.0, -(spacing[2] as f64), 0.0),
            false,
            MAX_GENERATED_TRIS,
            2,
        )
        .map_err(|e| format!("[PERIKSA] {e}"))?;
    }
    if ny > 1 {
        poly = array_linear_bounded(
            &poly,
            ny,
            FVec3::new(0.0, 0.0, spacing[1] as f64),
            false,
            MAX_GENERATED_TRIS,
            2,
        )
        .map_err(|e| format!("[PERIKSA] {e}"))?;
    }
    Ok(poly_mesh_to_mesh_data(&poly))
}

/// Symmetry mirroring powered by `forma_core::ops::mirror_mesh` (handles negative-scale winding).
pub fn forma_mirror_mesh(
    mesh: &MeshData,
    mirror_x: bool,
    mirror_y: bool,
    mirror_z: bool,
) -> Result<MeshData, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Err("[PERIKSA] mirror_mesh requires non-empty mesh".to_string());
    }
    let mut acc = mesh_data_to_poly_mesh(mesh);
    // Aetheria X -> Forma X, Aetheria Y (up) -> Forma Z, Aetheria Z (depth) -> Forma Y
    for (enabled, axis) in [(mirror_x, 'x'), (mirror_y, 'z'), (mirror_z, 'y')] {
        if enabled {
            let mirrored = forma_ops_mirror_mesh(&acc, axis, false, 2)
                .map_err(|e| format!("[PERIKSA] {e}"))?;
            acc.append_mesh(&mirrored);
        }
    }
    Ok(poly_mesh_to_mesh_data(&acc))
}

pub fn forma_clearance(a: &MeshData, b: &MeshData) -> ClearanceReport {
    let pa = mesh_data_to_poly_mesh(a);
    let pb = mesh_data_to_poly_mesh(b);
    clearance(&pa, &pb)
}

pub fn forma_contact(a: &MeshData, b: &MeshData) -> (ContactKind, f64) {
    let pa = mesh_data_to_poly_mesh(a);
    let pb = mesh_data_to_poly_mesh(b);
    classify_contact(&pa, &pb, 0.01)
}

pub fn forma_check_invariants(mesh: &MeshData) -> MeshInvariants {
    let poly = mesh_data_to_poly_mesh(mesh);
    MeshInvariants::compute(&poly)
}

pub fn forma_mesh_to_glb(mesh: &MeshData) -> Result<Vec<u8>, String> {
    let poly = mesh_data_to_poly_mesh(mesh);
    write_glb_bytes(&poly, true).map_err(|e| format!("[PERIKSA] {e}"))
}

/// Transactional modeling session backed by `forma_core::Scene` with copy-on-write rollback.
pub struct FormaSceneSession {
    pub scene: Scene,
}

impl Default for FormaSceneSession {
    fn default() -> Self {
        Self::new()
    }
}

impl FormaSceneSession {
    pub fn new() -> Self {
        Self {
            scene: Scene::new(),
        }
    }

    pub fn insert_mesh(&mut self, name: &str, mesh: &MeshData) -> Result<MeshInvariants, String> {
        let poly = mesh_data_to_poly_mesh(mesh);
        self.scene
            .set_part(name, poly)
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn export_mesh(&self, name: &str) -> Result<MeshData, String> {
        let poly = self
            .scene
            .get_part(name)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(poly))
    }

    pub fn begin_transaction(&mut self) -> SceneTransaction {
        self.scene.begin_transaction()
    }

    pub fn commit_transaction(&mut self, tx: SceneTransaction) {
        self.scene.commit_transaction(tx);
    }

    pub fn abort_transaction(&mut self, tx: SceneTransaction) {
        self.scene.abort_transaction(tx);
    }

    /// Executes a fallible batch of operations inside a copy-on-write transaction,
    /// rolling back automatically if any step fails.
    pub fn run_transactional<F, T>(&mut self, f: F) -> Result<T, String>
    where
        F: FnOnce(&mut Scene) -> Result<T, String>,
    {
        let tx = self.scene.begin_transaction();
        match f(&mut self.scene) {
            Ok(v) => {
                self.scene.commit_transaction(tx);
                Ok(v)
            }
            Err(e) => {
                self.scene.abort_transaction(tx);
                Err(e)
            }
        }
    }

    pub fn apply_boolean_tx(
        &mut self,
        target: &str,
        tool: &str,
        op: BoolOp,
        keep_tool: bool,
    ) -> Result<MeshInvariants, String> {
        self.run_transactional(|scene| {
            scene
                .boolean_parts(target, tool, op, keep_tool)
                .map_err(|e| format!("[PERIKSA] {e}"))
        })
    }
}
