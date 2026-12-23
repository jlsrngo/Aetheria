use crate::core::attributes::GeometryAttributes;
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use crate::mesh::WeightedNormalMode;
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShrinkwrapMethod {
    #[default]
    NearestSurface,
    NearestVertex,
    Project,
    TargetProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShrinkwrapSnapMode {
    #[default]
    OnSurface,
    Inside,
    Outside,
    OutsideSurface,
    AboveSurface,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimpleDeformKind {
    Bend,
    Twist,
    Taper,
    Stretch,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecimateMode {
    #[default]
    Collapse,
    Unsubdivide,
    Dissolve,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookFalloff {
    None,
    #[default]
    Smooth,
    Sphere,
    Root,
    InverseSquare,
    Sharp,
    Linear,
    Constant,
    Cosine,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShrinkwrapCullFace {
    #[default]
    Off,
    Front,
    Back,
}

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
        #[serde(default)]
        creases: Vec<(usize, usize, f32)>,
        #[serde(default)]
        render_levels: Option<u8>,
        #[serde(default)]
        adaptive: bool,
        #[serde(default)]
        subdivision_type: crate::core::ops::SubsurfType,
        #[serde(default = "default_enabled")]
        use_limit_surface: bool,
        #[serde(default = "default_enabled")]
        use_creases: bool,
        #[serde(default)]
        boundary_smooth: crate::core::ops::SubsurfBoundarySmooth,
        #[serde(default)]
        uv_smooth: crate::core::ops::SubsurfUvSmooth,
        #[serde(default = "default_subsurf_quality")]
        quality: u8,
        #[serde(default)]
        vertex_creases: Vec<(usize, f32)>,
        #[serde(default = "default_one_f64")]
        dicing_rate: f64,
    },
    SubsurfLimit {
        levels: u8,
        #[serde(default)]
        crease_sharp: bool,
        #[serde(default = "default_enabled")]
        use_limit_surface: bool,
        #[serde(default)]
        creases: Vec<(usize, usize, f32)>,
        #[serde(default)]
        render_levels: Option<u8>,
        #[serde(default)]
        adaptive: bool,
    },
    Bevel {
        width: f64,
        #[serde(default = "default_bevel_segs")]
        segments: usize,
        #[serde(default = "default_bevel_selector")]
        selector: String,
        #[serde(default = "default_bevel_super_r")]
        super_r: f64,
        #[serde(default)]
        miter_outer: crate::core::ops::BevelMiter,
        #[serde(default)]
        miter_inner: crate::core::ops::BevelMiter,
        #[serde(default = "default_enabled")]
        clamp_overlap: bool,
        #[serde(default)]
        vertex_only: bool,
        #[serde(default = "default_bevel_amount_type")]
        amount_type: String,
        #[serde(default)]
        harden_normals: bool,
        #[serde(default)]
        loop_slide: bool,
        #[serde(default = "default_bevel_material")]
        material: i32,
        #[serde(default)]
        mark_sharp: bool,
        #[serde(default)]
        mark_seam: bool,
        #[serde(default)]
        spread: f64,
    },
    Solidify {
        thickness: f64,
        #[serde(default = "default_solidify_offset")]
        offset: f64,
        #[serde(default)]
        open_top: bool,
        #[serde(default)]
        even_thickness: bool,
        #[serde(default)]
        rim_crease: bool,
    },
    DeformSimple {
        kind: SimpleDeformKind,
        amount: f64,
        #[serde(default = "default_axis_char")]
        axis: char,
        #[serde(default)]
        origin: Option<[f64; 3]>,
        #[serde(default = "default_unit_limits")]
        limits: [f64; 2],
        #[serde(default)]
        lock_axes: [bool; 3],
        #[serde(default)]
        vgroup: Option<String>,
        #[serde(default)]
        amount_is_radians: bool,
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
        #[serde(default)]
        fit_length: Option<f64>,
        #[serde(default)]
        curve_points: Vec<[f64; 3]>,
        #[serde(default)]
        curve_closed: bool,
        #[serde(default)]
        relative_scale: Option<[f64; 3]>,
    },
    Lattice {
        corners: [[f64; 3]; 8],
        #[serde(default = "default_lattice_resolution")]
        resolution: [usize; 3],
        #[serde(default)]
        points: Vec<[f64; 3]>,
        #[serde(default)]
        interpolation: crate::core::lattice::LatticeInterpolation,
        #[serde(default = "default_one_f64")]
        strength: f64,
        #[serde(default)]
        vgroup: Option<String>,
    },
    Curve {
        path: Vec<[f64; 3]>,
        #[serde(default = "default_axis_char")]
        axis: char,
        #[serde(default)]
        axis_negative: bool,
        #[serde(default)]
        radii: Vec<f64>,
        #[serde(default)]
        tilts_deg: Vec<f64>,
        #[serde(default = "default_enabled")]
        stretch: bool,
    },
    Symmetrize {
        axis: MirrorAxis,
        #[serde(default = "default_enabled")]
        positive_to_negative: bool,
    },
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
    Smooth {
        #[serde(default = "default_half_f64")]
        factor: f64,
        #[serde(default = "default_smooth_iters")]
        iterations: usize,
    },
    SmoothBlender {
        #[serde(default = "default_half_f64")]
        factor: f64,
        #[serde(default = "default_smooth_iters")]
        iterations: usize,
    },
    CorrectiveSmooth {
        #[serde(default = "default_half_f64")]
        factor: f64,
        #[serde(default = "default_smooth_iters")]
        iterations: usize,
        #[serde(default = "default_one_f64")]
        scale: f64,
        #[serde(default)]
        length_weighted: bool,
        #[serde(default)]
        rest: Option<Box<PolyMesh>>,
    },
    LaplacianDeform {
        #[serde(default)]
        anchors: Vec<usize>,
        #[serde(default)]
        rest: Option<Box<PolyMesh>>,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    Triangulate,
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
    Hook {
        center: [f64; 3],
        falloff_radius: f64,
        translation: [f64; 3],
        #[serde(default)]
        falloff: HookFalloff,
        #[serde(default)]
        matrix: Option<[[f64; 4]; 4]>,
        #[serde(default)]
        vgroup: Option<String>,
    },
    Displace {
        #[serde(default = "default_one_f64")]
        strength: f64,
        #[serde(default = "default_half_f64")]
        mid_level: f64,
        #[serde(default = "default_displace_dir")]
        direction: String,
    },
    EdgeSplit {
        #[serde(default = "default_split_angle")]
        split_angle_deg: f64,
    },
    Boolean {
        other: Box<PolyMesh>,
        #[serde(default = "default_bool_op")]
        op: String,
        #[serde(default)]
        use_self: bool,
        #[serde(default = "default_bool_solver")]
        solver: String,
        #[serde(default)]
        collection: Vec<Box<PolyMesh>>,
        #[serde(default = "default_bool_material_mode")]
        material_mode: String,
        #[serde(default)]
        hole_tolerant: bool,
        #[serde(default = "default_bool_double_threshold")]
        double_threshold: f64,
    },
    Shrinkwrap {
        target: Box<PolyMesh>,
        #[serde(default)]
        offset: f64,
        #[serde(default)]
        method: ShrinkwrapMethod,
        #[serde(default)]
        snap_mode: ShrinkwrapSnapMode,
        #[serde(default)]
        project_axis: Option<[f64; 3]>,
        #[serde(default)]
        project_limit: f64,
        #[serde(default = "default_enabled")]
        allow_positive_direction: bool,
        #[serde(default)]
        allow_negative_direction: bool,
        #[serde(default)]
        aux_target: Option<Box<PolyMesh>>,
        #[serde(default)]
        cull_face: ShrinkwrapCullFace,
        #[serde(default)]
        subsurf_levels: u8,
        #[serde(default)]
        vgroup: Option<String>,
    },
    Wireframe {
        #[serde(default = "default_wire_thickness")]
        thickness: f64,
        #[serde(default)]
        offset: f64,
    },
    Decimate {
        #[serde(default = "default_one_f64")]
        ratio: f64,
        #[serde(default)]
        mode: DecimateMode,
    },
    Remesh {
        voxel_size: f64,
        #[serde(default)]
        mode: crate::core::remesh::RemeshMode,
        #[serde(default)]
        adaptivity: f64,
        #[serde(default)]
        smooth_iters: usize,
        #[serde(default)]
        octree_depth: u8,
    },
    WeightedNormal {
        #[serde(default = "default_one_f64")]
        weight: f64,
        #[serde(default)]
        mode: WeightedNormalMode,
        #[serde(default = "default_weighted_normal_thresh")]
        thresh: f64,
        #[serde(default)]
        keep_sharp: bool,
        #[serde(default)]
        vgroup: Option<String>,
        #[serde(default)]
        invert_vertex_group: bool,
    },
    Build {
        #[serde(default = "default_one_f64")]
        factor: f64,
    },
    Explode {
        #[serde(default = "default_one_f64")]
        factor: f64,
    },
    Warp {
        center: [f64; 3],
        axis: [f64; 3],
        angle_deg: f64,
        falloff_radius: f64,
    },
    UVProject {
        #[serde(default = "default_one_f64")]
        scale: f64,
        #[serde(default)]
        offset: [f64; 2],
    },
    ShapeKey {
        target: Box<PolyMesh>,
        #[serde(default = "default_one_f64")]
        factor: f64,
    },
    DataTransfer {
        source: Box<PolyMesh>,
    },
    Skin {
        #[serde(default = "default_skin_radius")]
        radius: f64,
    },
    MeshCache {
        path: String,
        frame: usize,
    },
    UVWarp {
        object: Box<PolyMesh>,
    },
    WeightVGProximity {
        center: [f64; 3],
        falloff_radius: f64,
    },
    Mask {
        center: [f64; 3],
        falloff_radius: f64,
        #[serde(default)]
        invert: bool,
    },
    Multires {
        levels: usize,
        #[serde(default = "default_one_f64")]
        strength: f64,
        #[serde(default = "default_enabled")]
        apply_displacements: bool,
    },
    Surface {
        target: Box<PolyMesh>,
        #[serde(default)]
        offset: f64,
        #[serde(default = "default_one_f64")]
        factor: f64,
    },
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
fn default_bevel_super_r() -> f64 {
    2.0
}
fn default_bevel_selector() -> String {
    "all".to_string()
}
fn default_bevel_amount_type() -> String {
    "offset".to_string()
}
fn default_bevel_material() -> i32 {
    -1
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
fn default_lattice_resolution() -> [usize; 3] {
    [1, 1, 1]
}
fn default_weighted_normal_thresh() -> f64 {
    0.01
}
fn default_one_usize() -> usize {
    1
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

fn default_bool_solver() -> String {
    "auto".to_string()
}

fn default_bool_material_mode() -> String {
    "transfer".to_string()
}

fn default_bool_double_threshold() -> f64 {
    1e-6
}

fn default_subsurf_quality() -> u8 {
    3
}

fn default_unit_limits() -> [f64; 2] {
    [0.0, 1.0]
}

impl PartialEq for ModifierKind {
    fn eq(&self, other: &Self) -> bool {
        use ModifierKind::*;
        match (self, other) {
            (Mirror { axis: a }, Mirror { axis: b }) => a == b,
            (
                Subsurf {
                    levels: a,
                    crease_sharp: b,
                    creases: e,
                    render_levels: f,
                    adaptive: i,
                    subdivision_type: st1,
                    use_limit_surface: ls1,
                    use_creases: uc1,
                    boundary_smooth: bs1,
                    uv_smooth: us1,
                    quality: q1,
                    vertex_creases: vc1,
                    dicing_rate: dr1,
                },
                Subsurf {
                    levels: c,
                    crease_sharp: d,
                    creases: g,
                    render_levels: h,
                    adaptive: j,
                    subdivision_type: st2,
                    use_limit_surface: ls2,
                    use_creases: uc2,
                    boundary_smooth: bs2,
                    uv_smooth: us2,
                    quality: q2,
                    vertex_creases: vc2,
                    dicing_rate: dr2,
                },
            ) => {
                a == c
                    && b == d
                    && e == g
                    && f == h
                    && i == j
                    && st1 == st2
                    && ls1 == ls2
                    && uc1 == uc2
                    && bs1 == bs2
                    && us1 == us2
                    && q1 == q2
                    && vc1 == vc2
                    && dr1 == dr2
            }
            (
                Bevel {
                    width: a,
                    segments: b,
                    selector: c,
                    amount_type: at1,
                    harden_normals: hn1,
                    loop_slide: ls1,
                    material: ma1,
                    mark_sharp: ms1,
                    mark_seam: mse1,
                    spread: sp1,
                    ..
                },
                Bevel {
                    width: d,
                    segments: e,
                    selector: f,
                    amount_type: at2,
                    harden_normals: hn2,
                    loop_slide: ls2,
                    material: ma2,
                    mark_sharp: ms2,
                    mark_seam: mse2,
                    spread: sp2,
                    ..
                },
            ) => {
                a == d
                    && b == e
                    && c == f
                    && at1 == at2
                    && hn1 == hn2
                    && ls1 == ls2
                    && ma1 == ma2
                    && ms1 == ms2
                    && mse1 == mse2
                    && sp1 == sp2
            }
            (
                Solidify {
                    thickness: a,
                    offset: b,
                    open_top: c,
                    even_thickness: d,
                    rim_crease: e,
                },
                Solidify {
                    thickness: f,
                    offset: g,
                    open_top: h,
                    even_thickness: i,
                    rim_crease: j,
                },
            ) => a == f && b == g && c == h && d == i && e == j,
            (
                DeformSimple {
                    kind: a,
                    amount: b,
                    axis: c,
                    origin: o1,
                    limits: l1,
                    lock_axes: k1,
                    vgroup: v1,
                    amount_is_radians: r1,
                },
                DeformSimple {
                    kind: d,
                    amount: e,
                    axis: f,
                    origin: o2,
                    limits: l2,
                    lock_axes: k2,
                    vgroup: v2,
                    amount_is_radians: r2,
                },
            ) => {
                a == d
                    && b == e
                    && c == f
                    && o1 == o2
                    && l1 == l2
                    && k1 == k2
                    && v1 == v2
                    && r1 == r2
            }
            (Repair { weld_eps: a }, Repair { weld_eps: b }) => a == b,
            (
                Array {
                    count: a,
                    step: b,
                    union_all: c,
                    fit_length: d,
                    curve_points: e,
                    curve_closed: f,
                    relative_scale: g,
                },
                Array {
                    count: h,
                    step: i,
                    union_all: j,
                    fit_length: k,
                    curve_points: l,
                    curve_closed: m,
                    relative_scale: n,
                },
            ) => {
                a == h
                    && b == i
                    && c == j
                    && d == k
                    && e == l
                    && f == m
                    && g == n
            }
            (
                Lattice {
                    corners: a,
                    resolution: a1,
                    points: a2,
                    interpolation: a3,
                    strength: a4,
                    vgroup: a5,
                },
                Lattice {
                    corners: b,
                    resolution: b1,
                    points: b2,
                    interpolation: b3,
                    strength: b4,
                    vgroup: b5,
                },
            ) => a == b && a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5,
            (
                Curve {
                    path: a,
                    axis: b,
                    axis_negative: b2,
                    radii: b3,
                    tilts_deg: b4,
                    stretch: b5,
                },
                Curve {
                    path: c,
                    axis: d,
                    axis_negative: d2,
                    radii: d3,
                    tilts_deg: d4,
                    stretch: d5,
                },
            ) => a == c && b == d && b2 == d2 && b3 == d3 && b4 == d4 && b5 == d5,
            (
                Symmetrize {
                    axis: a,
                    positive_to_negative: b,
                },
                Symmetrize {
                    axis: c,
                    positive_to_negative: d,
                },
            ) => a == c && b == d,
            (
                Screw {
                    axis: a,
                    angle_deg: b,
                    steps: c,
                    screw_offset: d,
                    merge_vertices: e,
                },
                Screw {
                    axis: f,
                    angle_deg: g,
                    steps: h,
                    screw_offset: i,
                    merge_vertices: j,
                },
            ) => a == f && b == g && c == h && d == i && e == j,
            (
                Cast {
                    factor: a,
                    radius: b,
                    use_x: c,
                    use_y: d,
                    use_z: e,
                },
                Cast {
                    factor: f,
                    radius: g,
                    use_x: h,
                    use_y: i,
                    use_z: j,
                },
            ) => a == f && b == g && c == h && d == i && e == j,
            (
                Smooth {
                    factor: a,
                    iterations: b,
                },
                Smooth {
                    factor: c,
                    iterations: d,
                },
            ) => a == c && b == d,
            (
                CorrectiveSmooth {
                    factor: a,
                    iterations: b,
                    scale: c,
                    length_weighted: d,
                    rest: e,
                },
                CorrectiveSmooth {
                    factor: f,
                    iterations: g,
                    scale: h,
                    length_weighted: i,
                    rest: j,
                },
            ) => a == f && b == g && c == h && d == i && rest_shape_eq(e, j),
            (
                LaplacianDeform {
                    anchors: a,
                    rest: b,
                    iterations: c,
                },
                LaplacianDeform {
                    anchors: d,
                    rest: e,
                    iterations: f,
                },
            ) => a == d && c == f && rest_shape_eq(b, e),
            (Triangulate, Triangulate) => true,
            (
                Wave {
                    height: a,
                    width: b,
                    speed: c,
                    time_offset: d,
                    center: e,
                },
                Wave {
                    height: f,
                    width: g,
                    speed: h,
                    time_offset: i,
                    center: j,
                },
            ) => a == f && b == g && c == h && d == i && e == j,
            (
                Hook {
                    center: a,
                    falloff_radius: b,
                    translation: c,
                    falloff: g,
                    matrix: m1,
                    vgroup: v1,
                },
                Hook {
                    center: d,
                    falloff_radius: e,
                    translation: f,
                    falloff: h,
                    matrix: m2,
                    vgroup: v2,
                },
            ) => a == d && b == e && c == f && g == h && m1 == m2 && v1 == v2,
            (
                Displace {
                    strength: a,
                    mid_level: b,
                    direction: c,
                },
                Displace {
                    strength: d,
                    mid_level: e,
                    direction: f,
                },
            ) => a == d && b == e && c == f,
            (EdgeSplit { split_angle_deg: a }, EdgeSplit { split_angle_deg: b }) => a == b,
            (
                Boolean {
                    other: a,
                    op: b,
                    use_self: e,
                    solver: s1,
                    collection: c1,
                    material_mode: mm1,
                    hole_tolerant: ht1,
                    double_threshold: dt1,
                },
                Boolean {
                    other: c,
                    op: d,
                    use_self: f,
                    solver: s2,
                    collection: c2,
                    material_mode: mm2,
                    hole_tolerant: ht2,
                    double_threshold: dt2,
                },
            ) => {
                b == d
                    && e == f
                    && s1 == s2
                    && mm1 == mm2
                    && ht1 == ht2
                    && dt1 == dt2
                    && a.verts.len() == c.verts.len()
                    && a.faces.len() == c.faces.len()
                    && c1.len() == c2.len()
                    && c1.iter().map(|m| m.verts.len()).sum::<usize>()
                        == c2.iter().map(|m| m.verts.len()).sum::<usize>()
            }
            (
                Shrinkwrap {
                    target: a,
                    offset: b,
                    method: c,
                    snap_mode: d,
                    project_axis: e,
                    project_limit: f,
                    allow_positive_direction: g,
                    allow_negative_direction: h,
                    aux_target: at1,
                    cull_face: cf1,
                    subsurf_levels: sl1,
                    vgroup: vg1,
                },
                Shrinkwrap {
                    target: i,
                    offset: j,
                    method: k,
                    snap_mode: l,
                    project_axis: m,
                    project_limit: n,
                    allow_positive_direction: o,
                    allow_negative_direction: p,
                    aux_target: at2,
                    cull_face: cf2,
                    subsurf_levels: sl2,
                    vgroup: vg2,
                },
            ) => {
                b == j
                    && c == k
                    && d == l
                    && e == m
                    && f == n
                    && g == o
                    && h == p
                    && cf1 == cf2
                    && sl1 == sl2
                    && vg1 == vg2
                    && at1.as_ref().map(|x| (x.verts.len(), x.faces.len()))
                        == at2.as_ref().map(|x| (x.verts.len(), x.faces.len()))
                    && a.verts.len() == i.verts.len()
                    && a.faces.len() == i.faces.len()
            }
            (
                Wireframe {
                    thickness: a,
                    offset: b,
                },
                Wireframe {
                    thickness: c,
                    offset: d,
                },
            ) => a == c && b == d,
            (
                Decimate { ratio: a, mode: m1 },
                Decimate { ratio: b, mode: m2 },
            ) => a == b && m1 == m2,
            (
                Remesh {
                    voxel_size: a,
                    mode: ma,
                    adaptivity: aa,
                    smooth_iters: sa,
                    octree_depth: oa,
                },
                Remesh {
                    voxel_size: b,
                    mode: mb,
                    adaptivity: ab,
                    smooth_iters: sb,
                    octree_depth: ob,
                },
            ) => a == b && ma == mb && aa == ab && sa == sb && oa == ob,
            (
                WeightedNormal {
                    weight: a,
                    mode: ma,
                    thresh: ta,
                    keep_sharp: ka,
                    vgroup: va,
                    invert_vertex_group: ia,
                },
                WeightedNormal {
                    weight: b,
                    mode: mb,
                    thresh: tb,
                    keep_sharp: kb,
                    vgroup: vb,
                    invert_vertex_group: ib,
                },
            ) => {
                a == b && ma == mb && ta == tb && ka == kb && va == vb && ia == ib
            }
            (Build { factor: a }, Build { factor: b }) => a == b,
            (Explode { factor: a }, Explode { factor: b }) => a == b,
            (
                Warp {
                    center: a,
                    axis: b,
                    angle_deg: c,
                    falloff_radius: d,
                },
                Warp {
                    center: e,
                    axis: f,
                    angle_deg: g,
                    falloff_radius: h,
                },
            ) => a == e && b == f && c == g && d == h,
            (
                UVProject {
                    scale: a,
                    offset: b,
                },
                UVProject {
                    scale: c,
                    offset: d,
                },
            ) => a == c && b == d,
            (
                ShapeKey {
                    target: a,
                    factor: b,
                },
                ShapeKey {
                    target: c,
                    factor: d,
                },
            ) => b == d && a.verts.len() == c.verts.len() && a.faces.len() == c.faces.len(),
            (DataTransfer { source: a }, DataTransfer { source: c }) => {
                a.verts.len() == c.verts.len() && a.faces.len() == c.faces.len()
            }
            (Skin { radius: a }, Skin { radius: b }) => a == b,
            (MeshCache { path: a, frame: b }, MeshCache { path: c, frame: d }) => a == c && b == d,
            (UVWarp { object: a }, UVWarp { object: c }) => {
                a.verts.len() == c.verts.len() && a.faces.len() == c.faces.len()
            }
            (
                WeightVGProximity {
                    center: a,
                    falloff_radius: b,
                },
                WeightVGProximity {
                    center: c,
                    falloff_radius: d,
                },
            ) => a == c && b == d,
            (
                Mask {
                    center: a,
                    falloff_radius: b,
                    invert: c,
                },
                Mask {
                    center: d,
                    falloff_radius: e,
                    invert: f,
                },
            ) => a == d && b == e && c == f,
            (
                Multires {
                    levels: a,
                    strength: b,
                    apply_displacements: c,
                },
                Multires {
                    levels: d,
                    strength: e,
                    apply_displacements: f,
                },
            ) => a == d && b == e && c == f,
            (
                Surface {
                    target: a,
                    offset: b,
                    factor: c,
                },
                Surface {
                    target: d,
                    offset: e,
                    factor: f,
                },
            ) => {
                b == e && c == f && a.verts.len() == d.verts.len() && a.faces.len() == d.faces.len()
            }
            (
                NormalEdit {
                    mode: a,
                    center: b,
                    axis: c,
                },
                NormalEdit {
                    mode: d,
                    center: e,
                    axis: f,
                },
            ) => a == d && b == e && c == f,
            _ => false,
        }
    }
}
fn rest_shape_eq(a: &Option<Box<PolyMesh>>, b: &Option<Box<PolyMesh>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.verts.len() == y.verts.len() && x.faces.len() == y.faces.len(),
        _ => false,
    }
}
fn default_wire_thickness() -> f64 {
    0.01
}
fn default_skin_radius() -> f64 {
    0.1
}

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

#[derive(Debug, Clone, PartialEq)]
pub struct MultiresLayer {
    pub level: usize,
    pub displacements: Vec<Vec3>,
}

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

    pub fn set_multires_layer(&mut self, level: usize, displacements: Vec<Vec3>) {
        self.multires_layers.retain(|l| l.level != level);
        self.multires_layers.push(MultiresLayer {
            level,
            displacements,
        });
    }
}
