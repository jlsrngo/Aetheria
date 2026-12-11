//! STEP B-Rep lifting work types (triangles, regions, edges, loops).
use crate::analytic::SurfaceRef;
use crate::math::Vec3;

/// Metadata returned when emitting one `MANIFOLD_SOLID_BREP` solid into STEP.
pub(crate) struct StepSolidInfo {
    pub msb_id: usize,
    /// `(advanced_face_entity_id, mesh_mat_id)` for every emitted `ADVANCED_FACE`.
    pub face_mats: Vec<(usize, u16)>,
}

/// Work triangle extracted from `PolyMesh`, carrying validated canonical surface assignment.
pub(crate) struct WorkTri {
    pub(crate) v: [usize; 3],
    pub(crate) surf: Option<SurfaceRef>,
    pub(crate) mat_id: u16,
}

/// Connected component of triangles sharing one canonical analytic surface (or one untagged facet).
pub(crate) struct BRepRegion {
    pub(crate) surf: Option<SurfaceRef>,
    pub(crate) tris: Vec<usize>,
}

/// Directed maximal boundary chain along a region's perimeter.
#[derive(Clone)]
pub(crate) struct DirChain {
    /// Vertex indices `[v_0, v_1, ..., v_m]`. Closed loops have `v_m == v_0` and `is_closed == true`.
    pub(crate) verts: Vec<usize>,
    pub(crate) is_closed: bool,
    pub(crate) reg_left: usize,
    pub(crate) reg_right: usize,
}

/// Deduplicated undirected B-Rep edge linking two regions.
pub(crate) struct BRepEdge {
    /// Canonical vertex polyline `[v_0, ..., v_m]` (start -> end).
    pub(crate) verts: Vec<usize>,
    pub(crate) is_closed: bool,
    pub(crate) reg_a: usize,
    pub(crate) reg_b: usize,
    pub(crate) step_edge_curve_id: usize,
}

/// Closed sequence of oriented B-Rep edge indices forming one face bound.
pub(crate) struct BRepLoop {
    /// `(edge_idx, same_sense_vs_canonical_edge)`
    pub(crate) edges: Vec<(usize, bool)>,
    /// Representative polyline of snapped/mesh vertices for outer-vs-hole area classification.
    pub(crate) sample_pts: Vec<Vec3>,
}
