use crate::math::Vec2;

pub(crate) const NONE: usize = usize::MAX;

#[inline]
pub(crate) fn uv_dist_sq(a: Vec2, b: Vec2) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

#[derive(Debug, Clone, Copy)]
pub struct QuadOptions {
    pub max_angle_deg: f64,
    pub min_corner_deg: f64,
    pub max_corner_deg: f64,
    pub preserve_uvs: bool,
    pub retopo: bool,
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

#[derive(Debug, Clone)]
pub struct QuadFace {
    pub verts: [usize; 4],
    pub src_tris: [usize; 2],
    pub uv_corners: [(usize, u8); 4],
    pub mat: Option<u16>,
    pub part: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct QuadReport {
    pub quads: Vec<QuadFace>,
    pub residual_tris: Vec<usize>,
    pub source_tris: usize,
    pub quad_tri_ratio: f64,
    pub quad_face_ratio: f64,
    pub mean_angle_dev_deg: f64,
    pub angle_outliers_pct: f64,
    pub mean_dihedral_deg: f64,
    pub non_manifold_edges: usize,
}

impl QuadReport {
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
