use crate::analytic::SurfaceRef;
use crate::math::Vec3;

pub(crate) struct StepSolidInfo {
    pub msb_id: usize,
    pub face_mats: Vec<(usize, u16)>,
}

pub(crate) struct WorkTri {
    pub(crate) v: [usize; 3],
    pub(crate) surf: Option<SurfaceRef>,
    pub(crate) mat_id: u16,
}

pub(crate) struct BRepRegion {
    pub(crate) surf: Option<SurfaceRef>,
    pub(crate) tris: Vec<usize>,
}

#[derive(Clone)]
pub(crate) struct DirChain {
    pub(crate) verts: Vec<usize>,
    pub(crate) is_closed: bool,
    pub(crate) reg_left: usize,
    pub(crate) reg_right: usize,
}

pub(crate) struct BRepEdge {
    pub(crate) verts: Vec<usize>,
    pub(crate) is_closed: bool,
    pub(crate) reg_a: usize,
    pub(crate) reg_b: usize,
    pub(crate) step_edge_curve_id: usize,
}

pub(crate) struct BRepLoop {
    pub(crate) edges: Vec<(usize, bool)>,
    pub(crate) sample_pts: Vec<Vec3>,
}
