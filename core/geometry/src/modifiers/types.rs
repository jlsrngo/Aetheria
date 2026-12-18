//! Modifier kind/entry types, serde defaults, and evaluated-mesh result.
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

/// Shrinkwrap search method (Blender `shrinkType`, kernel parity K14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShrinkwrapMethod {
    /// Closest point on the target surface (BVH nearest in Blender).
    #[default]
    NearestSurface,
    /// Closest target vertex (snap-mode independent in Blender).
    NearestVertex,
    /// Ray projection along an axis / vertex normals with optional limit.
    Project,
    /// Blender's `SHRINKWRAP_TARGET_PROJECT`: 3×3 smooth-normal Newton solver
    /// along the interpolated target vertex normal (`shrinkwrap.cc`), with nearest-surface fallback.
    TargetProject,
}

/// Shrinkwrap snap mode (Blender `shrinkMode`, kernel parity K14): how the
/// `offset` distance is applied relative to the hit point and its normal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShrinkwrapSnapMode {
    /// Offset along the hit-to-point line, preserving the point's side.
    #[default]
    OnSurface,
    /// Keep the point on the inner side, at least `offset` from the surface.
    Inside,
    /// Keep the point on the outer side, at least `offset` from the surface.
    Outside,
    /// Like `Outside` but always snap onto the offset surface.
    OutsideSurface,
    /// Offset along the interpolated smooth target normal at the hit.
    AboveSurface,
}

/// Non-linear bend/twist/taper modifier variants delegating to `deform_simple`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimpleDeformKind {
    Bend,
    Twist,
    Taper,
    Stretch,
}

/// Decimate algorithm selection (Blender Decimate `decimate_type`, GEO-06).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecimateMode {
    /// Quadric-error edge collapse toward `ratio` (legacy behavior).
    #[default]
    Collapse,
    /// Merge coplanar triangle pairs back into quads (one unsubdivide pass).
    Unsubdivide,
    /// Dissolve low-angle edges (angle-limited, ratio ignored).
    Dissolve,
}

/// Hook falloff curve (Blender Hook falloff types, `C26`).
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

/// Front/back face culling for Shrinkwrap `Project` mode (Blender `cull_face`, `C27`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShrinkwrapCullFace {
    #[default]
    Off,
    Front,
    Back,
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
        /// Authoring per-edge crease weights `(v0, v1, weight 0..=1)` merged
        /// into `PolyMesh::edge_creases` before subdivision (GEO-02).
        #[serde(default)]
        creases: Vec<(usize, usize, f32)>,
        /// Blender `render_levels`: levels used by `evaluate_for_render`;
        /// `None` = use `levels`.
        #[serde(default)]
        render_levels: Option<u8>,
        /// Adaptive tessellation in render evaluation (`use_adaptive_subsurf`).
        #[serde(default)]
        adaptive: bool,
        /// Blender `subdivision_type`: `CatmullClark` (default) or `Simple` (`C3`).
        #[serde(default)]
        subdivision_type: crate::core::ops::SubsurfType,
        /// OpenSubdiv limit-surface evaluation (`use_limit_surface`, default `true` per Blender, `C4`).
        #[serde(default = "default_enabled")]
        use_limit_surface: bool,
        /// Whether edge & vertex creases are respected (`use_creases`, default `true`, `C3`/`C10`).
        #[serde(default = "default_enabled")]
        use_creases: bool,
        /// Boundary smoothing mode (`All` or `KeepCorners`, `C3`).
        #[serde(default)]
        boundary_smooth: crate::core::ops::SubsurfBoundarySmooth,
        /// UV corner/boundary smoothing mode (`KeepCorners` default, `C3`/`C7`).
        #[serde(default)]
        uv_smooth: crate::core::ops::SubsurfUvSmooth,
        /// Tangent/evaluation quality (`1..=10`, default `3`, `C3`).
        #[serde(default = "default_subsurf_quality")]
        quality: u8,
        /// Per-vertex crease weights `(vertex_index, weight 0..=1)` (`C3`).
        #[serde(default)]
        vertex_creases: Vec<(usize, f32)>,
        /// Cycles adaptive dicing scale (`1.0` default, lower = denser, `C9`).
        #[serde(default = "default_one_f64")]
        dicing_rate: f64,
    },
    /// Catmull-Clark subdivision with explicit OpenSubdiv limit-surface evaluation
    /// (`use_limit_surface = true` matches Blender's UI default).
    SubsurfLimit {
        levels: u8,
        #[serde(default)]
        crease_sharp: bool,
        #[serde(default = "default_enabled")]
        use_limit_surface: bool,
        /// See `Subsurf::creases` (GEO-02 authoring per-edge creases).
        #[serde(default)]
        creases: Vec<(usize, usize, f32)>,
        /// See `Subsurf::render_levels` (GEO-02).
        #[serde(default)]
        render_levels: Option<u8>,
        /// See `Subsurf::adaptive` (GEO-02).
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
        /// Amount type string: offset (default), width, depth, percent,
        /// or absolute (audit A10 residual; was hardcoded to offset).
        #[serde(default = "default_bevel_amount_type")]
        amount_type: String,
        /// Harden bevel-face normals (audit A10 residual).
        #[serde(default)]
        harden_normals: bool,
        /// Loop slide on the general path (audit A10 residual).
        #[serde(default)]
        loop_slide: bool,
        /// Strip material slot: -1 (default) inherits incident face
        /// materials; >= 0 assigns that slot to bevel strips.
        #[serde(default = "default_bevel_material")]
        material: i32,
        /// Mark bevel strip boundary edges sharp (Blender `mark_sharp`).
        #[serde(default)]
        mark_sharp: bool,
        /// Mark bevel strip boundary edges as UV seams (Blender `mark_seam`).
        #[serde(default)]
        mark_seam: bool,
        /// Tension/spread scaling factor for bevel profiles (Blender `spread`).
        #[serde(default)]
        spread: f64,
    },
    Solidify {
        thickness: f64,
        #[serde(default = "default_solidify_offset")]
        offset: f64,
        #[serde(default)]
        open_top: bool,
        /// Blender `use_even_offset`: constant perpendicular thickness via
        /// corner-angle-weighted 1/|cos| multipliers (kernel parity K6).
        #[serde(default)]
        even_thickness: bool,
        /// Tag rim faces with `rim_crease` (Blender `edge_crease_rim`).
        #[serde(default)]
        rim_crease: bool,
    },
    DeformSimple {
        kind: SimpleDeformKind,
        /// Bend/Twist: total angle (degrees unless `amount_is_radians = true`).
        /// Taper/Stretch: dimensionless factor (audit C20).
        amount: f64,
        #[serde(default = "default_axis_char")]
        axis: char,
        /// Explicit pivot point; `None` uses mesh AABB center (`C19`).
        #[serde(default)]
        origin: Option<[f64; 3]>,
        /// Normalized deformation limits `[lo, hi]` within `[0, 1]` (`C19`).
        #[serde(default = "default_unit_limits")]
        limits: [f64; 2],
        /// Lock `[X, Y, Z]` axes against non-axial displacement (`C19`).
        #[serde(default)]
        lock_axes: [bool; 3],
        /// Vertex-group name gating deformation strength (`C19`).
        #[serde(default)]
        vgroup: Option<String>,
        /// Interpret `amount` for Bend/Twist in radians instead of degrees (`C20`).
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
        /// Fit total length instead of fixed count (Blender `MOD_ARR_FITLENGTH`).
        #[serde(default)]
        fit_length: Option<f64>,
        /// Evaluated curve path for fit-to-curve-length (Blender
        /// `MOD_ARR_FITCURVE`); empty means no curve fit.
        #[serde(default)]
        curve_points: Vec<[f64; 3]>,
        #[serde(default)]
        curve_closed: bool,
        /// Relative offset factors: effective step adds `factor * bounds_size`
        /// per axis (Blender `MOD_ARR_OFF_RELATIVE`).
        #[serde(default)]
        relative_scale: Option<[f64; 3]>,
    },
    Lattice {
        corners: [[f64; 3]; 8],
        /// Lattice segment counts per axis (grid points = segments+1).
        /// `[1,1,1]` with no `points` keeps the legacy 8-corner
        /// mesh-bbox trilinear path (audit C23).
        #[serde(default = "default_lattice_resolution")]
        resolution: [usize; 3],
        /// Displaced control points in LatticeObject index order
        /// (x fastest); required when resolution != [1,1,1]. The
        /// lattice volume is the componentwise bbox of `corners`.
        #[serde(default)]
        points: Vec<[f64; 3]>,
        #[serde(default)]
        interpolation: crate::core::lattice::LatticeInterpolation,
        /// Deformation strength in [0, 1] (Blender lattice strength).
        #[serde(default = "default_one_f64")]
        strength: f64,
        /// Optional vertex-group attribute gating lattice deformation (`C23`).
        #[serde(default)]
        vgroup: Option<String>,
    },
    Curve {
        path: Vec<[f64; 3]>,
        #[serde(default = "default_axis_char")]
        axis: char,
        /// Flip the deform axis (Blender -X/-Y/-Z axis options; audit C24).
        #[serde(default)]
        axis_negative: bool,
        /// Per-point curve radii (empty = unit radius everywhere).
        #[serde(default)]
        radii: Vec<f64>,
        /// Per-point curve tilt angles in degrees (empty = no tilt).
        #[serde(default)]
        tilts_deg: Vec<f64>,
        /// Stretch over the full curve length (Blender default on);
        /// off maps by absolute axis distance from the path start.
        #[serde(default = "default_enabled")]
        stretch: bool,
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
    /// Laplacian smoothing using Blender's `MOD_smooth.cc` `0.5 * factor` convention.
    SmoothBlender {
        #[serde(default = "default_half_f64")]
        factor: f64,
        #[serde(default = "default_smooth_iters")]
        iterations: usize,
    },
    /// Delta-mush smoothing (Blender CorrectiveSmooth, kernel parity K13):
    /// the rest-shape delta (`rest - smoothed(rest)`) is captured in per-loop
    /// tangent frames, then re-applied to the smoothed deformed mesh scaled
    /// by `scale`. `factor` is Blender's smoothing lambda. With `rest: None`
    /// the rest shape is the mesh entering the stack (Blender ORCO rest
    /// source), so a lone CorrectiveSmooth at `scale = 1` is the identity and
    /// `scale = 0` reduces to plain Smooth. A rest shape whose vertex count
    /// differs from the deformed mesh is a `[CHECK]` error (Blender reports a
    /// modifier error and leaves positions untouched).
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
    /// Anchored Laplacian deform (Blender LaplacianDeform, kernel parity K12):
    /// harmonic deformation of the rest shape (`rest`, or the stack-base mesh
    /// when `None`) pinned at `anchors` to their positions in the deformed
    /// input mesh. `iterations` is Blender's rotation repeat count (default 1).
    LaplacianDeform {
        #[serde(default)]
        anchors: Vec<usize>,
        #[serde(default)]
        rest: Option<Box<PolyMesh>>,
        #[serde(default = "default_one_usize")]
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
    /// Falloff-weighted transform hook (Blender Hook, `C26`).
    Hook {
        center: [f64; 3],
        falloff_radius: f64,
        translation: [f64; 3],
        #[serde(default)]
        falloff: HookFalloff,
        /// Optional 4x4 transform matrix applied around `center` (`C26`).
        #[serde(default)]
        matrix: Option<[[f64; 4]; 4]>,
        /// Optional vertex-group attribute gating hook weight (`C26`).
        #[serde(default)]
        vgroup: Option<String>,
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
        /// Self-union mode (Blender use_self): resolve the base mesh's
        /// own overlapping shells; other is ignored.
        #[serde(default)]
        use_self: bool,
        /// Solver selection string: auto (default), exact, or float
        /// (Blender solver; audit B9 residual). Non-auto is rejected
        /// for self-union explicitly.
        #[serde(default = "default_bool_solver")]
        solver: String,
        /// Collection operand (Blender operand_type=Collection): when
        /// non-empty, the disjoint union of these meshes is the boolean
        /// operand and other is ignored.
        #[serde(default)]
        collection: Vec<Box<PolyMesh>>,
        /// Material transfer mode string: transfer (default) or index
        /// (Blender material_mode; audit B9 residual).
        #[serde(default = "default_bool_material_mode")]
        material_mode: String,
        /// Hole-tolerant exact solving (Blender use_hole_tolerant):
        /// false (default) requires watertight operands for the exact
        /// solver; true uses tolerant winding classification for open
        /// inputs (audit B6 residual). Self-union auto-detects.
        #[serde(default)]
        hole_tolerant: bool,
        /// Coplanar/weld threshold for boolean intersections (Blender
        /// `double_threshold`, default `1e-6`, audit B15).
        #[serde(default = "default_bool_double_threshold")]
        double_threshold: f64,
    },
    /// Projects vertices onto a target mesh surface (Blender Shrinkwrap;
    /// kernel parity K14: method + snap-mode aware, see `ShrinkwrapMethod` /
    /// `ShrinkwrapSnapMode`).
    Shrinkwrap {
        target: Box<PolyMesh>,
        #[serde(default)]
        offset: f64,
        #[serde(default)]
        method: ShrinkwrapMethod,
        #[serde(default)]
        snap_mode: ShrinkwrapSnapMode,
        /// Projection axis for `Project` method; `None` projects over each
        /// vertex's own normal (Blender `MOD_SHRINKWRAP_PROJECT_OVER_NORMAL`).
        #[serde(default)]
        project_axis: Option<[f64; 3]>,
        /// Maximum ray length for `Project` (0 = unlimited).
        #[serde(default)]
        project_limit: f64,
        #[serde(default = "default_enabled")]
        allow_positive_direction: bool,
        #[serde(default)]
        allow_negative_direction: bool,
        /// Auxiliary target mesh for multi-target raycast in `Project` mode (`C27`).
        #[serde(default)]
        aux_target: Option<Box<PolyMesh>>,
        /// Front/back face culling in `Project` mode (`C27`).
        #[serde(default)]
        cull_face: ShrinkwrapCullFace,
        /// Pre-subdivision levels applied to target before projection (`C27`).
        #[serde(default)]
        subsurf_levels: u8,
        /// Optional vertex-group attribute gating shrinkwrap displacement (`C27`).
        #[serde(default)]
        vgroup: Option<String>,
    },
    /// Replaces edges with beams (Blender Wireframe).
    Wireframe {
        #[serde(default = "default_wire_thickness")]
        thickness: f64,
        #[serde(default)]
        offset: f64,
    },
    /// Decimation (Blender Decimate): QEM collapse by `ratio`, or
    /// Unsubdivide/Dissolve modes which ignore `ratio` (GEO-06).
    Decimate {
        #[serde(default = "default_one_f64")]
        ratio: f64,
        #[serde(default)]
        mode: DecimateMode,
    },
    /// Remesh modifier (Blender Remesh modifier: Voxel, Sharp, Smooth, Blocks, Quad).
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
    /// Blender WeightedNormal: custom corner normals aggregated by
    /// face/angle weight groups (audit E17). Legacy JSON with only
    /// `weight` deserializes as FaceAngle mode, thresh 0.01.
    WeightedNormal {
        #[serde(default = "default_one_f64")]
        weight: f64,
        #[serde(default)]
        mode: WeightedNormalMode,
        #[serde(default = "default_weighted_normal_thresh")]
        thresh: f64,
        /// Blender keep_sharp: accumulate per corner-normal space,
        /// splitting at sharp edges (audit E17 residual).
        #[serde(default)]
        keep_sharp: bool,
        /// Vertex-group attribute name (point Float) gating accumulation
        /// (Blender vgroup); None = all verts contribute.
        #[serde(default)]
        vgroup: Option<String>,
        /// Invert the vertex-group gate (Blender invert_vgroup).
        #[serde(default)]
        invert_vertex_group: bool,
    },
    /// Progressive face reveal (Blender Build, GEO-07): `factor` is build
    /// progress `0..=1`; faces appear in centroid-distance order from the
    /// mesh center. (Previously this scaled the mesh from its centroid,
    /// which is not Blender's Build.)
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
    MeshCache {
        path: String,
        frame: usize,
    },
    /// Warps UVs by nearest source-mesh vertex UVs (Blender UVWarp, approximated).
    UVWarp {
        object: Box<PolyMesh>,
    },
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
            // Mesh payloads compare by topology size only (PolyMesh has no PartialEq).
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
        self.multires_layers.push(MultiresLayer {
            level,
            displacements,
        });
    }
}
