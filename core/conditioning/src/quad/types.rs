//! Quadrify options/report types and candidate-edge layout.
use crate::math::Vec2;

pub(crate) const NONE: usize = usize::MAX;

#[inline]
pub(crate) fn uv_dist_sq(a: Vec2, b: Vec2) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

/// Configurable quality thresholds for triangle-to-quad pairing & field-aligned retopology.
#[derive(Debug, Clone, Copy)]
pub struct QuadOptions {
    /// Maximum dihedral normal deviation across the merged diagonal edge (degrees, default `30.0`).
    pub max_angle_deg: f64,
    /// Minimum allowed interior quad corner angle (degrees, default `25.0`).
    pub min_corner_deg: f64,
    /// Maximum allowed interior quad corner angle (degrees, default `155.0`).
    pub max_corner_deg: f64,
    /// When `true` and the mesh has UVs, never merge across a UV chart seam (default `true`).
    pub preserve_uvs: bool,
    /// When `true`, compute a crease-locked 4-RoSy principal-curvature cross-field and run
    /// field-aligned edge flips + BVH-projected tangential relaxation before quad matching.
    pub retopo: bool,
    /// When `true`, perform one surface-projected midpoint quad split so every residual triangle
    /// becomes 3 quads and every quad becomes 4 quads (`100%` all-quad manifold output).
    pub all_quads: bool,
}

impl Default for QuadOptions {
    fn default() -> Self {
        Self {
            max_angle_deg: 30.0,
            min_corner_deg: 25.0,
            max_corner_deg: 155.0,
            preserve_uvs: true,
            retopo: false,
            all_quads: false,
        }
    }
}

/// A merged quadrilateral face derived from two adjacent manifold triangles.
#[derive(Debug, Clone)]
pub struct QuadFace {
    /// 4 vertex indices in consistent CCW winding order `[v0, v1, v2, v3]`.
    pub verts: [usize; 4],
    /// Source triangle indices `[t0, t1]` in `mesh.tris` that formed this quad.
    pub src_tris: [usize; 2],
    /// Source `(tri_idx, corner_in_tri)` for each of the 4 quad corners, enabling exact UV export.
    pub uv_corners: [(usize, u8); 4],
    /// Optional preserved material index (shared by both source triangles).
    pub mat: Option<u16>,
    /// Optional preserved part index (shared by both source triangles).
    pub part: Option<u16>,
}

/// Result and topology quality telemetry of `quadrify_mesh`.
#[derive(Debug, Clone)]
pub struct QuadReport {
    /// Merged convex quadrilateral faces.
    pub quads: Vec<QuadFace>,
    /// Residual unpaired triangle indices into `mesh.tris`.
    pub residual_tris: Vec<usize>,
    /// Total source triangle count (`2 * quads.len() + residual_tris.len()`).
    pub source_tris: usize,
    /// Fraction of source triangles merged into quads (`2 * quads / source_tris`, in `[0, 1]`).
    pub quad_tri_ratio: f64,
    /// Fraction of output polygonal faces that are quads (`quads / (quads + residual_tris)`).
    pub quad_face_ratio: f64,
    /// Mean corner angle deviation from `90°` across all quad corners (degrees).
    pub mean_angle_dev_deg: f64,
    /// Percentage (`0..100`) of quad corners outside `[30°, 150°]` (Kiln `AngOut%` metric).
    pub angle_outliers_pct: f64,
    /// Mean dihedral bend angle across merged internal diagonals (degrees).
    pub mean_dihedral_deg: f64,
    /// Non-manifold edge count on the resulting mixed quad/triangle mesh.
    pub non_manifold_edges: usize,
}

impl QuadReport {
    /// Total polygonal faces (`quads.len() + residual_tris.len()`).
    #[inline]
    pub fn total_faces(&self) -> usize {
        self.quads.len() + self.residual_tris.len()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CandidateEdge {
    pub(crate) t0: usize,
    pub(crate) t1: usize,
    pub(crate) weight: f64,
    pub(crate) quad: QuadFace,
    pub(crate) corner_angles_deg: [f64; 4],
    pub(crate) dihedral_deg: f64,
}
